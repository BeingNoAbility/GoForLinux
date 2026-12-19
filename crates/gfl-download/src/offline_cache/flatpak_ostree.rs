//! Pure-Rust Flathub OSTree (`archive-z2` + `indexed-deltas`) host-side offline prefetcher.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::AtomicBool;

use flate2::read::{DeflateDecoder, MultiGzDecoder};
use gfl_schema::{DistroSpec, RemoteCatalog, UserIntent, region_tags};
use sha2::{Digest, Sha256};

use super::direct::{
    CacheFreshness, VerifiedFileRequest, VerifyMode, download_verified_file, fetch_bounded_bytes,
    link_or_copy,
};
use super::{
    MAX_ARCH_SUMMARY_BYTES, MAX_ASSET_BYTES, MAX_FILEZ_HEADER_BYTES, MAX_OSTREE_META_BYTES,
    OfflineCacheEvent,
};
use crate::DownloadError;
use crate::gvariant::{
    FieldSpec, SummaryRefEntry, encode_tuple, is_safe_ostree_ref, ostree_delta_key,
    parse_arch_summary, parse_delta_index_from_scratch, parse_delta_superblock, parse_summary_idx,
    split_tuple,
};

/// Bounded multi-member gzip decompression using `flate2`.
fn gunzip_bounded(input: &[u8], max_bytes: usize) -> Result<Vec<u8>, String> {
    let decoder = MultiGzDecoder::new(input);
    let mut out = Vec::new();
    decoder
        .take((max_bytes as u64).saturating_add(1))
        .read_to_end(&mut out)
        .map_err(|e| format!("gzip decompression failed: {e}"))?;
    if out.len() > max_bytes {
        return Err(format!(
            "decompressed gzip payload exceeds {max_bytes}-byte safety cap"
        ));
    }
    Ok(out)
}

/// Verify an OSTree `archive-z2` `.filez` object against its canonical OSTree SHA-256 object ID.
pub(crate) fn verify_archive_z2_filez(
    path: &Path,
    expected_sha256: &str,
    max_uncompressed: u64,
) -> Result<String, String> {
    let mut file = std::fs::File::open(path).map_err(|e| format!("open .filez: {e}"))?;
    let mut prefix = [0u8; 8];
    file.read_exact(&mut prefix)
        .map_err(|e| format!("truncated .filez header prefix: {e}"))?;
    if prefix[4..8] != [0, 0, 0, 0] {
        return Err("invalid non-zero padding in .filez header prefix".into());
    }
    let hdr_len = u32::from_be_bytes([prefix[0], prefix[1], prefix[2], prefix[3]]) as usize;
    if hdr_len == 0 || hdr_len > MAX_FILEZ_HEADER_BYTES {
        return Err(format!("invalid .filez header length {hdr_len}"));
    }
    let mut hdr_buf = vec![0u8; hdr_len];
    file.read_exact(&mut hdr_buf)
        .map_err(|e| format!("truncated .filez GVariant header: {e}"))?;

    let fields = split_tuple(
        &hdr_buf,
        &[
            FieldSpec::U64,   // 0: uncompressed size (BE)
            FieldSpec::U32,   // 1: uid (BE)
            FieldSpec::U32,   // 2: gid (BE)
            FieldSpec::U32,   // 3: mode (BE)
            FieldSpec::U32,   // 4: rdev (BE)
            FieldSpec::VAR_1, // 5: symlink_target (s)
            FieldSpec::VAR_1, // 6: xattrs (a(ayay))
        ],
    )
    .map_err(|e| format!("invalid .filez GVariant header: {e}"))?;

    let declared_size = u64::from_be_bytes(fields[0].try_into().unwrap());
    if declared_size > max_uncompressed {
        return Err(format!(
            ".filez declared uncompressed size {declared_size} exceeds cap {max_uncompressed}"
        ));
    }

    let file_header = encode_tuple(&[
        (fields[1], FieldSpec::U32),
        (fields[2], FieldSpec::U32),
        (fields[3], FieldSpec::U32),
        (fields[4], FieldSpec::U32),
        (fields[5], FieldSpec::VAR_1),
        (fields[6], FieldSpec::VAR_1),
    ]);
    let file_hdr_len = u32::try_from(file_header.len())
        .map_err(|_| ".filez reconstructed header exceeds u32".to_string())?;

    let mut hasher = Sha256::new();
    hasher.update(file_hdr_len.to_be_bytes());
    hasher.update([0u8; 4]);
    hasher.update(&file_header);

    let file_len = file
        .metadata()
        .map_err(|e| format!("stat .filez: {e}"))?
        .len();
    let payload_offset = 8u64.saturating_add(hdr_len as u64);
    let mut decompressed = 0u64;
    if file_len > payload_offset {
        let mut decoder = DeflateDecoder::new(file);
        let mut buf = [0u8; 64 * 1024];
        loop {
            let n = decoder
                .read(&mut buf)
                .map_err(|e| format!(".filez raw-deflate decompression failed: {e}"))?;
            if n == 0 {
                break;
            }
            decompressed = decompressed.saturating_add(n as u64);
            if decompressed > max_uncompressed {
                return Err(format!(
                    ".filez decompressed size exceeds cap {max_uncompressed}"
                ));
            }
            hasher.update(&buf[..n]);
        }
    }

    if decompressed != declared_size {
        return Err(format!(
            ".filez decompressed length {decompressed} != declared size {declared_size}"
        ));
    }
    let actual = hex::encode(hasher.finalize());
    if !actual.eq_ignore_ascii_case(expected_sha256) {
        return Err(format!(
            ".filez OSTree checksum mismatch (expected {expected_sha256}, got {actual})"
        ));
    }
    Ok(actual)
}

