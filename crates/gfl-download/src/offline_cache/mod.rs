//! Cross-platform host-side offline package & Flathub OSTree sideload prefetcher (`GFL_VAULT`).
//!
//! Modularized across:
//! - [`apt`]: Debian / Ubuntu `.deb` verification (Wave 2 adds pure-Rust `resolvo` live APT solver)
//! - [`direct`]: Reusable verified HTTP/cache downloader & conditional revalidation
//! - [`flatpak_ostree`]: Pure-Rust Flathub OSTree `indexed-deltas` & `archive-z2` prefetcher

mod apt;
mod direct;
mod flatpak_ostree;
mod flatpak_verify;

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use gfl_schema::{
    ImePreset, L2G_NVIDIA_OPEN_PACKAGES, L2G_ZRAM_PACKAGE, OutputMode, RemoteCatalog, TerminalFont,
    UserIntent, UserShell,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub use crate::gvariant::is_safe_ostree_ref;
pub use apt::{AptVaultPrefetchRequest, AptVaultPrefetchResult, prefetch_apt_squashfs_vault};
#[cfg(test)]
use flatpak_ostree::verify_archive_z2_filez;
pub use flatpak_ostree::{
    FlatpakLiveVerificationReport, FlatpakLiveVerifyRequest, FlatpakRefVerification,
    ostree_arch_for_distro, verify_flatpak_ostree_refs_live,
};

use direct::is_internal_cache_file;
use flatpak_ostree::{OstreePrefetchRequest, prefetch_flatpak_ostree_repo};

use crate::squashfs::pack_directory_to_squashfs;
use crate::{DownloadError, is_cancelled};

/// Maximum uncompressed size (`64 MiB`) allowed for `summaries/<arch-sha256>.gz`.
const MAX_ARCH_SUMMARY_BYTES: usize = 64 * 1024 * 1024;
/// Maximum metadata object size (`16 MiB`) for `summary.idx`, `.index`, `superblock`, `.commitmeta`.
pub const MAX_OSTREE_META_BYTES: usize = 16 * 1024 * 1024;
/// Maximum single direct vendor package / delta part / `.filez` uncompressed size (`2 GiB`).
const MAX_ASSET_BYTES: u64 = 2 * 1024 * 1024 * 1024;
/// Maximum OSTree `archive-z2` `.filez` GVariant header length (`1 MiB`).
const MAX_FILEZ_HEADER_BYTES: usize = 1024 * 1024;
/// Per-chunk stall timeout for offline cache downloads.
const CACHE_STALL_TIMEOUT: Duration = Duration::from_secs(20);
#[cfg(test)]
/// Default freshness TTL (24 hours) for floating cache revalidation tests.
const FLOATING_DIRECT_TTL_SECS: u64 = 24 * 60 * 60;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfflineCacheManifest {
    pub schema_version: u32,
    pub distro_id: String,
    pub flatpak_apps: Vec<String>,
    pub ostree_refs: Vec<String>,
    #[serde(default)]
    pub online_only_apps: Vec<String>,
    #[serde(default)]
    pub apt_packages: Vec<String>,
    /// Verified SHA-256 hex digests of flat `.sqfs` vault images written onto `P3 (GFL_VAULT)`.
    #[serde(default)]
    pub vault_sha256: BTreeMap<String, String>,
    pub total_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfflineCacheStatus {
    pub cache_dir: String,
    pub total_bytes: u64,
    pub ostree_objects_count: usize,
    pub ostree_bytes: u64,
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

/// Inspect the persistent offline package & Flatpak OSTree cache under `cache_root` without
/// following symlinks.
pub fn inspect_offline_cache_dir(cache_root: &Path) -> std::io::Result<OfflineCacheStatus> {
    let cache_dir = cache_root.to_string_lossy().into_owned();
    let root_meta = match std::fs::symlink_metadata(cache_root) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok(OfflineCacheStatus {
                cache_dir,
                total_bytes: 0,
                ostree_objects_count: 0,
                ostree_bytes: 0,
            });
        }
        Err(e) => return Err(e),
    };
    if root_meta.file_type().is_symlink() || !root_meta.is_dir() {
        return Ok(OfflineCacheStatus {
            cache_dir,
            total_bytes: 0,
            ostree_objects_count: 0,
            ostree_bytes: 0,
        });
    }

    fn walk_ostree(dir: &Path, count: &mut usize, bytes: &mut u64) -> std::io::Result<()> {
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            let ft = entry.file_type()?;
            if ft.is_symlink() {
                continue;
            }
            let p = entry.path();
            if ft.is_dir() {
                walk_ostree(&p, count, bytes)?;
            } else if ft.is_file() {
                let name = entry.file_name();
                let name_lossy = name.to_string_lossy();
                if is_internal_cache_file(&name_lossy) {
                    continue;
                }
                let sz = std::fs::symlink_metadata(&p)?.len();
                *count += 1;
                *bytes = bytes.saturating_add(sz);
            }
        }
        Ok(())
    }

    let mut ostree_objects_count = 0usize;
    let mut ostree_bytes = 0u64;
    let ostree_dir = cache_root.join("ostree");
    if let Ok(ometa) = std::fs::symlink_metadata(&ostree_dir)
        && !ometa.file_type().is_symlink()
        && ometa.is_dir()
    {
        walk_ostree(&ostree_dir, &mut ostree_objects_count, &mut ostree_bytes)?;
    }
    let mut apt_objects_count = 0usize;
    let mut apt_bytes = 0u64;
    let apt_dir = cache_root.join("apt");
    if let Ok(ameta) = std::fs::symlink_metadata(&apt_dir)
        && !ameta.file_type().is_symlink()
        && ameta.is_dir()
    {
        walk_ostree(&apt_dir, &mut apt_objects_count, &mut apt_bytes)?;
    }

    Ok(OfflineCacheStatus {
        cache_dir,
        total_bytes: ostree_bytes.saturating_add(apt_bytes),
        ostree_objects_count: ostree_objects_count.saturating_add(apt_objects_count),
        ostree_bytes: ostree_bytes.saturating_add(apt_bytes),
    })
}

fn remove_symlink_only(p: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(p) {
        Ok(()) => Ok(()),
        Err(e) => {
            #[cfg(windows)]
            {
                if std::fs::remove_dir(p).is_ok() {
                    return Ok(());
                }
            }
            Err(e)
        }
    }
}

fn clear_dir_nofollow(dir: &Path) -> std::io::Result<u64> {
    let mut freed = 0u64;
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let ft = entry.file_type()?;
        let p = entry.path();
        if ft.is_symlink() {
            remove_symlink_only(&p)?;
        } else if ft.is_dir() {
            freed = freed.saturating_add(clear_dir_nofollow(&p)?);
            std::fs::remove_dir(&p)?;
        } else {
            let sz = std::fs::symlink_metadata(&p).map(|m| m.len()).unwrap_or(0);
            let name = entry.file_name();
            let count_in_freed = !is_internal_cache_file(&name.to_string_lossy());
            std::fs::remove_file(&p)?;
            if count_in_freed {
                freed = freed.saturating_add(sz);
            }
        }
    }
    Ok(freed)
}

/// Safely remove cached `direct/` and `ostree/` contents inside `cache_root` without following
/// symlinks, returning the total bytes freed from regular cached artifacts.
pub fn clear_offline_cache_dir(cache_root: &Path) -> std::io::Result<u64> {
    let root_meta = match std::fs::symlink_metadata(cache_root) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(e),
    };
    if root_meta.file_type().is_symlink() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!(
                "refusing to clear symlinked offline cache root `{}`",
                cache_root.display()
            ),
        ));
    }
    if !root_meta.is_dir() {
        return Ok(0);
    }

    let mut freed = 0u64;
    for sub_name in ["apt", "ostree", "direct"] {
        let sub = cache_root.join(sub_name);
        let meta = match std::fs::symlink_metadata(&sub) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
        };
        if meta.file_type().is_symlink() {
            remove_symlink_only(&sub)?;
        } else if meta.is_dir() {
            freed = freed.saturating_add(clear_dir_nofollow(&sub)?);
            std::fs::remove_dir(&sub)?;
        }
    }
    Ok(freed)
}

/// Returns `true` when `intent` selects at least one Flatpak app, Zero-Snap Tier-0 package,
/// IBus IME package, offline `amd64/all` APT package, or GPG-verified vendor APT repo eligible
/// for host-side `GFL_VAULT` pre-bundling.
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
    Ok(intent.output.mode == OutputMode::LinuxToGo
        || !resolved.flatpak_ids.is_empty()
        || !resolved.vendor_apt_repos.is_empty()
        || !resolved.apt_packages.is_empty()
        || intent.experience.zero_snap_experience
        || intent.experience.ime_preset != ImePreset::None
        || intent.experience.user_shell != UserShell::Bash
        || intent.experience.terminal_font != TerminalFont::System)
}

