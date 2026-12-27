//! Target-side provisioning plan contracts consumed by `gfl-agent`.
//!
//! Strictly split into:
//! - [`TargetPlanMeta`]: secret-free metadata (`0644`).
//! - [`TargetPlanSecrets`]: root-only credentials (sealed into `secrets.age` on `P1` and
//!   unlocked once on first GDM login via self-destructing `pam_exec`, never left plaintext on USB).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use zeroize::Zeroize;

use crate::catalog::DistroFamily;
use crate::intent::{ContainerRuntime, ImePreset, RegionProfile, WifiConfig};
use crate::personalization::{
    AccentColor, CapsLockRemap, ClockFormat, ColorScheme, DesktopLayout, DualBootDefaultOs,
    ShuangpinSchema, TerminalFont, TerminalPalette, TextScale, UserShell, WallpaperPreset,
};

/// One official GPG-signed third-party APT vendor repository (e.g. VS Code, Chrome, Edge).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VendorAptRepoPlan {
    pub id: String,
    pub name: String,
    pub repo_url: String,
    pub suite: String,
    pub component: String,
    pub gpg_fingerprint: String,
    pub gpg_key_url: String,
    pub packages: Vec<String>,
}

/// One honest `ONLINE_GUIDED` commercial app (e.g. WeChat, QQ, WPS, Discord) shown on the
/// desktop completion card once online, never bypassing GPG verification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OnlineGuidedAppPlan {
    pub id: String,
    pub name: String,
    pub official_url: String,
}

/// Secret-free provisioning metadata stored as `0644 /usr/local/lib/goforlinux/plan-meta.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TargetPlanMeta {
    pub schema_version: u32,
    pub gfl_version: String,
    pub distro_id: String,
    pub family: DistroFamily,
    pub dualboot_safe: bool,
    pub ubuntu_codename: String,
    pub region: RegionProfile,
    pub username: String,
    pub display_name: String,
    pub hostname: String,
    pub locale: String,
    pub timezone: String,
    pub keyboard_layout: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keyboard_variant: Option<String>,
    pub ime_preset: ImePreset,
    #[serde(default)]
    pub shuangpin_schema: ShuangpinSchema,
    pub cjk_font_tuning: bool,
    pub multimedia_codecs: bool,
    pub auto_gpu_driver: bool,
    pub gaming_ready: bool,
    #[serde(default)]
    pub desktop_layout: DesktopLayout,
    #[serde(default)]
    pub color_scheme: ColorScheme,
    #[serde(default)]
    pub accent_color: AccentColor,
    #[serde(default)]
    pub wallpaper_preset: WallpaperPreset,
    #[serde(default)]
    pub night_light: bool,
    #[serde(default = "default_true")]
    pub show_battery_percentage: bool,
    #[serde(default)]
    pub clock_format: ClockFormat,
    #[serde(default = "default_true")]
    pub touchpad_tap_to_click: bool,
    #[serde(default = "default_true")]
    pub touchpad_natural_scroll: bool,
    #[serde(default)]
    pub caps_lock_remap: CapsLockRemap,
    #[serde(default)]
    pub text_scale: TextScale,
    #[serde(default)]
    pub user_shell: UserShell,
    #[serde(default)]
    pub terminal_font: TerminalFont,
    #[serde(default)]
    pub terminal_palette: TerminalPalette,
    #[serde(default)]
    pub dualboot_default_os: DualBootDefaultOs,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_email: Option<String>,
    pub zero_snap_experience: bool,
    pub default_browser_desktop: String,
    pub dev_toolchain: bool,
    pub container_runtime: ContainerRuntime,
    pub recipe_share_url: String,
    pub auto_login: bool,
    pub enable_ssh_server: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ssh_authorized_keys: Vec<String>,
    #[serde(default = "default_true")]
    pub use_mirrors: bool,
    #[serde(default)]
    pub pkg_mirrors: Vec<String>,
    #[serde(default)]
    pub flathub_mirrors: Vec<String>,
    #[serde(default)]
    pub apt_packages: Vec<String>,
    /// Multi-arch (`:i386`) distro APT packages (e.g. `steam-installer`) installed online in
    /// Stage 2 after `dpkg --add-architecture i386`, excluded from `amd64/all` `apt-local.sqfs`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub online_apt_packages: Vec<String>,
    #[serde(default)]
    pub vendor_apt_repos: Vec<VendorAptRepoPlan>,
    #[serde(default)]
    pub flatpak_ids: Vec<String>,
    #[serde(default)]
    pub needs_ffmpeg_full: bool,
    #[serde(default)]
    pub online_guided: Vec<OnlineGuidedAppPlan>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_disk_serial: Option<String>,
    /// Pinned SHA-256 hex digests for `P3 (GFL_VAULT)` SquashFS vaults (`apt-local.sqfs`,
    /// `flatpak-repo.sqfs`) verified fail-closed by `gfl-agent stage-vault` and `apply`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub vault_sha256: BTreeMap<String, String>,
    /// `true` when provisioned as a portable GPT-4 Zero-Golden-Image Linux To Go drive.
    #[serde(default, skip_serializing_if = "is_false")]
    pub linux_to_go: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub togo_disk_guid: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub togo_p1_partuuid: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub togo_p2_partuuid: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub togo_p3_partuuid: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub togo_p4_partuuid: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub togo_root_fs_uuid: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub togo_nonce: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub togo_nvidia_open: bool,
}