/// Read an OSTree metadata file into memory only after enforcing `metadata().len() <= max_bytes`.
pub(super) fn read_bounded_meta_file(
    path: &Path,
    max_bytes: usize,
) -> Result<Vec<u8>, DownloadError> {
    let f = std::fs::File::open(path)?;
    let len = f.metadata()?.len();
    if len > max_bytes as u64 {
        return Err(DownloadError::Checksum(format!(
            "OSTree metadata file `{}` ({len} bytes) exceeds {max_bytes}-byte safety cap",
            path.display()
        )));
    }
    let mut buf = Vec::with_capacity(len as usize);
    f.take((max_bytes as u64).saturating_add(1))
        .read_to_end(&mut buf)?;
    if buf.len() > max_bytes {
        return Err(DownloadError::Checksum(format!(
            "OSTree metadata file `{}` grew past {max_bytes}-byte safety cap while reading",
            path.display()
        )));
    }
    Ok(buf)
}

fn ensure_bounded_meta_len(path: &Path, max_bytes: usize) -> Result<(), DownloadError> {
    let len = std::fs::metadata(path)?.len();
    if len > max_bytes as u64 {
        return Err(DownloadError::Checksum(format!(
            "OSTree metadata file `{}` ({len} bytes) exceeds {max_bytes}-byte safety cap",
            path.display()
        )));
    }
    Ok(())
}

/// Write `commit_hex\n` to `<stage_repo>/<prefix>/<ref_name>` after enforcing `is_safe_ostree_ref`
/// and verifying every path component stays strictly inside `stage_repo`.
pub(super) fn write_staged_ostree_ref(
    stage_repo: &Path,
    prefix: &Path,
    ref_name: &str,
    commit_hex: &str,
) -> Result<(), DownloadError> {
    if !is_safe_ostree_ref(ref_name) {
        return Err(DownloadError::Checksum(format!(
            "refused to write unsafe OSTree ref `{ref_name}` outside staging repo"
        )));
    }
    let mut rel_target = PathBuf::new();
    for comp in prefix.components().chain(Path::new(ref_name).components()) {
        match comp {
            Component::Normal(seg) => rel_target.push(seg),
            _ => {
                return Err(DownloadError::Checksum(format!(
                    "refused non-normal path component in OSTree ref `{ref_name}`"
                )));
            }
        }
    }
    let ref_file = stage_repo.join(&rel_target);
    if !ref_file.starts_with(stage_repo) {
        return Err(DownloadError::Checksum(format!(
            "OSTree ref `{ref_name}` escaped staging repository"
        )));
    }
    if let Some(p) = ref_file.parent() {
        std::fs::create_dir_all(p)?;
    }
    std::fs::write(&ref_file, format!("{commit_hex}\n").as_bytes())?;
    Ok(())
}

