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

# Detect HTML captive-portal login/interception bodies (leading BOM/whitespace + <!DOCTYPE html / <html).
gfl_is_html_snippet() {
    local sample=$1
    sample=${sample#$'\xef\xbb\xbf'}
    printf '%s' "$sample" | tr '\r\n\t' '   ' |
        grep -qiE '^[[:space:]]*(<!doctype[[:space:]]+html|<html([[:space:]>]|$))'
}

# Probe a URL quickly (streamed through `head -c 256` so `/tmp` is never filled if a server
# ignores `Range`, globbing disabled for IPv6 literal safety), rejecting hotel/campus captive
# portals that return 200 OK HTML login pages.
gfl_probe() {
    local url=$1 tmp sample curl_rc wget_rc byte_count
    if command -v curl >/dev/null 2>&1; then
        tmp=$(mktemp "${TMPDIR:-/tmp}/gfl-probe.XXXXXX") || return 1
        curl -g -fsSL --connect-timeout 5 --max-time 12 -r 0-255 "$url" 2>/dev/null | head -c 256 >"$tmp"
        curl_rc=${PIPESTATUS[0]}
        byte_count=$(wc -c <"$tmp" 2>/dev/null || echo 0)
        if { [ "$curl_rc" -ne 0 ] && [ "$curl_rc" -ne 23 ] && [ "$curl_rc" -ne 141 ]; } ||
            [ "${byte_count:-0}" -eq 0 ]; then
            : >"$tmp"
            curl -g -fsSL --connect-timeout 5 --max-time 12 "$url" 2>/dev/null | head -c 256 >"$tmp"
            curl_rc=${PIPESTATUS[0]}
            byte_count=$(wc -c <"$tmp" 2>/dev/null || echo 0)
        fi
        sample=$(head -c 256 "$tmp" 2>/dev/null | tr -d '\0')
        rm -f "$tmp"
        if [ "$curl_rc" -ne 0 ] &&
            { { [ "$curl_rc" -ne 23 ] && [ "$curl_rc" -ne 141 ]; } || [ "${byte_count:-0}" -eq 0 ]; }; then
            return 1
        fi
        if gfl_is_html_snippet "$sample"; then
            gfl_log "captive portal or unexpected HTML response detected while probing $url"
            return 1
        fi
        return 0
    fi
    if command -v wget >/dev/null 2>&1; then
        tmp=$(mktemp "${TMPDIR:-/tmp}/gfl-probe.XXXXXX") || return 1
        wget -q --tries=1 --timeout=10 -O - "$url" 2>/dev/null | head -c 256 >"$tmp"
        wget_rc=${PIPESTATUS[0]}
        byte_count=$(wc -c <"$tmp" 2>/dev/null || echo 0)
        sample=$(head -c 256 "$tmp" 2>/dev/null | tr -d '\0')
        rm -f "$tmp"
        if [ "$wget_rc" -ne 0 ] &&
            { { [ "$wget_rc" -ne 3 ] && [ "$wget_rc" -ne 141 ]; } || [ "${byte_count:-0}" -eq 0 ]; }; then
            return 1
        fi
        if gfl_is_html_snippet "$sample"; then
            gfl_log "captive portal or unexpected HTML response detected while probing $url"
            return 1
        fi
        return 0
    fi
    return 1
}

# gfl_download <url> <dest> [sha256]  (low-speed abort: < 30 KiB/s for 20 s + magic-byte check)
gfl_download() {
    local url=$1 dest=$2 sha=${3:-} magic
    if command -v curl >/dev/null 2>&1; then
        curl -g -fL --retry 2 --connect-timeout 10 --speed-limit 30720 --speed-time 20 \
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
    case "$dest" in
    *.deb)
        # Debian binary archive magic: `!<arch>\n` (21 3c 61 72 63 68 3e 0a).
        magic=$(od -An -t x1 -N 8 "$dest" 2>/dev/null | tr -d ' \t\n' | tr 'A-F' 'a-f')
        if [ "$magic" != "213c617263683e0a" ]; then
            gfl_log "invalid .deb magic bytes for $url (got '${magic:-empty}'; captive portal or corrupt body)"
            rm -f "$dest"
            return 1
        fi
        ;;
    *.rpm)
        # RPM lead magic: `ed ab ee db`.
        magic=$(od -An -t x1 -N 4 "$dest" 2>/dev/null | tr -d ' \t\n' | tr 'A-F' 'a-f')
        if [ "$magic" != "edabeedb" ]; then
            gfl_log "invalid .rpm magic bytes for $url (got '${magic:-empty}'; captive portal or corrupt body)"
            rm -f "$dest"
            return 1
        fi
        ;;
    esac
    return 0
}

