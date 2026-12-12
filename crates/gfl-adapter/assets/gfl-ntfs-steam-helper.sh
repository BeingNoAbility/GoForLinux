#!/usr/bin/env bash
# GoForLinux Windows NTFS Steam Library Proton Compatibility & Persistent Auto-Mount Helper.
# Safely redirects `<ntfs-mount>/steamapps/compatdata` and `<ntfs-mount>/steamapps/shadercache`
# to native Linux directories under `~/.local/share/Steam/` and optionally configures a safe,
# boot-resilient `/etc/fstab` (`ntfs3`, `nofail,windows_names`) rule so Steam finds your shared
# Windows game library immediately on every boot without opening a file manager first.
set -euo pipefail

usage() {
    cat <<'EOF'
Usage:
  gfl-ntfs-steam-helper <path-to-mounted-SteamLibrary>
  gfl-ntfs-steam-helper --interactive
  gfl-ntfs-steam-helper --print-fstab <path-to-mounted-SteamLibrary>
  gfl-ntfs-steam-helper --setup-fstab <path-to-mounted-SteamLibrary>

Example:
  gfl-ntfs-steam-helper /run/media/$USER/Games/SteamLibrary

What this does safely (never formats or modifies game files):
  1. Rejects root / sudo invocation for Proton prefix setup so files stay owned by your user.
  2. Verifies the target SteamLibrary/steamapps folder is mounted and writable
     (detecting Windows Fast Startup / hibernation locks early).
  3. Creates ~/.local/share/Steam/ntfs-compatdata/<library-id> and ntfs-shadercache/<library-id>
     on your Linux filesystem and symlinks compatdata + shadercache.
  4. Optionally generates or installs a safe `/etc/fstab` auto-mount entry using kernel `ntfs3`
     with `uid=...,gid=...,umask=022,iocharset=utf8,windows_names,nofail,x-gvfs-show` so an
     unplugged or hibernated drive can NEVER block Linux boot (`nofail`).
EOF
}

# Internal root-only subcommand invoked via pkexec/sudo ONLY for idempotent /etc/fstab registration.
apply_fstab_as_root() {
    local uuid=$1 mount_point=$2 target_uid=$3 target_gid=$4
    local fstab_file=${GFL_FSTAB_PATH:-/etc/fstab}
    if [[ ! "$uuid" =~ ^[A-Fa-f0-9-]+$ ]]; then
        echo "error: Refusing invalid NTFS filesystem UUID '$uuid'." >&2
        exit 1
    fi
    if [[ ! "$mount_point" =~ ^/mnt/windows-games-[A-Za-z0-9_-]+$ ]]; then
        echo "error: Refusing unexpected mount point '$mount_point'." >&2
        exit 1
    fi
    if [[ ! "$target_uid" =~ ^[0-9]+$ ]] || [[ ! "$target_gid" =~ ^[0-9]+$ ]]; then
        echo "error: Invalid target UID/GID ($target_uid:$target_gid)." >&2
        exit 1
    fi

    mkdir -p "${GFL_MNT_ROOT_PREFIX:-}${mount_point}"
    mkdir -p "$(dirname "$fstab_file")"
    touch "$fstab_file"

    if grep -qE "^[[:space:]]*UUID=${uuid}([[:space:]]|$)" "$fstab_file" 2>/dev/null; then
        echo "[OK] UUID=${uuid} is already present in $fstab_file (no duplicate added)."
    else
        cp -a "$fstab_file" "${fstab_file}.gfl.bak" 2>/dev/null || true
        {
            echo ""
            echo "# Managed by GoForLinux (gfl-ntfs-steam-helper): shared Windows NTFS game drive (nofail prevents boot hang)"
            echo "UUID=${uuid} ${mount_point} ntfs3 uid=${target_uid},gid=${target_gid},umask=022,iocharset=utf8,windows_names,nofail,x-gvfs-show 0 0"
        } >>"$fstab_file"
        echo "[OK] Added persistent ntfs3 auto-mount for UUID=${uuid} at ${mount_point} in $fstab_file."
    fi

    if [ "${GFL_SKIP_MOUNT_APPLY:-0}" != 1 ] && command -v systemctl >/dev/null 2>&1; then
        systemctl daemon-reload 2>/dev/null || true
    fi
    echo "[OK] Reboot (or unmount the temporary file-manager mount and run 'sudo mount ${mount_point}') to activate ${mount_point}."
}

