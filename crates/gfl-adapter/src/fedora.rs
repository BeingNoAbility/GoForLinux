//! Fedora KDE Live adapter (Anaconda Kickstart + Live `inst.updates` & Ventoy Live bridge).
//!
//! Live ISOs copy a pre-built image, so Kickstart `%packages` is ignored: everything
//! user-specific happens in `%post` through the shared provisioning scripts, which are
//! embedded as base64 heredocs (no dependency on where the USB stick is mounted).
//!
//! Upstream Anaconda's `/usr/bin/liveinst` explicitly rejects `inst.ks=` on Live media
//! and `pyanaconda/startup_utils.py` ignores `options.ksfile` whenever `--liveinst` is
//! active, reading `/usr/share/anaconda/interactive-defaults.ks` instead.
//! - On direct UEFI USB / Virtual USB media, `liveinst` natively honors `inst.updates=<url>`
//!   (offline `file:///run/initramfs/live/gfl/updates-*.img`) and unpacks gzip-compressed
//!   SVR4 `newc` cpio archives over `/` before starting Anaconda.
//! - On Ventoy USB media, Ventoy's `auto_install` plugin stages the user-selected Kickstart
//!   template at `/ventoy/autoinstall` in initramfs, and our paired `injection` archive
//!   (`gfl/ventoy/<distro>-live-bridge.tar.gz`) installs a dracut `pre-pivot` hook that
//!   bridges `/ventoy/autoinstall` onto `/sysroot/usr/share/anaconda/interactive-defaults.ks`
//!   and auto-launches `/usr/bin/liveinst` (while remaining a no-op if the user boots without
//!   an auto-install template).

use gfl_schema::{
    BootEntry, BootEntryKind, BootMenu, DistroSpec, GeneratedPayload, OverlayFile, RemoteCatalog,
    SafetyMode, UserIntent, VOLUME_LABEL,
};
use serde_json::json;

use crate::context::{LIB_DIR, ProvisionContext};
use crate::ubuntu::base64_lite::encode_wrapped;
use crate::{AdapterError, DistroAdapter};

pub struct FedoraAnacondaLiveAdapter;

pub const KS_SAFE: &str = "gfl/ks-safe.cfg";
pub const KS_WIPE: &str = "gfl/ks-wipe.cfg";
pub const UPDATES_SAFE: &str = "gfl/updates-safe.img";
pub const UPDATES_WIPE: &str = "gfl/updates-wipe.img";

/// Kickstart target path loaded unconditionally by `anaconda --liveinst`.
pub const ANACONDA_LIVE_DEFAULTS_KS: &str = "usr/share/anaconda/interactive-defaults.ks";

/// Dracut `pre-pivot` hook unpacked by Ventoy's `injection` plugin to bridge `/ventoy/autoinstall`
/// into Fedora Live's `/sysroot/usr/share/anaconda/interactive-defaults.ks`.
const VENTOY_DRACUT_LIVE_HOOK: &str = r#"#!/bin/sh
# GoForLinux Ventoy Live Kickstart Bridge for Fedora Live (dracut pre-pivot)
if [ -s /ventoy/autoinstall ] && [ -d /sysroot/usr/share/anaconda ] && [ -x /sysroot/usr/bin/liveinst ]; then
  cp /ventoy/autoinstall /sysroot/usr/share/anaconda/interactive-defaults.ks 2>/dev/null || true
  chmod 0644 /sysroot/usr/share/anaconda/interactive-defaults.ks 2>/dev/null || true
  mkdir -p /sysroot/etc/xdg/autostart 2>/dev/null || true
  cat >/sysroot/etc/xdg/autostart/goforlinux-ventoy-liveinst.desktop <<'EOF'
[Desktop Entry]
Type=Application
Name=GoForLinux Preconfigured Installer
Exec=/usr/bin/liveinst
Terminal=false
X-GNOME-Autostart-enabled=true
X-KDE-autostart-after=panel
EOF
  chmod 0644 /sysroot/etc/xdg/autostart/goforlinux-ventoy-liveinst.desktop 2>/dev/null || true
fi
"#;

/// Kickstart only understands `layout (variant)` in `--xlayouts`.
fn xlayout(layout: &str, variant: Option<&str>) -> String {
    match variant {
        Some(v) if !v.is_empty() => format!("{layout} ({v})"),
        _ => layout.to_string(),
    }
}

/// Escape double-quoted Kickstart option values (`shlex` double-quote rules).
fn escape_ks_dquote(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            _ => out.push(c),
        }
    }
    out
}

