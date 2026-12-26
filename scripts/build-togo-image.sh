#!/usr/bin/env bash
# GoForLinux Reproducible `.raw.zst` Linux To Go Golden Portable SSD Image Builder
#
# Builds a hardware-agnostic, UEFI Secure Boot-compatible GPT disk image:
#   - FAT32 EFI System Partition (`GFLTOGOEFI`):
#       Standard removable fallback path `/EFI/BOOT/BOOTX64.EFI` (Microsoft-signed shim) +
#       signed `grubx64.efi` (no host motherboard NVRAM modifications).
#   - Btrfs root filesystem (`GFLROOT`, mounted with `compress=zstd:1,noatime,ssd`):
#       Pre-installed upstream Ubuntu 26.04 LTS / Fedora KDE 45 / Bazzite Atomic desktop with:
#         * Static pure-Rust `gfl-agent` binary + `gfl-togo-early.service` + `gfl-firstboot.service`
#           (first-boot online rootfs expansion + `GFLSEED` account/Wi-Fi/SSH import +
#            `GFLCACHE` local USB 3.2 app sideloading + verified `GFLSEED` wipe & P3 removal)
#         * Flash wear tuning: RAM-backed `zram`, disk swap disabled, `journald` 64M cap
#         * Cross-PC roaming: universal initramfs (`hostonly="no"` / `MODULES=most`),
#           no static `/etc/X11/xorg.conf`, internal non-USB disks `UDISKS_AUTO=0`, hibernation off.
#
# Usage (requires Linux root/loopback in GitHub Actions `ubuntu-latest` or local Linux builder):
#   sudo ./scripts/build-togo-image.sh --distro ubuntu-26.04-lts-desktop --out ./dist-togo [--agent-bin PATH] [--split-for-github-release]

set -euo pipefail

DISTRO_ID=""
OUT_DIR="./dist-togo"
RAW_SIZE_GIB="22"
SPLIT_FOR_GITHUB_RELEASE="0"
AGENT_BIN=""
# 1900 MiB (1,992,294,400 bytes) stays safely below GitHub Releases' 2.00 GiB (2,147,483,648 bytes) single-asset limit.
MAX_GH_RELEASE_ASSET_BYTES=1992294400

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
            RAW_SIZE_GIB="${2:-22}"
            shift 2
            ;;
        --agent-bin)
            AGENT_BIN="${2:-}"
            shift 2
            ;;
        --split-for-github-release)
            SPLIT_FOR_GITHUB_RELEASE="1"
            shift
            ;;
        *)
            echo "Unknown argument: $1" >&2
            echo "Usage: $0 --distro <ubuntu-26.04-lts-desktop|fedora-kde-45|bazzite-kde|bazzite-nvidia> [--out DIR] [--agent-bin PATH] [--split-for-github-release]" >&2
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
CATALOG_JSON="$REPO_ROOT/catalog/catalog.v1.json"
if [ -z "$AGENT_BIN" ]; then
    AGENT_BIN="$REPO_ROOT/target/x86_64-unknown-linux-musl/release-agent/gfl-agent"
fi
if [ ! -x "$AGENT_BIN" ] || [ ! -s "$AGENT_BIN" ]; then
    echo "error: static gfl-agent binary not found at '$AGENT_BIN'." >&2
    echo "Build it first as an unprivileged user (never run cargo as root):" >&2
    echo "  cargo build --locked -p gfl-agent --profile release-agent --target x86_64-unknown-linux-musl" >&2
    exit 1
fi

mkdir -p "$OUT_DIR"
OUT_DIR_ABS="$(cd "$OUT_DIR" && pwd)"

# Single source of truth (Article IV): derive OUT_NAME and FAMILY dynamically from catalog/catalog.v1.json.
META_LINE="$(python3 - "$CATALOG_JSON" "$DISTRO_ID" <<'PY'
import json, sys
cat = json.load(open(sys.argv[1], encoding="utf-8"))
did = sys.argv[2]
d = next((x for x in cat.get("distros", []) if x.get("id") == did), None)
if not d or not d.get("togo"):
    sys.exit(f"unsupported --distro '{did}' (not found with togo spec in catalog)")
zst = d["togo"]["filename"]
raw = zst[:-4] if zst.endswith(".zst") else zst
fam = "fedora-atomic" if d.get("adapter") == "fedora-atomic-v1" else d.get("family", "")
print(f"{raw}\t{fam}")
PY
)"
IFS=$'\t' read -r OUT_NAME FAMILY <<< "$META_LINE"
OCI_REF=""
case "$DISTRO_ID" in
    bazzite-kde)
        OCI_REF="ghcr.io/ublue-os/bazzite:stable"
        ;;
    bazzite-nvidia)
        OCI_REF="ghcr.io/ublue-os/bazzite-nvidia-open:stable"
        ;;
esac

