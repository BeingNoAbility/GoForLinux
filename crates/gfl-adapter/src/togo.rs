//! Target-side **"Linux To Go"** Portable SSD Workstation seed renderer (`GFLSEED`).
//!
//! Pairs with a streamed `.raw.zst` Golden Portable SSD image:
//! - Partition 1..N come directly from the cryptographically verified `.raw.zst` stream
//!   (UEFI Fallback `EFI/BOOT/BOOTX64.EFI` + `btrfs` `compress=zstd:1,noatime,ssd` rootfs).
//! - A tiny tail **`GFLSEED`** FAT32 partition carries the files produced by
//!   [`generate_togo_seed_files`] (`gfl/togo/*`).
//! - On boot #1, `gfl-togo-early.service` invokes `gfl-togo-init.sh grow-and-seed` **before**
//!   `display-manager.service` (`< 3s`) to expand the rootfs online, enforce Flash Wear
//!   Protection (Iron Law 1) and Cross-Machine Roaming / Host-Disk Isolation (Iron Law 4),
//!   seed the user account, `$6$` password hash, locale, `0600` Wi-Fi profile, SSH keys, and
//!   `GFLCACHE` offline packages (Iron Law 3), and cryptographically wipe `GFLSEED`.

use std::collections::BTreeMap;

use gfl_schema::{DistroSpec, OutputMode, OverlayFile, RemoteCatalog, SafetyMode, UserIntent};

use crate::AdapterError;
use crate::context::{
    DOCTOR_SH, FIRSTBOOT_UNIT, FLATHUB_REPO, LIB_SH, NTFS_STEAM_SH, PROVISION_SH, ProvisionContext,
    TOGO_EARLY_UNIT, TOGO_INIT_SH,
};
use crate::nm::render_wifi_keyfile;
use crate::receipt::{
    render_setup_receipt_desktop, render_setup_receipt_desktop_for_path, render_setup_receipt_html,
};

/// Volume label of the ephemeral first-boot seed partition on a Linux To Go portable SSD.
pub const TOGO_SEED_LABEL: &str = "GFLSEED";
/// Directory prefix inside `GFLSEED` holding the Linux To Go seed files.
pub const TOGO_SEED_DIR: &str = "gfl/togo";

/// Produce the exact [`OverlayFile`]s written into the tail **`GFLSEED`** FAT32 partition of a
/// Linux To Go portable SSD (`gfl/togo/*`).
pub fn generate_togo_seed_files(
    intent: &UserIntent,
    distro: &DistroSpec,
    catalog: &RemoteCatalog,
    pinned_direct_shas: &BTreeMap<String, String>,
) -> Result<Vec<OverlayFile>, AdapterError> {
    // Linux To Go flashes a self-contained portable SSD (no installer target-disk wipe on boot),
    // so normalize `output.mode` and `safety_mode` before validating (`auto_login` is valid on To-Go).
    let mut togo_intent = intent.clone();
    togo_intent.output.mode = OutputMode::LinuxToGo;
    togo_intent.target.safety_mode = SafetyMode::InteractiveStorage;
    togo_intent.validate().map_err(AdapterError::Invalid)?;

    let ctx = ProvisionContext::build(&togo_intent, distro, catalog)?
        .with_pinned_direct_shas(pinned_direct_shas.clone());
    let (distro_sh_name, distro_sh_body) = ctx.distro_script();

    let receipt_desktop = if ctx.is_atomic() {
        render_setup_receipt_desktop_for_path("/usr/local/share/goforlinux/setup-receipt.html")
    } else {
        render_setup_receipt_desktop().to_string()
    };

    let redacted_json = serde_json::to_string_pretty(&togo_intent.redacted())
        .map_err(|e| AdapterError::Render(e.to_string()))?;

    let mut files = vec![
        OverlayFile::text(format!("{TOGO_SEED_DIR}/gfl.env"), ctx.render_env()),
        OverlayFile::text(
            format!("{TOGO_SEED_DIR}/password.sha512"),
            format!("{}\n", togo_intent.identity.password_sha512),
        ),
        OverlayFile::script(format!("{TOGO_SEED_DIR}/lib.sh"), LIB_SH),
        OverlayFile::script(format!("{TOGO_SEED_DIR}/provision.sh"), PROVISION_SH),
        OverlayFile::script(format!("{TOGO_SEED_DIR}/{distro_sh_name}"), distro_sh_body),
        OverlayFile::script(format!("{TOGO_SEED_DIR}/gfl-togo-init.sh"), TOGO_INIT_SH),
        OverlayFile::text(
            format!("{TOGO_SEED_DIR}/gfl-togo-early.service"),
            TOGO_EARLY_UNIT,
        ),
        OverlayFile::text(
            format!("{TOGO_SEED_DIR}/gfl-firstboot.service"),
            FIRSTBOOT_UNIT,
        ),
        OverlayFile::text(format!("{TOGO_SEED_DIR}/flathub.flatpakrepo"), FLATHUB_REPO),
        OverlayFile::script(format!("{TOGO_SEED_DIR}/gfl-doctor"), DOCTOR_SH),
        OverlayFile::script(
            format!("{TOGO_SEED_DIR}/gfl-ntfs-steam-helper"),
            NTFS_STEAM_SH,
        ),
        OverlayFile::text(
            format!("{TOGO_SEED_DIR}/setup-receipt.html"),
            render_setup_receipt_html(&ctx),
        ),
        OverlayFile::text(
            format!("{TOGO_SEED_DIR}/goforlinux-receipt.desktop"),
            receipt_desktop,
        ),
        OverlayFile::text(
            format!("{TOGO_SEED_DIR}/intent.redacted.json"),
            redacted_json,
        ),
    ];

    if let Some(wifi) = &togo_intent.network.wifi {
        files.push(OverlayFile::text(
            format!("{TOGO_SEED_DIR}/goforlinux-wifi.nmconnection"),
            render_wifi_keyfile(wifi),
        ));
    }

    Ok(files)
}
