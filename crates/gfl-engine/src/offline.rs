//! Offline vault (`GFL_VAULT`) prefetching and symlink-safe manifest + SHA-256 validation.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use gfl_download::{
    OfflineBundleRequest, OfflineCacheEvent, OfflineCacheManifest,
    intent_has_offline_bundle_targets, prefetch_offline_bundle_with_request, sha256_file,
};
use gfl_schema::{GeneratedPayload, RemoteCatalog, TargetPlanMeta, UserIntent};

use crate::EngineError;

const MAX_CACHE_MANIFEST_BYTES: u64 = 4 * 1024 * 1024;
const ALLOWED_VAULT_SQFS_FILES: &[&str] = &["apt-local.sqfs", "flatpak-repo.sqfs"];
const ALLOWED_STAGE_FILES: &[&str] = &[
    "gfl-cache-manifest.json",
    "apt-local.sqfs",
    "flatpak-repo.sqfs",
];

fn is_valid_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn collect_verified_flat_stage_files(dir: &Path) -> Result<BTreeSet<String>, EngineError> {
    let mut sqfs_files = BTreeSet::new();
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
        if !meta.is_file() {
            return Err(EngineError::Msg(format!(
                "refusing directory or non-regular entry `{}` inside flat offline vault stage directory",
                path.display()
            )));
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if !ALLOWED_STAGE_FILES.contains(&name.as_str()) {
            return Err(EngineError::Msg(format!(
                "refusing unregistered file `{name}` inside offline vault stage directory"
            )));
        }
        if ALLOWED_VAULT_SQFS_FILES.contains(&name.as_str()) {
            sqfs_files.insert(name);
        }
    }
    Ok(sqfs_files)
}

pub struct ResolvedOfflineCache {
    pub stage_dir: Option<PathBuf>,
    pub manifest: Option<OfflineCacheManifest>,
    pub _temp_guard: Option<tempfile::TempDir>,
}

/// Verify an offline cache staging directory handed to a privileged flashing worker contains
/// ONLY allowlisted regular non-symlink files (`gfl-cache-manifest.json`, `apt-local.sqfs`,
/// `flatpak-repo.sqfs`), a bounded valid `gfl-cache-manifest.json`, and matching recomputed
/// SHA-256 digests for every `.sqfs` vault file present.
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
    let present_sqfs = collect_verified_flat_stage_files(stage_dir)?;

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

    // Reject unknown keys in `vault_sha256` and require 1:1 bijection with staged `.sqfs` files.
    let manifest_keys: BTreeSet<String> = manifest.vault_sha256.keys().cloned().collect();
    for (name, exp_sha) in &manifest.vault_sha256 {
        if !ALLOWED_VAULT_SQFS_FILES.contains(&name.as_str()) {
            return Err(EngineError::Msg(format!(
                "offline cache manifest references disallowed vault file `{name}`"
            )));
        }
        if !is_valid_sha256_hex(exp_sha) {
            return Err(EngineError::Msg(format!(
                "offline cache manifest has malformed SHA-256 for `{name}`"
            )));
        }
    }
    if manifest_keys != present_sqfs {
        return Err(EngineError::Msg(format!(
            "offline vault file set mismatch (staged: {:?}, manifest: {:?})",
            present_sqfs, manifest_keys
        )));
    }

    // Recompute SHA-256 of every staged `.sqfs` file inside the privileged boundary.
    for (name, exp_sha) in &manifest.vault_sha256 {
        let p = stage_dir.join(name);
        let meta = std::fs::symlink_metadata(&p)?;
        if meta.file_type().is_symlink() || !meta.is_file() {
            return Err(EngineError::Msg(format!(
                "vault file `{name}` is not a regular non-symlink file"
            )));
        }
        let actual = sha256_file(&p)?;
        if !actual.eq_ignore_ascii_case(exp_sha) {
            return Err(EngineError::Msg(format!(
                "vault `{name}` SHA-256 mismatch (expected {exp_sha}, got {actual})"
            )));
        }
    }
    Ok(manifest)
}

/// Extract the pinned `vault_sha256` map from `GeneratedPayload`'s `00-plan-meta.json`.
pub fn extract_payload_vault_sha256(
    payload: &GeneratedPayload,
) -> Result<BTreeMap<String, String>, EngineError> {
    let meta_file = payload
        .overlay_files
        .iter()
        .find(|f| f.path == "gfl/payload/00-plan-meta.json" || f.path.ends_with("/00-plan-meta.json"))
        .ok_or_else(|| {
            EngineError::Msg(
                "payload is missing `gfl/payload/00-plan-meta.json` required to pin offline vault SHA-256"
                    .into(),
            )
        })?;
    let meta: TargetPlanMeta = serde_json::from_slice(&meta_file.contents).map_err(|e| {
        EngineError::Msg(format!(
            "invalid `00-plan-meta.json` in payload while verifying offline vault: {e}"
        ))
    })?;
    Ok(meta.vault_sha256)
}

/// Privileged-boundary verification ensuring `stage_dir` passes allowlist + `.sqfs` SHA-256
/// recomputation AND matches the exact `vault_sha256` pinned inside `payload`'s `00-plan-meta.json`.
pub fn verify_offline_cache_against_payload(
    stage_dir: &Path,
    payload: &GeneratedPayload,
) -> Result<OfflineCacheManifest, EngineError> {
    let manifest = verify_offline_cache_manifest(stage_dir)?;
    let pinned = extract_payload_vault_sha256(payload)?;
    if manifest.vault_sha256.len() != pinned.len()
        || !manifest
            .vault_sha256
            .iter()
            .all(|(k, v)| pinned.get(k).is_some_and(|pv| pv.eq_ignore_ascii_case(v)))
    {
        return Err(EngineError::Msg(
            "offline vault SHA-256 manifest does not match payload 00-plan-meta.json `vault_sha256` pins"
                .into(),
        ));
    }
    Ok(manifest)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verify_offline_cache_rejects_extra_files_and_tampered_sqfs() {
        let dir = tempfile::tempdir().unwrap();
        let sqfs = dir.path().join("apt-local.sqfs");
        std::fs::write(&sqfs, b"hsqs-fake-sqfs-content").unwrap();
        let good_sha = sha256_file(&sqfs).unwrap();
        let mut map = BTreeMap::new();
        map.insert("apt-local.sqfs".to_string(), good_sha.clone());
        let mf = OfflineCacheManifest {
            schema_version: 2,
            distro_id: "ubuntu-26.04-lts-desktop".into(),
            flatpak_apps: vec![],
            ostree_refs: vec![],
            online_only_apps: vec![],
            apt_packages: vec!["flatpak".into()],
            vault_sha256: map,
            total_bytes: 22,
        };
        std::fs::write(
            dir.path().join("gfl-cache-manifest.json"),
            serde_json::to_vec(&mf).unwrap(),
        )
        .unwrap();

        assert!(verify_offline_cache_manifest(dir.path()).is_ok());

        // Stray extra file must fail closed.
        std::fs::write(dir.path().join("evil.bin"), b"boom").unwrap();
        assert!(verify_offline_cache_manifest(dir.path()).is_err());
        std::fs::remove_file(dir.path().join("evil.bin")).unwrap();

        // Tampered `.sqfs` bytes must fail SHA-256 recomputation.
        std::fs::write(&sqfs, b"hsqs-TAMPERED-content!").unwrap();
        assert!(verify_offline_cache_manifest(dir.path()).is_err());
    }
}