fn sha256_file_hex_sync(path: &Path) -> Result<String, DownloadError> {
    use std::io::Read;
    let mut f = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

fn build_tier0_ubuntu_apt_requests(
    intent: &UserIntent,
    resolved: &gfl_schema::ResolvedSoftware,
) -> Vec<String> {
    let mut pkgs: Vec<String> = Vec::new();
    let mut push_unique = |name: &str| {
        // Keep `apt-local.sqfs` cleanly `amd64/all`; `:i386` multiarch packages (e.g. Steam)
        // are deferred honestly to online Stage 2 (`online_apt_packages`).
        if name.contains(":i386") || name == "steam-installer" {
            return;
        }
        if !pkgs.iter().any(|p| p == name) {
            pkgs.push(name.to_string());
        }
    };
    if !resolved.flatpak_ids.is_empty() || intent.experience.zero_snap_experience {
        push_unique("flatpak");
        push_unique("gnome-software");
        push_unique("gnome-software-plugin-flatpak");
    }
    match intent.experience.ime_preset {
        ImePreset::Pinyin => push_unique("ibus-libpinyin"),
        ImePreset::Rime => {
            push_unique("ibus-rime");
            push_unique("rime-data-luna-pinyin");
        }
        ImePreset::Mozc => push_unique("ibus-mozc"),
        ImePreset::Hangul => push_unique("ibus-hangul"),
        ImePreset::None => {}
    }
    match intent.experience.user_shell {
        UserShell::Bash => {}
        UserShell::Zsh => push_unique("zsh"),
        UserShell::Fish => push_unique("fish"),
    }
    if let Some(font_pkg) = intent.experience.terminal_font.apt_package() {
        push_unique(font_pkg);
    }
    if intent.output.mode == OutputMode::LinuxToGo {
        push_unique(L2G_ZRAM_PACKAGE);
        if intent.experience.togo_nvidia_open {
            for &pkg in L2G_NVIDIA_OPEN_PACKAGES {
                push_unique(pkg);
            }
        }
    }
    for p in &resolved.apt_packages {
        push_unique(p);
    }
    pkgs
}

fn ubuntu_pkg_mirrors_for_intent(intent: &UserIntent, catalog: &RemoteCatalog) -> Vec<String> {
    let Ok(distro) = catalog.distro(&intent.target.distro_id) else {
        return Vec::new();
    };
    let Ok(pkg_pool) = catalog.pool(distro, &distro.pools.pkg) else {
        return Vec::new();
    };
    let mut urls = if !intent.mirrors.use_mirrors {
        pkg_pool
            .official()
            .map(|o| vec![o.base_url.clone()])
            .unwrap_or_default()
    } else if !intent.mirrors.pkg.is_empty() {
        intent.mirrors.pkg.clone()
    } else {
        let tags = gfl_schema::region_tags(
            intent.localization.region_profile,
            &intent.localization.timezone,
        );
        pkg_pool.default_order(&tags)
    };
    if let Some(off) = pkg_pool.official()
        && !urls.iter().any(|u| u == &off.base_url)
    {
        urls.push(off.base_url.clone());
    }
    if urls.is_empty()
        && let Some(first) = pkg_pool.mirrors.first()
    {
        urls.push(first.base_url.clone());
    }
    urls
}

/// Request payload for [`prefetch_offline_bundle_with_request`].
pub struct OfflineBundleRequest<'a> {
    pub intent: &'a UserIntent,
    pub catalog: &'a RemoteCatalog,
    pub iso_path: Option<&'a Path>,
    pub cache_root: &'a Path,
    pub stage_dir: &'a Path,
    pub cancel_flag: Option<&'a AtomicBool>,
}

/// Prefetch Flathub OSTree static-delta sideload artifacts AND GPG-verified Ubuntu Tier-0 +
/// vendor APT `.deb` closures into `cache_root`, then materialize a flat `*.sqfs` +
/// `gfl-cache-manifest.json` staging directory inside `stage_dir` ready for `P3 (GFL_VAULT)`
/// exFAT streaming and `gfl-agent stage-vault`.
pub async fn prefetch_offline_bundle(
    client: &reqwest::Client,
    intent: &UserIntent,
    catalog: &RemoteCatalog,
    cache_root: &Path,
    stage_dir: &Path,
    cancel_flag: Option<&AtomicBool>,
    on_event: impl FnMut(OfflineCacheEvent),
) -> Result<OfflineCacheManifest, DownloadError> {
    prefetch_offline_bundle_with_request(
        client,
        &OfflineBundleRequest {
            intent,
            catalog,
            iso_path: None,
            cache_root,
            stage_dir,
            cancel_flag,
        },
        on_event,
    )
    .await
}