RAW_PATH="$OUT_DIR_ABS/$OUT_NAME"
ZST_PATH="${RAW_PATH}.zst"
WORK_MNT="$(mktemp -d /tmp/gfl-togo-mnt.XXXXXX)"
ESP_MNT="$(mktemp -d /tmp/gfl-togo-esp.XXXXXX)"
LOOP_DEV=""

cleanup() {
    set +e
    rm -f "$WORK_MNT/usr/sbin/policy-rc.d" 2>/dev/null || true
    if mountpoint -q "$ESP_MNT" 2>/dev/null; then
        umount -R "$ESP_MNT" 2>/dev/null || true
    fi
    for sub in dev/pts dev proc sys run boot/efi; do
        if mountpoint -q "$WORK_MNT/$sub" 2>/dev/null; then
            umount -R "$WORK_MNT/$sub" 2>/dev/null || true
        fi
    done
    if mountpoint -q "$WORK_MNT" 2>/dev/null; then
        umount -R "$WORK_MNT" 2>/dev/null || true
    fi
    if [ -n "$LOOP_DEV" ]; then
        losetup -d "$LOOP_DEV" 2>/dev/null || true
    fi
    rmdir "$ESP_MNT" "$WORK_MNT" 2>/dev/null || true
}
trap cleanup EXIT

install_gfl_togo_hooks() {
    local etc_root=$1
    local bin_dir=$2
    local runtime_bin_path=$3
    local share_dir=$4
    local write_fstab=${5:-1}

    install -d -m 0755 \
        "$bin_dir" \
        "$share_dir" \
        "$etc_root/etc/systemd/system"
    install -m 0755 "$AGENT_BIN" "$bin_dir/gfl-agent"
    printf '#!/bin/sh\nexec %s doctor "$@"\n' "$runtime_bin_path" > "$bin_dir/gfl-doctor"
    printf '#!/bin/sh\nexec %s ntfs-steam "$@"\n' "$runtime_bin_path" > "$bin_dir/gfl-ntfs-steam-helper"
    printf '#!/bin/sh\nexec %s setup-nvidia-mok "$@"\n' "$runtime_bin_path" > "$bin_dir/gfl-setup-nvidia-mok"
    chmod 0755 "$bin_dir/gfl-doctor" "$bin_dir/gfl-ntfs-steam-helper" "$bin_dir/gfl-setup-nvidia-mok"
    install -m 0644 "$ASSETS_DIR/flathub.flatpakrepo" "$share_dir/flathub.flatpakrepo"

    sed "s|/usr/local/bin/gfl-agent|${runtime_bin_path}|g" \
        "$ASSETS_DIR/gfl-togo-early.service" \
        > "$etc_root/etc/systemd/system/gfl-togo-early.service"
    sed "s|/usr/local/bin/gfl-agent|${runtime_bin_path}|g" \
        "$ASSETS_DIR/gfl-firstboot.service" \
        > "$etc_root/etc/systemd/system/gfl-firstboot.service"
    chmod 0644 \
        "$etc_root/etc/systemd/system/gfl-togo-early.service" \
        "$etc_root/etc/systemd/system/gfl-firstboot.service"

    mkdir -p "$etc_root/etc/systemd/system/sysinit.target.wants" \
             "$etc_root/etc/systemd/system/multi-user.target.wants"
    ln -sfn /etc/systemd/system/gfl-togo-early.service \
        "$etc_root/etc/systemd/system/sysinit.target.wants/gfl-togo-early.service"
    ln -sfn /etc/systemd/system/gfl-togo-early.service \
        "$etc_root/etc/systemd/system/multi-user.target.wants/gfl-togo-early.service"

    if [ "$write_fstab" = "1" ]; then
        cat > "$etc_root/etc/fstab" << 'EOF'
LABEL=GFLROOT    /          btrfs  defaults,compress=zstd:1,noatime,ssd  0 0
LABEL=GFLTOGOEFI /boot/efi  vfat   umask=0077,shortname=winnt            0 2
EOF
    fi

    install -d -m 0755 "$etc_root/etc/systemd/journald.conf.d"
    cat > "$etc_root/etc/systemd/journald.conf.d/90-gfl-togo.conf" << 'EOF'
[Journal]
SystemMaxUse=64M
RuntimeMaxUse=32M
SystemMaxFileSize=16M
EOF
    cat > "$etc_root/etc/systemd/zram-generator.conf" << 'EOF'
[zram0]
zram-size = min(ram / 2, 8192)
compression-algorithm = zstd
swap-priority = 100
EOF

    rm -f "$etc_root/etc/X11/xorg.conf" "$etc_root/etc/machine-id" "$etc_root/etc/ssh/ssh_host_"*
    printf 'uninitialized\n' > "$etc_root/etc/machine-id"
    chmod 0444 "$etc_root/etc/machine-id"
    ln -sfn /dev/null "$etc_root/etc/systemd/system/systemd-firstboot.service"
    install -d -m 0755 "$etc_root/etc/systemd/system-preset"
    cat > "$etc_root/etc/systemd/system-preset/00-goforlinux-togo.preset" << 'EOF'
enable gfl-togo-early.service
disable systemd-firstboot.service
disable plasma-setup.service
EOF
    install -d -m 0755 "$etc_root/etc/dracut.conf.d" \
                       "$etc_root/etc/udev/rules.d" "$etc_root/etc/systemd/sleep.conf.d"
    printf 'hostonly="no"\nadd_drivers+=" btrfs uas usb_storage nvme vmd thunderbolt xhci_pci ehci_pci "\n' \
        > "$etc_root/etc/dracut.conf.d/90-gfl-togo-universal.conf"
    cat > "$etc_root/etc/udev/rules.d/90-gfl-togo-protect-host-disks.rules" << 'EOF'
# Leave internal non-USB host PC drives unmounted by default when roaming across machines.
SUBSYSTEM=="block", ENV{ID_BUS}!="usb", KERNEL=="nvme*|sd*|vd*|mmcblk*", ENV{UDISKS_AUTO}="0"
EOF
    cat > "$etc_root/etc/systemd/sleep.conf.d/90-gfl-togo.conf" << 'EOF'
[Sleep]
AllowHibernation=no
AllowHybridSleep=no
AllowSuspendThenHibernate=no
EOF
}

