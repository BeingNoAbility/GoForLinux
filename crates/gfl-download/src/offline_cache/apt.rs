//! Pure-Rust live GPG-verified APT + Vendor APT `.deb` prefetcher & `apt-local.sqfs` builder.
//!
//! Uses:
//! - [`crate::openpgp`] (`ubuntu_archive_keyring`, `vendor_apt_keyring`) to verify every APT
//!   `InRelease` / `Release`+`Release.gpg` before parsing any package index.
//! - [`crate::apt_solver`] (`read_iso_baseline_manifest` + `resolvo` CDCL SAT solver) to compute
//!   the minimal missing `.deb` closure on top of `casper/minimal.manifest.full` while strictly
//!   excluding `gnome-software-plugin-snap`.
//! - [`crate::squashfs::pack_directory_to_squashfs`] to pack the verified `.deb` pool + local
//!   `Packages` / `Release` index into a single uncompressed-data `apt-local.sqfs` vault file.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use gfl_http::{join_url, read_bounded_bytes};
use gfl_schema::VendorAptRepoPlan;
use sha2::{Digest, Sha256};

use super::OfflineCacheEvent;
use super::direct::{
    CacheFreshness, VerifiedFileRequest, VerifyMode, download_verified_file, link_or_copy,
};
use crate::apt_solver::{
    AptSolveOptions, DebPackage, parse_packages_index, read_iso_baseline_manifest,
    solve_missing_debs_with_options, write_local_apt_index,
};
use crate::deb_extract::{
    decompress_apt_index, fetch_verified_apt_release, parse_inrelease_sha256,
};
use crate::openpgp::{TrustedKeyring, ubuntu_archive_keyring, vendor_apt_keyring};
use crate::squashfs::pack_directory_to_squashfs;
use crate::{DownloadError, is_cancelled};

/// Debian `ar` archive lead magic (`!<arch>\n`).
pub(super) const DEB_ARCHIVE_MAGIC: &[u8] = b"!<arch>\n";

const MAX_APT_INDEX_BYTES: usize = 32 * 1024 * 1024;
const MAX_SINGLE_DEB_BYTES: u64 = 512 * 1024 * 1024;

/// Verify that the leading bytes of a downloaded `.deb` package start with the standard
/// Debian `ar` archive signature (`!<arch>\n`).
pub(super) fn verify_deb_magic(prefix: &[u8]) -> Result<(), String> {
    if prefix.starts_with(DEB_ARCHIVE_MAGIC) {
        Ok(())
    } else {
        Err("downloaded `.deb` lacks Debian `!<arch>` archive magic header".into())
    }
}

pub struct AptVaultPrefetchRequest<'a> {
    pub ubuntu_mirrors: &'a [String],
    pub codename: &'a str,
    pub requested_packages: &'a [String],
    pub vendor_repos: &'a [VendorAptRepoPlan],
    pub iso_path: Option<&'a Path>,
    pub cache_root: &'a Path,
    pub stage_dir: &'a Path,
    pub cancel_flag: Option<&'a AtomicBool>,
    pub disallow_dkms: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AptVaultPrefetchResult {
    pub sqfs_path: PathBuf,
    pub packages: Vec<String>,
    pub sqfs_bytes: u64,
}

async fn fetch_verified_component_packages(
    client: &reqwest::Client,
    repo_base: &str,
    suite: &str,
    components: &[&str],
    keyring: &TrustedKeyring,
) -> Result<Vec<DebPackage>, DownloadError> {
    let release_txt = fetch_verified_apt_release(client, repo_base, suite, keyring).await?;
    let sha_map = parse_inrelease_sha256(&release_txt);
    let mut all_pkgs = Vec::new();

    for &comp in components {
        let candidates = [
            format!("{comp}/binary-amd64/Packages.xz"),
            format!("{comp}/binary-amd64/Packages.gz"),
            format!("{comp}/binary-amd64/Packages"),
        ];
        let Some((rel, (exp_sha, _))) = candidates
            .iter()
            .find_map(|rel| sha_map.get(rel).map(|e| (rel.clone(), e.clone())))
        else {
            continue;
        };
        let url = join_url(repo_base, &format!("dists/{suite}/{rel}"));
        let resp = client
            .get(&url)
            .timeout(Duration::from_secs(60))
            .send()
            .await
            .and_then(|r| r.error_for_status())
            .map_err(|e| DownloadError::Checksum(format!("GET {url}: {e}")))?;
        let raw = read_bounded_bytes(resp, MAX_APT_INDEX_BYTES, false, None, None)
            .await
            .map_err(|e| DownloadError::Checksum(format!("read {url}: {e}")))?;
        let actual = hex::encode(Sha256::digest(&raw));
        if !actual.eq_ignore_ascii_case(&exp_sha) {
            return Err(DownloadError::ChecksumMismatch {
                expected: exp_sha,
                actual,
            });
        }
        let text = decompress_apt_index(&raw, &rel)?;
        all_pkgs.extend(parse_packages_index(&text, repo_base));
    }
    Ok(all_pkgs)
}

