#!/usr/bin/env bash
# GoForLinux "Linux To Go" Portable SSD First-Boot Initializer (`gfl-togo-init.sh`).
#
# Invoked by `gfl-togo-early.service` BEFORE `display-manager.service` in < 3 seconds:
#   1. Online root filesystem expansion (`btrfs filesystem resize max /`, `resize2fs`, `systemd-growfs`).
#   2. Iron Law 1 — Flash Wear Protection (64M journal cap, zero disk swap, zram, btrfs zstd:1/noatime/ssd).
#   3. Iron Law 4 — Cross-Machine Hardware Roaming & Host-Disk Isolation (remove static Xorg GPU
#      locks, universal initramfs config, udev UDISKS_AUTO=0 on internal host disks, disable hibernation).
#   4. Iron Law 3 — Pre-Display-Manager Identity, Locale, UTC RTC, 0600 Wi-Fi, SSH & Receipt Seeding.
#   5. Optional `LABEL=GFLCACHE` (`ro,nosuid,nodev,noexec`) USB 3.2 SSD offline Flatpak & package sideload.
#   6. Cryptographic `GFLSEED` secret wipe (shred/zero + unlink secrets, `/gfl-seeded.done`, unmount,
#      and `blkdiscard` / `dd if=/dev/zero` wipe of the `GFLSEED` block device).
set -euo pipefail

GFL_ROOT_PREFIX=${GFL_ROOT_PREFIX:-}
GFL_LIB_DIR=${GFL_LIB_DIR:-${GFL_ROOT_PREFIX}/usr/local/lib/goforlinux}
GFL_STATE_DIR=${GFL_STATE_DIR:-${GFL_ROOT_PREFIX}/var/lib/goforlinux}
GFL_LOG=${GFL_LOG:-${GFL_ROOT_PREFIX}/var/log/goforlinux.log}
GFL_BY_LABEL_DIR=${GFL_BY_LABEL_DIR:-/dev/disk/by-label}

export GFL_ROOT_PREFIX GFL_LIB_DIR GFL_STATE_DIR GFL_LOG GFL_BY_LABEL_DIR

mkdir -p "$(dirname "$GFL_LOG")" "$GFL_STATE_DIR" "$GFL_LIB_DIR"

togo_log() {
    local msg
    msg="$(date '+%F %T') [gfl-togo-init] $*"
    printf '%s\n' "$msg" >>"$GFL_LOG" 2>/dev/null || true
    printf '%s\n' "$msg" >&2
}

# 1. Expand root partition/filesystem online to fill the portable SSD (< 50 ms on Btrfs).
togo_expand_rootfs() {
    if [ -n "$GFL_ROOT_PREFIX" ] && [ "${GFL_TEST_RUN_GROWFS:-0}" != 1 ]; then
        return 0
    fi
    if [ "${GFL_SKIP_HOST_PROBES:-0}" = 1 ] && [ "${GFL_TEST_RUN_GROWFS:-0}" != 1 ]; then
        return 0
    fi

    local target_mp="${GFL_GROWFS_TARGET:-/}"
    local root_src="${GFL_TEST_ROOT_DEV:-}"
    local root_fstype="${GFL_TEST_ROOT_FSTYPE:-}"

    if [ -z "$root_fstype" ] && command -v findmnt >/dev/null 2>&1; then
        root_src=$(findmnt -n -o SOURCE "$target_mp" 2>/dev/null | head -n 1 || true)
        root_fstype=$(findmnt -n -o FSTYPE "$target_mp" 2>/dev/null | head -n 1 || true)
    fi

    case "$root_fstype" in
    btrfs)
        if command -v btrfs >/dev/null 2>&1; then
            togo_log "expanding btrfs root filesystem online ($target_mp)"
            btrfs filesystem resize max "$target_mp" >>"$GFL_LOG" 2>&1 || true
            return 0
        fi
        ;;
    ext4 | ext3 | ext2)
        if [ -n "$root_src" ] && command -v resize2fs >/dev/null 2>&1; then
            togo_log "expanding $root_fstype root filesystem online ($root_src)"
            resize2fs "$root_src" >>"$GFL_LOG" 2>&1 || true
            return 0
        fi
        ;;
    esac

    if [ -x /usr/lib/systemd/systemd-growfs ]; then
        /usr/lib/systemd/systemd-growfs "$target_mp" >>"$GFL_LOG" 2>&1 || true
    elif command -v systemd-growfs >/dev/null 2>&1; then
        systemd-growfs "$target_mp" >>"$GFL_LOG" 2>&1 || true
    elif command -v btrfs >/dev/null 2>&1; then
        btrfs filesystem resize max "$target_mp" >>"$GFL_LOG" 2>&1 || true
    fi
    return 0
}

