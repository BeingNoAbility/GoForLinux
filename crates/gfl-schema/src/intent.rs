//! User configuration intent and local-only secrets collected by the Desktop UI or CLI.

use serde::{Deserialize, Serialize};
use zeroize::Zeroize;

use crate::personalization::{
    AccentColor, CapsLockRemap, ClockFormat, ColorScheme, DefaultBrowser, DesktopLayout,
    DualBootDefaultOs, ShuangpinSchema, TerminalFont, TerminalPalette, TextScale, UserShell,
    WallpaperPreset,
};

/// Complete local configuration envelope. Shareable recipes use [`crate::GflRecipe`],
/// which structurally excludes identity, Wi-Fi, proxy, output target, and safety mode.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UserIntent {
    pub schema_version: u32,
    pub target: TargetConfig,
    pub identity: IdentityConfig,
    pub localization: LocalizationConfig,
    #[serde(default)]
    pub network: NetworkConfig,
    #[serde(default)]
    pub mirrors: MirrorSelection,
    #[serde(default)]
    pub experience: ExperienceConfig,
    #[serde(default)]
    pub software: SoftwareSelection,
    #[serde(default)]
    pub output: OutputConfig,
}

/// Host-only transient secrets held strictly in memory during media generation so Wi-Fi/proxy
/// credentials can be sealed into `secrets.age` derived from the user's login passphrase.
#[derive(Clone, Default)]
pub struct LocalSecrets {
    /// Transient plaintext login passphrase used ONLY to derive the `secrets.age` key in memory.
    pub login_passphrase: Option<String>,
    pub wifi: Option<WifiConfig>,
    pub proxy: ProxyConfig,
}

impl Drop for LocalSecrets {
    fn drop(&mut self) {
        if let Some(p) = self.login_passphrase.as_mut() {
            p.zeroize();
        }
        if let Some(w) = self.wifi.as_mut()
            && let Some(psk) = w.psk.as_mut()
        {
            psk.zeroize();
        }
        if let Some(u) = self.proxy.http_url.as_mut() {
            u.zeroize();
        }
        if let Some(u) = self.proxy.https_url.as_mut() {
            u.zeroize();
        }
        self.proxy.no_proxy.zeroize();
    }
}

impl std::fmt::Debug for LocalSecrets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LocalSecrets")
            .field("has_login_passphrase", &self.login_passphrase.is_some())
            .field("has_wifi", &self.wifi.is_some())
            .field("proxy_mode", &self.proxy.mode)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TargetConfig {
    /// Catalog distro id (Phase 1: `ubuntu-26.04-lts-desktop`).
    pub distro_id: String,
    #[serde(default)]
    pub safety_mode: SafetyMode,
    /// Keep a "Try Live Desktop (No Changes)" boot entry. Defaults to `true`.
    #[serde(default = "default_true")]
    pub include_live_entry: bool,
    /// Optional hardware serial/WWN anchor captured from host pre-flight checks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_disk_serial: Option<String>,
}

/// Disk-safety policy for the installer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SafetyMode {
    /// Everything is automated except the target-disk selection screen (default).
    #[default]
    InteractiveStorage,
    /// Zero-touch install that erases the whole target disk. Requires explicit
    /// double confirmation in the UI and serial/WWN match on target.
    FullWipeUnattended,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IdentityConfig {
    pub display_name: String,
    pub username: String,
    /// Crypt password hash (`$y$...` yescrypt or `$6$...` SHA-512). Plaintext never enters here.
    pub password_sha512: String,
    pub hostname: String,
    #[serde(default)]
    pub auto_login: bool,
    /// Optional local-only OpenSSH public keys installed to `~/.ssh/authorized_keys` (`0600`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ssh_authorized_keys: Vec<String>,
    /// Optional local-only toggle to install & enable `openssh-server` (`sshd`).
    #[serde(default, skip_serializing_if = "is_false")]
    pub enable_ssh_server: bool,
    /// Optional local-only Git `user.name` (NEVER exported into shareable `GflRecipe`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_name: Option<String>,
    /// Optional local-only Git `user.email` (NEVER exported into shareable `GflRecipe`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_email: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LocalizationConfig {
    /// POSIX locale, e.g. `en_US.UTF-8`, `zh_CN.UTF-8`.
    pub locale: String,
    /// IANA timezone, e.g. `America/New_York`, `Asia/Shanghai`.
    pub timezone: String,
    /// XKB layout, e.g. `us`, `gb`, `de`.
    pub keyboard_layout: String,
    #[serde(default)]
    pub keyboard_variant: Option<String>,
    #[serde(default)]
    pub region_profile: RegionProfile,
}

