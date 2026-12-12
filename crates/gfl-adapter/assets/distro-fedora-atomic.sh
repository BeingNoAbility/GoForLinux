#!/usr/bin/env bash
# GoForLinux distro backend: Fedora Atomic / Bazzite (`fedora-atomic-v1`).
#
# Immutable OSTree / `bootc` contract:
# - `/usr` is read-only (`ro`); `/etc` and `/var` (including `/usr/local` -> `/var/usrlocal`
#   and `/var/lib/flatpak`) are writable.
# - NEVER invoke `dnf` or mutate `/usr`. Steam, GPU drivers (AMD/Intel Mesa or NVIDIA Open),
#   GameMode, MangoHud, multimedia codecs, CJK fonts, Podman/Distrobox, and Fcitx5/IBus are
#   pre-baked in the official Bazzite OCI image; user-selected desktop apps install as system
#   Flatpaks (offline from `GFLCACHE` during `%post` when bundled, or via speed-tested Flathub).

gfl_setup_mirrors() {
    # No DNF repositories are queried on immutable `fedora-atomic-v1`; proxy settings are
    # persisted in `/etc/environment.d/` (0644 when unauthenticated; skipped if credentials
    # are embedded so secrets never leak to world-readable files).
    local root_prefix=${GFL_ROOT_PREFIX:-}
    local env_dir="${root_prefix}/etc/environment.d"
    local proxy_url=${GFL_PROXY_HTTPS:-${GFL_PROXY_HTTP:-}}
    if [ -n "$proxy_url" ] && [[ "$proxy_url" != *"@"* ]]; then
        mkdir -p "$env_dir"
        cat >"$env_dir/95-goforlinux-proxy.conf" <<EOF
# Managed by GoForLinux
HTTPS_PROXY=$proxy_url
https_proxy=$proxy_url
HTTP_PROXY=${GFL_PROXY_HTTP:-$proxy_url}
http_proxy=${GFL_PROXY_HTTP:-$proxy_url}
NO_PROXY=${GFL_NO_PROXY:-localhost,127.0.0.1,::1}
no_proxy=${GFL_NO_PROXY:-localhost,127.0.0.1,::1}
EOF
        chmod 0644 "$env_dir/95-goforlinux-proxy.conf" 2>/dev/null || true
    fi
    return 0
}

gfl_language_support() {
    gfl_log "Fedora Atomic / Bazzite ships pre-baked glibc/KDE/GNOME locales for ${GFL_LOCALE:-en_US.UTF-8}"
    return 0
}

# Configure Wayland input method profile (`fcitx5` on KDE Plasma variants, `ibus` dconf fallback on GNOME).
gfl_ime() {
    local im="" ibus_engine=""
    case "${GFL_IME:-none}" in
    pinyin)
        im=pinyin
        ibus_engine="libpinyin"
        ;;
    mozc)
        im=mozc
        ibus_engine="mozc-jp"
        ;;
    hangul)
        im=hangul
        ibus_engine="hangul"
        ;;
    *)
        return 0
        ;;
    esac

    local root_prefix=${GFL_ROOT_PREFIX:-}
    if command -v fcitx5 >/dev/null 2>&1 || [ -f "${root_prefix}/usr/share/applications/org.fcitx.Fcitx5.desktop" ]; then
        mkdir -p "${root_prefix}/etc/xdg"
        if ! grep -q 'org.fcitx.Fcitx5.desktop' "${root_prefix}/etc/xdg/kwinrc" 2>/dev/null; then
            # shellcheck disable=SC2016 # `[$e]` is KConfig syntax
            printf '\n[Wayland]\nInputMethod[$e]=/usr/share/applications/org.fcitx.Fcitx5.desktop\n' >>"${root_prefix}/etc/xdg/kwinrc"
        fi
        local layout=${GFL_KEYBOARD_LAYOUT:-us}
        [ -n "${GFL_KEYBOARD_VARIANT:-}" ] && layout="$layout-$GFL_KEYBOARD_VARIANT"
        gfl_write_user_file ".config/fcitx5/profile" "[Groups/0]
Name=Default
Default Layout=$layout
DefaultIM=$im

[Groups/0/Items/0]
Name=keyboard-$layout
Layout=

[Groups/0/Items/1]
Name=$im
Layout=

[GroupOrder]
0=Default"
        return 0
    fi

    if command -v dconf >/dev/null 2>&1; then
        local xkb=${GFL_KEYBOARD_LAYOUT:-us}
        [ -n "${GFL_KEYBOARD_VARIANT:-}" ] && xkb="${xkb}+${GFL_KEYBOARD_VARIANT}"
        mkdir -p "${root_prefix}/etc/dconf/profile" "${root_prefix}/etc/dconf/db/local.d"
        if [ ! -f "${root_prefix}/etc/dconf/profile/user" ]; then
            printf 'user-db:user\nsystem-db:local\n' >"${root_prefix}/etc/dconf/profile/user"
        fi
        cat >"${root_prefix}/etc/dconf/db/local.d/30-goforlinux-ime" <<EOF
[org/gnome/desktop/input-sources]
sources=[('xkb', '$xkb'), ('ibus', '$ibus_engine')]
EOF
        if [ -z "$root_prefix" ]; then
            dconf update 2>/dev/null || true
        fi
    fi
    return 0
}

