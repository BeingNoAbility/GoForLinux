//! # gfl-schema
//!
//! Shared, I/O-free data contracts for GoForLinux:
//!
//! - [`UserIntent`]: everything the wizard or CLI collects from the user.
//! - [`GflRecipe`]: secret-free, shareable `.gfl.json` & `#r=<base64url>` setup recipe.
//! - [`RemoteCatalog`]: signed, hot-updatable distro / mirror / app metadata.
//! - [`TargetPlanMeta`] & [`TargetPlanSecrets`]: split public/secret JSON plans consumed by
//!   the static target-side `gfl-agent` binary (`0644 plan-meta.json` + `0600 plan-secrets.json`).
//! - [`GeneratedPayload`]: the distro-agnostic output of a distro adapter.
//! - [`MirrorSpeedReport`]: the result of a geo-aware mirror speed test.

pub mod catalog;
pub mod intent;
pub mod payload;
pub mod plan;
pub mod recipe;
pub mod validation;

pub use catalog::*;
pub use intent::*;
pub use payload::*;
pub use plan::*;
pub use recipe::*;
pub use validation::{
    MAX_SSH_AUTHORIZED_KEYS, ValidationError, build_github_candidate_urls, hash_password_sha512,
    is_github_accelerable_url, is_host_only_proxy_url, is_routable_target_proxy_url, is_safe_url,
    is_sha512_crypt, is_valid_dotfiles_repo_url, is_valid_github_mirror_url, is_valid_proxy_url,
    is_valid_ssh_public_key, is_valid_timezone, redact_proxy_url_credentials, validate_hostname,
    validate_username,
};

/// Current schema version written by this crate.
pub const SCHEMA_VERSION: u32 = 1;

/// The single USB volume label used by every GoForLinux boot medium.
///
/// 10 upper-case ASCII characters: valid for FAT32 (max 11), GRUB `search -l`,
/// udev `/dev/disk/by-label/` and Fedora's `CDLABEL=` / `hd:LABEL=` syntax.
pub const VOLUME_LABEL: &str = "GOFORLINUX";