# 2. Iron Law 1 — Flash Wear Protection (journal cap, zero disk swap, zram, btrfs compress=zstd:1,noatime,ssd).
togo_apply_wear_protection() {
    local r=$GFL_ROOT_PREFIX

    mkdir -p "$r/etc/systemd/journald.conf.d"
    cat >"$r/etc/systemd/journald.conf.d/90-gfl-togo.conf" <<'EOF'
# Managed by GoForLinux (Linux To Go Iron Law 1: Flash Wear Protection)
[Journal]
SystemMaxUse=64M
RuntimeMaxUse=32M
SystemMaxFileSize=16M
EOF
    chmod 0644 "$r/etc/systemd/journald.conf.d/90-gfl-togo.conf"

    if { [ -z "$r" ] && [ "${GFL_SKIP_HOST_PROBES:-0}" != 1 ]; } || [ "${GFL_TEST_RUN_SWAPOFF:-0}" = 1 ]; then
        if command -v swapoff >/dev/null 2>&1; then
            swapoff -a >>"$GFL_LOG" 2>&1 || true
        fi
    fi

    if [ -f "$r/etc/fstab" ]; then
        awk '
            /^[[:space:]]*#/ || NF < 4 { print; next }
            $3 == "swap" { next }
            $3 == "btrfs" {
                opts = $4
                if (opts == "defaults") opts = ""
                gsub(/(^|,)relatime(,|$)/, ",", opts)
                gsub(/^,+|,+$/, "", opts)
                gsub(/,,+/, ",", opts)
                if (opts !~ /(^|,)compress=/) opts = (opts == "" ? "" : opts ",") "compress=zstd:1"
                if (opts !~ /(^|,)noatime(,|$)/) opts = (opts == "" ? "" : opts ",") "noatime"
                if (opts !~ /(^|,)ssd(,|$)/) opts = (opts == "" ? "" : opts ",") "ssd"
                $4 = opts
            }
            { print }
        ' "$r/etc/fstab" >"$r/etc/fstab.gfl-togo.tmp"
        mv -f "$r/etc/fstab.gfl-togo.tmp" "$r/etc/fstab"
        chmod 0644 "$r/etc/fstab" 2>/dev/null || true
    fi

    if [ -z "$r" ] && [ "${GFL_SKIP_HOST_PROBES:-0}" != 1 ] && command -v findmnt >/dev/null 2>&1; then
        if [ "$(findmnt -n -o FSTYPE / 2>/dev/null || true)" = "btrfs" ]; then
            mount -o remount,compress=zstd:1,noatime,ssd / 2>/dev/null || true
        fi
    fi

    mkdir -p "$r/etc/systemd"
    cat >"$r/etc/systemd/zram-generator.conf" <<'EOF'
# Managed by GoForLinux (Linux To Go Iron Law 1: Pure-RAM Compressed ZRAM Swap)
[zram0]
zram-size = min(ram / 2, 8192)
compression-algorithm = zstd
swap-priority = 100
EOF
    chmod 0644 "$r/etc/systemd/zram-generator.conf"
    return 0
}

