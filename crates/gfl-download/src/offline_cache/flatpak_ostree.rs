//! Pure-Rust Flathub OSTree (`archive-z2` + `indexed-deltas`) host-side offline prefetcher.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use flate2::read::{DeflateDecoder, MultiGzDecoder};
use futures::stream::{self, StreamExt};
use gfl_http::{is_captive_html, response_content_type};
use gfl_schema::{DistroSpec, RemoteCatalog, UserIntent, region_tags};
use sha2::{Digest, Sha256};

use super::direct::{
    CacheFreshness, VerifiedFileRequest, VerifyMode, download_verified_file, fetch_bounded_bytes,
    link_or_copy, temp_part_path,
};
use super::{
    MAX_ARCH_SUMMARY_BYTES, MAX_ASSET_BYTES, MAX_FILEZ_HEADER_BYTES, MAX_OSTREE_META_BYTES,
    OfflineCacheEvent,
};
use crate::DownloadError;
use crate::gvariant::{
    FieldSpec, SummaryRefEntry, encode_tuple, extract_ostree_gpgsigs, is_safe_ostree_ref,
    ostree_delta_key, parse_arch_summary, parse_delta_index_from_scratch, parse_delta_superblock,
    parse_summary_idx, split_tuple,
};
use crate::openpgp::flathub_ostree_keyring;

fn is_loopback_test_mirror(url: &str) -> bool {
    url.starts_with("http://127.0.0.1")
        || url.starts_with("http://localhost")
        || url.starts_with("http://[::1]")
}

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

/// Normalize a distro catalog architecture (`amd64` / `x86_64`, `arm64` / `aarch64`)
/// into its canonical OSTree / Flathub architecture key.
pub fn ostree_arch_for_distro(distro_arch: &str) -> &str {
    match distro_arch {
        "amd64" | "x86_64" => "x86_64",
        "arm64" | "aarch64" => "aarch64",
        other => other,
    }
}

/// Extract the branch segment (4th `/`-separated segment) from a canonical 4-segment OSTree ref.
fn ostree_ref_branch(ref_name: &str) -> &str {
    ref_name.rsplit('/').next().unwrap_or("")
}

/// Numeric-aware semantic ordering for Flathub OSTree branches:
/// - `"stable"` always ranks highest;
/// - pure dotted numeric mainline branches (`6.11`, `26.08`, `51`) outrank suffixed branches
///   (`26.08-extra`, `26.08extra`) and prerelease/dev branches (`beta`, `master`, `26.08-beta`);
/// - within the same tier, numeric segments are compared numerically (`6.11 > 6.9`, `26.08 > 25.08`).
pub(super) fn compare_ostree_branches(a: &str, b: &str) -> Ordering {
    fn branch_tier(br: &str) -> u8 {
        if br == "stable" {
            return 3;
        }
        let lower = br.to_ascii_lowercase();
        let is_prerelease = ["beta", "alpha", "master", "nightly", "devel", "test"]
            .iter()
            .any(|tok| lower.contains(tok))
            || lower.contains("-rc")
            || lower.contains(".rc");
        let is_pure_dotted_numeric = !br.is_empty()
            && br
                .split('.')
                .all(|seg| !seg.is_empty() && seg.bytes().all(|c| c.is_ascii_digit()));
        if is_pure_dotted_numeric {
            2
        } else if !is_prerelease && br.bytes().next().is_some_and(|c| c.is_ascii_digit()) {
            1
        } else {
            0
        }
    }

    fn numeric_tuple(br: &str) -> Vec<u64> {
        let mut nums = Vec::new();
        let mut cur: Option<u64> = None;
        for b in br.bytes() {
            if b.is_ascii_digit() {
                let d = u64::from(b - b'0');
                cur = Some(cur.unwrap_or(0).saturating_mul(10).saturating_add(d));
            } else if let Some(val) = cur.take() {
                nums.push(val);
            }
        }
        if let Some(val) = cur {
            nums.push(val);
        }
        nums
    }

    branch_tier(a)
        .cmp(&branch_tier(b))
        .then_with(|| numeric_tuple(a).cmp(&numeric_tuple(b)))
        .then_with(|| a.cmp(b))
}