prepare_two_partition_gpt() {
    echo "[gfl-togo] Allocating ${RAW_SIZE_GIB} GiB sparse 2-partition GPT image at $RAW_PATH..."
    rm -f "$RAW_PATH"
    truncate -s "${RAW_SIZE_GIB}G" "$RAW_PATH"
    sgdisk --clear \
        --new=1:2048:+512M --typecode=1:EF00 --change-name=1:GFLTOGOEFI \
        --new=2:0:-2048    --typecode=2:8304 --change-name=2:GFLROOT \
        "$RAW_PATH"

    LOOP_DEV="$(losetup --find --partscan --show "$RAW_PATH")"
    ESP_PART="${LOOP_DEV}p1"
    ROOT_PART="${LOOP_DEV}p2"

    mkfs.vfat -F 32 -n GFLTOGOEFI "$ESP_PART"
    mkfs.btrfs -f -L GFLROOT "$ROOT_PART"

    mount -o compress=zstd:1,noatime,ssd "$ROOT_PART" "$WORK_MNT"
    mkdir -p "$WORK_MNT/boot/efi"
    mount "$ESP_PART" "$WORK_MNT/boot/efi"
}

if [ "$FAMILY" = "ubuntu" ]; then
    prepare_two_partition_gpt
    echo "[gfl-togo] Bootstrapping official Ubuntu 26.04 (resolute) portable desktop..."
    DEBOOTSTRAP_SCRIPT="/usr/share/debootstrap/scripts/resolute"
    if [ ! -e "$DEBOOTSTRAP_SCRIPT" ]; then
        DEBOOTSTRAP_SCRIPT="/usr/share/debootstrap/scripts/gutsy"
    fi
    debootstrap --arch=amd64 resolute "$WORK_MNT" https://archive.ubuntu.com/ubuntu "$DEBOOTSTRAP_SCRIPT"

    mkdir -p "$WORK_MNT/etc/apt/sources.list.d" "$WORK_MNT/usr/sbin" "$WORK_MNT/dev/pts"
    rm -f "$WORK_MNT/etc/resolv.conf" "$WORK_MNT/etc/apt/sources.list"
    cp -Lf /etc/resolv.conf "$WORK_MNT/etc/resolv.conf"
    cat > "$WORK_MNT/etc/apt/sources.list.d/ubuntu.sources" << 'EOF'
Types: deb
URIs: https://archive.ubuntu.com/ubuntu
Suites: resolute resolute-updates resolute-backports
Components: main restricted universe multiverse
Signed-By: /usr/share/keyrings/ubuntu-archive-keyring.gpg