/// Render the `%pre` body that:
/// 1. Preserves upstream Live `/run/rootfsbase/usr/share/anaconda/interactive-defaults.ks`
///    directives (including `%include` / `%ksappend`) into `/tmp/gfl-upstream-defaults.ks`
///    while filtering directives we control (including `\` line continuations) and stopping
///    before any section header (`%packages`, `%pre`, `%post`, `%anaconda`, `%addon`, etc.).
/// 2. Generates `/tmp/gfl-storage.ks` — empty in safe mode, or guarded by a single-internal-disk
///    check in `wipe` mode so multi-disk systems fall back to Anaconda's graphical
///    Installation Destination spoke instead of erasing multiple drives.
///
/// Note: avoid lines starting with literal `%` inside `%pre` so `pykickstart`'s section scanner
/// can never confuse shell lines with Kickstart section headers.
fn render_pre_script(wipe: bool) -> String {
    let mut pre = String::from(
        r##"set -eu
ks_tmp="${GFL_KS_TMP_DIR:-/tmp}"
rootfsbase="${GFL_ROOTFSBASE:-/run/rootfsbase}"
upstream_ks="$rootfsbase/usr/share/anaconda/interactive-defaults.ks"
out_upstream="$ks_tmp/gfl-upstream-defaults.ks"
out_storage="$ks_tmp/gfl-storage.ks"
pct=$(printf '\045')
mkdir -p "$ks_tmp"
: >"$out_upstream"
if [ -r "$upstream_ks" ]; then
  skip_cont=0
  while IFS= read -r line || [ -n "$line" ]; do
    if [ "$skip_cont" = 1 ]; then
      case "$line" in
        *\\) skip_cont=1 ;;
        *) skip_cont=0 ;;
      esac
      continue
    fi
    trimmed="${line#"${line%%[![:space:]]*}"}"
    if [ -z "$trimmed" ]; then
      printf '\n' >>"$out_upstream"
      continue
    fi
    case "$trimmed" in
      '#'*)
        printf "${pct}s\n" "$line" >>"$out_upstream"
        continue
        ;;
      "${pct}include"*|"${pct}ksappend"*)
        printf "${pct}s\n" "$line" >>"$out_upstream"
        continue
        ;;
      "${pct}packages"*|"${pct}pre"*|"${pct}post"*|"${pct}anaconda"*|"${pct}addon"*|"${pct}onerror"*|"${pct}traceback"*)
        break
        ;;
      "$pct"*)
        break
        ;;
    esac
    cmd="${trimmed%%[[:space:]]*}"
    cmd="${cmd%\\}"
    case "$cmd" in
      graphical|text|cmdline|lang|keyboard|timezone|rootpw|user|network|firstboot|reboot|poweroff|halt|shutdown|zerombr|clearpart|autopart|ignoredisk|part|reqpart|bootloader|volgroup|logvol|btrfs|raid|mount|nvdimm)
        case "$line" in
          *\\) skip_cont=1 ;;
        esac
        continue
        ;;
    esac
    printf "${pct}s\n" "$line" >>"$out_upstream"
  done <"$upstream_ks"
