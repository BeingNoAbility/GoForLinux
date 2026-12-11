#!/usr/bin/env bash
# GoForLinux Windows NTFS Steam Library Proton Compatibility Helper.
# Safely redirects `<ntfs-mount>/steamapps/compatdata` to a native Linux directory
# under `~/.local/share/Steam/ntfs-compatdata/<slug>` so Steam Proton games run from
# existing Windows NTFS drives without colon-symlink (`dosdevices/c:`) crashes.
set -euo pipefail

usage() {
    cat <<'EOF'
Usage: gfl-ntfs-steam-helper <path-to-mounted-SteamLibrary>

Example:
  gfl-ntfs-steam-helper /run/media/$USER/Games/SteamLibrary

What this does safely (never formats or modifies game files):
  1. Verifies the target SteamLibrary/steamapps folder is mounted and writable
     (detecting Windows Fast Startup / hibernation locks early).
  2. Creates ~/.local/share/Steam/ntfs-compatdata/<library-id> on your Linux filesystem.
  3. Links <SteamLibrary>/steamapps/compatdata -> that Linux directory so Proton
     prefixes have full POSIX permissions and symlink support.
EOF
}

if [ "${1:-}" = "" ] || [ "${1:-}" = "-h" ] || [ "${1:-}" = "--help" ]; then
    usage
    exit 0
fi

LIB_PATH=${1%/}
if [ -d "$LIB_PATH/SteamLibrary/steamapps" ] && [ ! -d "$LIB_PATH/steamapps" ]; then
    LIB_PATH="$LIB_PATH/SteamLibrary"
fi

STEAMAPPS="$LIB_PATH/steamapps"
if [ ! -d "$STEAMAPPS" ]; then
    echo "error: '$STEAMAPPS' not found. Pass the mounted SteamLibrary folder containing 'steamapps/'." >&2
    exit 1
fi

PROBE_FILE="$STEAMAPPS/.gfl-write-test.$$"
if ! (: >"$PROBE_FILE") 2>/dev/null; then
    echo "error: '$STEAMAPPS' is read-only or locked by Windows Fast Startup (hibernation)." >&2
    echo "tip: Boot into Windows once, hold Shift while clicking Restart (or disable Fast Startup), then retry." >&2
    exit 1
fi
rm -f "$PROBE_FILE"

LINUX_BASE="${GFL_LINUX_COMPAT_BASE:-${HOME}/.local/share/Steam/ntfs-compatdata}"
SLUG=$(printf '%s' "$STEAMAPPS" | tr -c 'A-Za-z0-9._-' '_' | sed 's/^_//;s/_$//')
TARGET_DIR="$LINUX_BASE/$SLUG"
mkdir -p "$TARGET_DIR"

COMPAT="$STEAMAPPS/compatdata"
if [ -L "$COMPAT" ]; then
    echo "[OK] '$COMPAT' is already symlinked -> $(readlink "$COMPAT")"
    exit 0
fi

if [ -d "$COMPAT" ]; then
    if [ -n "$(ls -A "$COMPAT" 2>/dev/null || true)" ]; then
        echo "Migrating existing Proton prefixes from '$COMPAT' -> '$TARGET_DIR'..."
        cp -a "$COMPAT/." "$TARGET_DIR/"
    fi
    mv "$COMPAT" "${COMPAT}.gfl-ntfs-backup.$(date +%s)"
fi

if ! ln -s "$TARGET_DIR" "$COMPAT"; then
    echo "error: Failed to create symlink at '$COMPAT'. Ensure the NTFS volume is mounted with ntfs3 / ntfs-3g." >&2
    exit 1
fi

echo "[OK] Linked '$COMPAT' -> '$TARGET_DIR'."
echo "You can now add '$LIB_PATH' in Steam -> Settings -> Storage and launch Proton games safely!"
