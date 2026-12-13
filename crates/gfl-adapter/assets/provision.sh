#!/usr/bin/env bash
# GoForLinux provisioning entry point.
#
#   provision.sh install             # during OS installation (chroot into the new system)
#   provision.sh register-firstboot  # during installation: arm background firstboot & welcome notifier
#   provision.sh firstboot           # first boot (non-blocking background systemd unit)
#   provision.sh finalize-firstboot  # ExecStopPost safety net if firstboot times out
#   provision.sh desktop-check       # XDG autostart desktop notification on first user login
#   provision.sh retry               # user-triggered from the "Finish GoForLinux Setup" shortcut
#
# All values come from gfl.env, generated from the user's wizard choices.
set -uo pipefail

GFL_LIB_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
export GFL_LIB_DIR
# shellcheck source=/dev/null
. "$GFL_LIB_DIR/gfl.env"
# shellcheck source=/dev/null
. "$GFL_LIB_DIR/lib.sh"
# shellcheck source=/dev/null
. "$GFL_LIB_DIR/distro-${GFL_FAMILY}.sh"

# Apply proxy variables up front so network checks, Flatpak, and retries always use them.
gfl_apply_proxy

# Desktop, dual-boot, SSH keys, gaming sysctl & autologin tweaks: 100% safe offline.
gfl_offline_stage() {
    if [ "${GFL_DUALBOOT_SAFE:-0}" = 1 ]; then
        gfl_step dualboot-rtc "Aligning dual-boot hardware clock and GRUB menu" gfl_dualboot_tuning || true
    fi
    if [ "${GFL_GAMING:-0}" = 1 ]; then
        gfl_step gaming-offline "Applying gaming kernel & VRR tuning" gfl_gaming_offline_tuning || true
        gfl_step distro-gaming-offline "Applying desktop VRR configuration" gfl_distro_gaming_offline || true
        # Always re-check after package installation so newly created `gamemode` group is picked up.
        gfl_sync_gamemode_group || true
        gfl_install_ntfs_steam_shortcut || true
    fi
    if [ "${GFL_REGION:-}" = "cn" ] &&
        { [ "${GFL_DEV_TOOLCHAIN:-0}" = 1 ] || [ "${GFL_CONTAINER_RUNTIME:-none}" != "none" ]; }; then
        gfl_step dev-cn-mirrors "Configuring CN PyPI, uv, Go, Cargo & container mirrors" gfl_dev_cn_mirrors || true
    fi
    if [ "${GFL_CONTAINER_RUNTIME:-none}" != "none" ]; then
        gfl_sync_container_access || true
    fi
    if [ "${#GFL_SSH_KEYS[@]}" -gt 0 ] || [ "${GFL_SSH_SERVER:-0}" = 1 ]; then
        gfl_step ssh-keys "Installing SSH authorized keys" gfl_setup_ssh_keys || true
    fi
    if [ "${GFL_WINDOWS_LIKE:-0}" = 1 ]; then
        gfl_step windows-like "Applying a familiar Windows-like layout" gfl_windows_like || true
    fi
    if [ "${GFL_AUTOLOGIN:-0}" = 1 ]; then
        gfl_step autologin "Enabling automatic login" gfl_autologin || true
    fi
}