fi
"##,
    );

    if wipe {
        pre.push_str(
            r##"sys_block="${GFL_SYS_BLOCK_DIR:-/sys/block}"
sys_class_block="${GFL_SYS_CLASS_BLOCK_DIR:-/sys/class/block}"
mounts_file="${GFL_PROCMOUNTS:-/proc/mounts}"
by_label="${GFL_BY_LABEL_DIR:-/dev/disk/by-label}"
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
      /run/initramfs/live|/run/initramfs/live/*|/run/install/repo|/run/install/repo/*|/run/install/source|/run/install/source/*|/cdrom|/cdrom/*|/isodevice|/isodevice/*|/media/*)
        case "$dev" in
          /dev/*|/*) add_excluded_dev "$dev" ;;
        esac
        ;;
    esac
  done <"$mounts_file"
fi
for lbl in GOFORLINUX GFLBOOT GFLCACHE OEMDRV oemdrv CIDATA cidata VENTOY Ventoy VTOYEFI vtoyefi; do
  if [ -e "$by_label/$lbl" ] || [ -L "$by_label/$lbl" ]; then
    add_excluded_dev "$by_label/$lbl"
  fi
done
if { [ "${GFL_SKIP_HOST_PROBES:-0}" != 1 ] || [ "${GFL_TEST_ENABLE_LSBLK:-0}" = 1 ]; } && command -v lsblk >/dev/null 2>&1; then
  while IFS= read -r kvline; do
    [ -n "$kvline" ] || continue
    name=$(printf " ${pct}s\n" "$kvline" | sed -n 's/.* NAME="\([^"]*\)".*/\1/p')
    pkname=$(printf " ${pct}s\n" "$kvline" | sed -n 's/.* PKNAME="\([^"]*\)".*/\1/p')
    label=$(printf " ${pct}s\n" "$kvline" | sed -n 's/.* LABEL="\([^"]*\)".*/\1/p')
    ulbl=$(printf "${pct}s" "${label:-}" | tr '[:lower:]' '[:upper:]')
    case "$ulbl" in
      GOFORLINUX|GFLBOOT|GFLCACHE|OEMDRV|CIDATA|VENTOY|VTOYEFI)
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
    echo "[goforlinux-storage-guard] skip $d: backs live or OEMDRV medium"
    continue
  fi
  ro=$(cat "$entry/ro" 2>/dev/null || echo 0)
  if [ "$ro" = "1" ]; then
    echo "[goforlinux-storage-guard] skip $d: read-only"
    continue
  fi
  dev_link=$(readlink -f "$entry/device" 2>/dev/null || readlink -f "$entry" 2>/dev/null || true)
  case "$dev_link" in
    */usb*)
      echo "[goforlinux-storage-guard] skip $d: USB sysfs transport ($dev_link)"
      continue
      ;;
  esac
  if [ "${GFL_SKIP_HOST_PROBES:-0}" != 1 ] && [ -b "/dev/$d" ] && command -v udevadm >/dev/null 2>&1; then
    if udevadm info --query=property --name="/dev/$d" 2>/dev/null | grep -q '^ID_BUS=usb$'; then
      echo "[goforlinux-storage-guard] skip $d: udev ID_BUS=usb"
      continue
    fi
  fi
  rem=$(cat "$entry/removable" 2>/dev/null || echo 0)
  if [ "$rem" = "1" ]; then
    case "$d" in
      mmcblk*|sr*|fd*)
        echo "[goforlinux-storage-guard] skip $d: removable external media (removable=1)"
        continue
        ;;
      *)
        echo "[goforlinux-storage-guard] note $d: non-USB internal disk reports removable=1 (AHCI hot-plug); counting as internal disk"
        ;;
    esac
  fi
  sectors=$(cat "$entry/size" 2>/dev/null || echo 0)
  case "$sectors" in
    ''|*[!0-9]*) sectors=0 ;;
  esac
  if [ "$sectors" -lt 16777216 ]; then
    echo "[goforlinux-storage-guard] skip $d: smaller than 8 GiB ($sectors sectors)"
    continue
  fi
  candidates="${candidates:+$candidates }$d"
  count=$((count + 1))
done
if [ "$count" -eq 1 ]; then
  echo "[goforlinux-storage-guard] selected single internal disk /dev/$candidates for unattended wipe"
  cat >"$out_storage" <<EOF_GFL_STORAGE
zerombr
ignoredisk --only-use=$candidates
clearpart --drives=$candidates --all --initlabel --disklabel=gpt
autopart --type=btrfs
EOF_GFL_STORAGE
else
  echo "[goforlinux-storage-guard] falling back to interactive Installation Destination spoke: found $count qualifying internal disk(s) (${candidates:-none})"
  echo "# Fallback to interactive storage selection: found $count internal disk(s) (${candidates:-none})" >"$out_storage"
fi
"##,
        );
    } else {
        pre.push_str("echo '# Safe interactive storage mode' >\"$out_storage\"\n");
    }

    pre
}

/// Extract the shared Single-Internal-Disk Wipe Guard shell snippet for Anaconda `%pre`.
pub(crate) fn render_single_disk_wipe_guard_ks() -> &'static str {
    r##"sys_block="${GFL_SYS_BLOCK_DIR:-/sys/block}"