/// Resolve, download, SHA-256 verify, and pack the minimal missing `.deb` closure for Ubuntu
/// Tier-0 + GPG-signed vendor APT apps into `<stage_dir>/apt-local.sqfs`.
pub async fn prefetch_apt_squashfs_vault(
    client: &reqwest::Client,
    req: &AptVaultPrefetchRequest<'_>,
    mut on_event: impl FnMut(OfflineCacheEvent),
) -> Result<Option<AptVaultPrefetchResult>, DownloadError> {
    if is_cancelled(req.cancel_flag) {
        return Err(DownloadError::Cancelled);
    }

    let mut requested: Vec<String> = req
        .requested_packages
        .iter()
        .filter(|p| !p.contains(":i386") && p.as_str() != "steam-installer")
        .cloned()
        .collect();
    for v in req.vendor_repos {
        for p in &v.packages {
            if !p.contains(":i386") && p != "steam-installer" && !requested.contains(p) {
                requested.push(p.clone());
            }
        }
    }
    if requested.is_empty() {
        return Ok(None);
    }

    let baseline: BTreeMap<String, String> = match req.iso_path {
        Some(iso) => {
            let iso_owned = iso.to_path_buf();
            tokio::task::spawn_blocking(move || read_iso_baseline_manifest(&iso_owned))
                .await
                .map_err(|e| DownloadError::Checksum(e.to_string()))??
        }
        None => BTreeMap::new(),
    };

    // 1. Fetch GPG-verified Ubuntu GA + `-updates` + `-security` pockets from fastest working
    // mirror so Ubuntu point-release ISO baseline packages (e.g. 26.04.1) match exact versions.
    let mut available = Vec::new();
    let mut mirror_errs = Vec::new();
    let mut selected_ubuntu_mirror: Option<String> = None;
    let pockets = [
        req.codename.to_string(),
        format!("{}-updates", req.codename),
        format!("{}-security", req.codename),
    ];
    for mirror in req.ubuntu_mirrors {
        if is_cancelled(req.cancel_flag) {
            return Err(DownloadError::Cancelled);
        }
        match fetch_verified_component_packages(
            client,
            mirror,
            &pockets[0],
            &["main", "universe", "restricted", "multiverse"],
            ubuntu_archive_keyring(),
        )
        .await
        {
            Ok(mut pkgs) if !pkgs.is_empty() => {
                // Best-effort merge of -updates and -security pockets from the same verified mirror.
                for extra_suite in &pockets[1..] {
                    if let Ok(extra) = fetch_verified_component_packages(
                        client,
                        mirror,
                        extra_suite,
                        &["main", "universe", "restricted", "multiverse"],
                        ubuntu_archive_keyring(),
                    )
                    .await
                    {
                        pkgs.extend(extra);
                    }
                }
                available = pkgs;
                selected_ubuntu_mirror = Some(mirror.trim_end_matches('/').to_string());
                break;
            }
            Ok(_) => mirror_errs.push(format!("{mirror}: empty Packages index")),
            Err(e) => mirror_errs.push(format!("{mirror}: {e}")),
        }
    }
    if available.is_empty() {
        return Err(DownloadError::AllMirrorsFailed(mirror_errs.join("; ")));
    }

    // 2. Fetch GPG-verified third-party vendor APT Packages indexes (VS Code, Chrome, Edge).
    for vendor in req.vendor_repos {
        if is_cancelled(req.cancel_flag) {
            return Err(DownloadError::Cancelled);
        }
        let keyring = vendor_apt_keyring(&vendor.id).ok_or_else(|| {
            DownloadError::Checksum(format!(
                "no embedded OpenPGP keyring configured for vendor APT repo `{}`",
                vendor.id
            ))
        })?;
        let vendor_pkgs = fetch_verified_component_packages(
            client,
            &vendor.repo_url,
            &vendor.suite,
            &[vendor.component.as_str()],
            keyring,
        )
        .await?;
        available.extend(vendor_pkgs);
    }

    // Deduplicate multi-pocket merges by `(name, version, arch)` keeping the latest stanza.
    let mut dedup: BTreeMap<(String, String, String), DebPackage> = BTreeMap::new();
    for pkg in available {
        dedup.insert(
            (
                pkg.name.clone(),
                pkg.version.clone(),
                pkg.architecture.clone(),
            ),
            pkg,
        );
    }
    let available: Vec<DebPackage> = dedup.into_values().collect();

    // 3. Solve minimal missing `.deb` closure in pure Rust with `resolvo`.
    let req_clone = requested.clone();
    let solve_opts = AptSolveOptions {
        disallow_dkms: req.disallow_dkms,
    };
    let missing_debs = tokio::task::spawn_blocking(move || {
        solve_missing_debs_with_options(&baseline, available, &req_clone, solve_opts)
    })
    .await
    .map_err(|e| DownloadError::Checksum(e.to_string()))??;

    if missing_debs.is_empty() {
        return Ok(None);
    }

    // 4. Download & SHA-256 verify every missing `.deb` into persistent cache + temp repo tree.
    let apt_cache_dir = req.cache_root.join("apt").join("pool");
    tokio::fs::create_dir_all(&apt_cache_dir).await?;
    let tmp_repo = tempfile::Builder::new()
        .prefix("gfl-apt-sqfs-src-")
        .tempdir()?;
    let tmp_pool = tmp_repo.path().join("pool");
    tokio::fs::create_dir_all(&tmp_pool).await?;

    let mut indexed_debs: Vec<(DebPackage, String)> = Vec::with_capacity(missing_debs.len());
    let total_items = missing_debs.len();

    for (idx, deb) in missing_debs.into_iter().enumerate() {
        if is_cancelled(req.cancel_flag) {
            return Err(DownloadError::Cancelled);
        }
        let basename = Path::new(&deb.filename)
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|n| !n.is_empty() && !n.contains('/') && !n.contains('\\'))
            .unwrap_or("pkg.deb")
            .to_string();
        let shard = &deb.sha256[..2];
        let cache_dest = apt_cache_dir
            .join(shard)
            .join(format!("{}-{basename}", &deb.sha256[..12]));
        let mut candidate_urls = vec![join_url(&deb.repo_base, &deb.filename)];
        if selected_ubuntu_mirror.as_deref() == Some(deb.repo_base.as_str()) {
            for m in req.ubuntu_mirrors {
                let alt = join_url(m, &deb.filename);
                if !candidate_urls.contains(&alt) {
                    candidate_urls.push(alt);
                }
            }
        }
        let label = format!("{} ({})", deb.name, deb.version);
        download_verified_file(
            client,
            &VerifiedFileRequest {
                urls: &candidate_urls,
                cache_dest: &cache_dest,
                verify: VerifyMode::RawSha256(&deb.sha256),
                freshness: CacheFreshness::ContentAddressed,
                magic_ext: Some("deb"),
                max_bytes: MAX_SINGLE_DEB_BYTES,
                cancel_flag: req.cancel_flag,
            },
            |done, total| {
                on_event(OfflineCacheEvent::DownloadingAsset {
                    label: label.clone(),
                    item_index: idx + 1,
                    item_total: total_items,
                    bytes_done: done,
                    bytes_total: total.max(done),
                });
            },
        )
        .await?;

        let stage_rel = format!("pool/{basename}");
        let _ = link_or_copy(&cache_dest, &tmp_pool.join(&basename))?;
        indexed_debs.push((deb, stage_rel));
    }

    // 5. Write local APT `Packages` + `Release` index and pack into `<stage_dir>/apt-local.sqfs`.
    let sqfs_path = req.stage_dir.join("apt-local.sqfs");
    let sqfs_out = sqfs_path.clone();
    let repo_root = tmp_repo.path().to_path_buf();
    let pkg_names: Vec<String> = indexed_debs.iter().map(|(d, _)| d.name.clone()).collect();
    let sqfs_bytes = tokio::task::spawn_blocking(move || -> Result<u64, DownloadError> {
        write_local_apt_index(&repo_root, &indexed_debs)?;
        pack_directory_to_squashfs(&repo_root, &sqfs_out)
    })
    .await
    .map_err(|e| DownloadError::Checksum(e.to_string()))??;

    Ok(Some(AptVaultPrefetchResult {
        sqfs_path,
        packages: pkg_names,
        sqfs_bytes,
    }))
}
