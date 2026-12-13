#!/usr/bin/env bash
# GoForLinux Reproducible `.raw.zst` Linux To Go Golden Portable SSD Image Builder
#
# Builds a clean, hardware-agnostic, UEFI Secure Boot-compatible GPT disk image:
#   - Partition 1 (256 MiB, FAT32 ESP, label `GFLTOGOEFI`):
#       Standard removable fallback path `/EFI/BOOT/BOOTX64.EFI` (Microsoft-signed shim) +
#       signed `grubx64.efi` — ZERO host motherboard NVRAM modifications.
#   - Partition 2 (Btrfs rootfs, label `GFLROOT`, mounted with `compress=zstd:1,noatime,ssd`):
#       Pre-installed upstream Ubuntu 26.04 LTS / Fedora KDE 45 / Bazzite Atomic desktop with:
#         * `gfl-togo-early.service` + `/usr/local/lib/goforlinux/gfl-togo-init.sh`
#           (first-boot 3s online rootfs expansion + `GFLSEED` account/Wi-Fi/SSH import +
#            `GFLCACHE` local USB 3.2 app sideloading + cryptographic `GFLSEED` secret wipe)
#         * Flash wear protection: pure-RAM `zram`, zero disk swap, `journald` 64M cap
#         * Cross-PC roaming: universal initramfs (`hostonly="no"` / `MODULES=most`),
#           zero static `/etc/X11/xorg.conf`, host internal disks `UDISKS_AUTO=0`, hibernation off.
#
# Usage (requires Linux root/loopback in GitHub Actions `ubuntu-latest` or local builder):
#   sudo ./scripts/build-togo-image.sh --distro ubuntu-26.04-lts-desktop --out ./dist-togo

set -euo pipefail

DISTRO_ID=""
OUT_DIR="./dist-togo"
RAW_SIZE_GIB="14"

while [ $# -gt 0 ]; do
    case "$1" in
        --distro)
            DISTRO_ID="${2:-}"
            shift 2
            ;;
        --out)
            OUT_DIR="${2:-}"
            shift 2
            ;;
        --size-gib)
            RAW_SIZE_GIB="${2:-14}"
            shift 2
            ;;
        *)
            echo "Unknown argument: $1" >&2
            echo "Usage: $0 --distro <ubuntu-26.04-lts-desktop|fedora-kde-45|bazzite-kde|bazzite-nvidia> [--out DIR]" >&2
            exit 2
            ;;
    esac
done

if [ -z "$DISTRO_ID" ]; then
    echo "error: --distro is required" >&2
    exit 2
fi

if [ "$(id -u)" -ne 0 ]; then
    echo "error: build-togo-image.sh requires root privileges for loop-device & btrfs mount" >&2
    exit 1
fi

REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
ASSETS_DIR="$REPO_ROOT/crates/gfl-adapter/assets"
mkdir -p "$OUT_DIR"

case "$DISTRO_ID" in
    ubuntu-26.04-lts-desktop)
        OUT_NAME="gfl-togo-ubuntu-26.04-amd64.raw"
        FAMILY="ubuntu"
        ;;
    fedora-kde-45)
        OUT_NAME="gfl-togo-fedora-kde-45-x86_64.raw"
        FAMILY="fedora"
        ;;
    bazzite-kde)
        OUT_NAME="gfl-togo-bazzite-kde-45-x86_64.raw"
        FAMILY="fedora-atomic"
        OCI_REF="ghcr.io/ublue-os/bazzite:stable"
        ;;
    bazzite-nvidia)
        OUT_NAME="gfl-togo-bazzite-nvidia-45-x86_64.raw"
        FAMILY="fedora-atomic"
        OCI_REF="ghcr.io/ublue-os/bazzite-nvidia-open:stable"
        ;;
    *)
        echo "error: unsupported --distro '$DISTRO_ID'" >&2
        exit 2
        ;;
esac

RAW_PATH="$OUT_DIR/$OUT_NAME"
ZST_PATH="${RAW_PATH}.zst"
WORK_MNT="$(mktemp -d /tmp/gfl-togo-mnt.XXXXXX)"
LOOP_DEV=""

cleanup() {
    set +e
    if mountpoint -q "$WORK_MNT/boot/efi" 2>/dev/null; then
        umount -R "$WORK_MNT/boot/efi"
    fi
    if mountpoint -q "$WORK_MNT" 2>/dev/null; then
        umount -R "$WORK_MNT"
    fi
    if [ -n "$LOOP_DEV" ]; then
        losetup -d "$LOOP_DEV" 2>/dev/null || true
    fi
    rmdir "$WORK_MNT" 2>/dev/null || true
}
trap cleanup EXIT

