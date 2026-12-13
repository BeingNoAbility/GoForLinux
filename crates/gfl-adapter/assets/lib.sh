#!/usr/bin/env bash
# GoForLinux provisioning library (sourced by provision.sh; never executed directly).
#
# Design rules:
#   * Every network operation has a connect timeout AND a low-speed abort, and walks an
#     ordered mirror chain (fastest first, official last) produced by the Windows-side
#     speed test. Nothing may block an installation forever.
#   * Every step is idempotent and records a marker, so the background first-boot service and
#     the localized "Finish GoForLinux Setup" shortcut can safely re-run pending items.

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
        magic=$(od -An -t x1 -N 8 "$dest" 2>/dev/null | tr -d ' \t\n' | tr '[:upper:]' '[:lower:]')
        if [ "$magic" != "213c617263683e0a" ]; then
            gfl_log "invalid .deb magic bytes for $url (got '${magic:-empty}'; captive portal or corrupt body)"
            rm -f "$dest"
            return 1
        fi
        ;;
    *.rpm)
        # RPM lead magic: `ed ab ee db`.
        magic=$(od -An -t x1 -N 4 "$dest" 2>/dev/null | tr -d ' \t\n' | tr '[:upper:]' '[:lower:]')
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

# Idempotent post-package group check: `gfl_offline_stage` runs once before `gamemode` is installed
# and once after `gfl_native_stage`; keeping this unlocked ensures `$GFL_USERNAME` joins `gamemode`
# as soon as the package creates the group.
gfl_sync_gamemode_group() {
    if [ "${GFL_GAMING:-0}" = 1 ] && [ -z "${GFL_ROOT_PREFIX:-}" ] &&
        [ "${GFL_SKIP_HOST_PROBES:-0}" != 1 ] &&
        getent group gamemode >/devnull 2>&1 && command -v usermod >/dev/null 2>&1; then
        :
    fi
    if [ "${GFL_GAMING:-0}" = 1 ] && [ -z "${GFL_ROOT_PREFIX:-}" ] &&
        [ "${GFL_SKIP_HOST_PROBES:-0}" != 1 ] &&
        getent group gamemode >/dev/null 2>&1 && command -v usermod >/dev/null 2>&1; then
        if ! id -nG "$GFL_USERNAME" 2>/dev/null | tr ' ' '\n' | grep -qx 'gamemode'; then
            gfl_log "adding $GFL_USERNAME to gamemode group"
            usermod -aG gamemode "$GFL_USERNAME" >>"$GFL_LOG" 2>&1 || true
        fi
    fi
}

