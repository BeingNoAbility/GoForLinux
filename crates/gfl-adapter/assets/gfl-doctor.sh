#!/usr/bin/env bash
# GoForLinux read-only post-install health & environment verifier (`gfl-doctor`).
# Usage:
#   gfl-doctor          # human-readable scorecard + shareable #r= clone URL
#   gfl-doctor --json   # structured JSON report for scripts / classroom lab TAs
set -euo pipefail

GFL_ROOT_PREFIX=${GFL_ROOT_PREFIX:-}
GFL_LIB_DIR=${GFL_LIB_DIR:-${GFL_ROOT_PREFIX}/usr/local/lib/goforlinux}
GFL_STATE_DIR=${GFL_STATE_DIR:-${GFL_ROOT_PREFIX}/var/lib/goforlinux}
GFL_SYS_EFI_DIR=${GFL_SYS_EFI_DIR:-${GFL_ROOT_PREFIX}/sys/firmware/efi}
GFL_SYS_PCI_DIR=${GFL_SYS_PCI_DIR:-${GFL_ROOT_PREFIX}/sys/bus/pci/devices}

if [ -r "$GFL_LIB_DIR/gfl.env" ]; then
    # shellcheck source=/dev/null
    . "$GFL_LIB_DIR/gfl.env"
fi

JSON_MODE=0
if [ "${1:-}" = "--json" ]; then
    JSON_MODE=1
fi

json_escape() {
    local s=$1
    s=${s//\\/\\\\}
    s=${s//\"/\\\"}
    s=${s//$'\n'/\\n}
    s=${s//$'\r'/}
    s=${s//$'\t'/\\t}
    printf '%s' "$s"
}

detect_os_pretty() {
    local os_rel="$GFL_ROOT_PREFIX/etc/os-release"
    if [ -r "$os_rel" ]; then
        sed -n 's/^PRETTY_NAME="\?\([^"]*\)"\?$/\1/p' "$os_rel" | head -n 1
        return 0
    fi
    printf '%s' "${GFL_DISTRO_ID:-Linux}"
}

detect_secure_boot() {
    local sb_var="$GFL_SYS_EFI_DIR/efivars/SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c"
    local val
    if [ ! -d "$GFL_SYS_EFI_DIR" ]; then
        printf 'legacy_bios'
        return 0
    fi
    if [ -r "$sb_var" ]; then
        val=$(od -An -t u1 -j 4 -N 1 "$sb_var" 2>/dev/null | tr -d ' \t\n' || true)
        case "$val" in
        1) printf 'enabled' ; return 0 ;;
        0) printf 'disabled' ; return 0 ;;
        esac
    fi
    printf 'uefi_unknown_sb'
}

detect_rtc_mode() {
    local adj="$GFL_ROOT_PREFIX/etc/adjtime"
    if [ -r "$adj" ]; then
        if grep -qx 'LOCAL' "$adj" 2>/dev/null; then
            printf 'LOCAL'
            return 0
        fi
        if grep -qx 'UTC' "$adj" 2>/dev/null; then
            printf 'UTC'
            return 0
        fi
    fi
    printf 'unknown'
}

detect_windows_efi() {
    local p
    for p in \
        "$GFL_ROOT_PREFIX/boot/efi/EFI/Microsoft/Boot/bootmgfw.efi" \
        "$GFL_ROOT_PREFIX/efi/EFI/Microsoft/Boot/bootmgfw.efi"; do
        if [ -f "$p" ]; then
            printf 'present'
            return 0
        fi
    done
    printf 'not_detected'
}

pci_vendor_label() {
    local ven=$1
    case "$ven" in
    0x10de) printf 'NVIDIA' ;;
    0x1002) printf 'AMD/ATI' ;;
    0x8086) printf 'Intel' ;;
    0x1af4) printf 'VirtIO' ;;
    0x1234) printf 'QEMU' ;;
    0x15ad) printf 'VMware' ;;
    *) printf 'PCI' ;;
    esac
}