sys_class_block="${GFL_SYS_CLASS_BLOCK_DIR:-/sys/class/block}"
mounts_file="${GFL_PROCMOUNTS:-/proc/mounts}"
by_label="${GFL_BY_LABEL_DIR:-/dev/disk/by-label}"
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
      /run/initramfs/live|/run/initramfs/live/*|/run/install/repo|/run/install/repo/*|/run/install/source|/run/install/source/*|/cdrom|/cdrom/*|/isodevice|/isodevice/*|/media/*)
        case "$dev" in
          /dev/*|/*) add_excluded_dev "$dev" ;;
        esac
        ;;
    esac
  done <"$mounts_file"
fi
for lbl in GOFORLINUX GFLBOOT GFLCACHE OEMDRV oemdrv CIDATA cidata VENTOY Ventoy VTOYEFI vtoyefi; do
  if [ -e "$by_label/$lbl" ] || [ -L "$by_label/$lbl" ]; then
    add_excluded_dev "$by_label/$lbl"
  fi
done
if { [ "${GFL_SKIP_HOST_PROBES:-0}" != 1 ] || [ "${GFL_TEST_ENABLE_LSBLK:-0}" = 1 ]; } && command -v lsblk >/dev/null 2>&1; then
  while IFS= read -r kvline; do
    [ -n "$kvline" ] || continue
    name=$(printf " ${pct}s
" "$kvline" | sed -n 's/.* NAME="\([^"]*\)".*//p')
    pkname=$(printf " ${pct}s
" "$kvline" | sed -n 's/.* PKNAME="\([^"]*\)".*//p')
    label=$(printf " ${pct}s
" "$kvline" | sed -n 's/.* LABEL="\([^"]*\)".*//p')
    ulbl=$(printf "${pct}s" "${label:-}" | tr '[:lower:]' '[:upper:]')
    case "$ulbl" in
      GOFORLINUX|GFLBOOT|GFLCACHE|OEMDRV|CIDATA|VENTOY|VTOYEFI)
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
    echo "[goforlinux-storage-guard] skip $d: backs live or OEMDRV medium"
    continue
  fi
  ro=$(cat "$entry/ro" 2>/dev/null || echo 0)
  if [ "$ro" = "1" ]; then
    echo "[goforlinux-storage-guard] skip $d: read-only"
    continue
  fi
  dev_link=$(readlink -f "$entry/device" 2>/dev/null || readlink -f "$entry" 2>/dev/null || true)
  case "$dev_link" in
    */usb*)
      echo "[goforlinux-storage-guard] skip $d: USB sysfs transport ($dev_link)"
      continue
      ;;
  esac
  if [ "${GFL_SKIP_HOST_PROBES:-0}" != 1 ] && [ -b "/dev/$d" ] && command -v udevadm >/dev/null 2>&1; then
    if udevadm info --query=property --name="/dev/$d" 2>/dev/null | grep -q '^ID_BUS=usb$'; then
      echo "[goforlinux-storage-guard] skip $d: udev ID_BUS=usb"
      continue
    fi
  fi
  rem=$(cat "$entry/removable" 2>/dev/null || echo 0)
  if [ "$rem" = "1" ]; then
    case "$d" in
      mmcblk*|sr*|fd*)
        echo "[goforlinux-storage-guard] skip $d: removable external media (removable=1)"
        continue
        ;;
      *)
        echo "[goforlinux-storage-guard] note $d: non-USB internal disk reports removable=1 (AHCI hot-plug); counting as internal disk"
        ;;
    esac
  fi
  sectors=$(cat "$entry/size" 2>/dev/null || echo 0)
  case "$sectors" in
    ''|*[!0-9]*) sectors=0 ;;
  esac
  if [ "$sectors" -lt 16777216 ]; then
    echo "[goforlinux-storage-guard] skip $d: smaller than 8 GiB ($sectors sectors)"
    continue
  fi
  candidates="${candidates:+$candidates }$d"
  count=$((count + 1))
done
if [ "$count" -eq 1 ]; then
  echo "[goforlinux-storage-guard] selected single internal disk /dev/$candidates for unattended wipe"
  cat >"$out_storage" <<EOF_GFL_STORAGE
zerombr
ignoredisk --only-use=$candidates
clearpart --drives=$candidates --all --initlabel --disklabel=gpt
autopart --type=btrfs
EOF_GFL_STORAGE
else
  echo "[goforlinux-storage-guard] falling back to interactive Installation Destination spoke: found $count qualifying internal disk(s) (${candidates:-none})"
  echo "# Fallback to interactive storage selection: found $count internal disk(s) (${candidates:-none})" >"$out_storage"
fi
"##
}

/// Anaconda `%post --nochroot` helper that exposes `LABEL=GFLCACHE` (or `/gfl/cache` on the live /
/// Ventoy medium) at `<sysroot>/run/gfl-offline-cache` before chrooted `%post` runs.
pub(crate) fn render_offline_cache_nochroot_mount() -> &'static str {
    r#"sysroot="${ANA_INSTALL_PATH:-/mnt/sysroot}"
[ -d "$sysroot" ] || sysroot="/mnt/sysimage"
target_mp="$sysroot/run/gfl-offline-cache"
mkdir -p "$target_mp" 2>/dev/null || true
mounted=0
if [ -e /dev/disk/by-label/GFLCACHE ]; then
  mount -o ro /dev/disk/by-label/GFLCACHE "$target_mp" 2>/dev/null && mounted=1 || true
