//! Ubuntu Desktop adapter (Subiquity autoinstall via cloud-init NoCloud + `gfl-agent`).

use std::collections::BTreeMap;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64_STD;
use gfl_schema::{
    BootEntry, BootEntryKind, BootMenu, DistroSpec, GeneratedPayload, OverlayFile, ProxyMode,
    RemoteCatalog, SafetyMode, UserIntent, VOLUME_LABEL,
};
use serde_json::{Value, json};

use crate::context::{GFL_AGENT_PATH, InstalledFile, ProvisionContext};
use crate::fedora::build_ventoy_agent_only_targz;
use crate::{AdapterError, DistroAdapter};

pub struct UbuntuSubiquityAdapter;

pub const SEED_DIR: &str = "gfl/seed";
pub const SEED_WIPE_DIR: &str = "gfl/seed-wipe";
pub const PAYLOAD_DIR: &str = "gfl/payload";
pub const VM_PAYLOAD_DIR: &str = "gfl-payload";

/// How provisioning files (`plan-meta.json`, `plan-secrets.json`, `gfl-agent`, `nmconnection`)
/// reach `/target`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeliveryMode {
    /// Stage files on the boot/seed medium (`gfl/payload/*` or `CIDATA` `gfl-payload/*`) and
    /// copy them with `install -D -m` during `late-commands` so zero secrets or base64 blobs
    /// ever land in `user-data` or `/var/log/installer/subiquity-server-debug.log`.
    StagedPayload,
    /// Ventoy `auto_install` YAML template paired with a Ventoy `injection` archive delivering
    /// `/usr/local/bin/gfl-agent`, while small config files are embedded via base64.
    EmbeddedForVentoy,
}

/// Deterministic staged filename (`00-plan-meta.json`, `01-plan-secrets.json`, ...).
pub fn staged_payload_filename(idx: usize, f: &InstalledFile) -> String {
    let basename = f.path.rsplit_once('/').map(|(_, b)| b).unwrap_or(&f.path);
    format!("{idx:02}-{basename}")
}

fn url_has_credentials(url: &str) -> bool {
    let rest = url.split_once("://").map(|(_, r)| r).unwrap_or(url);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    authority.contains('@')
}

/// Self-contained `late-commands` fallback for small Ventoy config files (`set +x` suppresses xtrace;
/// `umask 077` prevents any brief world-readable window before `chmod`).
fn write_embedded_file_command(f: &InstalledFile) -> String {
    format!(
        "sh -c 'set +x; umask 077; mkdir -p \"${{GFL_TARGET_PREFIX:-}}/target{dir}\" && printf %s {data} | base64 -d > \"${{GFL_TARGET_PREFIX:-}}/target{path}\" && chmod {mode:o} \"${{GFL_TARGET_PREFIX:-}}/target{path}\"'",
        dir = f.dir(),
        data = B64_STD.encode(&f.contents),
        path = f.path,
        mode = f.mode
    )
}

/// Secret-free `late-commands` script copying staged files (including static `gfl-agent`) from
/// `/cdrom/gfl/payload` or a read-only temporary mount of `CIDATA` / `GOFORLINUX` / `GFLBOOT`.
fn staged_payload_late_command(files: &[InstalledFile]) -> String {
    let mut script = String::from(
        r#"set -eu
src=""
mnt="${GFL_CIDATA_MNT:-/run/gfl-cidata}"
cleanup_mnt=""
cdrom_dir="${GFL_CDROM_DIR:-/cdrom}"
for d in "$cdrom_dir/gfl/payload" "$cdrom_dir/gfl-payload"; do
  if [ -d "$d" ]; then
    src="$d"
    break
  fi
done
if [ -z "$src" ]; then
  by_label="${GFL_BY_LABEL_DIR:-/dev/disk/by-label}"
  cands="$by_label/CIDATA $by_label/cidata $by_label/GOFORLINUX $by_label/GFLBOOT"
  if [ "${GFL_SKIP_HOST_PROBES:-0}" != 1 ] && command -v blkid >/dev/null 2>&1; then
    for lbl in CIDATA cidata GOFORLINUX GFLBOOT; do
      dev=$(blkid -L "$lbl" 2>/dev/null || true)
      [ -n "$dev" ] && cands="$cands $dev"
    done
  fi
  for cand in $cands; do
    [ -b "$cand" ] || continue
    mkdir -p "$mnt"
    if mount -o ro,nosuid,nodev,noexec "$cand" "$mnt" 2>/dev/null; then
      if [ -d "$mnt/gfl-payload" ]; then
        src="$mnt/gfl-payload"
        cleanup_mnt="$mnt"
        break
      elif [ -d "$mnt/gfl/payload" ]; then
        src="$mnt/gfl/payload"
        cleanup_mnt="$mnt"
        break
      fi
      umount "$mnt" 2>/dev/null || true
    fi
  done
fi
if [ -z "$src" ]; then
  echo "GoForLinux: staged payload directory not found on /cdrom or CIDATA" >&2
  exit 1
fi
cleanup() {
  if [ -n "$cleanup_mnt" ]; then
    umount "$cleanup_mnt" 2>/dev/null || true
  fi
}
trap cleanup EXIT
"#,
    );
    for (idx, f) in files.iter().enumerate() {
        let staged = staged_payload_filename(idx, f);
        script.push_str(&format!(
            "install -D -m {mode:o} \"$src/{staged}\" \"${{GFL_TARGET_PREFIX:-}}/target{path}\"\n",
            mode = f.mode,
            path = f.path
        ));
    }
    script
}