# 3. Iron Law 4 — Cross-Machine Hardware Roaming & Host-Disk Isolation.
togo_apply_roaming_and_host_isolation() {
    local r=$GFL_ROOT_PREFIX

    # Never lock Xorg to a single GPU vendor so Wayland KMS roams across AMD / Intel / NVIDIA PCs.
    rm -f "$r/etc/X11/xorg.conf" 2>/dev/null || true
    if [ -d "$r/etc/X11/xorg.conf.d" ]; then
        rm -f "$r/etc/X11/xorg.conf.d"/*nvidia* "$r/etc/X11/xorg.conf.d"/*NVIDIA* 2>/dev/null || true
    fi

    # Keep initramfs universal (`hostonly="no"` / `MODULES=most`) across future kernel upgrades.
    mkdir -p "$r/etc/dracut.conf.d"
    cat >"$r/etc/dracut.conf.d/90-gfl-togo-universal.conf" <<'EOF'
# Managed by GoForLinux (Linux To Go Iron Law 4: Cross-Machine Universal Initramfs)
hostonly="no"
add_drivers+=" uas usb_storage xhci_pci ehci_pci nvme vmd thunderbolt "
EOF
    chmod 0644 "$r/etc/dracut.conf.d/90-gfl-togo-universal.conf"

    mkdir -p "$r/etc/initramfs-tools/conf.d"
    cat >"$r/etc/initramfs-tools/conf.d/90-gfl-togo-universal.conf" <<'EOF'
# Managed by GoForLinux (Linux To Go Iron Law 4: Cross-Machine Universal Initramfs)
MODULES=most
EOF
    chmod 0644 "$r/etc/initramfs-tools/conf.d/90-gfl-togo-universal.conf"

    # Never auto-mount internal non-USB host PC drives (Windows NTFS / BitLocker / macOS / Linux).
    mkdir -p "$r/etc/udev/rules.d"
    cat >"$r/etc/udev/rules.d/90-gfl-togo-protect-host-disks.rules" <<'EOF'
# Managed by GoForLinux (Linux To Go Iron Law 4: Host Internal Disk Isolation)
SUBSYSTEM=="block", ENV{ID_BUS}!="usb", KERNEL=="nvme*|sd*|vd*|mmcblk*", ENV{UDISKS_AUTO}="0"
EOF
    chmod 0644 "$r/etc/udev/rules.d/90-gfl-togo-protect-host-disks.rules"

    if [ -z "$r" ] && [ "${GFL_SKIP_HOST_PROBES:-0}" != 1 ] && command -v udevadm >/dev/null 2>&1; then
        udevadm control --reload-rules 2>/dev/null || true
    fi

    # Disable hibernation & hybrid sleep so moving the SSD between PCs never resumes stale disk state.
    mkdir -p "$r/etc/systemd/sleep.conf.d"
    cat >"$r/etc/systemd/sleep.conf.d/90-gfl-togo.conf" <<'EOF'
# Managed by GoForLinux (Linux To Go Iron Law 4: Safe Cross-PC Portable SSD Roaming)
[Sleep]
AllowHibernation=no
AllowHybridSleep=no
AllowSuspendThenHibernate=no
EOF
    chmod 0644 "$r/etc/systemd/sleep.conf.d/90-gfl-togo.conf"
    return 0
}

# Populate/update user account & `$6$` password hash in sandboxed `$GFL_ROOT_PREFIX` or live host.
togo_seed_user_account() {
    local r=$GFL_ROOT_PREFIX user=$1 display_name=$2 pw_hash=$3
    [ -n "$user" ] || return 1

    # Strip optional `username:` prefix if present so raw `$6$...` is passed cleanly to `chpasswd -e`.
    case "$pw_hash" in
    *:*) pw_hash=${pw_hash#*:} ;;
    esac

    if [ -z "$r" ] || [ "${GFL_TEST_RUN_USER_TOOLS:-0}" = 1 ]; then
        if ! id -u "$user" >/dev/null 2>&1; then
            useradd -m -s /bin/bash -c "${display_name:-$user}" "$user" >>"$GFL_LOG" 2>&1
        fi
        local grp
        for grp in wheel sudo audio video render plugdev netdev; do
            if getent group "$grp" >/dev/null 2>&1; then
                usermod -aG "$grp" "$user" >>"$GFL_LOG" 2>&1 || true
            fi
        done
        if [ -n "$pw_hash" ]; then
            printf '%s:%s\n' "$user" "$pw_hash" | chpasswd -e >>"$GFL_LOG" 2>&1
        fi
    fi

    if [ -n "$r" ]; then
        mkdir -p "$r/home/$user" "$r/etc/sudoers.d"
        touch "$r/etc/passwd" "$r/etc/group"
        (umask 077 && touch "$r/etc/shadow")
        chmod 0600 "$r/etc/shadow"

        if ! grep -q "^${user}:" "$r/etc/passwd" 2>/dev/null; then
            printf '%s:x:1000:1000:%s:/home/%s:/bin/bash\n' \
                "$user" "${display_name:-$user}" "$user" >>"$r/etc/passwd"
        fi
        if [ -n "$pw_hash" ]; then
            grep -v "^${user}:" "$r/etc/shadow" >"$r/etc/shadow.gfl.tmp" 2>/dev/null || true
            printf '%s:%s:19700:0:99999:7:::\n' "$user" "$pw_hash" >>"$r/etc/shadow.gfl.tmp"
            mv -f "$r/etc/shadow.gfl.tmp" "$r/etc/shadow"
            chmod 0600 "$r/etc/shadow"
        fi
        local g
        for g in "$user:x:1000:" "wheel:x:10:$user" "sudo:x:27:$user"; do
            local gname=${g%%:*}
            if ! grep -q "^${gname}:" "$r/etc/group" 2>/dev/null; then
                printf '%s\n' "$g" >>"$r/etc/group"
            elif [ "$gname" != "$user" ] && ! grep -E "^${gname}:.*(:|,)${user}(,|$)" "$r/etc/group" >/dev/null 2>&1; then
                sed -i "s/^${gname}:.*/&${user}/" "$r/etc/group"
            fi
        done
        printf '%s ALL=(ALL) ALL\n' "$user" >"$r/etc/sudoers.d/90-goforlinux-togo"
        chmod 0440 "$r/etc/sudoers.d/90-goforlinux-togo"
    fi
    return 0
}

