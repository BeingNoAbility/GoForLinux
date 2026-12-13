//! Ubuntu Desktop adapter (Subiquity autoinstall via cloud-init NoCloud).

use std::collections::BTreeMap;

use base64_lite::encode as b64;
use gfl_schema::{
    BootEntry, BootEntryKind, BootMenu, DistroSpec, GeneratedPayload, OverlayFile, ProxyMode,
    RemoteCatalog, SafetyMode, UserIntent, VOLUME_LABEL,
};
use serde_json::{Value, json};

use crate::context::{InstalledFile, LIB_DIR, ProvisionContext};
use crate::{AdapterError, DistroAdapter};

pub struct UbuntuSubiquityAdapter;

pub const SEED_DIR: &str = "gfl/seed";
pub const SEED_WIPE_DIR: &str = "gfl/seed-wipe";
pub const PAYLOAD_DIR: &str = "gfl/payload";
pub const VM_PAYLOAD_DIR: &str = "gfl-payload";

/// How provisioning files (`gfl.env`, scripts, `nmconnection`) reach `/target`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeliveryMode {
    /// Stage files on the boot/seed medium (`gfl/payload/*` or `CIDATA` `gfl-payload/*`) and
    /// copy them with `install -D -m` during `late-commands` so zero secrets or base64 blobs
    /// ever land in `user-data` or `/var/log/installer/subiquity-server-debug.log`.
    StagedPayload,
    /// Self-contained fallback used exclusively for Ventoy `auto_install` YAML templates,
    /// where `/cdrom` mounts the untouched official ISO without our `gfl/payload` tree.
    EmbeddedForVentoy,
}

/// Deterministic staged filename (`00-gfl.env`, `06-goforlinux-wifi.nmconnection`, ...).
pub fn staged_payload_filename(idx: usize, f: &InstalledFile) -> String {
    let basename = f.path.rsplit_once('/').map(|(_, b)| b).unwrap_or(&f.path);
    format!("{idx:02}-{basename}")
}

fn url_has_credentials(url: &str) -> bool {
    let rest = url.split_once("://").map(|(_, r)| r).unwrap_or(url);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    authority.contains('@')
}

/// Self-contained `late-commands` fallback for Ventoy (`set +x` suppresses xtrace noise).
fn write_embedded_file_command(f: &InstalledFile) -> String {
    format!(
        "sh -c 'set +x; mkdir -p \"${{GFL_TARGET_PREFIX:-}}/target{dir}\" && printf %s {data} | base64 -d > \"${{GFL_TARGET_PREFIX:-}}/target{path}\" && chmod {mode:o} \"${{GFL_TARGET_PREFIX:-}}/target{path}\"'",
        dir = f.dir(),
        data = b64(&f.contents),
        path = f.path,
        mode = f.mode
    )
}

/// Secret-free `late-commands` script copying staged files from `/cdrom/gfl/payload` or a
/// read-only temporary mount of `CIDATA` / `GOFORLINUX` / `GFLBOOT` (`/run/gfl-cidata`).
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