# Enumerate ALL PCI 0x0300 (VGA) and 0x0302 (3D controller, e.g. Optimus laptop dGPUs) devices
# and their bound kernel drivers from `/sys/bus/pci/devices/*`, enriching with `lspci` when on live host.
GPU_JSON_ARRAY="[]"
detect_gpu_summary() {
    local summary="" json_items="" dev_dir cls ven dev drv_link drv bdf ven_lbl ven_hex dev_hex desc entry
    if [ -d "$GFL_SYS_PCI_DIR" ]; then
        for dev_dir in "$GFL_SYS_PCI_DIR"/*; do
            [ -r "$dev_dir/class" ] || continue
            cls=$(tr -d ' \t\r\n' <"$dev_dir/class" 2>/dev/null | tr '[:upper:]' '[:lower:]')
            case "$cls" in
            0x0300* | 0x0302*) ;;
            *) continue ;;
            esac
            bdf=${dev_dir##*/}
            ven=$(tr -d ' \t\r\n' <"$dev_dir/vendor" 2>/dev/null | tr '[:upper:]' '[:lower:]')
            dev=$(tr -d ' \t\r\n' <"$dev_dir/device" 2>/dev/null | tr '[:upper:]' '[:lower:]')
            drv_link=$(readlink "$dev_dir/driver" 2>/dev/null || true)
            drv=${drv_link##*/}
            [ -n "$drv" ] || drv="unbound"

            desc=""
            if [ -z "$GFL_ROOT_PREFIX" ] && [ "$GFL_SYS_PCI_DIR" = "/sys/bus/pci/devices" ] &&
                command -v lspci >/dev/null 2>&1; then
                desc=$(lspci -s "$bdf" 2>/dev/null | head -n 1 | sed 's/^[^ ]* //' || true)
            fi
            if [ -z "$desc" ]; then
                ven_lbl=$(pci_vendor_label "$ven")
                ven_hex=${ven#0x}
                dev_hex=${dev#0x}
                desc="${ven_lbl} [${ven_hex}:${dev_hex}]"
            fi
            entry="${bdf} ${desc} (driver: ${drv})"
            if [ -n "$summary" ]; then
                summary="${summary}; ${entry}"
            else
                summary="${entry}"
            fi

            local item
            item=$(printf '{"bdf":"%s","class":"%s","vendor":"%s","device":"%s","driver":"%s"}' \
                "$(json_escape "$bdf")" \
                "$(json_escape "$cls")" \
                "$(json_escape "$ven")" \
                "$(json_escape "$dev")" \
                "$(json_escape "$drv")")
            if [ -n "$json_items" ]; then
                json_items="${json_items}, ${item}"
            else
                json_items="${item}"
            fi
        done
    fi

    if [ -n "$summary" ]; then
        GPU_JSON_ARRAY="[${json_items}]"
        GPU_INFO="$summary"
        return 0
    fi

    if command -v lspci >/dev/null 2>&1 && [ -z "$GFL_ROOT_PREFIX" ]; then
        summary=$(lspci 2>/dev/null | grep -iE 'vga|3d|display' | sed 's/^[^ ]* //' | paste -sd ';' - | sed 's/;/; /g' || true)
        GPU_INFO=${summary:-n/a}
        return 0
    fi

    GPU_INFO="n/a"
}

detect_max_map_count() {
    local sysctl_file="$GFL_ROOT_PREFIX/etc/sysctl.d/99-goforlinux-gaming.conf"
    if [ -z "$GFL_ROOT_PREFIX" ] && [ -r /proc/sys/vm/max_map_count ]; then
        tr -d ' \t\n' </proc/sys/vm/max_map_count
        return 0
    fi
    if [ -r "$sysctl_file" ]; then
        sed -n 's/^[[:space:]]*vm\.max_map_count[[:space:]]*=[[:space:]]*\([0-9]*\).*/\1/p' "$sysctl_file" | head -n 1
        return 0
    fi
    printf '65530'
}

detect_container_ready() {
    local rt=${GFL_CONTAINER_RUNTIME:-none}
    local subuid_file="$GFL_ROOT_PREFIX/etc/subuid"
    case "$rt" in
    none | "")
        printf 'true'
        ;;
    podman_rootless)
        if { [ -n "$GFL_ROOT_PREFIX" ] || command -v podman >/dev/null 2>&1; } &&
            [ -r "$subuid_file" ] &&
            grep -q "^${GFL_USERNAME:-}:" "$subuid_file" 2>/dev/null; then
            printf 'true'
        else
            printf 'false'
        fi
        ;;
    docker)
        if [ -n "$GFL_ROOT_PREFIX" ]; then
            if [ -e "$GFL_STATE_DIR/step-container-runtime.done" ]; then
                printf 'true'
            else
                printf 'false'
            fi
        elif command -v docker >/dev/null 2>&1 &&
            id -nG "${GFL_USERNAME:-}" 2>/dev/null | tr ' ' '\n' | grep -qx 'docker' &&
            command -v systemctl >/dev/null 2>&1 &&
            { systemctl is-active --quiet docker.service 2>/dev/null ||
                systemctl is-active --quiet docker.socket 2>/dev/null; }; then
            printf 'true'
        else
            printf 'false'
        fi
        ;;
    *)
        printf 'false'
        ;;
    esac
}

