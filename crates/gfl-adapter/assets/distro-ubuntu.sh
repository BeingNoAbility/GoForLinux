#!/usr/bin/env bash
# GoForLinux distro backend: Ubuntu (GNOME). Sourced by provision.sh.

export DEBIAN_FRONTEND=noninteractive

gfl_pm_install() {
    apt-get install -y -o Dpkg::Options::=--force-confdef -o Dpkg::Options::=--force-confold "$@" >>"$GFL_LOG" 2>&1
}

# Install each package on its own so one missing package never blocks the rest.
gfl_pm_install_each() {
    local p rc=0
    for p in "$@"; do
        gfl_pm_install "$p" || {
            gfl_log "package unavailable or failed: $p"
            rc=1
        }
    done
    return $rc
}

gfl_apt_update_ok() {
    local out rc
    out=$(apt-get update 2>&1)
    rc=$?
    printf '%s\n' "$out" >>"$GFL_LOG"
    [ "$rc" -eq 0 ] || return 1
    ! printf '%s\n' "$out" | grep -qE '^(Err:|E:|W: Failed to fetch|W: Some index files failed)'
}

gfl_write_sources() {
    local mirror=${1%/} suite=$GFL_UBUNTU_CODENAME
    cat >/etc/apt/sources.list.d/ubuntu.sources <<EOF
# Managed by GoForLinux: fastest mirror chosen from your speed test.
# Original file saved as ubuntu.sources.gfl-orig
Types: deb
URIs: ${mirror}/
Suites: ${suite} ${suite}-updates ${suite}-backports
Components: main restricted universe multiverse
Signed-By: /usr/share/keyrings/ubuntu-archive-keyring.gpg

Types: deb
URIs: ${mirror}/
Suites: ${suite}-security
Components: main restricted universe multiverse
Signed-By: /usr/share/keyrings/ubuntu-archive-keyring.gpg
EOF
}

gfl_apt_proxy_url() {
    # Debian/Ubuntu APT's native HTTP transport implements `socks5h://`, not `socks5://`.
    local u=$1
    printf '%s' "${u/#socks5:\/\//socks5h:\/\/}"
}

gfl_setup_mirrors() {
    cat >/etc/apt/apt.conf.d/80goforlinux <<'EOF'
// GoForLinux: never hang on a slow or dead mirror.
Acquire::Retries "3";
Acquire::http::Timeout "20";
Acquire::https::Timeout "20";
Acquire::http::Pipeline-Depth "0";
EOF
    if [ -n "${GFL_PROXY_HTTP:-}${GFL_PROXY_HTTPS:-}" ]; then
        rm -f /etc/apt/apt.conf.d/90curtin-aptproxy
        install -m 0600 /dev/null /etc/apt/apt.conf.d/95goforlinux-proxy
        {
            [ -n "${GFL_PROXY_HTTP:-}" ] && printf 'Acquire::http::Proxy "%s";\n' "$(gfl_apt_proxy_url "$GFL_PROXY_HTTP")"
            [ -n "${GFL_PROXY_HTTPS:-}" ] && printf 'Acquire::https::Proxy "%s";\n' "$(gfl_apt_proxy_url "$GFL_PROXY_HTTPS")"
        } >/etc/apt/apt.conf.d/95goforlinux-proxy
        chmod 0600 /etc/apt/apt.conf.d/95goforlinux-proxy
    fi
    if [ -f /etc/apt/sources.list.d/ubuntu.sources ] && [ ! -f /etc/apt/sources.list.d/ubuntu.sources.gfl-orig ]; then
        cp /etc/apt/sources.list.d/ubuntu.sources /etc/apt/sources.list.d/ubuntu.sources.gfl-orig
    fi
    local m
    for m in "${GFL_PKG_MIRRORS[@]}"; do
        gfl_write_sources "$m"
        if gfl_apt_update_ok; then
            gfl_log "APT mirror selected: $m"
            apt-get -f install -y -o Dpkg::Options::=--force-confdef -o Dpkg::Options::=--force-confold >>"$GFL_LOG" 2>&1 || true
            command -v curl >/dev/null 2>&1 || gfl_pm_install curl || true
            return 0
        fi
        gfl_log "APT mirror failed: $m"
    done
    # Offline install fallback: leave a complete ubuntu.sources (including -security) pointing
    # at the primary mirror rather than Subiquity's temporary `disable_suites: [security]` file.
    if [ -n "${GFL_PKG_MIRRORS[0]:-}" ]; then
        gfl_write_sources "${GFL_PKG_MIRRORS[0]}"
    fi
    return 1
}

