pub mod catalog;
pub mod download;
pub mod recipe;
pub mod system;
pub mod togo;
pub mod usb;
pub mod ventoy;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum CliError {
    #[error("{0}")]
    Msg(String),
    #[error(transparent)]
    Engine(#[from] gfl_engine::EngineError),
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