/// Find a Flathub OSTree ref for `id` on `arch`, supporting both `app/` and `runtime/` refs
/// (such as Fcitx5 language addons `runtime/org.fcitx.Fcitx5.Addon.ChineseAddons/<arch>/stable`).
///
/// Precedence:
/// 1. Exact `app/{id}/{arch}/stable`
/// 2. Exact `runtime/{id}/{arch}/stable`
/// 3. Highest semantic branch under `app/{id}/{arch}/`
/// 4. Highest semantic branch under `runtime/{id}/{arch}/`
pub(super) fn find_ostree_ref<'a>(
    refs: &'a BTreeMap<String, SummaryRefEntry>,
    id: &str,
    arch: &str,
) -> Option<&'a SummaryRefEntry> {
    let stable_app = format!("app/{id}/{arch}/stable");
    if let Some(e) = refs.get(&stable_app) {
        return Some(e);
    }
    let stable_rt = format!("runtime/{id}/{arch}/stable");
    if let Some(e) = refs.get(&stable_rt) {
        return Some(e);
    }
    for kind in ["app", "runtime"] {
        let prefix = format!("{kind}/{id}/{arch}/");
        let best = refs
            .iter()
            .filter(|(k, _)| k.starts_with(&prefix))
            .max_by(|(ka, _), (kb, _)| {
                compare_ostree_branches(ostree_ref_branch(ka), ostree_ref_branch(kb))
            })
            .map(|(_, v)| v);
        if best.is_some() {
            return best;
        }
    }
    None
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RefRole {
    /// Explicitly requested top-level Flatpak ID (app or runtime extension such as Fcitx5 addons).
    RootRequested,
    /// Transitive runtime or ExtensionOf host required by a selected node.
    RuntimeDependency,
    /// Auto-selected runtime extension (e.g. `GL.default`); MUST NOT pull its base `org.freedesktop.Platform`.
    TransitiveExtension,
}

