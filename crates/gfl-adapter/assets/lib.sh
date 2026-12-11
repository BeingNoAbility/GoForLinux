#!/usr/bin/env bash
# GoForLinux provisioning library (sourced by provision.sh; never executed directly).
#
# Design rules:
#   * Every network operation has a connect timeout AND a low-speed abort, and walks an
#     ordered mirror chain (fastest first, official last) produced by the Windows-side
#     speed test. Nothing may block an installation forever.
#   * Every step is idempotent and records a marker, so the first-boot service and the
#     "Retry" shortcut can safely re-run whatever did not complete during installation.

GFL_LIB_DIR=${GFL_LIB_DIR:-/usr/local/lib/goforlinux}
GFL_STATE_DIR=${GFL_STATE_DIR:-/var/lib/goforlinux}
GFL_LOG=${GFL_LOG:-/var/log/goforlinux.log}

gfl_log() {
    local msg
    msg="$(date '+%F %T') [goforlinux] $*"
    printf '%s\n' "$msg" >>"$GFL_LOG" 2>/dev/null || true
    printf '%s\n' "$msg" >&2
}

# Show a friendly message on the boot splash (if Plymouth is running) and log it.
gfl_progress() {
    gfl_log "$*"
    if command -v plymouth >/dev/null 2>&1 && plymouth --ping 2>/dev/null; then
        plymouth display-message --text="GoForLinux: $*" 2>/dev/null || true
    fi
}

gfl_mark() {
    mkdir -p "$GFL_STATE_DIR"
    : >"$GFL_STATE_DIR/$1.done"
}

gfl_is_done() {
    [ -e "$GFL_STATE_DIR/$1.done" ]
}

# Record a failed item (shown by the "Finish GoForLinux Setup" shortcut).
gfl_fail() {
    mkdir -p "$GFL_STATE_DIR"
    grep -qxF "$1" "$GFL_STATE_DIR/failed" 2>/dev/null || printf '%s\n' "$1" >>"$GFL_STATE_DIR/failed"
    gfl_log "FAILED: $1"
}

gfl_clear_failure() {
    [ -f "$GFL_STATE_DIR/failed" ] || return 0
    grep -vxF "$1" "$GFL_STATE_DIR/failed" >"$GFL_STATE_DIR/failed.tmp" 2>/dev/null || true
    mv -f "$GFL_STATE_DIR/failed.tmp" "$GFL_STATE_DIR/failed"
}

gfl_has_failures() {
    [ -s "$GFL_STATE_DIR/failed" ]
}

# Run a named step once: gfl_step <marker> <description> <function> [args...]
gfl_step() {
    local marker=$1 desc=$2
    shift 2
    if gfl_is_done "step-$marker"; then
        gfl_log "skip (already done): $desc"
        return 0
    fi
    gfl_progress "$desc"
    if "$@"; then
        gfl_mark "step-$marker"
        gfl_clear_failure "step:$marker"
        return 0
    fi
    gfl_fail "step:$marker"
    return 1
}

gfl_retry() {
    local n=$1 i
    shift
    for ((i = 1; i <= n; i++)); do
        "$@" && return 0
        gfl_log "attempt $i/$n failed: $*"
        sleep $((i * 3))
    done
    return 1
}

# Probe a URL quickly (first byte only).
gfl_probe() {
    command -v curl >/dev/null 2>&1 || return 0
    curl -fsSL --connect-timeout 5 --max-time 12 -r 0-0 -o /dev/null "$1" 2>/dev/null
}

# gfl_download <url> <dest> [sha256]  (low-speed abort: < 30 KiB/s for 20 s)
gfl_download() {
    local url=$1 dest=$2 sha=${3:-}
    if command -v curl >/dev/null 2>&1; then
        curl -fL --retry 2 --connect-timeout 10 --speed-limit 30720 --speed-time 20 \
            -o "$dest" "$url" 2>>"$GFL_LOG" || return 1
    elif command -v wget >/dev/null 2>&1; then
        wget -q --tries=2 --timeout=20 -O "$dest" "$url" 2>>"$GFL_LOG" || return 1
    else
        gfl_log "neither curl nor wget available"
        return 1
    fi
    if [ -n "$sha" ]; then
        if ! printf '%s  %s\n' "$sha" "$dest" | sha256sum -c --quiet - >/dev/null 2>&1; then
            gfl_log "checksum mismatch for $url"
            rm -f "$dest"
            return 1
        fi
    fi
    return 0
}

