//! Target-side Linux To Go (`GPT-4` Zero-Golden-Image Portable Ubuntu 26.04 LTS) subsystem:
//! - `gfl-agent materialize-togo`: Stage-0 live-boot materializer (`S0–S5` with 64 MiB RAM loopback
//!   EFI staging and single atomic `P1:/EFI/ubuntu/grub.cfg` boot pivot).
//! - `gfl-agent isolate-host`: Boot-time dynamic host disk isolation (`Before=udisks2.service`).
//! - `cleanup_p3_vault_after_firstboot`: Deferred `P3 (GFL_VAULT)` `.sqfs` cleanup in Boot #2
//!   Stage-1 ONLY after staged vaults have been consumed on `P4`.

pub mod chroot;
pub mod config;
pub mod isolate;
pub mod materialize;
pub mod verify;

use serde::{Deserialize, Serialize};

pub use isolate::{cleanup_p3_vault_after_firstboot, run_isolate_host};
pub use materialize::run_materialize_togo;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum L2gStage {
    Bootstrap,
    Rescue,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct L2gCmdline {
    pub stage: L2gStage,
    pub disk_guid: String,
    pub p1: String,
    pub p2: String,
    pub p3: String,
    pub p4: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct L2gNonceFile {
    pub schema_version: u32,
    pub nonce: String,
    pub disk_guid: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct L2gBootstrapFile {
    pub schema_version: u32,
    pub nonce: String,
    pub disk_guid: String,
    pub password_hash: String,
}
