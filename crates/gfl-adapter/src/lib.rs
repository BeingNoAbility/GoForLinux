//! # gfl-adapter
//!
//! Translates a validated [`UserIntent`] into a distro-agnostic [`GeneratedPayload`]:
//! unattended-install manifests (Subiquity autoinstall / Anaconda Kickstart), an
//! English GRUB menu description, and the shared two-stage provisioning scripts.
//!
//! Architecture:
//! - **Static scripts** (`assets/*.sh`) contain all logic and are checked with `bash -n`.
//! - A generated **`gfl.env`** carries every user-specific value, safely shell-quoted.
//! - Each adapter only decides *how to deliver* those files into the target system.

pub mod context;
pub mod fedora;
pub mod fedora_atomic;
pub mod grub;
pub mod nm;
pub mod receipt;
pub mod shell;
pub mod ubuntu;

use gfl_schema::{
    CatalogLookupError, DistroSpec, GeneratedPayload, RemoteCatalog, UserIntent, ValidationError,
};
use thiserror::Error;

pub use context::{InstalledFile, ProvisionContext};

#[derive(Debug, Error)]
pub enum AdapterError {
    #[error("invalid intent: {}", .0.iter().map(|e| e.to_string()).collect::<Vec<_>>().join("; "))]
    Invalid(Vec<ValidationError>),
    #[error(transparent)]
    Catalog(#[from] CatalogLookupError),
    #[error("no adapter registered for `{0}`")]
    UnknownAdapter(String),
    #[error("render error: {0}")]
    Render(String),
}

/// One distro family's unattended-install strategy.
pub trait DistroAdapter: Send + Sync {
    fn adapter_id(&self) -> &'static str;

    fn generate(
        &self,
        intent: &UserIntent,
        distro: &DistroSpec,
        catalog: &RemoteCatalog,
    ) -> Result<GeneratedPayload, AdapterError>;
}

/// All built-in adapters.
pub fn adapters() -> Vec<Box<dyn DistroAdapter>> {
    vec![
        Box::new(ubuntu::UbuntuSubiquityAdapter),
        Box::new(fedora::FedoraAnacondaLiveAdapter),
        Box::new(fedora_atomic::FedoraAtomicAdapter),
    ]
}

pub fn adapter_for(id: &str) -> Result<Box<dyn DistroAdapter>, AdapterError> {
    adapters()
        .into_iter()
        .find(|a| a.adapter_id() == id)
        .ok_or_else(|| AdapterError::UnknownAdapter(id.to_string()))
}

/// Validate the intent, look up the distro and run its adapter.
pub fn generate_payload(
    intent: &UserIntent,
    catalog: &RemoteCatalog,
) -> Result<GeneratedPayload, AdapterError> {
    intent.validate().map_err(AdapterError::Invalid)?;
    let distro = catalog.distro(&intent.target.distro_id)?;
    adapter_for(&distro.adapter)?.generate(intent, distro, catalog)
}