togo_seed_system_identity_and_locale() {
    local r=$GFL_ROOT_PREFIX
    local host=${GFL_HOSTNAME:-goforlinux-togo}
    local loc=${GFL_LOCALE:-en_US.UTF-8}
    local tz=${GFL_TIMEZONE:-UTC}
    local kb=${GFL_KEYBOARD_LAYOUT:-us}
    local kb_var=${GFL_KEYBOARD_VARIANT:-}

    mkdir -p "$r/etc" "$r/etc/default"
    printf '%s\n' "$host" >"$r/etc/hostname"
    chmod 0644 "$r/etc/hostname"
    if [ -z "$r" ] && [ "${GFL_SKIP_HOST_PROBES:-0}" != 1 ] && command -v hostname >/dev/null 2>&1; then
        hostname "$host" 2>/dev/null || true
    fi

    printf 'LANG=%s\n' "$loc" >"$r/etc/locale.conf"
    printf 'LANG=%s\n' "$loc" >"$r/etc/default/locale"
    chmod 0644 "$r/etc/locale.conf" "$r/etc/default/locale"
    if [ -z "$r" ] && [ "${GFL_SKIP_HOST_PROBES:-0}" != 1 ]; then
        case "$loc" in
        C | C.* | POSIX) ;;
        *)
            if [ -f /etc/locale.gen ] && grep -qE "^#[[:space:]]*${loc}[[:space:]]+UTF-8" /etc/locale.gen 2>/dev/null; then
                sed -i -E "s/^#[[:space:]]*(${loc}[[:space:]]+UTF-8)/\1/" /etc/locale.gen 2>/dev/null || true
            fi
            if command -v locale-gen >/dev/null 2>&1; then
                locale-gen "$loc" >>"$GFL_LOG" 2>&1 || true
            fi
            ;;
        esac
    fi

    ln -snf "/usr/share/zoneinfo/$tz" "$r/etc/localtime"
    printf '%s\n' "$tz" >"$r/etc/timezone"

    # Portable To-Go SSD keeps hardware RTC interpretation in UTC unless explicitly overridden so
    # booting on a borrowed host PC never mutates the host's hardware RTC clock.
    if [ "${GFL_TOGO_LOCAL_RTC:-0}" = 1 ]; then
        printf '0.0 0 0.0\n0\nLOCAL\n' >"$r/etc/adjtime"
    else
        printf '0.0 0 0.0\n0\nUTC\n' >"$r/etc/adjtime"
    fi
    chmod 0644 "$r/etc/adjtime"

    printf 'KEYMAP=%s\n' "$kb" >"$r/etc/vconsole.conf"
    cat >"$r/etc/default/keyboard" <<EOF
XKBMODEL="pc105"
XKBLAYOUT="$kb"
XKBVARIANT="$kb_var"
XKBOPTIONS=""
BACKSPACE="guess"
EOF
    chmod 0644 "$r/etc/vconsole.conf" "$r/etc/default/keyboard"
}

togo_wipe_file() {
    local f=$1 sz
    [ -f "$f" ] || return 0
    if command -v shred >/dev/null 2>&1; then
        shred -fuz -n 1 "$f" 2>/dev/null && return 0
    fi
    sz=$(wc -c <"$f" 2>/dev/null || echo 4096)
    case "$sz" in
    '' | *[!0-9]*) sz=4096 ;;
    esac
    [ "$sz" -gt 0 ] || sz=4096
    dd if=/dev/zero of="$f" bs=1 count="$sz" conv=notrunc 2>/dev/null || true
    rm -f "$f"
}