/// Thin POSIX `early-commands` bootstrapper that locates our static `gfl-agent` binary and runs
/// `gfl-agent storage-guard --mode ubuntu-autoinstall`. Fails closed if `gfl-agent` is missing!
fn storage_guard_early_command(agent_staged_name: &str) -> String {
    format!(
        r#"set -eu
agent=""
mnt="/run/gfl-guard-src"
cleanup_mnt=""
for cand in "{GFL_AGENT_PATH}" "/cdrom/{PAYLOAD_DIR}/{agent_staged_name}" "/cdrom/{VM_PAYLOAD_DIR}/{agent_staged_name}"; do
  if [ -f "$cand" ]; then
    agent="$cand"
    break
  fi
done
if [ -z "$agent" ]; then
  for lbl in CIDATA cidata GOFORLINUX GFLBOOT; do
    dev="/dev/disk/by-label/$lbl"
    [ -b "$dev" ] || continue
    mkdir -p "$mnt"
    if mount -o ro,nosuid,nodev,noexec "$dev" "$mnt" 2>/dev/null; then
      for rel in "{PAYLOAD_DIR}/{agent_staged_name}" "{VM_PAYLOAD_DIR}/{agent_staged_name}"; do
        if [ -f "$mnt/$rel" ]; then
          cp -f "$mnt/$rel" /tmp/gfl-agent
          chmod 0755 /tmp/gfl-agent
          agent="/tmp/gfl-agent"
          break
        fi
      done
      umount "$mnt" 2>/dev/null || true
      [ -n "$agent" ] && break
    fi
  done
fi
if [ -n "$agent" ]; then
  if [ "$agent" != "/tmp/gfl-agent" ] && [ ! -x "$agent" ]; then
    cp -f "$agent" /tmp/gfl-agent
    chmod 0755 /tmp/gfl-agent
    agent="/tmp/gfl-agent"
  fi
  exec "$agent" storage-guard --mode ubuntu-autoinstall --autoinstall-path "${{GFL_AUTOINSTALL_PATH:-/autoinstall.yaml}}"
fi
echo "GoForLinux: gfl-agent missing; refusing blind unattended wipe" >&2
exit 1
"#
    )
}

/// Build the autoinstall `user-data` document (staged secret-free delivery by default).
pub fn render_user_data(ctx: &ProvisionContext, wipe: bool) -> Result<String, AdapterError> {
    render_user_data_with_mode(ctx, wipe, DeliveryMode::StagedPayload)
}

