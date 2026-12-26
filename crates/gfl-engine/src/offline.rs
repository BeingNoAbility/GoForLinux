//! Offline package cache (`GFLCACHE`) prefetching, SHA-256 pinning, and privileged manifest verification.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::AtomicBool;

use gfl_download::{
    OfflineCacheEvent, OfflineCacheManifest, intent_has_offline_bundle_targets,
    prefetch_offline_bundle, sha256_file,
};
use gfl_schema::{RemoteCatalog, UserIntent};

use crate::EngineError;

const MAX_CACHE_MANIFEST_BYTES: u64 = 4 * 1024 * 1024;
const MAX_STAGE_SCAN_DEPTH: usize = 32;

fn is_single_safe_filename(name: &str) -> bool {
    if name.is_empty()
        || name.contains('/')
        || name.contains('\\')
        || name.contains(':')
        || name.contains('\0')
        || name == "."
        || name == ".."
    {
        return false;
    }
    let mut comps = Path::new(name).components();
    matches!(comps.next(), Some(Component::Normal(_))) && comps.next().is_none()
}

fn ensure_tree_contains_no_symlinks(dir: &Path, depth: usize) -> Result<(), EngineError> {
    if depth > MAX_STAGE_SCAN_DEPTH {
        return Err(EngineError::Msg(format!(
            "offline cache directory `{}` exceeds maximum nesting depth ({MAX_STAGE_SCAN_DEPTH})",
            dir.display()
        )));
    }
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let meta = std::fs::symlink_metadata(&path)?;
        if meta.file_type().is_symlink() {
            return Err(EngineError::Msg(format!(
                "refusing symlink `{}` inside offline cache directory",
                path.display()
            )));
        }
        if meta.is_dir() {
            ensure_tree_contains_no_symlinks(&path, depth + 1)?;
        } else if !meta.is_file() {
            return Err(EngineError::Msg(format!(
                "refusing non-regular entry `{}` inside offline cache directory",
                path.display()
            )));
        }
    }
    Ok(())
}

/// Result of resolving an offline package cache stage directory (either caller-provided or freshly
/// prefetched into a managed temporary directory).
pub struct ResolvedOfflineCache {
    pub stage_dir: Option<PathBuf>,
    pub pinned_direct_shas: BTreeMap<String, String>,
    pub manifest: Option<OfflineCacheManifest>,
    /// Keeps any freshly created temporary staging directory alive until dropped.
    pub _temp_guard: Option<tempfile::TempDir>,
}

/// Inspect an explicit `offline_cache_dir` for pre-downloaded direct `.deb`/`.rpm` packages so
/// SHA-256 pinning works identically whether prefetching live or reusing a staged directory.
pub fn collect_pinned_hashes_from_stage_dir(
    dir: &Path,
    intent: &UserIntent,
    cat: &RemoteCatalog,
) -> Result<BTreeMap<String, String>, EngineError> {
    let mut map = BTreeMap::new();
    let direct_dir = dir.join("direct");
    if !direct_dir.is_dir() {
        return Ok(map);
    }
    let Ok(distro) = cat.distro(&intent.target.distro_id) else {
        return Ok(map);
    };
    let ext = match distro.family {
        gfl_schema::DistroFamily::Ubuntu => "deb",
        gfl_schema::DistroFamily::Fedora => "rpm",
    };
    for app in &cat.curated_apps {
        let candidate = direct_dir.join(format!("{}.{ext}", app.id));
        if let Ok(meta) = std::fs::symlink_metadata(&candidate)
            && !meta.file_type().is_symlink()
            && meta.is_file()
        {
            map.insert(app.id.clone(), sha256_file(&candidate)?);
        }
    }
    Ok(map)
}

/// Verify that an offline cache staging directory handed to a privileged flashing worker contains:
/// 1. No symlinks anywhere under `stage_dir` (including `direct/` and `.ostree/`).
/// 2. A bounded (`<= 4 MiB`), valid `gfl-cache-manifest.json` whose declared
///    `direct_packages[].filename` values are single safe filenames (blocking Windows `D:evil.deb`
///    drive-prefix escapes) and whose SHA-256 hashes match every file on disk under `direct/`
///    (with zero unlisted files).
pub fn verify_offline_cache_manifest_hashes(
    stage_dir: &Path,
) -> Result<OfflineCacheManifest, EngineError> {
    verify_offline_cache_manifest_hashes_with_expected(stage_dir, None)
}