/// Download mirror routing & regional software recommendation affinity.
/// Orthogonal to system language (`locale`), input method (`ime_preset`), and keyboard layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RegionProfile {
    #[default]
    Global,
    Cn,
    Jp,
    Kr,
}

impl RegionProfile {
    pub fn as_str(&self) -> &'static str {
        match self {
            RegionProfile::Global => "global",
            RegionProfile::Cn => "cn",
            RegionProfile::Jp => "jp",
            RegionProfile::Kr => "kr",
        }
    }
}

/// Returns `true` when `locale` uses a CJK script (`zh_*`, `ja_*`, `ko_*`).
pub fn is_cjk_locale(locale: &str) -> bool {
    let lower = locale.trim().to_ascii_lowercase();
    lower.starts_with("zh") || lower.starts_with("ja") || lower.starts_with("ko")
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NetworkConfig {
    /// Wi-Fi profile sealed into `secrets.age` (or `None` for wired / configure later).
    #[serde(default)]
    pub wifi: Option<WifiConfig>,
    #[serde(default)]
    pub proxy: ProxyConfig,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WifiSecurity {
    Open,
    WpaPsk,
    Wpa3Sae,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WifiConfig {
    pub ssid: String,
    #[serde(default)]
    pub psk: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub security: Option<WifiSecurity>,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub inherited_from_windows: bool,
}

impl WifiConfig {
    pub fn effective_security(&self) -> WifiSecurity {
        match self.security {
            Some(sec) => sec,
            None if self.psk.is_some() => WifiSecurity::WpaPsk,
            None => WifiSecurity::Open,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProxyConfig {
    #[serde(default)]
    pub mode: ProxyMode,
    #[serde(default)]
    pub http_url: Option<String>,
    #[serde(default)]
    pub https_url: Option<String>,
    #[serde(default = "default_no_proxy")]
    pub no_proxy: String,
    /// When `false` (default), proxy applies ONLY on host PC and is NEVER written into target OS.
    #[serde(default)]
    pub apply_to_target: bool,
}

impl Default for ProxyConfig {
    fn default() -> Self {
        Self {
            mode: ProxyMode::None,
            http_url: None,
            https_url: None,
            no_proxy: default_no_proxy(),
            apply_to_target: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProxyMode {
    #[default]
    None,
    Manual,
}

/// Ordered mirror fallback chains (fastest first) produced by the speed test.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MirrorSelection {
    /// When `false`, only upstream official endpoints are used end-to-end.
    #[serde(default = "default_true")]
    pub use_mirrors: bool,
    #[serde(default)]
    pub iso: Vec<String>,
    #[serde(default)]
    pub pkg: Vec<String>,
    #[serde(default)]
    pub flathub: Vec<String>,
}

impl Default for MirrorSelection {
    fn default() -> Self {
        Self {
            use_mirrors: true,
            iso: Vec::new(),
            pkg: Vec::new(),
            flathub: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExperienceConfig {
    #[serde(default)]
    pub ime_preset: ImePreset,
    /// Native `ibus-libpinyin` Shuangpin schema (applied when `ime_preset == Pinyin`).
    #[serde(default)]
    pub shuangpin_schema: ShuangpinSchema,
    #[serde(default)]
    pub cjk_font_tuning: bool,
    /// Detect GPUs on the target machine and install Canonical pre-signed NVIDIA drivers if needed.
    #[serde(default = "default_true")]
    pub auto_gpu_driver: bool,
    #[serde(default = "default_true")]
    pub multimedia_codecs: bool,
    /// Steam-ready: 32-bit libs, Vulkan, GameMode, MangoHud & controller udev rules.
    #[serde(default)]
    pub gaming_ready: bool,
    /// Native Ubuntu 26.04 `ubuntu-dock` + GNOME 50 window-button layout paradigm.
    #[serde(default)]
    pub desktop_layout: DesktopLayout,
    /// GNOME 50 light/dark color scheme (synced with stock `Yaru-*` GTK3/icon themes).
    #[serde(default)]
    pub color_scheme: ColorScheme,
    /// Native GNOME 50 accent color (all 10 enum values, synced with stock `Yaru-*` themes).
    #[serde(default)]
    pub accent_color: AccentColor,
    /// Curated built-in Ubuntu 26.04 light/dark paired wallpaper (`/usr/share/backgrounds/`).
    #[serde(default)]
    pub wallpaper_preset: WallpaperPreset,
    /// Automatic sunset-to-sunrise warm color tint (`night-light-enabled`).
    #[serde(default, skip_serializing_if = "is_false")]
    pub night_light: bool,
    /// Explicit default browser wired to Dock + `/etc/xdg/mimeapps.list`.
    #[serde(default)]
    pub default_browser: DefaultBrowser,
    /// Show battery percentage in the GNOME top bar.
    #[serde(default = "default_true")]
    pub show_battery_percentage: bool,
    /// Top-bar clock format (`24h` or `12h`).
    #[serde(default)]
    pub clock_format: ClockFormat,
    /// Touchpad tap-to-click toggle.
    #[serde(default = "default_true")]
    pub touchpad_tap_to_click: bool,
    /// Touchpad natural scroll direction toggle.
    #[serde(default = "default_true")]
    pub touchpad_natural_scroll: bool,
    /// Optional CapsLock remap (`none`, `ctrl`, `escape`) via GNOME `xkb-options`.
    #[serde(default)]
    pub caps_lock_remap: CapsLockRemap,
    /// Honest monitor-independent text scaling (`standard` 1.0x or `large` 1.25x).
    #[serde(default)]
    pub text_scale: TextScale,
    /// Interactive shell preference (`bash`, `zsh`, or Ptyxis-hosted `fish`).
    #[serde(default)]
    pub user_shell: UserShell,
    /// Monospace font for GNOME & Ptyxis terminal (`system`, `jetbrains_mono`, `cascadia_code`).
    #[serde(default)]
    pub terminal_font: TerminalFont,
    /// Built-in Ptyxis 50.1 terminal color palette.
    #[serde(default)]
    pub terminal_palette: TerminalPalette,
    /// Dual-boot GRUB default OS preference (`ubuntu`, `windows`, or `saved`).
    #[serde(default)]
    pub dualboot_default_os: DualBootDefaultOs,
    /// Developer CLI & compiler toolchain (`git`, C/C++, `cmake`, `python3-venv`, `ripgrep`, `tmux`).
    #[serde(default, skip_serializing_if = "is_false")]
    pub dev_toolchain: bool,
    /// Optional controlled container engine (`none`, `podman_rootless`, `docker`).
    #[serde(default, skip_serializing_if = "ContainerRuntime::is_none")]
    pub container_runtime: ContainerRuntime,
    /// Zero-Snap Experience: pin Flathub Firefox + GNOME Software (Flathub) to Dock,
    /// bind `/etc/xdg/mimeapps.list`, and mask Snap Store / Snap Firefox icons (`NoDisplay=true`).
    #[serde(default = "default_true")]
    pub zero_snap_experience: bool,
    /// Linux To Go opt-in: bundle Canonical pre-signed `nvidia-driver-595-open` +
    /// `linux-modules-nvidia-595-open-generic` (RTX 20+ / GTX 16+; zero DKMS / zero MOK).
    #[serde(default, skip_serializing_if = "is_false")]
    pub togo_nvidia_open: bool,
}

impl Default for ExperienceConfig {
    fn default() -> Self {
        Self {
            ime_preset: ImePreset::None,
            shuangpin_schema: ShuangpinSchema::FullPinyin,
            cjk_font_tuning: false,
            auto_gpu_driver: true,
            multimedia_codecs: true,
            gaming_ready: false,
            desktop_layout: DesktopLayout::Ubuntu,
            color_scheme: ColorScheme::Light,
            accent_color: AccentColor::Orange,
            wallpaper_preset: WallpaperPreset::ResoluteRaccoon,
            night_light: false,
            default_browser: DefaultBrowser::Auto,
            show_battery_percentage: true,
            clock_format: ClockFormat::H24,
            touchpad_tap_to_click: true,
            touchpad_natural_scroll: true,
            caps_lock_remap: CapsLockRemap::None,
            text_scale: TextScale::Standard,
            user_shell: UserShell::Bash,
            terminal_font: TerminalFont::System,
            terminal_palette: TerminalPalette::Ubuntu,
            dualboot_default_os: DualBootDefaultOs::Ubuntu,
            dev_toolchain: false,
            container_runtime: ContainerRuntime::None,
            zero_snap_experience: true,
            togo_nvidia_open: false,
        }
    }
}

impl ExperienceConfig {
    pub fn for_locale(locale: &str) -> Self {
        let ime = ImePreset::default_for_locale(locale);
        Self {
            ime_preset: ime,
            cjk_font_tuning: is_cjk_locale(locale) || ime != ImePreset::None,
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImePreset {
    #[default]
    None,
    Pinyin,
    Rime,
    Mozc,
    Hangul,
}

impl ImePreset {
    pub fn as_str(&self) -> &'static str {
        match self {
            ImePreset::None => "none",
            ImePreset::Pinyin => "pinyin",
            ImePreset::Rime => "rime",
            ImePreset::Mozc => "mozc",
            ImePreset::Hangul => "hangul",
        }
    }

    pub fn default_for_locale(locale: &str) -> Self {
        let lower = locale.trim().to_ascii_lowercase();
        if lower.starts_with("zh") {
            Self::Pinyin
        } else if lower.starts_with("ja") {
            Self::Mozc
        } else if lower.starts_with("ko") {
            Self::Hangul
        } else {
            Self::None
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContainerRuntime {
    #[default]
    None,
    PodmanRootless,
    Docker,
}

impl ContainerRuntime {
    pub fn is_none(&self) -> bool {
        matches!(self, ContainerRuntime::None)
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            ContainerRuntime::None => "none",
            ContainerRuntime::PodmanRootless => "podman_rootless",
            ContainerRuntime::Docker => "docker",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SoftwareSelection {
    #[serde(default)]
    pub preset_ids: Vec<String>,
    #[serde(default)]
    pub curated_ids: Vec<String>,
    #[serde(default)]
    pub flatpak_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutputConfig {
    #[serde(default)]
    pub mode: OutputMode,
    #[serde(default)]
    pub iso_source: IsoSource,
    /// Platform disk identifier (`PhysicalDrive2`, `/dev/sdb`, `/dev/disk4`).
    #[serde(default)]
    pub target_disk_id: Option<String>,
    /// Pre-download Tier-0 `.deb`s, GPG-verified vendor APT packages, and Flathub OSTree deltas
    /// into single-file `-noD` SquashFS archives on `P3 (GFL_VAULT)` for 100% offline install.
    #[serde(default, skip_serializing_if = "is_false")]
    pub bundle_offline_packages: bool,
    /// Desired `P3 (GFL_VAULT)` Cross-OS exFAT shared partition size in GiB for `linux_to_go`
    /// portable drives (clamped automatically so `P4` retains >= 40 GiB ext4 root space).
    #[serde(
        default = "default_l2g_shared_exfat_gib",
        skip_serializing_if = "is_default_l2g_shared_exfat_gib"
    )]
    pub togo_shared_exfat_gib: u16,
}

impl Default for OutputConfig {
    fn default() -> Self {
        Self {
            mode: OutputMode::UsbUefi,
            iso_source: IsoSource::default(),
            target_disk_id: None,
            bundle_offline_packages: false,
            togo_shared_exfat_gib: crate::l2g::L2G_DEFAULT_SHARED_EXFAT_GIB,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutputMode {
    /// Write a GPT 3-partition UEFI installer USB (`P1 CIDATA + P2 Raw ISO + P3 GFL_VAULT`).
    #[default]
    UsbUefi,
    /// Write a GPT 4-partition Zero-Golden-Image self-materializing Portable Ubuntu To Go SSD
    /// (`P1 512 MiB EF00 + P2 Raw ISO Rescue + P3 exFAT Share/Vault + P4 ext4 Portable Root`).
    LinuxToGo,
    /// Tier-2 verified pass-through write of any user-supplied official ISO (no auto-provisioning).
    RawIsoPassThrough,
    /// Build a GPT 3-partition virtual USB disk image file (for QEMU/Hyper-V testing & CI).
    VirtualUsbImage,
    /// Tiny `CIDATA` VM seed ISO to pair with the official ISO in a hypervisor.
    VmSeed,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IsoSource {
    #[serde(default)]
    pub kind: IsoSourceKind,
    #[serde(default)]
    pub local_path: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IsoSourceKind {
    #[default]
    Download,
    Local,
}

fn default_true() -> bool {
    true
}

fn is_false(v: &bool) -> bool {
    !*v
}

fn default_l2g_shared_exfat_gib() -> u16 {
    crate::l2g::L2G_DEFAULT_SHARED_EXFAT_GIB
}

fn is_default_l2g_shared_exfat_gib(v: &u16) -> bool {
    *v == crate::l2g::L2G_DEFAULT_SHARED_EXFAT_GIB
}

fn default_no_proxy() -> String {
    "localhost,127.0.0.1,::1".to_string()
}