fi
if [ "$mounted" = 0 ] && command -v blkid >/dev/null 2>&1; then
  cdev=$(blkid -L GFLCACHE 2>/dev/null || true)
  if [ -n "$cdev" ] && [ -b "$cdev" ]; then
    mount -o ro "$cdev" "$target_mp" 2>/dev/null && mounted=1 || true
  fi
fi
if [ "$mounted" = 0 ]; then
  for d in /run/initramfs/live/gfl/cache /run/install/repo/gfl/cache /run/install/source/gfl/cache /isodevice/gfl/cache; do
    if [ -d "$d" ]; then
      mount --bind "$d" "$target_mp" 2>/dev/null && mounted=1 && break || true
    fi
  done
fi
"#
}

pub(crate) fn render_offline_cache_nochroot_umount() -> &'static str {
    r#"sysroot="${ANA_INSTALL_PATH:-/mnt/sysroot}"
[ -d "$sysroot" ] || sysroot="/mnt/sysimage"
umount "$sysroot/run/gfl-offline-cache" 2>/dev/null || true
rmdir "$sysroot/run/gfl-offline-cache" 2>/dev/null || true
"#
}

/// Render a Kickstart file.
pub fn render_kickstart(ctx: &ProvisionContext, wipe: bool) -> String {
    let i = &ctx.intent;
    let mut ks = String::new();
    ks.push_str(&format!(
        "# Generated by GoForLinux {} for {}\n",
        env!("CARGO_PKG_VERSION"),
        ctx.distro.id
    ));
    ks.push_str("%include /tmp/gfl-upstream-defaults.ks\n");
    // Always run Anaconda in graphical mode on Live Desktop media: when every spoke
    // (including storage in single-disk wipe mode) is satisfied, graphical Anaconda begins
    // installation automatically with visible progress UI instead of running invisibly.
    ks.push_str("graphical\n");
    ks.push_str(&format!("lang {}\n", i.localization.locale));
    ks.push_str(&format!(
        "keyboard --xlayouts='{}'\n",
        xlayout(
            &i.localization.keyboard_layout,
            i.localization.keyboard_variant.as_deref()
        )
    ));
    if wipe {
        ks.push_str(&format!("timezone {} --utc\n", i.localization.timezone));
    } else {
        // Safe dual-boot mode aligns RTC to LOCAL time so Windows 10/11 clocks never shift by 8h.
        ks.push_str(&format!("timezone {}\n", i.localization.timezone));
    }
    ks.push_str("rootpw --lock\n");
    ks.push_str(&format!(
        "user --name={} --gecos=\"{}\" --groups=wheel --iscrypted --password={}\n",
        i.identity.username,
        escape_ks_dquote(&i.identity.display_name),
        i.identity.password_sha512
    ));
    ks.push_str(&format!("network --hostname={}\n", i.identity.hostname));
    ks.push_str("firstboot --disable\n");
    if wipe {
        ks.push_str(
            "# FULL UNATTENDED MODE: %pre pins storage to a single internal disk, or falls\n\
             # back to interactive disk selection when 0 or > 1 internal disks exist.\n",
        );
    } else {
        ks.push_str(
            "# SAFE MODE: no storage directives on purpose, so the installer stops ONLY at\n\
             # \"Installation Destination\" and lets you confirm the target disk.\n",
        );
    }
    ks.push_str("%include /tmp/gfl-storage.ks\n");
    ks.push_str("reboot\n\n");

    ks.push_str("%pre --log=/tmp/goforlinux-ks-pre.log\n");
    ks.push_str(&render_pre_script(wipe));
    ks.push_str("%end\n\n");

    ks.push_str("%post --nochroot --log=/tmp/goforlinux-ks-cache-mount.log\n");
    ks.push_str(render_offline_cache_nochroot_mount());
    ks.push_str("%end\n\n");

    ks.push_str("%post --log=/var/log/goforlinux-ks-post.log\n");
    ks.push_str(&format!("mkdir -p {LIB_DIR} /var/lib/goforlinux\n"));
    for f in ctx.installed_files() {
        ks.push_str(&format!("mkdir -p {}\n", f.dir()));
        ks.push_str(&format!("base64 -d > {} <<'GFL_B64_EOF'\n", f.path));
        ks.push_str(&encode_wrapped(&f.contents));
        ks.push_str("\nGFL_B64_EOF\n");
        ks.push_str(&format!("chmod {:o} {}\n", f.mode, f.path));
    }
    ks.push_str(&format!(
        "/usr/bin/bash {LIB_DIR}/provision.sh install || true\n"
    ));
    ks.push_str(&format!(
        "/usr/bin/bash {LIB_DIR}/provision.sh register-firstboot || true\n"
    ));
    ks.push_str("%end\n\n");
    ks.push_str("%post --nochroot --log=/tmp/goforlinux-ks-cache-umount.log\n");
    ks.push_str(render_offline_cache_nochroot_umount());
    ks.push_str("%end\n");
    ks
}