# Align hardware RTC to local time and keep GRUB OS prober enabled in Safe Dual-Boot mode
# so rebooting back into Windows 10/11 never shifts the system clock by 8 hours.
gfl_dualboot_tuning() {
    local root_prefix=${GFL_ROOT_PREFIX:-}
    local adjtime="$root_prefix/etc/adjtime"
    local grub_def="$root_prefix/etc/default/grub"
    local grub_changed=0

    mkdir -p "$root_prefix/etc"
    if [ -z "$root_prefix" ] && ! gfl_in_chroot && [ "${GFL_SKIP_HOST_PROBES:-0}" != 1 ] &&
        command -v timedatectl >/dev/null 2>&1; then
        timedatectl set-local-rtc 1 --adjust-system-clock >>"$GFL_LOG" 2>&1 || true
    fi
    if [ ! -f "$adjtime" ]; then
        printf '0.0 0 0.0\n0\nLOCAL\n' >"$adjtime"
        chmod 0644 "$adjtime" 2>/dev/null || true
    elif grep -qx 'UTC' "$adjtime" 2>/dev/null; then
        sed -i 's/^UTC$/LOCAL/' "$adjtime"
    fi

    if [ -f "$grub_def" ]; then
        if grep -qE '^[#[:space:]]*GRUB_DISABLE_OS_PROBER=' "$grub_def"; then
            sed -i 's/^[#[:space:]]*GRUB_DISABLE_OS_PROBER=.*/GRUB_DISABLE_OS_PROBER=false/' "$grub_def"
            grub_changed=1
        else
            printf '\nGRUB_DISABLE_OS_PROBER=false\n' >>"$grub_def"
            grub_changed=1
        fi
        if grep -qE '^GRUB_TIMEOUT=["'"'"']?0["'"'"']?$' "$grub_def"; then
            sed -i 's/^GRUB_TIMEOUT=.*/GRUB_TIMEOUT=10/' "$grub_def"
            grub_changed=1
        fi
        if grep -qE '^GRUB_TIMEOUT_STYLE=["'"'"']?hidden["'"'"']?$' "$grub_def"; then
            sed -i 's/^GRUB_TIMEOUT_STYLE=.*/GRUB_TIMEOUT_STYLE=menu/' "$grub_def"
            grub_changed=1
        fi
        if [ "$grub_changed" = 1 ] && [ -z "$root_prefix" ] && ! gfl_in_chroot &&
            [ "${GFL_SKIP_HOST_PROBES:-0}" != 1 ]; then
            if command -v update-grub >/dev/null 2>&1; then
                update-grub >>"$GFL_LOG" 2>&1 || true
            elif command -v grub2-mkconfig >/dev/null 2>&1 && [ -d /boot/grub2 ]; then
                grub2-mkconfig -o /boot/grub2/grub.cfg >>"$GFL_LOG" 2>&1 || true
            fi
        fi
    fi
    return 0
}

