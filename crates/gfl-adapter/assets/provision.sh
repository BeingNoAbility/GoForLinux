#!/usr/bin/env bash
# GoForLinux provisioning entry point.
#
#   provision.sh install             # during OS installation (chroot into the new system)
#   provision.sh register-firstboot  # during installation: arm the first-boot service if needed
#   provision.sh firstboot           # first boot, before the login screen (systemd unit)
#   provision.sh finalize-firstboot  # ExecStopPost safety net if firstboot times out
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

# Desktop & autologin tweaks: safe offline, run after package stage so optional tools (dconf) exist.
gfl_offline_stage() {
    if [ "${GFL_DUALBOOT_SAFE:-0}" = 1 ]; then
        gfl_step dualboot-rtc "Aligning dual-boot hardware clock and GRUB menu" gfl_dualboot_tuning || true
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

gfl_cmd_install() {
    gfl_log "=== GoForLinux install stage (${GFL_FAMILY}) ==="
    gfl_native_stage || gfl_log "some online steps will be retried on first boot"
    gfl_offline_stage
    return 0
}

gfl_cmd_register_firstboot() {
    if gfl_is_done native && [ "${#GFL_FLATPAKS[@]}" -eq 0 ] && ! gfl_has_failures; then
        gfl_log "nothing left for first boot"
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
    gfl_log "=== GoForLinux first boot ==="
    gfl_progress "Finishing setup, please don't turn off your computer..."
    gfl_apply_wifi_regdom
    if ! gfl_wait_network 25; then
        gfl_log "no network connectivity reported yet; trying anyway"
    fi
    gfl_native_stage || true
    gfl_offline_stage
    gfl_flatpak_stage "$deadline" "${GFL_FLATPAKS[@]}" || true
    gfl_mark firstboot
    if gfl_has_failures; then
        gfl_install_retry_shortcut
        gfl_progress "Almost done. Some apps will finish installing later."
    fi
    gfl_unregister_firstboot
    return 0
}

# Safety net called via ExecStopPost= if systemd kills firstboot on TimeoutStartSec=.
# Prevents a recurring 20-minute boot-hang loop on every subsequent boot.
gfl_cmd_finalize_firstboot() {
    local id
    if gfl_is_done firstboot; then
        return 0
    fi
    gfl_log "WARNING: firstboot terminated before completion; disarming boot unit and creating Retry shortcut"
    if ! gfl_is_done native; then
        gfl_fail "step:native-incomplete"
    fi
    for id in "${GFL_FLATPAKS[@]}"; do
        if ! command -v flatpak >/dev/null 2>&1 || ! flatpak info --system "$id" >/dev/null 2>&1; then
            gfl_fail "flatpak:$id"
        fi
    done
    gfl_install_retry_shortcut
    gfl_mark firstboot
    gfl_unregister_firstboot
    return 0
}

gfl_cmd_retry() {
    local deadline
    deadline=$(($(date +%s) + 3600))
    gfl_apply_wifi_regdom
    if gfl_native_stage; then
        gfl_clear_failure "step:native-incomplete"
    fi
    gfl_offline_stage
    gfl_flatpak_stage "$deadline" "${GFL_FLATPAKS[@]}" || true
    if gfl_has_failures; then
        gfl_log "Still incomplete. Check your internet connection and try again."
        echo "Some items still failed (see $GFL_LOG). Press Enter to close."
        read -r _ || true
        return 1
    fi
    gfl_remove_retry_shortcut
    echo "GoForLinux setup is complete. Press Enter to close."
    read -r _ || true
    return 0
}

case "${1:-}" in
install) gfl_cmd_install ;;
register-firstboot) gfl_cmd_register_firstboot ;;
firstboot) gfl_cmd_firstboot ;;
finalize-firstboot) gfl_cmd_finalize_firstboot ;;
retry) gfl_cmd_retry ;;
*)
    echo "usage: $0 {install|register-firstboot|firstboot|finalize-firstboot|retry}" >&2
    exit 2
    ;;
esac