/// `early-commands` single-internal-disk guard for `FullWipeUnattended`:
/// pins `storage.layout.match.path = /dev/<DISK>` when and only when exactly 1 qualifying
/// non-USB, non-external, writable >= 8 GiB internal disk exists; otherwise strips `storage`
/// and enables `interactive-sections: [storage]` so multi-disk PCs never wipe a secondary drive.
fn storage_guard_early_command() -> String {
    String::from(
        r#"set -eu
sys_block="${GFL_SYS_BLOCK_DIR:-/sys/block}"
sys_class_block="${GFL_SYS_CLASS_BLOCK_DIR:-/sys/class/block}"
mounts_file="${GFL_PROCMOUNTS:-/proc/mounts}"
by_label="${GFL_BY_LABEL_DIR:-/dev/disk/by-label}"
log_file="${GFL_STORAGE_GUARD_LOG:-/var/log/goforlinux-storage-guard.log}"
mkdir -p "$(dirname "$log_file")"
log() {
  printf '%s [goforlinux-storage-guard] %s\n' "$(date '+%F %T')" "$*" >>"$log_file" 2>/dev/null || true
}
excluded_devs=" "
add_excluded_dev() {
  raw_dev=$1
  [ -n "$raw_dev" ] || return 0
  resolved=""
  case "$raw_dev" in
    /*) resolved=$(readlink -f "$raw_dev" 2>/dev/null || true) ;;
  esac
  if [ -n "$resolved" ]; then
    b=${resolved##*/}
  else
    b=${raw_dev##*/}
  fi
  [ -n "$b" ] || return 0
  case "$excluded_devs" in
    *" $b "*) ;;
    *) excluded_devs="$excluded_devs$b " ;;
  esac
}
if [ -r "$mounts_file" ]; then
  while read -r dev mp _rest; do
    case "$mp" in
      /cdrom|/cdrom/*|/isodevice|/isodevice/*|/run/initramfs/live|/run/initramfs/live/*|/run/install/repo|/run/install/repo/*|/run/install/source|/run/install/source/*|/media/*)
        case "$dev" in
          /dev/*|/*) add_excluded_dev "$dev" ;;
        esac
        ;;
    esac
  done <"$mounts_file"
fi
for lbl in GOFORLINUX GFLBOOT GFLCACHE CIDATA cidata OEMDRV oemdrv VENTOY Ventoy VTOYEFI vtoyefi; do
  if [ -e "$by_label/$lbl" ] || [ -L "$by_label/$lbl" ]; then
    add_excluded_dev "$by_label/$lbl"
  fi
done
if { [ "${GFL_SKIP_HOST_PROBES:-0}" != 1 ] || [ "${GFL_TEST_ENABLE_LSBLK:-0}" = 1 ]; } && command -v lsblk >/dev/null 2>&1; then
  while IFS= read -r kvline; do
    [ -n "$kvline" ] || continue
    name=$(printf ' %s\n' "$kvline" | sed -n 's/.* NAME="\([^"]*\)".*/\1/p')
    pkname=$(printf ' %s\n' "$kvline" | sed -n 's/.* PKNAME="\([^"]*\)".*/\1/p')
    label=$(printf ' %s\n' "$kvline" | sed -n 's/.* LABEL="\([^"]*\)".*/\1/p')
    ulbl=$(printf '%s' "${label:-}" | tr '[:lower:]' '[:upper:]')
    case "$ulbl" in
      GOFORLINUX|GFLBOOT|GFLCACHE|CIDATA|OEMDRV|VENTOY|VTOYEFI)
        [ -n "$name" ] && add_excluded_dev "$name"
        [ -n "$pkname" ] && add_excluded_dev "$pkname"
        ;;
    esac
  done <<EOF_LSBLK
$(lsblk -Ppo NAME,PKNAME,LABEL 2>/dev/null || true)
EOF_LSBLK
fi
for loop_dir in "$sys_block"/loop* "$sys_class_block"/loop*; do
  [ -r "$loop_dir/loop/backing_file" ] || continue
  loop_name=${loop_dir##*/}
  case "$excluded_devs" in
    *" $loop_name "*) ;;
    *) continue ;;
  esac
  bf=$(cat "$loop_dir/loop/backing_file" 2>/dev/null || true)
  if [ -n "$bf" ] && [ -r "$mounts_file" ]; then
    best_mp=""
    best_dev=""
    while read -r mdev mmp _mrest; do
      [ "$mmp" = "/" ] && continue
      case "$mdev" in
        /*) ;;
        *) continue ;;
      esac
      case "$bf" in
        "$mmp"|"$mmp"/*)
          if [ "${#mmp}" -gt "${#best_mp}" ]; then
            best_mp="$mmp"
            best_dev="$mdev"
          fi
          ;;
      esac
    done <"$mounts_file"
    [ -n "$best_dev" ] && add_excluded_dev "$best_dev"
  fi
done
pass=0
while [ "$pass" -lt 4 ]; do
  pass=$((pass + 1))
  for ex in $excluded_devs; do
    for sdir in "$sys_class_block/$ex/slaves" "$sys_block/$ex/slaves"; do
      [ -d "$sdir" ] || continue
      for slave in "$sdir"/*; do
        [ -e "$slave" ] || continue
        add_excluded_dev "${slave##*/}"
      done
    done
  done