if [ "${1:-}" = "--internal-apply-fstab" ]; then
    shift
    if [ "${GFL_ALLOW_ROOT_FOR_TEST:-0}" != 1 ] && [ "${EUID:-$(id -u)}" -ne 0 ]; then
        echo "error: --internal-apply-fstab must be executed via pkexec or sudo." >&2
        exit 1
    fi
    apply_fstab_as_root "${1:-}" "${2:-}" "${3:-}" "${4:-}"
    exit 0
fi

if [ "${1:-}" = "" ] || [ "${1:-}" = "-h" ] || [ "${1:-}" = "--help" ]; then
    usage
    exit 0
fi

MODE="link"
INTERACTIVE=0
RAW_INPUT=${1:-}
case "$RAW_INPUT" in
--interactive)
    INTERACTIVE=1
    RAW_INPUT=""
    ;;
--print-fstab)
    MODE="print-fstab"
    RAW_INPUT=${2:-}
    ;;
--setup-fstab)
    MODE="setup-fstab"
    RAW_INPUT=${2:-}
    ;;
esac

if [ "${GFL_ALLOW_ROOT_FOR_TEST:-0}" != 1 ] &&
    { [ "${EUID:-$(id -u)}" -eq 0 ] || [ -n "${SUDO_USER:-}" ]; }; then
    echo "error: Do NOT run gfl-ntfs-steam-helper with sudo or as root!" >&2
    echo "       Steam runs as your normal user and Proton prefixes belong in your user home directory." >&2
    echo "       (When --setup-fstab needs root to update /etc/fstab, it elevates safely on its own.)" >&2
    exit 1
fi

USER_UID=$(id -u)
USER_GID=$(id -g)

# Resolve backing block device, fs type, and NTFS UUID for a mounted path (supports test overrides).
resolve_ntfs_volume_info() {
    local target_path=$1 src="" fstype="" uuid=""
    if [ -n "${GFL_TEST_NTFS_UUID:-}" ]; then
        printf '%s|%s|%s\n' "${GFL_TEST_NTFS_DEV:-/dev/nvme0n1p4}" "${GFL_TEST_NTFS_FSTYPE:-ntfs3}" "$GFL_TEST_NTFS_UUID"
        return 0
    fi
    if command -v findmnt >/dev/null 2>&1; then
        src=$(findmnt -no SOURCE -T "$target_path" 2>/dev/null | head -n 1 || true)
        fstype=$(findmnt -no FSTYPE -T "$target_path" 2>/dev/null | head -n 1 || true)
    fi
    if [ -n "$src" ] && command -v blkid >/dev/null 2>&1; then
        uuid=$(blkid -s UUID -o value "$src" 2>/dev/null | head -n 1 || true)
    fi
    if [ -z "$uuid" ] && [ -n "$src" ] && command -v lsblk >/dev/null 2>&1; then
        uuid=$(lsblk -no UUID "$src" 2>/dev/null | head -n 1 | tr -d ' \t\n' || true)
    fi
    printf '%s|%s|%s\n' "$src" "$fstype" "$uuid"
}

