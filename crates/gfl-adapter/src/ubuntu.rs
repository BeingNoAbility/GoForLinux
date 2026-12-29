//! Ubuntu 26.04 LTS Desktop adapter (Subiquity autoinstall via `CIDATA` NoCloud + `gfl-agent`).
//!
//! Designed for our Wave-0-proven GPT 3-Partition USB layout:
//! - `P1` (`EF00`, FAT32 label `CIDATA`): Canonical signed `shim`+`grub`, `/EFI/ubuntu/grub.cfg`,
//!   `user-data`, `meta-data`, and `gfl/payload/*`.
//! - `P2` (`LINUX_FILESYSTEM_DATA`): untouched raw official `ubuntu-26.04.1-desktop-amd64.iso`.
//! - `P3` (`BASIC_DATA`, exFAT label `GFL_VAULT`): offline package caches & SquashFS vaults.

use gfl_schema::{
    BootEntry, BootEntryKind, BootMenu, DistroSpec, GeneratedPayload, L2gGptIds, OutputMode,
    OverlayFile, ProxyMode, RemoteCatalog, SEED_VOLUME_LABEL, SafetyMode, UserIntent,
    generate_random_hex_128,
};
use serde_json::{Value, json};

use crate::context::{GFL_AGENT_PATH, InstalledFile, L2gContext, ProvisionContext};
use crate::{AdapterError, DistroAdapter};

pub struct UbuntuSubiquityAdapter;

pub const PAYLOAD_DIR: &str = "gfl/payload";
pub const VM_PAYLOAD_DIR: &str = "gfl-payload";

/// Deterministic staged filename (`00-plan-meta.json`, `01-plan-secrets.json`, ...).
pub fn staged_payload_filename(idx: usize, f: &InstalledFile) -> String {
    let basename = f.path.rsplit_once('/').map(|(_, b)| b).unwrap_or(&f.path);
    format!("{idx:02}-{basename}")
}

fn is_safe_kernel_locale_token(locale: &str) -> bool {
    !locale.is_empty()
        && locale.len() <= 32
        && locale
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
}

pub(crate) fn short_grub_distro_label(distro: &DistroSpec) -> String {
    let base = distro.name.split('(').next().unwrap_or(&distro.name).trim();
    let ascii: String = base.chars().filter(char::is_ascii).collect();
    if ascii.is_empty() {
        "Ubuntu".to_string()
    } else {
        ascii.chars().take(24).collect()
    }
}

fn url_has_credentials(url: &str) -> bool {
    let rest = url.split_once("://").map(|(_, r)| r).unwrap_or(url);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    authority.contains('@')
}

/// Minimal POSIX bootstrapper locating static `gfl-agent` on `/usr/local/bin`, `/cdrom`, or
/// `CIDATA` (`P1`) and executing the requested Rust subcommand.
fn exec_staged_agent_command(
    agent_staged_name: &str,
    exec_line: &str,
    missing_msg: &str,
) -> String {
    format!(
        r#"set -eu
agent=""
cdrom_dir="${{GFL_CDROM_DIR:-/cdrom}}"
by_label="${{GFL_BY_LABEL_DIR:-/dev/disk/by-label}}"
mnt="${{GFL_AGENT_MNT:-/run/gfl-agent-src}}"
priv_dir="/run/gfl-agent-bin"
priv_agent="$priv_dir/gfl-agent"
for cand in "$cdrom_dir/{PAYLOAD_DIR}/{agent_staged_name}" "$cdrom_dir/{VM_PAYLOAD_DIR}/{agent_staged_name}" "{GFL_AGENT_PATH}"; do
  if [ -f "$cand" ]; then
    agent="$cand"
    break
  fi
done
if [ -z "$agent" ]; then
  for lbl in CIDATA cidata GFL_VAULT GOFORLINUX; do
    dev="$by_label/$lbl"
    [ -b "$dev" ] || continue
    mkdir -p "$mnt"
    if mount -o ro,nosuid,nodev,noexec "$dev" "$mnt" 2>/dev/null; then
      for rel in "{PAYLOAD_DIR}/{agent_staged_name}" "{VM_PAYLOAD_DIR}/{agent_staged_name}"; do
        if [ -f "$mnt/$rel" ]; then
          mkdir -p -m 0700 "$priv_dir"
          cp -f "$mnt/$rel" "$priv_agent"
          chmod 0700 "$priv_agent"
          agent="$priv_agent"
          break
        fi
      done
      umount "$mnt" 2>/dev/null || true
      [ -n "$agent" ] && break
    fi
  done
fi
if [ -n "$agent" ]; then
  if [ "$agent" != "$priv_agent" ] && [ "$agent" != "{GFL_AGENT_PATH}" ]; then
    mkdir -p -m 0700 "$priv_dir"
    cp -f "$agent" "$priv_agent"
    chmod 0700 "$priv_agent"
    agent="$priv_agent"
  fi
  {exec_line}
fi
echo "{missing_msg}" >&2
exit 1
"#
    )
}