echo "[gfl-togo] Allocating ${RAW_SIZE_GIB} GiB sparse GPT image at $RAW_PATH..."
truncate -s "${RAW_SIZE_GIB}G" "$RAW_PATH"
sgdisk --clear \
    --new=1:2048:+256M --typecode=1:EF00 --change-name=1:GFLTOGOEFI \
    --new=2:0:0        --typecode=2:8304 --change-name=2:GFLROOT \
    "$RAW_PATH"

LOOP_DEV="$(losetup --find --partscan --show "$RAW_PATH")"
ESP_PART="${LOOP_DEV}p1"
ROOT_PART="${LOOP_DEV}p2"

mkfs.vfat -F 32 -n GFLTOGOEFI "$ESP_PART"
mkfs.btrfs -f -L GFLROOT "$ROOT_PART"

mount -o compress=zstd:1,noatime,ssd "$ROOT_PART" "$WORK_MNT"
mkdir -p "$WORK_MNT/boot/efi"
mount "$ESP_PART" "$WORK_MNT/boot/efi"

install_gfl_togo_hooks() {
    local root=$1
    install -d -m 0755 "$root/usr/local/lib/goforlinux" "$root/usr/local/bin" "$root/etc/systemd/system"
    install -m 0755 "$ASSETS_DIR/lib.sh" "$root/usr/local/lib/goforlinux/lib.sh"
    install -m 0755 "$ASSETS_DIR/provision.sh" "$root/usr/local/lib/goforlinux/provision.sh"
    install -m 0755 "$ASSETS_DIR/distro-ubuntu.sh" "$root/usr/local/lib/goforlinux/distro-ubuntu.sh"
    install -m 0755 "$ASSETS_DIR/distro-fedora.sh" "$root/usr/local/lib/goforlinux/distro-fedora.sh"
    install -m 0755 "$ASSETS_DIR/distro-fedora-atomic.sh" "$root/usr/local/lib/goforlinux/distro-fedora-atomic.sh"
    install -m 0755 "$ASSETS_DIR/gfl-togo-init.sh" "$root/usr/local/lib/goforlinux/gfl-togo-init.sh"
    install -m 0755 "$ASSETS_DIR/gfl-doctor.sh" "$root/usr/local/bin/gfl-doctor"
    install -m 0755 "$ASSETS_DIR/gfl-ntfs-steam-helper.sh" "$root/usr/local/bin/gfl-ntfs-steam-helper"
    install -m 0644 "$ASSETS_DIR/gfl-togo-early.service" "$root/etc/systemd/system/gfl-togo-early.service"
    install -m 0644 "$ASSETS_DIR/gfl-firstboot.service" "$root/etc/systemd/system/gfl-firstboot.service"

    mkdir -p "$root/etc/systemd/system/sysinit.target.wants" \
             "$root/etc/systemd/system/multi-user.target.wants"
    ln -sfn /etc/systemd/system/gfl-togo-early.service \
        "$root/etc/systemd/system/multi-user.target.wants/gfl-togo-early.service"

    # Iron Law 1: Flash wear protection (Btrfs zstd:1 + noatime + ssd, pure-RAM zram, journald cap)
    cat > "$root/etc/fstab" << 'EOF'
LABEL=GFLROOT    /          btrfs  defaults,compress=zstd:1,noatime,ssd  0 0
LABEL=GFLTOGOEFI /boot/efi  vfat   umask=0077,shortname=winnt            0 2
EOF
    install -d -m 0755 "$root/etc/systemd/journald.conf.d"
    cat > "$root/etc/systemd/journald.conf.d/90-gfl-togo.conf" << 'EOF'
[Journal]
SystemMaxUse=64M
RuntimeMaxUse=32M
EOF
    cat > "$root/etc/systemd/zram-generator.conf" << 'EOF'
[zram0]
zram-size = min(ram / 2, 8192)
compression-algorithm = zstd
EOF

    # Iron Law 4: Universal hardware roaming & host internal disk isolation
    rm -f "$root/etc/X11/xorg.conf" "$root/etc/machine-id"
    touch "$root/etc/machine-id"
    install -d -m 0755 "$root/etc/dracut.conf.d" "$root/etc/initramfs-tools/conf.d" \
                       "$root/etc/udev/rules.d" "$root/etc/systemd/sleep.conf.d"
    printf 'hostonly="no"\nadd_drivers+=" btrfs uas usb_storage nvme xhci_pci "\n' \
        > "$root/etc/dracut.conf.d/90-gfl-togo-universal.conf"
    printf 'MODULES=most\n' \
        > "$root/etc/initramfs-tools/conf.d/90-gfl-togo-universal.conf"
    cat > "$root/etc/udev/rules.d/90-gfl-togo-protect-host-disks.rules" << 'EOF'
# Prevent automatic mounting of the host PC's internal Windows/BitLocker NVMe & SATA drives.
SUBSYSTEM=="block", ENV{ID_BUS}!="usb", KERNEL=="nvme*|sd*|vd*|mmcblk*", ENV{UDISKS_AUTO}="0"
EOF
    cat > "$root/etc/systemd/sleep.conf.d/90-gfl-togo.conf" << 'EOF'
[Sleep]
AllowHibernation=no
AllowHybridSleep=no
AllowSuspendThenHibernate=no
EOF
}

