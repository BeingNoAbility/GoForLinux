//! Offline vault (`GFL_VAULT`) prefetching and symlink-safe manifest validation.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use gfl_download::{
    OfflineBundleRequest, OfflineCacheEvent, OfflineCacheManifest,
    intent_has_offline_bundle_targets, prefetch_offline_bundle_with_request,
};
use gfl_schema::{RemoteCatalog, UserIntent};

use crate::EngineError;

const MAX_CACHE_MANIFEST_BYTES: u64 = 4 * 1024 * 1024;
const MAX_STAGE_SCAN_DEPTH: usize = 32;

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

pub struct ResolvedOfflineCache {
    pub stage_dir: Option<PathBuf>,
    pub manifest: Option<OfflineCacheManifest>,
    pub _temp_guard: Option<tempfile::TempDir>,
}

/// Verify an offline cache staging directory handed to a privileged flashing worker contains
/// zero symlinks and a bounded valid `gfl-cache-manifest.json`.
pub fn verify_offline_cache_manifest(
    stage_dir: &Path,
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
    Ok(serde_json::from_slice(&mf_bytes)?)
}

pub struct OfflineCacheRequest<'a> {
    pub intent: &'a UserIntent,
    pub cat: &'a RemoteCatalog,
    pub iso_path: Option<&'a Path>,
    pub cache_root: &'a Path,
    pub bundle_flag: bool,
    pub explicit_dir: Option<PathBuf>,
    pub cancel: Option<&'a AtomicBool>,
}

pub async fn resolve_offline_cache<F>(
    client: &reqwest::Client,
    req: OfflineCacheRequest<'_>,
    on_event: F,
) -> Result<ResolvedOfflineCache, EngineError>
where
    F: FnMut(OfflineCacheEvent),
{
    if let Some(dir) = req.explicit_dir {
        let mf = verify_offline_cache_manifest(&dir)?;
        return Ok(ResolvedOfflineCache {
            stage_dir: Some(dir),
            manifest: Some(mf),
            _temp_guard: None,
        });
    }
    if !(req.bundle_flag || req.intent.output.bundle_offline_packages) {
        return Ok(ResolvedOfflineCache {
            stage_dir: None,
            manifest: None,
            _temp_guard: None,
        });
    }
    if !intent_has_offline_bundle_targets(req.intent, req.cat)? {
        return Ok(ResolvedOfflineCache {
            stage_dir: None,
            manifest: None,
            _temp_guard: None,
        });
    }

    let temp_guard = tempfile::Builder::new()
        .prefix("gfl-offline-stage-")
        .tempdir()?;
    let stage_dir = temp_guard.path().to_path_buf();
    let manifest = prefetch_offline_bundle_with_request(
        client,
        &OfflineBundleRequest {
            intent: req.intent,
            catalog: req.cat,
            iso_path: req.iso_path,
            cache_root: req.cache_root,
            stage_dir: &stage_dir,
            cancel_flag: req.cancel,
        },
        on_event,
    )
    .await?;
    Ok(ResolvedOfflineCache {
        stage_dir: Some(stage_dir),
        manifest: Some(manifest),
        _temp_guard: Some(temp_guard),
    })
}
