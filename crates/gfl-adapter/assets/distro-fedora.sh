#!/usr/bin/env bash
# GoForLinux distro backend: Fedora (KDE Plasma). Sourced by provision.sh.

gfl_dnf() {
    dnf -y "$@" >>"$GFL_LOG" 2>&1
}

gfl_pm_install() {
    gfl_dnf install "$@"
}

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

gfl_dnf_conf_set() {
    local key=$1 value=$2 conf=/etc/dnf/dnf.conf
    mkdir -p /etc/dnf
    [ -f "$conf" ] || printf '[main]\n' >"$conf"
    chmod 0644 "$conf" 2>/dev/null || true
    grep -q '^\[main\]' "$conf" || printf '[main]\n' >>"$conf"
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
    local proxy_url=${GFL_PROXY_HTTPS:-${GFL_PROXY_HTTP:-}}
    if [ -n "$proxy_url" ]; then
        # Keep /etc/dnf/dnf.conf world-readable (0644) so unprivileged `dnf search`/`Discover`
        # keep working; isolate authenticated proxies in a 0600 DNF5 drop-in.
        mkdir -p /etc/dnf/libdnf5.conf.d
        if [[ "$proxy_url" == *"@"* ]]; then
            install -m 0600 /dev/null /etc/dnf/libdnf5.conf.d/95-goforlinux-proxy.conf
            printf '[main]\nproxy=%s\n' "$proxy_url" >/etc/dnf/libdnf5.conf.d/95-goforlinux-proxy.conf
        else
            gfl_dnf_conf_set proxy "$proxy_url"
        fi
    fi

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
    local base v=$GFL_FEDORA_VERSION tmpdir free_rpm nonfree_rpm
    local gpg_dir=${GFL_DISTRO_GPG_DIR:-/usr/share/distribution-gpg-keys/rpmfusion}
    local free_key="$gpg_dir/RPM-GPG-KEY-rpmfusion-free-fedora-$v"
    local nonfree_key="$gpg_dir/RPM-GPG-KEY-rpmfusion-nonfree-fedora-$v"
    tmpdir=$(gfl_make_pkg_tmpdir) || return 1
    free_rpm="$tmpdir/rpmfusion-free-release-$v.noarch.rpm"
    nonfree_rpm="$tmpdir/rpmfusion-nonfree-release-$v.noarch.rpm"

    if [ -f "$free_key" ] && [ -f "$nonfree_key" ] && command -v rpmkeys >/dev/null 2>&1; then
        if ! rpmkeys --import "$free_key" "$nonfree_key" >>"$GFL_LOG" 2>&1; then
            gfl_log "failed to import pre-installed RPM Fusion GPG keys"
            rm -rf "$tmpdir"
            return 1
        fi
    fi

    for base in "${GFL_RPMFUSION_MIRRORS[@]}"; do
        base=${base%/}
        rm -f "$free_rpm" "$nonfree_rpm"
        if ! gfl_download "$base/free/fedora/rpmfusion-free-release-$v.noarch.rpm" "$free_rpm" ||
            ! gfl_download "$base/nonfree/fedora/rpmfusion-nonfree-release-$v.noarch.rpm" "$nonfree_rpm"; then
            gfl_log "RPM Fusion package download failed from mirror: $base"
            continue
        fi
        chmod 0644 "$free_rpm" "$nonfree_rpm"
        if [ -f "$free_key" ] && [ -f "$nonfree_key" ] && command -v rpmkeys >/dev/null 2>&1; then
            if ! rpmkeys --checksig "$free_rpm" "$nonfree_rpm" >>"$GFL_LOG" 2>&1; then
                gfl_log "RPM Fusion GPG signature check failed for mirror: $base"
                continue
            fi
        fi
        if gfl_dnf install "$free_rpm" "$nonfree_rpm"; then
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
            rm -rf "$tmpdir"
            return 0
        fi
        gfl_log "RPM Fusion mirror failed: $base"
    done
    rm -rf "$tmpdir"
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
    gfl_dnf group install --with-optional multimedia --setopt=install_weak_deps=False --exclude=PackageKit-gstreamer-plugin ||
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
    local sb_state root_prefix=${GFL_ROOT_PREFIX:-} doc_dir app_dir bin_dir guide helper desktop_entry home desktop_dir
    sb_state=$(gfl_secure_boot_state)
    case "$sb_state" in
    unknown)
        gfl_log "Secure Boot state undetectable in chroot; deferring NVIDIA driver check to first boot"
        return 1
        ;;
    disabled)
        gfl_rpmfusion || return 1
        gfl_pm_install akmod-nvidia xorg-x11-drv-nvidia-cuda || return 1
        rm -f "$GFL_STATE_DIR/nvidia-mok-pending" 2>/dev/null || true
        if ! gfl_in_chroot && [ "${GFL_SKIP_HOST_PROBES:-0}" != 1 ] && command -v akmods >/dev/null 2>&1; then
            akmods --force >>"$GFL_LOG" 2>&1 || true
        fi
        return 0
        ;;
    enabled)
        doc_dir="$root_prefix/usr/share/goforlinux"
        app_dir="$root_prefix/usr/share/applications"
        bin_dir="$root_prefix/usr/local/bin"
        guide="$doc_dir/NVIDIA-SECURE-BOOT.txt"
        helper="$bin_dir/gfl-setup-nvidia-mok"
        mkdir -p "$doc_dir" "$app_dir" "$bin_dir" "$GFL_STATE_DIR"
        if ! command -v nvidia-smi >/dev/null 2>&1; then
            : >"$GFL_STATE_DIR/nvidia-mok-pending"
        fi
        cat >"$guide" <<'EOF'