Types: deb
URIs: https://security.ubuntu.com/ubuntu
Suites: resolute-security
Components: main restricted universe multiverse
Signed-By: /usr/share/keyrings/ubuntu-archive-keyring.gpg
EOF
    printf '#!/bin/sh\nexit 101\n' > "$WORK_MNT/usr/sbin/policy-rc.d"
    chmod 0755 "$WORK_MNT/usr/sbin/policy-rc.d"

    mount --bind /dev "$WORK_MNT/dev"
    mount -t devpts devpts "$WORK_MNT/dev/pts"
    mount --bind /proc "$WORK_MNT/proc"
    mount --bind /sys "$WORK_MNT/sys"
    install_gfl_togo_hooks "$WORK_MNT" "$WORK_MNT/usr/local/bin" "/usr/local/bin/gfl-agent" "$WORK_MNT/usr/local/lib/goforlinux" 1

    # shellcheck disable=SC2016 # GRUB config variables ($root, $prefix, $kver) expand inside target chroot/grub.cfg
    chroot "$WORK_MNT" /usr/bin/env DEBIAN_FRONTEND=noninteractive bash -euo pipefail -c '
        printf "grub-efi-amd64 grub2/update_nvram boolean false\n" | debconf-set-selections || true
        apt-get update
        apt-get install -y --no-install-recommends \
            -o Dpkg::Options::="--force-confdef" \
            -o Dpkg::Options::="--force-confold" \
            ubuntu-desktop-minimal linux-generic linux-firmware locales \
            language-pack-zh-hans language-pack-ja language-pack-ko \
            language-pack-gnome-zh-hans language-pack-gnome-ja language-pack-gnome-ko \
            curl ca-certificates sudo openssh-client openssh-server gnupg systemd-resolved \
            dracut zstd binutils console-setup kbd cpio \
            btrfs-progs systemd-zram-generator flatpak network-manager \
            shim-signed grub-efi-amd64 grub-efi-amd64-signed grub-efi-amd64-bin \
            grub2-common efibootmgr dosfstools \
            fonts-ubuntu fonts-noto-core fonts-noto-cjk fonts-noto-color-emoji \
            ibus ptyxis xdg-desktop-portal-gnome xdg-utils \
            yaru-theme-gnome-shell yaru-theme-gtk yaru-theme-icon \
            policykit-desktop-privileges
        for loc in en_US.UTF-8 zh_CN.UTF-8 ja_JP.UTF-8 ko_KR.UTF-8; do
            locale-gen "$loc" || true
        done
        systemctl set-default graphical.target >/dev/null 2>&1 || true
        systemctl disable ssh.service ssh.socket sshd.service sshd.socket >/dev/null 2>&1 || true

        for kver in $(find /lib/modules/ -mindepth 1 -maxdepth 1 -type d -printf "%f\n" | sort -V); do
            dracut --force --no-hostonly "/boot/initrd.img-${kver}" "$kver"
        done

        mkdir -p /etc/default
        if [ -f /etc/default/grub ]; then
            sed -i "/^GRUB_DISABLE_OS_PROBER=/d" /etc/default/grub
        fi
        printf "\nGRUB_DISABLE_OS_PROBER=true\n" >> /etc/default/grub

        grub-install --target=x86_64-efi --efi-directory=/boot/efi --removable --no-nvram
        mkdir -p /boot/efi/EFI/BOOT /boot/efi/EFI/ubuntu

        SHIM_SRC=""
        for cand in \
            /usr/lib/shim/shimx64.efi.dualsigned \
            /usr/lib/shim/shimx64.efi.signed.latest \
            /usr/lib/shim/shimx64.efi.signed; do
            if [ -s "$cand" ]; then
                SHIM_SRC="$cand"
                break
            fi
        done
        GRUB_SRC=""
        for cand in \
            /usr/lib/grub/x86_64-efi-signed/grubx64.efi.signed \
            /usr/lib/grub/x86_64-efi-signed/gcdx64.efi.signed; do
            if [ -s "$cand" ]; then
                GRUB_SRC="$cand"
                break
            fi
        done
        if [ -z "$SHIM_SRC" ] || [ -z "$GRUB_SRC" ]; then
            echo "error: missing Ubuntu signed shim ($SHIM_SRC) or signed GRUB ($GRUB_SRC)" >&2
            exit 1
        fi
        cp -f "$SHIM_SRC" /boot/efi/EFI/BOOT/BOOTX64.EFI
        cp -f "$GRUB_SRC" /boot/efi/EFI/BOOT/grubx64.efi
        cp -f "$GRUB_SRC" /boot/efi/EFI/ubuntu/grubx64.efi
        for mok in /usr/lib/shim/mmx64.efi.signed /usr/lib/shim/mmx64.efi; do
            if [ -s "$mok" ]; then
                cp -f "$mok" /boot/efi/EFI/BOOT/mmx64.efi
                cp -f "$mok" /boot/efi/EFI/ubuntu/mmx64.efi
                break
            fi
        done

        update-grub
        cat > /boot/efi/EFI/ubuntu/grub.cfg << "EOCFG"
