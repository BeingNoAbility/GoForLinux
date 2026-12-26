//! # gfl-adapter
//!
//! Translates a validated [`UserIntent`] into a distro-agnostic [`GeneratedPayload`] for
//! Ubuntu 26.04 LTS (`ubuntu-subiquity-v1`): Subiquity autoinstall (`CIDATA` NoCloud),
//! Pure-ASCII UEFI GRUB boot menu (`/EFI/ubuntu/grub.cfg` booting untouched raw ISO on `P2`),
//! and typed provisioning plans (`0644 plan-meta.json` + `0600 plan-secrets.json`) executed by
//! the embedded static pure-Rust `gfl-agent` binary.

pub mod context;
pub mod grub;
pub mod nm;
pub mod receipt;
pub mod ubuntu;

use gfl_schema::{
    CatalogLookupError, DistroSpec, GeneratedPayload, RemoteCatalog, UserIntent, ValidationError,
};
use thiserror::Error;

pub use context::{
    FWUPD_NO_CAPSULE_PATH, GFL_AGENT_BIN, GFL_AGENT_EMBEDDED, GFL_AGENT_PATH, InstalledFile,
    PAM_UNLOCK_CONFIG_PATH, ProvisionContext, SECRETS_AGE_PATH,
};

/// Fail closed before generating real install media if `gfl-adapter` was built in debug mode
/// without a prebuilt static musl `gfl-agent` binary (`GFL_AGENT_EMBEDDED=0`).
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
    ) -> Result<GeneratedPayload, AdapterError>;

    fn generate_with_passphrase(
        &self,
        intent: &UserIntent,
        distro: &DistroSpec,
        catalog: &RemoteCatalog,
        _secrets_passphrase: Option<&str>,
    ) -> Result<GeneratedPayload, AdapterError> {
        self.generate(intent, distro, catalog)
    }
}

/// All built-in adapters (Phase 1 flagship: Ubuntu 26.04 LTS Clean Flatpak Edition).
pub fn adapters() -> Vec<Box<dyn DistroAdapter>> {
    vec![Box::new(ubuntu::UbuntuSubiquityAdapter)]
}

pub fn adapter_for(id: &str) -> Result<Box<dyn DistroAdapter>, AdapterError> {
    adapters()
        .into_iter()
        .find(|a| a.adapter_id() == id)
        .ok_or_else(|| AdapterError::UnknownAdapter(id.to_string()))
}

/// Validate the intent, look up the distro, and run its adapter.
pub fn generate_payload(
    intent: &UserIntent,
    catalog: &RemoteCatalog,
) -> Result<GeneratedPayload, AdapterError> {
    generate_payload_with_passphrase(intent, catalog, None)
}

/// Validate the intent, look up the distro, and generate the payload—sealing Wi-Fi/proxy secrets
/// into `secrets.age` (Argon2id 64 MiB + ChaCha20-Poly1305) when `secrets_passphrase` is provided.
pub fn generate_payload_with_passphrase(
    intent: &UserIntent,
    catalog: &RemoteCatalog,
    secrets_passphrase: Option<&str>,
) -> Result<GeneratedPayload, AdapterError> {
    require_embedded_gfl_agent()?;
    intent.validate().map_err(AdapterError::Invalid)?;
    let distro = catalog.distro(&intent.target.distro_id)?;
    adapter_for(&distro.adapter)?.generate_with_passphrase(
        intent,
        distro,
        catalog,
        secrets_passphrase,
    )
}