# Everything that needs the package mirrors. Safe to re-run.
gfl_native_stage() {
    if gfl_is_done native; then
        gfl_log "native stage already complete"
        return 0
    fi
    local ok=1
    gfl_progress "Selecting the fastest package mirror"
    if ! gfl_setup_mirrors; then
        gfl_fail "step:mirrors"
        gfl_log "no package mirror reachable; deferring online steps"
        return 1
    fi
    gfl_clear_failure "step:mirrors"
    gfl_step language "Installing language support" gfl_language_support || ok=0
    if [ "${GFL_IME:-none}" != none ]; then
        gfl_step ime "Installing your input method" gfl_ime || ok=0
    fi
    if [ "${GFL_CJK_FONTS:-0}" = 1 ]; then
        gfl_step cjk-fonts "Installing CJK fonts" gfl_cjk_fonts || ok=0
    fi
    if [ "${GFL_CODECS:-0}" = 1 ]; then
        gfl_step codecs "Installing multimedia codecs" gfl_codecs || ok=0
    fi
    if [ "${GFL_AUTO_GPU:-0}" = 1 ]; then
        gfl_step gpu "Checking graphics drivers" gfl_gpu_drivers || ok=0
    fi
    if [ "${GFL_GAMING:-0}" = 1 ]; then
        gfl_step gaming "Setting up gaming tools" gfl_gaming || ok=0
    fi
    if [ "${GFL_DEV_TOOLCHAIN:-0}" = 1 ]; then
        gfl_step dev-toolchain "Installing developer toolchain" gfl_dev_toolchain || ok=0
    fi
    if [ "${GFL_CONTAINER_RUNTIME:-none}" != "none" ]; then
        gfl_step container-runtime "Installing container runtime" gfl_container_runtime || ok=0
    fi
    if [ "${GFL_SSH_SERVER:-0}" = 1 ]; then
        gfl_step ssh-server "Enabling OpenSSH server" gfl_ssh_server || ok=0
    fi
    gfl_step native-apps "Installing your apps" gfl_native_apps || ok=0
    if [ "${#GFL_FLATPAKS[@]}" -gt 0 ]; then
        gfl_step flatpak-base "Preparing Flatpak" gfl_flatpak_base || ok=0
    fi
    if [ "$ok" = 1 ]; then
        gfl_mark native
        return 0
    fi
    return 1
}

gfl_try_offline_direct_only() {
    local i id ext cached tmpdir f
    [ "${#GFL_DIRECT_IDS[@]}" -gt 0 ] || return 0
    case "${GFL_FAMILY:-}" in
    ubuntu) ext=deb ;;
    fedora) ext=rpm ;;
    *) return 0 ;;
    esac
    tmpdir=$(gfl_make_pkg_tmpdir) || return 0
    for i in "${!GFL_DIRECT_IDS[@]}"; do
        id=${GFL_DIRECT_IDS[$i]}
        gfl_is_done "direct-$id" && continue
        cached=$(gfl_offline_direct_pkg "$id" "$ext" "${GFL_DIRECT_SHA256[$i]:-}" || true)
        [ -n "$cached" ] || continue
        f="$tmpdir/gfl-offline-$i.$ext"
        if cp -f "$cached" "$f" && chmod 0644 "$f"; then
            if [ "$ext" = deb ]; then
                if dpkg -i "$f" >>"$GFL_LOG" 2>&1; then
                    gfl_mark "direct-$id"
                    gfl_clear_failure "app:$id"
                else
                    local pkg_name=""
                    if command -v dpkg-deb >/dev/null 2>&1; then
                        pkg_name=$(dpkg-deb -f "$f" Package 2>/dev/null || true)
                    fi
                    if [ -n "$pkg_name" ]; then
                        dpkg --remove --force-remove-reinstreq "$pkg_name" >>"$GFL_LOG" 2>&1 || true
                    fi
                fi
            elif [ "$ext" = rpm ] && rpm -Uvh --replacepkgs "$f" >>"$GFL_LOG" 2>&1; then
                gfl_mark "direct-$id"
                gfl_clear_failure "app:$id"
            fi
        fi
        rm -f "$f"
    done
    rm -rf "$tmpdir"
}

gfl_mark_deferred_items() {
    local id
    if ! gfl_is_done native; then
        gfl_fail "step:native-incomplete"
    fi
    if [ -n "${GFL_DOTFILES_REPO:-}" ] && ! gfl_is_done dotfiles; then
        gfl_fail "step:dotfiles"
    fi
    for id in "${GFL_FLATPAKS[@]}"; do
        if ! command -v flatpak >/dev/null 2>&1 || ! flatpak info --system "$id" >/dev/null 2>&1; then
            gfl_fail "flatpak:$id"
        fi
    done
}