build_fstab_plan() {
    local target_path=$1 info src fstype uuid short_id mount_point
    info=$(resolve_ntfs_volume_info "$target_path")
    IFS='|' read -r src fstype uuid <<<"$info"
    local fstype_lower
    fstype_lower=$(printf '%s' "$fstype" | tr '[:upper:]' '[:lower:]')
    case "$fstype_lower" in
    ntfs | ntfs3 | ntfs-3g | fuseblk) ;;
    "")
        echo "error: Could not detect filesystem type for '$target_path' (is findmnt installed?)." >&2
        return 1
        ;;
    *)
        echo "error: '$target_path' is on '${fstype}', not a Windows NTFS volume (no ntfs3 fstab rule needed)." >&2
        return 1
        ;;
    esac
    if [[ ! "$uuid" =~ ^[A-Fa-f0-9-]+$ ]]; then
        echo "error: Could not read a valid NTFS UUID for '${src:-$target_path}'." >&2
        return 1
    fi
    short_id=$(printf '%s' "$uuid" | tr '[:upper:]' '[:lower:]' | tr -cd 'a-f0-9' | cut -c 1-8)
    [ -n "$short_id" ] || short_id="games"
    mount_point="/mnt/windows-games-${short_id}"
    printf '%s|%s|%s\n' "$uuid" "$mount_point" \
        "UUID=${uuid} ${mount_point} ntfs3 uid=${USER_UID},gid=${USER_GID},umask=022,iocharset=utf8,windows_names,nofail,x-gvfs-show 0 0"
}

