//! # gfl-adapter
//!
//! Translates a validated [`UserIntent`] into a distro-agnostic [`GeneratedPayload`]:
//! unattended-install manifests (Subiquity autoinstall / Anaconda Kickstart), an
//! English GRUB menu description, typed JSON provisioning plans (`0644 plan-meta.json` +
//! `0600 plan-secrets.json`) executed by the embedded static pure-Rust `gfl-agent` binary,
//! and **Linux To Go** (`GFLSEED`) portable SSD workstation first-boot seeds.

pub mod context;
pub mod fedora;
pub mod fedora_atomic;
pub mod grub;
pub mod nm;
pub mod receipt;
pub mod togo;
pub mod ubuntu;

use std::collections::BTreeMap;

use gfl_schema::{
    CatalogLookupError, DistroSpec, GeneratedPayload, RemoteCatalog, UserIntent, ValidationError,
};
use thiserror::Error;

pub use context::{
    GFL_AGENT_BIN, GFL_AGENT_EMBEDDED, GFL_AGENT_PATH, InstalledFile, ProvisionContext,
};
pub use togo::generate_togo_seed_files;

/// Fail closed before generating real install media or To-Go seeds if `gfl-adapter` was built
/// in debug mode without a prebuilt static musl `gfl-agent` binary (`GFL_AGENT_EMBEDDED=0`).
pub fn require_embedded_gfl_agent() -> Result<(), AdapterError> {
    if !GFL_AGENT_EMBEDDED || !GFL_AGENT_BIN.starts_with(b"\x7fELF") {
        return Err(AdapterError::Render(
            "static musl gfl-agent binary is not embedded (GFL_AGENT_EMBEDDED=0); run `cargo build --locked --profile release-agent --target x86_64-unknown-linux-musl -p gfl-agent` first".into(),
        ));
    }
    Ok(())
}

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
    ) -> Result<GeneratedPayload, AdapterError> {
        self.generate_with_pinned_hashes(intent, distro, catalog, &BTreeMap::new())
    }

    fn generate_with_pinned_hashes(
        &self,
        intent: &UserIntent,
        distro: &DistroSpec,
        catalog: &RemoteCatalog,
        pinned_direct_shas: &BTreeMap<String, String>,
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
    generate_payload_with_pinned_hashes(intent, catalog, &BTreeMap::new())
}

/// Validate the intent, look up the distro, and run its adapter with host-pinned SHA-256 digests
/// (`app_id -> hex_sha256`) for pre-downloaded `DirectDeb` / `DirectRpm` packages.
pub fn generate_payload_with_pinned_hashes(
    intent: &UserIntent,
    catalog: &RemoteCatalog,
    pinned_direct_shas: &BTreeMap<String, String>,
) -> Result<GeneratedPayload, AdapterError> {
    require_embedded_gfl_agent()?;
    intent.validate().map_err(AdapterError::Invalid)?;
    let distro = catalog.distro(&intent.target.distro_id)?;
    adapter_for(&distro.adapter)?.generate_with_pinned_hashes(
        intent,
        distro,
        catalog,
        pinned_direct_shas,
    )
}