/// Append one SVR4 `newc` (`070701`) cpio record.
fn push_cpio_newc(out: &mut Vec<u8>, ino: u32, mode: u32, nlink: u32, name: &str, data: &[u8]) {
    let namesize = name.len() + 1; // includes trailing NUL
    let header = format!(
        "070701{ino:08X}{mode:08X}{uid:08X}{gid:08X}{nlink:08X}{mtime:08X}{filesize:08X}\
         {devmajor:08X}{devminor:08X}{rdevmajor:08X}{rdevminor:08X}{namesize:08X}{check:08X}",
        uid = 0u32,
        gid = 0u32,
        mtime = 1_700_000_000u32,
        filesize = data.len() as u32,
        devmajor = 0u32,
        devminor = 0u32,
        rdevmajor = 0u32,
        rdevminor = 0u32,
        namesize = namesize as u32,
        check = 0u32,
    );
    debug_assert_eq!(header.len(), 110);
    out.extend_from_slice(header.as_bytes());
    out.extend_from_slice(name.as_bytes());
    out.push(0);
    while !out.len().is_multiple_of(4) {
        out.push(0);
    }
    out.extend_from_slice(data);
    while !out.len().is_multiple_of(4) {
        out.push(0);
    }
}

/// IEEE 802.3 CRC-32 (used by RFC 1952 gzip trailers).
fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

/// Wrap raw bytes in a standard RFC 1952 gzip stream (using RFC 1951 stored blocks).
/// Recognized by `file` as `gzip compressed data` and unpacked by `gzip -dc`.
fn gzip_stored(raw: &[u8]) -> Vec<u8> {
    let blocks = raw.len().div_ceil(65_535).max(1);
    let mut out = Vec::with_capacity(10 + blocks * 5 + raw.len() + 8);
    // RFC 1952 header: ID1=0x1f, ID2=0x8b, CM=8 (deflate), FLG=0, MTIME=0, XFL=0, OS=3 (Unix).
    out.extend_from_slice(&[0x1f, 0x8b, 0x08, 0x00, 0, 0, 0, 0, 0x00, 0x03]);
    if raw.is_empty() {
        out.extend_from_slice(&[0x01, 0x00, 0x00, 0xff, 0xff]);
    } else {
        let chunks: Vec<&[u8]> = raw.chunks(65_535).collect();
        for (idx, chunk) in chunks.iter().enumerate() {
            let is_last = u8::from(idx + 1 == chunks.len());
            let len = chunk.len() as u16;
            let nlen = !len;
            out.push(is_last); // BFINAL=is_last, BTYPE=00 (stored)
            out.extend_from_slice(&len.to_le_bytes());
            out.extend_from_slice(&nlen.to_le_bytes());
            out.extend_from_slice(chunk);
        }
    }
    out.extend_from_slice(&crc32_ieee(raw).to_le_bytes());
    out.extend_from_slice(&(raw.len() as u32).to_le_bytes());
    out
}

/// Build a gzipped SVR4 `newc` cpio `updates.img` placing `kickstart` at
/// `/usr/share/anaconda/interactive-defaults.ks` for Fedora Live's `liveinst`.
pub fn build_anaconda_updates_img(kickstart: &str) -> Vec<u8> {
    let mut cpio = Vec::with_capacity(kickstart.len() + 1024);
    for (idx, dir) in ["usr", "usr/share", "usr/share/anaconda"]
        .iter()
        .enumerate()
    {
        push_cpio_newc(&mut cpio, (idx + 1) as u32, 0o040_755, 2, dir, &[]);
    }
    push_cpio_newc(
        &mut cpio,
        4,
        0o100_644,
        1,
        ANACONDA_LIVE_DEFAULTS_KS,
        kickstart.as_bytes(),
    );
    push_cpio_newc(&mut cpio, 0, 0, 1, "TRAILER!!!", &[]);
    while !cpio.len().is_multiple_of(512) {
        cpio.push(0);
    }
    gzip_stored(&cpio)
}