search.fs_label GFLROOT root
set prefix=($root)"/boot/grub"
configfile $prefix/grub.cfg
EOCFG
        cp -f /boot/efi/EFI/ubuntu/grub.cfg /boot/efi/EFI/BOOT/grub.cfg
        apt-get clean
        if [ -f /usr/lib/systemd/system/systemd-resolved.service ]; then
            ln -sfn ../run/systemd/resolve/stub-resolv.conf /etc/resolv.conf
        fi
        rm -rf /var/lib/apt/lists/* /etc/ssh/ssh_host_* /etc/machine-id
        printf "uninitialized\n" > /etc/machine-id
        chmod 0444 /etc/machine-id
        ln -sfn /dev/null /etc/systemd/system/systemd-firstboot.service
    '
    rm -f "$WORK_MNT/usr/sbin/policy-rc.d"

elif [ "$FAMILY" = "fedora" ]; then
    prepare_two_partition_gpt
    echo "[gfl-togo] Bootstrapping official Fedora KDE 45 portable desktop via official Fedora 45 container..."
    podman run --rm --privileged \
        -v /dev:/dev \
        -v "$WORK_MNT:/target" \
        registry.fedoraproject.org/fedora:45 \
        bash -euo pipefail -c '
            mkdir -p /target/dev /target/dev/pts /target/proc /target/sys /target/run
            mount --bind /dev /target/dev
            mount -t devpts devpts /target/dev/pts
            mount -t proc proc /target/proc
            mount -t sysfs sysfs /target/sys
            trap "umount -R /target/dev/pts /target/dev /target/proc /target/sys 2>/dev/null || true" EXIT

            dnf --installroot=/target --releasever=45 --use-host-config \
                --setopt=install_weak_deps=False --setopt=keepcache=False -y \
                install \
                @kde-desktop @base-graphical @core @fonts @input-methods \
                @multimedia @hardware-support @networkmanager-submodules @standard \
                kernel linux-firmware dracut btrfs-progs zram-generator-defaults \
                flatpak NetworkManager openssh-server sudo shadow-utils util-linux findutils procps-ng \
                systemd systemd-pam systemd-udev shim-x64 grub2-efi-x64 grub2-efi-x64-modules \
                grub2-tools grub2-tools-minimal grub2-common efibootmgr dosfstools \
                glibc-langpack-en glibc-langpack-zh glibc-langpack-ja glibc-langpack-ko
            dnf --installroot=/target --use-host-config clean all
            rm -rf /target/var/cache/libdnf5/* /target/var/cache/dnf/*
        '
    podman image prune -af >/dev/null 2>&1 || true

    install_gfl_togo_hooks "$WORK_MNT" "$WORK_MNT/usr/local/bin" "/usr/local/bin/gfl-agent" "$WORK_MNT/usr/local/lib/goforlinux" 1
    # `systemd-resolved` creates `/etc/resolv.conf -> ../run/systemd/resolve/stub-resolv.conf`
    # (a dangling symlink while offline); unlink first before copying build-time DNS config.
    rm -f "$WORK_MNT/etc/resolv.conf"
    cp -Lf /etc/resolv.conf "$WORK_MNT/etc/resolv.conf"
    mkdir -p "$WORK_MNT/dev/pts" "$WORK_MNT/run"
    mount --bind /dev "$WORK_MNT/dev"
    mount -t devpts devpts "$WORK_MNT/dev/pts"
    mount --bind /proc "$WORK_MNT/proc"
    mount --bind /sys "$WORK_MNT/sys"

    # Disable container-fragile BLS machine-id entry indirection so `/boot/grub2/grub.cfg` carries
    # self-contained `menuentry` blocks while `/boot/efi/EFI/{fedora,BOOT}/grub.cfg` forward by label.
    # shellcheck disable=SC2016 # variables expand inside target chroot shell and target grub.cfg
    chroot "$WORK_MNT" bash -euo pipefail -c '
        systemd-hwdb update >/dev/null 2>&1 || true
        systemctl set-default graphical.target >/dev/null 2>&1 || true
        systemctl disable ssh.service ssh.socket sshd.service sshd.socket >/dev/null 2>&1 || true
        if [ -f /usr/lib/systemd/system/plasmalogin.service ]; then
            systemctl enable -f plasmalogin.service >/dev/null 2>&1 || true
        elif [ -f /usr/lib/systemd/system/sddm.service ]; then
            systemctl enable -f sddm.service >/dev/null 2>&1 || true
        fi
        # gfl-togo-early.service provisions user/locale/keyboard before login; suppress duplicate wizards.
        ln -sfn /dev/null /etc/systemd/system/plasma-setup.service
        ln -sfn /dev/null /etc/systemd/system/systemd-firstboot.service

        KVER=$( { find /lib/modules/ -mindepth 1 -maxdepth 1 -type d -printf "%f\n" 2>/dev/null || true; } | sort -V | tail -n 1 )
        if [ -z "$KVER" ]; then
            echo "error: no installed kernel modules directory found under /lib/modules/" >&2
            exit 1
        fi
        if [ -f "/lib/modules/${KVER}/vmlinuz" ] && [ ! -f "/boot/vmlinuz-${KVER}" ]; then
            cp -f "/lib/modules/${KVER}/vmlinuz" "/boot/vmlinuz-${KVER}"
        fi
        dracut --force --no-hostonly "/boot/initramfs-${KVER}.img" "$KVER"
        mkdir -p /etc/default /boot/grub2 /boot/efi/EFI/BOOT /boot/efi/EFI/fedora
        cat > /etc/default/grub << "EOGRUB"
GRUB_TIMEOUT=3
GRUB_DISTRIBUTOR="Fedora"
GRUB_DEFAULT=saved
GRUB_DISABLE_SUBMENU=true
GRUB_TERMINAL_OUTPUT="console"
GRUB_CMDLINE_LINUX="rhgb quiet rootflags=compress=zstd:1,noatime,ssd"
GRUB_DISABLE_RECOVERY="true"
GRUB_DISABLE_OS_PROBER="true"
GRUB_ENABLE_BLSCFG=false
EOGRUB
        grub2-mkconfig -o /boot/grub2/grub.cfg

        SHIM_BIN=$( { find /boot/efi/EFI/fedora /usr/lib/efi -type f -iname "shimx64*.efi" 2>/dev/null || true; } | head -n 1 )
        GRUB_BIN=$( { find /boot/efi/EFI/fedora /usr/lib/efi -type f -iname "grubx64*.efi" 2>/dev/null || true; } | head -n 1 )
        MOK_BIN=$( { find /boot/efi/EFI/fedora /usr/lib/efi -type f -iname "mmx64*.efi" 2>/dev/null || true; } | head -n 1 )
        if [ -z "$SHIM_BIN" ] || [ -z "$GRUB_BIN" ]; then
            echo "error: failed to locate Fedora shimx64.efi ($SHIM_BIN) or grubx64.efi ($GRUB_BIN)" >&2
            exit 1
        fi
        cp -f "$SHIM_BIN" /boot/efi/EFI/BOOT/BOOTX64.EFI
        if [ "$SHIM_BIN" != "/boot/efi/EFI/fedora/shimx64.efi" ]; then
            cp -f "$SHIM_BIN" /boot/efi/EFI/fedora/shimx64.efi
        fi
        cp -f "$GRUB_BIN" /boot/efi/EFI/BOOT/grubx64.efi
        if [ "$GRUB_BIN" != "/boot/efi/EFI/fedora/grubx64.efi" ]; then
            cp -f "$GRUB_BIN" /boot/efi/EFI/fedora/grubx64.efi
        fi
        if [ -n "$MOK_BIN" ]; then
            cp -f "$MOK_BIN" /boot/efi/EFI/BOOT/mmx64.efi
            if [ "$MOK_BIN" != "/boot/efi/EFI/fedora/mmx64.efi" ]; then
                cp -f "$MOK_BIN" /boot/efi/EFI/fedora/mmx64.efi
            fi
        fi

        cat > /boot/efi/EFI/fedora/grub.cfg << "EOFWD"
search --no-floppy --label --set=dev GFLROOT
set prefix=($dev)/boot/grub2
export prefix
configfile $prefix/grub.cfg
EOFWD
        cp -f /boot/efi/EFI/fedora/grub.cfg /boot/efi/EFI/BOOT/grub.cfg
        if [ -f /usr/lib/systemd/system/systemd-resolved.service ]; then
            ln -sfn ../run/systemd/resolve/stub-resolv.conf /etc/resolv.conf
        fi
        rm -f /etc/ssh/ssh_host_* /etc/machine-id
        printf "uninitialized\n" > /etc/machine-id
        chmod 0444 /etc/machine-id
        ln -sfn /dev/null /etc/systemd/system/systemd-firstboot.service

        # Stamp full SELinux file contexts offline (critical on non-SELinux CI runners like Ubuntu
        # where rpm/dnf skips security.selinux xattrs; without init_exec_t on systemd, PID 1 freezes
        # immediately under SELINUX=enforcing).
        if [ -x /usr/sbin/setfiles ] && [ -f /etc/selinux/targeted/contexts/files/file_contexts ]; then
            /usr/sbin/setfiles -e /proc -e /sys -e /dev -e /run -e /tmp -e /boot/efi \
                /etc/selinux/targeted/contexts/files/file_contexts /
        fi
        python3 - << "EOPY"
import os, sys
try:
    ctx = os.getxattr("/usr/lib/systemd/systemd", "security.selinux").decode("utf-8", "ignore")
except OSError as e:
    sys.exit(f"FATAL: /usr/lib/systemd/systemd missing security.selinux xattr: {e}")
print(f"[gfl-togo] Verified SELinux context on /usr/lib/systemd/systemd: {ctx!r}")
if "init_exec_t" not in ctx:
    sys.exit(f"FATAL: unexpected SELinux context on systemd: {ctx!r}")
if not os.path.isfile("/usr/lib64/security/pam_systemd.so"):
    sys.exit("FATAL: /usr/lib64/security/pam_systemd.so missing (install systemd-pam)!")
EOPY
    '

elif [ "$FAMILY" = "fedora-atomic" ]; then
    echo "[gfl-togo] Building derived bootc OCI image from $OCI_REF with GoForLinux portable SSD hooks..."
    DERIVED_CTX="$(mktemp -d /tmp/gfl-togo-bootc.XXXXXX)"
    DERIVED_TAG="localhost/gfl-togo-${DISTRO_ID}:build"
    # On bootc/OSTree images, `/var/*` is NOT persisted from OCI layers during `bootc install to-disk`;
    # install `gfl-agent` and wrappers directly into `/usr/bin/` and static assets into `/usr/share/goforlinux/`.
    install_gfl_togo_hooks "$DERIVED_CTX/stage" "$DERIVED_CTX/stage/usr/bin" "/usr/bin/gfl-agent" "$DERIVED_CTX/stage/usr/share/goforlinux" 0
    cat > "$DERIVED_CTX/Containerfile" << EOCF
FROM ${OCI_REF}
COPY stage/etc/ /etc/
COPY stage/usr/bin/ /usr/bin/
COPY stage/usr/share/goforlinux/ /usr/share/goforlinux/
RUN rm -f /etc/ssh/ssh_host_* && \
    printf 'uninitialized\n' > /etc/machine-id && \
    chmod 0444 /etc/machine-id && \
    ln -sfn /dev/null /etc/systemd/system/plasma-setup.service && \
    ln -sfn /dev/null /etc/systemd/system/systemd-firstboot.service && \
    bootc container lint --fatal-warnings
EOCF
    podman build -t "$DERIVED_TAG" "$DERIVED_CTX"
    rm -rf "$DERIVED_CTX"

    echo "[gfl-togo] Allocating ${RAW_SIZE_GIB} GiB sparse image and deploying $DERIVED_TAG via bootc..."
    rm -f "$RAW_PATH"
    truncate -s "${RAW_SIZE_GIB}G" "$RAW_PATH"
    podman run --rm --privileged --pid=host \
        --security-opt label=type:unconfined_t \
        -v /dev:/dev \
        -v /var/lib/containers:/var/lib/containers \
        -v "$OUT_DIR_ABS:/output" \
        "$DERIVED_TAG" \
        bootc install to-disk \
            --filesystem btrfs \
            --karg=rootflags=compress=zstd:1,noatime,ssd \
            --generic-image \
            --via-loopback \
            "/output/$OUT_NAME"

    # Reclaim ~14-18 GB of OCI container layers immediately before multi-GB zstd compression!
    podman image prune -af >/dev/null 2>&1 || true

    LOOP_DEV="$(losetup --find --partscan --show "$RAW_PATH")"
    udevadm settle 2>/dev/null || sleep 1

    ESP_PART=""
    ROOT_PART=""
    for part in "${LOOP_DEV}"p*; do
        [ -b "$part" ] || continue
        fstype="$(blkid -s TYPE -o value "$part" 2>/dev/null || true)"
        case "$fstype" in
            vfat)  ESP_PART="$part" ;;
            btrfs) ROOT_PART="$part" ;;
        esac
    done
    if [ -z "$ESP_PART" ] || [ -z "$ROOT_PART" ]; then
        echo "error: failed to locate vfat ESP and btrfs root partitions in bootc image" >&2
        exit 1
    fi

    btrfs filesystem label "$ROOT_PART" GFLROOT || true
    dosfslabel "$ESP_PART" GFLTOGOEFI >/dev/null 2>&1 || true

    mount -o compress=zstd:1,noatime,ssd "$ROOT_PART" "$WORK_MNT"
    mount "$ESP_PART" "$ESP_MNT"

    mkdir -p "$ESP_MNT/EFI/BOOT"
    FALLBACK_SHIM="$( { find "$ESP_MNT/EFI" -maxdepth 2 -iname 'shimx64*.efi' 2>/dev/null || true; } | head -n 1 )"
    FALLBACK_GRUB="$( { find "$ESP_MNT/EFI" -maxdepth 2 -iname 'grubx64*.efi' 2>/dev/null || true; } | head -n 1 )"
    FALLBACK_MOK="$( { find "$ESP_MNT/EFI" -maxdepth 2 -iname 'mmx64*.efi' 2>/dev/null || true; } | head -n 1 )"
    FALLBACK_CFG="$( { find "$ESP_MNT/EFI" -maxdepth 2 -iname 'grub.cfg' ! -path "$ESP_MNT/EFI/BOOT/*" 2>/dev/null || true; } | head -n 1 )"
    FALLBACK_BOOTUUID="$( { find "$ESP_MNT/EFI" -maxdepth 2 -iname 'bootuuid.cfg' ! -path "$ESP_MNT/EFI/BOOT/*" 2>/dev/null || true; } | head -n 1 )"
    if [ ! -s "$ESP_MNT/EFI/BOOT/BOOTX64.EFI" ] && [ -n "$FALLBACK_SHIM" ]; then
        cp -f "$FALLBACK_SHIM" "$ESP_MNT/EFI/BOOT/BOOTX64.EFI"
    fi
    if [ ! -s "$ESP_MNT/EFI/BOOT/grubx64.efi" ] && [ -n "$FALLBACK_GRUB" ]; then
        cp -f "$FALLBACK_GRUB" "$ESP_MNT/EFI/BOOT/grubx64.efi"
    fi
    if [ ! -s "$ESP_MNT/EFI/BOOT/mmx64.efi" ] && [ -n "$FALLBACK_MOK" ]; then
        cp -f "$FALLBACK_MOK" "$ESP_MNT/EFI/BOOT/mmx64.efi"
    fi
    if [ ! -s "$ESP_MNT/EFI/BOOT/grub.cfg" ] && [ -n "$FALLBACK_CFG" ]; then
        cp -f "$FALLBACK_CFG" "$ESP_MNT/EFI/BOOT/grub.cfg"
    fi
    if [ ! -s "$ESP_MNT/EFI/BOOT/bootuuid.cfg" ] && [ -n "$FALLBACK_BOOTUUID" ]; then
        cp -f "$FALLBACK_BOOTUUID" "$ESP_MNT/EFI/BOOT/bootuuid.cfg"
    fi
    UBLUE_DER=""
    for cand in "$WORK_MNT"/ostree/deploy/*/deploy/*.0/etc/pki/akmods/certs/akmods-ublue.der; do
        if [ -s "$cand" ]; then
            UBLUE_DER="$cand"
            break
        fi
    done
    if [ -z "$UBLUE_DER" ]; then
        UBLUE_DER="$( { find "$WORK_MNT/ostree/deploy" -maxdepth 10 -path '*/etc/pki/akmods/certs/akmods-ublue.der' -type f 2>/dev/null || true; } | head -n 1 )"
    fi
    if [ -n "$UBLUE_DER" ] && [ -s "$UBLUE_DER" ]; then
        cp -f "$UBLUE_DER" "$ESP_MNT/EFI/BOOT/ublue-secureboot.der"
    fi
    if [ ! -s "$ESP_MNT/EFI/BOOT/BOOTX64.EFI" ] || [ ! -s "$ESP_MNT/EFI/BOOT/grub.cfg" ]; then
        echo "error: built bootc image is missing /EFI/BOOT/BOOTX64.EFI or /EFI/BOOT/grub.cfg on ESP" >&2
        exit 1
    fi
    umount -R "$ESP_MNT"
