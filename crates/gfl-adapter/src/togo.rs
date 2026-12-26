//! Target-side **"Linux To Go"** Portable SSD Workstation seed renderer (`GFLSEED`).

use std::collections::BTreeMap;

use gfl_schema::{DistroSpec, OutputMode, OverlayFile, RemoteCatalog, SafetyMode, UserIntent};

use crate::AdapterError;
use crate::context::{
    FIRSTBOOT_UNIT, FLATHUB_REPO, GFL_AGENT_BIN, ProvisionContext, TOGO_EARLY_UNIT,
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
    crate::require_embedded_gfl_agent()?;
    let mut togo_intent = intent.clone();
    togo_intent.output.mode = OutputMode::LinuxToGo;
    togo_intent.target.safety_mode = SafetyMode::InteractiveStorage;
    togo_intent.validate().map_err(AdapterError::Invalid)?;

    let ctx = ProvisionContext::build(&togo_intent, distro, catalog)?
        .with_pinned_direct_shas(pinned_direct_shas.clone());

    let receipt_desktop = if ctx.is_atomic() {
        render_setup_receipt_desktop_for_path("/usr/local/share/goforlinux/setup-receipt.html")
    } else {
        render_setup_receipt_desktop().to_string()
    };

    let redacted_json = serde_json::to_string_pretty(&togo_intent.redacted())
        .map_err(|e| AdapterError::Render(e.to_string()))?;

    let mut files = vec![
        OverlayFile::text(
            format!("{TOGO_SEED_DIR}/plan-meta.json"),
            ctx.render_plan_meta_json(),
        ),
        OverlayFile::text(
            format!("{TOGO_SEED_DIR}/plan-secrets.json"),
            ctx.render_plan_secrets_json(true),
        ),
        OverlayFile::binary(format!("{TOGO_SEED_DIR}/gfl-agent"), GFL_AGENT_BIN.to_vec()),
        OverlayFile::text(
            format!("{TOGO_SEED_DIR}/gfl-togo-early.service"),
            TOGO_EARLY_UNIT,
        ),
        OverlayFile::text(
            format!("{TOGO_SEED_DIR}/gfl-firstboot.service"),
            FIRSTBOOT_UNIT,
        ),
        OverlayFile::text(format!("{TOGO_SEED_DIR}/flathub.flatpakrepo"), FLATHUB_REPO),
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
