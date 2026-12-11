//! # gfl-schema
//!
//! Shared, I/O-free data contracts for GoForLinux:
//!
//! - [`UserIntent`]: everything the plain-language wizard collects from the user.
//! - [`RemoteCatalog`]: signed, hot-updatable distro / mirror / app metadata.
//! - [`GeneratedPayload`]: the distro-agnostic output of a distro adapter.
//! - [`MirrorSpeedReport`]: the result of a geo-aware mirror speed test.
//!
//! Every top-level document carries an explicit `schema_version` so the format can evolve
//! (and later be shared as community "recipes") without breaking older clients.

pub mod catalog;
pub mod intent;
pub mod payload;
pub mod validation;

pub use catalog::*;
pub use intent::*;
pub use payload::*;
pub use validation::{
    ValidationError, hash_password_sha512, is_sha512_crypt, validate_hostname, validate_username,
};

/// Current schema version written by this crate.
pub const SCHEMA_VERSION: u32 = 1;

/// The single USB volume label used by every GoForLinux boot medium.
///
/// 10 upper-case ASCII characters: valid for FAT32 (max 11), GRUB `search -l`,
/// udev `/dev/disk/by-label/` and Fedora's `CDLABEL=` / `hd:LABEL=` syntax.
pub const VOLUME_LABEL: &str = "GOFORLINUX";