GoForLinux detected an NVIDIA GPU with UEFI Secure Boot enabled.
检测到本机配备 NVIDIA 独立显卡且主板开启了 UEFI Secure Boot。

Why wasn't the driver installed silently? / 为什么没有静默硬装驱动？
Fedora compiles the NVIDIA kernel module locally (akmod-nvidia), and UEFI Secure Boot
blocks unsigned kernel modules until you enroll a local Machine Owner Key (MOK).
Your PC is currently running safely with the built-in open-source driver.

One-click interactive wizard / 一键交互配置向导：
  Run `gfl-setup-nvidia-mok` in Konsole (or double-click the desktop shortcut).

Manual steps / 手动步骤：
  1. sudo dnf install -y kmodtool akmods mokutil openssl
     sudo kmodgenca -a
     sudo mokutil --import /etc/pki/akmods/certs/public_key.der
  2. Reboot -> select "Enroll MOK" -> "Continue" -> "Yes" -> enter the password you set.
  3. After rebooting into Fedora:
     sudo dnf install -y akmod-nvidia xorg-x11-drv-nvidia-cuda

Official step-by-step guides:
  https://rpmfusion.org/Howto/Secure%20Boot
  https://rpmfusion.org/Howto/NVIDIA
EOF
        chmod 0644 "$guide"

        cat >"$helper" <<'EOF'
#!/usr/bin/env bash
# GoForLinux interactive Fedora NVIDIA + Secure Boot MOK enrollment wizard.
set -euo pipefail

if [ "${EUID:-$(id -u)}" -ne 0 ]; then
    exec pkexec /usr/bin/bash "$0" "$@"
fi

GFL_LIB_DIR=/usr/local/lib/goforlinux
if [ -r "$GFL_LIB_DIR/gfl.env" ]; then
    # shellcheck source=/dev/null
    . "$GFL_LIB_DIR/gfl.env"
    # shellcheck source=/dev/null
    . "$GFL_LIB_DIR/lib.sh"
    # shellcheck source=/dev/null
    . "$GFL_LIB_DIR/distro-fedora.sh"
    gfl_apply_proxy
fi

echo "============================================================"
echo " GoForLinux — Fedora NVIDIA + Secure Boot MOK Setup Wizard"
echo "============================================================"
echo " [EN] Step 1: Generating local akmods signing key & queuing MOK enrollment."
echo " [中] 第 1 步：自动安装签名工具、启用 RPM Fusion 源并生成本机内核模块签名密钥。"
echo

