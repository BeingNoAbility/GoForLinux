#!/usr/bin/env bash
# GoForLinux Windows NTFS Steam Library Proton Compatibility Helper.
# Safely redirects `<ntfs-mount>/steamapps/compatdata` and `<ntfs-mount>/steamapps/shadercache`
# to native Linux directories under `~/.local/share/Steam/` so Steam Proton games run from
# existing Windows NTFS drives without colon-symlink (`dosdevices/c:`) or shader-cache crashes.
set -euo pipefail

usage() {
    cat <<'EOF'
Usage:
  gfl-ntfs-steam-helper <path-to-mounted-SteamLibrary>
  gfl-ntfs-steam-helper --interactive

Example:
  gfl-ntfs-steam-helper /run/media/$USER/Games/SteamLibrary

What this does safely (never formats or modifies game files):
  1. Rejects root / sudo invocation so Proton prefixes stay owned by your normal desktop user.
  2. Verifies the target SteamLibrary/steamapps folder is mounted and writable
     (detecting Windows Fast Startup / hibernation locks early).
  3. Creates ~/.local/share/Steam/ntfs-compatdata/<library-id> and ntfs-shadercache/<library-id>
     on your Linux filesystem.
  4. Links <SteamLibrary>/steamapps/compatdata and shadercache -> those Linux directories.
EOF
}

if [ "${1:-}" = "" ] || [ "${1:-}" = "-h" ] || [ "${1:-}" = "--help" ]; then
    usage
    exit 0
fi

if [ "${GFL_ALLOW_ROOT_FOR_TEST:-0}" != 1 ] &&
    { [ "${EUID:-$(id -u)}" -eq 0 ] || [ -n "${SUDO_USER:-}" ]; }; then
    echo "error: Do NOT run gfl-ntfs-steam-helper with sudo or as root!" >&2
    echo "       Steam runs as your normal user and Proton prefixes belong in your user home directory." >&2
    echo "tip  : Run directly without sudo: gfl-ntfs-steam-helper ${1:-/path/to/SteamLibrary}" >&2
    exit 1
fi

INTERACTIVE=0
RAW_INPUT=${1:-}
if [ "$RAW_INPUT" = "--interactive" ]; then
    INTERACTIVE=1
    echo "============================================================"
    echo " GoForLinux — Windows NTFS Steam Library Helper"
    echo " 共享 Windows NTFS 分区 Steam 游戏库一键兼容向导"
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

echo "You can now add '$LIB_PATH' in Steam -> Settings -> Storage and launch Proton games safely!"
pause_if_interactive