fn ostree_arch_for_distro(distro_arch: &str) -> &str {
    match distro_arch {
        "amd64" | "x86_64" => "x86_64",
        "arm64" | "aarch64" => "aarch64",
        other => other,
    }
}

fn find_app_ref<'a>(
    refs: &'a BTreeMap<String, SummaryRefEntry>,
    app_id: &str,
    arch: &str,
) -> Option<&'a SummaryRefEntry> {
    let stable = format!("app/{app_id}/{arch}/stable");
    if let Some(e) = refs.get(&stable) {
        return Some(e);
    }
    let prefix = format!("app/{app_id}/{arch}/");
    refs.iter()
        .filter(|(k, _)| k.starts_with(&prefix))
        .map(|(_, v)| v)
        .next_back()
}

/// Extract matching GL & MangoHud runtime extension refs from the arch summary for all selected
/// runtimes so Wayland/Mesa hardware acceleration and Vulkan overlays work 100% offline.
fn resolve_transitive_ostree_refs(
    arch_refs: &BTreeMap<String, SummaryRefEntry>,
    app_ids: &[String],
    arch: &str,
    include_mangohud: bool,
) -> Result<(Vec<SummaryRefEntry>, Vec<String>), DownloadError> {
    let mut visited = BTreeSet::new();
    let mut ordered = Vec::new();
    let mut queue = VecDeque::new();
    let mut fdo_branches = BTreeSet::new();
    let mut online_only_apps = Vec::new();

    for app_id in app_ids {
        let entry = find_app_ref(arch_refs, app_id, arch).ok_or_else(|| {
            DownloadError::AllMirrorsFailed(format!(
                "Flatpak `{app_id}` ({arch}) not found in Flathub summary"
            ))
        })?;
        if !is_safe_ostree_ref(&entry.ref_name) {
            return Err(DownloadError::Checksum(format!(
                "unsafe OSTree ref `{}` in Flathub summary",
                entry.ref_name
            )));
        }
        if entry.has_extra_data && !online_only_apps.contains(app_id) {
            online_only_apps.push(app_id.clone());
        }
        if visited.insert(entry.ref_name.clone()) {
            queue.push_back(entry.clone());
        }
    }

    while let Some(cur) = queue.pop_front() {
        if !is_safe_ostree_ref(&cur.ref_name) {
            return Err(DownloadError::Checksum(format!(
                "unsafe OSTree ref `{}` in dependency graph",
                cur.ref_name
            )));
        }
        if let Some(rt_short) = &cur.required_runtime {
            let rt_ref = format!("runtime/{rt_short}");
            if !is_safe_ostree_ref(&rt_ref) {
                return Err(DownloadError::Checksum(format!(
                    "unsafe OSTree runtime ref `{rt_ref}` in xa.data"
                )));
            }
            if let Some(rt_entry) = arch_refs.get(&rt_ref)
                && visited.insert(rt_entry.ref_name.clone())
            {
                queue.push_back(rt_entry.clone());
            }
        }

        if let Some(ini) = &cur.flatpak_metadata_ini {
            for ext_ref in extract_gl_extension_refs(ini, arch)? {
                if let Some(ext_entry) = arch_refs.get(&ext_ref)
                    && visited.insert(ext_entry.ref_name.clone())
                {
                    queue.push_back(ext_entry.clone());
                }
            }
        }

        if let Some(rest) = cur
            .ref_name
            .strip_prefix(&format!("runtime/org.freedesktop.Platform/{arch}/"))
        {
            fdo_branches.insert(rest.to_string());
        }

        ordered.push(cur);
    }

    if include_mangohud {
        if fdo_branches.is_empty() {
            let mh_prefix =
                format!("runtime/org.freedesktop.Platform.VulkanLayer.MangoHud/{arch}/");
            if let Some((_, mh_entry)) = arch_refs.iter().rfind(|(k, _)| k.starts_with(&mh_prefix))
            {
                if !is_safe_ostree_ref(&mh_entry.ref_name) {
                    return Err(DownloadError::Checksum(format!(
                        "unsafe MangoHud OSTree ref `{}`",
                        mh_entry.ref_name
                    )));
                }
                if visited.insert(mh_entry.ref_name.clone()) {
                    ordered.push(mh_entry.clone());
                }
            }
        } else {
            for br in fdo_branches {
                let mh_ref =
                    format!("runtime/org.freedesktop.Platform.VulkanLayer.MangoHud/{arch}/{br}");
                if !is_safe_ostree_ref(&mh_ref) {
                    return Err(DownloadError::Checksum(format!(
                        "unsafe MangoHud OSTree ref `{mh_ref}`"
                    )));
                }
                if let Some(mh_entry) = arch_refs.get(&mh_ref)
                    && visited.insert(mh_entry.ref_name.clone())
                {
                    ordered.push(mh_entry.clone());
                }
            }
        }
    }

    Ok((ordered, online_only_apps))
}

