//! # gfl-schema
//!
//! Shared, I/O-free data contracts for GoForLinux:
//!
//! - [`UserIntent`]: local setup envelope collected by the Desktop UI or CLI.
//! - [`GflRecipe`]: secret-free, shareable `.gfl.json` & `#r=<base64url>` setup recipe.
//! - [`LocalSecrets`]: transient in-memory host secrets (never serialized into recipes/logs).
//! - [`RemoteCatalog`]: Minisign-signed, anti-freeze distro / mirror / 3-tier app metadata.
//! - [`TargetPlanMeta`] & [`TargetPlanSecrets`]: split public/secret plans consumed by `gfl-agent`.
//! - [`GeneratedPayload`]: distro-agnostic output of the Ubuntu adapter.
//! - [`MirrorSpeedReport`]: geo-aware mirror speed test report.

pub mod catalog;
pub mod intent;
pub mod l2g;
pub mod nm;
pub mod payload;
pub mod personalization;
pub mod plan;
pub mod recipe;
pub mod secrets_vault;
pub mod validation;

pub use catalog::*;
pub use intent::*;
pub use l2g::*;
pub use nm::{NM_CONNECTION_PATH, render_wifi_keyfile};
pub use payload::*;
pub use personalization::*;
pub use plan::*;
pub use recipe::*;
pub use secrets_vault::{
    DEFAULT_ARGON2_M_COST_KIB, DEFAULT_ARGON2_P_COST, DEFAULT_ARGON2_T_COST, VaultError,
    seal_secrets, seal_secrets_with_params, unseal_secrets,
};
pub use validation::{
    MAX_SSH_AUTHORIZED_KEYS, ValidationError, hash_password, hash_password_sha512,
    hash_password_yescrypt, is_host_only_proxy_url, is_password_crypt_hash,
    is_routable_target_proxy_url, is_safe_url, is_sha512_crypt, is_valid_no_proxy,
    is_valid_proxy_url, is_valid_ssh_public_key, is_valid_timezone, redact_proxy_url_credentials,
    validate_hostname, validate_username,
};

/// Current schema version written by this crate.
pub const SCHEMA_VERSION: u32 = 1;

/// Volume label for the `P1` FAT32 EFI System Partition carrying cloud-init `user-data`.
pub const SEED_VOLUME_LABEL: &str = "CIDATA";

/// Volume label for the `P3` exFAT vault partition carrying offline SquashFS bundles.
pub const VAULT_VOLUME_LABEL: &str = "GFL_VAULT";