# Escape a value for systemd double-quoted `Environment="KEY=VALUE"` directives.
gfl_systemd_env_escape() {
    local v=$1
    v=${v//\\/\\\\}
    v=${v//\"/\\\"}
    v=${v//%/%%}
    printf '%s' "$v"
}

# Write a `0600` systemd drop-in for `docker.service` when manual proxy settings are configured
# alongside `GFL_CONTAINER_RUNTIME=docker` (protecting any embedded proxy credentials).
gfl_configure_docker_proxy() {
    local root_prefix=${GFL_ROOT_PREFIX:-}
    [ "${GFL_CONTAINER_RUNTIME:-none}" = "docker" ] || return 0
    [ -n "${GFL_PROXY_HTTP:-}${GFL_PROXY_HTTPS:-}" ] || return 0

    local dropin_dir="$root_prefix/etc/systemd/system/docker.service.d"
    local dropin="$dropin_dir/95-goforlinux-proxy.conf"
    mkdir -p "$dropin_dir"
    (
        umask 077
        {
            printf '# Managed by GoForLinux (mode 0600 to protect any proxy credentials).\n'
            printf '[Service]\n'
            if [ -n "${GFL_PROXY_HTTP:-}" ]; then
                printf 'Environment="HTTP_PROXY=%s"\n' "$(gfl_systemd_env_escape "$GFL_PROXY_HTTP")"
                printf 'Environment="http_proxy=%s"\n' "$(gfl_systemd_env_escape "$GFL_PROXY_HTTP")"
            fi
            if [ -n "${GFL_PROXY_HTTPS:-}" ]; then
                printf 'Environment="HTTPS_PROXY=%s"\n' "$(gfl_systemd_env_escape "$GFL_PROXY_HTTPS")"
                printf 'Environment="https_proxy=%s"\n' "$(gfl_systemd_env_escape "$GFL_PROXY_HTTPS")"
            fi
            if [ -n "${GFL_NO_PROXY:-}" ]; then
                printf 'Environment="NO_PROXY=%s"\n' "$(gfl_systemd_env_escape "$GFL_NO_PROXY")"
                printf 'Environment="no_proxy=%s"\n' "$(gfl_systemd_env_escape "$GFL_NO_PROXY")"
            fi
        } >"$dropin"
    )
    chmod 0600 "$dropin"
    if [ -z "$root_prefix" ] && ! gfl_in_chroot && [ "${GFL_SKIP_HOST_PROBES:-0}" != 1 ] &&
        command -v systemctl >/dev/null 2>&1; then
        systemctl daemon-reload 2>/dev/null || true
    fi
}

# Unlocked post-package container access sync:
# - `podman_rootless`: ensures /etc/subuid & /etc/subgid mappings exist for $GFL_USERNAME.
# - `docker`: writes `0600` systemd proxy drop-in if manual proxy is configured, and adds
#   $GFL_USERNAME to the `docker` group once the engine package creates it.
gfl_sync_container_access() {
    local rt=${GFL_CONTAINER_RUNTIME:-none}
    local root_prefix=${GFL_ROOT_PREFIX:-}
    local subuid_file="$root_prefix/etc/subuid"
    local subgid_file="$root_prefix/etc/subgid"

    case "$rt" in
    podman_rootless)
        if [ -n "${GFL_USERNAME:-}" ]; then
            mkdir -p "$root_prefix/etc"
            touch "$subuid_file" "$subgid_file"
            if ! grep -q "^${GFL_USERNAME}:" "$subuid_file" 2>/dev/null; then
                if [ -z "$root_prefix" ] && [ "${GFL_SKIP_HOST_PROBES:-0}" != 1 ] &&
                    command -v usermod >/dev/null 2>&1 &&
                    usermod --add-subuids 100000-165535 "$GFL_USERNAME" >>"$GFL_LOG" 2>&1; then
                    :
                else
                    printf '%s:100000:65536\n' "$GFL_USERNAME" >>"$subuid_file"
                fi
            fi
            if ! grep -q "^${GFL_USERNAME}:" "$subgid_file" 2>/dev/null; then
                if [ -z "$root_prefix" ] && [ "${GFL_SKIP_HOST_PROBES:-0}" != 1 ] &&
                    command -v usermod >/dev/null 2>&1 &&
                    usermod --add-subgids 100000-165535 "$GFL_USERNAME" >>"$GFL_LOG" 2>&1; then
                    :
                else
                    printf '%s:100000:65536\n' "$GFL_USERNAME" >>"$subgid_file"
                fi
            fi
            chmod 0644 "$subuid_file" "$subgid_file" 2>/dev/null || true
        fi
        ;;
    docker)
        gfl_configure_docker_proxy
        if [ -z "$root_prefix" ] && [ "${GFL_SKIP_HOST_PROBES:-0}" != 1 ] &&
            getent group docker >/dev/null 2>&1 && command -v usermod >/dev/null 2>&1; then
            if ! id -nG "$GFL_USERNAME" 2>/dev/null | tr ' ' '\n' | grep -qx 'docker'; then
                gfl_log "adding $GFL_USERNAME to docker group"
                usermod -aG docker "$GFL_USERNAME" >>"$GFL_LOG" 2>&1 || true
            fi
        fi
        ;;
    esac
}

# Writable system `.desktop` applications directory (`/usr/local/share/applications` on immutable
# OSTree/`bootc` systems where `/usr/share` is read-only; `/usr/share/applications` elsewhere).
gfl_app_launcher_dir() {
    local root_prefix=${GFL_ROOT_PREFIX:-}
    if [ "${GFL_ATOMIC:-0}" = 1 ]; then
        printf '%s/usr/local/share/applications' "$root_prefix"
    else
        printf '%s/usr/share/applications' "$root_prefix"
    fi
}

# Install an application-menu launcher for `gfl-ntfs-steam-helper --interactive` when gaming is enabled.
gfl_install_ntfs_steam_shortcut() {
    [ "${GFL_GAMING:-0}" = 1 ] || return 0
    local root_prefix=${GFL_ROOT_PREFIX:-}
    local helper_bin="$root_prefix/usr/local/bin/gfl-ntfs-steam-helper"
    local app_dir
    app_dir=$(gfl_app_launcher_dir)
    [ -f "$helper_bin" ] || [ -f /usr/local/bin/gfl-ntfs-steam-helper ] || return 0
    mkdir -p "$app_dir"
    cat >"$app_dir/goforlinux-ntfs-steam.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Name=Windows NTFS Steam Library Helper (GoForLinux)
Name[zh_CN]=挂载共享 Windows NTFS Steam 游戏库
Comment=Safely link Proton compatdata & shadercache so Steam runs games from Windows NTFS drives
Comment[zh_CN]=安全重定向 Proton 兼容层与着色器缓存目录，免重下畅玩 Windows NTFS 分区里的 Steam 游戏
Exec=/usr/local/bin/gfl-ntfs-steam-helper --interactive
Icon=utilities-terminal
Terminal=true
Categories=Game;Utility;
EOF
    chmod 0644 "$app_dir/goforlinux-ntfs-steam.desktop" 2>/dev/null || true
    return 0
}

# Offline gaming readiness: raise vm.max_map_count for modern AAA Steam Proton titles,
# add user to `gamemode` group if present, and configure MangoHud Right_Shift+F12 toggle.
gfl_gaming_offline_tuning() {
    local root_prefix=${GFL_ROOT_PREFIX:-}
    local sysctl_dir="$root_prefix/etc/sysctl.d"
    mkdir -p "$sysctl_dir"
    cat >"$sysctl_dir/99-goforlinux-gaming.conf" <<'EOF'
# Managed by GoForLinux: required by Steam Proton / Wine for modern AAA titles (CS2, Elden Ring, Hogwarts Legacy).
vm.max_map_count = 2147483642
EOF
    chmod 0644 "$sysctl_dir/99-goforlinux-gaming.conf" 2>/dev/null || true

    if [ -z "$root_prefix" ] && ! gfl_in_chroot && [ "${GFL_SKIP_HOST_PROBES:-0}" != 1 ] &&
        command -v sysctl >/dev/null 2>&1; then
        sysctl --system >>"$GFL_LOG" 2>&1 || true
    fi
    gfl_sync_gamemode_group
    if [ -z "$root_prefix" ]; then
        gfl_write_user_file ".config/MangoHud/MangoHud.conf" "# Managed by GoForLinux (press Right Shift + F12 in-game to toggle FPS overlay)
toggle_hud=Shift_R+F12
no_display
gpu_stats
gpu_temp
cpu_stats
cpu_temp
vram
ram
fps
frametime" || true
    fi
    return 0
}

# Pre-seed local SSH authorized_keys (0700 ~/.ssh, 0600 authorized_keys) and harden sshd
# to key-only authentication when SSH public keys are provided alongside GFL_SSH_SERVER=1.
gfl_setup_ssh_keys() {
    local root_prefix=${GFL_ROOT_PREFIX:-}
    local home ssh_dir auth_file sshd_dropin k
    if [ "${#GFL_SSH_KEYS[@]}" -gt 0 ]; then
        if [ -n "$root_prefix" ]; then
            home="$root_prefix/home/$GFL_USERNAME"
        else
            home=$(gfl_user_home)
        fi
        if [ -n "$home" ]; then
            ssh_dir="$home/.ssh"
            auth_file="$ssh_dir/authorized_keys"
            mkdir -p "$ssh_dir"
            chmod 0700 "$ssh_dir"
            : >"$auth_file"
            for k in "${GFL_SSH_KEYS[@]}"; do
                [ -n "$k" ] && printf '%s\n' "$k" >>"$auth_file"
            done
            chmod 0600 "$auth_file"
            if [ -z "$root_prefix" ] && [ "${GFL_SKIP_HOST_PROBES:-0}" != 1 ]; then
                chown -R "$GFL_USERNAME:" "$ssh_dir" 2>/dev/null || true
            fi
        fi
    fi

    if [ "${GFL_SSH_SERVER:-0}" = 1 ] && [ "${#GFL_SSH_KEYS[@]}" -gt 0 ]; then
        sshd_dropin="$root_prefix/etc/ssh/sshd_config.d/60-goforlinux-keyonly.conf"
        mkdir -p "$root_prefix/etc/ssh/sshd_config.d"
        cat >"$sshd_dropin" <<'EOF'
# Managed by GoForLinux: SSH public keys were pre-seeded, so password brute-force login is disabled.
PubkeyAuthentication yes
PasswordAuthentication no
KbdInteractiveAuthentication no
ChallengeResponseAuthentication no
PermitRootLogin no
EOF
        chmod 0644 "$sshd_dropin"
    fi
    return 0
}

# Pre-configure CN developer registry mirrors (pip, Astral uv, Cargo crates.io sparse index,
# GOPROXY, and container registries when a container runtime is enabled) using trusted static
# endpoints (zero user-supplied arbitrary URLs).
gfl_dev_cn_mirrors() {
    local root_prefix=${GFL_ROOT_PREFIX:-}
    [ "${GFL_REGION:-}" = "cn" ] || return 0

    local pip_body="[global]
index-url = https://pypi.tuna.tsinghua.edu.cn/simple
trusted-host = pypi.tuna.tsinghua.edu.cn"
    local uv_body="[[index]]
url = \"https://pypi.tuna.tsinghua.edu.cn/simple\"
default = true"
    local cargo_body="[source.crates-io]
replace-with = 'tuna'

[source.tuna]
registry = \"sparse+https://mirrors.tuna.tsinghua.edu.cn/crates.io-index/\""

    mkdir -p "$root_prefix/etc/environment.d"
    cat >"$root_prefix/etc/environment.d/60-goforlinux-cn-dev.conf" <<'EOF'
# Managed by GoForLinux: Go module proxy for Mainland China developer workflows.
GOPROXY=https://goproxy.cn,direct
EOF
    chmod 0644 "$root_prefix/etc/environment.d/60-goforlinux-cn-dev.conf" 2>/dev/null || true

    if [ -n "${GFL_CONTAINER_RUNTIME:-}" ] && [ "${GFL_CONTAINER_RUNTIME:-none}" != "none" ]; then
        mkdir -p "$root_prefix/etc/containers/registries.conf.d"
        cat >"$root_prefix/etc/containers/registries.conf.d/60-goforlinux-cn.conf" <<'EOF'
# Managed by GoForLinux: Mainland China container registry mirror configuration.
[[registry]]
prefix = "docker.io"
location = "docker.io"

[[registry.mirror]]
location = "docker.m.daocloud.io"
EOF
        chmod 0644 "$root_prefix/etc/containers/registries.conf.d/60-goforlinux-cn.conf" 2>/dev/null || true
    fi

    if [ -n "$root_prefix" ]; then
        mkdir -p \
            "$root_prefix/etc/skel/.config/pip" \
            "$root_prefix/etc/skel/.config/uv" \
            "$root_prefix/etc/skel/.cargo"
        printf '%s\n' "$pip_body" >"$root_prefix/etc/skel/.config/pip/pip.conf"
        printf '%s\n' "$uv_body" >"$root_prefix/etc/skel/.config/uv/uv.toml"
        printf '%s\n' "$cargo_body" >"$root_prefix/etc/skel/.cargo/config.toml"
        if [ -n "${GFL_USERNAME:-}" ] && [ -d "$root_prefix/home/$GFL_USERNAME" ]; then
            local user_home="$root_prefix/home/$GFL_USERNAME"
            mkdir -p \
                "$user_home/.config/pip" \
                "$user_home/.config/uv" \
                "$user_home/.cargo"
            printf '%s\n' "$pip_body" >"$user_home/.config/pip/pip.conf"
            printf '%s\n' "$uv_body" >"$user_home/.config/uv/uv.toml"
            printf '%s\n' "$cargo_body" >"$user_home/.cargo/config.toml"
        fi
        return 0
    fi

    gfl_write_user_file ".config/pip/pip.conf" "$pip_body" || true
    gfl_write_user_file ".config/uv/uv.toml" "$uv_body" || true
    gfl_write_user_file ".cargo/config.toml" "$cargo_body" || true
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
            terr=$(printf '%s' "$terr" | tr '[:lower:]' '[:upper:]')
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

# Probe repository metadata directly so campus/hotel captive portals returning 200 OK HTML
# login pages are rejected immediately rather than stalling package managers for 15 minutes.
gfl_probe_any_repo() {
    local url="" codename="${GFL_UBUNTU_CODENAME:-}"
    case "${GFL_FAMILY:-}" in
    ubuntu)
        if [ -n "${GFL_PKG_MIRRORS[0]:-}" ] && [ -n "$codename" ]; then
            url="${GFL_PKG_MIRRORS[0]%/}/dists/${codename}/InRelease"
            gfl_probe "$url" && return 0
        fi
        ;;
    fedora)
        if [ -n "${GFL_PKG_MIRRORS[0]:-}" ] && [ -n "${GFL_FEDORA_VERSION:-}" ]; then
            url="${GFL_PKG_MIRRORS[0]%/}/releases/${GFL_FEDORA_VERSION}/Everything/x86_64/os/repodata/repomd.xml"
            gfl_probe "$url" && return 0
        fi
        ;;
    *)
        if [ -n "${GFL_PKG_MIRRORS[0]:-}" ] && [ -n "$codename" ]; then
            url="${GFL_PKG_MIRRORS[0]%/}/dists/${codename}/InRelease"
            gfl_probe "$url" && return 0
        elif [ -n "${GFL_PKG_MIRRORS[0]:-}" ] && [ -n "${GFL_FEDORA_VERSION:-}" ]; then
            url="${GFL_PKG_MIRRORS[0]%/}/releases/${GFL_FEDORA_VERSION}/Everything/x86_64/os/repodata/repomd.xml"
            gfl_probe "$url" && return 0
        fi
        ;;
    esac
    if [ -n "${GFL_FLATHUB_MIRRORS[0]:-}" ]; then
        url="${GFL_FLATHUB_MIRRORS[0]%/}/summary.idx"
        gfl_probe "$url" && return 0
    fi
    return 1
}