run_elevated_fstab_apply() {
    local uuid=$1 mount_point=$2
    if [ "${GFL_ALLOW_ROOT_FOR_TEST:-0}" = 1 ]; then
        apply_fstab_as_root "$uuid" "$mount_point" "$USER_UID" "$USER_GID"
        return $?
    fi
    if command -v pkexec >/dev/null 2>&1 && [ -n "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ]; then
        pkexec /usr/bin/bash "$0" --internal-apply-fstab "$uuid" "$mount_point" "$USER_UID" "$USER_GID"
    else
        sudo /usr/bin/bash "$0" --internal-apply-fstab "$uuid" "$mount_point" "$USER_UID" "$USER_GID"
    fi
}

if [ "$INTERACTIVE" = 1 ]; then
    echo "============================================================"
    echo " GoForLinux — Windows NTFS Steam Library Helper"
    echo " 共享 Windows NTFS 分区 Steam 游戏库一键兼容与自动挂载向导"
    echo "============================================================"
    candidates=()
    for root in "/run/media/${USER:-}" "/media/${USER:-}" /mnt; do
        [ -d "$root" ] || continue
        for sub in "$root"/* "$root"; do
            [ -d "$sub" ] || continue
            if [ -d "$sub/SteamLibrary/steamapps" ]; then
                candidates+=("$sub/SteamLibrary")
            elif [ -d "$sub/steamapps" ]; then
                candidates+=("$sub")
            fi
        done
    done
    if [ "${#candidates[@]}" -gt 0 ]; then
        echo "Detected mounted SteamLibrary folder(s) / 已自动发现已挂载的 SteamLibrary："
        for idx in "${!candidates[@]}"; do
            echo "  [$((idx + 1))] ${candidates[$idx]}"
        done
        echo
        read -r -p "Enter number [1] or paste full SteamLibrary path / 输入序号(默认1)或粘贴路径: " choice || true
        if [ -z "${choice:-}" ]; then
            RAW_INPUT=${candidates[0]}
        elif [[ "$choice" =~ ^[0-9]+$ ]] && [ "$choice" -ge 1 ] && [ "$choice" -le "${#candidates[@]}" ]; then
            RAW_INPUT=${candidates[$((choice - 1))]}
        else
            RAW_INPUT=$choice
        fi
    else
        echo "Tip: Open your file manager (Dolphin / Files) and click your Windows game drive once to mount it."
        echo "提示：请先在文件管理器左侧点击一次存放 Steam 游戏的 Windows 分区完成挂载。"
        echo
        read -r -p "Paste mounted SteamLibrary path / 请粘贴 SteamLibrary 挂载路径: " RAW_INPUT || true
    fi
fi

pause_if_interactive() {
    if [ "$INTERACTIVE" = 1 ]; then
        echo
        read -r -p "Press Enter to close / 按回车键关闭..." _ || true
    fi
}

LIB_PATH=${RAW_INPUT%/}
if [ -z "$LIB_PATH" ]; then
    echo "error: No SteamLibrary path provided." >&2
    pause_if_interactive
    exit 1
fi

if [ -d "$LIB_PATH/SteamLibrary/steamapps" ] && [ ! -d "$LIB_PATH/steamapps" ]; then
    LIB_PATH="$LIB_PATH/SteamLibrary"
fi

STEAMAPPS="$LIB_PATH/steamapps"
if [ ! -d "$STEAMAPPS" ]; then
    echo "error: '$STEAMAPPS' not found. Pass the mounted SteamLibrary folder containing 'steamapps/'." >&2
    pause_if_interactive
    exit 1
fi

if [ "$MODE" = "print-fstab" ]; then
    plan=$(build_fstab_plan "$STEAMAPPS")
    IFS='|' read -r _uuid _mp fstab_line <<<"$plan"
    printf '%s\n' "$fstab_line"
    exit 0
fi

PROBE_FILE="$STEAMAPPS/.gfl-write-test.$$"
if ! (: >"$PROBE_FILE") 2>/dev/null; then
    echo "error: '$STEAMAPPS' is read-only or locked by Windows Fast Startup (hibernation)." >&2
    echo "tip: Boot into Windows once, hold Shift while clicking Restart (or disable Fast Startup), then retry." >&2
    pause_if_interactive
    exit 1
fi
rm -f "$PROBE_FILE"

LINUX_COMPAT_BASE="${GFL_LINUX_COMPAT_BASE:-${HOME}/.local/share/Steam/ntfs-compatdata}"
LINUX_SHADER_BASE="${GFL_LINUX_SHADER_BASE:-${HOME}/.local/share/Steam/ntfs-shadercache}"
SLUG=$(printf '%s' "$STEAMAPPS" | tr -c 'A-Za-z0-9._-' '_' | sed 's/^_//;s/_$//')

link_steam_subdir() {
    local subdir=$1 target_dir=$2
    local path="$STEAMAPPS/$subdir"
    mkdir -p "$target_dir"

    if [ -L "$path" ]; then
        echo "[OK] '$path' is already symlinked -> $(readlink "$path")"
        return 0
    fi

    if [ -d "$path" ]; then
        if [ -n "$(ls -A "$path" 2>/dev/null || true)" ]; then
            echo "Migrating existing '$subdir' data from '$path' -> '$target_dir'..."
            cp -a "$path/." "$target_dir/"
        fi
        mv "$path" "${path}.gfl-ntfs-backup.$(date +%s)"
    fi

    if ! ln -s "$target_dir" "$path"; then
        echo "error: Failed to create symlink at '$path'. Ensure the NTFS volume is mounted with ntfs3 / ntfs-3g." >&2
        return 1
    fi
    echo "[OK] Linked '$path' -> '$target_dir'."
    return 0
}

if ! link_steam_subdir "compatdata" "$LINUX_COMPAT_BASE/$SLUG" ||
    ! link_steam_subdir "shadercache" "$LINUX_SHADER_BASE/$SLUG"; then
    pause_if_interactive
    exit 1
fi

if [ "$MODE" = "setup-fstab" ]; then
    plan=$(build_fstab_plan "$STEAMAPPS")
    IFS='|' read -r uuid mp fstab_line <<<"$plan"
    echo "Configuring boot-time auto-mount ($fstab_line)..."
    run_elevated_fstab_apply "$uuid" "$mp"
elif [ "$INTERACTIVE" = 1 ]; then
    if plan=$(build_fstab_plan "$STEAMAPPS" 2>/dev/null); then
        IFS='|' read -r uuid mp fstab_line <<<"$plan"
        echo
        echo "Optional: Auto-mount this Windows NTFS drive at '${mp}' on every boot (with 'nofail' safety)"
        echo "so Steam always finds your library immediately without clicking Dolphin/Files first?"
        echo "可选：是否将该 NTFS 游戏分区写入 /etc/fstab 开机自动挂载到 '${mp}'（带 nofail 防卡开机保护），避免每次开 Steam 前都要先点开文件管理器挂载？"
        read -r -p "Enable boot-time auto-mount? / 开启开机自动挂载？ [y/N]: " ans || true
        case "${ans:-}" in
        y | Y | yes | YES)
            run_elevated_fstab_apply "$uuid" "$mp" || true
            ;;
        esac
    fi
fi

echo "You can now add '$LIB_PATH' in Steam -> Settings -> Storage and launch Proton games safely!"
pause_if_interactive