if [ "$FAMILY" = "ubuntu" ]; then
    echo "[gfl-togo] Bootstrapping official Ubuntu 26.04 (resolute) portable desktop..."
    debootstrap --arch=amd64 resolute "$WORK_MNT" https://archive.ubuntu.com/ubuntu
    mount --bind /dev "$WORK_MNT/dev"
    mount --bind /proc "$WORK_MNT/proc"
    mount --bind /sys "$WORK_MNT/sys"
    install_gfl_togo_hooks "$WORK_MNT"
    chroot "$WORK_MNT" /usr/bin/env DEBIAN_FRONTEND=noninteractive bash -euo pipefail -c '
        apt-get update
        apt-get install -y --no-install-recommends \
            ubuntu-desktop-minimal linux-generic linux-firmware \
            btrfs-progs systemd-zram-generator flatpak network-manager \
            shim-signed grub-efi-amd64-signed grub-efi-amd64-bin
        update-initramfs -u -k all
        # Iron Law 2: Removable fallback EFI path ONLY (--removable --no-nvram)
        grub-install --target=x86_64-efi --efi-directory=/boot/efi --removable --no-nvram
        cp -f /usr/lib/shim/shimx64.efi.signed /boot/efi/EFI/BOOT/BOOTX64.EFI
        cp -f /usr/lib/grub/x86_64-efi-signed/grubx64.efi.signed /boot/efi/EFI/BOOT/grubx64.efi
        update-grub
        apt-get clean
    '
elif [ "$FAMILY" = "fedora" ]; then
    echo "[gfl-togo] Bootstrapping official Fedora KDE 45 portable desktop..."
    dnf --installroot="$WORK_MNT" --releasever=45 --use-host-config -y groupinstall "KDE Plasma Workspaces"
    dnf --installroot="$WORK_MNT" --releasever=45 --use-host-config -y install \
        kernel linux-firmware btrfs-progs zram-generator-defaults flatpak NetworkManager \
        shim-x64 grub2-efi-x64 grub2-efi-x64-modules
    install_gfl_togo_hooks "$WORK_MNT"
    mount --bind /dev "$WORK_MNT/dev"
    mount --bind /proc "$WORK_MNT/proc"
    mount --bind /sys "$WORK_MNT/sys"
    # shellcheck disable=SC2016 # variables expand inside target chroot shell
    chroot "$WORK_MNT" bash -euo pipefail -c '
        KVER=$(ls /lib/modules | sort -V | tail -n 1)
        dracut --force --no-hostonly "/boot/initramfs-${KVER}.img" "$KVER"
        mkdir -p /boot/efi/EFI/BOOT
        cp -f /boot/efi/EFI/fedora/shimx64.efi /boot/efi/EFI/BOOT/BOOTX64.EFI
        cp -f /boot/efi/EFI/fedora/grubx64.efi /boot/efi/EFI/BOOT/grubx64.efi
        grub2-mkconfig -o /boot/efi/EFI/fedora/grub.cfg
        cp -f /boot/efi/EFI/fedora/grub.cfg /boot/efi/EFI/BOOT/grub.cfg
        dnf clean all
    '
elif [ "$FAMILY" = "fedora-atomic" ]; then
    echo "[gfl-togo] Deploying official Bazzite OCI container ($OCI_REF) via bootc..."
    podman run --rm --privileged -v /dev:/dev -v "$RAW_PATH:/output.raw" \
        "$OCI_REF" bootc install to-disk --filesystem btrfs --generic-image --via-loopback /output.raw
    install_gfl_togo_hooks "$WORK_MNT"
fi

sync
umount -R "$WORK_MNT/boot/efi" 2>/dev/null || true
umount -R "$WORK_MNT"
losetup -d "$LOOP_DEV"
LOOP_DEV=""

echo "[gfl-togo] Compressing $RAW_PATH -> $ZST_PATH (Zstandard level 15, multi-threaded)..."
zstd -T0 -15 --rm -f "$RAW_PATH" -o "$ZST_PATH"

(
    cd "$OUT_DIR"
    sha256sum "$(basename "$ZST_PATH")" >> SHA256SUMS
)
echo "[gfl-togo] Ready: $ZST_PATH"