gfl_language_support() {
    local loc=${GFL_LOCALE%%.*} short pkgs=""
    short=${loc%%_*}
    [ "$short" = en ] && return 0
    case $loc in
    zh_CN | zh_SG) short=zh-hans ;;
    zh_TW | zh_HK) short=zh-hant ;;
    esac
    gfl_pm_install "language-pack-$short" || return 1
    gfl_pm_install_each "language-pack-gnome-$short" || true
    if command -v check-language-support >/dev/null 2>&1; then
        pkgs=$(check-language-support -l "$loc" 2>/dev/null || true)
        [ -n "$pkgs" ] || pkgs=$(check-language-support -l "$short" 2>/dev/null || true)
    fi
    if [ -n "$pkgs" ]; then
        # shellcheck disable=SC2086 # word splitting of the package list is intended
        gfl_pm_install_each $pkgs || true
    fi
    return 0
}

# Ensure a system-wide dconf database exists and write a keyfile into it.
gfl_dconf_write() {
    local name=$1 content=$2
    command -v dconf >/dev/null 2>&1 || gfl_pm_install dconf-cli || return 1
    mkdir -p /etc/dconf/profile /etc/dconf/db/local.d
    if [ ! -f /etc/dconf/profile/user ]; then
        printf 'user-db:user\nsystem-db:local\n' >/etc/dconf/profile/user
    elif ! grep -q '^system-db:local' /etc/dconf/profile/user; then
        printf 'system-db:local\n' >>/etc/dconf/profile/user
    fi
    printf '%s\n' "$content" >"/etc/dconf/db/local.d/$name"
    dconf update
}

# GNOME uses IBus natively: the most reliable choice on Ubuntu's Wayland session.
gfl_ime() {
    local pkg engine xkb
    case $GFL_IME in
    pinyin) pkg=ibus-libpinyin engine=libpinyin ;;
    mozc) pkg=ibus-mozc engine=mozc-jp ;;
    hangul) pkg=ibus-hangul engine=hangul ;;
    *) return 0 ;;
    esac
    gfl_pm_install ibus "$pkg" || return 1
    xkb=$GFL_KEYBOARD_LAYOUT
    [ -n "${GFL_KEYBOARD_VARIANT:-}" ] && xkb="$xkb+$GFL_KEYBOARD_VARIANT"
    gfl_dconf_write 10-goforlinux-input "[org/gnome/desktop/input-sources]
sources=[('xkb', '$xkb'), ('ibus', '$engine')]"
}

gfl_cjk_fonts() {
    gfl_pm_install fonts-noto-cjk
}

# ubuntu-restricted-addons = codecs without the Microsoft-fonts EULA download that
# frequently hangs installs behind slow networks.
gfl_codecs() {
    gfl_pm_install ubuntu-restricted-addons || return 1
    gfl_pm_install_each libavcodec-extra gstreamer1.0-vaapi || true
    return 0
}

gfl_gpu_drivers() {
    local unit
    if ! gfl_has_nvidia; then
        gfl_log "no NVIDIA GPU detected; open-source drivers are already in place"
        return 0
    fi
    # ubuntu-drivers installs the recommended driver with Secure-Boot-signed modules.
    command -v ubuntu-drivers >/dev/null 2>&1 || gfl_pm_install ubuntu-drivers-common || return 1
    ubuntu-drivers install >>"$GFL_LOG" 2>&1 || return 1
    if command -v systemctl >/dev/null 2>&1; then
        for unit in nvidia-suspend.service nvidia-hibernate.service nvidia-resume.service; do
            if [ -e "/lib/systemd/system/$unit" ] || [ -e "/usr/lib/systemd/system/$unit" ]; then
                systemctl enable "$unit" >>"$GFL_LOG" 2>&1 || true
            fi
        done
    fi
    return 0
}

gfl_enable_i386() {
    if ! dpkg --print-foreign-architectures | grep -qx i386; then
        dpkg --add-architecture i386 || return 1
    fi
    gfl_is_done i386-apt-lists && return 0
    gfl_apt_update_ok && gfl_mark i386-apt-lists
}

gfl_preseed_steam() {
    local owner
    for owner in steam steam-installer; do
        printf '%s steam/question select I AGREE\n%s steam/license note \n' "$owner" "$owner" |
            debconf-set-selections 2>/dev/null || true
    done
}

# Unlock Variable Refresh Rate (FreeSync / G-Sync Compatible), fractional scaling, and crisp
# XWayland game rendering on 2K/4K HiDPI displays in GNOME Mutter.
gfl_distro_gaming_offline() {
    [ -z "${GFL_ROOT_PREFIX:-}" ] || return 0
    gfl_dconf_write 25-goforlinux-gaming "[org/gnome/mutter]
experimental-features=['variable-refresh-rate', 'scale-monitor-framebuffer', 'xwayland-native-scaling']" || true
    return 0
}