/// Extract matching GL & MangoHud runtime extension refs from the arch summary for all selected
/// apps/addons/runtimes so Wayland/Mesa hardware acceleration, Fcitx5 addons, and Vulkan overlays
/// work 100% offline without dragging in redundant base platforms.
pub(super) fn resolve_transitive_ostree_refs(
    arch_refs: &BTreeMap<String, SummaryRefEntry>,
    app_ids: &[String],
    arch: &str,
    include_mangohud: bool,
    include_ffmpeg_full: bool,
) -> Result<(Vec<SummaryRefEntry>, Vec<String>), DownloadError> {
    let mut visited = BTreeSet::new();
    let mut ordered = Vec::new();
    let mut queue: VecDeque<(SummaryRefEntry, RefRole)> = VecDeque::new();
    let mut fdo_branches = BTreeSet::new();
    let mut online_only_apps = Vec::new();

    for app_id in app_ids {
        let entry = find_ostree_ref(arch_refs, app_id, arch).ok_or_else(|| {
            DownloadError::OstreeResolution(format!(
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
            queue.push_back((entry.clone(), RefRole::RootRequested));
        }
    }

    while let Some((cur, role)) = queue.pop_front() {
        if !is_safe_ostree_ref(&cur.ref_name) {
            return Err(DownloadError::Checksum(format!(
                "unsafe OSTree ref `{}` in dependency graph",
                cur.ref_name
            )));
        }

        // Only expand `required_runtime` and GL/VulkanLayer extensions for RootRequested &
        // RuntimeDependency nodes — NEVER for TransitiveExtension (e.g. `GL.default`), which
        // otherwise drags in ~197 MiB of redundant `org.freedesktop.Platform`.
        if !matches!(role, RefRole::TransitiveExtension) {
            if let Some(rt_short) = &cur.required_runtime {
                let rt_ref = format!("runtime/{rt_short}");
                if !is_safe_ostree_ref(&rt_ref) {
                    return Err(DownloadError::Checksum(format!(
                        "unsafe OSTree runtime ref `{rt_ref}` in xa.data"
                    )));
                }
                let rt_entry = arch_refs.get(&rt_ref).ok_or_else(|| {
                    DownloadError::OstreeResolution(format!(
                        "required runtime `{rt_ref}` for `{}` not found in Flathub summary",
                        cur.ref_name
                    ))
                })?;
                if visited.insert(rt_entry.ref_name.clone()) {
                    queue.push_back((rt_entry.clone(), RefRole::RuntimeDependency));
                }
            }

            if let Some(ini) = &cur.flatpak_metadata_ini {
                for ext_ref in extract_gl_extension_refs(ini, arch)? {
                    if let Some(ext_entry) = arch_refs.get(&ext_ref)
                        && visited.insert(ext_entry.ref_name.clone())
                    {
                        queue.push_back((ext_entry.clone(), RefRole::TransitiveExtension));
                    }
                }
                for vl_br in extract_vulkan_layer_branches(ini, arch)? {
                    fdo_branches.insert(vl_br);
                }
            }
        }

        // Only expand `[ExtensionOf]` targets for explicitly requested root extensions
        // (e.g. `runtime/org.fcitx.Fcitx5.Addon.ChineseAddons`), never for transitive extensions.
        if matches!(role, RefRole::RootRequested) {
            if let Some(host_ref) = &cur.extension_of_ref {
                if !is_safe_ostree_ref(host_ref) {
                    return Err(DownloadError::Checksum(format!(
                        "unsafe OSTree ExtensionOf ref `{host_ref}` in xa.data"
                    )));
                }
                let host_entry = arch_refs.get(host_ref).ok_or_else(|| {
                    DownloadError::OstreeResolution(format!(
                        "ExtensionOf ref `{host_ref}` for `{}` not found in Flathub summary",
                        cur.ref_name
                    ))
                })?;
                if visited.insert(host_entry.ref_name.clone()) {
                    queue.push_back((host_entry.clone(), RefRole::RuntimeDependency));
                }
            }
            if let Some(host_rt_short) = &cur.extension_of_runtime {
                let host_rt_ref = format!("runtime/{host_rt_short}");
                if !is_safe_ostree_ref(&host_rt_ref) {
                    return Err(DownloadError::Checksum(format!(
                        "unsafe OSTree ExtensionOf runtime `{host_rt_ref}` in xa.data"
                    )));
                }
                let host_rt_entry = arch_refs.get(&host_rt_ref).ok_or_else(|| {
                    DownloadError::OstreeResolution(format!(
                        "ExtensionOf runtime `{host_rt_ref}` for `{}` not found in Flathub summary",
                        cur.ref_name
                    ))
                })?;
                if visited.insert(host_rt_entry.ref_name.clone()) {
                    queue.push_back((host_rt_entry.clone(), RefRole::RuntimeDependency));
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

    if include_ffmpeg_full {
        for br in &fdo_branches {
            let ff_ref = format!("runtime/org.freedesktop.Platform.ffmpeg-full/{arch}/{br}");
            if is_safe_ostree_ref(&ff_ref)
                && let Some(ff_entry) = arch_refs.get(&ff_ref)
                && visited.insert(ff_entry.ref_name.clone())
            {
                ordered.push(ff_entry.clone());
            }
        }
    }

    if include_mangohud {
        if fdo_branches.is_empty() {
            let mh_prefix =
                format!("runtime/org.freedesktop.Platform.VulkanLayer.MangoHud/{arch}/");
            if let Some((_, mh_entry)) = arch_refs
                .iter()
                .filter(|(k, _)| k.starts_with(&mh_prefix))
                .max_by(|(ka, _), (kb, _)| {
                    compare_ostree_branches(ostree_ref_branch(ka), ostree_ref_branch(kb))
                })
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

/// Extract `org.freedesktop.Platform.VulkanLayer` version branches declared by a runtime INI
/// (e.g. `org.kde.Platform/6.11` declares `version=25.08`; `org.gnome.Platform/51` declares `26.08`)
/// so KDE/GNOME-only bundles still resolve matching MangoHud branches without pulling `org.freedesktop.Platform`.
pub(super) fn extract_vulkan_layer_branches(
    ini: &str,
    arch: &str,
) -> Result<Vec<String>, DownloadError> {
    let mut out = Vec::new();
    let mut in_vl = false;
    for raw in ini.lines() {
        let line = raw.trim();
        if line.starts_with('[') && line.ends_with(']') {
            in_vl = line == "[Extension org.freedesktop.Platform.VulkanLayer]";
            continue;
        }
        if in_vl
            && let Some((k, v)) = line.split_once('=')
            && matches!(k.trim(), "version" | "versions")
        {
            for tok in v.trim().split(';').map(str::trim).filter(|s| !s.is_empty()) {
                let probe_ref =
                    format!("runtime/org.freedesktop.Platform.VulkanLayer.MangoHud/{arch}/{tok}");
                if !is_safe_ostree_ref(&probe_ref) {
                    return Err(DownloadError::Checksum(format!(
                        "unsafe OSTree VulkanLayer branch `{tok}` in xa.data"
                    )));
                }
                if !out.iter().any(|b| b == tok) {
                    out.push(tok.to_string());
                }
            }
        }
    }
    Ok(out)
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
    pub needs_ffmpeg_full: bool,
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
        needs_ffmpeg_full,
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
            (Ok(idx_b), Ok(sig_b)) => {
                // Verify real Flathub mirrors cryptographically against the pinned Flathub GPG key
                // before trusting any OSTree summary digest (skip only for localhost mock tests).
                let sig_ok = if is_loopback_test_mirror(m) {
                    Ok(())
                } else {
                    extract_ostree_gpgsigs(&sig_b)
                        .map_err(DownloadError::Checksum)
                        .and_then(|blobs| {
                            flathub_ostree_keyring().verify_any_detached_blob(&idx_b, &blobs)
                        })
                };
                if let Err(e) = sig_ok {
                    mirror_errs.push(format!("{m}: Flathub GPG verification failed: {e}"));
                    continue;
                }
                match parse_summary_idx(&idx_b) {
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
                }
            }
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

    let arch_refs = decode_and_parse_arch_summary_gz(sub_gz_bytes, &sub_sha, arch).await?;

    let (resolved_refs, online_only_apps) = resolve_transitive_ostree_refs(
        &arch_refs,
        flatpak_ids,
        arch,
        gaming_ready,
        needs_ffmpeg_full,
    )?;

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

        // 1. `.commitmeta` (structurally validated GVariant `a{sv}` before cache commit)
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
                verify: VerifyMode::OstreeCommitMeta,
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

        // 2. `.index` (structurally validated for a from-scratch delta before cache commit) + `superblock`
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
                verify: VerifyMode::OstreeDeltaIndex { commit_hex },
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
                DownloadError::OstreeResolution(format!(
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

        // Verify & atomically persist embedded `.commit` object
        let commit_rel = format!("objects/{c0}/{c1}.commit");
        let cache_commit = cache_repo.join(&commit_rel);
        let embedded_commit_sha = hex::encode(Sha256::digest(&parsed_sb.commit_bytes));
        if embedded_commit_sha.eq_ignore_ascii_case(commit_hex) {
            if let Some(p) = cache_commit.parent() {
                tokio::fs::create_dir_all(p).await?;
            }
            let existing_valid = tokio::task::spawn_blocking({
                let p = cache_commit.clone();
                let exp = commit_hex.to_string();
                move || {
                    p.is_file()
                        && crate::sha256_file(&p)
                            .is_ok_and(|actual| actual.eq_ignore_ascii_case(&exp))
                }
            })
            .await
            .unwrap_or(false);
            if !existing_valid {
                let tmp_commit = temp_part_path(&cache_commit);
                tokio::fs::write(&tmp_commit, &parsed_sb.commit_bytes).await?;
                tokio::fs::rename(&tmp_commit, &cache_commit).await?;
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

/// Request payload for [`verify_flatpak_ostree_refs_live`].
#[derive(Debug, Clone)]
pub struct FlatpakLiveVerifyRequest<'a> {
    pub repo_base_url: &'a str,
    pub arch: &'a str,
    pub app_ids: &'a [String],
    pub include_mangohud: bool,
    /// Maximum concurrent per-ref metadata probes (clamped to `1..=8`; `0` defaults to `8`).
    pub max_concurrency: usize,
}

/// Verified upstream Flathub OSTree ref & from-scratch static-delta metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlatpakRefVerification {
    pub ref_name: String,
    pub commit_sha256: String,
    pub has_extra_data: bool,
    pub superblock_sha256: String,
}

/// Summary report returned by [`verify_flatpak_ostree_refs_live`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlatpakLiveVerificationReport {
    pub arch: String,
    pub summary_sha256: String,
    pub total_summary_refs: usize,
    pub resolved_refs: Vec<FlatpakRefVerification>,
    pub online_only_apps: Vec<String>,
}

const LIVE_VERIFY_TIMEOUT: Duration = Duration::from_secs(15);
const LIVE_VERIFY_MAX_RETRIES: usize = 2;

fn is_retryable_status(status: reqwest::StatusCode) -> bool {
    status == reqwest::StatusCode::TOO_MANY_REQUESTS || status.is_server_error()
}

/// Shared pure-memory gunzip + SHA-256 verification + GVariant parse for `summaries/<sub_sha>.gz`,
/// consumed identically by both [`prefetch_flatpak_ostree_repo`] and [`fetch_and_verify_arch_summary`].
async fn decode_and_parse_arch_summary_gz(
    sub_gz_bytes: Vec<u8>,
    expected_raw_sha: &str,
    arch: &str,
) -> Result<BTreeMap<String, SummaryRefEntry>, DownloadError> {
    let expected = expected_raw_sha.to_string();
    let sub_raw = tokio::task::spawn_blocking(move || {
        let raw = gunzip_bounded(&sub_gz_bytes, MAX_ARCH_SUMMARY_BYTES)?;
        let actual = hex::encode(Sha256::digest(&raw));
        if !actual.eq_ignore_ascii_case(&expected) {
            return Err(format!(
                "decompressed summary checksum mismatch (expected {expected}, got {actual})"
            ));
        }
        Ok::<Vec<u8>, String>(raw)
    })
    .await
    .map_err(|e| std::io::Error::other(e.to_string()))?
    .map_err(|e| {
        DownloadError::Checksum(format!(
            "corrupt Flathub `{expected_raw_sha}.gz` sub-summary: {e}"
        ))
    })?;

    parse_arch_summary(&sub_raw).map_err(|e| {
        DownloadError::Checksum(format!("failed to parse Flathub `{arch}` summary: {e}"))
    })
}

async fn fetch_live_bytes_with_retry(
    client: &reqwest::Client,
    url: &str,
    max_bytes: usize,
) -> Result<Vec<u8>, DownloadError> {
    let mut last_err = String::new();
    for attempt in 0..=LIVE_VERIFY_MAX_RETRIES {
        if attempt > 0 {
            let backoff = Duration::from_millis(500 * (1u64 << (attempt - 1)));
            tokio::time::sleep(backoff).await;
        }
        let resp = match client.get(url).timeout(LIVE_VERIFY_TIMEOUT).send().await {
            Ok(r) => r,
            Err(e) => {
                last_err = format!("{url}: {e}");
                continue;
            }
        };
        let status = resp.status();
        if is_retryable_status(status) {
            last_err = format!("{url}: HTTP {}", status.as_u16());
            continue;
        }
        if !status.is_success() {
            return Err(DownloadError::OstreeResolution(format!(
                "{url}: HTTP {}",
                status.as_u16()
            )));
        }
        let content_type = response_content_type(&resp).map(str::to_string);
        if is_captive_html(content_type.as_deref(), &[]) {
            return Err(DownloadError::AllMirrorsFailed(format!(
                "{url}: intercepted by HTML response"
            )));
        }
        if let Some(cl) = resp.content_length()
            && cl > max_bytes as u64
        {
            return Err(DownloadError::Checksum(format!(
                "{url}: content-length {cl} exceeds {max_bytes}-byte safety cap"
            )));
        }
        let mut buf = Vec::new();
        let mut stream = resp.bytes_stream();
        let mut stream_failed = None;
        loop {
            match tokio::time::timeout(LIVE_VERIFY_TIMEOUT, stream.next()).await {
                Ok(Some(Ok(chunk))) => {
                    if buf.len() + chunk.len() > max_bytes {
                        return Err(DownloadError::Checksum(format!(
                            "{url}: response exceeded {max_bytes}-byte safety cap"
                        )));
                    }
                    buf.extend_from_slice(&chunk);
                }
                Ok(Some(Err(e))) => {
                    stream_failed = Some(format!("{url}: {e}"));
                    break;
                }
                Ok(None) => break,
                Err(_) => {
                    stream_failed = Some(format!("{url}: stream timed out"));
                    break;
                }
            }
        }
        if let Some(err) = stream_failed {
            last_err = err;
            continue;
        }
        if is_captive_html(content_type.as_deref(), &buf[..buf.len().min(64)]) {
            return Err(DownloadError::AllMirrorsFailed(format!(
                "{url}: intercepted by HTML response"
            )));
        }
        return Ok(buf);
    }
    Err(DownloadError::AllMirrorsFailed(last_err))
}

async fn head_ok_with_retry(client: &reqwest::Client, url: &str) -> Result<(), DownloadError> {
    let mut last_err = String::new();
    for attempt in 0..=LIVE_VERIFY_MAX_RETRIES {
        if attempt > 0 {
            let backoff = Duration::from_millis(500 * (1u64 << (attempt - 1)));
            tokio::time::sleep(backoff).await;
        }
        match client.head(url).timeout(LIVE_VERIFY_TIMEOUT).send().await {
            Ok(resp) if resp.status() == reqwest::StatusCode::OK => return Ok(()),
            Ok(resp) if is_retryable_status(resp.status()) => {
                last_err = format!("{url}: HEAD HTTP {}", resp.status().as_u16());
            }
            Ok(resp) => {
                return Err(DownloadError::OstreeResolution(format!(
                    "{url}: HEAD HTTP {}",
                    resp.status().as_u16()
                )));
            }
            Err(e) => {
                last_err = format!("{url}: HEAD {e}");
            }
        }
    }
    Err(DownloadError::AllMirrorsFailed(last_err))
}

/// Fetch and verify `summary.idx` + `summary.idx.sig` + `summaries/<sub_sha>.gz` in memory
/// against `repo_base_url` for `arch`, returning `(sub_sha, parsed_arch_refs)`.
pub async fn fetch_and_verify_arch_summary(
    client: &reqwest::Client,
    repo_base_url: &str,
    arch: &str,
) -> Result<(String, BTreeMap<String, SummaryRefEntry>), DownloadError> {
    let base = repo_base_url.trim_end_matches('/');
    let idx_url = format!("{base}/summary.idx");
    let sig_url = format!("{base}/summary.idx.sig");

    let idx_bytes = fetch_live_bytes_with_retry(client, &idx_url, MAX_OSTREE_META_BYTES).await?;
    let _sig_bytes = fetch_live_bytes_with_retry(client, &sig_url, MAX_OSTREE_META_BYTES).await?;
    let arch_map = parse_summary_idx(&idx_bytes)
        .map_err(|e| DownloadError::Checksum(format!("invalid summary.idx from {base}: {e}")))?;
    let sub_sha = arch_map.get(arch).cloned().ok_or_else(|| {
        DownloadError::OstreeResolution(format!("arch `{arch}` missing from {base}/summary.idx"))
    })?;

    let sub_url = format!("{base}/summaries/{sub_sha}.gz");
    let sub_gz = fetch_live_bytes_with_retry(client, &sub_url, MAX_ARCH_SUMMARY_BYTES).await?;
    let arch_refs = decode_and_parse_arch_summary_gz(sub_gz, &sub_sha, arch).await?;
    Ok((sub_sha, arch_refs))
}

/// Production-identical dry-run live verifier for Flathub OSTree refs & from-scratch static deltas.
///
/// Reuses the exact `summary.idx` -> `summaries/<sub_sha>.gz` verification and
/// `resolve_transitive_ostree_refs()` graph solver used by [`prefetch_flatpak_ostree_repo`], then
/// probes every resolved ref concurrently (up to `max_concurrency`, capped at 8) to confirm:
/// 1. `objects/<c0>/<c1>.commitmeta` returns HTTP 200;
/// 2. `delta-indexes/<d0>/<d1>.index` declares a valid from-scratch static delta for the commit;
/// 3. `deltas/<d0>/<d1>/superblock` returns HTTP 200.
pub async fn verify_flatpak_ostree_refs_live(
    client: &reqwest::Client,
    req: &FlatpakLiveVerifyRequest<'_>,
) -> Result<FlatpakLiveVerificationReport, DownloadError> {
    let base = req.repo_base_url.trim_end_matches('/').to_string();
    let arch = ostree_arch_for_distro(req.arch);
    let (sub_sha, arch_refs) = fetch_and_verify_arch_summary(client, &base, arch).await?;
    let total_summary_refs = arch_refs.len();

    let (resolved_refs, online_only_apps) =
        resolve_transitive_ostree_refs(&arch_refs, req.app_ids, arch, req.include_mangohud, true)?;

    let concurrency = if req.max_concurrency == 0 {
        8
    } else {
        req.max_concurrency.clamp(1, 8)
    };

    let probe_results = stream::iter(resolved_refs)
        .map(|ref_entry| {
            let base = base.clone();
            async move {
                if !is_safe_ostree_ref(&ref_entry.ref_name) {
                    return Err(format!("refused unsafe OSTree ref `{}`", ref_entry.ref_name));
                }
                let commit_hex = &ref_entry.commit_sha256;
                let (c0, c1) = (&commit_hex[..2], &commit_hex[2..]);
                let cmeta_url = format!("{base}/objects/{c0}/{c1}.commitmeta");
                head_ok_with_retry(client, &cmeta_url)
                    .await
                    .map_err(|e| format!("`{}` commitmeta: {e}", ref_entry.ref_name))?;

                let (d0, d1) = ostree_delta_key(&ref_entry.commit_bytes);
                let didx_url = format!("{base}/delta-indexes/{d0}/{d1}.index");
                let didx_bytes =
                    fetch_live_bytes_with_retry(client, &didx_url, MAX_OSTREE_META_BYTES)
                        .await
                        .map_err(|e| format!("`{}` delta-index: {e}", ref_entry.ref_name))?;
                let sb_sha = parse_delta_index_from_scratch(&didx_bytes, commit_hex)
                    .map_err(|e| format!("`{}` bad delta-index: {e}", ref_entry.ref_name))?
                    .ok_or_else(|| {
                        format!(
                            "`{}` delta-index has no from-scratch static delta for commit {commit_hex}",
                            ref_entry.ref_name
                        )
                    })?;

                let sb_url = format!("{base}/deltas/{d0}/{d1}/superblock");
                head_ok_with_retry(client, &sb_url)
                    .await
                    .map_err(|e| format!("`{}` superblock: {e}", ref_entry.ref_name))?;

                Ok(FlatpakRefVerification {
                    ref_name: ref_entry.ref_name,
                    commit_sha256: ref_entry.commit_sha256,
                    has_extra_data: ref_entry.has_extra_data,
                    superblock_sha256: sb_sha,
                })
            }
        })
        .buffered(concurrency)
        .collect::<Vec<_>>()
        .await;

    let mut verified = Vec::with_capacity(probe_results.len());
    let mut errors = Vec::new();
    for res in probe_results {
        match res {
            Ok(item) => verified.push(item),
            Err(err) => errors.push(err),
        }
    }
    if !errors.is_empty() {
        return Err(DownloadError::OstreeResolution(errors.join("; ")));
    }

    Ok(FlatpakLiveVerificationReport {
        arch: arch.to_string(),
        summary_sha256: sub_sha,
        total_summary_refs,
        resolved_refs: verified,
        online_only_apps,
    })
}