/// Append one POSIX.1-1988 `ustar` entry (directory `typeflag = b'5'` or regular file `b'0'`).
fn push_tar_ustar_entry(out: &mut Vec<u8>, path: &str, mode: u32, typeflag: u8, data: &[u8]) {
    debug_assert!(path.len() <= 99, "tar entry path fits in 100-byte name");
    let mut hdr = [0u8; 512];
    hdr[..path.len()].copy_from_slice(path.as_bytes());
    hdr[100..107].copy_from_slice(format!("{mode:07o}").as_bytes());
    hdr[108..115].copy_from_slice(b"0000000"); // uid = 0
    hdr[116..123].copy_from_slice(b"0000000"); // gid = 0
    let size_val = if typeflag == b'5' { 0 } else { data.len() };
    hdr[124..135].copy_from_slice(format!("{size_val:011o}").as_bytes());
    hdr[136..147].copy_from_slice(format!("{:011o}", 1_700_000_000u64).as_bytes());
    hdr[148..156].fill(b' ');
    hdr[156] = typeflag;
    hdr[257..263].copy_from_slice(b"ustar\0");
    hdr[263..265].copy_from_slice(b"00");
    hdr[265..269].copy_from_slice(b"root");
    hdr[297..301].copy_from_slice(b"root");

    let chksum: u32 = hdr.iter().map(|&b| u32::from(b)).sum();
    hdr[148..154].copy_from_slice(format!("{chksum:06o}").as_bytes());
    hdr[154] = 0;
    hdr[155] = b' ';

    out.extend_from_slice(&hdr);
    if typeflag != b'5' && !data.is_empty() {
        out.extend_from_slice(data);
        let rem = data.len() % 512;
        if rem != 0 {
            out.resize(out.len() + (512 - rem), 0);
        }
    }
}

/// Build a self-contained `.tar.gz` archive for Ventoy's `injection` plugin so Fedora KDE Live
/// ISOs automatically copy Ventoy's selected `/ventoy/autoinstall` template into
/// `/sysroot/usr/share/anaconda/interactive-defaults.ks` before `switch_root`.
pub fn build_ventoy_live_bridge_targz() -> Vec<u8> {
    let mut tar = Vec::with_capacity(4096);
    for dir in [
        "lib/",
        "lib/dracut/",
        "lib/dracut/hooks/",
        "lib/dracut/hooks/pre-pivot/",
        "usr/",
        "usr/lib/",
        "usr/lib/dracut/",
        "usr/lib/dracut/hooks/",
        "usr/lib/dracut/hooks/pre-pivot/",
    ] {
        push_tar_ustar_entry(&mut tar, dir, 0o755, b'5', &[]);
    }
    let hook_bytes = VENTOY_DRACUT_LIVE_HOOK.as_bytes();
    push_tar_ustar_entry(
        &mut tar,
        "lib/dracut/hooks/pre-pivot/99-gfl-ventoy-live.sh",
        0o755,
        b'0',
        hook_bytes,
    );
    push_tar_ustar_entry(
        &mut tar,
        "usr/lib/dracut/hooks/pre-pivot/99-gfl-ventoy-live.sh",
        0o755,
        b'0',
        hook_bytes,
    );
    // Two 512-byte zero blocks mark end-of-archive in POSIX tar.
    tar.resize(tar.len() + 1024, 0);
    gzip_stored(&tar)
}