pub(super) fn extract_gl_extension_refs(
    ini: &str,
    arch: &str,
) -> Result<Vec<String>, DownloadError> {
    let mut out = Vec::new();
    let mut in_gl = false;
    let mut versions: Vec<String> = Vec::new();

    let flush = |versions: &mut Vec<String>, out: &mut Vec<String>| -> Result<(), DownloadError> {
        for v in versions.drain(..) {
            for tok in v.split(';').map(str::trim).filter(|s| !s.is_empty()) {
                let candidates = if tok.ends_with("extra") && !tok.ends_with("-extra") {
                    let hyphenated = format!("{}-extra", tok.trim_end_matches("extra"));
                    vec![tok.to_string(), hyphenated]
                } else {
                    vec![tok.to_string()]
                };
                for cand in candidates {
                    let ext_ref =
                        format!("runtime/org.freedesktop.Platform.GL.default/{arch}/{cand}");
                    if !is_safe_ostree_ref(&ext_ref) {
                        return Err(DownloadError::Checksum(format!(
                            "unsafe OSTree GL extension ref `{ext_ref}` in xa.data"
                        )));
                    }
                    if !out.contains(&ext_ref) {
                        out.push(ext_ref);
                    }
                }
            }
        }
        Ok(())
    };

    for raw in ini.lines() {
        let line = raw.trim();
        if line.starts_with('[') && line.ends_with(']') {
            if in_gl {
                flush(&mut versions, &mut out)?;
            }
            in_gl = matches!(
                line,
                "[Extension org.freedesktop.Platform.GL]"
                    | "[Extension org.freedesktop.Platform.GL.default]"
            );
            continue;
        }
        if in_gl
            && let Some((k, v)) = line.split_once('=')
            && matches!(k.trim(), "versions" | "version")
        {
            versions.push(v.trim().to_string());
        }
    }
    if in_gl {
        flush(&mut versions, &mut out)?;
    }
    Ok(out)
}

pub(super) struct OstreePrefetchRequest<'a> {
    pub intent: &'a UserIntent,
    pub catalog: &'a RemoteCatalog,
    pub distro: &'a DistroSpec,
    pub flatpak_ids: &'a [String],
    pub gaming_ready: bool,
    pub direct_job_count: usize,
    pub cache_root: &'a Path,
    pub stage_dir: &'a Path,
    pub cancel_flag: Option<&'a AtomicBool>,
}

