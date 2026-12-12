//! Cross-platform host-side offline package & Flathub OSTree sideload prefetcher (`GFLCACHE`).
//!
//! Eliminates post-install internet downloads on freshly installed Linux systems by downloading
//! selected direct `.deb` / `.rpm` packages and Flathub OSTree `indexed-deltas` (`summary.idx`,
//! `summaries/<sha256>.gz`, `.commit` / `.commitmeta`, `delta-indexes/*.index`, `superblock`,
//! delta parts `0..N`, and fallback `.filez` objects) on the host PC (Windows / macOS / Linux)
//! with mandatory cryptographic SHA-256 & magic-header verification.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use futures::StreamExt;
use gfl_schema::{AppInstaller, RemoteCatalog, UserIntent, region_tags};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::gunzip::gunzip_bounded;
use crate::gvariant::{
    SummaryRefEntry, ostree_delta_key, parse_arch_summary, parse_delta_index_from_scratch,
    parse_delta_superblock, parse_summary_idx,
};
use crate::{DownloadError, is_cancelled, sha256_file};

/// Maximum uncompressed size (`64 MiB`) allowed for `summaries/<arch-sha256>.gz`.
const MAX_ARCH_SUMMARY_BYTES: usize = 64 * 1024 * 1024;
/// Maximum metadata object size (`16 MiB`) for `summary.idx`, `.index`, `superblock`, `.commitmeta`.
const MAX_OSTREE_META_BYTES: usize = 16 * 1024 * 1024;
/// Maximum single direct vendor package / delta part size (`2 GiB`).
const MAX_ASSET_BYTES: u64 = 2 * 1024 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StagedDirectPackage {
    pub app_id: String,
    pub filename: String,
    pub sha256: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfflineCacheManifest {
    pub schema_version: u32,
    pub distro_id: String,
    pub direct_packages: Vec<StagedDirectPackage>,
    pub flatpak_apps: Vec<String>,
    pub ostree_refs: Vec<String>,
    pub total_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OfflineCacheEvent {
    ResolvingFlathubIndex {
        mirror_url: String,
    },
    DownloadingAsset {
        label: String,
        item_index: usize,
        item_total: usize,
        bytes_done: u64,
        bytes_total: u64,
    },
    Completed {
        manifest: OfflineCacheManifest,
    },
}

/// Returns `true` when `intent` selects at least one direct `.deb`/`.rpm` package or Flatpak app
/// eligible for host-side `GFLCACHE` pre-bundling.
pub fn intent_has_offline_bundle_targets(
    intent: &UserIntent,
    catalog: &RemoteCatalog,
) -> Result<bool, DownloadError> {
    let distro = catalog
        .distro(&intent.target.distro_id)
        .map_err(|e| DownloadError::Checksum(e.to_string()))?;
    let resolved = catalog
        .resolve_software_for_distro(intent, distro)
        .map_err(|e| DownloadError::Checksum(e.to_string()))?;
    let has_direct = resolved.native.iter().any(|a| {
        matches!(
            a.installer,
            AppInstaller::DirectDeb { .. } | AppInstaller::DirectRpm { .. }
        )
    });
    Ok(has_direct || !resolved.flatpak_ids.is_empty())
}

fn link_or_copy(src: &Path, dst: &Path) -> std::io::Result<u64> {
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if dst.exists() {
        let _ = std::fs::remove_file(dst);
    }
    if std::fs::hard_link(src, dst).is_ok() {
        return Ok(std::fs::metadata(dst)?.len());
    }
    std::fs::copy(src, dst)
}

fn looks_like_captive_html(prefix: &[u8]) -> bool {
    let s = prefix.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(prefix);
    let trimmed = s.trim_ascii_start();
    (trimmed.len() >= 14 && trimmed[..14].eq_ignore_ascii_case(b"<!doctype html"))
        || (trimmed.len() >= 5 && trimmed[..5].eq_ignore_ascii_case(b"<html"))
}

fn verify_pkg_magic(ext: &str, prefix: &[u8]) -> Result<(), String> {
    match ext {
        "deb" => {
            if prefix.starts_with(b"!<arch>\n") {
                Ok(())
            } else {
                Err("downloaded `.deb` lacks Debian `!<arch>` archive magic header".into())
            }
        }
        "rpm" => {
            if prefix.starts_with(&[0xED, 0xAB, 0xEE, 0xDB]) {
                Ok(())
            } else {
                Err("downloaded `.rpm` lacks RPM `0xEDABEEDB` lead magic header".into())
            }
        }
        _ => Ok(()),
    }
}

async fn fetch_bounded_bytes(
    client: &reqwest::Client,
    url: &str,
    max_bytes: usize,
    cancel_flag: Option<&AtomicBool>,
) -> Result<Vec<u8>, DownloadError> {
    if is_cancelled(cancel_flag) {
        return Err(DownloadError::Cancelled);
    }
    let resp = client
        .get(url)
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| DownloadError::AllMirrorsFailed(format!("{url}: {e}")))?;

    if let Some(cl) = resp.content_length()
        && cl > max_bytes as u64
    {
        return Err(DownloadError::AllMirrorsFailed(format!(
            "{url}: content-length {cl} exceeds {max_bytes}-byte cap"
        )));
    }

    let mut buf = Vec::new();
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        if is_cancelled(cancel_flag) {
            return Err(DownloadError::Cancelled);
        }
        let chunk = chunk.map_err(|e| DownloadError::AllMirrorsFailed(format!("{url}: {e}")))?;
        if buf.len() + chunk.len() > max_bytes {
            return Err(DownloadError::AllMirrorsFailed(format!(
                "{url}: response exceeded {max_bytes}-byte safety cap"
            )));
        }
        buf.extend_from_slice(&chunk);
    }
    if looks_like_captive_html(&buf[..buf.len().min(64)]) {
        return Err(DownloadError::AllMirrorsFailed(format!(
            "{url}: intercepted by an HTML captive portal"
        )));
    }
    Ok(buf)
}

