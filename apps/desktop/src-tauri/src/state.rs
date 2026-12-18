//! Shared application state for the GoForLinux Tauri v2 backend.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use gfl_catalog::{
    CatalogSource, CatalogStore, DEFAULT_CATALOG_URL, TRUSTED_CATALOG_PUBKEYS, bundled_catalog,
};
use gfl_mirror::build_client;
use gfl_platform::UsbSpeedBenchmarkReport;
use gfl_schema::{GflRecipe, RemoteCatalog};
use tokio::sync::{Mutex, RwLock};

#[derive(Debug, Clone)]
pub struct CatalogSnapshot {
    pub catalog: RemoteCatalog,
    pub source: &'static str,
    pub warnings: Vec<String>,
}

impl CatalogSnapshot {
    pub fn bundled() -> Self {
        Self {
            catalog: bundled_catalog(),
            source: "bundled",
            warnings: Vec::new(),
        }
    }
}

/// Composite cache key for `Linux To Go` 4K random-write qualification results so swapping two
/// USB drives of identical capacity (or different hardware serials) NEVER reuses a stale report.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BenchmarkCacheKey {
    pub disk_id: String,
    pub size_bytes: u64,
    pub serial: Option<String>,
}

impl BenchmarkCacheKey {
    pub fn new(disk_id: impl Into<String>, size_bytes: u64, serial: Option<&str>) -> Self {
        Self {
            disk_id: disk_id.into(),
            size_bytes,
            serial: serial
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
        }
    }
}

pub struct AppState {
    pub client: reqwest::Client,
    pub cache_dir: PathBuf,
    pub iso_cache_dir: PathBuf,
    pub offline_cache_dir: PathBuf,
    pub catalog: Arc<RwLock<CatalogSnapshot>>,
    /// Serializes `execute_build`, `benchmark_usb_disk`, `restore_usb_disk`, `clear_offline_cache`,
    /// and `delete_cached_iso` runs so concurrent IPC requests cannot race on `.part` downloads or
    /// physical USB drive formatting/flashing.
    pub build_lock: Arc<Mutex<()>>,
    /// Verified `Linux To Go` 4K random-write qualification results keyed by `(disk_id, size_bytes, serial)`.
    pub togo_benchmarks: Mutex<HashMap<BenchmarkCacheKey, UsbSpeedBenchmarkReport>>,
    /// Atomic cancellation flag toggled by `cancel_build` to abort active downloads or flashing.
    pub cancel_flag: Arc<AtomicBool>,
    pub startup_recipe_consumed: AtomicBool,
    /// Incoming recipe delivered by `tauri-plugin-single-instance` when the user opens a
    /// `goforlinux://recipe?r=...` link while an instance is already running.
    pub pending_deep_link_recipe: Mutex<Option<GflRecipe>>,
    pub remote_catalog_url: Option<String>,
    pub trusted_public_keys: Vec<String>,
}

impl AppState {
    pub fn new() -> Self {
        let base_dir = default_data_dir();
        let cache_dir = base_dir.join("catalog-cache");
        let iso_cache_dir = base_dir.join("isos");
        let offline_cache_dir = base_dir.join("offline-packages");

        #[cfg(not(debug_assertions))]
        let (remote_catalog_url, trusted_public_keys) = (
            Some(DEFAULT_CATALOG_URL.to_string()),
            TRUSTED_CATALOG_PUBKEYS
                .iter()
                .map(|s| (*s).to_string())
                .collect(),
        );

        #[cfg(debug_assertions)]
        let (remote_catalog_url, trusted_public_keys) = {
            let url = std::env::var("GFL_CATALOG_URL")
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .or_else(|| Some(DEFAULT_CATALOG_URL.to_string()));
            let keys: Vec<String> = match std::env::var("GFL_CATALOG_PUBKEY")
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
            {
                Some(override_keys) => override_keys
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from)
                    .collect(),
                None => TRUSTED_CATALOG_PUBKEYS
                    .iter()
                    .map(|s| (*s).to_string())
                    .collect(),
            };
            (url, keys)
        };

        Self {
            client: build_client(),
            cache_dir,
            iso_cache_dir,
            offline_cache_dir,
            catalog: Arc::new(RwLock::new(CatalogSnapshot::bundled())),
            build_lock: Arc::new(Mutex::new(())),
            togo_benchmarks: Mutex::new(HashMap::new()),
            cancel_flag: Arc::new(AtomicBool::new(false)),
            startup_recipe_consumed: AtomicBool::new(false),
            pending_deep_link_recipe: Mutex::new(None),
            remote_catalog_url,
            trusted_public_keys,
        }
    }

    pub async fn refresh_catalog(&self) -> CatalogSnapshot {
        self.refresh_catalog_with_mirror(None).await
    }

    pub async fn refresh_catalog_with_mirror(
        &self,
        github_mirror: Option<&str>,
    ) -> CatalogSnapshot {
        if self.trusted_public_keys.is_empty() {
            return self.catalog.read().await.clone();
        }
        let loaded = CatalogStore::with_keys(&self.cache_dir, self.trusted_public_keys.clone())
            .load_with_mirror(
                &self.client,
                self.remote_catalog_url.as_deref(),
                github_mirror,
            )
            .await;
        let source = match loaded.source {
            CatalogSource::Remote => "remote",
            CatalogSource::Cache => "cache",
            CatalogSource::Bundled => "bundled",
        };
        let snap = CatalogSnapshot {
            catalog: loaded.catalog,
            source,
            warnings: loaded.warnings,
        };
        *self.catalog.write().await = snap.clone();
        snap
    }
}