detect_gamemode_member() {
    if [ -z "$GFL_ROOT_PREFIX" ] && [ -n "${GFL_USERNAME:-}" ] && command -v id >/dev/null 2>&1; then
        if id -nG "$GFL_USERNAME" 2>/dev/null | tr ' ' '\n' | grep -qx 'gamemode'; then
            printf 'true'
            return 0
        fi
    fi
    printf 'false'
}

OS_NAME=$(detect_os_pretty)
KERNEL_VER=$(uname -r 2>/dev/null || printf 'unknown')
SB_STATE=$(detect_secure_boot)
RTC_MODE=$(detect_rtc_mode)
WIN_EFI=$(detect_windows_efi)
GPU_INFO="n/a"
detect_gpu_summary
MAX_MAP=$(detect_max_map_count)
CONTAINER_RT=${GFL_CONTAINER_RUNTIME:-none}
CONTAINER_READY=$(detect_container_ready)
DEV_TOOLCHAIN_BOOL=false
[ "${GFL_DEV_TOOLCHAIN:-0}" = 1 ] && DEV_TOOLCHAIN_BOOL=true
SSH_SERVER_BOOL=false
[ "${GFL_SSH_SERVER:-0}" = 1 ] && SSH_SERVER_BOOL=true
SSH_KEYS_COUNT=0
if declare -p GFL_SSH_KEYS >/dev/null 2>&1; then
    SSH_KEYS_COUNT=${#GFL_SSH_KEYS[@]}
fi
GAMEMODE_MEMBER=$(detect_gamemode_member)
RECIPE_URL=${GFL_RECIPE_SHARE_URL:-https://beingnoability.github.io/GoForLinux/}
RECEIPT_HTML="$GFL_ROOT_PREFIX/usr/share/goforlinux/setup-receipt.html"
RECEIPT_LOCAL_HTML="$GFL_ROOT_PREFIX/usr/local/share/goforlinux/setup-receipt.html"
RECEIPT_PRESENT=false
RECEIPT_DISPLAY_PATH=""
if [ "${GFL_ATOMIC:-0}" = 1 ] && [ -f "$RECEIPT_LOCAL_HTML" ]; then
    RECEIPT_PRESENT=true
    RECEIPT_DISPLAY_PATH="/usr/local/share/goforlinux/setup-receipt.html"
elif [ -f "$RECEIPT_LOCAL_HTML" ] && [ ! -f "$RECEIPT_HTML" ]; then
    RECEIPT_PRESENT=true
    RECEIPT_DISPLAY_PATH="/usr/local/share/goforlinux/setup-receipt.html"
elif [ -f "$RECEIPT_HTML" ]; then
    RECEIPT_PRESENT=true
    RECEIPT_DISPLAY_PATH="/usr/share/goforlinux/setup-receipt.html"
fi
ATOMIC_BOOL=false
[ "${GFL_ATOMIC:-0}" = 1 ] && ATOMIC_BOOL=true
OFFLINE_CACHE_USED=false
[ -e "$GFL_STATE_DIR/offline-cache-used.done" ] && OFFLINE_CACHE_USED=true
DOTFILES_CLONED=false
if [ -e "$GFL_STATE_DIR/dotfiles.done" ]; then
    DOTFILES_CLONED=true
elif [ -n "${GFL_USERNAME:-}" ] && [ -d "$GFL_ROOT_PREFIX/home/$GFL_USERNAME/dotfiles/.git" ]; then
    DOTFILES_CLONED=true
fi

NATIVE_DONE=false
FIRSTBOOT_DONE=false
NVIDIA_MOK_PENDING=false
[ -e "$GFL_STATE_DIR/native.done" ] && NATIVE_DONE=true
[ -e "$GFL_STATE_DIR/firstboot.done" ] && FIRSTBOOT_DONE=true
if [ -e "$GFL_STATE_DIR/nvidia-mok-pending" ]; then
    if [ -n "$GFL_ROOT_PREFIX" ] || ! command -v nvidia-smi >/dev/null 2>&1; then
        NVIDIA_MOK_PENDING=true
    fi
fi

FAILED_COUNT=0
FAILED_ITEMS=""
if [ -s "$GFL_STATE_DIR/failed" ]; then
    FAILED_COUNT=$(wc -l <"$GFL_STATE_DIR/failed" | tr -d ' ')
    FAILED_ITEMS=$(tr '\n' ' ' <"$GFL_STATE_DIR/failed" | sed 's/[[:space:]]*$//')
fi

FLATPAK_INSTALLED=0
if command -v flatpak >/dev/null 2>&1 && [ -z "$GFL_ROOT_PREFIX" ]; then
    FLATPAK_INSTALLED=$(flatpak list --app --columns=application 2>/dev/null | wc -l | tr -d ' ' || printf '0')
fi

OVERALL_OK=true
if [ "$NATIVE_DONE" != "true" ] || [ "$FAILED_COUNT" -gt 0 ]; then
    OVERALL_OK=false
fi

if [ "$JSON_MODE" = 1 ]; then
    printf '{\n'
    printf '  "ok": %s,\n' "$OVERALL_OK"
    printf '  "distro_id": "%s",\n' "$(json_escape "${GFL_DISTRO_ID:-unknown}")"
    printf '  "os_pretty": "%s",\n' "$(json_escape "$OS_NAME")"
    printf '  "kernel": "%s",\n' "$(json_escape "$KERNEL_VER")"
    printf '  "region": "%s",\n' "$(json_escape "${GFL_REGION:-unknown}")"
    printf '  "locale": "%s",\n' "$(json_escape "${GFL_LOCALE:-${LANG:-unknown}}")"
    printf '  "ime": "%s",\n' "$(json_escape "${GFL_IME:-none}")"
    printf '  "secure_boot": "%s",\n' "$(json_escape "$SB_STATE")"
    printf '  "rtc_clock": "%s",\n' "$(json_escape "$RTC_MODE")"
    printf '  "windows_boot_manager": "%s",\n' "$(json_escape "$WIN_EFI")"
    printf '  "gpu": "%s",\n' "$(json_escape "${GPU_INFO:-n/a}")"
    printf '  "gpus": %s,\n' "$GPU_JSON_ARRAY"
    printf '  "nvidia_mok_pending": %s,\n' "$NVIDIA_MOK_PENDING"
    printf '  "vm_max_map_count": %s,\n' "${MAX_MAP:-65530}"
    printf '  "gamemode_group_member": %s,\n' "$GAMEMODE_MEMBER"
    printf '  "dev_toolchain": %s,\n' "$DEV_TOOLCHAIN_BOOL"
    printf '  "container_runtime": "%s",\n' "$(json_escape "$CONTAINER_RT")"
    printf '  "container_ready": %s,\n' "$CONTAINER_READY"
    printf '  "ssh_server_enabled": %s,\n' "$SSH_SERVER_BOOL"
    printf '  "ssh_keys_count": %s,\n' "$SSH_KEYS_COUNT"
    printf '  "native_done": %s,\n' "$NATIVE_DONE"
    printf '  "firstboot_done": %s,\n' "$FIRSTBOOT_DONE"
    printf '  "flatpak_apps_installed": %s,\n' "${FLATPAK_INSTALLED:-0}"
    printf '  "failed_count": %s,\n' "$FAILED_COUNT"
    printf '  "failed_items": "%s",\n' "$(json_escape "$FAILED_ITEMS")"
    printf '  "atomic_immutable": %s,\n' "$ATOMIC_BOOL"
    printf '  "offline_cache_used": %s,\n' "$OFFLINE_CACHE_USED"
    printf '  "dotfiles_cloned": %s,\n' "$DOTFILES_CLONED"
    printf '  "receipt_present": %s,\n' "$RECEIPT_PRESENT"
    printf '  "receipt_path": "%s",\n' "$(json_escape "$RECEIPT_DISPLAY_PATH")"
    printf '  "recipe_share_url": "%s"\n' "$(json_escape "$RECIPE_URL")"
    printf '}\n'
    exit 0
fi

echo "============================================================"
echo " GoForLinux System Health Report (gfl-doctor)"
echo "============================================================"
echo " OS / Kernel       : ${OS_NAME} (${KERNEL_VER})"
echo " Profile / Locale  : region=${GFL_REGION:-n/a} | locale=${GFL_LOCALE:-${LANG:-n/a}} | ime=${GFL_IME:-none}"
echo " Firmware / Boot   : SecureBoot=${SB_STATE} | RTC=${RTC_MODE} | WindowsEFI=${WIN_EFI}"
echo " GPU / Gaming      : ${GPU_INFO:-n/a} | vm.max_map_count=${MAX_MAP:-65530} | gamemode_group=${GAMEMODE_MEMBER}"
echo " Dev / Containers  : toolchain=${DEV_TOOLCHAIN_BOOL} | container=${CONTAINER_RT} (ready=${CONTAINER_READY}) | sshd=${SSH_SERVER_BOOL} (keys=${SSH_KEYS_COUNT})"
echo " Provisioning      : native=${NATIVE_DONE} | firstboot=${FIRSTBOOT_DONE} | flatpaks=${FLATPAK_INSTALLED}"
if [ "$FAILED_COUNT" -gt 0 ]; then
    echo " Pending / Failed  : ${FAILED_COUNT} item(s) -> ${FAILED_ITEMS}"
    echo " Action            : Connect to Wi-Fi and run: sudo bash ${GFL_LIB_DIR}/provision.sh retry"
elif [ "$NATIVE_DONE" = "true" ]; then
    echo " Status            : [OK] All GoForLinux provisioning steps are healthy."
else
    echo " Status            : [IN PROGRESS] Background provisioning has not completed yet."
fi
if [ "$NVIDIA_MOK_PENDING" = "true" ] || { [ "${GFL_FAMILY:-}" = "fedora" ] &&
    [ "$SB_STATE" = "enabled" ] &&
    printf '%s' "${GPU_INFO:-}" | grep -qi 'nvidia' && ! command -v nvidia-smi >/dev/null 2>&1; }; then
    echo " NVIDIA Tip        : Secure Boot is ON. Run 'gfl-setup-nvidia-mok' to enroll MOK & enable NVIDIA driver."
fi
if [ "${GFL_GAMING:-0}" = 1 ] && [ "$WIN_EFI" = "present" ]; then
    echo " Steam NTFS Tip    : Sharing a Windows NTFS Steam drive? Run 'gfl-ntfs-steam-helper --interactive' first."
fi
if [ "$RECEIPT_PRESENT" = "true" ]; then
    echo " Setup Receipt QR  : xdg-open ${RECEIPT_DISPLAY_PATH}"
fi
echo " Clone Recipe URL  : ${RECIPE_URL}"
echo "============================================================"