gfl_cmd_install() {
    gfl_log "=== GoForLinux install stage (${GFL_FAMILY}) ==="
    if [ "${GFL_ATOMIC:-0}" = 1 ]; then
        # Immutable OSTree/bootc (`fedora-atomic-v1`): zero DNF calls; native stage is 100% local!
        gfl_native_stage || gfl_log "atomic native configuration reported partial item"
    elif gfl_wait_network 8; then
        gfl_native_stage || gfl_log "some online steps will be retried on first boot"
    else
        gfl_log "offline or captive portal detected during OS install; checking GFLCACHE offline packages"
        gfl_try_offline_direct_only || true
    fi

    # Sideload pre-downloaded Flatpaks from `GFLCACHE` right during OS install (0 internet needed)!
    gfl_flatpak_offline_sideload || true

    if [ -n "${GFL_DOTFILES_REPO:-}" ] && gfl_wait_network 4; then
        gfl_clone_dotfiles || true
    fi
    gfl_offline_stage
    return 0
}

gfl_cmd_register_firstboot() {
    gfl_install_welcome_autostart
    local dotfiles_done=1
    if [ -n "${GFL_DOTFILES_REPO:-}" ] && ! gfl_is_done dotfiles; then
        dotfiles_done=0
    fi
    if gfl_is_done native && gfl_all_flatpaks_installed && [ "$dotfiles_done" = 1 ] && ! gfl_has_failures; then
        gfl_mark firstboot
        gfl_log "all packages, Flatpaks, and settings completed during install; skipping firstboot wait"
        return 0
    fi
    gfl_register_firstboot
    gfl_log "first-boot service armed"
}

gfl_cmd_firstboot() {
    # Prevent laptop lid-close or idle suspend from interrupting package/Flatpak installation
    # without blocking ACPI shutdown/reboot; probe inhibitor availability first and `exec` so
    # `firstboot` never runs twice if terminated mid-run.
    if [ "${GFL_INHIBITED:-0}" != 1 ] && command -v systemd-inhibit >/dev/null 2>&1; then
        if systemd-inhibit --what=sleep:handle-lid-switch:idle --mode=block /usr/bin/true >/dev/null 2>&1; then
            exec env GFL_INHIBITED=1 systemd-inhibit \
                --what=sleep:handle-lid-switch:idle \
                --who=GoForLinux \
                --why="Finishing first-boot app setup" \
                /usr/bin/bash "$GFL_LIB_DIR/provision.sh" firstboot
        fi
        gfl_log "systemd-inhibit unavailable; continuing firstboot without inhibitor lock"
    fi
    local deadline
    deadline=$(($(date +%s) + ${GFL_FIRSTBOOT_BUDGET:-900}))
    gfl_log "=== GoForLinux first boot (background non-blocking) ==="
    gfl_apply_wifi_regdom
    gfl_offline_stage

    # Sideload any remaining Flatpaks/direct packages from `GFLCACHE` if the USB is still attached.
    gfl_try_offline_direct_only || true
    gfl_flatpak_offline_sideload || true
    if [ "${GFL_ATOMIC:-0}" = 1 ]; then
        gfl_native_stage || true
    fi
    if gfl_is_done native && gfl_all_flatpaks_installed &&
        { [ -z "${GFL_DOTFILES_REPO:-}" ] || gfl_is_done dotfiles; } && ! gfl_has_failures; then
        gfl_remove_retry_shortcut
        gfl_mark firstboot
        gfl_unregister_firstboot
        return 0
    fi

    # Fast-exit immediately if offline or behind a campus/hotel Captive Portal HTML login page
    # so the user can open a browser on the desktop, sign in, and click the Retry shortcut.
    if ! gfl_wait_network 15; then
        gfl_log "offline or captive portal detected on first boot; deferring online setup to desktop shortcut"
        gfl_mark_deferred_items
        gfl_install_retry_shortcut
        gfl_mark firstboot
        gfl_unregister_firstboot
        return 0
    fi

    if gfl_native_stage; then
        gfl_clear_failure "step:native-incomplete"
    fi
    gfl_offline_stage
    gfl_flatpak_stage "$deadline" "${GFL_FLATPAKS[@]}" || true
    if [ -n "${GFL_DOTFILES_REPO:-}" ]; then
        gfl_clone_dotfiles || true
    fi
    gfl_mark firstboot
    if gfl_has_failures || ! gfl_is_done native; then
        gfl_mark_deferred_items
        gfl_install_retry_shortcut
        gfl_progress "Some apps need an internet login and can be finished from the desktop shortcut."
    else
        gfl_remove_retry_shortcut
    fi
    gfl_unregister_firstboot
    return 0
}

