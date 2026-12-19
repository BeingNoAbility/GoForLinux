//! Offline package cache (`GFLCACHE`) prefetching, SHA-256 pinning, and privileged manifest verification.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use gfl_download::{
    OfflineCacheEvent, OfflineCacheManifest, intent_has_offline_bundle_targets,
    prefetch_offline_bundle, sha256_file,
};
use gfl_schema::{RemoteCatalog, UserIntent};

use crate::EngineError;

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
/// 1. No symlinks at the top level or under `direct/`.
/// 2. A valid `gfl-cache-manifest.json` whose declared `direct_packages[].sha256` entries match
///    the exact on-disk SHA-256 of every staged direct package file.
///
/// Closes the IPC TOCTOU window where an unprivileged process could swap staged `.deb`/`.rpm`
/// files between manifest creation and privileged flashing.
pub fn verify_offline_cache_manifest_hashes(
    stage_dir: &Path,
) -> Result<OfflineCacheManifest, EngineError> {
    let dir_meta = std::fs::symlink_metadata(stage_dir)?;
    if dir_meta.file_type().is_symlink() || !dir_meta.is_dir() {
        return Err(EngineError::Msg(format!(
            "offline cache path `{}` must be a real non-symlink directory",
            stage_dir.display()
        )));
    }
    let manifest_path = stage_dir.join("gfl-cache-manifest.json");
    let mf_meta = std::fs::symlink_metadata(&manifest_path)?;
    if mf_meta.file_type().is_symlink() || !mf_meta.is_file() {
        return Err(EngineError::Msg(
            "offline cache `gfl-cache-manifest.json` must be a regular non-symlink file".into(),
        ));
    }
    let manifest: OfflineCacheManifest = serde_json::from_slice(&std::fs::read(&manifest_path)?)?;

    for pkg in &manifest.direct_packages {
        if pkg.filename.contains('/') || pkg.filename.contains('\\') || pkg.filename.contains("..")
        {
            return Err(EngineError::Msg(format!(
                "unsafe direct package filename `{}` in gfl-cache-manifest.json",
                pkg.filename
            )));
        }
        let p = stage_dir.join("direct").join(&pkg.filename);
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