/// Same as [`verify_offline_cache_manifest_hashes`], additionally enforcing exact 1:1 agreement
/// between `manifest.direct_packages` and a caller-pinned `expected_direct` (`app_id -> sha256`)
/// map when `Some`.
pub fn verify_offline_cache_manifest_hashes_with_expected(
    stage_dir: &Path,
    expected_direct: Option<&BTreeMap<String, String>>,
) -> Result<OfflineCacheManifest, EngineError> {
    let dir_meta = std::fs::symlink_metadata(stage_dir)?;
    if dir_meta.file_type().is_symlink() || !dir_meta.is_dir() {
        return Err(EngineError::Msg(format!(
            "offline cache path `{}` must be a real non-symlink directory",
            stage_dir.display()
        )));
    }
    ensure_tree_contains_no_symlinks(stage_dir, 0)?;

    let manifest_path = stage_dir.join("gfl-cache-manifest.json");
    let mf_meta = std::fs::symlink_metadata(&manifest_path)?;
    if mf_meta.file_type().is_symlink() || !mf_meta.is_file() {
        return Err(EngineError::Msg(
            "offline cache `gfl-cache-manifest.json` must be a regular non-symlink file".into(),
        ));
    }
    if mf_meta.len() > MAX_CACHE_MANIFEST_BYTES {
        return Err(EngineError::Msg(format!(
            "offline cache `gfl-cache-manifest.json` exceeds {MAX_CACHE_MANIFEST_BYTES}-byte limit"
        )));
    }
    let mut mf_bytes = Vec::new();
    std::fs::File::open(&manifest_path)?
        .take(MAX_CACHE_MANIFEST_BYTES + 1)
        .read_to_end(&mut mf_bytes)?;
    if mf_bytes.len() as u64 > MAX_CACHE_MANIFEST_BYTES {
        return Err(EngineError::Msg(format!(
            "offline cache `gfl-cache-manifest.json` exceeds {MAX_CACHE_MANIFEST_BYTES}-byte limit"
        )));
    }
    let manifest: OfflineCacheManifest = serde_json::from_slice(&mf_bytes)?;

    let direct_dir = stage_dir.join("direct");
    let direct_exists = match std::fs::symlink_metadata(&direct_dir) {
        Ok(m) => {
            if m.file_type().is_symlink() || !m.is_dir() {
                return Err(EngineError::Msg(
                    "offline cache `direct/` must be a real non-symlink directory".into(),
                ));
            }
            true
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        Err(e) => return Err(EngineError::Io(e)),
    };

    let mut declared_filenames = BTreeSet::new();
    let mut declared_by_app: BTreeMap<String, String> = BTreeMap::new();
    for pkg in &manifest.direct_packages {
        if !is_single_safe_filename(&pkg.filename) {
            return Err(EngineError::Msg(format!(
                "unsafe direct package filename `{}` in gfl-cache-manifest.json",
                pkg.filename
            )));
        }
        if !direct_exists {
            return Err(EngineError::Msg(format!(
                "staged direct package `{}` missing (`direct/` directory does not exist)",
                pkg.filename
            )));
        }
        if !declared_filenames.insert(pkg.filename.clone()) {
            return Err(EngineError::Msg(format!(
                "duplicate direct package filename `{}` in gfl-cache-manifest.json",
                pkg.filename
            )));
        }
        let p = direct_dir.join(&pkg.filename);
        let p_meta = std::fs::symlink_metadata(&p)?;
        if p_meta.file_type().is_symlink() || !p_meta.is_file() {
            return Err(EngineError::Msg(format!(
                "staged direct package `{}` must be a regular non-symlink file",
                pkg.filename
            )));
        }
        let actual = sha256_file(&p)?;
        if !actual.eq_ignore_ascii_case(&pkg.sha256) {
            return Err(EngineError::Msg(format!(
                "staged direct package `{}` SHA-256 mismatch (manifest={}, actual={})",
                pkg.filename, pkg.sha256, actual
            )));
        }
        declared_by_app.insert(pkg.app_id.clone(), actual);
    }

    // Refuse unlisted files inside `direct/` so unverified payloads cannot be smuggled onto GFLCACHE.
    if direct_exists {
        for entry in std::fs::read_dir(&direct_dir)? {
            let entry = entry?;
            let fname = entry.file_name().to_string_lossy().into_owned();
            if !declared_filenames.contains(&fname) {
                return Err(EngineError::Msg(format!(
                    "unlisted file `{fname}` found inside offline cache `direct/` directory"
                )));
            }
        }
    }

    if let Some(expected) = expected_direct {
        if declared_by_app.len() != expected.len() {
            return Err(EngineError::Msg(format!(
                "offline cache direct package count mismatch (manifest={}, expected={})",
                declared_by_app.len(),
                expected.len()
            )));
        }
        for (app_id, exp_sha) in expected {
            let Some(actual_sha) = declared_by_app.get(app_id) else {
                return Err(EngineError::Msg(format!(
                    "expected staged direct package `{app_id}` missing from gfl-cache-manifest.json"
                )));
            };
            if !actual_sha.eq_ignore_ascii_case(exp_sha) {
                return Err(EngineError::Msg(format!(
                    "staged direct package `{app_id}` SHA-256 mismatch against expected pin"
                )));
            }
        }
    }

    Ok(manifest)
}

/// Request payload for [`resolve_offline_cache`].
pub struct OfflineCacheRequest<'a> {
    pub intent: &'a UserIntent,
    pub cat: &'a RemoteCatalog,
    pub cache_root: &'a Path,
    pub bundle_flag: bool,
    pub explicit_dir: Option<PathBuf>,
    pub cancel: Option<&'a AtomicBool>,
}