/// Root-only secret payload sealed inside `secrets.age` (decrypted in `mlock` memory on first
/// login, written with `0600` permissions, then shredded immediately).
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TargetPlanSecrets {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wifi: Option<WifiConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy_http: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy_https: Option<String>,
    #[serde(default)]
    pub no_proxy: String,
}

impl std::fmt::Debug for TargetPlanSecrets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TargetPlanSecrets")
            .field("wifi_configured", &self.wifi.is_some())
            .field("wifi_ssid", &self.wifi.as_ref().map(|w| w.ssid.as_str()))
            .field(
                "wifi_psk",
                &self
                    .wifi
                    .as_ref()
                    .and_then(|w| w.psk.as_ref())
                    .map(|_| "<redacted>"),
            )
            .field(
                "proxy_http",
                &self
                    .proxy_http
                    .as_deref()
                    .map(crate::validation::redact_proxy_url_credentials),
            )
            .field(
                "proxy_https",
                &self
                    .proxy_https
                    .as_deref()
                    .map(crate::validation::redact_proxy_url_credentials),
            )
            .field("no_proxy", &self.no_proxy)
            .finish()
    }
}

impl Drop for TargetPlanSecrets {
    fn drop(&mut self) {
        if let Some(w) = self.wifi.as_mut()
            && let Some(psk) = w.psk.as_mut()
        {
            psk.zeroize();
        }
        if let Some(u) = self.proxy_http.as_mut() {
            u.zeroize();
        }
        if let Some(u) = self.proxy_https.as_mut() {
            u.zeroize();
        }
        self.no_proxy.zeroize();
    }
}

impl TargetPlanSecrets {
    pub fn is_empty(&self) -> bool {
        self.wifi.is_none() && self.proxy_http.is_none() && self.proxy_https.is_none()
    }

    /// Fail-closed defense-in-depth: strip any proxy URL that is not a valid, target-routable
    /// proxy (loopback, unspecified, link-local, `localhost`, `host.docker.internal`, malformed).
    pub fn strip_host_only_proxies(&mut self) -> usize {
        let mut stripped = 0usize;
        for slot in [&mut self.proxy_http, &mut self.proxy_https] {
            if let Some(u) = slot.as_deref() {
                let trimmed = u.trim();
                if trimmed.is_empty() {
                    *slot = None;
                } else if crate::validation::is_routable_target_proxy_url(trimmed) {
                    if trimmed.len() != u.len() {
                        *slot = Some(trimmed.to_string());
                    }
                } else {
                    *slot = None;
                    stripped += 1;
                }
            }
        }
        if self.proxy_http.is_none() && self.proxy_https.is_none() {
            self.no_proxy.clear();
        }
        stripped
    }
}

fn default_true() -> bool {
    true
}

fn is_false(v: &bool) -> bool {
    !*v
}