done
is_excluded_disk() {
  disk=$1
  for ex in $excluded_devs; do
    if [ "$ex" = "$disk" ] || [ -d "$sys_block/$disk/$ex" ]; then
      return 0
    fi
  done
  return 1
}
candidates=""
count=0
for entry in "$sys_block"/*; do
  [ -e "$entry" ] || continue
  d=${entry##*/}
  case "$d" in
    loop*|ram*|zram*|sr*|fd*|dm-*|md*|mtdblock*|mmcblk*boot*|mmcblk*rpmb*|nbd*|zd*)
      continue
      ;;
  esac
  if is_excluded_disk "$d"; then
    log "skip $d: backs installer or seed medium"
    continue
  fi
  ro=$(cat "$entry/ro" 2>/dev/null || echo 0)
  if [ "$ro" = "1" ]; then
    log "skip $d: read-only"
    continue
  fi
  dev_link=$(readlink -f "$entry/device" 2>/dev/null || readlink -f "$entry" 2>/dev/null || true)
  case "$dev_link" in
    */usb*)
      log "skip $d: USB sysfs transport ($dev_link)"
      continue
      ;;
  esac
  if [ "${GFL_SKIP_HOST_PROBES:-0}" != 1 ] && [ -b "/dev/$d" ] && command -v udevadm >/dev/null 2>&1; then
    if udevadm info --query=property --name="/dev/$d" 2>/dev/null | grep -q '^ID_BUS=usb$'; then
      log "skip $d: udev ID_BUS=usb"
      continue
    fi
  fi
  rem=$(cat "$entry/removable" 2>/dev/null || echo 0)
  if [ "$rem" = "1" ]; then
    case "$d" in
      mmcblk*|sr*|fd*)
        log "skip $d: removable external media (removable=1)"
        continue
        ;;
      *)
        log "note $d: non-USB internal disk reports removable=1 (AHCI hot-plug); counting as internal disk"
        ;;
    esac
  fi
  sectors=$(cat "$entry/size" 2>/dev/null || echo 0)
  case "$sectors" in
    ''|*[!0-9]*) sectors=0 ;;
  esac
  if [ "$sectors" -lt 16777216 ]; then
    log "skip $d: smaller than 8 GiB ($sectors sectors)"
    continue
  fi
  candidates="${candidates:+$candidates }$d"
  count=$((count + 1))
done
log "qualifying internal disks ($count): ${candidates:-none}"
# shellcheck disable=SC2086
python3 - $candidates <<'PY'
import os, sys, yaml

autoinstall_path = os.environ.get("GFL_AUTOINSTALL_PATH", "/autoinstall.yaml")
log_path = os.environ.get("GFL_STORAGE_GUARD_LOG", "/var/log/goforlinux-storage-guard.log")
disks = [d for d in sys.argv[1:] if d]

with open(autoinstall_path, "r", encoding="utf-8") as fh:
    doc = yaml.safe_load(fh) or {}

target = doc["autoinstall"] if isinstance(doc.get("autoinstall"), dict) else doc

if len(disks) == 1:
    disk_path = f"/dev/{disks[0]}"
    target["storage"] = {
        "layout": {
            "name": "direct",
            "match": {"path": disk_path},
        }
    }
    sections = target.get("interactive-sections")
    if isinstance(sections, list):
        sections = [s for s in sections if s != "storage"]
        if sections:
            target["interactive-sections"] = sections
        else:
            target.pop("interactive-sections", None)
    msg = f"selected single internal disk {disk_path} for unattended wipe\n"
else:
    target.pop("storage", None)
    sections = target.get("interactive-sections")
    if not isinstance(sections, list):
        sections = []
    if "storage" not in sections:
        sections.append("storage")
    target["interactive-sections"] = sections
    msg = (
        f"falling back to interactive storage selection: found {len(disks)} "
        f"qualifying internal disk(s) ({', '.join(disks) if disks else 'none'})\n"
    )

with open(autoinstall_path, "w", encoding="utf-8") as fh:
    yaml.safe_dump(doc, fh, sort_keys=False)

with open(log_path, "a", encoding="utf-8") as lfh:
    lfh.write(msg)