# Wait (bounded) for NetworkManager to report connectivity.
gfl_wait_network() {
    local secs=${1:-25}
    if command -v nm-online >/dev/null 2>&1; then
        nm-online -q -t "$secs" && return 0
    fi
    [ -n "${GFL_PKG_MIRRORS[0]:-}" ] && gfl_probe "${GFL_PKG_MIRRORS[0]}" && return 0
    return 1
}

gfl_has_gpu_vendor() {
    command -v lspci >/dev/null 2>&1 || return 1
    lspci -nn 2>/dev/null | grep -iE 'vga|3d|display' | grep -qiE "$1"
}

gfl_has_nvidia() { gfl_has_gpu_vendor 'nvidia'; }
gfl_has_amd_gpu() { gfl_has_gpu_vendor 'amd|ati|radeon'; }
gfl_has_intel_gpu() { gfl_has_gpu_vendor 'intel'; }

# 0 = Secure Boot explicitly disabled, 1 = enabled or unknown (be conservative).
gfl_secure_boot_disabled() {
    command -v mokutil >/dev/null 2>&1 || return 1
    mokutil --sb-state 2>/dev/null | grep -qi 'SecureBoot disabled'
}

gfl_apply_proxy() {
    if [ -n "${GFL_PROXY_HTTP:-}" ]; then
        export http_proxy="$GFL_PROXY_HTTP" HTTP_PROXY="$GFL_PROXY_HTTP"
    fi
    if [ -n "${GFL_PROXY_HTTPS:-}" ]; then
        export https_proxy="$GFL_PROXY_HTTPS" HTTPS_PROXY="$GFL_PROXY_HTTPS"
    fi
    if [ -n "${GFL_PROXY_HTTP:-}${GFL_PROXY_HTTPS:-}" ]; then
        export no_proxy="$GFL_NO_PROXY" NO_PROXY="$GFL_NO_PROXY"
    fi
}

gfl_user_home() {
    getent passwd "$GFL_USERNAME" | cut -d: -f6
}

# Write a file into the primary user's home (and /etc/skel), owned by the user.
gfl_write_user_file() {
    local rel=$1 content=$2 home
    mkdir -p "/etc/skel/$(dirname "$rel")"
    printf '%s\n' "$content" >"/etc/skel/$rel"
    home=$(gfl_user_home)
    if [ -n "$home" ] && [ -d "$home" ]; then
        mkdir -p "$home/$(dirname "$rel")"
        printf '%s\n' "$content" >"$home/$rel"
        chown -R "$GFL_USERNAME:" "$home/$(dirname "$rel")" 2>/dev/null || true
        chown "$GFL_USERNAME:" "$home/$rel" 2>/dev/null || true
    fi
}

# Install the systemd unit that finishes setup before the first login screen.
gfl_register_firstboot() {
    local unit=/etc/systemd/system/gfl-firstboot.service
    install -m 0644 "$GFL_LIB_DIR/gfl-firstboot.service" "$unit"
    if command -v systemctl >/dev/null 2>&1; then
        systemctl enable gfl-firstboot.service 2>>"$GFL_LOG" && return 0
    fi
    mkdir -p /etc/systemd/system/multi-user.target.wants
    ln -sf "$unit" /etc/systemd/system/multi-user.target.wants/gfl-firstboot.service
}

gfl_unregister_firstboot() {
    systemctl disable gfl-firstboot.service 2>/dev/null || true
    rm -f /etc/systemd/system/multi-user.target.wants/gfl-firstboot.service \
        /etc/systemd/system/gfl-firstboot.service
    systemctl daemon-reload 2>/dev/null || true
}