togo_grow_and_seed() {
    local r=$GFL_ROOT_PREFIX
    if [ -e "$GFL_STATE_DIR/togo-seeded.done" ]; then
        togo_log "Linux To Go first-boot seed already completed; skipping"
        return 0
    fi

    togo_log "starting Linux To Go pre-display-manager grow-and-seed"
    togo_expand_rootfs
    togo_apply_wear_protection
    togo_apply_roaming_and_host_isolation

    local seed_mp="" seed_dev="" mounted_seed=0
    if [ -n "${GFL_SEED_DIR:-}" ] && [ -d "$GFL_SEED_DIR" ]; then
        seed_mp="$GFL_SEED_DIR"
        seed_dev="${GFL_TEST_SEED_BLOCK_DEV:-}"
    else
        if [ -e "$GFL_BY_LABEL_DIR/GFLSEED" ]; then
            seed_dev=$(readlink -f "$GFL_BY_LABEL_DIR/GFLSEED" 2>/dev/null || printf '%s' "$GFL_BY_LABEL_DIR/GFLSEED")
        elif [ -e "$GFL_BY_LABEL_DIR/gflseed" ]; then
            seed_dev=$(readlink -f "$GFL_BY_LABEL_DIR/gflseed" 2>/dev/null || printf '%s' "$GFL_BY_LABEL_DIR/gflseed")
        elif [ "${GFL_SKIP_HOST_PROBES:-0}" != 1 ] && command -v blkid >/dev/null 2>&1; then
            seed_dev=$(blkid -L GFLSEED 2>/dev/null || blkid -L gflseed 2>/dev/null || true)
        fi
        if [ -n "$seed_dev" ] && [ -b "$seed_dev" ]; then
            seed_mp="${r}/run/gfl-togo-seed"
            mkdir -p "$seed_mp"
            (
                umask 077
                mount -o rw,nosuid,nodev,noexec,umask=0077 "$seed_dev" "$seed_mp" 2>/dev/null ||
                    mount -o rw,nosuid,nodev,noexec "$seed_dev" "$seed_mp"
            )
            mounted_seed=1
        fi
    fi

    if [ -z "$seed_mp" ] || [ ! -d "$seed_mp/gfl/togo" ]; then
        if [ "$mounted_seed" = 1 ]; then
            umount "$seed_mp" 2>/dev/null || true
            rmdir "$seed_mp" 2>/dev/null || true
        fi
        togo_log "GFLSEED partition with gfl/togo payload not found; marking wear/roaming baseline complete"
        : >"$GFL_STATE_DIR/togo-seeded.done"
        return 0
    fi

    local togo_dir="$seed_mp/gfl/togo"

    # Stage runtime provisioning scripts, receipt, and helpers onto the root filesystem.
    mkdir -p "$GFL_LIB_DIR" "$r/usr/local/bin"
    if [ -f "$togo_dir/gfl.env" ]; then
        (umask 077 && cp -f "$togo_dir/gfl.env" "$GFL_LIB_DIR/gfl.env")
        chmod 0600 "$GFL_LIB_DIR/gfl.env"
    fi
    local s
    for s in lib.sh provision.sh gfl-togo-init.sh distro-ubuntu.sh distro-fedora.sh distro-fedora-atomic.sh; do
        if [ -f "$togo_dir/$s" ]; then
            cp -f "$togo_dir/$s" "$GFL_LIB_DIR/$s"
            chmod 0755 "$GFL_LIB_DIR/$s"
        fi
    done
    for s in gfl-firstboot.service gfl-togo-early.service flathub.flatpakrepo; do
        if [ -f "$togo_dir/$s" ]; then
            cp -f "$togo_dir/$s" "$GFL_LIB_DIR/$s"
            chmod 0644 "$GFL_LIB_DIR/$s"
        fi
    done
    for s in gfl-doctor gfl-ntfs-steam-helper; do
        if [ -f "$togo_dir/$s" ]; then
            cp -f "$togo_dir/$s" "$r/usr/local/bin/$s"
            chmod 0755 "$r/usr/local/bin/$s"
        fi
    done

    # Load user provisioning variables & library helpers.
    if [ -r "$GFL_LIB_DIR/gfl.env" ]; then
        # shellcheck source=/dev/null
        . "$GFL_LIB_DIR/gfl.env"
    fi
    if [ -r "$GFL_LIB_DIR/lib.sh" ]; then
        # shellcheck source=/dev/null
        . "$GFL_LIB_DIR/lib.sh"
    fi
    if [ -n "${GFL_FAMILY:-}" ] && [ -r "$GFL_LIB_DIR/distro-${GFL_FAMILY}.sh" ]; then
        # shellcheck source=/dev/null
        . "$GFL_LIB_DIR/distro-${GFL_FAMILY}.sh"
    fi

    # Install offline HTML Setup Receipt & desktop launcher (/usr/local/share on Atomic, /usr/share elsewhere).
    local receipt_dir="$r/usr/share/goforlinux"
    local app_dir="$r/usr/share/applications"
    if [ "${GFL_ATOMIC:-0}" = 1 ]; then
        receipt_dir="$r/usr/local/share/goforlinux"
        app_dir="$r/usr/local/share/applications"
    fi
    if [ -f "$togo_dir/setup-receipt.html" ]; then
        mkdir -p "$receipt_dir"
        cp -f "$togo_dir/setup-receipt.html" "$receipt_dir/setup-receipt.html"
        chmod 0644 "$receipt_dir/setup-receipt.html"
    fi
    if [ -f "$togo_dir/goforlinux-receipt.desktop" ]; then
        mkdir -p "$app_dir"
        cp -f "$togo_dir/goforlinux-receipt.desktop" "$app_dir/goforlinux-receipt.desktop"
        chmod 0644 "$app_dir/goforlinux-receipt.desktop"
    fi

    # 4. Seed user account, $6$ password hash, hostname, locale, UTC RTC, Wi-Fi, SSH & desktop tweaks.
    local pw_hash=""
    if [ -f "$togo_dir/password.sha512" ]; then
        pw_hash=$(tr -d '\r\n' <"$togo_dir/password.sha512")
    fi
    togo_seed_user_account "${GFL_USERNAME:-linux}" "${GFL_DISPLAY_NAME:-${GFL_USERNAME:-linux}}" "$pw_hash"
    togo_seed_system_identity_and_locale

    if [ -f "$togo_dir/goforlinux-wifi.nmconnection" ]; then
        mkdir -p "$r/etc/NetworkManager/system-connections"
        (
            umask 077
            cp -f "$togo_dir/goforlinux-wifi.nmconnection" \
                "$r/etc/NetworkManager/system-connections/goforlinux-wifi.nmconnection"
        )
        chmod 0600 "$r/etc/NetworkManager/system-connections/goforlinux-wifi.nmconnection"
        if [ -z "$r" ] && [ "${GFL_SKIP_HOST_PROBES:-0}" != 1 ] && command -v nmcli >/dev/null 2>&1; then
            nmcli connection reload >>"$GFL_LOG" 2>&1 || true
        fi
    fi

    # Regenerate unique OpenSSH host keys if golden image cleared build-time keys.
    if [ -z "$r" ] && [ "${GFL_SKIP_HOST_PROBES:-0}" != 1 ] && [ -d /etc/ssh ] && command -v ssh-keygen >/dev/null 2>&1; then
        if ! compgen -G "/etc/ssh/ssh_host_*_key" >/dev/null 2>&1; then
            ssh-keygen -A >>"$GFL_LOG" 2>&1 || true
        fi
    fi

    # Apply offline SSH keys + key-only sshd drop-in, gaming sysctl, CN dev mirrors, Docker proxy drop-in, and autologin.
    if declare -F gfl_setup_ssh_keys >/dev/null 2>&1; then
        if [ "${#GFL_SSH_KEYS[@]}" -gt 0 ] || [ "${GFL_SSH_SERVER:-0}" = 1 ]; then
            gfl_step ssh-keys "Installing SSH authorized keys" gfl_setup_ssh_keys || true
        fi
    fi
    if declare -F gfl_gaming_offline_tuning >/dev/null 2>&1 && [ "${GFL_GAMING:-0}" = 1 ]; then
        gfl_step gaming-offline "Applying gaming kernel & VRR tuning" gfl_gaming_offline_tuning || true
        gfl_install_ntfs_steam_shortcut || true
    fi
    if declare -F gfl_dev_cn_mirrors >/dev/null 2>&1 && [ "${GFL_REGION:-}" = "cn" ] &&
        { [ "${GFL_DEV_TOOLCHAIN:-0}" = 1 ] || [ "${GFL_CONTAINER_RUNTIME:-none}" != "none" ]; }; then
        gfl_step dev-cn-mirrors "Configuring CN developer & container mirrors" gfl_dev_cn_mirrors || true
    fi
    if declare -F gfl_sync_container_access >/dev/null 2>&1 && [ "${GFL_CONTAINER_RUNTIME:-none}" != "none" ]; then
        gfl_sync_container_access || true
    fi
    if [ "${GFL_AUTOLOGIN:-0}" = 1 ]; then
        if [ -n "$r" ]; then
            mkdir -p "$r/etc/sddm.conf.d"
            printf '[Autologin]\nUser=%s\nSession=plasma\n' "$GFL_USERNAME" \
                >"$r/etc/sddm.conf.d/50-goforlinux-autologin.conf"
            if [ -d "$r/etc/gdm3" ]; then
                printf '[daemon]\nAutomaticLoginEnable=true\nAutomaticLogin=%s\n' "$GFL_USERNAME" \
                    >"$r/etc/gdm3/custom.conf"
            fi
        elif declare -F gfl_autologin >/dev/null 2>&1; then
            gfl_step autologin "Enabling automatic login" gfl_autologin || true
        fi
    fi

    # 5. Arm background `gfl-firstboot.service` BEFORE wiping `GFLSEED` or running any package work.
    #    Never prematurely mark `native` on `GFL_ATOMIC=1` so Bazzite To-Go always runs
    #    `distro-fedora-atomic.sh` (Wayland Fcitx5 IME, sshd, docker, and offline Flatpak sideload).
    if declare -F gfl_install_welcome_autostart >/dev/null 2>&1; then
        gfl_install_welcome_autostart || true
    fi
    if [ -z "$r" ] && [ -f "$GFL_LIB_DIR/provision.sh" ]; then
        /usr/bin/bash "$GFL_LIB_DIR/provision.sh" register-firstboot >>"$GFL_LOG" 2>&1 || true
    elif [ -f "$GFL_LIB_DIR/gfl-firstboot.service" ]; then
        mkdir -p "$r/etc/systemd/system/multi-user.target.wants"
        cp -f "$GFL_LIB_DIR/gfl-firstboot.service" "$r/etc/systemd/system/gfl-firstboot.service"
        ln -snf /etc/systemd/system/gfl-firstboot.service \
            "$r/etc/systemd/system/multi-user.target.wants/gfl-firstboot.service"
    fi

    # 6. Immediate Cryptographic `GFLSEED` Secret Wipe (< 1s into boot, BEFORE any multi-GiB
    #    package/Flatpak sideloading so `TimeoutStartSec=45` can NEVER leave secrets on disk or
    #    cause a recurring boot-stall loop).
    togo_wipe_file "$togo_dir/gfl.env"
    togo_wipe_file "$togo_dir/password.sha512"
    togo_wipe_file "$togo_dir/goforlinux-wifi.nmconnection"
    printf 'GoForLinux To-Go seeded at %s\n' "$(date -u '+%FT%TZ')" >"$seed_mp/gfl-seeded.done"
    if [ "${GFL_SKIP_HOST_PROBES:-0}" != 1 ] && command -v sync >/dev/null 2>&1; then
        sync || true
    fi

    if [ "$mounted_seed" = 1 ]; then
        umount "$seed_mp" 2>/dev/null || true
        rmdir "$seed_mp" 2>/dev/null || true
    fi

    if [ -n "$seed_dev" ]; then
        if [ "${GFL_SKIP_HOST_PROBES:-0}" != 1 ] && [ -b "$seed_dev" ]; then
            togo_log "wiping GFLSEED partition block device ($seed_dev)"
            if command -v blkdiscard >/dev/null 2>&1 && blkdiscard -f "$seed_dev" >>"$GFL_LOG" 2>&1; then
                :
            else
                dd if=/dev/zero of="$seed_dev" bs=1M status=none 2>/dev/null ||
                    dd if=/dev/zero of="$seed_dev" bs=65536 2>/dev/null || true
            fi
            if command -v sync >/dev/null 2>&1; then sync || true; fi
        elif [ -n "${GFL_TEST_WIPE_SEED_DEV_FILE:-}" ] && [ -f "$GFL_TEST_WIPE_SEED_DEV_FILE" ]; then
            local img_sz
            img_sz=$(wc -c <"$GFL_TEST_WIPE_SEED_DEV_FILE" 2>/dev/null || echo 0)
            if [ "${img_sz:-0}" -gt 0 ]; then
                dd if=/dev/zero of="$GFL_TEST_WIPE_SEED_DEV_FILE" bs=1 count="$img_sz" conv=notrunc 2>/dev/null || true
            fi
        fi
    fi

    : >"$GFL_STATE_DIR/togo-seeded.done"

    # 7. On live systemd early boot (`[ -z "$r" ]`), exit immediately so `display-manager.service`
    #    starts in < 2 seconds while background `gfl-firstboot.service` (`TimeoutStartSec=900`)
    #    mounts `LABEL=GFLCACHE` and sideloads multi-GiB `.deb`/`.rpm` and Flatpaks non-blockingly.
    #    Inline sideloading runs only in sandboxed chroot/offline staging (`[ -n "$r" ]`) or when
    #    `GFL_TOGO_EARLY_SIDELOAD=1` is explicitly requested.
    if { [ -z "$r" ] || [ "${GFL_TOGO_DEFER_SIDELOAD:-0}" = 1 ]; } && [ "${GFL_TOGO_EARLY_SIDELOAD:-0}" != 1 ]; then
        togo_log "GFLSEED wiped; deferring GFLCACHE package & Flatpak sideloading to background gfl-firstboot.service"
        return 0
    fi

    local cache_mounted_here=0 cache_mp="${r}/run/gfl-offline-cache"
    if [ -z "${GFL_OFFLINE_CACHE_DIR:-}" ]; then
        if declare -F gfl_mount_offline_cache >/dev/null 2>&1 &&
            gfl_mount_offline_cache "" "$cache_mp" >/dev/null 2>&1; then
            GFL_OFFLINE_CACHE_DIR="$cache_mp"
            export GFL_OFFLINE_CACHE_DIR
            cache_mounted_here=1
        fi
    fi

    if [ -n "${GFL_OFFLINE_CACHE_DIR:-}" ] || declare -F gfl_locate_offline_cache >/dev/null 2>&1; then
        if declare -F gfl_locate_offline_cache >/dev/null 2>&1 && gfl_locate_offline_cache >/dev/null 2>&1; then
            togo_log "sideloading offline packages & Flatpaks from GFLCACHE"
            if [ "${#GFL_DIRECT_IDS[@]}" -gt 0 ] && declare -F gfl_offline_direct_pkg >/dev/null 2>&1; then
                local ext="" i id cached pkg_tmp f pkg_name
                case "${GFL_FAMILY:-}" in
                ubuntu) ext=deb ;;
                fedora) ext=rpm ;;
                esac
                if [ -n "$ext" ]; then
                    pkg_tmp=$(mktemp -d "${TMPDIR:-/tmp}/gfl-togo-pkg.XXXXXX")
                    chmod 0755 "$pkg_tmp"
                    for i in "${!GFL_DIRECT_IDS[@]}"; do
                        id=${GFL_DIRECT_IDS[$i]}
                        gfl_is_done "direct-$id" && continue
                        cached=$(gfl_offline_direct_pkg "$id" "$ext" "${GFL_DIRECT_SHA256[$i]:-}" || true)
                        [ -n "$cached" ] || continue
                        f="$pkg_tmp/gfl-offline-$i.$ext"
                        if cp -f "$cached" "$f" && chmod 0644 "$f"; then
                            if [ "$ext" = deb ] && command -v dpkg >/dev/null 2>&1; then
                                if dpkg -i "$f" >>"$GFL_LOG" 2>&1; then
                                    gfl_mark "direct-$id"
                                    gfl_clear_failure "app:$id"
                                else
                                    pkg_name=""
                                    if command -v dpkg-deb >/dev/null 2>&1; then
                                        pkg_name=$(dpkg-deb -f "$f" Package 2>/dev/null || true)
                                    fi
                                    if [ -n "$pkg_name" ]; then
                                        dpkg --remove --force-remove-reinstreq "$pkg_name" >>"$GFL_LOG" 2>&1 || true
                                    fi
                                fi
                            elif [ "$ext" = rpm ] && command -v rpm >/dev/null 2>&1 && rpm -Uvh --replacepkgs "$f" >>"$GFL_LOG" 2>&1; then
                                gfl_mark "direct-$id"
                                gfl_clear_failure "app:$id"
                            fi
                        fi
                        rm -f "$f"
                    done
                    rm -rf "$pkg_tmp"
                fi
            fi
            if declare -F gfl_flatpak_offline_sideload >/dev/null 2>&1; then
                gfl_flatpak_offline_sideload || true
            fi
        fi
    fi

    if [ "$cache_mounted_here" = 1 ]; then
        umount "$cache_mp" 2>/dev/null || true
        rmdir "$cache_mp" 2>/dev/null || true
    fi

    togo_log "Linux To Go grow-and-seed completed cleanly"
    return 0
}

case "${1:-}" in
grow-and-seed)
    togo_grow_and_seed
    ;;
wear-protect)
    togo_apply_wear_protection
    ;;
roaming-harden)
    togo_apply_roaming_and_host_isolation
    ;;
*)
    echo "usage: $0 {grow-and-seed|wear-protect|roaming-harden}" >&2
    exit 2
    ;;
esac