PY
"#,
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

    let installed = ctx.installed_files();
    let mut late: Vec<String> = match mode {
        DeliveryMode::StagedPayload => vec![staged_payload_late_command(&installed)],
        DeliveryMode::EmbeddedForVentoy => {
            installed.iter().map(write_embedded_file_command).collect()
        }
    };
    late.push(
        r#"sh -ec 'mp=/target/run/gfl-offline-cache; mkdir -p "$mp" 2>/dev/null || true; if [ -e /dev/disk/by-label/GFLCACHE ]; then mount -o ro,nosuid,nodev,noexec /dev/disk/by-label/GFLCACHE "$mp" 2>/dev/null || true; elif [ -d /cdrom/gfl/cache ]; then { mount --bind /cdrom/gfl/cache "$mp" 2>/dev/null && { mount -o remount,bind,ro,nosuid,nodev,noexec "$mp" 2>/dev/null || true; }; } || true; elif [ -d /isodevice/gfl/cache ]; then { mount --bind /isodevice/gfl/cache "$mp" 2>/dev/null && { mount -o remount,bind,ro,nosuid,nodev,noexec "$mp" 2>/dev/null || true; }; } || true; fi' || true"#
            .to_string(),
    );
    late.push(format!(
        "curtin in-target --target=/target -- /usr/bin/bash {LIB_DIR}/provision.sh install || true"
    ));
    late.push(format!(
        "curtin in-target --target=/target -- /usr/bin/bash {LIB_DIR}/provision.sh register-firstboot || true"
    ));
    late.push(
        "sh -ec 'umount /target/run/gfl-offline-cache 2>/dev/null || true; rmdir /target/run/gfl-offline-cache 2>/dev/null || true' || true"
            .to_string(),
    );

    let mut ai = json!({
        "version": 1,
        // Never let the installer update itself over the network (a classic hang).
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
            // Skip the slow GeoIP lookup: the Windows-side speed test already chose a mirror.
            "geoip": false,
            "preserve_sources_list": false,
            // Install from the ISO alone if the mirror is unreachable.
            "fallback": "offline-install",
            "primary": [{ "arches": ["default"], "uri": primary }],
            "security": [{ "arches": ["default"], "uri": primary }],
            // No security-pocket upgrades *during* install (they are applied afterwards by
            // the normal updater); stage 1 rewrites sources.list with all pockets.
            "disable_suites": ["security"],
        },
        // Drivers, OEM metapackages, and codecs are handled by GoForLinux with lspci
        // detection + bounded mirror fallback so Subiquity never stalls online.
        "drivers": { "install": false },
        "oem": { "install": false },
        "codecs": { "install": false },
        "source": { "search_drivers": false },
        "late-commands": late,
        "shutdown": "reboot",
    });

    if wipe {
        ai["early-commands"] = json!([storage_guard_early_command()]);
        ai["storage"] = json!({ "layout": { "name": "direct" } });
    } else {
        // Everything is automatic except the disk-selection screen.
        ai["interactive-sections"] = json!(["storage"]);
    }

    // Never leak authenticated proxy URLs (`user:pass@host`) or `socks5://` / `socks5h://` URLs
    // into `autoinstall.proxy` in ANY mode (Subiquity logs `autoinstall.proxy` in world-readable
    // `/var/log/installer/` and curtin only supports unauthenticated `http(s)://` proxies).
    // Stage 1 installs authenticated / SOCKS5 proxies from `0600` `gfl.env` into `0600` APT drop-ins.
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

        // VM seed (CIDATA): pairs with the untouched official ISO in any hypervisor,
        // staging all `InstalledFile`s under `gfl-payload/` to keep `user-data` secret-free.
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

        // Ventoy auto-install plugin bundle (profile-slugged YAML templates so multiple recipes
        // for the same Ubuntu ISO can coexist side-by-side in Ventoy's boot template menu).
        let vt_slug = ctx.ventoy_profile_slug();
        let safe_vt = format!("gfl/ventoy/{}--{vt_slug}-safe.yaml", distro.id);
        let safe_vt_ud = render_user_data_with_mode(&ctx, false, DeliveryMode::EmbeddedForVentoy)?;
        let mut ventoy_files = vec![OverlayFile::text(safe_vt.clone(), safe_vt_ud)];
        let mut templates = vec![json!(format!("/{safe_vt}"))];
        if wipe_enabled {
            let wipe_vt = format!("gfl/ventoy/{}--{vt_slug}-full-wipe.yaml", distro.id);
            let wipe_vt_ud =
                render_user_data_with_mode(&ctx, true, DeliveryMode::EmbeddedForVentoy)?;
            ventoy_files.push(OverlayFile::text(wipe_vt.clone(), wipe_vt_ud));
            templates.push(json!(format!("/{wipe_vt}")));
        }
        let ventoy_json = serde_json::to_string_pretty(&json!({
            "auto_install": [{ "image": format!("/{}", distro.iso.filename), "template": templates }]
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

/// Tiny dependency-free base64 (standard alphabet, padded).
pub(crate) mod base64_lite {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

    pub fn encode(data: &[u8]) -> String {
        let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
        for chunk in data.chunks(3) {
            let b = [
                chunk[0],
                *chunk.get(1).unwrap_or(&0),
                *chunk.get(2).unwrap_or(&0),
            ];
            let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
            out.push(ALPHABET[(n >> 18) as usize & 63] as char);
            out.push(ALPHABET[(n >> 12) as usize & 63] as char);
            out.push(if chunk.len() > 1 {
                ALPHABET[(n >> 6) as usize & 63] as char
            } else {
                '='
            });
            out.push(if chunk.len() > 2 {
                ALPHABET[n as usize & 63] as char
            } else {
                '='
            });
        }
        out
    }

    /// Wrap at 76 columns (MIME style) for heredocs.
    pub fn encode_wrapped(data: &[u8]) -> String {
        let s = encode(data);
        let mut out = String::with_capacity(s.len() + s.len() / 76 + 1);
        for (i, c) in s.chars().enumerate() {
            if i > 0 && i % 76 == 0 {
                out.push('\n');
            }
            out.push(c);
        }
        out
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn rfc4648_vectors() {
            for (i, o) in [
                ("", ""),
                ("f", "Zg=="),
                ("fo", "Zm8="),
                ("foo", "Zm9v"),
                ("foobar", "Zm9vYmFy"),
            ] {
                assert_eq!(super::encode(i.as_bytes()), o);
            }
        }
    }
}
