//! # gfl-engine
//!
//! Shared headless orchestration engine used by both `gfl-cli` and the Tauri desktop backend.
//!
//! Sits cleanly on top of the lower-level domain crates (`gfl-schema`, `gfl-http`, `gfl-catalog`,
//! `gfl-mirror`, `gfl-download`, `gfl-adapter`, `gfl-usb`, `gfl-platform`) so neither frontend
//! duplicates download, offline-cache, USB/To-Go flashing, pure-Rust restore, Ventoy, or catalog
//! verification logic.

pub mod catalog;
pub mod download;
pub mod offline;
pub mod recipe;
pub mod speedtest;
pub mod usb;
pub mod ventoy;

use std::path::PathBuf;

use thiserror::Error;

/// Maximum single FAT32 partition size (`32_000 MiB`) used in [`gfl_usb::UsbLayout::SingleFat32`]
/// so Windows File Explorer and UEFI firmware both mount the volume reliably.
pub const MAX_WIN_FAT32_PART_BYTES: u64 = 32_000 * 1024 * 1024;

#[derive(Debug, Error)]
pub enum EngineError {
    #[error("{0}")]
    Msg(String),
    #[error("operation cancelled by user")]
    Cancelled,
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    CatalogLookup(#[from] gfl_schema::CatalogLookupError),
    #[error(transparent)]
    Catalog(#[from] gfl_catalog::CatalogError),
    #[error(transparent)]
    Adapter(#[from] gfl_adapter::AdapterError),
    #[error(transparent)]
    Download(#[from] gfl_download::DownloadError),
    #[error(transparent)]
    Usb(#[from] gfl_usb::UsbError),
    #[error(transparent)]
    Platform(#[from] gfl_platform::PlatformError),
    #[error(transparent)]
    Validation(#[from] gfl_schema::ValidationError),
}

impl EngineError {
    /// Returns `true` if this error originated from a cooperative user cancellation across any
    /// underlying crate (`gfl-engine`, `gfl-download`, or `gfl-usb`).
    pub fn is_cancelled(&self) -> bool {
        matches!(
            self,
            Self::Cancelled
                | Self::Download(gfl_download::DownloadError::Cancelled)
                | Self::Usb(gfl_usb::UsbError::Cancelled)
        )
    }
}

/// Default per-user cache root directory (`%LOCALAPPDATA%/GoForLinux` on Windows,
/// `$XDG_CACHE_HOME/goforlinux` or `~/.cache/goforlinux` on Unix).
pub fn default_cache_root() -> PathBuf {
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
    if let Ok(home) = std::env::var("HOME")
        && !home.trim().is_empty()
    {
        return PathBuf::from(home).join(".cache").join("goforlinux");
    }
    std::env::temp_dir().join("goforlinux-cache")
}

/// Default catalog cache directory inside [`default_cache_root`].
pub fn default_catalog_cache_dir() -> PathBuf {
    default_cache_root().join("catalog-cache")
}

/// Build an HTTP client honoring an explicit [`gfl_schema::ProxyConfig`] when `Manual` mode is
/// enabled, while preserving `gfl_http::safe_redirect_policy(5)` (`https -> http` downgrade guard)
/// and redacting credentials on proxy configuration errors.
pub fn build_http_client_for_proxy(
    proxy: &gfl_schema::ProxyConfig,
) -> Result<reqwest::Client, EngineError> {
    if proxy.mode != gfl_schema::ProxyMode::Manual {
        return Ok(gfl_mirror::build_client());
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
        return Ok(gfl_mirror::build_client());
    }
    let no_proxy_rules = {
        let trimmed = proxy.no_proxy.trim();
        if trimmed.is_empty() {
            None
        } else {
            reqwest::NoProxy::from_string(trimmed)
        }
    };
    let mut builder = reqwest::Client::builder()
        .user_agent(concat!(
            "GoForLinux/",
            env!("CARGO_PKG_VERSION"),
            " (+https://github.com/BeingNoAbility/GoForLinux)"
        ))
        .connect_timeout(std::time::Duration::from_secs(5))
        .read_timeout(std::time::Duration::from_secs(30))
        .redirect(gfl_mirror::safe_redirect_policy(5));
    if let Some(u) = http {
        let mut p = reqwest::Proxy::http(u).map_err(|e| {
            EngineError::Msg(format!(
                "invalid HTTP proxy `{}`: {e}",
                gfl_schema::redact_proxy_url_credentials(u)
            ))
        })?;
        if let Some(ref np) = no_proxy_rules {
            p = p.no_proxy(Some(np.clone()));
        }
        builder = builder.proxy(p);
    }
    if let Some(u) = https {
        let mut p = reqwest::Proxy::https(u).map_err(|e| {
            EngineError::Msg(format!(
                "invalid HTTPS proxy `{}`: {e}",
                gfl_schema::redact_proxy_url_credentials(u)
            ))
        })?;
        if let Some(ref np) = no_proxy_rules {
            p = p.no_proxy(Some(np.clone()));
        }
        builder = builder.proxy(p);
    }
    builder
        .build()
        .map_err(|e| EngineError::Msg(format!("failed to build HTTP client with proxy: {e}")))
}