#[allow(clippy::too_many_arguments)]
async fn download_verified_file(
    client: &reqwest::Client,
    urls: &[String],
    cache_dest: &Path,
    expected_sha256: Option<&str>,
    magic_ext: Option<&str>,
    cancel_flag: Option<&AtomicBool>,
    mut on_chunk: impl FnMut(u64, u64),
) -> Result<(String, u64), DownloadError> {
    if is_cancelled(cancel_flag) {
        return Err(DownloadError::Cancelled);
    }

    // Reuse persistent host cache if already valid!
    if cache_dest.is_file()
        && let Ok(meta) = std::fs::metadata(cache_dest)
        && meta.len() > 0
        && let Ok(existing_sha) = sha256_file(cache_dest)
    {
        let sha_ok = expected_sha256.is_none_or(|exp| existing_sha.eq_ignore_ascii_case(exp));
        let magic_ok = if let Some(ext) = magic_ext {
            std::fs::read(cache_dest)
                .ok()
                .is_some_and(|b| verify_pkg_magic(ext, &b[..b.len().min(16)]).is_ok())
        } else {
            true
        };
        if sha_ok && magic_ok {
            on_chunk(meta.len(), meta.len());
            return Ok((existing_sha, meta.len()));
        }
    }

    if let Some(parent) = cache_dest.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let tmp_dest = cache_dest.with_extension(format!("part.{}", std::process::id()));
    let mut errors = Vec::new();

    for url in urls {
        if is_cancelled(cancel_flag) {
            let _ = std::fs::remove_file(&tmp_dest);
            return Err(DownloadError::Cancelled);
        }
        let resp = match client
            .get(url)
            .timeout(Duration::from_secs(60))
            .send()
            .await
        {
            Ok(r) if r.status().is_success() => r,
            Ok(r) => {
                errors.push(format!("{url}: HTTP {}", r.status().as_u16()));
                continue;
            }
            Err(e) => {
                errors.push(format!("{url}: {e}"));
                continue;
            }
        };

        let total = resp.content_length().unwrap_or(0);
        if total > MAX_ASSET_BYTES {
            errors.push(format!("{url}: asset size {total} exceeds 2 GiB cap"));
            continue;
        }

        let mut file = std::fs::File::create(&tmp_dest)?;
        let mut hasher = Sha256::new();
        let mut head_sample = Vec::with_capacity(32);
        let mut written = 0u64;
        let mut stream = resp.bytes_stream();
        let mut stream_err = None;

        while let Some(item) = stream.next().await {
            if is_cancelled(cancel_flag) {
                drop(file);
                let _ = std::fs::remove_file(&tmp_dest);
                return Err(DownloadError::Cancelled);
            }
            match item {
                Ok(chunk) => {
                    written = written.saturating_add(chunk.len() as u64);
                    if written > MAX_ASSET_BYTES {
                        stream_err = Some(format!("{url}: exceeded 2 GiB cap"));
                        break;
                    }
                    if head_sample.len() < 32 {
                        let take = (32 - head_sample.len()).min(chunk.len());
                        head_sample.extend_from_slice(&chunk[..take]);
                    }
                    hasher.update(&chunk);
                    use std::io::Write;
                    if let Err(e) = file.write_all(&chunk) {
                        let _ = std::fs::remove_file(&tmp_dest);
                        return Err(DownloadError::Io(e));
                    }
                    on_chunk(written, total.max(written));
                }
                Err(e) => {
                    stream_err = Some(format!("{url}: {e}"));
                    break;
                }
            }
        }
        drop(file);

        if let Some(err) = stream_err {
            let _ = std::fs::remove_file(&tmp_dest);
            errors.push(err);
            continue;
        }

        if looks_like_captive_html(&head_sample) {
            let _ = std::fs::remove_file(&tmp_dest);
            errors.push(format!("{url}: intercepted by HTML captive portal"));
            continue;
        }
        if let Some(ext) = magic_ext
            && let Err(reason) = verify_pkg_magic(ext, &head_sample)
        {
            let _ = std::fs::remove_file(&tmp_dest);
            errors.push(format!("{url}: {reason}"));
            continue;
        }

        let actual_sha = hex::encode(hasher.finalize());
        if let Some(exp) = expected_sha256
            && !actual_sha.eq_ignore_ascii_case(exp)
        {
            let _ = std::fs::remove_file(&tmp_dest);
            return Err(DownloadError::ChecksumMismatch {
                expected: exp.to_ascii_lowercase(),
                actual: actual_sha,
            });
        }

        std::fs::rename(&tmp_dest, cache_dest)?;
        return Ok((actual_sha, written));
    }

    let _ = std::fs::remove_file(&tmp_dest);
    Err(DownloadError::AllMirrorsFailed(errors.join("; ")))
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
) -> Result<Vec<SummaryRefEntry>, DownloadError> {
    let mut visited = BTreeSet::new();
    let mut ordered = Vec::new();
    let mut queue = VecDeque::new();
    let mut fdo_branches = BTreeSet::new();

    for app_id in app_ids {
        let entry = find_app_ref(arch_refs, app_id, arch).ok_or_else(|| {
            DownloadError::AllMirrorsFailed(format!(
                "Flatpak `{app_id}` ({arch}) not found in Flathub summary"
            ))
        })?;
        if visited.insert(entry.ref_name.clone()) {
            queue.push_back(entry.clone());
        }
    }

    while let Some(cur) = queue.pop_front() {
        if let Some(rt_short) = &cur.required_runtime {
            let rt_ref = format!("runtime/{rt_short}");
            if let Some(rt_entry) = arch_refs.get(&rt_ref)
                && visited.insert(rt_entry.ref_name.clone())
            {
                queue.push_back(rt_entry.clone());
            }
        }

        // Parse INI `[Extension ...]` blocks for `org.freedesktop.Platform.GL.default` version(s)
        // so Mesa drivers needed by KDE/GNOME/Freedesktop runtimes are bundled offline!
        if let Some(ini) = &cur.flatpak_metadata_ini {
            for ext_ref in extract_gl_extension_refs(ini, arch) {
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
            // Pick newest MangoHud branch if only KDE/GNOME runtimes were explicitly listed
            let mh_prefix =
                format!("runtime/org.freedesktop.Platform.VulkanLayer.MangoHud/{arch}/");
            if let Some((_, mh_entry)) = arch_refs.iter().rfind(|(k, _)| k.starts_with(&mh_prefix))
                && visited.insert(mh_entry.ref_name.clone())
            {
                ordered.push(mh_entry.clone());
            }
        } else {
            for br in fdo_branches {
                let mh_ref =
                    format!("runtime/org.freedesktop.Platform.VulkanLayer.MangoHud/{arch}/{br}");
                if let Some(mh_entry) = arch_refs.get(&mh_ref)
                    && visited.insert(mh_entry.ref_name.clone())
                {
                    ordered.push(mh_entry.clone());
                }
            }
        }
    }

    Ok(ordered)
}

fn extract_gl_extension_refs(ini: &str, arch: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_gl = false;
    let mut versions: Vec<String> = Vec::new();

    let flush = |versions: &mut Vec<String>, out: &mut Vec<String>| {
        for v in versions.drain(..) {
            for tok in v.split(';').map(str::trim).filter(|s| !s.is_empty()) {
                out.push(format!(
                    "runtime/org.freedesktop.Platform.GL.default/{arch}/{tok}"
                ));
            }
        }
    };

    for raw in ini.lines() {
        let line = raw.trim();
        if line.starts_with('[') && line.ends_with(']') {
            if in_gl {
                flush(&mut versions, &mut out);
            }
            in_gl = line == "[Extension org.freedesktop.Platform.GL.default]";
            continue;
        }
        if in_gl {
            if let Some(v) = line.strip_prefix("versions=") {
                versions.push(v.trim().to_string());
            } else if let Some(v) = line.strip_prefix("version=") {
                versions.push(v.trim().to_string());
            }
        }
    }
    if in_gl {
        flush(&mut versions, &mut out);
    }
    out
}

fn sanitized_app_id(id: &str) -> String {
    id.chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .collect()
}

/// Prefetch all direct `.deb`/`.rpm` vendor installers and Flathub OSTree static-delta sideload
/// artifacts selected by `intent` into `cache_root` (persistent reusable cache) and materialize a
/// clean per-build USB staging tree inside `stage_dir`:
///
/// - `<stage_dir>/direct/<app_id>.<deb|rpm>`
/// - `<stage_dir>/.ostree/repo/...` (`config`, `summary.idx`, `summary.idx.sig`, `summaries/`,
///   `delta-indexes/`, `deltas/`, `objects/`, `refs/`)
/// - `<stage_dir>/gfl-cache-manifest.json`
pub async fn prefetch_offline_bundle(
    client: &reqwest::Client,
    intent: &UserIntent,
    catalog: &RemoteCatalog,
    cache_root: &Path,
    stage_dir: &Path,
    cancel_flag: Option<&AtomicBool>,
    mut on_event: impl FnMut(OfflineCacheEvent),
) -> Result<OfflineCacheManifest, DownloadError> {
    if is_cancelled(cancel_flag) {
        return Err(DownloadError::Cancelled);
    }

    let distro = catalog
        .distro(&intent.target.distro_id)
        .map_err(|e| DownloadError::Checksum(e.to_string()))?;
    let resolved = catalog
        .resolve_software_for_distro(intent, distro)
        .map_err(|e| DownloadError::Checksum(e.to_string()))?;

    std::fs::create_dir_all(cache_root)?;
    std::fs::create_dir_all(stage_dir)?;

    let mut direct_jobs: Vec<(String, String, &'static str, Option<String>)> = Vec::new();
    for app in &resolved.native {
        match &app.installer {
            AppInstaller::DirectDeb { url, sha256 } => {
                direct_jobs.push((app.id.clone(), url.clone(), "deb", sha256.clone()));
            }
            AppInstaller::DirectRpm { url, sha256 } => {
                direct_jobs.push((app.id.clone(), url.clone(), "rpm", sha256.clone()));
            }
            _ => {}
        }
    }

    let mut total_bytes = 0u64;
    let mut staged_direct = Vec::new();

    // Estimate initial item count (direct packages + flatpaks; refined once OSTree refs resolve).
    let approx_total = (direct_jobs.len() + resolved.flatpak_ids.len()).max(1);

    for (idx, (app_id, url, ext, sha_opt)) in direct_jobs.iter().enumerate() {
        let safe_id = sanitized_app_id(app_id);
        let url_tag = hex::encode(&Sha256::digest(url.as_bytes())[..6]);
        let cache_file = cache_root
            .join("direct")
            .join(format!("{safe_id}-{url_tag}.{ext}"));
        let filename = format!("{safe_id}.{ext}");
        let stage_file = stage_dir.join("direct").join(&filename);

        let label = format!("direct:{filename}");
        let (verified_sha, _) = download_verified_file(
            client,
            std::slice::from_ref(url),
            &cache_file,
            sha_opt.as_deref(),
            Some(ext),
            cancel_flag,
            |done, tot| {
                on_event(OfflineCacheEvent::DownloadingAsset {
                    label: label.clone(),
                    item_index: idx + 1,
                    item_total: approx_total,
                    bytes_done: done,
                    bytes_total: tot,
                });
            },
        )
        .await?;

        let sz = link_or_copy(&cache_file, &stage_file)?;
        total_bytes = total_bytes.saturating_add(sz);
        staged_direct.push(StagedDirectPackage {
            app_id: app_id.clone(),
            filename,
            sha256: verified_sha,
            size_bytes: sz,
        });
    }

    let mut staged_refs = Vec::new();

    if !resolved.flatpak_ids.is_empty() {
        let tags = region_tags(
            intent.localization.region_profile,
            &intent.localization.timezone,
        );
        let fh_pool = catalog
            .pool(distro, &distro.pools.flathub)
            .map_err(|e| DownloadError::Checksum(e.to_string()))?;

        let mut fh_mirrors: Vec<String> = if intent.mirrors.flathub.is_empty() {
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

        let arch = "x86_64";
        let mut active_idx_bytes = None;
        let mut active_idx_sig = None;
        let mut x86_digest = None;
        let mut mirror_errs = Vec::new();

        for m in &fh_mirrors {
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
                            x86_digest = Some(d.clone());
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

        let (idx_bytes, idx_sig, sub_sha) = match (active_idx_bytes, active_idx_sig, x86_digest) {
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
        std::fs::create_dir_all(stage_repo.join("summaries"))?;
        std::fs::create_dir_all(stage_repo.join("objects"))?;
        std::fs::create_dir_all(stage_repo.join("deltas"))?;
        std::fs::create_dir_all(stage_repo.join("delta-indexes"))?;

        let repo_cfg = "[core]\nrepo_version=1\nmode=archive-z2\ncollection-id=org.flathub.Stable\nmin-free-space-percent=1\nindexed-deltas=true\n";
        std::fs::write(stage_repo.join("config"), repo_cfg.as_bytes())?;
        std::fs::write(stage_repo.join("summary.idx"), &idx_bytes)?;
        std::fs::write(stage_repo.join("summary.idx.sig"), &idx_sig)?;
        total_bytes =
            total_bytes.saturating_add((repo_cfg.len() + idx_bytes.len() + idx_sig.len()) as u64);

        // Fetch SHA-256-verified `summaries/<sub_sha>.gz`
        let sub_urls: Vec<String> = fh_mirrors
            .iter()
            .map(|m| format!("{}/summaries/{sub_sha}.gz", m.trim_end_matches('/')))
            .collect();
        let cache_sub_gz = cache_repo.join("summaries").join(format!("{sub_sha}.gz"));
        download_verified_file(
            client,
            &sub_urls,
            &cache_sub_gz,
            Some(&sub_sha),
            None,
            cancel_flag,
            |_, _| {},
        )
        .await?;
        let stage_sub_gz = stage_repo.join("summaries").join(format!("{sub_sha}.gz"));
        total_bytes = total_bytes.saturating_add(link_or_copy(&cache_sub_gz, &stage_sub_gz)?);

        let sub_gz_bytes = std::fs::read(&cache_sub_gz)?;
        let sub_raw = gunzip_bounded(&sub_gz_bytes, MAX_ARCH_SUMMARY_BYTES).map_err(|e| {
            DownloadError::Checksum(format!("corrupt Flathub `{sub_sha}.gz` sub-summary: {e}"))
        })?;
        let arch_refs = parse_arch_summary(&sub_raw).map_err(|e| {
            DownloadError::Checksum(format!("failed to parse Flathub `{arch}` summary: {e}"))
        })?;

        let resolved_refs = resolve_transitive_ostree_refs(
            &arch_refs,
            &resolved.flatpak_ids,
            arch,
            resolved.gaming_ready,
        )?;

        let total_items = direct_jobs.len() + resolved_refs.len();

        for (r_idx, ref_entry) in resolved_refs.iter().enumerate() {
            let item_no = direct_jobs.len() + r_idx + 1;
            let commit_hex = &ref_entry.commit_sha256;
            let (c0, c1) = (&commit_hex[..2], &commit_hex[2..]);

            // 1. `.commitmeta` (detached GPG signature & metadata for this commit)
            let cmeta_rel = format!("objects/{c0}/{c1}.commitmeta");
            let cmeta_urls: Vec<String> = fh_mirrors
                .iter()
                .map(|m| format!("{}/{cmeta_rel}", m.trim_end_matches('/')))
                .collect();
            let cache_cmeta = cache_repo.join(&cmeta_rel);
            download_verified_file(
                client,
                &cmeta_urls,
                &cache_cmeta,
                None,
                None,
                cancel_flag,
                |_, _| {},
            )
            .await?;
            total_bytes = total_bytes
                .saturating_add(link_or_copy(&cache_cmeta, &stage_repo.join(&cmeta_rel))?);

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
                &didx_urls,
                &cache_didx,
                None,
                None,
                cancel_flag,
                |_, _| {},
            )
            .await?;
            total_bytes =
                total_bytes.saturating_add(link_or_copy(&cache_didx, &stage_repo.join(&didx_rel))?);

            let didx_bytes = std::fs::read(&cache_didx)?;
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
                &sb_urls,
                &cache_sb,
                Some(&sb_expected_sha),
                None,
                cancel_flag,
                |_, _| {},
            )
            .await?;
            total_bytes =
                total_bytes.saturating_add(link_or_copy(&cache_sb, &stage_repo.join(&sb_rel))?);

            let sb_bytes = std::fs::read(&cache_sb)?;
            let parsed_sb = parse_delta_superblock(&sb_bytes).map_err(|e| {
                DownloadError::Checksum(format!("invalid superblock `{sb_rel}`: {e}"))
            })?;

            // Verify & persist embedded `.commit` object (`objects/<c0>/<c1>.commit`)
            let commit_rel = format!("objects/{c0}/{c1}.commit");
            let cache_commit = cache_repo.join(&commit_rel);
            let embedded_commit_sha = hex::encode(Sha256::digest(&parsed_sb.commit_bytes));
            if embedded_commit_sha.eq_ignore_ascii_case(commit_hex) {
                if let Some(p) = cache_commit.parent() {
                    std::fs::create_dir_all(p)?;
                }
                if !cache_commit.is_file() {
                    std::fs::write(&cache_commit, &parsed_sb.commit_bytes)?;
                }
            } else {
                let commit_urls: Vec<String> = fh_mirrors
                    .iter()
                    .map(|m| format!("{}/{commit_rel}", m.trim_end_matches('/')))
                    .collect();
                download_verified_file(
                    client,
                    &commit_urls,
                    &cache_commit,
                    Some(commit_hex),
                    None,
                    cancel_flag,
                    |_, _| {},
                )
                .await?;
            }
            total_bytes = total_bytes
                .saturating_add(link_or_copy(&cache_commit, &stage_repo.join(&commit_rel))?);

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
                    &part_urls,
                    &cache_part,
                    Some(&part.sha256),
                    None,
                    cancel_flag,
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
                total_bytes = total_bytes
                    .saturating_add(link_or_copy(&cache_part, &stage_repo.join(&part_rel))?);
            }

            // 4. Fallback large objects (`objects/<f0>/<f1>.filez`)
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
                let (_, fb_sz) = download_verified_file(
                    client,
                    &fb_urls,
                    &cache_fb,
                    Some(&fb.sha256),
                    None,
                    cancel_flag,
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

            // 5. Write both `refs/heads/<ref>` and `refs/mirrors/org.flathub.Stable/<ref>`
            for prefix in [
                PathBuf::from("refs").join("heads"),
                PathBuf::from("refs")
                    .join("mirrors")
                    .join("org.flathub.Stable"),
            ] {
                let ref_file = stage_repo.join(prefix).join(&ref_entry.ref_name);
                if let Some(p) = ref_file.parent() {
                    std::fs::create_dir_all(p)?;
                }
                std::fs::write(&ref_file, format!("{commit_hex}\n").as_bytes())?;
            }
            staged_refs.push(ref_entry.ref_name.clone());
        }
    }

    let manifest = OfflineCacheManifest {
        schema_version: 1,
        distro_id: distro.id.clone(),
        direct_packages: staged_direct,
        flatpak_apps: resolved.flatpak_ids,
        ostree_refs: staged_refs,
        total_bytes,
    };

    let manifest_json =
        serde_json::to_vec_pretty(&manifest).map_err(|e| DownloadError::Checksum(e.to_string()))?;
    std::fs::write(stage_dir.join("gfl-cache-manifest.json"), &manifest_json)?;

    on_event(OfflineCacheEvent::Completed {
        manifest: manifest.clone(),
    });
    Ok(manifest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gfl_testkit::{MockServer, Route};

    #[tokio::test]
    async fn prefetches_direct_deb_and_transitive_flathub_ostree_static_deltas() {
        let summary_idx = hex::decode("7838365f3634000083761822d84728a0928ea6a5f9b82819d72e71f7bfbc906d4d772be1a5268af620072a00000000002b").unwrap();
        let arch_gz = hex::decode("1f8b08000000000002034b2c28d0cf2f4ad72bcb4c49cdcf49ccd30bf371d6afb0308b3733d12f2e494cca496500834b2c105af2cfa4922bbda181dc17febfcaf658bbbc3478b94d975f959f65e874e9a7cc9b3b2a12f552124b12195220ca198ca074b46341414e66726249667e5e2c575e626eaa2dbab55c45a57925995089b4a2d4d494d4e2ec92fc02bd809cc492b4fca25c98bb8c4cf40c2cb81818344a4a8a35398a349481e643f5ea13a517a85e4f0ce2aef9015357735e3c38a36f86d23b8770b577abf2db0cb5db5c1c9de66486f9f2efa886f9e704d41f307f4507412c44f20b366be1aef4d0d03bca90cdc890cf0800b835c4a072010000").unwrap();
        let arch_gz_sha = "83761822d84728a0928ea6a5f9b82819d72e71f7bfbc906d4d772be1a5268af6";
        let didx_app = hex::decode("6f73747265652e7374617469632d64656c746173000000003139666339323734643438643535353130626430666665613662343861646137373535336137336338613465376134653339353539373162653530336233383800000000000000000347151ca3ae59953661b2e5555275d8c76f1bfe9aa35475ef829fe45be0b903006179416c00617b73767d158c").unwrap();
        let didx_rt = hex::decode("6f73747265652e7374617469632d64656c746173000000003966353039356162303964316331393838653938323265653430353732366565616136663836333132623836343434313432396336393536346430666238376200000000000000001bc07eaf4e31f4157afd584df307279ad129279e9a19a77eaf6582066621d5e3006179416c00617b73767d158c").unwrap();
        let sb_app = hex::decode("000000006553f10019fc9274d48d55510bd0ffea6b48ada77553a73c8a4e7a4e3955971be503b3884f53545245455f434f4d4d49545f4150505f564c435f5041594c4f41445f3031000000006e030f978ceeb64a026d23bd66545e55099e0ddf63509926c3825849561a7b1500000000000000000000002300000000000004006f7073243c000000016fdc402fa07d58e5d6fc6e25aa3e8796f7a81b18c5527cebb1a21eed105bab8700000000000000000000000000002100000000000008002139854848280800").unwrap();
        let sb_rt = hex::decode("000000006553f1009f5095ab09d1c1988e9822ee405726eeaa6f86312b864441429c69564d0fb87b4f53545245455f434f4d4d49545f46444f5f52554e54494d455f323430385f31000000006e030f978ceeb64a026d23bd66545e55099e0ddf63509926c3825849561a7b1500000000000000000000002300000000000002006f7073243c000000854848280800").unwrap();

        let app_c_hex = "19fc9274d48d55510bd0ffea6b48ada77553a73c8a4e7a4e3955971be503b388";
        let rt_c_hex = "9f5095ab09d1c1988e9822ee405726eeaa6f86312b864441429c69564d0fb87b";
        let mut app_c_arr = [0u8; 32];
        app_c_arr.copy_from_slice(&hex::decode(app_c_hex).unwrap());
        let mut rt_c_arr = [0u8; 32];
        rt_c_arr.copy_from_slice(&hex::decode(rt_c_hex).unwrap());
        let (da0, da1) = ostree_delta_key(&app_c_arr);
        let (dr0, dr1) = ostree_delta_key(&rt_c_arr);

        let part0 = b"DELTA_PART_0_COMPRESSED_DATA_STREAM".to_vec();
        let fb0 = b"FALLBACK_FILEZ_LARGE_ASSET_STREAM".to_vec();
        let fb0_hex = "6fdc402fa07d58e5d6fc6e25aa3e8796f7a81b18c5527cebb1a21eed105bab87";
        let fake_deb =
            b"!<arch>\ndebian-binary   1700000000  0     0     100644  4         `\n2.0\n".to_vec();

        let routes: Vec<(String, Route)> = vec![
            ("/pkgs/chrome.deb".into(), Route::ok(fake_deb.clone())),
            ("/flathub/summary.idx".into(), Route::ok(summary_idx)),
            (
                "/flathub/summary.idx.sig".into(),
                Route::ok(b"FAKE_GPG_SIG".to_vec()),
            ),
            (
                format!("/flathub/summaries/{arch_gz_sha}.gz"),
                Route::ok(arch_gz),
            ),
            (
                format!(
                    "/flathub/objects/{}/{}.commitmeta",
                    &app_c_hex[..2],
                    &app_c_hex[2..]
                ),
                Route::ok(b"CMETA_APP".to_vec()),
            ),
            (
                format!(
                    "/flathub/objects/{}/{}.commitmeta",
                    &rt_c_hex[..2],
                    &rt_c_hex[2..]
                ),
                Route::ok(b"CMETA_RT".to_vec()),
            ),
            (
                format!("/flathub/delta-indexes/{da0}/{da1}.index"),
                Route::ok(didx_app),
            ),
            (
                format!("/flathub/delta-indexes/{dr0}/{dr1}.index"),
                Route::ok(didx_rt),
            ),
            (
                format!("/flathub/deltas/{da0}/{da1}/superblock"),
                Route::ok(sb_app),
            ),
            (
                format!("/flathub/deltas/{dr0}/{dr1}/superblock"),
                Route::ok(sb_rt),
            ),
            (
                format!("/flathub/deltas/{da0}/{da1}/0"),
                Route::ok(part0.clone()),
            ),
            (format!("/flathub/deltas/{dr0}/{dr1}/0"), Route::ok(part0)),
            (
                format!("/flathub/objects/{}/{}.filez", &fb0_hex[..2], &fb0_hex[2..]),
                Route::ok(fb0),
            ),
        ];

        let leaked: Vec<(&'static str, Route)> = routes
            .into_iter()
            .map(|(k, v)| (&*Box::leak(k.into_boxed_str()), v))
            .collect();
        let srv = MockServer::start(leaked).await;

        let mut cat: RemoteCatalog =
            serde_json::from_str(include_str!("../../../catalog/catalog.v1.json")).unwrap();
        // Point chrome direct_deb & flathub official mirror at our local mock server
        for app in &mut cat.curated_apps {
            if app.id == "chrome" {
                app.installers.insert(
                    gfl_schema::DistroFamily::Ubuntu,
                    AppInstaller::DirectDeb {
                        url: srv.url("/pkgs/chrome.deb"),
                        sha256: None,
                    },
                );
            }
        }
        let fh_pool = cat.mirror_pools.get_mut("flathub").unwrap();
        fh_pool.mirrors = vec![gfl_schema::MirrorEntry {
            id: "official".into(),
            name: "Mock Flathub".into(),
            regions: vec!["global".into()],
            base_url: srv.url("/flathub"),
            official: true,
        }];

        let intent = UserIntent {
            schema_version: gfl_schema::SCHEMA_VERSION,
            target: gfl_schema::TargetConfig {
                distro_id: "ubuntu-26.04-lts-desktop".into(),
                safety_mode: gfl_schema::SafetyMode::InteractiveStorage,
                include_live_entry: true,
            },
            identity: gfl_schema::IdentityConfig {
                display_name: "Alex".into(),
                username: "alex".into(),
                password_sha512: gfl_schema::hash_password_sha512("correct-horse").unwrap(),
                hostname: "alex-pc".into(),
                auto_login: false,
                ssh_authorized_keys: Vec::new(),
                enable_ssh_server: false,
            },
            localization: gfl_schema::LocalizationConfig {
                locale: "en_US.UTF-8".into(),
                timezone: "UTC".into(),
                keyboard_layout: "us".into(),
                keyboard_variant: None,
                region_profile: gfl_schema::RegionProfile::Global,
            },
            network: Default::default(),
            mirrors: gfl_schema::MirrorSelection {
                flathub: vec![srv.url("/flathub")],
                ..Default::default()
            },
            experience: Default::default(),
            software: gfl_schema::SoftwareSelection {
                preset_ids: Vec::new(),
                curated_ids: vec!["chrome".into()],
                flatpak_ids: vec!["org.videolan.VLC".into()],
            },
            output: gfl_schema::OutputConfig {
                bundle_offline_packages: true,
                ..Default::default()
            },
        };

        let tmp = tempfile::tempdir().unwrap();
        let cache_dir = tmp.path().join("cache");
        let stage_dir = tmp.path().join("stage");
        let client = reqwest::Client::new();
        let mut events = Vec::new();

        let manifest =
            prefetch_offline_bundle(&client, &intent, &cat, &cache_dir, &stage_dir, None, |ev| {
                events.push(ev)
            })
            .await
            .unwrap();

        assert_eq!(manifest.direct_packages.len(), 1);
        assert_eq!(manifest.direct_packages[0].filename, "chrome.deb");
        assert!(stage_dir.join("direct/chrome.deb").is_file());
        assert_eq!(
            manifest.ostree_refs,
            vec![
                "app/org.videolan.VLC/x86_64/stable".to_string(),
                "runtime/org.freedesktop.Platform/x86_64/24.08".to_string(),
            ]
        );
        assert!(stage_dir.join(".ostree/repo/summary.idx").is_file());
        assert!(stage_dir.join(".ostree/repo/summary.idx.sig").is_file());
        assert!(
            stage_dir
                .join(".ostree/repo/refs/mirrors/org.flathub.Stable/app/org.videolan.VLC/x86_64/stable")
                .is_file()
        );
        assert!(
            stage_dir
                .join(".ostree/repo/refs/mirrors/org.flathub.Stable/runtime/org.freedesktop.Platform/x86_64/24.08")
                .is_file()
        );
        assert!(!events.is_empty());
    }
}