impl Default for AppState {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(any(not(unix), test))]
fn fallback_temp_cache_dirname(username: Option<&str>) -> String {
    let clean_user = username
        .map(|u| {
            u.trim()
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                .take(64)
                .collect::<String>()
        })
        .filter(|u| !u.is_empty());
    match clean_user {
        Some(u) => format!("goforlinux-cache-{u}"),
        None => "goforlinux-cache".to_string(),
    }
}

#[cfg(unix)]
fn ensure_private_unix_temp_cache_dir(root: &Path, expected_uid: u32) -> PathBuf {
    use std::fs::{DirBuilder, Permissions};
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};

    let candidate = root.join(format!("goforlinux-cache-uid-{expected_uid}"));
    let _ = DirBuilder::new().mode(0o700).create(&candidate);

    if let Ok(meta) = std::fs::symlink_metadata(&candidate)
        && !meta.file_type().is_symlink()
        && meta.is_dir()
        && meta.uid() == expected_uid
    {
        let _ = std::fs::set_permissions(&candidate, Permissions::from_mode(0o700));
        if std::fs::symlink_metadata(&candidate)
            .is_ok_and(|m| !m.file_type().is_symlink() && (m.mode() & 0o077) == 0)
        {
            return candidate;
        }
    }

    for _ in 0..8 {
        let mut rnd = [0u8; 8];
        if getrandom::fill(&mut rnd).is_ok() {
            let fresh = root.join(format!(
                "goforlinux-cache-uid-{expected_uid}-{}",
                hex::encode(rnd)
            ));
            if DirBuilder::new().mode(0o700).create(&fresh).is_ok() {
                return fresh;
            }
        }
    }
    candidate
}

fn default_data_dir() -> PathBuf {
    #[cfg(windows)]
    {
        if let Ok(local) = std::env::var("LOCALAPPDATA")
            && !local.trim().is_empty()
        {
            return PathBuf::from(local).join("GoForLinux");
        }
    }
    if let Ok(xdg) = std::env::var("XDG_CACHE_HOME")
        && !xdg.trim().is_empty()
    {
        return PathBuf::from(xdg).join("goforlinux");
    }
    #[cfg(target_os = "macos")]
    {
        if let Ok(home) = std::env::var("HOME")
            && !home.trim().is_empty()
        {
            return PathBuf::from(home)
                .join("Library")
                .join("Caches")
                .join("GoForLinux");
        }
    }
    if let Ok(home) = std::env::var("HOME")
        && !home.trim().is_empty()
    {
        return PathBuf::from(home).join(".cache").join("goforlinux");
    }
    #[cfg(unix)]
    {
        let euid = unsafe { libc::geteuid() };
        ensure_private_unix_temp_cache_dir(&std::env::temp_dir(), euid)
    }
    #[cfg(not(unix))]
    {
        let _ = Path::new("");
        let user = std::env::var("USER")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                std::env::var("USERNAME")
                    .ok()
                    .filter(|s| !s.trim().is_empty())
            });
        std::env::temp_dir().join(fallback_temp_cache_dirname(user.as_deref()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_app_state_pins_compile_time_catalog_trust_root() {
        let state = AppState::new();
        assert!(state.remote_catalog_url.is_some());
        assert!(!state.trusted_public_keys.is_empty());
        assert!(state.offline_cache_dir.ends_with("offline-packages"));
    }

    #[test]
    fn benchmark_cache_key_differentiates_serial_numbers_of_same_size_drives() {
        let k1 = BenchmarkCacheKey::new("PhysicalDrive2", 64_000_000_000, Some("SSD-A"));
        let k2 = BenchmarkCacheKey::new("PhysicalDrive2", 64_000_000_000, Some("SSD-B"));
        assert_ne!(k1, k2);
        let k1_trimmed = BenchmarkCacheKey::new("PhysicalDrive2", 64_000_000_000, Some("  SSD-A "));
        assert_eq!(k1, k1_trimmed);
    }

    #[test]
    fn temp_cache_fallback_appends_sanitized_os_username() {
        assert_eq!(
            fallback_temp_cache_dirname(Some("alice_01")),
            "goforlinux-cache-alice_01"
        );
        assert_eq!(
            fallback_temp_cache_dirname(Some("../domain\\bob")),
            "goforlinux-cache-domainbob"
        );
        assert_eq!(fallback_temp_cache_dirname(Some("   ")), "goforlinux-cache");
        assert_eq!(fallback_temp_cache_dirname(None), "goforlinux-cache");
    }

    #[cfg(unix)]
    #[test]
    fn private_unix_temp_cache_dir_enforces_0700_and_defeats_symlink_squatting() {
        use std::os::unix::fs::{MetadataExt, symlink};

        let tmp = tempfile::tempdir().unwrap();
        let euid = unsafe { libc::geteuid() };

        let created = ensure_private_unix_temp_cache_dir(tmp.path(), euid);
        let meta = std::fs::symlink_metadata(&created).unwrap();
        assert!(meta.is_dir() && !meta.file_type().is_symlink());
        assert_eq!(meta.mode() & 0o777, 0o700);

        let tmp2 = tempfile::tempdir().unwrap();
        let decoy = tmp2.path().join("decoy");
        std::fs::create_dir(&decoy).unwrap();
        let squatted = tmp2.path().join(format!("goforlinux-cache-uid-{euid}"));
        symlink(&decoy, &squatted).unwrap();

        let safe_fallback = ensure_private_unix_temp_cache_dir(tmp2.path(), euid);
        assert_ne!(safe_fallback, squatted, "must bypass pre-planted symlink");
        let fb_meta = std::fs::symlink_metadata(&safe_fallback).unwrap();
        assert!(fb_meta.is_dir() && !fb_meta.file_type().is_symlink());
        assert_eq!(fb_meta.mode() & 0o777, 0o700);
    }
}