if declare -F gfl_rpmfusion >/dev/null 2>&1; then
    gfl_rpmfusion || true
fi
dnf -y install kmodtool akmods mokutil openssl

CERT=/etc/pki/akmods/certs/public_key.der
if [ ! -f "$CERT" ]; then
    kmodgenca -a
fi

if mokutil --test-key "$CERT" 2>/dev/null | grep -qi 'already enrolled'; then
    echo " [OK] MOK signing key is already enrolled in UEFI firmware!"
    echo " [中] 检测到本机主板已成功注册 MOK 密钥，正在安装 NVIDIA 闭源驱动 (akmod-nvidia)..."
    dnf -y install akmod-nvidia xorg-x11-drv-nvidia-cuda
    akmods --force || true
    rm -f /var/lib/goforlinux/nvidia-mok-pending 2>/dev/null || true
    echo
    echo " [OK] Driver installed! Reboot once to activate your signed NVIDIA kernel module."
    read -r -p "Press Enter to close / 按回车键退出..." _ || true
    exit 0
fi

echo
echo " [EN] Next, set a simple one-time password (e.g. 8 digits). After rebooting,"
echo "      choose 'Enroll MOK' -> 'Continue' -> 'Yes' on the blue screen and type it once."
echo " [中] 请在下方输入一个简单的一次性 8 位密码（输入时不显示星号）："
echo "      稍后重启电脑出现蓝色 MokManager 界面时，依次选择 Enroll MOK -> Continue -> Yes 并输入该密码。"
echo
mokutil --import "$CERT"

echo
echo " [EN] Installing akmod-nvidia now so your signed module builds automatically..."
echo " [中] 正在预装 akmod-nvidia 驱动包并签名编译，完成后重启完成蓝屏 Enroll MOK 即可生效..."
dnf -y install akmod-nvidia xorg-x11-drv-nvidia-cuda
akmods --force || true
rm -f /var/lib/goforlinux/nvidia-mok-pending 2>/dev/null || true

echo
echo " [OK] Ready! Reboot your PC now and complete 'Enroll MOK' at startup."
read -r -p "Press Enter to close / 按回车键退出..." _ || true
EOF
        chmod 0755 "$helper"

        desktop_entry="[Desktop Entry]
Type=Application
Name=Setup NVIDIA Driver (Secure Boot Guide)
Name[zh_CN]=一键配置 NVIDIA 独显驱动 (Secure Boot MOK 向导)
Comment=Interactive MOK enrollment wizard for installing NVIDIA drivers on Fedora with Secure Boot
Comment[zh_CN]=在不关闭主板 Secure Boot 的前提下引导注册 MOK 密钥并安装 NVIDIA 独显驱动
Exec=/usr/local/bin/gfl-setup-nvidia-mok
Icon=dialog-information
Terminal=true
Categories=System;Settings;"
        printf '%s\n' "$desktop_entry" >"$app_dir/goforlinux-nvidia-sb.desktop"
        chmod 0644 "$app_dir/goforlinux-nvidia-sb.desktop"
        home=$(gfl_user_home)
        if [ -n "$home" ] && [ -d "$home" ]; then
            desktop_dir=$(gfl_user_desktop_dir "$home")
            mkdir -p "$desktop_dir"
            printf '%s\n' "$desktop_entry" >"$desktop_dir/goforlinux-nvidia-sb.desktop"
            chmod 0755 "$desktop_dir/goforlinux-nvidia-sb.desktop"
            chown "$GFL_USERNAME:" "$desktop_dir" "$desktop_dir/goforlinux-nvidia-sb.desktop" 2>/dev/null || true
        fi
        gfl_log "NVIDIA + Secure Boot enabled: wrote guide ($guide), wizard ($helper), and launcher ($app_dir/goforlinux-nvidia-sb.desktop)"
        return 0
        ;;
    esac
    return 1
}

# KDE Plasma 6 Wayland supports Adaptive Sync / VRR natively in Display Configuration.
gfl_distro_gaming_offline() {
    return 0
}

gfl_gaming() {
    gfl_pm_install gamemode mangohud vulkan-loader.i686 mesa-vulkan-drivers.i686 || return 1
    gfl_rpmfusion || true
    gfl_pm_install_each steam-devices || true
    return 0
}