fi

if [ -d "$WORK_MNT/boot/efi" ] && mountpoint -q "$WORK_MNT/boot/efi"; then
    if [ ! -s "$WORK_MNT/boot/efi/EFI/BOOT/BOOTX64.EFI" ] || [ ! -s "$WORK_MNT/boot/efi/EFI/BOOT/grub.cfg" ]; then
        echo "error: built image is missing /EFI/BOOT/BOOTX64.EFI or /EFI/BOOT/grub.cfg on ESP" >&2
        exit 1
    fi
fi

sync
for sub in dev/pts dev proc sys run boot/efi; do
    if mountpoint -q "$WORK_MNT/$sub" 2>/dev/null; then
        umount -R "$WORK_MNT/$sub" 2>/dev/null || true
    fi
done
umount -R "$WORK_MNT"
losetup -d "$LOOP_DEV"
LOOP_DEV=""

if [ -f "$REPO_ROOT/scripts/verify-upstream-contracts.py" ] && command -v python3 >/dev/null 2>&1; then
    echo "[gfl-togo] Running mandatory L0 offline contract gate on $RAW_PATH before compression..."
    python3 "$REPO_ROOT/scripts/verify-upstream-contracts.py" togo --image "$RAW_PATH" --distro "$DISTRO_ID"