# Wait (bounded) for NetworkManager AND verify real non-captive-portal internet reachability.
gfl_wait_network() {
    local secs=${1:-15}
    if [ "${GFL_FORCE_OFFLINE:-0}" = 1 ]; then
        return 1
    fi
    if command -v nm-online >/dev/null 2>&1; then
        nm-online -q -t "$secs" || return 1
    fi
    if command -v curl >/dev/null 2>&1 || command -v wget >/dev/null 2>&1; then
        gfl_probe_any_repo && return 0
        return 1
    fi
    return 0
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

# Unprivileged helper invoked on graphical login (`provision.sh desktop-check`):
# `gfl-firstboot.service` runs before the user's first GNOME/KDE login creates localized XDG folders
# (such as `~/桌面`), so shortcuts written to `~/Desktop` would otherwise stay hidden. Migrate any
# active GoForLinux shortcuts into the real localized desktop folder cleanly.
gfl_sync_localized_desktop_shortcuts() {
    local home=${HOME:-} xdg_cfg="" actual="" f base dst
    [ -n "$home" ] && [ -d "$home" ] || return 0
    xdg_cfg=${XDG_CONFIG_HOME:-$home/.config}
    case "$xdg_cfg" in
        "$home"/*) ;;
        *) xdg_cfg="$home/.config" ;;
    esac
    if command -v xdg-user-dir >/dev/null 2>&1; then
        actual=$(HOME="$home" XDG_CONFIG_HOME="$xdg_cfg" xdg-user-dir DESKTOP 2>/dev/null || true)
    fi
    if [ -z "$actual" ] || [ "$actual" = "$home" ] || [ "$actual" = "$home/Desktop" ]; then
        actual=$(gfl_user_desktop_dir "$home")
    fi
    [ -n "$actual" ] || return 0

    if [ "$actual" != "$home/Desktop" ] && [ -d "$home/Desktop" ]; then
        mkdir -p "$actual" 2>/dev/null || return 0
        for f in "$home/Desktop"/goforlinux-*.desktop; do
            [ -f "$f" ] || continue
            base=$(basename "$f")
            dst="$actual/$base"
            cp -f "$f" "$dst" 2>/dev/null || continue
            chmod 0755 "$dst" 2>/dev/null || true
            if command -v gio >/dev/null 2>&1; then
                gio set "$dst" metadata::trusted true 2>/dev/null || true
            fi
            rm -f "$f" 2>/dev/null || true
        done
        rmdir "$home/Desktop" 2>/dev/null || true
    elif [ -d "$actual" ] && command -v gio >/dev/null 2>&1; then
        for f in "$actual"/goforlinux-*.desktop; do
            [ -f "$f" ] || continue
            gio set "$f" metadata::trusted true 2>/dev/null || true
        done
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

# Install the non-blocking systemd unit that finishes background setup on first boot.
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

# Install an XDG autostart notification helper so users logging into the desktop immediately
# see a friendly bilingual status banner (especially when campus Wi-Fi portal login is needed).
gfl_install_welcome_autostart() {
    local root_prefix=${GFL_ROOT_PREFIX:-}
    local autostart_dir="$root_prefix/etc/xdg/autostart"
    mkdir -p "$autostart_dir"
    cat >"$autostart_dir/goforlinux-welcome.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=GoForLinux Post-Install Status
Name[zh_CN]=GoForLinux 首次开机装机状态通知
Exec=/usr/bin/bash $GFL_LIB_DIR/provision.sh desktop-check
Icon=system-software-install
Terminal=false
NoDisplay=true
X-GNOME-Autostart-enabled=true
EOF
    chmod 0644 "$autostart_dir/goforlinux-welcome.desktop"
}

gfl_remove_welcome_autostart() {
    local root_prefix=${GFL_ROOT_PREFIX:-}
    rm -f "$root_prefix/etc/xdg/autostart/goforlinux-welcome.desktop" 2>/dev/null || true
}

# Localized desktop entry that lets the user finish anything deferred (e.g. campus portal / offline).
gfl_install_retry_shortcut() {
    local root_prefix=${GFL_ROOT_PREFIX:-}
    local entry home desktop_dir
    entry="[Desktop Entry]
Type=Application
Name=Finish GoForLinux Setup
Name[zh_CN]=继续完成 GoForLinux 软件安装
Comment=Install remaining drivers and apps after connecting to the internet
Comment[zh_CN]=连接网络或完成校园网网页认证后，点击一键补齐剩余驱动与软件
Exec=pkexec /usr/bin/bash $GFL_LIB_DIR/provision.sh retry
Icon=system-software-install
Terminal=true
Categories=System;"
    local app_dir
    app_dir=$(gfl_app_launcher_dir)
    mkdir -p "$app_dir"
    printf '%s\n' "$entry" >"$app_dir/goforlinux-retry.desktop"
    chmod 0644 "$app_dir/goforlinux-retry.desktop"
    if [ -n "$root_prefix" ]; then
        home="$root_prefix/home/$GFL_USERNAME"
    else
        home=$(gfl_user_home)
    fi
    if [ -n "$home" ] && [ -d "$home" ]; then
        desktop_dir=$(gfl_user_desktop_dir "$home")
        mkdir -p "$desktop_dir"
        printf '%s\n' "$entry" >"$desktop_dir/goforlinux-retry.desktop"
        chmod 0755 "$desktop_dir/goforlinux-retry.desktop"
        if [ -z "$root_prefix" ] && [ "${GFL_SKIP_HOST_PROBES:-0}" != 1 ]; then
            chown "$GFL_USERNAME:" "$desktop_dir" "$desktop_dir/goforlinux-retry.desktop" 2>/dev/null || true
        fi
    fi
}

gfl_remove_retry_shortcut() {
    local root_prefix=${GFL_ROOT_PREFIX:-}
    local home desktop_dir
    rm -f "$root_prefix/usr/share/applications/goforlinux-retry.desktop" "$root_prefix/usr/local/share/applications/goforlinux-retry.desktop"
    if [ -n "$root_prefix" ]; then
        home="$root_prefix/home/$GFL_USERNAME"
    else
        home=$(gfl_user_home)
    fi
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

# Apply safe sandbox overrides so Flatpak game launchers can see mounted secondary game drives,
# read `~/.config/MangoHud/MangoHud.conf`, and install matching branch(es) of MangoHud VulkanLayer.
gfl_apply_flatpak_gaming_overrides() {
    local launcher has_gaming_launcher=0 br
    local branches=()
    command -v flatpak >/dev/null 2>&1 || return 0

    for launcher in \
        com.valvesoftware.Steam \
        com.heroicgameslauncher.hgl \
        net.lutris.Lutris \
        com.usebottles.bottles \
        org.prismlauncher.PrismLauncher; do
        if flatpak info --system "$launcher" >/dev/null 2>&1; then
            has_gaming_launcher=1
            flatpak override --system "$launcher" \
                --filesystem=/mnt \
                --filesystem=/media \
                --filesystem=/run/media \
                --filesystem=xdg-config/MangoHud:ro >>"$GFL_LOG" 2>&1 || true
        fi
    done

    if flatpak info --system net.davidotek.pupgui2 >/dev/null 2>&1; then
        flatpak override --system net.davidotek.pupgui2 \
            --filesystem=xdg-data/Steam \
            --filesystem='~/.steam' \
            --filesystem='~/.var/app/com.valvesoftware.Steam/data/Steam' \
            --filesystem='~/.var/app/com.heroicgameslauncher.hgl/config/heroic/tools' \
            --filesystem=xdg-data/lutris >>"$GFL_LOG" 2>&1 || true
    fi

    if [ "${GFL_GAMING:-0}" = 1 ] && [ "$has_gaming_launcher" = 1 ]; then
        while IFS= read -r br; do
            [ -n "$br" ] && branches+=("$br")
        done < <(flatpak list --system --runtime --columns=application,branch 2>/dev/null |
            awk '$1 == "org.freedesktop.Platform" && $2 != "" { print $2 }' | sort -u)

        if [ "${#branches[@]}" -eq 0 ]; then
            br=$(flatpak remote-ls --system --runtime --columns=application,branch flathub 2>/dev/null |
                awk '$1 == "org.freedesktop.Platform.VulkanLayer.MangoHud" && $2 != "" { print $2 }' |
                sort -V | tail -n 1)
            [ -n "$br" ] && branches+=("$br")
        fi

        for br in "${branches[@]}"; do
            timeout 180 flatpak install --system -y --noninteractive flathub \
                "org.freedesktop.Platform.VulkanLayer.MangoHud//${br}" >>"$GFL_LOG" 2>&1 || true
        done
    fi
    return 0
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
    gfl_apply_flatpak_gaming_overrides
    return 0
}

# ---------------------------------------------------------------------------
# Offline Package & Flatpak OSTree Sideload (`GFLCACHE`) + Sandboxed Dotfiles
# ---------------------------------------------------------------------------

# Mount `LABEL=GFLCACHE` read-only with `nosuid,nodev,noexec` hardening.
gfl_mount_offline_cache() {
    local cdev=${1:-} mp=${2:-/run/gfl-offline-cache}
    local by_label=${GFL_BY_LABEL_DIR:-/dev/disk/by-label}
    if [ -z "$cdev" ]; then
        if [ -e "$by_label/GFLCACHE" ]; then
            cdev="$by_label/GFLCACHE"
        elif command -v blkid >/dev/null 2>&1; then
            cdev=$(blkid -L GFLCACHE 2>/dev/null || true)
        fi
    fi
    if [ -n "$cdev" ] && [ -b "$cdev" ]; then
        mkdir -p "$mp" 2>/dev/null || true
        if mount -o ro,nosuid,nodev,noexec "$cdev" "$mp" 2>/dev/null; then
            printf '%s' "$mp"
            return 0
        fi
    fi
    return 1
}

# Locate the `GFLCACHE` directory mounted by `%post --nochroot` / `late-commands`, or mount
# `LABEL=GFLCACHE` on demand during `firstboot` / `retry` when the USB stick is still inserted.
gfl_locate_offline_cache() {
    local cand
    if [ -n "${GFL_OFFLINE_CACHE_DIR:-}" ] && [ -d "$GFL_OFFLINE_CACHE_DIR" ]; then
        printf '%s' "$GFL_OFFLINE_CACHE_DIR"
        return 0
    fi
    for cand in \
        /run/gfl-offline-cache \
        /cdrom/gfl/cache \
        /hd-media/gfl/cache \
        /media/gfl/cache \
        /run/initramfs/live/gfl/cache \
        /run/install/repo/gfl/cache \
        /run/install/source/gfl/cache \
        /isodevice/gfl/cache; do
        if [ -d "$cand/direct" ] || [ -f "$cand/.ostree/repo/summary.idx" ] || [ -f "$cand/gfl-cache-manifest.json" ]; then
            printf '%s' "$cand"
            return 0
        fi
    done

    if [ "${GFL_SKIP_HOST_PROBES:-0}" != 1 ]; then
        if gfl_mount_offline_cache "" /run/gfl-offline-cache; then
            return 0
        fi
    fi
    return 1
}

# Echo the path to a pre-downloaded direct `.deb`/`.rpm` inside `GFLCACHE/direct/` after
# verifying binary archive magic bytes (`!<arch>` for `.deb`, `edabeedb` for `.rpm`) and
# optional SHA-256 (`$3`).
gfl_offline_direct_pkg() {
    local id=$1 ext=$2 exp_sha=${3:-} cache_dir pkg magic actual exp_lower
    cache_dir=$(gfl_locate_offline_cache) || return 1
    pkg="$cache_dir/direct/${id}.${ext}"
    [ -s "$pkg" ] || return 1

    case "$ext" in
    deb)
        # Debian binary archive header starts with 7-byte ASCII `!<arch>` (21 3c 61 72 63 68 3e).
        magic=$(od -An -t x1 -N 7 "$pkg" 2>/dev/null | tr -d ' \t\n' | tr '[:upper:]' '[:lower:]')
        if [ "$magic" != "213c617263683e" ]; then
            gfl_log "offline cache invalid .deb magic bytes for $pkg (got '${magic:-empty}')"
            return 1
        fi
        ;;
    rpm)
        # RPM lead magic: `ed ab ee db`.
        magic=$(od -An -t x1 -N 4 "$pkg" 2>/dev/null | tr -d ' \t\n' | tr '[:upper:]' '[:lower:]')
        if [ "$magic" != "edabeedb" ]; then
            gfl_log "offline cache invalid .rpm magic bytes for $pkg (got '${magic:-empty}')"
            return 1
        fi
        ;;
    *)
        gfl_log "offline cache unsupported direct package extension: $ext"
        return 1
        ;;
    esac

    if [ -n "$exp_sha" ]; then
        if ! command -v sha256sum >/dev/null 2>&1; then
            gfl_log "sha256sum unavailable to verify $pkg"
            return 1
        fi
        actual=$(sha256sum "$pkg" 2>/dev/null | awk '{print $1}' | tr '[:upper:]' '[:lower:]')
        exp_lower=$(printf '%s' "$exp_sha" | tr '[:upper:]' '[:lower:]')
        if [ -z "$actual" ] || [ "$actual" != "$exp_lower" ]; then
            gfl_log "offline cache checksum mismatch for $pkg (expected $exp_sha, got ${actual:-empty})"
            return 1
        fi
    fi
    gfl_mark offline-cache-used
    printf '%s' "$pkg"
    return 0
}

# `0` when every configured `GFL_FLATPAKS` entry is already installed in `--system`.
gfl_all_flatpaks_installed() {
    local id
    [ "${#GFL_FLATPAKS[@]}" -eq 0 ] && return 0
    command -v flatpak >/dev/null 2>&1 || return 1
    for id in "${GFL_FLATPAKS[@]}"; do
        flatpak info --system "$id" >/dev/null 2>&1 || return 1
    done
    return 0
}

# Install `GFL_FLATPAKS` (and matching `MangoHud` VulkanLayer when `GFL_GAMING=1`) 100% offline
# from `<GFLCACHE>/.ostree/repo` with Flathub's official GPG verification intact, then restore
# the online Flathub mirror URL for future desktop updates.
gfl_flatpak_offline_sideload() {
    local cache_dir repo_dir id br restore_url
    local branches=()
    [ "${#GFL_FLATPAKS[@]}" -gt 0 ] || return 0
    gfl_all_flatpaks_installed && return 0
    cache_dir=$(gfl_locate_offline_cache) || return 1
    repo_dir="$cache_dir/.ostree/repo"
    [ -f "$repo_dir/summary.idx" ] || return 1

    if ! command -v flatpak >/dev/null 2>&1; then
        gfl_log "flatpak binary not yet installed; deferring GFLCACHE sideload until flatpak is ready"
        return 1
    fi

    flatpak remote-add --system --if-not-exists flathub "$GFL_LIB_DIR/flathub.flatpakrepo" 2>>"$GFL_LOG" || return 1
    flatpak remote-modify --system --enable flathub 2>/dev/null || true
    flatpak remote-modify --system --no-filter flathub 2>/dev/null || true
    flatpak remote-modify --system --collection-id=org.flathub.Stable --url="file://$repo_dir" flathub 2>>"$GFL_LOG" || return 1

    gfl_log "sideloading ${#GFL_FLATPAKS[@]} Flatpak app(s) offline from $repo_dir"
    for id in "${GFL_FLATPAKS[@]}"; do
        if flatpak info --system "$id" >/dev/null 2>&1; then
            gfl_clear_failure "flatpak:$id"
            continue
        fi
        gfl_progress "Installing pre-downloaded Flatpak offline: $id"
        if flatpak install --system -y --noninteractive flathub "$id" >>"$GFL_LOG" 2>&1; then
            gfl_clear_failure "flatpak:$id"
            gfl_mark offline-cache-used
        else
            gfl_log "offline sideload missed or deferred for $id; will fall back to online mirror if needed"
        fi
    done

    if [ "${GFL_GAMING:-0}" = 1 ]; then
        while IFS= read -r br; do
            [ -n "$br" ] && branches+=("$br")
        done < <(flatpak list --system --runtime --columns=application,branch 2>/dev/null |
            awk '$1 == "org.freedesktop.Platform" && $2 != "" { print $2 }' | sort -u)
        for br in "${branches[@]}"; do
            flatpak install --system -y --noninteractive flathub \
                "org.freedesktop.Platform.VulkanLayer.MangoHud//${br}" >>"$GFL_LOG" 2>&1 || true
        done
    fi

    restore_url="${GFL_FLATHUB_MIRRORS[0]:-https://dl.flathub.org/repo}"
    flatpak remote-modify --system --url="$restore_url" flathub 2>>"$GFL_LOG" || true
    gfl_apply_flatpak_gaming_overrides || true
    gfl_all_flatpaks_installed
}

# Sandboxed Zero-RCE read-only `~/dotfiles` clone:
# - Enforces HTTPS-only URL without `@`, `?`, `#`, `..`, or whitespace.
# - Clones strictly as unprivileged `$GFL_USERNAME` with `--depth 1 --no-recurse-submodules`,
#   `core.hooksPath=/dev/null`, `protocol.allow=never`, `protocol.https.allow=always`, and
#   `GIT_LFS_SKIP_SMUDGE=1`.
# - Never executes any script inside the cloned repository.
gfl_clone_dotfiles() {
    local repo=${GFL_DOTFILES_REPO:-} root_prefix=${GFL_ROOT_PREFIX:-} home dest
    [ -n "$repo" ] || return 0
    gfl_is_done dotfiles && return 0

    case "$repo" in
    https://*) ;;
    *)
        gfl_log "refusing non-HTTPS dotfiles repository: $repo"
        return 1
        ;;
    esac
    if [[ "$repo" == *"@"* ]] || [[ "$repo" == *"?"* ]] || [[ "$repo" == *"#"* ]] ||
        [[ "$repo" == *".."* ]] || [[ "$repo" =~ [[:space:]] ]]; then
        gfl_log "refusing unsafe dotfiles repository URL: $repo"
        return 1
        fi

    command -v git >/dev/null 2>&1 || {
        gfl_log "git binary not yet available for ~/dotfiles clone"
        return 1
    }

    if [ -n "$root_prefix" ]; then
        home="$root_prefix/home/$GFL_USERNAME"
    else
        home=$(gfl_user_home)
    fi
    [ -n "$home" ] && [ -d "$home" ] || return 1
    dest="$home/dotfiles"
    if [ -e "$dest" ]; then
        gfl_log "$dest already exists; leaving untouched"
        gfl_mark dotfiles
        gfl_clear_failure "step:dotfiles"
        return 0
    fi

    gfl_progress "Cloning read-only ~/dotfiles (hooks & submodules disabled)"
    if [ -z "$root_prefix" ] && [ "${GFL_SKIP_HOST_PROBES:-0}" != 1 ] && command -v runuser >/dev/null 2>&1; then
        if runuser -u "$GFL_USERNAME" -- env \
            GIT_TERMINAL_PROMPT=0 \
            GIT_LFS_SKIP_SMUDGE=1 \
            git clone --depth 1 --no-recurse-submodules \
            -c core.hooksPath=/dev/null \
            -c protocol.allow=never \
            -c protocol.https.allow=always \
            -- "$repo" "$dest" >>"$GFL_LOG" 2>&1; then
            gfl_mark dotfiles
            gfl_clear_failure "step:dotfiles"
            return 0
        fi
    else
        if env GIT_TERMINAL_PROMPT=0 GIT_LFS_SKIP_SMUDGE=1 \
            git clone --depth 1 --no-recurse-submodules \
            -c core.hooksPath=/dev/null \
            -c protocol.allow=never \
            -c protocol.https.allow=always \
            -- "$repo" "$dest" >>"$GFL_LOG" 2>&1; then
            if [ -z "$root_prefix" ] && [ "${GFL_SKIP_HOST_PROBES:-0}" != 1 ]; then
                chown -R "$GFL_USERNAME:" "$dest" 2>/dev/null || true
            fi
            gfl_mark dotfiles
            gfl_clear_failure "step:dotfiles"
            return 0
        fi
    fi

    rm -rf "$dest" 2>/dev/null || true
    gfl_fail "step:dotfiles"
    return 1
}