gfl_gaming() {
    gfl_enable_i386 || return 1
    gfl_pm_install gamemode mesa-vulkan-drivers mesa-vulkan-drivers:i386 libvulkan1:i386 || return 1
    gfl_pm_install_each mangohud steam-devices || true
    return 0
}

gfl_dev_toolchain() {
    gfl_pm_install build-essential git curl wget cmake pkg-config python3-venv python3-pip || return 1
    gfl_pm_install_each ripgrep tmux fonts-jetbrains-mono || true
    return 0
}

gfl_container_runtime() {
    case "${GFL_CONTAINER_RUNTIME:-none}" in
    none | "")
        return 0
        ;;
    podman_rootless)
        gfl_pm_install podman uidmap || return 1
        gfl_pm_install_each slirp4netns passt podman-compose || true
        return 0
        ;;
    docker)
        gfl_pm_install docker.io || return 1
        gfl_pm_install_each docker-compose-v2 docker-compose docker-buildx || true
        if command -v systemctl >/dev/null 2>&1; then
            systemctl enable docker.service >>"$GFL_LOG" 2>&1 || true
        fi
        return 0
        ;;
    esac
    return 0
}

gfl_ssh_server() {
    gfl_pm_install openssh-server || return 1
    if command -v systemctl >/dev/null 2>&1; then
        systemctl enable ssh.service >>"$GFL_LOG" 2>&1 ||
            systemctl enable sshd.service >>"$GFL_LOG" 2>&1 || true
    fi
    return 0
}

gfl_native_apps() {
    local rc=0 i f p id tmpdir
    if [ "${#GFL_APT_PACKAGES[@]}" -gt 0 ]; then
        for p in "${GFL_APT_PACKAGES[@]}"; do
            case $p in steam*) gfl_enable_i386 && gfl_preseed_steam ;; esac
        done
        gfl_pm_install_each "${GFL_APT_PACKAGES[@]}" || rc=1
    fi
    if [ "${#GFL_DIRECT_URLS[@]}" -gt 0 ]; then
        tmpdir=$(gfl_make_pkg_tmpdir)
        for i in "${!GFL_DIRECT_URLS[@]}"; do
            id=${GFL_DIRECT_IDS[$i]}
            if gfl_is_done "direct-$id"; then
                gfl_clear_failure "app:$id"
                continue
            fi
            local cached_deb=""
            cached_deb=$(gfl_offline_direct_pkg "$id" deb "${GFL_DIRECT_SHA256[$i]}" || true)
            f="$tmpdir/gfl-pkg-$i.deb"
            if [ -n "$cached_deb" ] && cp -f "$cached_deb" "$f" && chmod 0644 "$f" &&
                { gfl_pm_install "$f" || dpkg -i "$f" >>"$GFL_LOG" 2>&1; }; then
                gfl_mark "direct-$id"
                gfl_clear_failure "app:$id"
                rm -f "$f"
                continue
            fi
            if gfl_download "${GFL_DIRECT_URLS[$i]}" "$f" "${GFL_DIRECT_SHA256[$i]}" &&
                chmod 0644 "$f" &&
                gfl_pm_install "$f"; then
                gfl_mark "direct-$id"
                gfl_clear_failure "app:$id"
            else
                gfl_fail "app:$id"
                rc=1
            fi
            rm -f "$f"
        done
        rm -rf "$tmpdir"
    fi
    return $rc
}

gfl_flatpak_base() {
    gfl_pm_install flatpak || return 1
    gfl_pm_install_each gnome-software-plugin-flatpak libnotify-bin || true
    return 0
}

gfl_windows_like() {
    gfl_dconf_write 20-goforlinux-layout "[org/gnome/shell/extensions/dash-to-dock]
dock-position='BOTTOM'
extend-height=true
dock-fixed=true
click-action='minimize'

[org/gnome/desktop/wm/preferences]
button-layout='appmenu:minimize,maximize,close'"
}

gfl_autologin() {
    local conf=/etc/gdm3/custom.conf
    mkdir -p /etc/gdm3
    [ -f "$conf" ] || printf '[daemon]\n' >"$conf"
    grep -q '^\[daemon\]' "$conf" || printf '[daemon]\n' >>"$conf"
    sed -i '/^AutomaticLogin\(Enable\)\?=/d' "$conf"
    sed -i "/^\[daemon\]/a AutomaticLoginEnable=true\nAutomaticLogin=${GFL_USERNAME}" "$conf"
}