fi

echo "[gfl-togo] Compressing $RAW_PATH -> $ZST_PATH (Zstandard level 9, multi-threaded)..."
zstd -T0 -9 --rm -f "$RAW_PATH" -o "$ZST_PATH"

(
    cd "$OUT_DIR_ABS"
    ZST_BASE="$(basename "$ZST_PATH")"
    rm -f "${ZST_BASE}".part* "${ZST_BASE}.sha256"
    sha256sum "$ZST_BASE" > "${ZST_BASE}.sha256"

    ZST_BYTES="$(stat -c '%s' "$ZST_BASE")"
    if [ "$SPLIT_FOR_GITHUB_RELEASE" = "1" ] && [ "$ZST_BYTES" -gt "$MAX_GH_RELEASE_ASSET_BYTES" ]; then
        echo "[gfl-togo] Splitting ${ZST_BASE} (${ZST_BYTES} B > ${MAX_GH_RELEASE_ASSET_BYTES} B) into <=1900 MiB GitHub Release parts..."
        split -b 1900M -d -a 2 "$ZST_BASE" "${ZST_BASE}.part"
        sha256sum "${ZST_BASE}".part* >> "${ZST_BASE}.sha256"
        rm -f "$ZST_BASE"
    fi

    touch SHA256SUMS
    grep -vE "  ${ZST_BASE}(\.part[0-9]+)?\$" SHA256SUMS > SHA256SUMS.tmp || true
    cat "${ZST_BASE}.sha256" >> SHA256SUMS.tmp
    sort -k2 SHA256SUMS.tmp > SHA256SUMS
    rm -f SHA256SUMS.tmp
)
echo "[gfl-togo] Ready in $OUT_DIR_ABS"