fn staged_payload_late_command(agent_staged_name: &str) -> String {
    exec_staged_agent_command(
        agent_staged_name,
        r#"skip=""; [ "${GFL_SKIP_HOST_PROBES:-0}" = 1 ] && skip="--skip-host-probes"; exec "$agent" stage-payload --target "${GFL_TARGET_PREFIX:-}/target" --cdrom-dir "$cdrom_dir" --by-label "$by_label" --mount-dir "${GFL_CIDATA_MNT:-/run/gfl-cidata}" $skip"#,
        "GoForLinux: gfl-agent missing; cannot install staged payload",
    )
}

/// Fail-closed `early-commands` storage guard: ONLY activates unattended disk wiping when the
/// user explicitly chose the `Full Unattended Wipe` GRUB entry (`gfl.mode=wipe` on
/// `/proc/cmdline`) AND `gfl-agent storage-guard` verifies a single qualifying internal disk
/// (matching `target_disk_serial` if anchored). Otherwise `user-data` stays safe-by-default!
fn conditional_storage_guard_early_command(
    agent_staged_name: &str,
    expected_serial: Option<&str>,
) -> Result<String, AdapterError> {
    let serial_flag = match expected_serial.map(str::trim).filter(|s| !s.is_empty()) {
        Some(ser) => {
            let safe: String = ser
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
                .collect();
            if safe.is_empty() {
                return Err(AdapterError::Render(
                    "target_disk_serial contains no valid ASCII serial characters; refusing blind unattended wipe"
                        .into(),
                ));
            }
            format!(" --expected-serial '{safe}'")
        }
        None => String::new(),
    };
    let guard_cmd = exec_staged_agent_command(
        agent_staged_name,
        &format!(
            r#"exec "$agent" storage-guard --autoinstall-path "${{GFL_AUTOINSTALL_PATH:-/autoinstall.yaml}}"{serial_flag}"#
        ),
        "GoForLinux: gfl-agent missing; refusing blind unattended wipe",
    );
    Ok(format!(
        "case \" $(cat /proc/cmdline 2>/dev/null || true) \" in *' gfl.mode=wipe '*) ;;\n  *) exit 0 ;;\nesac\n{guard_cmd}"
    ))
}

pub(crate) fn render_staged_manifest_json(files: &[InstalledFile]) -> Result<String, AdapterError> {
    let entries: Vec<Value> = files
        .iter()
        .enumerate()
        .map(|(idx, f)| {
            json!({
                "staged": staged_payload_filename(idx, f),
                "dest": f.path,
                "mode": f.mode,
            })
        })
        .collect();
    serde_json::to_string_pretty(&entries).map_err(|e| AdapterError::Render(e.to_string()))
}

