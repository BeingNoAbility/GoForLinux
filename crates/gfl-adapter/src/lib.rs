//! # gfl-adapter
//!
//! Translates a validated [`UserIntent`] into a distro-agnostic [`GeneratedPayload`] for
//! Ubuntu 26.04 LTS (`ubuntu-subiquity-v1`): Subiquity autoinstall (`CIDATA` NoCloud),
//! Pure-ASCII UEFI GRUB boot menu (`/EFI/ubuntu/grub.cfg` booting untouched raw ISO on `P2`),
//! and typed provisioning plans (`0644 plan-meta.json` + `0600 plan-secrets.json`) executed by
//! the embedded static pure-Rust `gfl-agent` binary.

pub mod context;
pub mod grub;
pub mod l2g;
pub mod nm;
pub mod receipt;
pub mod ubuntu;
pub mod yaml;

use std::collections::BTreeMap;

use gfl_schema::{
    CatalogLookupError, DistroSpec, GeneratedPayload, RemoteCatalog, UserIntent, ValidationError,
};
use thiserror::Error;

pub use context::{
    FWUPD_CONF_PATH, GFL_AGENT_BIN, GFL_AGENT_EMBEDDED, GFL_AGENT_PATH, InstalledFile,
    PAM_UNLOCK_CONFIG_PATH, ProvisionContext, SECRETS_AGE_PATH,
};

/// Extra options passed when rendering a [`GeneratedPayload`] (passphrase for `secrets.age`
/// sealing and pinned `.sqfs` SHA-256 digests for `P3 (GFL_VAULT)` fail-closed verification).
#[derive(Default, Clone)]
pub struct PayloadGenOptions<'a> {
    pub secrets_passphrase: Option<&'a str>,
    pub vault_sha256: BTreeMap<String, String>,
    /// Optional deterministic seed override for `OutputMode::LinuxToGo` unit/E2E tests.
    pub l2g_seed_override: Option<&'a str>,
}

impl std::fmt::Debug for PayloadGenOptions<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PayloadGenOptions")
            .field(
                "secrets_passphrase",
                &self.secrets_passphrase.map(|_| "<redacted>"),
            )
            .field("vault_sha256", &self.vault_sha256)
            .finish()
    }
}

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
        secrets_passphrase: Option<&str>,
    ) -> Result<GeneratedPayload, AdapterError> {
        self.generate_with_options(
            intent,
            distro,
            catalog,
            &PayloadGenOptions {
                secrets_passphrase,
                vault_sha256: BTreeMap::new(),
                l2g_seed_override: None,
            },
        )
    }

    fn generate_with_options(
        &self,
        intent: &UserIntent,
        distro: &DistroSpec,
        catalog: &RemoteCatalog,
        _opts: &PayloadGenOptions<'_>,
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
    generate_payload_with_options(
        intent,
        catalog,
        &PayloadGenOptions {
            secrets_passphrase,
            vault_sha256: BTreeMap::new(),
            l2g_seed_override: None,
        },
    )
}

/// Full payload generator pinning `vault_sha256` into `plan-meta.json` and sealing `secrets.age`.
pub fn generate_payload_with_options(
    intent: &UserIntent,
    catalog: &RemoteCatalog,
    opts: &PayloadGenOptions<'_>,
) -> Result<GeneratedPayload, AdapterError> {
    require_embedded_gfl_agent()?;
    intent.validate().map_err(AdapterError::Invalid)?;
    let distro = catalog.distro(&intent.target.distro_id)?;
    adapter_for(&distro.adapter)?.generate_with_options(intent, distro, catalog, opts)
}
