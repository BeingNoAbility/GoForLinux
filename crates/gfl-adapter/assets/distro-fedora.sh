#!/usr/bin/env bash
# GoForLinux distro backend: Fedora (KDE Plasma). Sourced by provision.sh.

gfl_dnf() {
    dnf -y "$@" >>"$GFL_LOG" 2>&1
}

gfl_pm_install() {
    gfl_dnf install --skip-unavailable "$@"
}

gfl_dnf_conf_set() {
    local key=$1 value=$2 conf=/etc/dnf/dnf.conf
    [ -f "$conf" ] || printf '[main]\n' >"$conf"
    if grep -q "^${key}=" "$conf"; then
        sed -i "s|^${key}=.*|${key}=${value}|" "$conf"
    else
        sed -i "/^\[main\]/a ${key}=${value}" "$conf"
    fi
}

# Space-separated baseurl list: "<mirror>/<suffix> <mirror2>/<suffix> ..."
gfl_baseurls() {
    local suffix=$1 out="" m
    shift
    for m in "$@"; do
        out="$out ${m%/}/$suffix"
    done
    printf '%s' "${out# }"
}

gfl_setup_mirrors() {
    # Low-speed abort + parallelism: a dying mirror is dropped instead of stalling.
    gfl_dnf_conf_set max_parallel_downloads 10
    gfl_dnf_conf_set timeout 20
    gfl_dnf_conf_set minrate 30k
    [ -n "${GFL_PROXY_HTTPS:-${GFL_PROXY_HTTP:-}}" ] && gfl_dnf_conf_set proxy "${GFL_PROXY_HTTPS:-$GFL_PROXY_HTTP}"

    local override=/etc/dnf/repos.override.d/80-goforlinux.repo
    if [ "${GFL_DNF_OVERRIDE:-0}" = 1 ]; then
        # Regions where MirrorManager's picks are unreliable: pin the speed-tested chain
        # (DNF fails over between baseurls in order; the official redirector is last).
        mkdir -p /etc/dnf/repos.override.d
        {
            echo "# Managed by GoForLinux (speed-tested mirror chain). Delete to restore Fedora defaults."
            echo "[fedora]"
            echo "metalink="
            echo "baseurl=$(gfl_baseurls "releases/\$releasever/Everything/\$basearch/os/" "${GFL_PKG_MIRRORS[@]}")"
            echo
            echo "[updates]"
            echo "metalink="
            echo "baseurl=$(gfl_baseurls "updates/\$releasever/Everything/\$basearch/" "${GFL_PKG_MIRRORS[@]}")"
        } >"$override"
    fi
    if gfl_retry 2 gfl_dnf makecache; then
        return 0
    fi
    if [ -f "$override" ]; then
        gfl_log "pinned mirrors failed; falling back to Fedora's MirrorManager"
        rm -f "$override"
        gfl_retry 2 gfl_dnf makecache && return 0
    fi
    return 1
}

gfl_rpmfusion() {
    if rpm -q rpmfusion-free-release rpmfusion-nonfree-release >/dev/null 2>&1; then
        return 0
    fi
    local base v=$GFL_FEDORA_VERSION
    for base in "${GFL_RPMFUSION_MIRRORS[@]}"; do
        base=${base%/}
        if gfl_dnf install "$base/free/fedora/rpmfusion-free-release-$v.noarch.rpm" \
            "$base/nonfree/fedora/rpmfusion-nonfree-release-$v.noarch.rpm"; then
            gfl_log "RPM Fusion enabled via $base"
            if [ "${GFL_DNF_OVERRIDE:-0}" = 1 ]; then
                mkdir -p /etc/dnf/repos.override.d
                {
                    echo "# Managed by GoForLinux"
                    local kind
                    for kind in free nonfree; do
                        echo "[rpmfusion-$kind]"
                        echo "metalink="
                        echo "baseurl=$(gfl_baseurls "$kind/fedora/releases/\$releasever/Everything/\$basearch/os/" "${GFL_RPMFUSION_MIRRORS[@]}")"
                        echo "[rpmfusion-$kind-updates]"
                        echo "metalink="
                        echo "baseurl=$(gfl_baseurls "$kind/fedora/updates/\$releasever/\$basearch/" "${GFL_RPMFUSION_MIRRORS[@]}")"
                    done
                } >/etc/dnf/repos.override.d/81-goforlinux-rpmfusion.repo
            fi
            gfl_dnf makecache || true
            return 0
        fi
        gfl_log "RPM Fusion mirror failed: $base"
    done
    return 1
}

gfl_language_support() {
    local loc=${GFL_LOCALE%%.*} short
    short=${loc%%_*}
    [ "$short" = en ] && return 0
    gfl_pm_install "langpacks-$loc" || gfl_pm_install "langpacks-$short"
}