impl DistroAdapter for FedoraAnacondaLiveAdapter {
    fn adapter_id(&self) -> &'static str {
        "fedora-anaconda-live-v1"
    }

    fn generate(
        &self,
        intent: &UserIntent,
        distro: &DistroSpec,
        catalog: &RemoteCatalog,
    ) -> Result<GeneratedPayload, AdapterError> {
        let ctx = ProvisionContext::build(intent, distro, catalog)?;
        let wipe_enabled = intent.target.safety_mode == SafetyMode::FullWipeUnattended;
        if ctx.rpmfusion_mirrors.is_empty() {
            return Err(AdapterError::Render(format!(
                "{} has no RPM Fusion pool",
                distro.id
            )));
        }

        let safe_ks = render_kickstart(&ctx, false);
        let safe_updates = build_anaconda_updates_img(&safe_ks);
        let mut overlay = vec![
            OverlayFile::text(KS_SAFE, safe_ks.clone()),
            OverlayFile::binary(UPDATES_SAFE, safe_updates.clone()),
            OverlayFile::text("gfl/README.txt", ctx.medium_readme()),
            OverlayFile::text(
                "gfl/intent.redacted.json",
                serde_json::to_string_pretty(&intent.redacted()).unwrap_or_default(),
            ),
        ];
        let wipe_ks = wipe_enabled.then(|| render_kickstart(&ctx, true));
        let wipe_updates = wipe_ks.as_deref().map(build_anaconda_updates_img);
        if let (Some(w), Some(wu)) = (&wipe_ks, &wipe_updates) {
            overlay.push(OverlayFile::text(KS_WIPE, w.clone()));
            overlay.push(OverlayFile::binary(UPDATES_WIPE, wu.clone()));
        }

        // dracut mounts the live FAT32 USB at `/run/initramfs/live` inside the live OS;
        // `/usr/bin/liveinst` fetches `inst.updates=file:///...` and overlays
        // `/usr/share/anaconda/interactive-defaults.ks` before starting Anaconda.
        let live_args = |updates_path: &str| {
            vec![
                format!("inst.updates=file:///run/initramfs/live/{updates_path}"),
                "liveinst".to_string(),
            ]
        };
        let mut entries = vec![BootEntry {
            kind: BootEntryKind::SafeInstall,
            title: format!(
                "GoForLinux: Safe Preconfigured Install of {} (Confirm Disk Only)",
                distro.name
            ),
            extra_args: live_args(UPDATES_SAFE),
        }];
        if intent.target.include_live_entry {
            entries.push(BootEntry {
                kind: BootEntryKind::TryLive,
                title: format!("Try {} Live Desktop (No Changes to This PC)", distro.name),
                extra_args: vec![],
            });
        }
        if wipe_enabled {
            entries.push(BootEntry {
                kind: BootEntryKind::FullWipe,
                title: format!(
                    "GoForLinux: Full Unattended Install of {} (ERASES ENTIRE DISK)",
                    distro.name
                ),
                extra_args: live_args(UPDATES_WIPE),
            });
        }

        let boot_menu = BootMenu {
            // Fedora's signed GRUB reads `EFI/BOOT/grub.cfg` (on Kiwi ISOs, a tiny stub pointing
            // to `boot/grub2/grub.cfg`); we overwrite both with the rendered menu.
            grub_cfg_paths: vec!["EFI/BOOT/grub.cfg".into(), "boot/grub2/grub.cfg".into()],
            timeout_secs: 15,
            // Fedora 42-45 Kiwi Live paths (overridden dynamically when grub.cfg is parsed).
            default_kernel: "/boot/x86_64/loader/linux".into(),
            default_initrd: "/boot/x86_64/loader/initrd".into(),
            default_base_args: vec![
                format!("root=live:CDLABEL={VOLUME_LABEL}"),
                "rd.live.image".into(),
                "quiet".into(),
                "rhgb".into(),
            ],
            default_post_args: vec![],
            uses_triple_dash: false,
            entries,
        };

        let vm_ks = wipe_ks.clone().unwrap_or_else(|| safe_ks.clone());
        let vm_updates = wipe_updates.unwrap_or(safe_updates);
        let vt_slug = ctx.ventoy_profile_slug();
        let safe_vt = format!("gfl/ventoy/{}--{vt_slug}-safe.ks", distro.id);
        let bridge_vt = format!("gfl/ventoy/{}-live-bridge.tar.gz", distro.id);
        let mut ventoy_files = vec![
            OverlayFile::text(safe_vt.clone(), safe_ks),
            OverlayFile::binary(bridge_vt.clone(), build_ventoy_live_bridge_targz()),
        ];
        let mut templates = vec![json!(format!("/{safe_vt}"))];
        if let Some(w) = wipe_ks {
            let wipe_vt = format!("gfl/ventoy/{}--{vt_slug}-full-wipe.ks", distro.id);
            ventoy_files.push(OverlayFile::text(wipe_vt.clone(), w));
            templates.push(json!(format!("/{wipe_vt}")));
        }
        let default_iso_path = format!("/{}", distro.iso.filename);
        let ventoy_json = serde_json::to_string_pretty(&json!({
            "auto_install": [{ "image": default_iso_path, "template": templates }],
            "injection": [{ "image": format!("/{}", distro.iso.filename), "archive": format!("/{bridge_vt}") }]
        }))
        .unwrap_or_default();

        Ok(GeneratedPayload {
            adapter_id: self.adapter_id().into(),
            distro_id: distro.id.clone(),
            volume_label: VOLUME_LABEL.into(),
            overlay_files: overlay,
            boot_menu,
            // Note: `OEMDRV` pairs natively with Fedora Everything/Netinst ISOs via `inst.ks`;
            // for Fedora Live ISOs in VMs, `VirtualUsbImage` is recommended because Live media
            // loads `inst.updates=file:///...` via `curl`.
            vm_seed_label: "OEMDRV".into(),
            vm_seed_files: vec![
                OverlayFile::text("ks.cfg", vm_ks),
                OverlayFile::binary("updates.img", vm_updates),
            ],
            vm_seed_kernel_args: vec!["inst.ks=hd:LABEL=OEMDRV:/ks.cfg".into()],
            ventoy_json,
            ventoy_files,
        })
    }
}