# Infer ISO-3166-1 alpha-2 country code from GFL_REGION or GFL_LOCALE and set Wi-Fi regdom
# so 5 GHz / Channel 12-13 / 6 GHz APs associate reliably on first boot.
gfl_apply_wifi_regdom() {
    local cc="" loc terr
    case "${GFL_REGION:-}" in
    cn | CN) cc="CN" ;;
    jp | JP) cc="JP" ;;
    kr | KR) cc="KR" ;;
    esac
    if [ -z "$cc" ] && [ -n "${GFL_LOCALE:-}" ]; then
        loc=${GFL_LOCALE%%.*}
        loc=${loc%%@*}
        if [[ "$loc" == *_* ]]; then
            terr=${loc#*_}
            terr=${terr^^}
            if [[ "$terr" =~ ^[A-Z]{2}$ ]]; then
                cc="$terr"
            fi
        fi
    fi
    if [[ "$cc" =~ ^[A-Z]{2}$ ]] && [ "$cc" != "00" ]; then
        if command -v iw >/dev/null 2>&1; then
            gfl_log "setting Wi-Fi regulatory domain hint: $cc"
            iw reg set "$cc" 2>/dev/null || true
        fi
    fi
}

# Wait (bounded) for NetworkManager or a concrete repository metadata probe to report connectivity.
gfl_wait_network() {
    local secs=${1:-25} probe_url=""
    if command -v nm-online >/dev/null 2>&1; then
        nm-online -q -t "$secs" && return 0
    fi
    if [ -n "${GFL_FLATHUB_MIRRORS[0]:-}" ]; then
        probe_url="${GFL_FLATHUB_MIRRORS[0]%/}/summary.idx"
    elif [ -n "${GFL_PKG_MIRRORS[0]:-}" ] && [ -n "${GFL_UBUNTU_CODENAME:-}" ]; then
        probe_url="${GFL_PKG_MIRRORS[0]%/}/dists/${GFL_UBUNTU_CODENAME}/InRelease"
    elif [ -n "${GFL_PKG_MIRRORS[0]:-}" ] && [ -n "${GFL_FEDORA_VERSION:-}" ]; then
        probe_url="${GFL_PKG_MIRRORS[0]%/}/releases/${GFL_FEDORA_VERSION}/Everything/x86_64/os/repodata/repomd.xml"
    fi
    if [ -n "$probe_url" ] && { command -v curl >/dev/null 2>&1 || command -v wget >/dev/null 2>&1; }; then
        gfl_probe "$probe_url" && return 0
    fi
    return 1
}

gfl_has_gpu_vendor() {
    command -v lspci >/dev/null 2>&1 || return 1
    lspci -nn 2>/dev/null | grep -iE 'vga|3d|display' | grep -qiE "$1"
}

gfl_has_nvidia() { gfl_has_gpu_vendor 'nvidia'; }
gfl_has_amd_gpu() { gfl_has_gpu_vendor 'amd|ati|radeon'; }
gfl_has_intel_gpu() { gfl_has_gpu_vendor 'intel'; }

# Detect whether we are running inside an installer chroot (e.g. Anaconda %post / curtin in-target).
gfl_in_chroot() {
    if [ -n "${GFL_FORCE_IN_CHROOT:-}" ]; then
        [ "$GFL_FORCE_IN_CHROOT" = 1 ]
        return $?
    fi
    if command -v systemd-detect-virt >/dev/null 2>&1 && systemd-detect-virt --chroot >/dev/null 2>&1; then
        return 0
    fi
    local root_id init_id
    root_id=$(stat -c '%d:%i' / 2>/dev/null || true)
    init_id=$(stat -c '%d:%i' /proc/1/root/. 2>/dev/null || true)
    if [ -n "$root_id" ] && [ -n "$init_id" ] && [ "$root_id" != "$init_id" ]; then
        return 0
    fi
    return 1
}