/// Build the autoinstall `user-data` document for a specific [`DeliveryMode`].
pub fn render_user_data_with_mode(
    ctx: &ProvisionContext,
    wipe: bool,
    mode: DeliveryMode,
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

    let full_installed = ctx.installed_files();
    let agent_staged = full_installed
        .iter()
        .enumerate()
        .find(|(_, f)| f.path == GFL_AGENT_PATH)
        .map(|(idx, f)| staged_payload_filename(idx, f))
        .unwrap_or_else(|| "09-gfl-agent".to_string());

    let mut late: Vec<String> = match mode {
        DeliveryMode::StagedPayload => vec![staged_payload_late_command(&full_installed)],
        DeliveryMode::EmbeddedForVentoy => {
            let mut cmds: Vec<String> = ctx
                .installed_config_files()
                .iter()
                .map(write_embedded_file_command)
                .collect();
            cmds.push(format!(
                "sh -ec 'install -D -m 0755 {GFL_AGENT_PATH} \"${{GFL_TARGET_PREFIX:-}}/target{GFL_AGENT_PATH}\"'"
            ));
            cmds
        }
    };
    // Mount offline cache at `/target/var/cache/gfl-offline-cache` (NEVER `/target/run/...`, which
    // `curtin in-target` shadows with `mount --bind /run /target/run`).
    late.push(
        r#"sh -ec 'mp=/target/var/cache/gfl-offline-cache; mkdir -p "$mp" 2>/dev/null || true; mounted=0; if [ -e /dev/disk/by-label/GFLCACHE ]; then mount -o ro,nosuid,nodev,noexec /dev/disk/by-label/GFLCACHE "$mp" 2>/dev/null && mounted=1 || true; fi; if [ "$mounted" = 0 ] && command -v blkid >/dev/null 2>&1; then cdev=$(blkid -L GFLCACHE 2>/dev/null || true); if [ -n "$cdev" ] && [ -b "$cdev" ]; then mount -o ro,nosuid,nodev,noexec "$cdev" "$mp" 2>/dev/null && mounted=1 || true; fi; fi; if [ "$mounted" = 0 ]; then for d in /cdrom/gfl/cache /isodevice/gfl/cache; do if [ -d "$d" ] && mount --bind "$d" "$mp" 2>/dev/null; then mount -o remount,bind,ro,nosuid,nodev,noexec "$mp" 2>/dev/null || true; mounted=1; break; fi; done; fi' || true"#
            .to_string(),
    );
    late.push(format!(
        "curtin in-target --target=/target -- {GFL_AGENT_PATH} apply --stage install || true"
    ));
    late.push(format!(
        "curtin in-target --target=/target -- {GFL_AGENT_PATH} apply --stage register-firstboot || true"
    ));
    late.push(
        "sh -ec 'umount /target/var/cache/gfl-offline-cache 2>/dev/null || true; rmdir /target/var/cache/gfl-offline-cache 2>/dev/null || true' || true"
            .to_string(),
    );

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
        "late-commands": late,
        "shutdown": "reboot",
    });

    if wipe {
        ai["early-commands"] = json!([storage_guard_early_command(&agent_staged)]);
        ai["storage"] = json!({ "layout": { "name": "direct" } });
    } else {
        ai["interactive-sections"] = json!(["storage"]);
    }

    // Never leak authenticated proxy URLs (`user:pass@host`) or `socks5://` / `socks5h://` URLs
    // into `autoinstall.proxy` (Subiquity logs it world-readably; `gfl-agent` configures 0600 APT proxy).
    if i.network.proxy.mode == ProxyMode::Manual
        && let Some(p) = i
            .network
            .proxy
            .http_url
            .as_ref()
            .or(i.network.proxy.https_url.as_ref())
        && (p.starts_with("http://") || p.starts_with("https://"))
        && !url_has_credentials(p)
    {
        ai["proxy"] = json!(p);
    }

    let doc: Value = json!({ "autoinstall": ai });
    let yaml = serde_yaml::to_string(&doc).map_err(|e| AdapterError::Render(e.to_string()))?;
    Ok(format!(
        "#cloud-config\n# Generated by GoForLinux {}\n{yaml}",
        env!("CARGO_PKG_VERSION")
    ))
}