/// Prefetch Flathub OSTree `indexed-deltas` and fallback objects for `req.flatpak_ids` into
/// `cache_root/ostree` and materialize a sideload-ready repo under `stage_dir/.ostree/repo`.
pub(super) async fn prefetch_flatpak_ostree_repo(
    client: &reqwest::Client,
    req: &OstreePrefetchRequest<'_>,
    on_event: &mut impl FnMut(OfflineCacheEvent),
) -> Result<(Vec<String>, Vec<String>, u64), DownloadError> {
    let OstreePrefetchRequest {
        intent,
        catalog,
        distro,
        flatpak_ids,
        gaming_ready,
        direct_job_count,
        cache_root,
        stage_dir,
        cancel_flag,
    } = *req;
    if flatpak_ids.is_empty() {
        return Ok((Vec::new(), Vec::new(), 0));
    }

    let mut total_bytes = 0u64;
    let mut staged_refs = Vec::new();

    let tags = region_tags(
        intent.localization.region_profile,
        &intent.localization.timezone,
    );
    let fh_pool = catalog
        .pool(distro, &distro.pools.flathub)
        .map_err(|e| DownloadError::Checksum(e.to_string()))?;

    let mut fh_mirrors: Vec<String> = if !intent.mirrors.use_mirrors {
        fh_pool
            .official()
            .map(|o| vec![o.base_url.clone()])
            .unwrap_or_else(|| fh_pool.default_order(&tags))
    } else if intent.mirrors.flathub.is_empty() {
        fh_pool.default_order(&tags)
    } else {
        intent
            .mirrors
            .flathub
            .iter()
            .map(|u| u.trim_end_matches('/').to_string())
            .collect()
    };
    if let Some(off) = fh_pool.official()
        && !fh_mirrors.contains(&off.base_url)
    {
        fh_mirrors.push(off.base_url.clone());
    }

    // Prefer official Flathub first for tiny signed `summary.idx` + `.sig`, then speed-ranked
    // mirrors for heavy content-addressed delta parts and objects.
    let mut idx_mirrors: Vec<String> = Vec::with_capacity(fh_mirrors.len());
    if let Some(off) = fh_pool.official() {
        idx_mirrors.push(off.base_url.clone());
    }
    for m in &fh_mirrors {
        if !idx_mirrors.contains(m) {
            idx_mirrors.push(m.clone());
        }
    }

    let arch = ostree_arch_for_distro(&distro.arch);
    let mut active_idx_bytes = None;
    let mut active_idx_sig = None;
    let mut arch_digest = None;
    let mut mirror_errs = Vec::new();

    for m in &idx_mirrors {
        on_event(OfflineCacheEvent::ResolvingFlathubIndex {
            mirror_url: m.clone(),
        });
        let idx_url = format!("{}/summary.idx", m.trim_end_matches('/'));
        let sig_url = format!("{}/summary.idx.sig", m.trim_end_matches('/'));
        match (
            fetch_bounded_bytes(client, &idx_url, MAX_OSTREE_META_BYTES, cancel_flag).await,
            fetch_bounded_bytes(client, &sig_url, MAX_OSTREE_META_BYTES, cancel_flag).await,
        ) {
            (Ok(idx_b), Ok(sig_b)) => match parse_summary_idx(&idx_b) {
                Ok(arch_map) => {
                    if let Some(d) = arch_map.get(arch) {
                        active_idx_bytes = Some(idx_b);
                        active_idx_sig = Some(sig_b);
                        arch_digest = Some(d.clone());
                        break;
                    }
                    mirror_errs.push(format!("{m}: `{arch}` missing from summary.idx"));
                }
                Err(e) => mirror_errs.push(format!("{m}: invalid summary.idx: {e}")),
            },
            (Err(DownloadError::Cancelled), _) | (_, Err(DownloadError::Cancelled)) => {
                return Err(DownloadError::Cancelled);
            }
            (Err(e), _) | (_, Err(e)) => mirror_errs.push(format!("{m}: {e}")),
        }
    }

    let (idx_bytes, idx_sig, sub_sha) = match (active_idx_bytes, active_idx_sig, arch_digest) {
        (Some(a), Some(b), Some(c)) => (a, b, c),
        _ => {
            return Err(DownloadError::AllMirrorsFailed(format!(
                "could not fetch Flathub summary.idx: {}",
                mirror_errs.join("; ")
            )));
        }
    };

    let stage_repo = stage_dir.join(".ostree").join("repo");
    let cache_repo = cache_root.join("ostree");
    tokio::fs::create_dir_all(stage_repo.join("summaries")).await?;
    tokio::fs::create_dir_all(stage_repo.join("objects")).await?;
    tokio::fs::create_dir_all(stage_repo.join("deltas")).await?;
    tokio::fs::create_dir_all(stage_repo.join("delta-indexes")).await?;

    let repo_cfg = "[core]\nrepo_version=1\nmode=archive-z2\ncollection-id=org.flathub.Stable\nmin-free-space-percent=1\nindexed-deltas=true\n";
    tokio::fs::write(stage_repo.join("config"), repo_cfg.as_bytes()).await?;
    tokio::fs::write(stage_repo.join("summary.idx"), &idx_bytes).await?;
    tokio::fs::write(stage_repo.join("summary.idx.sig"), &idx_sig).await?;
    total_bytes =
        total_bytes.saturating_add((repo_cfg.len() + idx_bytes.len() + idx_sig.len()) as u64);

    let sub_urls: Vec<String> = fh_mirrors
        .iter()
        .map(|m| format!("{}/summaries/{sub_sha}.gz", m.trim_end_matches('/')))
        .collect();
    let cache_sub_gz = cache_repo.join("summaries").join(format!("{sub_sha}.gz"));
    let summary_label = format!("Flathub summary ({arch})");
    let summary_total_items =
        direct_job_count.saturating_add(flatpak_ids.len().max(1).saturating_mul(4));
    let summary_item_index = if direct_job_count > 0 {
        direct_job_count + 1
    } else {
        0
    };
    download_verified_file(
        client,
        &VerifiedFileRequest {
            urls: &sub_urls,
            cache_dest: &cache_sub_gz,
            verify: VerifyMode::GzipDecompressedSha256 {
                expected: &sub_sha,
                max_uncompressed: MAX_ARCH_SUMMARY_BYTES,
            },
            freshness: CacheFreshness::ContentAddressed,
            magic_ext: None,
            max_bytes: MAX_ARCH_SUMMARY_BYTES as u64,
            cancel_flag,
        },
        |done, total| {
            on_event(OfflineCacheEvent::DownloadingAsset {
                label: summary_label.clone(),
                item_index: summary_item_index,
                item_total: summary_total_items,
                bytes_done: done,
                bytes_total: total.max(done),
            });
        },
    )
    .await?;
    let sub_gz_bytes = read_bounded_meta_file(&cache_sub_gz, MAX_ARCH_SUMMARY_BYTES)?;
    let stage_sub_gz = stage_repo.join("summaries").join(format!("{sub_sha}.gz"));
    total_bytes = total_bytes.saturating_add(link_or_copy(&cache_sub_gz, &stage_sub_gz)?);

    let sub_raw =
        tokio::task::spawn_blocking(move || gunzip_bounded(&sub_gz_bytes, MAX_ARCH_SUMMARY_BYTES))
            .await
            .map_err(|e| std::io::Error::other(e.to_string()))?
            .map_err(|e| {
                DownloadError::Checksum(format!("corrupt Flathub `{sub_sha}.gz` sub-summary: {e}"))
            })?;
    let arch_refs = parse_arch_summary(&sub_raw).map_err(|e| {
        DownloadError::Checksum(format!("failed to parse Flathub `{arch}` summary: {e}"))
    })?;

    let (resolved_refs, online_only_apps) =
        resolve_transitive_ostree_refs(&arch_refs, flatpak_ids, arch, gaming_ready)?;

    let total_items = direct_job_count + resolved_refs.len();

    for (r_idx, ref_entry) in resolved_refs.iter().enumerate() {
        if !is_safe_ostree_ref(&ref_entry.ref_name) {
            return Err(DownloadError::Checksum(format!(
                "refused unsafe OSTree ref `{}`",
                ref_entry.ref_name
            )));
        }
        let item_no = direct_job_count + r_idx + 1;
        let commit_hex = &ref_entry.commit_sha256;
        let (c0, c1) = (&commit_hex[..2], &commit_hex[2..]);

        // 1. `.commitmeta`
        let cmeta_rel = format!("objects/{c0}/{c1}.commitmeta");
        let cmeta_urls: Vec<String> = fh_mirrors
            .iter()
            .map(|m| format!("{}/{cmeta_rel}", m.trim_end_matches('/')))
            .collect();
        let cache_cmeta = cache_repo.join(&cmeta_rel);
        download_verified_file(
            client,
            &VerifiedFileRequest {
                urls: &cmeta_urls,
                cache_dest: &cache_cmeta,
                verify: VerifyMode::None,
                freshness: CacheFreshness::ContentAddressed,
                magic_ext: None,
                max_bytes: MAX_OSTREE_META_BYTES as u64,
                cancel_flag,
            },
            |_, _| {},
        )
        .await?;
        ensure_bounded_meta_len(&cache_cmeta, MAX_OSTREE_META_BYTES)?;
        total_bytes =
            total_bytes.saturating_add(link_or_copy(&cache_cmeta, &stage_repo.join(&cmeta_rel))?);

        // 2. `.index` + from-scratch `superblock`
        let (d0, d1) = ostree_delta_key(&ref_entry.commit_bytes);
        let didx_rel = format!("delta-indexes/{d0}/{d1}.index");
        let didx_urls: Vec<String> = fh_mirrors
            .iter()
            .map(|m| format!("{}/{didx_rel}", m.trim_end_matches('/')))
            .collect();
        let cache_didx = cache_repo.join(&didx_rel);
        download_verified_file(
            client,
            &VerifiedFileRequest {
                urls: &didx_urls,
                cache_dest: &cache_didx,
                verify: VerifyMode::None,
                freshness: CacheFreshness::ContentAddressed,
                magic_ext: None,
                max_bytes: MAX_OSTREE_META_BYTES as u64,
                cancel_flag,
            },
            |_, _| {},
        )
        .await?;
        let didx_bytes = read_bounded_meta_file(&cache_didx, MAX_OSTREE_META_BYTES)?;
        total_bytes =
            total_bytes.saturating_add(link_or_copy(&cache_didx, &stage_repo.join(&didx_rel))?);

        let sb_expected_sha = parse_delta_index_from_scratch(&didx_bytes, commit_hex)
            .map_err(|e| DownloadError::Checksum(format!("bad delta index `{didx_rel}`: {e}")))?
            .ok_or_else(|| {
                DownloadError::AllMirrorsFailed(format!(
                    "Flathub delta index `{didx_rel}` has no from-scratch delta for `{}`",
                    ref_entry.ref_name
                ))
            })?;

        let sb_rel = format!("deltas/{d0}/{d1}/superblock");
        let sb_urls: Vec<String> = fh_mirrors
            .iter()
            .map(|m| format!("{}/{sb_rel}", m.trim_end_matches('/')))
            .collect();
        let cache_sb = cache_repo.join(&sb_rel);
        download_verified_file(
            client,
            &VerifiedFileRequest {
                urls: &sb_urls,
                cache_dest: &cache_sb,
                verify: VerifyMode::RawSha256(&sb_expected_sha),
                freshness: CacheFreshness::ContentAddressed,
                magic_ext: None,
                max_bytes: MAX_OSTREE_META_BYTES as u64,
                cancel_flag,
            },
            |_, _| {},
        )
        .await?;
        let sb_bytes = read_bounded_meta_file(&cache_sb, MAX_OSTREE_META_BYTES)?;
        total_bytes =
            total_bytes.saturating_add(link_or_copy(&cache_sb, &stage_repo.join(&sb_rel))?);

        let parsed_sb = parse_delta_superblock(&sb_bytes)
            .map_err(|e| DownloadError::Checksum(format!("invalid superblock `{sb_rel}`: {e}")))?;
        if !parsed_sb.from_csum.is_empty() || parsed_sb.to_csum != ref_entry.commit_bytes {
            return Err(DownloadError::Checksum(format!(
                "superblock `{sb_rel}` target commit does not match `{}`",
                ref_entry.ref_name
            )));
        }

        // Verify & persist embedded `.commit` object
        let commit_rel = format!("objects/{c0}/{c1}.commit");
        let cache_commit = cache_repo.join(&commit_rel);
        let embedded_commit_sha = hex::encode(Sha256::digest(&parsed_sb.commit_bytes));
        if embedded_commit_sha.eq_ignore_ascii_case(commit_hex) {
            if let Some(p) = cache_commit.parent() {
                tokio::fs::create_dir_all(p).await?;
            }
            if !cache_commit.is_file() {
                tokio::fs::write(&cache_commit, &parsed_sb.commit_bytes).await?;
            }
        } else {
            let commit_urls: Vec<String> = fh_mirrors
                .iter()
                .map(|m| format!("{}/{commit_rel}", m.trim_end_matches('/')))
                .collect();
            download_verified_file(
                client,
                &VerifiedFileRequest {
                    urls: &commit_urls,
                    cache_dest: &cache_commit,
                    verify: VerifyMode::RawSha256(commit_hex),
                    freshness: CacheFreshness::ContentAddressed,
                    magic_ext: None,
                    max_bytes: MAX_OSTREE_META_BYTES as u64,
                    cancel_flag,
                },
                |_, _| {},
            )
            .await?;
        }
        total_bytes =
            total_bytes.saturating_add(link_or_copy(&cache_commit, &stage_repo.join(&commit_rel))?);

        let ref_total_bytes: u64 = parsed_sb
            .parts
            .iter()
            .map(|p| p.compressed_bytes)
            .sum::<u64>()
            .saturating_add(
                parsed_sb
                    .fallbacks
                    .iter()
                    .map(|f| f.compressed_bytes)
                    .sum::<u64>(),
            )
            .max(1);
        let mut ref_done_bytes = 0u64;

        // 3. Static delta parts `0..N`
        for part in &parsed_sb.parts {
            let part_rel = format!("deltas/{d0}/{d1}/{}", part.index);
            let part_urls: Vec<String> = fh_mirrors
                .iter()
                .map(|m| format!("{}/{part_rel}", m.trim_end_matches('/')))
                .collect();
            let cache_part = cache_repo.join(&part_rel);
            let base_done = ref_done_bytes;
            let lbl = ref_entry.ref_name.clone();
            let (_, part_sz) = download_verified_file(
                client,
                &VerifiedFileRequest {
                    urls: &part_urls,
                    cache_dest: &cache_part,
                    verify: VerifyMode::RawSha256(&part.sha256),
                    freshness: CacheFreshness::ContentAddressed,
                    magic_ext: None,
                    max_bytes: MAX_ASSET_BYTES,
                    cancel_flag,
                },
                |done, _| {
                    on_event(OfflineCacheEvent::DownloadingAsset {
                        label: lbl.clone(),
                        item_index: item_no,
                        item_total: total_items,
                        bytes_done: base_done.saturating_add(done),
                        bytes_total: ref_total_bytes.max(base_done.saturating_add(done)),
                    });
                },
            )
            .await?;
            ref_done_bytes = ref_done_bytes.saturating_add(part_sz);
            total_bytes =
                total_bytes.saturating_add(link_or_copy(&cache_part, &stage_repo.join(&part_rel))?);
        }

        // 4. Fallback large objects
        for fb in &parsed_sb.fallbacks {
            let ext = fb.archive_extension().map_err(DownloadError::Checksum)?;
            let (f0, f1) = (&fb.sha256[..2], &fb.sha256[2..]);
            let fb_rel = format!("objects/{f0}/{f1}.{ext}");
            let fb_urls: Vec<String> = fh_mirrors
                .iter()
                .map(|m| format!("{}/{fb_rel}", m.trim_end_matches('/')))
                .collect();
            let cache_fb = cache_repo.join(&fb_rel);
            let base_done = ref_done_bytes;
            let lbl = ref_entry.ref_name.clone();
            let verify = if ext == "filez" {
                VerifyMode::ArchiveZ2Filez(&fb.sha256)
            } else {
                VerifyMode::RawSha256(&fb.sha256)
            };
            let (_, fb_sz) = download_verified_file(
                client,
                &VerifiedFileRequest {
                    urls: &fb_urls,
                    cache_dest: &cache_fb,
                    verify,
                    freshness: CacheFreshness::ContentAddressed,
                    magic_ext: None,
                    max_bytes: MAX_ASSET_BYTES,
                    cancel_flag,
                },
                |done, _| {
                    on_event(OfflineCacheEvent::DownloadingAsset {
                        label: lbl.clone(),
                        item_index: item_no,
                        item_total: total_items,
                        bytes_done: base_done.saturating_add(done),
                        bytes_total: ref_total_bytes.max(base_done.saturating_add(done)),
                    });
                },
            )
            .await?;
            ref_done_bytes = ref_done_bytes.saturating_add(fb_sz);
            total_bytes =
                total_bytes.saturating_add(link_or_copy(&cache_fb, &stage_repo.join(&fb_rel))?);
        }

        // 5. Write staged refs
        for prefix in [
            PathBuf::from("refs").join("heads"),
            PathBuf::from("refs")
                .join("mirrors")
                .join("org.flathub.Stable"),
        ] {
            write_staged_ostree_ref(&stage_repo, &prefix, &ref_entry.ref_name, commit_hex)?;
        }
        staged_refs.push(ref_entry.ref_name.clone());
    }

    Ok((staged_refs, online_only_apps, total_bytes))
}
