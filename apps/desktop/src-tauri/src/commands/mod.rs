//! Modularized Tauri v2 IPC commands delegating core orchestration to `gfl-engine`.

pub mod build;
pub mod catalog;
pub mod disk;
pub mod host;
pub mod ventoy;

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use gfl_mirror::safe_redirect_policy;
use gfl_schema::{ProxyConfig, ProxyMode};

pub use build::{BuildRequest, BuildResult, PipelineEvent, cancel_build, execute_build};
pub use catalog::{
    AppUpdateInfo, CatalogResponse, FieldValidationError, PayloadPreview, RecipeExportResponse,
    SpeedtestBundle, ack_startup_recipe, check_app_update, export_recipe, flathub_search,
    get_catalog, get_startup_recipe, hash_password, import_recipe, preview_payload, run_speedtest,
    validate_intent,
};
pub use disk::{
    BenchmarkUsbRequest, CachedIsoEntry, IsoCacheStatus, IsoInspectResult, RestoreUsbRequest,
    benchmark_usb_disk, clear_offline_cache, delete_cached_iso, inspect_local_iso,
    inspect_offline_cache, list_iso_cache, list_usb_disks, restore_usb_disk,
};
pub use host::{
    DiagnosticBundleResult, DiagnosticLogInfo, HostInfoResponse, export_diagnostic_bundle,
    get_diagnostic_log_info, get_host_defaults, get_host_preflight, open_disk_management,
    open_power_options, open_release_page, read_current_wifi, read_current_wifi_detailed,
};
pub use ventoy::{
    VentoyTargetCandidate, list_ventoy_recipes, remove_ventoy_recipe, scan_ventoy_targets,
};

pub(crate) const BUILD_CANCELLED_MSG: &str = "Build cancelled.";

pub(crate) fn ensure_not_cancelled(flag: &AtomicBool) -> Result<(), String> {
    if flag.load(Ordering::Relaxed) {
        Err(BUILD_CANCELLED_MSG.to_string())
    } else {
        Ok(())
    }
}

/// Sliding-window EWMA throughput & ETA estimator for streaming disk/image writes.
pub(crate) struct ThroughputMeter {
    started: Instant,
    last_sample_at: Instant,
    last_bytes: u64,
    smoothed_bps: Option<f64>,
}

impl ThroughputMeter {
    pub(crate) fn new() -> Self {
        let now = Instant::now();
        Self {
            started: now,
            last_sample_at: now,
            last_bytes: 0,
            smoothed_bps: None,
        }
    }

    pub(crate) fn sample(
        &mut self,
        bytes_done: u64,
        bytes_total: u64,
    ) -> (Option<u64>, Option<u64>) {
        let dt = self.last_sample_at.elapsed().as_secs_f64();
        let gained = bytes_done.saturating_sub(self.last_bytes);
        if dt >= 0.05 && gained > 0 {
            let inst = gained as f64 / dt;
            self.smoothed_bps = Some(match self.smoothed_bps {
                Some(prev) => 0.35 * inst + 0.65 * prev,
                None => inst,
            });
            self.last_sample_at = Instant::now();
            self.last_bytes = bytes_done;
        } else if self.smoothed_bps.is_none() {
            let total_dt = self.started.elapsed().as_secs_f64();
            if total_dt >= 0.01 && bytes_done > 0 {
                self.smoothed_bps = Some(bytes_done as f64 / total_dt);
            }
        }
        let speed_bps = self
            .smoothed_bps
            .map(|v| v.round() as u64)
            .filter(|&v| v > 0);
        let eta_secs = match speed_bps {
            Some(bps) if bytes_total > bytes_done => Some((bytes_total - bytes_done).div_ceil(bps)),
            Some(_) if bytes_total > 0 => Some(0),
            _ => None,
        };
        (speed_bps, eta_secs)
    }
}

/// Build an HTTP client honoring an explicit `ProxyConfig` if `Manual` mode is active, while
/// enforcing `safe_redirect_policy(5)` (`https -> http` downgrade protection).
pub(crate) fn client_for_proxy(
    default_client: &reqwest::Client,
    proxy: &ProxyConfig,
) -> Result<reqwest::Client, String> {
    if proxy.mode != ProxyMode::Manual {
        return Ok(default_client.clone());
    }
    let http = proxy.http_url.as_deref().filter(|s| !s.trim().is_empty());
    let https = proxy
        .https_url
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .or(http);
    if http.is_none() && https.is_none() {
        return Ok(default_client.clone());
    }
    let mut builder = reqwest::Client::builder()
        .user_agent(format!("GoForLinux/{}", env!("CARGO_PKG_VERSION")))
        .redirect(safe_redirect_policy(5))
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(Duration::from_secs(30));
    let no_proxy = reqwest::NoProxy::from_string(&proxy.no_proxy);
    if let Some(u) = http {
        let p = reqwest::Proxy::http(u)
            .map_err(|e| format!("invalid HTTP proxy `{u}`: {e}"))?
            .no_proxy(no_proxy.clone());
        builder = builder.proxy(p);
    }
    if let Some(u) = https {
        let p = reqwest::Proxy::https(u)
            .map_err(|e| format!("invalid HTTPS proxy `{u}`: {e}"))?
            .no_proxy(no_proxy);
        builder = builder.proxy(p);
    }
    builder.build().map_err(|e| e.to_string())
}