gfl_container_runtime() {
    case "${GFL_CONTAINER_RUNTIME:-none}" in
    none | "")
        return 0
        ;;
    podman_rootless)
        gfl_pm_install podman shadow-utils || return 1
        gfl_pm_install_each passt slirp4netns podman-compose || true
        return 0
        ;;
    docker)
        gfl_pm_install moby-engine || gfl_pm_install docker-cli containerd || return 1
        gfl_pm_install_each docker-compose || true
        if command -v systemctl >/dev/null 2>&1; then
            systemctl enable docker.service >>"$GFL_LOG" 2>&1 || true
        fi
        return 0
        ;;
    esac
    return 0
}

gfl_dev_toolchain() {
    gfl_pm_install gcc gcc-c++ make git curl wget cmake pkgconf-pkg-config python3-pip || return 1
    gfl_pm_install_each ripgrep tmux jetbrains-mono-fonts || true
    return 0
}

gfl_ssh_server() {
    gfl_pm_install openssh-server || return 1
    if command -v systemctl >/dev/null 2>&1; then
        systemctl enable sshd.service >>"$GFL_LOG" 2>&1 || true
    fi
    return 0
}

gfl_native_apps() {
    local rc=0 i f id tmpdir
    if [ "${GFL_DNF_NEEDS_RPMFUSION:-0}" = 1 ]; then
        gfl_rpmfusion || rc=1
    fi
    if [ "${#GFL_DNF_PACKAGES[@]}" -gt 0 ]; then
        gfl_pm_install_each "${GFL_DNF_PACKAGES[@]}" || rc=1
    fi
    if [ "${#GFL_DIRECT_URLS[@]}" -gt 0 ]; then
        tmpdir=$(gfl_make_pkg_tmpdir)
        for i in "${!GFL_DIRECT_URLS[@]}"; do
            id=${GFL_DIRECT_IDS[$i]}
            if gfl_is_done "direct-$id"; then
                gfl_clear_failure "app:$id"
                continue
            fi
            local cached_rpm=""
            cached_rpm=$(gfl_offline_direct_pkg "$id" rpm "${GFL_DIRECT_SHA256[$i]}" || true)
            f="$tmpdir/gfl-pkg-$i.rpm"
            if [ -n "$cached_rpm" ] && cp -f "$cached_rpm" "$f" && chmod 0644 "$f" &&
                { rpm -Uvh --replacepkgs "$f" >>"$GFL_LOG" 2>&1 || gfl_dnf install "$f"; }; then
                gfl_mark "direct-$id"
                gfl_clear_failure "app:$id"
                rm -f "$f"
                continue
            fi
            if gfl_download "${GFL_DIRECT_URLS[$i]}" "$f" "${GFL_DIRECT_SHA256[$i]}" &&
                chmod 0644 "$f" &&
                gfl_dnf install "$f"; then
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
    command -v flatpak >/dev/null 2>&1 || gfl_pm_install flatpak || return 1
    gfl_pm_install_each libnotify || true
    return 0
}

# Fedora KDE already ships a bottom taskbar + start menu; nothing to change.
gfl_windows_like() {
    gfl_log "KDE Plasma already uses a Windows-like layout"
    return 0
}

gfl_autologin() {
    local content
    content=$(printf '[Autologin]\nUser=%s\nSession=plasma\n' "$GFL_USERNAME")
    mkdir -p /etc/sddm.conf.d
    printf '%s\n' "$content" >/etc/sddm.conf.d/50-goforlinux-autologin.conf
    # Fedora KDE 44/45 transitions from SDDM to Plasma Login Manager (`plasmalogin`).
    if command -v plasmalogin >/dev/null 2>&1 ||
        [ -e /usr/lib/systemd/system/plasmalogin.service ] ||
        [ -d /etc/plasmalogin.conf.d ]; then
        mkdir -p /etc/plasmalogin.conf.d
        printf '%s\n' "$content" >/etc/plasmalogin.conf.d/50-goforlinux-autologin.conf
    fi
}