# Desktop entry that lets the user finish anything that failed (e.g. no network).
gfl_install_retry_shortcut() {
    local entry
    entry="[Desktop Entry]
Type=Application
Name=Finish GoForLinux Setup
Comment=Install the apps that could not be installed yet (needs internet)
Exec=pkexec /usr/bin/bash $GFL_LIB_DIR/provision.sh retry
Icon=system-software-install
Terminal=true
Categories=System;"
    printf '%s\n' "$entry" >/usr/share/applications/goforlinux-retry.desktop
    local home
    home=$(gfl_user_home)
    if [ -n "$home" ] && [ -d "$home" ]; then
        mkdir -p "$home/Desktop"
        printf '%s\n' "$entry" >"$home/Desktop/goforlinux-retry.desktop"
        chmod 0755 "$home/Desktop/goforlinux-retry.desktop"
        chown -R "$GFL_USERNAME:" "$home/Desktop" 2>/dev/null || true
    fi
}

gfl_remove_retry_shortcut() {
    local home
    rm -f /usr/share/applications/goforlinux-retry.desktop
    home=$(gfl_user_home)
    [ -n "$home" ] && rm -f "$home/Desktop/goforlinux-retry.desktop"
}

# ---------------------------------------------------------------------------
# Flathub (shared by all distros)
# ---------------------------------------------------------------------------
GFL_FLATHUB_IDX=0

gfl_flathub_pick_mirror() {
    local start=$1 i m
    for ((i = start; i < ${#GFL_FLATHUB_MIRRORS[@]}; i++)); do
        m=${GFL_FLATHUB_MIRRORS[$i]}
        if gfl_probe "${m%/}/summary.idx"; then
            if flatpak remote-modify --system --url="$m" flathub 2>>"$GFL_LOG"; then
                GFL_FLATHUB_IDX=$i
                gfl_log "Flathub mirror: $m"
                return 0
            fi
        else
            gfl_log "Flathub mirror unreachable: $m"
        fi
    done
    return 1
}

gfl_flathub_remote() {
    # The official .flatpakrepo (with Flathub's GPG key) is shipped locally, so a mirror
    # can serve content but can never forge it.
    flatpak remote-add --system --if-not-exists flathub "$GFL_LIB_DIR/flathub.flatpakrepo" 2>>"$GFL_LOG" || return 1
    flatpak remote-modify --system --enable flathub 2>/dev/null || true
    flatpak remote-modify --system --no-filter flathub 2>/dev/null || true
    gfl_flathub_pick_mirror 0
}

gfl_flatpak_install() {
    local id=$1
    timeout 240 flatpak install --system -y --noninteractive flathub "$id" >>"$GFL_LOG" 2>&1 && return 0
    if gfl_flathub_pick_mirror $((GFL_FLATHUB_IDX + 1)); then
        timeout 240 flatpak install --system -y --noninteractive flathub "$id" >>"$GFL_LOG" 2>&1 && return 0
    fi
    return 1
}

# gfl_flatpak_stage <deadline-epoch> <id>...
gfl_flatpak_stage() {
    local deadline=$1 total i=0 id
    shift
    total=$#
    [ "$total" -gt 0 ] || return 0
    if ! command -v flatpak >/dev/null 2>&1; then
        gfl_flatpak_base || true
    fi
    if ! command -v flatpak >/dev/null 2>&1 || ! gfl_flathub_remote; then
        for id in "$@"; do gfl_fail "flatpak:$id"; done
        return 1
    fi
    for id in "$@"; do
        i=$((i + 1))
        if flatpak info --system "$id" >/dev/null 2>&1; then
            gfl_clear_failure "flatpak:$id"
            continue
        fi
        if [ "$(date +%s)" -ge "$deadline" ]; then
            gfl_log "time budget exhausted; deferring $id"
            gfl_fail "flatpak:$id"
            continue
        fi
        gfl_progress "Preparing your apps ($i/$total): $id"
        if gfl_flatpak_install "$id"; then
            gfl_clear_failure "flatpak:$id"
        else
            gfl_fail "flatpak:$id"
        fi
    done
    return 0
}