fn meta_data(ctx: &ProvisionContext, suffix: &str) -> String {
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

    fn generate_with_pinned_hashes(
        &self,
        intent: &UserIntent,
        distro: &DistroSpec,
        catalog: &RemoteCatalog,
        pinned_direct_shas: &BTreeMap<String, String>,
    ) -> Result<GeneratedPayload, AdapterError> {
        let ctx = ProvisionContext::build(intent, distro, catalog)?
            .with_pinned_direct_shas(pinned_direct_shas.clone());
        let wipe_enabled = intent.target.safety_mode == SafetyMode::FullWipeUnattended;
        let installed = ctx.installed_files();

        let safe_ud = render_user_data_with_mode(&ctx, false, DeliveryMode::StagedPayload)?;
        let mut overlay = vec![
            OverlayFile::text(format!("{SEED_DIR}/user-data"), safe_ud.clone()),
            OverlayFile::text(format!("{SEED_DIR}/meta-data"), meta_data(&ctx, "")),
            OverlayFile::text("gfl/README.txt", ctx.medium_readme()),
            OverlayFile::text(
                "gfl/intent.redacted.json",
                serde_json::to_string_pretty(&intent.redacted()).unwrap_or_default(),
            ),
        ];
        let wipe_ud = if wipe_enabled {
            let w = render_user_data_with_mode(&ctx, true, DeliveryMode::StagedPayload)?;
            overlay.push(OverlayFile::text(
                format!("{SEED_WIPE_DIR}/user-data"),
                w.clone(),
            ));
            overlay.push(OverlayFile::text(
                format!("{SEED_WIPE_DIR}/meta-data"),
                meta_data(&ctx, "-wipe"),
            ));
            Some(w)
        } else {
            None
        };
        for (idx, f) in installed.iter().enumerate() {
            let staged = staged_payload_filename(idx, f);
            overlay.push(OverlayFile::binary(
                format!("{PAYLOAD_DIR}/{staged}"),
                f.contents.clone(),
            ));
        }

        let mut entries = vec![BootEntry::standard(
            BootEntryKind::SafeInstall,
            format!(
                "GoForLinux: Safe Preconfigured Install of {} (Confirm Disk Only)",
                distro.name
            ),
            vec![
                "autoinstall".into(),
                format!("ds=nocloud;s=/cdrom/{SEED_DIR}/"),
            ],
        )];
        if intent.target.include_live_entry {
            entries.push(BootEntry::standard(
                BootEntryKind::TryLive,
                format!("Try {} Live Desktop (No Changes to This PC)", distro.name),
                vec![],
            ));
        }
        if wipe_enabled {
            entries.push(BootEntry::standard(
                BootEntryKind::FullWipe,
                format!(
                    "GoForLinux: Full Unattended Install of {} (ERASES ENTIRE DISK)",
                    distro.name
                ),
                vec![
                    "autoinstall".into(),
                    format!("ds=nocloud;s=/cdrom/{SEED_WIPE_DIR}/"),
                ],
            ));
        }

        let boot_menu = BootMenu {
            grub_cfg_paths: vec!["boot/grub/grub.cfg".into()],
            timeout_secs: 15,
            default_kernel: "/casper/vmlinuz".into(),
            default_initrd: "/casper/initrd".into(),
            default_base_args: vec![],
            default_post_args: vec!["quiet".into(), "splash".into()],
            uses_triple_dash: true,
            entries,
        };

        let vm_ud = wipe_ud.unwrap_or(safe_ud);
        let mut vm_seed_files = vec![
            OverlayFile::text("user-data", vm_ud),
            OverlayFile::text("meta-data", meta_data(&ctx, "-vm")),
        ];
        for (idx, f) in installed.iter().enumerate() {
            let staged = staged_payload_filename(idx, f);
            vm_seed_files.push(OverlayFile::binary(
                format!("{VM_PAYLOAD_DIR}/{staged}"),
                f.contents.clone(),
            ));
        }

        // Ventoy auto-install plugin bundle: compact YAML template(s) + Ventoy injection archive
        // delivering `/usr/local/bin/gfl-agent`.
        let vt_slug = ctx.ventoy_profile_slug();
        let safe_vt = format!("gfl/ventoy/{}--{vt_slug}-safe.yaml", distro.id);
        let bridge_vt = format!("gfl/ventoy/{}-agent-bridge.tar.gz", distro.id);
        let safe_vt_ud = render_user_data_with_mode(&ctx, false, DeliveryMode::EmbeddedForVentoy)?;
        let mut ventoy_files = vec![
            OverlayFile::text(safe_vt.clone(), safe_vt_ud),
            OverlayFile::binary(bridge_vt.clone(), build_ventoy_agent_only_targz()),
        ];
        let mut templates = vec![json!(format!("/{safe_vt}"))];
        if wipe_enabled {
            let wipe_vt = format!("gfl/ventoy/{}--{vt_slug}-full-wipe.yaml", distro.id);
            let wipe_vt_ud =
                render_user_data_with_mode(&ctx, true, DeliveryMode::EmbeddedForVentoy)?;
            ventoy_files.push(OverlayFile::text(wipe_vt.clone(), wipe_vt_ud));
            templates.push(json!(format!("/{wipe_vt}")));
        }
        let default_iso = format!("/{}", distro.iso.filename);
        let ventoy_json = serde_json::to_string_pretty(&json!({
            "auto_install": [{ "image": default_iso, "template": templates }],
            "injection": [{ "image": format!("/{}", distro.iso.filename), "archive": format!("/{bridge_vt}") }]
        }))
        .unwrap_or_default();

        Ok(GeneratedPayload {
            adapter_id: self.adapter_id().into(),
            distro_id: distro.id.clone(),
            volume_label: VOLUME_LABEL.into(),
            overlay_files: overlay,
            boot_menu,
            vm_seed_label: "CIDATA".into(),
            vm_seed_files,
            vm_seed_kernel_args: vec!["autoinstall".into()],
            ventoy_json,
            ventoy_files,
        })
    }
}