gfl_cjk_fonts() {
    gfl_log "Fedora Atomic / Bazzite ships pre-baked Google Noto CJK fonts"
    return 0
}

gfl_codecs() {
    gfl_log "Fedora Atomic / Bazzite ships pre-baked hardware VA-API & FFmpeg codecs"
    return 0
}

gfl_gpu_drivers() {
    gfl_log "Fedora Atomic / Bazzite ships pre-baked Mesa & NVIDIA Open kernel drivers in the image"
    return 0
}

gfl_distro_gaming_offline() {
    return 0
}

gfl_gaming() {
    gfl_sync_gamemode_group || true
    return 0
}

gfl_dev_toolchain() {
    # Immutable host uses pre-baked `git` + `distrobox` / `ujust`; create an informational hint
    # file if `distrobox` is present without mutating `/usr`.
    if [ "${GFL_REGION:-}" = "cn" ]; then
        gfl_dev_cn_mirrors || true
    fi
    gfl_log "Fedora Atomic developer workflow ready (git / distrobox / ujust pre-baked)"
    return 0
}

gfl_container_runtime() {
    case "${GFL_CONTAINER_RUNTIME:-none}" in
    none | "")
        return 0
        ;;
    podman_rootless)
        gfl_sync_container_access || true
        return 0
        ;;
    docker)
        if command -v systemctl >/dev/null 2>&1; then
            if [ -e /usr/lib/systemd/system/docker.service ] || [ -e /usr/lib/systemd/system/docker.socket ]; then
                systemctl enable docker.socket >>"$GFL_LOG" 2>&1 ||
                    systemctl enable docker.service >>"$GFL_LOG" 2>&1 || true
            elif [ -e /usr/lib/systemd/system/podman.socket ]; then
                systemctl enable podman.socket >>"$GFL_LOG" 2>&1 || true
            fi
        fi
        gfl_sync_container_access || true
        return 0
        ;;
    esac
    return 0
}

gfl_ssh_server() {
    if command -v systemctl >/dev/null 2>&1; then
        systemctl enable sshd.service >>"$GFL_LOG" 2>&1 || true
    fi
    return 0
}

gfl_native_apps() {
    # All curated apps on `fedora-atomic-v1` are resolved to pre-baked binaries (`steam`) or
    # system Flatpaks (`GFL_FLATPAKS`) by `RemoteCatalog::resolve_software_for_distro`.
    return 0
}

gfl_flatpak_base() {
    command -v flatpak >/dev/null 2>&1
}

gfl_windows_like() {
    local root_prefix=${GFL_ROOT_PREFIX:-}
    if [ -d "${root_prefix}/etc/dconf" ] && command -v dconf >/dev/null 2>&1 && [ ! -f "${root_prefix}/usr/bin/startplasma-wayland" ]; then
        mkdir -p "${root_prefix}/etc/dconf/profile" "${root_prefix}/etc/dconf/db/local.d"
        [ -f "${root_prefix}/etc/dconf/profile/user" ] || printf 'user-db:user\nsystem-db:local\n' >"${root_prefix}/etc/dconf/profile/user"
        cat >"${root_prefix}/etc/dconf/db/local.d/20-goforlinux-layout" <<'EOF'
[org/gnome/desktop/wm/preferences]
button-layout='appmenu:minimize,maximize,close'
EOF
        if [ -z "$root_prefix" ]; then
            dconf update 2>/dev/null || true
        fi
    fi
    gfl_log "desktop layout configured for Fedora Atomic"
    return 0
}

gfl_autologin() {
    local root_prefix=${GFL_ROOT_PREFIX:-}
    local content
    content=$(printf '[Autologin]\nUser=%s\nSession=plasma\n' "$GFL_USERNAME")
    mkdir -p "${root_prefix}/etc/sddm.conf.d"
    printf '%s\n' "$content" >"${root_prefix}/etc/sddm.conf.d/50-goforlinux-autologin.conf"
    if command -v plasmalogin >/dev/null 2>&1 ||
        [ -e "${root_prefix}/usr/lib/systemd/system/plasmalogin.service" ] ||
        [ -d "${root_prefix}/etc/plasmalogin.conf.d" ]; then
        mkdir -p "${root_prefix}/etc/plasmalogin.conf.d"
        printf '%s\n' "$content" >"${root_prefix}/etc/plasmalogin.conf.d/50-goforlinux-autologin.conf"
    fi
    if [ -d "${root_prefix}/etc/gdm" ] && [ ! -f "${root_prefix}/usr/bin/startplasma-wayland" ]; then
        local gdm_conf="${root_prefix}/etc/gdm/custom.conf"
        [ -f "$gdm_conf" ] || printf '[daemon]\n' >"$gdm_conf"
        grep -q '^\[daemon\]' "$gdm_conf" || printf '[daemon]\n' >>"$gdm_conf"
        sed -i '/^AutomaticLogin\(Enable\)\?=/d' "$gdm_conf"
        sed -i "/^\[daemon\]/a AutomaticLoginEnable=true\nAutomaticLogin=${GFL_USERNAME}" "$gdm_conf"
    fi
}