# KDE Plasma (Wayland) works best with Fcitx 5 wired in as KWin's input method.
gfl_ime() {
    local engine_pkg im
    case $GFL_IME in
    pinyin) engine_pkg=fcitx5-chinese-addons im=pinyin ;;
    mozc) engine_pkg=fcitx5-mozc im=mozc ;;
    hangul) engine_pkg=fcitx5-hangul im=hangul ;;
    *) return 0 ;;
    esac
    gfl_pm_install fcitx5 fcitx5-autostart fcitx5-configtool kcm-fcitx5 fcitx5-qt fcitx5-gtk "$engine_pkg" || return 1
    rpm -q fcitx5 >/dev/null 2>&1 || return 1
    mkdir -p /etc/xdg
    if ! grep -q 'org.fcitx.Fcitx5.desktop' /etc/xdg/kwinrc 2>/dev/null; then
        # shellcheck disable=SC2016 # `[$e]` is KConfig syntax, not a shell expansion
        printf '\n[Wayland]\nInputMethod[$e]=/usr/share/applications/org.fcitx.Fcitx5.desktop\n' >>/etc/xdg/kwinrc
    fi
    local layout=$GFL_KEYBOARD_LAYOUT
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
}

gfl_cjk_fonts() {
    gfl_pm_install google-noto-sans-cjk-fonts google-noto-serif-cjk-fonts
}

gfl_codecs() {
    gfl_rpmfusion || return 1
    gfl_dnf swap ffmpeg-free ffmpeg --allowerasing || return 1
    gfl_dnf update @multimedia --setopt=install_weak_deps=False --exclude=PackageKit-gstreamer-plugin || true
    if gfl_has_amd_gpu; then
        gfl_dnf swap mesa-va-drivers mesa-va-drivers-freeworld --allowerasing || true
        gfl_dnf swap mesa-vdpau-drivers mesa-vdpau-drivers-freeworld --allowerasing || true
    fi
    if gfl_has_intel_gpu; then
        gfl_pm_install intel-media-driver || true
    fi
    return 0
}

gfl_gpu_drivers() {
    if ! gfl_has_nvidia; then
        gfl_log "no NVIDIA GPU detected; Mesa drivers are already in place"
        return 0
    fi
    if ! gfl_secure_boot_disabled; then
        # Unsigned akmod modules cannot load under Secure Boot; installing them would leave
        # the user without acceleration and with nouveau blacklisted. Explain instead.
        mkdir -p /usr/share/goforlinux
        cat >/usr/share/goforlinux/NVIDIA-SECURE-BOOT.txt <<'EOF'
GoForLinux detected an NVIDIA GPU with Secure Boot enabled (or undetectable).
The proprietary NVIDIA driver was NOT installed automatically, because Fedora builds
it locally and Secure Boot would block the unsigned module.

Your PC works with the open-source driver. To install the NVIDIA driver later, follow:
https://rpmfusion.org/Howto/Secure%20Boot  and then  https://rpmfusion.org/Howto/NVIDIA
EOF
        gfl_log "NVIDIA + Secure Boot: proprietary driver skipped (see /usr/share/goforlinux/NVIDIA-SECURE-BOOT.txt)"
        return 0
    fi
    gfl_rpmfusion || return 1
    gfl_pm_install akmod-nvidia xorg-x11-drv-nvidia-cuda
}

gfl_gaming() {
    gfl_pm_install gamemode mangohud vulkan-loader.i686 mesa-vulkan-drivers.i686
}

gfl_native_apps() {
    local rc=0 i f
    if [ "${GFL_DNF_NEEDS_RPMFUSION:-0}" = 1 ]; then
        gfl_rpmfusion || rc=1
    fi
    if [ "${#GFL_DNF_PACKAGES[@]}" -gt 0 ]; then
        gfl_pm_install "${GFL_DNF_PACKAGES[@]}" || rc=1
    fi
    for i in "${!GFL_DIRECT_URLS[@]}"; do
        f="/tmp/gfl-pkg-$i.rpm"
        if gfl_download "${GFL_DIRECT_URLS[$i]}" "$f" "${GFL_DIRECT_SHA256[$i]}" && gfl_dnf install "$f"; then
            gfl_clear_failure "app:${GFL_DIRECT_IDS[$i]}"
        else
            gfl_fail "app:${GFL_DIRECT_IDS[$i]}"
            rc=1
        fi
        rm -f "$f"
    done
    return $rc
}

gfl_flatpak_base() {
    command -v flatpak >/dev/null 2>&1 || gfl_pm_install flatpak
}

# Fedora KDE already ships a bottom taskbar + start menu; nothing to change.
gfl_windows_like() {
    gfl_log "KDE Plasma already uses a Windows-like layout"
    return 0
}

gfl_autologin() {
    mkdir -p /etc/sddm.conf.d
    printf '[Autologin]\nUser=%s\nSession=plasma\n' "$GFL_USERNAME" >/etc/sddm.conf.d/50-goforlinux-autologin.conf
}
