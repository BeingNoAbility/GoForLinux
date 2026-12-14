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