# Safety net called via ExecStopPost= if systemd kills firstboot on TimeoutStartSec=.
# Prevents a recurring boot-hang loop on every subsequent boot.
gfl_cmd_finalize_firstboot() {
    if gfl_is_done firstboot; then
        return 0
    fi
    gfl_log "WARNING: firstboot terminated before completion; disarming boot unit and creating Retry shortcut"
    gfl_mark_deferred_items
    gfl_install_retry_shortcut
    gfl_mark firstboot
    gfl_unregister_firstboot
    return 0
}

# Unprivileged XDG autostart notification run inside the user's graphical session.
gfl_cmd_desktop_check() {
    local cache_dir="${XDG_CACHE_HOME:-$HOME/.cache}"
    local seen_file="$cache_dir/goforlinux-welcome-complete.seen"
    local mok_seen_file="$cache_dir/goforlinux-nvidia-mok-reminder.seen"
    local is_zh=0
    case "${GFL_LOCALE:-${LANG:-}}" in
    zh_*) is_zh=1 ;;
    esac

    # Ensure shortcuts created before localized XDG user dirs existed (`~/Desktop` vs `~/桌面`)
    # are visible on the user's actual localized Desktop.
    gfl_sync_localized_desktop_shortcuts || true

    [ -f "$seen_file" ] && return 0

    if ! command -v notify-send >/dev/null 2>&1; then
        return 0
    fi

    if ! gfl_is_done firstboot; then
        if [ "$is_zh" = 1 ]; then
            notify-send -a "GoForLinux" -i system-software-install \
                "GoForLinux 正在后台配置驱动与应用" \
                "您可以正常使用桌面或打开浏览器认证校园网；终端运行 gfl-doctor 可随时查看装机进度。" 2>/dev/null || true
        else
            notify-send -a "GoForLinux" -i system-software-install \
                "GoForLinux is finishing setup in the background" \
                "You can use your desktop normally. Run 'gfl-doctor' in a terminal anytime to inspect status." 2>/dev/null || true
        fi
        return 0
    fi

    if gfl_has_failures || ! gfl_is_done native; then
        if [ "$is_zh" = 1 ]; then
            notify-send -u critical -a "GoForLinux" -i dialog-information \
                "部分软件待联网补齐" \
                "请先连上 Wi-Fi（或完成校园网网页登录），然后双击桌面上的「继续完成 GoForLinux 软件安装」图标一键补装。" 2>/dev/null || true
        else
            notify-send -u critical -a "GoForLinux" -i dialog-information \
                "Some GoForLinux apps are waiting for internet" \
                "Connect to Wi-Fi (or sign in to your captive portal), then launch 'Finish GoForLinux Setup' on your Desktop." 2>/dev/null || true
        fi
        return 0
    fi

    # Do NOT claim NVIDIA drivers are installed when Fedora Secure Boot deferred unsigned
    # NVIDIA kernel modules to the interactive MOK enrollment wizard.
    if [ -e "$GFL_STATE_DIR/nvidia-mok-pending" ] && ! command -v nvidia-smi >/dev/null 2>&1; then
        if [ ! -f "$mok_seen_file" ]; then
            mkdir -p "$cache_dir" 2>/dev/null || true
            : >"$mok_seen_file" 2>/dev/null || true
            if [ "$is_zh" = 1 ]; then
                notify-send -u critical -a "GoForLinux" -i dialog-information \
                    "软件与输入法已就绪 · NVIDIA 独显待签名启用" \
                    "主板已开启 Secure Boot：请双击桌面上的「一键配置 NVIDIA 独显驱动 (Secure Boot MOK 向导)」完成一次蓝屏密钥注册。" 2>/dev/null || true
            else
                notify-send -u critical -a "GoForLinux" -i dialog-information \
                    "Apps Ready · NVIDIA Driver Needs Secure Boot MOK" \
                    "UEFI Secure Boot is enabled: open 'Setup NVIDIA Driver (Secure Boot Guide)' on your Desktop to enroll your local signing key." 2>/dev/null || true
            fi
        fi
        return 0
    fi

    mkdir -p "$cache_dir" 2>/dev/null || true
    : >"$seen_file" 2>/dev/null || true
    if [ "$is_zh" = 1 ]; then
        notify-send -a "GoForLinux" -i emblem-default \
            "GoForLinux 预配置已全部就绪！" \
            "显卡驱动、输入法与所选软件均已安装完毕。终端输入 gfl-doctor 可查看完整体检报告。" 2>/dev/null || true
    else
        notify-send -a "GoForLinux" -i emblem-default \
            "GoForLinux setup is complete!" \
            "All drivers, input methods, and selected apps are ready. Run 'gfl-doctor' anytime for a health check." 2>/dev/null || true
    fi
    return 0
}