/// Build the fail-closed safe-by-default Subiquity autoinstall `user-data` document.
pub fn render_user_data(
    ctx: &ProvisionContext,
    wipe_enabled: bool,
) -> Result<String, AdapterError> {
    let i = &ctx.intent;
    let primary = ctx
        .pkg_mirrors
        .first()
        .cloned()
        .ok_or_else(|| AdapterError::Render("no APT mirror available".into()))?;

    let mut keyboard = json!({ "layout": i.localization.keyboard_layout });
    if let Some(v) = &i.localization.keyboard_variant {
        keyboard["variant"] = json!(v);
    }

    let full_installed = ctx.installed_files()?;
    let agent_staged = full_installed
        .iter()
        .enumerate()
        .find(|(_, f)| f.path == GFL_AGENT_PATH)
        .map(|(idx, f)| staged_payload_filename(idx, f))
        .unwrap_or_else(|| "09-gfl-agent".to_string());

    let mut late: Vec<String> = vec![
        staged_payload_late_command(&agent_staged),
        // Copy P3 (`GFL_VAULT`) SquashFS vaults onto target NVMe (verifying SHA-256 against
        // P1 `plan-meta.json`) so the USB stick can be unplugged immediately at reboot!
        format!("/target{GFL_AGENT_PATH} stage-vault --target /target/var/lib/gfl/staging || true"),
        format!(
            "/target{GFL_AGENT_PATH} cache-mount --target /target/var/cache/gfl-offline-cache || true"
        ),
        format!(
            "curtin in-target --target=/target -- {GFL_AGENT_PATH} apply --stage install || true"
        ),
        format!(
            "curtin in-target --target=/target -- {GFL_AGENT_PATH} apply --stage register-firstboot || true"
        ),
        format!(
            "/target{GFL_AGENT_PATH} cache-umount --target /target/var/cache/gfl-offline-cache || true"
        ),
    ];
    if ctx.uses_sealed_secrets() {
        late.push(
            "curtin in-target --target=/target -- env DEBIAN_FRONTEND=noninteractive pam-auth-update --package --enable goforlinux-unlock || true".into(),
        );
    }

    let mut ai = json!({
        "version": 1,
        "refresh-installer": { "update": false },
        "locale": i.localization.locale,
        "timezone": i.localization.timezone,
        "keyboard": keyboard,
        "identity": {
            "realname": i.identity.display_name,
            "username": i.identity.username,
            "hostname": i.identity.hostname,
            "password": i.identity.password_sha512,
        },
        "apt": {
            "geoip": false,
            "preserve_sources_list": false,
            "fallback": "offline-install",
            "primary": [{ "arches": ["default"], "uri": primary }],
            "security": [{ "arches": ["default"], "uri": primary }],
            "disable_suites": ["security"],
        },
        "drivers": { "install": false },
        "oem": { "install": false },
        "codecs": { "install": false },
        "source": { "search_drivers": false },
        // Safe by default: interactive storage unless `gfl.mode=wipe` + storage-guard approve!
        "interactive-sections": ["storage"],
        "late-commands": late,
        "shutdown": "reboot",
    });

    if wipe_enabled {
        ai["early-commands"] = json!([conditional_storage_guard_early_command(
            &agent_staged,
            i.target.target_disk_serial.as_deref()
        )?]);
    }

    if i.network.proxy.mode == ProxyMode::Manual
        && i.network.proxy.apply_to_target
        && let Some(p) = i
            .network
            .proxy
            .http_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                i.network
                    .proxy
                    .https_url
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            })
        && (p.starts_with("http://") || p.starts_with("https://"))
        && !url_has_credentials(p)
        && gfl_schema::is_routable_target_proxy_url(p)
    {
        ai["proxy"] = json!(p);
    }

    let doc: Value = json!({ "autoinstall": ai });
    let yaml = crate::yaml::to_yaml_string(&doc);
    Ok(format!(
        "#cloud-config\n# Generated by GoForLinux {}\n{yaml}",
        env!("CARGO_PKG_VERSION")
    ))
}

pub(crate) fn meta_data(ctx: &ProvisionContext, suffix: &str) -> String {
    format!(
        "instance-id: goforlinux-{}{suffix}\nlocal-hostname: {}\n",
        ctx.config_digest(),
        ctx.intent.identity.hostname
    )
}

