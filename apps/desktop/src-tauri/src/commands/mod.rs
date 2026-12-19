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

fn redact_proxy_url_for_error(raw: &str) -> String {
    if let Some((scheme, rest)) = raw.split_once("://") {
        if let Some((_, host)) = rest.rsplit_once('@') {
            return format!("{scheme}://***:***@{host}");
        }
        return crate::logging::redact_secrets(raw);
    }
    if let Some((_, host)) = raw.rsplit_once('@') {
        format!("***:***@{host}")
    } else {
        crate::logging::redact_secrets(raw)
    }
}

/// Build an HTTP client honoring an explicit `ProxyConfig` if `Manual` mode is active, while
/// enforcing `safe_redirect_policy(5)` (`https -> http` downgrade protection).
///
/// Intentionally ignores `proxy.apply_to_target`: host-side downloads always use the configured
/// manual proxy (including local loopback proxies such as `http://127.0.0.1:7890`).
pub(crate) fn client_for_proxy(
    default_client: &reqwest::Client,
    proxy: &ProxyConfig,
) -> Result<reqwest::Client, String> {
    if proxy.mode != ProxyMode::Manual {
        return Ok(default_client.clone());
    }
    let http = proxy
        .http_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let https = proxy
        .https_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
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
            .map_err(|e| {
                crate::logging::redact_secrets(&format!(
                    "invalid HTTP proxy `{}`: {e}",
                    redact_proxy_url_for_error(u)
                ))
            })?
            .no_proxy(no_proxy.clone());
        builder = builder.proxy(p);
    }
    if let Some(u) = https {
        let p = reqwest::Proxy::https(u)
            .map_err(|e| {
                crate::logging::redact_secrets(&format!(
                    "invalid HTTPS proxy `{}`: {e}",
                    redact_proxy_url_for_error(u)
                ))
            })?
            .no_proxy(no_proxy);
        builder = builder.proxy(p);
    }
    builder
        .build()
        .map_err(|e| crate::logging::redact_secrets(&e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_for_proxy_honors_host_loopback_socks5h_https_only_empty_noproxy_and_redacts_errors() {
        let base = reqwest::Client::new();

        // 1. apply_to_target=false with loopback proxy + surrounding whitespace still builds cleanly
        let loopback = ProxyConfig {
            mode: ProxyMode::Manual,
            http_url: Some("  http://127.0.0.1:7890  ".into()),
            https_url: None,
            no_proxy: "localhost,127.0.0.1".into(),
            apply_to_target: false,
        };
        assert!(client_for_proxy(&base, &loopback).is_ok());

        // 2. socks5h:// with empty no_proxy
        let socks = ProxyConfig {
            mode: ProxyMode::Manual,
            http_url: Some("socks5h://127.0.0.1:1080".into()),
            https_url: None,
            no_proxy: String::new(),
            apply_to_target: false,
        };
        assert!(client_for_proxy(&base, &socks).is_ok());

        // 3. https_url only (http_url empty/None)
        let https_only = ProxyConfig {
            mode: ProxyMode::Manual,
            http_url: Some("   ".into()),
            https_url: Some("http://192.168.1.2:7890".into()),
            no_proxy: String::new(),
            apply_to_target: false,
        };
        assert!(client_for_proxy(&base, &https_only).is_ok());

        // 4. Invalid proxy URL with embedded credentials must NEVER leak password in error string
        let bad_auth = ProxyConfig {
            mode: ProxyMode::Manual,
            http_url: Some("http://alice:TopSecretHostProxy99!@[:::bad".into()),
            https_url: None,
            no_proxy: String::new(),
            apply_to_target: false,
        };
        let err = client_for_proxy(&base, &bad_auth).unwrap_err();
        assert!(
            !err.contains("TopSecretHostProxy99!"),
            "client_for_proxy leaked proxy credentials in error: {err}"
        );
        assert!(err.contains("***:***@"), "expected redacted marker: {err}");

        // 5. Invalid proxy URL without scheme still redacts credentials before `@`
        let bad_noscheme = ProxyConfig {
            mode: ProxyMode::Manual,
            http_url: None,
            https_url: Some("bob:AnotherSecret88@:99999".into()),
            no_proxy: String::new(),
            apply_to_target: false,
        };
        let err2 = client_for_proxy(&base, &bad_noscheme).unwrap_err();
        assert!(
            !err2.contains("AnotherSecret88"),
            "client_for_proxy leaked schemeless proxy credentials: {err2}"
        );

        // 6. Invalid proxy URL whose password contains `/`, `]`, or `)` before `@` must STILL redact
        for nasty in [
            "http://alice:SlashSecret/123@127.0.0.1:7890",
            "http://alice:BracketSecret]bad@[:::bad",
            "http://alice:ParenSecret)bad@[:::bad",
        ] {
            let bad = ProxyConfig {
                mode: ProxyMode::Manual,
                http_url: Some(nasty.into()),
                https_url: None,
                no_proxy: String::new(),
                apply_to_target: false,
            };
            let err = client_for_proxy(&base, &bad).unwrap_err();
            assert!(
                !err.contains("Secret"),
                "client_for_proxy leaked credentials with delimiters for `{nasty}`: {err}"
            );
            assert!(err.contains("***:***@"), "expected redacted marker: {err}");
        }
        assert_eq!(
            redact_proxy_url_for_error("http://alice:BracketSecret]bad@127.0.0.1:7890"),
            "http://***:***@127.0.0.1:7890"
        );
    }
}