gfl_cmd_retry() {
    local deadline is_zh=0
    case "${GFL_LOCALE:-${LANG:-}}" in
    zh_*) is_zh=1 ;;
    esac
    deadline=$(($(date +%s) + 3600))
    gfl_apply_wifi_regdom
    if gfl_native_stage; then
        gfl_clear_failure "step:native-incomplete"
    fi
    gfl_offline_stage
    gfl_flatpak_stage "$deadline" "${GFL_FLATPAKS[@]}" || true
    if [ -n "${GFL_DOTFILES_REPO:-}" ]; then
        gfl_clone_dotfiles || true
    fi
    if gfl_has_failures || ! gfl_is_done native; then
        gfl_log "Still incomplete. Check your internet connection and try again."
        if [ "$is_zh" = 1 ]; then
            echo "仍有部分项目未完成安装（请确认网络已连通，详见 $GFL_LOG 或运行 gfl-doctor）。按回车键关闭窗口。"
        else
            echo "Some items still failed (see $GFL_LOG or run gfl-doctor). Press Enter to close."
        fi
        read -r _ || true
        return 1
    fi
    gfl_remove_retry_shortcut
    if [ ! -e "$GFL_STATE_DIR/nvidia-mok-pending" ]; then
        gfl_remove_welcome_autostart
    fi
    if [ "$is_zh" = 1 ]; then
        echo "GoForLinux 驱动与软件已全部安装完成！按回车键关闭窗口。"
    else
        echo "GoForLinux setup is complete. Press Enter to close."
    fi
    read -r _ || true
    return 0
}

case "${1:-}" in
install) gfl_cmd_install ;;
register-firstboot) gfl_cmd_register_firstboot ;;
firstboot) gfl_cmd_firstboot ;;
finalize-firstboot) gfl_cmd_finalize_firstboot ;;
desktop-check) gfl_cmd_desktop_check ;;
retry) gfl_cmd_retry ;;
*)
    echo "usage: $0 {install|register-firstboot|firstboot|finalize-firstboot|desktop-check|retry}" >&2
    exit 2
    ;;
esac