/// Full offline vault prefetcher that also accepts `iso_path` to solve the minimal missing APT
/// closure against `casper/minimal.manifest.full` and produce both `apt-local.sqfs` and
/// `flatpak-repo.sqfs` inside `stage_dir`.
pub async fn prefetch_offline_bundle_with_request(
    client: &reqwest::Client,
    req: &OfflineBundleRequest<'_>,
    mut on_event: impl FnMut(OfflineCacheEvent),
) -> Result<OfflineCacheManifest, DownloadError> {
    let OfflineBundleRequest {
        intent,
        catalog,
        iso_path,
        cache_root,
        stage_dir,
        cancel_flag,
    } = *req;
    if is_cancelled(cancel_flag) {
        return Err(DownloadError::Cancelled);
    }

    let distro = catalog
        .distro(&intent.target.distro_id)
        .map_err(|e| DownloadError::Checksum(e.to_string()))?;
    let resolved = catalog
        .resolve_software_for_distro(intent, distro)
        .map_err(|e| DownloadError::Checksum(e.to_string()))?;

    tokio::fs::create_dir_all(cache_root).await?;
    tokio::fs::create_dir_all(stage_dir).await?;

    let mut vault_sha256: BTreeMap<String, String> = BTreeMap::new();
    let mut total_bytes = 0u64;
    let mut staged_apt_packages = Vec::new();

    // 1. Solve & pack `apt-local.sqfs` (Tier-0 Flatpak/GNOME Software/IME + offline `amd64/all`
    // APT + GPG-verified vendor APT) whenever an ISO baseline is provided (avoiding an empty-
    // baseline full-OS download) or a vendor APT repo is explicitly selected.
    let tier0_pkgs = build_tier0_ubuntu_apt_requests(intent, &resolved);
    if (iso_path.is_some() && !tier0_pkgs.is_empty()) || !resolved.vendor_apt_repos.is_empty() {
        let ubuntu_mirrors = ubuntu_pkg_mirrors_for_intent(intent, catalog);
        let apt_req = AptVaultPrefetchRequest {
            ubuntu_mirrors: &ubuntu_mirrors,
            codename: &distro.codename,
            requested_packages: &tier0_pkgs,
            vendor_repos: &resolved.vendor_apt_repos,
            iso_path,
            cache_root,
            stage_dir,
            cancel_flag,
            disallow_dkms: intent.output.mode == OutputMode::LinuxToGo
                && intent.experience.togo_nvidia_open,
        };
        if let Some(apt_res) = prefetch_apt_squashfs_vault(client, &apt_req, &mut on_event).await? {
            let sqfs_path = apt_res.sqfs_path.clone();
            let sha = tokio::task::spawn_blocking(move || sha256_file_hex_sync(&sqfs_path))
                .await
                .map_err(|e| DownloadError::Checksum(e.to_string()))??;
            vault_sha256.insert("apt-local.sqfs".to_string(), sha);
            total_bytes = total_bytes.saturating_add(apt_res.sqfs_bytes);
            staged_apt_packages = apt_res.packages;
        }
    }

    // 2. Fetch GPG-verified Flathub OSTree static-delta repo into temp `.ostree/repo`.
    let (staged_refs, online_only_apps, ostree_bytes) = prefetch_flatpak_ostree_repo(
        client,
        &OstreePrefetchRequest {
            intent,
            catalog,
            distro,
            flatpak_ids: &resolved.flatpak_ids,
            gaming_ready: resolved.gaming_ready,
            needs_ffmpeg_full: resolved.needs_ffmpeg_full,
            direct_job_count: staged_apt_packages.len(),
            cache_root,
            stage_dir,
            cancel_flag,
        },
        &mut on_event,
    )
    .await?;

    let mut manifest = OfflineCacheManifest {
        schema_version: 2,
        distro_id: distro.id.clone(),
        flatpak_apps: resolved.flatpak_ids,
        ostree_refs: staged_refs,
        online_only_apps,
        apt_packages: staged_apt_packages,
        vault_sha256: BTreeMap::new(),
        total_bytes: total_bytes.saturating_add(ostree_bytes),
    };

    // 3. Pack `.ostree/repo` directly into flat `flatpak-repo.sqfs` (including a copy of
    // `gfl-cache-manifest.json` at the repo root so mounting `flatpak-repo.sqfs` at
    // `/run/gfl-sqfs-flatpak` exposes `summary.idx` AND `gfl-cache-manifest.json` directly),
    // then remove the loose `.ostree/` tree so `stage_dir` is strictly flat `*.sqfs` +
    // `gfl-cache-manifest.json` for `P3` exFAT streaming!
    let ostree_root = stage_dir.join(".ostree");
    let ostree_repo = ostree_root.join("repo");
    if ostree_repo.is_dir() && !manifest.ostree_refs.is_empty() {
        let pre_manifest = serde_json::to_vec_pretty(&manifest)
            .map_err(|e| DownloadError::Checksum(e.to_string()))?;
        tokio::fs::write(ostree_repo.join("gfl-cache-manifest.json"), &pre_manifest).await?;

        let sqfs_out = stage_dir.join("flatpak-repo.sqfs");
        let sqfs_out_c = sqfs_out.clone();
        let src_c = ostree_repo.clone();
        let (sqfs_bytes, sha) =
            tokio::task::spawn_blocking(move || -> Result<(u64, String), DownloadError> {
                let bytes = pack_directory_to_squashfs(&src_c, &sqfs_out_c)?;
                let sha = sha256_file_hex_sync(&sqfs_out_c)?;
                Ok((bytes, sha))
            })
            .await
            .map_err(|e| DownloadError::Checksum(e.to_string()))??;
        vault_sha256.insert("flatpak-repo.sqfs".to_string(), sha);
        total_bytes = total_bytes.saturating_add(sqfs_bytes);
    }
    // Always remove temporary `.ostree/` tree even when zero refs were staged so `stage_dir`
    // remains strictly flat (`*.sqfs` + `gfl-cache-manifest.json`).
    if ostree_root.exists() {
        let _ = tokio::fs::remove_dir_all(&ostree_root).await;
    }

    manifest.vault_sha256 = vault_sha256;
    if total_bytes > 0 {
        manifest.total_bytes = total_bytes;
    }
    let manifest_json =
        serde_json::to_vec_pretty(&manifest).map_err(|e| DownloadError::Checksum(e.to_string()))?;
    tokio::fs::write(stage_dir.join("gfl-cache-manifest.json"), &manifest_json).await?;

    on_event(OfflineCacheEvent::Completed {
        manifest: manifest.clone(),
    });
    Ok(manifest)
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use flate2::Compression;
    use flate2::write::{DeflateEncoder, GzEncoder};
    use gfl_testkit::{MockServer, Route};

    use super::direct::{
        CacheFreshness, VerifiedFileRequest, VerifyMode, download_verified_file,
        verify_cached_file_magic_noalloc,
    };
    use super::flatpak_ostree::{
        compare_ostree_branches, extract_gl_extension_refs, extract_vulkan_layer_branches,
        find_ostree_ref, read_bounded_meta_file, resolve_transitive_ostree_refs,
        write_staged_ostree_ref,
    };
    use super::*;
    use crate::gvariant::test_helpers::{
        build_synthetic_arch_summary, gv_str, gv_tuple, gv_var_array, gv_variant,
    };
    use crate::gvariant::{FieldSpec, encode_tuple, ostree_delta_key};
    use crate::sha256_file;
    use sha2::{Digest, Sha256};

    fn gzip_bytes(raw: &[u8]) -> Vec<u8> {
        let mut enc = GzEncoder::new(Vec::new(), Compression::default());
        enc.write_all(raw).unwrap();
        enc.finish().unwrap()
    }

    fn build_valid_archive_z2_filez(content: &[u8], mode: u32) -> (Vec<u8>, [u8; 32]) {
        let size_be = (content.len() as u64).to_be_bytes();
        let uid_be = 0u32.to_be_bytes();
        let gid_be = 0u32.to_be_bytes();
        let mode_be = mode.to_be_bytes();
        let rdev_be = 0u32.to_be_bytes();
        let sym = gv_str("");
        let xattrs: &[u8] = &[];

        let zlib_hdr = encode_tuple(&[
            (&size_be, FieldSpec::U64),
            (&uid_be, FieldSpec::U32),
            (&gid_be, FieldSpec::U32),
            (&mode_be, FieldSpec::U32),
            (&rdev_be, FieldSpec::U32),
            (&sym, FieldSpec::VAR_1),
            (xattrs, FieldSpec::VAR_1),
        ]);
        let file_hdr = encode_tuple(&[
            (&uid_be, FieldSpec::U32),
            (&gid_be, FieldSpec::U32),
            (&mode_be, FieldSpec::U32),
            (&rdev_be, FieldSpec::U32),
            (&sym, FieldSpec::VAR_1),
            (xattrs, FieldSpec::VAR_1),
        ]);

        let mut canonical = Sha256::new();
        canonical.update((file_hdr.len() as u32).to_be_bytes());
        canonical.update([0u8; 4]);
        canonical.update(&file_hdr);
        canonical.update(content);
        let csum: [u8; 32] = canonical.finalize().into();

        let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
        enc.write_all(content).unwrap();
        let deflated = enc.finish().unwrap();

        let mut out = Vec::new();
        out.extend_from_slice(&(zlib_hdr.len() as u32).to_be_bytes());
        out.extend_from_slice(&[0u8; 4]);
        out.extend_from_slice(&zlib_hdr);
        out.extend_from_slice(&deflated);
        (out, csum)
    }

    fn build_summary_idx_for_x86_64(arch_gz_sha256: &[u8; 32]) -> Vec<u8> {
        let arch_key = gv_str("x86_64");
        let inner = gv_tuple(&[
            (arch_gz_sha256.as_slice(), FieldSpec::VAR_1),
            (&[], FieldSpec::VAR_8),
        ]);
        let kv = gv_tuple(&[(&arch_key, FieldSpec::VAR_1), (&inner, FieldSpec::VAR_8)]);
        let dict = gv_var_array(&[kv], 8);
        gv_tuple(&[(&dict, FieldSpec::VAR_8), (&[], FieldSpec::VAR_8)])
    }

    fn build_delta_index(commit_hex: &str, superblock_sha: &[u8; 32]) -> Vec<u8> {
        let ck = gv_str(commit_hex);
        let sv = gv_variant(superblock_sha.as_slice(), "ay");
        let inner_kv = gv_tuple(&[(&ck, FieldSpec::VAR_1), (&sv, FieldSpec::VAR_8)]);
        let inner_map = gv_var_array(&[inner_kv], 8);
        let top_k = gv_str("ostree.static-deltas");
        let top_v = gv_variant(&inner_map, "a{sv}");
        let top_kv = gv_tuple(&[(&top_k, FieldSpec::VAR_1), (&top_v, FieldSpec::VAR_8)]);
        gv_var_array(&[top_kv], 8)
    }

    fn build_valid_commitmeta(sig_payload: &[u8]) -> Vec<u8> {
        let sigs_arr = gv_var_array(&[sig_payload.to_vec()], 1);
        let k = gv_str("ostree.gpgsigs");
        let v = gv_variant(&sigs_arr, "aay");
        let kv = gv_tuple(&[(&k, FieldSpec::VAR_1), (&v, FieldSpec::VAR_8)]);
        gv_var_array(&[kv], 8)
    }

    fn build_superblock(
        to_csum: &[u8; 32],
        commit_bytes: &[u8],
        part0_sha: &[u8; 32],
        part0_len: u64,
        fallback_filez: Option<(&[u8; 32], u64, u64)>,
    ) -> Vec<u8> {
        let meta_k = gv_str("ostree.endianness");
        let meta_v = gv_variant(b"l", "y");
        let meta_kv = gv_tuple(&[(&meta_k, FieldSpec::VAR_1), (&meta_v, FieldSpec::VAR_8)]);
        let meta_arr = gv_var_array(&[meta_kv], 8);
        let p0 = gv_tuple(&[
            (&0u32.to_le_bytes(), FieldSpec::U32),
            (part0_sha.as_slice(), FieldSpec::VAR_1),
            (&part0_len.to_le_bytes(), FieldSpec::U64),
            (&part0_len.to_le_bytes(), FieldSpec::U64),
            (b"ops", FieldSpec::VAR_1),
        ]);
        let parts_arr = gv_var_array(&[p0], 8);
        let fallbacks_arr = if let Some((fb_sha, csz, usz)) = fallback_filez {
            let fb = gv_tuple(&[
                (&[1u8], FieldSpec::BYTE),
                (fb_sha.as_slice(), FieldSpec::VAR_1),
                (&csz.to_le_bytes(), FieldSpec::U64),
                (&usz.to_le_bytes(), FieldSpec::U64),
            ]);
            gv_var_array(&[fb], 8)
        } else {
            Vec::new()
        };
        gv_tuple(&[
            (&meta_arr, FieldSpec::VAR_8),
            (&0x6553_f100u64.to_be_bytes(), FieldSpec::U64),
            (&[], FieldSpec::VAR_1),
            (to_csum.as_slice(), FieldSpec::VAR_1),
            (commit_bytes, FieldSpec::VAR_1),
            (&[], FieldSpec::VAR_1),
            (&parts_arr, FieldSpec::VAR_8),
            (&fallbacks_arr, FieldSpec::VAR_8),
        ])
    }

    #[test]
    fn extract_gl_extension_refs_parses_real_flathub_ini_format() {
        let ini = "\
[Runtime]
name=org.freedesktop.Platform

[Extension org.freedesktop.Platform.GL]
versions = 24.08;24.08extra;1.4
version = 1.4
";
        let refs = extract_gl_extension_refs(ini, "x86_64").unwrap();
        assert!(refs.contains(&"runtime/org.freedesktop.Platform.GL.default/x86_64/24.08".into()));
        assert!(
            refs.contains(&"runtime/org.freedesktop.Platform.GL.default/x86_64/24.08extra".into())
        );
        assert!(
            refs.contains(&"runtime/org.freedesktop.Platform.GL.default/x86_64/24.08-extra".into())
        );
    }

    #[test]
    fn verify_archive_z2_filez_accepts_valid_and_rejects_tampered() {
        let content = b"ELF_REAL_BINARY_PAYLOAD_0123456789_ABCDEFGHIJKLMNOPQRSTUVWXYZ";
        let (filez_bytes, csum) = build_valid_archive_z2_filez(content, 0o100755);
        let csum_hex = hex::encode(csum);

        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("obj.filez");
        std::fs::write(&p, &filez_bytes).unwrap();
        // Raw SHA-256 of compressed `.filez` differs from canonical OSTree SHA-256!
        assert_ne!(sha256_file(&p).unwrap(), csum_hex);
        assert_eq!(
            verify_archive_z2_filez(&p, &csum_hex, MAX_ASSET_BYTES).unwrap(),
            csum_hex
        );

        // Tampering with the compressed payload must fail verification.
        let mut tampered = filez_bytes;
        let last = tampered.len() - 1;
        tampered[last] ^= 0xFF;
        std::fs::write(&p, &tampered).unwrap();
        assert!(verify_archive_z2_filez(&p, &csum_hex, MAX_ASSET_BYTES).is_err());
    }

    #[tokio::test]
    async fn prefetches_transitive_flathub_ostree_static_deltas() {
        let app_commit = b"OSTREE_COMMIT_APP_VLC_PAYLOAD_01";
        let rt_commit = b"OSTREE_COMMIT_FDO_RUNTIME_2408_1";
        let app_c_arr: [u8; 32] = Sha256::digest(app_commit).into();
        let rt_c_arr: [u8; 32] = Sha256::digest(rt_commit).into();
        let app_c_hex = hex::encode(app_c_arr);
        let rt_c_hex = hex::encode(rt_c_arr);
        let (da0, da1) = ostree_delta_key(&app_c_arr);
        let (dr0, dr1) = ostree_delta_key(&rt_c_arr);

        let raw_summary = build_synthetic_arch_summary(&[
            (
                "app/org.videolan.VLC/x86_64/stable",
                app_c_arr,
                Some("[Application]\nruntime = org.freedesktop.Platform/x86_64/24.08\n"),
            ),
            (
                "runtime/org.freedesktop.Platform/x86_64/24.08",
                rt_c_arr,
                Some(
                    "[Runtime]\n[Extension org.freedesktop.Platform.GL]\nversions = 24.08;24.08extra\n",
                ),
            ),
        ]);
        let arch_gz = gzip_bytes(&raw_summary);
        let arch_raw_arr: [u8; 32] = Sha256::digest(&raw_summary).into();
        let arch_gz_arr: [u8; 32] = Sha256::digest(&arch_gz).into();
        assert_ne!(arch_raw_arr, arch_gz_arr);
        let arch_raw_sha = hex::encode(arch_raw_arr);
        let summary_idx = build_summary_idx_for_x86_64(&arch_raw_arr);

        let part0 = b"DELTA_PART_0_COMPRESSED_DATA_STREAM".to_vec();
        let part0_sha: [u8; 32] = Sha256::digest(&part0).into();

        let fb_raw = b"FALLBACK_UNCOMPRESSED_LARGE_SHARED_LIBRARY_CONTENT_0123456789";
        let (fb0_filez, fb0_csum) = build_valid_archive_z2_filez(fb_raw, 0o100755);
        let fb0_hex = hex::encode(fb0_csum);

        let sb_app = build_superblock(
            &app_c_arr,
            app_commit,
            &part0_sha,
            part0.len() as u64,
            Some((&fb0_csum, fb0_filez.len() as u64, fb_raw.len() as u64)),
        );
        let sb_rt = build_superblock(&rt_c_arr, rt_commit, &part0_sha, part0.len() as u64, None);
        let sb_app_sha: [u8; 32] = Sha256::digest(&sb_app).into();
        let sb_rt_sha: [u8; 32] = Sha256::digest(&sb_rt).into();
        let didx_app = build_delta_index(&app_c_hex, &sb_app_sha);
        let didx_rt = build_delta_index(&rt_c_hex, &sb_rt_sha);

        let routes: Vec<(String, Route)> = vec![
            ("/flathub/summary.idx".into(), Route::ok(summary_idx)),
            (
                "/flathub/summary.idx.sig".into(),
                Route::ok(b"FAKE_GPG_SIG".to_vec()),
            ),
            (
                format!("/flathub/summaries/{arch_raw_sha}.gz"),
                Route::ok(arch_gz),
            ),
            (
                format!(
                    "/flathub/objects/{}/{}.commitmeta",
                    &app_c_hex[..2],
                    &app_c_hex[2..]
                ),
                Route::ok(build_valid_commitmeta(b"FAKE_GPG_SIG_APP")),
            ),
            (
                format!(
                    "/flathub/objects/{}/{}.commitmeta",
                    &rt_c_hex[..2],
                    &rt_c_hex[2..]
                ),
                Route::ok(build_valid_commitmeta(b"FAKE_GPG_SIG_RT")),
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
                Route::ok(fb0_filez),
            ),
        ];

        let leaked: Vec<(&'static str, Route)> = routes
            .into_iter()
            .map(|(k, v)| (&*Box::leak(k.into_boxed_str()), v))
            .collect();
        let srv = MockServer::start(leaked).await;

        let mut cat: RemoteCatalog =
            serde_json::from_str(include_str!("../../../../catalog/catalog.v1.json")).unwrap();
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
                target_disk_serial: None,
            },
            identity: gfl_schema::IdentityConfig {
                display_name: "Alex".into(),
                username: "alex".into(),
                password_sha512: gfl_schema::hash_password_sha512("correct-horse").unwrap(),
                hostname: "alex-pc".into(),
                auto_login: false,
                ssh_authorized_keys: Vec::new(),
                enable_ssh_server: false,
                git_name: None,
                git_email: None,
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
            experience: gfl_schema::ExperienceConfig {
                zero_snap_experience: false,
                ..Default::default()
            },
            software: gfl_schema::SoftwareSelection {
                preset_ids: Vec::new(),
                curated_ids: Vec::new(),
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

        assert_eq!(
            manifest.ostree_refs,
            vec![
                "app/org.videolan.VLC/x86_64/stable".to_string(),
                "runtime/org.freedesktop.Platform/x86_64/24.08".to_string(),
            ]
        );
        assert!(manifest.online_only_apps.is_empty());
        assert!(
            !stage_dir.join(".ostree").exists(),
            "loose .ostree/ must be removed after packing flatpak-repo.sqfs"
        );
        let sqfs_path = stage_dir.join("flatpak-repo.sqfs");
        assert!(sqfs_path.is_file());
        assert!(manifest.vault_sha256.contains_key("flatpak-repo.sqfs"));
        assert!(stage_dir.join("gfl-cache-manifest.json").is_file());
        let sqfs_reader = backhand::FilesystemReader::from_reader(std::io::BufReader::new(
            std::fs::File::open(&sqfs_path).unwrap(),
        ))
        .unwrap();
        let sqfs_paths: Vec<String> = sqfs_reader
            .files()
            .map(|n| n.fullpath.to_string_lossy().replace('\\', "/"))
            .collect();
        for expected_rel in [
            "/summary.idx",
            "/summary.idx.sig",
            "/gfl-cache-manifest.json",
            "/refs/mirrors/org.flathub.Stable/app/org.videolan.VLC/x86_64/stable",
            "/refs/mirrors/org.flathub.Stable/runtime/org.freedesktop.Platform/x86_64/24.08",
        ] {
            assert!(
                sqfs_paths.iter().any(|p| p == expected_rel),
                "missing `{expected_rel}` inside flatpak-repo.sqfs: {sqfs_paths:?}"
            );
        }
        assert!(!events.is_empty());

        let status = inspect_offline_cache_dir(&cache_dir).unwrap();
        assert!(status.ostree_objects_count >= 7);
        assert_eq!(status.total_bytes, status.ostree_bytes);

        let freed = clear_offline_cache_dir(&cache_dir).unwrap();
        assert_eq!(freed, status.total_bytes);
        let after = inspect_offline_cache_dir(&cache_dir).unwrap();
        assert_eq!(after.total_bytes, 0);
        assert_eq!(after.ostree_objects_count, 0);
    }

    #[tokio::test]
    async fn download_verified_file_falls_back_to_next_mirror_on_checksum_mismatch() {
        let good_payload = b"HEALTHY_MIRROR_CONTENT_BYTES_123456";
        let good_sha = hex::encode(Sha256::digest(good_payload));
        let srv = MockServer::start([
            ("/bad/obj", Route::ok("CORRUPTED_BYTES_FROM_MIRROR_1")),
            ("/good/obj", Route::ok(good_payload.to_vec())),
        ])
        .await;
        let tmp = tempfile::tempdir().unwrap();
        let dest = tmp.path().join("obj.bin");
        let urls = [srv.url("/bad/obj"), srv.url("/good/obj")];
        let (sha, len) = download_verified_file(
            &reqwest::Client::new(),
            &VerifiedFileRequest {
                urls: &urls,
                cache_dest: &dest,
                verify: VerifyMode::RawSha256(&good_sha),
                freshness: CacheFreshness::ContentAddressed,
                magic_ext: None,
                max_bytes: MAX_ASSET_BYTES,
                cancel_flag: None,
            },
            |_, _| {},
        )
        .await
        .unwrap();
        assert_eq!(sha, good_sha);
        assert_eq!(len, good_payload.len() as u64);
        assert_eq!(srv.hits("/bad/obj"), 1);
        assert_eq!(srv.hits("/good/obj"), 1);
    }

    #[tokio::test]
    async fn adversarial_ostree_ref_traversal_is_rejected_cleanly_at_every_layer() {
        let evil_ref = "app/org.evil.App/x86_64/../../../../tmp/pwn";
        assert!(!is_safe_ostree_ref(evil_ref));

        let tmp = tempfile::tempdir().unwrap();
        let stage_repo = tmp.path().join("stage/.ostree/repo");
        std::fs::create_dir_all(&stage_repo).unwrap();

        let direct_err = write_staged_ostree_ref(
            &stage_repo,
            Path::new("refs/heads"),
            evil_ref,
            "19fc9274d48d55510bd0ffea6b48ada77553a73c8a4e7a4e3955971be503b388",
        )
        .unwrap_err();
        assert!(direct_err.to_string().contains("unsafe"), "{direct_err}");

        let raw_summary = build_synthetic_arch_summary(&[(evil_ref, [0xAA; 32], None)]);
        let gz_summary = gzip_bytes(&raw_summary);
        let raw_digest_bytes: [u8; 32] = Sha256::digest(&raw_summary).into();
        let raw_sha_hex = hex::encode(raw_digest_bytes);
        let summary_idx = build_summary_idx_for_x86_64(&raw_digest_bytes);

        let routes: Vec<(String, Route)> = vec![
            ("/flathub/summary.idx".into(), Route::ok(summary_idx)),
            (
                "/flathub/summary.idx.sig".into(),
                Route::ok(b"FAKE_SIG".to_vec()),
            ),
            (
                format!("/flathub/summaries/{raw_sha_hex}.gz"),
                Route::ok(gz_summary),
            ),
        ];
        let leaked: Vec<(&'static str, Route)> = routes
            .into_iter()
            .map(|(k, v)| (&*Box::leak(k.into_boxed_str()), v))
            .collect();
        let srv = MockServer::start(leaked).await;

        let mut cat: RemoteCatalog =
            serde_json::from_str(include_str!("../../../../catalog/catalog.v1.json")).unwrap();
        cat.mirror_pools.get_mut("flathub").unwrap().mirrors = vec![gfl_schema::MirrorEntry {
            id: "official".into(),
            name: "MITM Flathub".into(),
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
                target_disk_serial: None,
            },
            identity: gfl_schema::IdentityConfig {
                display_name: "Alex".into(),
                username: "alex".into(),
                password_sha512: gfl_schema::hash_password_sha512("correct-horse").unwrap(),
                hostname: "alex-pc".into(),
                auto_login: false,
                ssh_authorized_keys: Vec::new(),
                enable_ssh_server: false,
                git_name: None,
                git_email: None,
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
            experience: gfl_schema::ExperienceConfig {
                zero_snap_experience: false,
                ..Default::default()
            },
            software: gfl_schema::SoftwareSelection {
                preset_ids: Vec::new(),
                curated_ids: Vec::new(),
                flatpak_ids: vec!["org.videolan.VLC".into()],
            },
            output: gfl_schema::OutputConfig {
                bundle_offline_packages: true,
                ..Default::default()
            },
        };

        let err = prefetch_offline_bundle(
            &reqwest::Client::new(),
            &intent,
            &cat,
            &tmp.path().join("cache"),
            &tmp.path().join("stage2"),
            None,
            |_| {},
        )
        .await
        .unwrap_err();
        assert!(err.to_string().contains("unsafe"), "{err}");
    }

    #[tokio::test]
    async fn sc03_enforces_16mib_metadata_cap_zero_alloc_magic_check_and_symlink_safe_clear() {
        let tmp = tempfile::tempdir().unwrap();

        let oversized_meta = tmp.path().join("giant.index");
        {
            let f = std::fs::File::create(&oversized_meta).unwrap();
            f.set_len((MAX_OSTREE_META_BYTES as u64) + 1).unwrap();
        }
        let meta_err = read_bounded_meta_file(&oversized_meta, MAX_OSTREE_META_BYTES).unwrap_err();
        assert!(meta_err.to_string().contains("exceeds"), "{meta_err}");

        let bad_cached_deb = tmp.path().join("cache/apt/pkg.deb");
        std::fs::create_dir_all(bad_cached_deb.parent().unwrap()).unwrap();
        std::fs::write(&bad_cached_deb, b"NOT_A_DEBIAN_ARCHIVE").unwrap();
        assert!(!verify_cached_file_magic_noalloc(&bad_cached_deb, None));

        let valid_deb =
            b"!<arch>\ndebian-binary   1700000000  0     0     100644  4         `\n2.0\n".to_vec();
        let srv = MockServer::start([("/pkg.deb", Route::ok(valid_deb.clone()))]).await;
        let deb_urls = [srv.url("/pkg.deb")];
        let (sha, sz) = download_verified_file(
            &reqwest::Client::new(),
            &VerifiedFileRequest {
                urls: &deb_urls,
                cache_dest: &bad_cached_deb,
                verify: VerifyMode::None,
                freshness: CacheFreshness::FloatingDirect {
                    ttl_secs: FLOATING_DIRECT_TTL_SECS,
                },
                magic_ext: None,
                max_bytes: MAX_ASSET_BYTES,
                cancel_flag: None,
            },
            |_, _| {},
        )
        .await
        .unwrap();
        assert_eq!(sz, valid_deb.len() as u64);
        assert_eq!(srv.hits("/pkg.deb"), 1);
        assert!(verify_cached_file_magic_noalloc(&bad_cached_deb, None));

        let (sha2, _) = download_verified_file(
            &reqwest::Client::new(),
            &VerifiedFileRequest {
                urls: &deb_urls,
                cache_dest: &bad_cached_deb,
                verify: VerifyMode::RawSha256(&sha),
                freshness: CacheFreshness::ContentAddressed,
                magic_ext: Some("deb"),
                max_bytes: MAX_ASSET_BYTES,
                cancel_flag: None,
            },
            |_, _| {},
        )
        .await
        .unwrap();
        assert_eq!(sha2, sha);
        assert_eq!(srv.hits("/pkg.deb"), 1);

        #[cfg(unix)]
        {
            let external_dir = tmp.path().join("external-precious");
            std::fs::create_dir_all(&external_dir).unwrap();
            let precious_file = external_dir.join("keep.txt");
            std::fs::write(&precious_file, b"DO_NOT_DELETE").unwrap();

            let cache_root = tmp.path().join("cache");
            std::fs::create_dir_all(cache_root.join("ostree")).unwrap();
            std::os::unix::fs::symlink(&external_dir, cache_root.join("ostree/escaped-dir"))
                .unwrap();

            let status = inspect_offline_cache_dir(&cache_root).unwrap();
            assert_eq!(
                status.ostree_objects_count, 1,
                "only cache/apt/pkg.deb should be counted; symlinked ostree directory must not be traversed"
            );
            assert_eq!(
                status.total_bytes,
                valid_deb.len() as u64,
                "symlinked external file bytes must not be included in inspect_offline_cache_dir"
            );

            let _ = clear_offline_cache_dir(&cache_root).unwrap();
            assert!(
                precious_file.is_file(),
                "clear_offline_cache_dir must never traverse symlinks outside cache_root"
            );
        }
    }

    #[tokio::test]
    async fn gzip_decompressed_verify_handles_real_spec_cache_reuse_tampering_and_bombs() {
        let raw = b"OSTREE_DECOMPRESSED_ARCH_SUMMARY_REAL_SPEC_PAYLOAD_0123456789".repeat(64);
        let raw_sha = hex::encode(Sha256::digest(&raw));
        let gz = gzip_bytes(&raw);
        let gz_sha = hex::encode(Sha256::digest(&gz));
        assert_ne!(raw_sha, gz_sha);

        let mut tampered_gz = gz.clone();
        let mid = tampered_gz.len() / 2;
        tampered_gz[mid] ^= 0xFF;

        let wrong_raw_gz = gzip_bytes(b"DIFFERENT_DECOMPRESSED_CONTENT");
        let bomb_gz = gzip_bytes(&vec![b'A'; 4096]);

        let srv = MockServer::start([
            ("/bad/corrupt.gz", Route::ok(tampered_gz)),
            ("/bad/wrong.gz", Route::ok(wrong_raw_gz)),
            ("/good/sub.gz", Route::ok(gz.clone())),
            ("/bomb/sub.gz", Route::ok(bomb_gz)),
        ])
        .await;

        let tmp = tempfile::tempdir().unwrap();
        let dest = tmp.path().join(format!("{raw_sha}.gz"));

        // 1. Falls back past corrupt + wrong-content mirrors and succeeds on valid `.gz`,
        //    preserving the compressed `.gz` bytes on disk while returning the decompressed SHA-256.
        let gz_urls = [
            srv.url("/bad/corrupt.gz"),
            srv.url("/bad/wrong.gz"),
            srv.url("/good/sub.gz"),
        ];
        let (verified_sha, disk_len) = download_verified_file(
            &reqwest::Client::new(),
            &VerifiedFileRequest {
                urls: &gz_urls,
                cache_dest: &dest,
                verify: VerifyMode::GzipDecompressedSha256 {
                    expected: &raw_sha,
                    max_uncompressed: MAX_ARCH_SUMMARY_BYTES,
                },
                freshness: CacheFreshness::ContentAddressed,
                magic_ext: None,
                max_bytes: MAX_ARCH_SUMMARY_BYTES as u64,
                cancel_flag: None,
            },
            |_, _| {},
        )
        .await
        .unwrap();
        assert_eq!(verified_sha, raw_sha);
        assert_eq!(disk_len, gz.len() as u64);
        assert_eq!(std::fs::read(&dest).unwrap(), gz);
        assert_eq!(srv.hits("/good/sub.gz"), 1);

        // 2. Subsequent call hits content-addressed cache without another HTTP request.
        let good_gz_urls = [srv.url("/good/sub.gz")];
        let (cached_sha, cached_len) = download_verified_file(
            &reqwest::Client::new(),
            &VerifiedFileRequest {
                urls: &good_gz_urls,
                cache_dest: &dest,
                verify: VerifyMode::GzipDecompressedSha256 {
                    expected: &raw_sha,
                    max_uncompressed: MAX_ARCH_SUMMARY_BYTES,
                },
                freshness: CacheFreshness::ContentAddressed,
                magic_ext: None,
                max_bytes: MAX_ARCH_SUMMARY_BYTES as u64,
                cancel_flag: None,
            },
            |_, _| {},
        )
        .await
        .unwrap();
        assert_eq!(cached_sha, raw_sha);
        assert_eq!(cached_len, gz.len() as u64);
        assert_eq!(srv.hits("/good/sub.gz"), 1);

        // 3. Rejects gzip bomb exceeding `max_uncompressed`.
        let bomb_dest = tmp.path().join("bomb.gz");
        let bomb_sha = hex::encode(Sha256::digest(vec![b'A'; 4096]));
        let bomb_urls = [srv.url("/bomb/sub.gz")];
        let bomb_err = download_verified_file(
            &reqwest::Client::new(),
            &VerifiedFileRequest {
                urls: &bomb_urls,
                cache_dest: &bomb_dest,
                verify: VerifyMode::GzipDecompressedSha256 {
                    expected: &bomb_sha,
                    max_uncompressed: 1024,
                },
                freshness: CacheFreshness::ContentAddressed,
                magic_ext: None,
                max_bytes: MAX_ARCH_SUMMARY_BYTES as u64,
                cancel_flag: None,
            },
            |_, _| {},
        )
        .await
        .unwrap_err();
        assert!(bomb_err.to_string().contains("safety cap"), "{bomb_err}");
        assert!(!bomb_dest.exists());
    }

    #[tokio::test]
    async fn flathub_summary_progress_uses_estimated_ref_total_without_overshoot() {
        let raw_summary = build_synthetic_arch_summary(&[]);
        let gz_summary = gzip_bytes(&raw_summary);
        let raw_digest_bytes: [u8; 32] = Sha256::digest(&raw_summary).into();
        let raw_sha_hex = hex::encode(raw_digest_bytes);
        let summary_idx = build_summary_idx_for_x86_64(&raw_digest_bytes);

        let routes: Vec<(String, Route)> = vec![
            ("/flathub/summary.idx".into(), Route::ok(summary_idx)),
            (
                "/flathub/summary.idx.sig".into(),
                Route::ok(b"FAKE_SIG".to_vec()),
            ),
            (
                format!("/flathub/summaries/{raw_sha_hex}.gz"),
                Route::ok(gz_summary),
            ),
        ];
        let leaked: Vec<(&'static str, Route)> = routes
            .into_iter()
            .map(|(k, v)| (&*Box::leak(k.into_boxed_str()), v))
            .collect();
        let srv = MockServer::start(leaked).await;

        let mut cat: RemoteCatalog =
            serde_json::from_str(include_str!("../../../../catalog/catalog.v1.json")).unwrap();
        cat.mirror_pools.get_mut("flathub").unwrap().mirrors = vec![gfl_schema::MirrorEntry {
            id: "official".into(),
            name: "Mock Flathub".into(),
            regions: vec!["global".into()],
            base_url: srv.url("/flathub"),
            official: true,
        }];
        let distro = cat.distro("ubuntu-26.04-lts-desktop").unwrap().clone();
        let intent = UserIntent {
            schema_version: gfl_schema::SCHEMA_VERSION,
            target: gfl_schema::TargetConfig {
                distro_id: distro.id.clone(),
                safety_mode: gfl_schema::SafetyMode::InteractiveStorage,
                include_live_entry: true,
                target_disk_serial: None,
            },
            identity: gfl_schema::IdentityConfig {
                display_name: "Alex".into(),
                username: "alex".into(),
                password_sha512: gfl_schema::hash_password_sha512("correct-horse").unwrap(),
                hostname: "alex-pc".into(),
                auto_login: false,
                ssh_authorized_keys: Vec::new(),
                enable_ssh_server: false,
                git_name: None,
                git_email: None,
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
            experience: gfl_schema::ExperienceConfig {
                zero_snap_experience: false,
                ..Default::default()
            },
            software: gfl_schema::SoftwareSelection {
                preset_ids: Vec::new(),
                curated_ids: Vec::new(),
                flatpak_ids: vec!["org.videolan.VLC".into()],
            },
            output: gfl_schema::OutputConfig {
                bundle_offline_packages: true,
                ..Default::default()
            },
        };
        let flatpak_ids = vec!["org.videolan.VLC".to_string()];

        // 1. With `direct_job_count == 0` and 1 Flatpak app -> `item_index == 0, item_total == 4`.
        let tmp0 = tempfile::tempdir().unwrap();
        let mut events0 = Vec::new();
        let err0 = prefetch_flatpak_ostree_repo(
            &reqwest::Client::new(),
            &OstreePrefetchRequest {
                intent: &intent,
                catalog: &cat,
                distro: &distro,
                flatpak_ids: &flatpak_ids,
                gaming_ready: false,
                needs_ffmpeg_full: false,
                direct_job_count: 0,
                cache_root: &tmp0.path().join("cache"),
                stage_dir: &tmp0.path().join("stage"),
                cancel_flag: None,
            },
            &mut |ev| events0.push(ev),
        )
        .await
        .unwrap_err();
        assert!(
            matches!(err0, DownloadError::OstreeResolution(_)),
            "expected OstreeResolution, got {err0:?}"
        );
        assert!(
            err0.to_string().contains("not found in Flathub summary"),
            "{err0}"
        );
        let summary_ev0 = events0
            .iter()
            .find_map(|ev| match ev {
                OfflineCacheEvent::DownloadingAsset {
                    label,
                    item_index,
                    item_total,
                    ..
                } if label.starts_with("Flathub summary") => Some((*item_index, *item_total)),
                _ => None,
            })
            .expect("expected Flathub summary progress event");
        assert_eq!(summary_ev0, (0, 4));

        // 2. With `direct_job_count == 2` and 1 Flatpak app -> `item_index == 3, item_total == 6`
        //    (not `3/3` which would prematurely hit 100% and stall).
        let tmp2 = tempfile::tempdir().unwrap();
        let mut events2 = Vec::new();
        let err2 = prefetch_flatpak_ostree_repo(
            &reqwest::Client::new(),
            &OstreePrefetchRequest {
                intent: &intent,
                catalog: &cat,
                distro: &distro,
                flatpak_ids: &flatpak_ids,
                gaming_ready: false,
                needs_ffmpeg_full: false,
                direct_job_count: 2,
                cache_root: &tmp2.path().join("cache"),
                stage_dir: &tmp2.path().join("stage"),
                cancel_flag: None,
            },
            &mut |ev| events2.push(ev),
        )
        .await
        .unwrap_err();
        assert!(
            matches!(err2, DownloadError::OstreeResolution(_)),
            "expected OstreeResolution, got {err2:?}"
        );
        assert!(
            err2.to_string().contains("not found in Flathub summary"),
            "{err2}"
        );
        let summary_ev2 = events2
            .iter()
            .find_map(|ev| match ev {
                OfflineCacheEvent::DownloadingAsset {
                    label,
                    item_index,
                    item_total,
                    ..
                } if label.starts_with("Flathub summary") => Some((*item_index, *item_total)),
                _ => None,
            })
            .expect("expected Flathub summary progress event");
        assert_eq!(summary_ev2, (3, 6));
    }

    #[tokio::test]
    async fn resolves_fcitx5_runtime_addons_semantic_branches_without_dragging_redundant_fdo_platform()
     {
        use std::cmp::Ordering;

        // 1. Semantic branch comparator: 6.11 > 6.9, 26.08 > 25.08, 26.08 > 26.08-extra, stable > all.
        assert_eq!(compare_ostree_branches("6.11", "6.9"), Ordering::Greater);
        assert_eq!(compare_ostree_branches("26.08", "25.08"), Ordering::Greater);
        assert_eq!(
            compare_ostree_branches("26.08", "26.08-extra"),
            Ordering::Greater
        );
        assert_eq!(
            compare_ostree_branches("stable", "26.08"),
            Ordering::Greater
        );
        assert_eq!(
            compare_ostree_branches("25.08", "25.08-beta"),
            Ordering::Greater
        );

        let c_fcitx: [u8; 32] = Sha256::digest(b"COMMIT_FCITX5_APP").into();
        let c_zh: [u8; 32] = Sha256::digest(b"COMMIT_FCITX5_CHINESE_ADDONS").into();
        let c_mozc: [u8; 32] = Sha256::digest(b"COMMIT_FCITX5_MOZC").into();
        let c_hangul: [u8; 32] = Sha256::digest(b"COMMIT_FCITX5_HANGUL").into();
        let c_kde_69: [u8; 32] = Sha256::digest(b"COMMIT_KDE_PLATFORM_69").into();
        let c_kde_611: [u8; 32] = Sha256::digest(b"COMMIT_KDE_PLATFORM_611").into();
        let c_gl: [u8; 32] = Sha256::digest(b"COMMIT_GL_DEFAULT_2508").into();
        let c_fdo: [u8; 32] = Sha256::digest(b"COMMIT_FDO_PLATFORM_2508_REDUNDANT").into();
        let c_mh: [u8; 32] = Sha256::digest(b"COMMIT_MANGOHUD_2508").into();

        let raw_summary = build_synthetic_arch_summary(&[
            (
                "app/org.fcitx.Fcitx5/x86_64/stable",
                c_fcitx,
                Some("[Application]\nruntime = org.kde.Platform/x86_64/6.11\n"),
            ),
            (
                "runtime/org.fcitx.Fcitx5.Addon.ChineseAddons/x86_64/stable",
                c_zh,
                Some(
                    "[Runtime]\nname=org.fcitx.Fcitx5.Addon.ChineseAddons\n\
                     [ExtensionOf]\nref = app/org.fcitx.Fcitx5/x86_64/stable\n\
                     runtime = org.kde.Platform/x86_64/6.11\n",
                ),
            ),
            (
                "runtime/org.fcitx.Fcitx5.Addon.Mozc/x86_64/stable",
                c_mozc,
                Some(
                    "[Runtime]\n[ExtensionOf]\nref=app/org.fcitx.Fcitx5/x86_64/stable\n\
                     runtime=org.kde.Platform/x86_64/6.11\n",
                ),
            ),
            (
                "runtime/org.fcitx.Fcitx5.Addon.Hangul/x86_64/stable",
                c_hangul,
                Some("[Runtime]\n[ExtensionOf]\nref=app/org.fcitx.Fcitx5/x86_64/stable\n"),
            ),
            (
                "runtime/org.kde.Platform/x86_64/6.9",
                c_kde_69,
                Some("[Runtime]\nname=org.kde.Platform\n"),
            ),
            (
                "runtime/org.kde.Platform/x86_64/6.11",
                c_kde_611,
                Some(
                    "[Runtime]\nname=org.kde.Platform\n\
                     [Extension org.freedesktop.Platform.GL]\nversions=25.08;1.4\n\
                     [Extension org.freedesktop.Platform.VulkanLayer]\nversion=25.08\n",
                ),
            ),
            // Real Flathub GL.default declares runtime=org.freedesktop.Platform/x86_64/25.08!
            (
                "runtime/org.freedesktop.Platform.GL.default/x86_64/25.08",
                c_gl,
                Some(
                    "[Runtime]\nruntime=org.freedesktop.Platform/x86_64/25.08\n\
                     [ExtensionOf]\nref=runtime/org.freedesktop.Platform/x86_64/25.08\n",
                ),
            ),
            (
                "runtime/org.freedesktop.Platform/x86_64/25.08",
                c_fdo,
                Some("[Runtime]\nname=org.freedesktop.Platform\n"),
            ),
            (
                "runtime/org.freedesktop.Platform.VulkanLayer.MangoHud/x86_64/25.08",
                c_mh,
                Some("[Runtime]\nname=org.freedesktop.Platform.VulkanLayer.MangoHud\n"),
            ),
        ]);
        let arch_refs = crate::gvariant::parse_arch_summary(&raw_summary).unwrap();

        // 2. Semantic selection picks 6.11 over 6.9 (lexicographic .rfind() would wrongly pick 6.9!).
        let picked_kde = find_ostree_ref(&arch_refs, "org.kde.Platform", "x86_64").unwrap();
        assert_eq!(picked_kde.ref_name, "runtime/org.kde.Platform/x86_64/6.11");

        // 3. VulkanLayer branch extraction works for pure KDE runtime.
        let vl_branches = extract_vulkan_layer_branches(
            arch_refs["runtime/org.kde.Platform/x86_64/6.11"]
                .flatpak_metadata_ini
                .as_deref()
                .unwrap(),
            "x86_64",
        )
        .unwrap();
        assert_eq!(vl_branches, vec!["25.08".to_string()]);

        // 4. Transitive resolution for Fcitx5 + all 3 addons + gaming_ready=true:
        //    - resolves runtime/org.fcitx.Fcitx5.Addon.*
        //    - resolves KDE Platform 6.11, GL.default/25.08, and MangoHud/25.08
        //    - MUST NOT drag in redundant runtime/org.freedesktop.Platform/x86_64/25.08!
        let requested = vec![
            "org.fcitx.Fcitx5".to_string(),
            "org.fcitx.Fcitx5.Addon.ChineseAddons".to_string(),
            "org.fcitx.Fcitx5.Addon.Mozc".to_string(),
            "org.fcitx.Fcitx5.Addon.Hangul".to_string(),
        ];
        let (resolved, online_only) =
            resolve_transitive_ostree_refs(&arch_refs, &requested, "x86_64", true, false).unwrap();
        let names: Vec<&str> = resolved.iter().map(|e| e.ref_name.as_str()).collect();
        assert!(online_only.is_empty());
        assert!(names.contains(&"app/org.fcitx.Fcitx5/x86_64/stable"));
        assert!(names.contains(&"runtime/org.fcitx.Fcitx5.Addon.ChineseAddons/x86_64/stable"));
        assert!(names.contains(&"runtime/org.fcitx.Fcitx5.Addon.Mozc/x86_64/stable"));
        assert!(names.contains(&"runtime/org.fcitx.Fcitx5.Addon.Hangul/x86_64/stable"));
        assert!(names.contains(&"runtime/org.kde.Platform/x86_64/6.11"));
        assert!(names.contains(&"runtime/org.freedesktop.Platform.GL.default/x86_64/25.08"));
        assert!(
            names.contains(&"runtime/org.freedesktop.Platform.VulkanLayer.MangoHud/x86_64/25.08")
        );
        assert!(
            !names.contains(&"runtime/org.freedesktop.Platform/x86_64/25.08"),
            "GL.default must NOT drag in ~197 MiB redundant org.freedesktop.Platform: {names:?}"
        );

        // 5. Missing ref and missing required_runtime both fail with OstreeResolution.
        let missing_err = resolve_transitive_ostree_refs(
            &arch_refs,
            &["org.nonexistent.App".to_string()],
            "x86_64",
            false,
            false,
        )
        .unwrap_err();
        assert!(matches!(missing_err, DownloadError::OstreeResolution(_)));

        let broken_summary = build_synthetic_arch_summary(&[(
            "app/org.broken.App/x86_64/stable",
            [0x99; 32],
            Some("[Application]\nruntime=org.missing.Platform/x86_64/99\n"),
        )]);
        let broken_refs = crate::gvariant::parse_arch_summary(&broken_summary).unwrap();
        let rt_err = resolve_transitive_ostree_refs(
            &broken_refs,
            &["org.broken.App".to_string()],
            "x86_64",
            false,
            false,
        )
        .unwrap_err();
        assert!(matches!(rt_err, DownloadError::OstreeResolution(_)));

        // 6. Live verifier dry-run against MockServer verifies summary, .commitmeta, .index, superblock.
        let arch_gz = gzip_bytes(&raw_summary);
        let arch_raw_arr: [u8; 32] = Sha256::digest(&raw_summary).into();
        let arch_raw_sha = hex::encode(arch_raw_arr);
        let summary_idx = build_summary_idx_for_x86_64(&arch_raw_arr);
        let part0_sha: [u8; 32] = Sha256::digest(b"PART0").into();

        let mut routes: Vec<(String, Route)> = vec![
            ("/flathub/summary.idx".into(), Route::ok(summary_idx)),
            (
                "/flathub/summary.idx.sig".into(),
                Route::ok(b"FAKE_SIG".to_vec()),
            ),
            (
                format!("/flathub/summaries/{arch_raw_sha}.gz"),
                Route::ok(arch_gz),
            ),
        ];
        for entry in &resolved {
            let c_hex = &entry.commit_sha256;
            let (d0, d1) = ostree_delta_key(&entry.commit_bytes);
            let sb = build_superblock(&entry.commit_bytes, b"COMMIT", &part0_sha, 5, None);
            let sb_sha: [u8; 32] = Sha256::digest(&sb).into();
            let didx = build_delta_index(c_hex, &sb_sha);
            routes.push((
                format!(
                    "/flathub/objects/{}/{}.commitmeta",
                    &c_hex[..2],
                    &c_hex[2..]
                ),
                Route::ok(b"CMETA".to_vec()),
            ));
            routes.push((
                format!("/flathub/delta-indexes/{d0}/{d1}.index"),
                Route::ok(didx),
            ));
            routes.push((
                format!("/flathub/deltas/{d0}/{d1}/superblock"),
                Route::ok(sb),
            ));
        }
        let leaked: Vec<(&'static str, Route)> = routes
            .into_iter()
            .map(|(k, v)| (&*Box::leak(k.into_boxed_str()), v))
            .collect();
        let srv = MockServer::start(leaked).await;

        let report = verify_flatpak_ostree_refs_live(
            &reqwest::Client::new(),
            &FlatpakLiveVerifyRequest {
                repo_base_url: &srv.url("/flathub"),
                arch: "amd64",
                app_ids: &requested,
                include_mangohud: true,
                max_concurrency: 4,
            },
        )
        .await
        .unwrap();
        assert_eq!(report.arch, "x86_64");
        assert_eq!(report.resolved_refs.len(), resolved.len());
        assert!(report.online_only_apps.is_empty());
    }

    #[tokio::test]
    async fn corrupt_ostree_meta_falls_back_to_healthy_mirror_and_repairs_corrupt_commit() {
        let app_commit = b"OSTREE_COMMIT_APP_VLC_PAYLOAD_02";
        let app_c_arr: [u8; 32] = Sha256::digest(app_commit).into();
        let app_c_hex = hex::encode(app_c_arr);
        let (da0, da1) = ostree_delta_key(&app_c_arr);

        let raw_summary = build_synthetic_arch_summary(&[(
            "app/org.videolan.VLC/x86_64/stable",
            app_c_arr,
            Some("[Application]\nname=org.videolan.VLC\n"),
        )]);
        let arch_gz = gzip_bytes(&raw_summary);
        let arch_raw_arr: [u8; 32] = Sha256::digest(&raw_summary).into();
        let arch_raw_sha = hex::encode(arch_raw_arr);
        let summary_idx = build_summary_idx_for_x86_64(&arch_raw_arr);

        let part0 = b"DELTA_PART_0_FALLBACK_TEST".to_vec();
        let part0_sha: [u8; 32] = Sha256::digest(&part0).into();
        let sb_app = build_superblock(&app_c_arr, app_commit, &part0_sha, part0.len() as u64, None);
        let sb_app_sha: [u8; 32] = Sha256::digest(&sb_app).into();
        let didx_app = build_delta_index(&app_c_hex, &sb_app_sha);
        let valid_cmeta = build_valid_commitmeta(b"REAL_GPG_SIG_PACKET");

        // Mirror #1 serves corrupt `.commitmeta` and corrupt `.index` (truncated garbage).
        // Mirror #2 serves valid GVariant metadata and delta payloads.
        let bad_routes: Vec<(String, Route)> = vec![
            (
                "/flathub/summary.idx".into(),
                Route::ok(summary_idx.clone()),
            ),
            (
                "/flathub/summary.idx.sig".into(),
                Route::ok(b"FAKE_SIG".to_vec()),
            ),
            (
                format!("/flathub/summaries/{arch_raw_sha}.gz"),
                Route::ok(arch_gz.clone()),
            ),
            (
                format!(
                    "/flathub/objects/{}/{}.commitmeta",
                    &app_c_hex[..2],
                    &app_c_hex[2..]
                ),
                Route::ok(b"CORRUPT_NOT_GVARIANT".to_vec()),
            ),
            (
                format!("/flathub/delta-indexes/{da0}/{da1}.index"),
                Route::ok(b"CORRUPT_INDEX".to_vec()),
            ),
        ];
        let good_routes: Vec<(String, Route)> = vec![
            ("/flathub/summary.idx".into(), Route::ok(summary_idx)),
            (
                "/flathub/summary.idx.sig".into(),
                Route::ok(b"FAKE_SIG".to_vec()),
            ),
            (
                format!("/flathub/summaries/{arch_raw_sha}.gz"),
                Route::ok(arch_gz),
            ),
            (
                format!(
                    "/flathub/objects/{}/{}.commitmeta",
                    &app_c_hex[..2],
                    &app_c_hex[2..]
                ),
                Route::ok(valid_cmeta.clone()),
            ),
            (
                format!("/flathub/delta-indexes/{da0}/{da1}.index"),
                Route::ok(didx_app.clone()),
            ),
            (
                format!("/flathub/deltas/{da0}/{da1}/superblock"),
                Route::ok(sb_app),
            ),
            (format!("/flathub/deltas/{da0}/{da1}/0"), Route::ok(part0)),
        ];
        let bad_leaked: Vec<(&'static str, Route)> = bad_routes
            .into_iter()
            .map(|(k, v)| (&*Box::leak(k.into_boxed_str()), v))
            .collect();
        let good_leaked: Vec<(&'static str, Route)> = good_routes
            .into_iter()
            .map(|(k, v)| (&*Box::leak(k.into_boxed_str()), v))
            .collect();
        let bad_srv = MockServer::start(bad_leaked).await;
        let good_srv = MockServer::start(good_leaked).await;

        let mut cat: RemoteCatalog =
            serde_json::from_str(include_str!("../../../../catalog/catalog.v1.json")).unwrap();
        let fh_pool = cat.mirror_pools.get_mut("flathub").unwrap();
        fh_pool.mirrors = vec![
            gfl_schema::MirrorEntry {
                id: "bad-flathub".into(),
                name: "Bad Mock Flathub".into(),
                regions: vec!["global".into()],
                base_url: bad_srv.url("/flathub"),
                official: false,
            },
            gfl_schema::MirrorEntry {
                id: "good-flathub".into(),
                name: "Good Mock Flathub".into(),
                regions: vec!["global".into()],
                base_url: good_srv.url("/flathub"),
                official: true,
            },
        ];
        let mut intent: UserIntent = serde_json::from_str(include_str!(
            "../../../../tests/fixtures/ubuntu-global.json"
        ))
        .unwrap();
        intent.mirrors.flathub = vec![bad_srv.url("/flathub"), good_srv.url("/flathub")];
        intent.software.preset_ids.clear();
        intent.software.curated_ids.clear();
        intent.software.flatpak_ids = vec!["org.videolan.VLC".into()];
        intent.experience.ime_preset = gfl_schema::ImePreset::None;
        intent.experience.zero_snap_experience = false;
        intent.output.bundle_offline_packages = true;

        let tmp = tempfile::tempdir().unwrap();
        let cache_root = tmp.path().join("cache");
        let stage_dir = tmp.path().join("stage");

        // Pre-seed a CORRUPT `.commit` file in `cache_root/ostree/objects/` to verify it is
        // detected by SHA-256 and atomically replaced by the verified commit embedded in the superblock.
        let cached_commit = cache_root
            .join("ostree/objects")
            .join(&app_c_hex[..2])
            .join(format!("{}.commit", &app_c_hex[2..]));
        std::fs::create_dir_all(cached_commit.parent().unwrap()).unwrap();
        std::fs::write(&cached_commit, b"POISONED_COMMIT_BYTES").unwrap();

        let manifest = prefetch_offline_bundle(
            &reqwest::Client::new(),
            &intent,
            &cat,
            &cache_root,
            &stage_dir,
            None,
            |_| {},
        )
        .await
        .expect(
            "corrupt mirror #1 metadata must trigger fallback to mirror #2 without cache poisoning",
        );

        assert_eq!(
            manifest.ostree_refs,
            vec!["app/org.videolan.VLC/x86_64/stable"]
        );
        assert_eq!(std::fs::read(&cached_commit).unwrap(), app_commit);
        let sqfs_path = stage_dir.join("flatpak-repo.sqfs");
        assert!(sqfs_path.is_file());
        let sqfs_reader = backhand::FilesystemReader::from_reader(std::io::BufReader::new(
            std::fs::File::open(&sqfs_path).unwrap(),
        ))
        .unwrap();
        let expected_cmeta_path = format!(
            "/objects/{}/{}.commitmeta",
            &app_c_hex[..2],
            &app_c_hex[2..]
        );
        let node = sqfs_reader
            .files()
            .find(|n| n.fullpath.to_string_lossy().replace('\\', "/") == expected_cmeta_path)
            .expect("commitmeta must be packed inside flatpak-repo.sqfs");
        let backhand::InnerNode::File(file) = &node.inner else {
            panic!("commitmeta must be a regular file");
        };
        let mut extracted = Vec::new();
        std::io::Read::read_to_end(&mut sqfs_reader.file(file).reader(), &mut extracted).unwrap();
        assert_eq!(extracted, valid_cmeta);
    }

    #[test]
    fn offline_bundle_targets_and_tier0_requests_cover_zero_snap_ime_and_skip_i386_steam() {
        let cat: RemoteCatalog =
            serde_json::from_str(include_str!("../../../../catalog/catalog.v1.json")).unwrap();
        let distro = cat.distro("ubuntu-26.04-lts-desktop").unwrap();
        let mut intent: UserIntent = serde_json::from_str(include_str!(
            "../../../../tests/fixtures/ubuntu-global.json"
        ))
        .unwrap();
        intent.software.preset_ids.clear();
        intent.software.curated_ids.clear();
        intent.software.flatpak_ids.clear();
        intent.experience.zero_snap_experience = false;
        intent.experience.ime_preset = gfl_schema::ImePreset::None;
        assert!(!intent_has_offline_bundle_targets(&intent, &cat).unwrap());

        // Zero-Snap alone must qualify for offline bundling.
        intent.experience.zero_snap_experience = true;
        assert!(intent_has_offline_bundle_targets(&intent, &cat).unwrap());
        let resolved_zs = cat.resolve_software_for_distro(&intent, distro).unwrap();
        let pkgs_zs = build_tier0_ubuntu_apt_requests(&intent, &resolved_zs);
        assert!(pkgs_zs.contains(&"flatpak".to_string()));
        assert!(pkgs_zs.contains(&"gnome-software-plugin-flatpak".to_string()));

        // Japanese Mozc / Korean Hangul IMEs must qualify and emit matching IBus packages.
        intent.experience.zero_snap_experience = false;
        intent.experience.ime_preset = gfl_schema::ImePreset::Mozc;
        assert!(intent_has_offline_bundle_targets(&intent, &cat).unwrap());
        let resolved_ja = cat.resolve_software_for_distro(&intent, distro).unwrap();
        assert!(
            build_tier0_ubuntu_apt_requests(&intent, &resolved_ja)
                .contains(&"ibus-mozc".to_string())
        );

        intent.experience.ime_preset = gfl_schema::ImePreset::Hangul;
        let resolved_ko = cat.resolve_software_for_distro(&intent, distro).unwrap();
        assert!(
            build_tier0_ubuntu_apt_requests(&intent, &resolved_ko)
                .contains(&"ibus-hangul".to_string())
        );

        // Steam (`online_stage2_apt` + `requires_i386`) must NOT enter offline `apt-local.sqfs`.
        intent.experience.ime_preset = gfl_schema::ImePreset::None;
        intent.software.curated_ids = vec!["steam".to_string()];
        let resolved_steam = cat.resolve_software_for_distro(&intent, distro).unwrap();
        assert!(
            resolved_steam
                .online_apt_packages
                .contains(&"steam-installer".to_string())
        );
        let pkgs_steam = build_tier0_ubuntu_apt_requests(&intent, &resolved_steam);
        assert!(
            !pkgs_steam
                .iter()
                .any(|p| p == "steam-installer" || p.contains(":i386")),
            "i386 steam-installer must stay out of amd64 offline apt-local.sqfs: {pkgs_steam:?}"
        );
    }
}