impl DistroAdapter for UbuntuSubiquityAdapter {
    fn adapter_id(&self) -> &'static str {
        "ubuntu-subiquity-v1"
    }

    fn generate(
        &self,
        intent: &UserIntent,
        distro: &DistroSpec,
        catalog: &RemoteCatalog,
    ) -> Result<GeneratedPayload, AdapterError> {
        self.generate_with_passphrase(intent, distro, catalog, None)
    }

    fn generate_with_options(
        &self,
        intent: &UserIntent,
        distro: &DistroSpec,
        catalog: &RemoteCatalog,
        opts: &crate::PayloadGenOptions<'_>,
    ) -> Result<GeneratedPayload, AdapterError> {
        let ctx = ProvisionContext::build_with_options(
            intent,
            distro,
            catalog,
            opts.secrets_passphrase,
            opts.vault_sha256.clone(),
        )?;

        if intent.output.mode == OutputMode::LinuxToGo {
            let gpt_seed = match opts.l2g_seed_override {
                Some(s) if !s.trim().is_empty() => s.trim().to_string(),
                _ => {
                    let rnd = generate_random_hex_128().map_err(AdapterError::Render)?;
                    format!("gfl-l2g:{}:{rnd}", distro.id)
                }
            };
            let nonce = match opts.l2g_seed_override {
                Some(s) if !s.trim().is_empty() => {
                    use sha2::{Digest, Sha256};
                    hex::encode(&Sha256::digest(format!("{s}:nonce").as_bytes())[..16])
                }
                _ => generate_random_hex_128().map_err(AdapterError::Render)?,
            };
            let ids = L2gGptIds::from_seed(&gpt_seed);
            let l2g_ctx = ctx.with_l2g_context(L2gContext {
                gpt_seed: gpt_seed.clone(),
                ids: ids.clone(),
                nonce: nonce.clone(),
            });
            return crate::l2g::generate_l2g_payload(
                self.adapter_id(),
                &l2g_ctx,
                &ids,
                &gpt_seed,
                &nonce,
            );
        }
        let wipe_enabled = intent.target.safety_mode == SafetyMode::FullWipeUnattended;
        let installed = ctx.installed_files()?;

        let user_data = render_user_data(&ctx, wipe_enabled)?;
        let md = meta_data(&ctx, "");
        let manifest_json = render_staged_manifest_json(&installed)?;

        // Files staged directly onto `P1 (CIDATA)` FAT32 root:
        // cloud-init NoCloud automatically loads `/user-data` & `/meta-data` from `CIDATA`!
        let mut overlay = vec![
            OverlayFile::text("user-data", user_data.clone()),
            OverlayFile::text("meta-data", md.clone()),
            OverlayFile::text("gfl/README.txt", ctx.medium_readme()),
            OverlayFile::text(
                "gfl/intent.redacted.json",
                serde_json::to_string_pretty(&intent.redacted()).unwrap_or_default(),
            ),
            OverlayFile::text(
                format!("{PAYLOAD_DIR}/manifest.json"),
                manifest_json.clone(),
            ),
        ];
        for (idx, f) in installed.iter().enumerate() {
            let staged = staged_payload_filename(idx, f);
            overlay.push(OverlayFile::binary(
                format!("{PAYLOAD_DIR}/{staged}"),
                f.contents.clone(),
            ));
        }

        let short_name = short_grub_distro_label(distro);
        let mut entries = vec![BootEntry::standard(
            BootEntryKind::SafeInstall,
            format!("GoForLinux: Safe Install {short_name} (Pick Disk)"),
            vec!["autoinstall".into(), "gfl.mode=safe".into()],
        )];
        if intent.target.include_live_entry {
            entries.push(BootEntry::standard(
                BootEntryKind::TryLive,
                format!("Try {short_name} Live (No Changes to This PC)"),
                vec![],
            ));
        }
        if wipe_enabled {
            entries.push(BootEntry::standard(
                BootEntryKind::FullWipe,
                format!("GoForLinux: Full Wipe {short_name} (ERASES DISK)"),
                vec!["autoinstall".into(), "gfl.mode=wipe".into()],
            ));
        }

        let mut base_args = Vec::new();
        let trimmed_locale = intent.localization.locale.trim();
        if is_safe_kernel_locale_token(trimmed_locale) {
            base_args.push(format!("locale={trimmed_locale}"));
        }

        let boot_menu = BootMenu {
            grub_cfg_paths: vec!["EFI/ubuntu/grub.cfg".into()],
            timeout_secs: 15,
            default_kernel: "/casper/vmlinuz".into(),
            default_initrd: "/casper/initrd".into(),
            default_base_args: base_args,
            default_post_args: vec!["quiet".into(), "splash".into()],
            uses_triple_dash: true,
            entries,
        };

        let rendered_grub = crate::grub::render_gpt3_grub_cfg(&boot_menu);
        for grub_path in &boot_menu.grub_cfg_paths {
            overlay.push(OverlayFile::text(grub_path.clone(), rendered_grub.clone()));
        }

        let mut vm_seed_files = vec![
            OverlayFile::text("user-data", user_data),
            OverlayFile::text("meta-data", meta_data(&ctx, "-vm")),
            OverlayFile::text(format!("{VM_PAYLOAD_DIR}/manifest.json"), manifest_json),
        ];
        for (idx, f) in installed.iter().enumerate() {
            let staged = staged_payload_filename(idx, f);
            vm_seed_files.push(OverlayFile::binary(
                format!("{VM_PAYLOAD_DIR}/{staged}"),
                f.contents.clone(),
            ));
        }

        let vm_seed_kernel_args = if wipe_enabled {
            vec!["autoinstall".into(), "gfl.mode=wipe".into()]
        } else {
            vec!["autoinstall".into(), "gfl.mode=safe".into()]
        };

        Ok(GeneratedPayload {
            adapter_id: self.adapter_id().into(),
            distro_id: distro.id.clone(),
            volume_label: SEED_VOLUME_LABEL.into(),
            overlay_files: overlay,
            boot_menu,
            vm_seed_label: SEED_VOLUME_LABEL.into(),
            vm_seed_files,
            vm_seed_kernel_args,
            l2g: None,
        })
    }
}