/// Resolve an offline package cache stage directory (either explicit or prefetched via `gfl-download`).
pub async fn resolve_offline_cache<F>(
    client: &reqwest::Client,
    req: OfflineCacheRequest<'_>,
    on_event: F,
) -> Result<ResolvedOfflineCache, EngineError>
where
    F: FnMut(OfflineCacheEvent),
{
    let OfflineCacheRequest {
        intent,
        cat,
        cache_root,
        bundle_flag,
        explicit_dir,
        cancel,
    } = req;
    if let Some(dir) = explicit_dir {
        let pinned = collect_pinned_hashes_from_stage_dir(&dir, intent, cat)?;
        return Ok(ResolvedOfflineCache {
            stage_dir: Some(dir),
            pinned_direct_shas: pinned,
            manifest: None,
            _temp_guard: None,
        });
    }
    if !(bundle_flag || intent.output.bundle_offline_packages) {
        return Ok(ResolvedOfflineCache {
            stage_dir: None,
            pinned_direct_shas: BTreeMap::new(),
            manifest: None,
            _temp_guard: None,
        });
    }
    if !intent_has_offline_bundle_targets(intent, cat)? {
        return Ok(ResolvedOfflineCache {
            stage_dir: None,
            pinned_direct_shas: BTreeMap::new(),
            manifest: None,
            _temp_guard: None,
        });
    }

    let temp_guard = tempfile::Builder::new()
        .prefix("gfl-offline-stage-")
        .tempdir()?;
    let stage_dir = temp_guard.path().to_path_buf();
    let manifest = prefetch_offline_bundle(
        client, intent, cat, cache_root, &stage_dir, cancel, on_event,
    )
    .await?;
    let pinned: BTreeMap<String, String> = manifest
        .direct_packages
        .iter()
        .map(|p| (p.app_id.clone(), p.sha256.clone()))
        .collect();
    Ok(ResolvedOfflineCache {
        stage_dir: Some(stage_dir),
        pinned_direct_shas: pinned,
        manifest: Some(manifest),
        _temp_guard: Some(temp_guard),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use gfl_download::{OfflineCacheManifest, StagedDirectPackage};

    fn write_manifest(dir: &Path, pkgs: Vec<StagedDirectPackage>) {
        let mf = OfflineCacheManifest {
            schema_version: 1,
            distro_id: "ubuntu-26.04-lts-desktop".into(),
            direct_packages: pkgs,
            flatpak_apps: Vec::new(),
            ostree_refs: Vec::new(),
            online_only_apps: Vec::new(),
            total_bytes: 0,
        };
        std::fs::write(
            dir.join("gfl-cache-manifest.json"),
            serde_json::to_vec(&mf).unwrap(),
        )
        .unwrap();
    }

    #[test]
    fn rejects_windows_drive_prefix_escape_and_unlisted_direct_files() {
        let tmp = tempfile::tempdir().unwrap();
        let direct = tmp.path().join("direct");
        std::fs::create_dir_all(&direct).unwrap();

        // 1. Windows drive-prefix escape `D:evil.deb` must fail closed on every OS.
        write_manifest(
            tmp.path(),
            vec![StagedDirectPackage {
                app_id: "chrome".into(),
                filename: "D:evil.deb".into(),
                sha256: "0".repeat(64),
                size_bytes: 4,
            }],
        );
        let err = verify_offline_cache_manifest_hashes(tmp.path())
            .unwrap_err()
            .to_string();
        assert!(err.contains("unsafe direct package filename"), "{err}");

        // 2. Valid package passes, but smuggling an unlisted file into `direct/` fails closed.
        let deb = direct.join("chrome.deb");
        std::fs::write(&deb, b"!<arch>\nfake").unwrap();
        let sha = sha256_file(&deb).unwrap();
        write_manifest(
            tmp.path(),
            vec![StagedDirectPackage {
                app_id: "chrome".into(),
                filename: "chrome.deb".into(),
                sha256: sha.clone(),
                size_bytes: 12,
            }],
        );
        let expected = BTreeMap::from([("chrome".to_string(), sha.clone())]);
        assert!(
            verify_offline_cache_manifest_hashes_with_expected(tmp.path(), Some(&expected)).is_ok()
        );

        std::fs::write(direct.join("smuggled.deb"), b"evil").unwrap();
        let err = verify_offline_cache_manifest_hashes_with_expected(tmp.path(), Some(&expected))
            .unwrap_err()
            .to_string();
        assert!(err.contains("unlisted file"), "{err}");
        std::fs::remove_file(direct.join("smuggled.deb")).unwrap();

        // 3. Expected pin mismatch (self-referential manifest rewrite) must be rejected.
        let wrong_expected = BTreeMap::from([("chrome".to_string(), "f".repeat(64))]);
        let err =
            verify_offline_cache_manifest_hashes_with_expected(tmp.path(), Some(&wrong_expected))
                .unwrap_err()
                .to_string();
        assert!(err.contains("expected pin"), "{err}");
    }
}