# Echo "disabled", "enabled", or "unknown" (e.g. inside %post chroot where efivars is unmounted).
gfl_secure_boot_state() {
    local efi_dir=${GFL_SYS_EFI_DIR:-/sys/firmware/efi}
    local sb_var="$efi_dir/efivars/SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c"
    local size val mok_out

    if [ -r "$sb_var" ]; then
        size=$(wc -c <"$sb_var" 2>/dev/null || echo 0)
        if [ "${size:-0}" -ge 5 ]; then
            val=$(od -An -t u1 -j 4 -N 1 "$sb_var" 2>/dev/null | tr -d ' \t\n')
            case "$val" in
            0)
                printf 'disabled\n'
                return 0
                ;;
            1)
                printf 'enabled\n'
                return 0
                ;;
            esac
        fi
    fi

    if command -v mokutil >/dev/null 2>&1; then
        mok_out=$(mokutil --sb-state 2>/dev/null || true)
        if printf '%s\n' "$mok_out" |
            grep -qiE 'SecureBoot disabled|doesn'\''t support Secure Boot|does not support Secure Boot'; then
            printf 'disabled\n'
            return 0
        fi
        if printf '%s\n' "$mok_out" | grep -qi 'SecureBoot enabled'; then
            printf 'enabled\n'
            return 0
        fi
    fi

    if ! gfl_in_chroot; then
        if [ ! -d "$efi_dir" ]; then
            printf 'disabled\n'
            return 0
        fi
        if [ -d "$efi_dir/efivars" ] && [ ! -e "$sb_var" ] &&
            { (command -v mountpoint >/dev/null 2>&1 && mountpoint -q "$efi_dir/efivars" 2>/dev/null) ||
                [ -n "$(ls -A "$efi_dir/efivars" 2>/dev/null)" ]; }; then
            printf 'disabled\n'
            return 0
        fi
    fi

    printf 'unknown\n'
    return 0
}

# 0 = Secure Boot explicitly disabled, 1 = enabled or unknown.
gfl_secure_boot_disabled() {
    [ "$(gfl_secure_boot_state)" = "disabled" ]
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
    getent passwd "$GFL_USERNAME" 2>/dev/null | cut -d: -f6
}

# Safely resolve the user's XDG Desktop directory without sourcing user-controlled files as root.
gfl_user_desktop_dir() {
    local home=$1 rel=""
    if [ -f "$home/.config/user-dirs.dirs" ]; then
        # shellcheck disable=SC2016 # literal `$HOME/` token in user-dirs.dirs
        rel=$(sed -n 's/^XDG_DESKTOP_DIR="\$HOME\/\([^".]*\)"$/\1/p' "$home/.config/user-dirs.dirs" | head -n 1)
    fi
    if [ -n "$rel" ] && [[ "$rel" != *..* ]]; then
        printf '%s/%s' "$home" "$rel"
    else
        printf '%s/Desktop' "$home"
    fi
}

# Write a file into the primary user's home (and /etc/skel), ensuring every created
# parent directory under $home (e.g. ~/.config) is owned by the user, never root:root.
gfl_write_user_file() {
    local rel=${1#/} content=$2 home top
    [ -n "$rel" ] || return 1
    mkdir -p "/etc/skel/$(dirname "$rel")"
    printf '%s\n' "$content" >"/etc/skel/$rel"
    home=$(gfl_user_home)
    if [ -n "$home" ] && [ -d "$home" ]; then
        top=${rel%%/*}
        mkdir -p "$home/$(dirname "$rel")"
        printf '%s\n' "$content" >"$home/$rel"
        chown -R "$GFL_USERNAME:" "$home/$top" 2>/dev/null || true
    fi
}

# Create a secure root-owned temporary package download directory readable by _apt/rpm.
gfl_make_pkg_tmpdir() {
    local d
    mkdir -p /var/cache
    d=$(mktemp -d /var/cache/goforlinux-dl.XXXXXX)
    chmod 0755 "$d"
    printf '%s' "$d"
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
    if command -v systemctl >/dev/null 2>&1; then
        systemctl disable gfl-firstboot.service 2>/dev/null || true
    fi
    rm -f /etc/systemd/system/multi-user.target.wants/gfl-firstboot.service \
        /etc/systemd/system/gfl-firstboot.service
    if command -v systemctl >/dev/null 2>&1; then
        systemctl daemon-reload 2>/dev/null || true
    fi
}

# Desktop entry that lets the user finish anything that failed (e.g. no network).
gfl_install_retry_shortcut() {
    local entry home desktop_dir
    entry="[Desktop Entry]
Type=Application
Name=Finish GoForLinux Setup
Comment=Install the apps that could not be installed yet (needs internet)
Exec=pkexec /usr/bin/bash $GFL_LIB_DIR/provision.sh retry
Icon=system-software-install
Terminal=true
Categories=System;"
    mkdir -p /usr/share/applications
    printf '%s\n' "$entry" >/usr/share/applications/goforlinux-retry.desktop
    chmod 0644 /usr/share/applications/goforlinux-retry.desktop
    home=$(gfl_user_home)
    if [ -n "$home" ] && [ -d "$home" ]; then
        desktop_dir=$(gfl_user_desktop_dir "$home")
        mkdir -p "$desktop_dir"
        printf '%s\n' "$entry" >"$desktop_dir/goforlinux-retry.desktop"
        chmod 0755 "$desktop_dir/goforlinux-retry.desktop"
        chown "$GFL_USERNAME:" "$desktop_dir" "$desktop_dir/goforlinux-retry.desktop" 2>/dev/null || true
    fi
}

gfl_remove_retry_shortcut() {
    local home desktop_dir
    rm -f /usr/share/applications/goforlinux-retry.desktop
    home=$(gfl_user_home)
    if [ -n "$home" ] && [ -d "$home" ]; then
        desktop_dir=$(gfl_user_desktop_dir "$home")
        rm -f "$desktop_dir/goforlinux-retry.desktop" "$home/Desktop/goforlinux-retry.desktop"
    fi
}

# ---------------------------------------------------------------------------
# Flathub (shared by all distros)
# ---------------------------------------------------------------------------
GFL_FLATHUB_IDX=0

gfl_flathub_set_mirror_idx() {
    local idx=$1 m
    m=${GFL_FLATHUB_MIRRORS[$idx]}
    if gfl_probe "${m%/}/summary.idx"; then
        if flatpak remote-modify --system --url="$m" flathub 2>>"$GFL_LOG"; then
            GFL_FLATHUB_IDX=$idx
            gfl_log "Flathub mirror: $m"
            return 0
        fi
    else
        gfl_log "Flathub mirror unreachable: $m"
    fi
    return 1
}

gfl_flathub_pick_mirror() {
    local start=$1 i
    for ((i = start; i < ${#GFL_FLATHUB_MIRRORS[@]}; i++)); do
        gfl_flathub_set_mirror_idx "$i" && return 0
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

# gfl_flatpak_install <id> <deadline-epoch>
gfl_flatpak_install() {
    local id=$1 deadline=${2:-0} count=${#GFL_FLATHUB_MIRRORS[@]} step idx rem limit
    [ "$count" -gt 0 ] || count=1
    for ((step = 0; step < count; step++)); do
        if [ "$deadline" -gt 0 ]; then
            rem=$((deadline - $(date +%s)))
            [ "$rem" -le 15 ] && return 1
            limit=$((rem < 360 ? rem : 360))
        else
            limit=360
        fi
        if [ "$step" -gt 0 ]; then
            idx=$(((GFL_FLATHUB_IDX + 1) % count))
            gfl_flathub_set_mirror_idx "$idx" || {
                GFL_FLATHUB_IDX=$idx
                continue
            }
        fi
        timeout "$limit" flatpak install --system -y --noninteractive flathub "$id" >>"$GFL_LOG" 2>&1 && return 0
    done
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
        if gfl_flatpak_install "$id" "$deadline"; then
            gfl_clear_failure "flatpak:$id"
        else
            gfl_fail "flatpak:$id"
        fi
    done
    return 0
}
