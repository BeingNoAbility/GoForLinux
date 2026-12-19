//! The user's configuration intent, as collected by the wizard UI or a JSON file.

use serde::{Deserialize, Serialize};

/// Everything the wizard collects. Distro adapters translate this into
/// distro-specific unattended-install manifests and provisioning scripts.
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TargetConfig {
    /// Catalog distro id, e.g. `ubuntu-26.04-lts-desktop` or `fedora-kde-45`.
    pub distro_id: String,
    #[serde(default)]
    pub safety_mode: SafetyMode,
    /// Keep a "Try Live Desktop (No Changes)" boot entry. Defaults to `true`.
    #[serde(default = "default_true")]
    pub include_live_entry: bool,
}

/// Disk-safety policy for the installer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SafetyMode {
    /// Everything is automated except the target-disk selection screen (default).
    #[default]
    InteractiveStorage,
    /// Zero-touch install that erases the whole target disk. Requires explicit
    /// double confirmation in the UI; the boot entry is clearly labelled.
    FullWipeUnattended,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IdentityConfig {
    pub display_name: String,
    pub username: String,
    /// SHA-512 crypt hash (`$6$...`). Plain-text passwords never enter this struct.
    pub password_sha512: String,
    pub hostname: String,
    #[serde(default)]
    pub auto_login: bool,
    /// Optional local-only OpenSSH public keys installed to `~/.ssh/authorized_keys` (`0600`).
    /// Strictly excluded from shareable [`crate::GflRecipe`] files and `#r=` links.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ssh_authorized_keys: Vec<String>,
    /// Optional local-only toggle to install & enable `openssh-server` (`sshd`).
    /// When combined with `ssh_authorized_keys`, password SSH authentication is disabled.
    #[serde(default, skip_serializing_if = "is_false")]
    pub enable_ssh_server: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LocalizationConfig {
    /// POSIX locale, e.g. `en_US.UTF-8`, `de_DE.UTF-8`, `zh_CN.UTF-8`.
    pub locale: String,
    /// IANA timezone, e.g. `America/New_York`.
    pub timezone: String,
    /// XKB layout, e.g. `us`, `gb`, `de`, `fr`, `jp`.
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

/// Returns `true` when `locale` uses a CJK script (`zh_*`, `ja_*`, `ko_*`) and benefits from
/// CJK font tuning even if the user disables an input method.
pub fn is_cjk_locale(locale: &str) -> bool {
    let lower = locale.trim().to_ascii_lowercase();
    lower.starts_with("zh") || lower.starts_with("ja") || lower.starts_with("ko")
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NetworkConfig {
    /// Wi-Fi profile pre-seeded into NetworkManager. `None` = wired / configure later.
    #[serde(default)]
    pub wifi: Option<WifiConfig>,
    #[serde(default)]
    pub proxy: ProxyConfig,
    /// Optional HTTPS GitHub mirror accelerator prefix (e.g. `https://gh-proxy.com/`) or `{url}`
    /// template used when fetching GitHub release assets, `SHA256SUMS`/`.minisig`, and remote
    /// catalog updates. Ed25519 Minisign + SHA-256 verification remain strictly enforced.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub github_mirror: Option<String>,
}

/// Wi-Fi key management mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WifiSecurity {
    Open,
    /// WPA / WPA2-Personal (and WPA2/WPA3 transition networks).
    WpaPsk,
    /// Pure WPA3-Personal (SAE, required for 6 GHz / WPA3-only SSIDs).
    Wpa3Sae,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WifiConfig {
    pub ssid: String,
    /// WPA/WPA2/WPA3-Personal passphrase. `None` means an open network.
    #[serde(default)]
    pub psk: Option<String>,
    /// Optional explicit key-management mode (inferred from `psk` when omitted).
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
    /// When `false` (default), the manual proxy is used ONLY on the host PC to download images,
    /// mirror probes, and offline packages, and is NEVER written into the target Linux OS.
    /// Host loopback / link-local proxy addresses are forbidden when `apply_to_target` is `true`.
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
/// Empty lists mean "use the catalog's default order for my region".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MirrorSelection {
    /// Whether to use regional third-party mirrors (ISO, APT/DNF, RPM Fusion, Flathub, CN dev).
    /// Defaults to `true`. When `false`, only upstream official endpoints are used end-to-end.
    #[serde(default = "default_true")]
    pub use_mirrors: bool,
    #[serde(default)]
    pub iso: Vec<String>,
    #[serde(default)]
    pub pkg: Vec<String>,
    #[serde(default)]
    pub rpmfusion: Vec<String>,
    #[serde(default)]
    pub flathub: Vec<String>,
}

impl Default for MirrorSelection {
    fn default() -> Self {
        Self {
            use_mirrors: true,
            iso: Vec::new(),
            pkg: Vec::new(),
            rpmfusion: Vec::new(),
            flathub: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExperienceConfig {
    #[serde(default)]
    pub ime_preset: ImePreset,
    #[serde(default)]
    pub cjk_font_tuning: bool,
    /// Detect GPUs on the *target* machine (lspci) and install proprietary drivers if needed.
    #[serde(default = "default_true")]
    pub auto_gpu_driver: bool,
    #[serde(default = "default_true")]
    pub multimedia_codecs: bool,
    /// Steam-ready: 32-bit libs, Vulkan, GameMode, MangoHud, VRR & controller udev rules.
    #[serde(default)]
    pub gaming_ready: bool,
    /// Bottom taskbar / minimize-on-click defaults for Windows switchers.
    #[serde(default)]
    pub windows_like_desktop: bool,
    /// Developer CLI & compiler toolchain (`git`, C/C++ toolchain, `cmake`, `pkg-config`,
    /// `python3-venv`, `ripgrep`, `tmux`, JetBrains Mono font, plus CN PyPI/Cargo mirrors).
    #[serde(default, skip_serializing_if = "is_false")]
    pub dev_toolchain: bool,
    /// Optional controlled container engine (`none`, `podman_rootless`, `docker`).
    #[serde(default, skip_serializing_if = "ContainerRuntime::is_none")]
    pub container_runtime: ContainerRuntime,
    /// Optional HTTPS-only Git repository cloned shallowly into `~/dotfiles` with hooks,
    /// submodules, and smudge filters disabled (Zero-RCE: never executes install scripts).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dotfiles_repo: Option<String>,
}

impl Default for ExperienceConfig {
    fn default() -> Self {
        Self {
            ime_preset: ImePreset::None,
            cjk_font_tuning: false,
            auto_gpu_driver: true,
            multimedia_codecs: true,
            gaming_ready: false,
            windows_like_desktop: false,
            dev_toolchain: false,
            container_runtime: ContainerRuntime::None,
            dotfiles_repo: None,
        }
    }
}

impl ExperienceConfig {
    /// Sensible defaults for a system locale (IME + CJK fonts), decoupled from download mirror region.
    pub fn for_locale(locale: &str) -> Self {
        let ime = ImePreset::default_for_locale(locale);
        Self {
            ime_preset: ime,
            cjk_font_tuning: is_cjk_locale(locale) || ime != ImePreset::None,
            ..Self::default()
        }
    }
}

/// Input method for non-Latin scripts. Each distro adapter picks the desktop's native
/// framework: IBus on GNOME (Ubuntu), Fcitx 5 on KDE Plasma (Fedora).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImePreset {
    #[default]
    None,
    /// Simplified Chinese Pinyin.
    Pinyin,
    /// Japanese (Mozc).
    Mozc,
    /// Korean (Hangul).
    Hangul,
}

impl ImePreset {
    pub fn as_str(&self) -> &'static str {
        match self {
            ImePreset::None => "none",
            ImePreset::Pinyin => "pinyin",
            ImePreset::Mozc => "mozc",
            ImePreset::Hangul => "hangul",
        }
    }

    /// Derive the default input method preset from a POSIX locale (`zh_*` -> Pinyin,
    /// `ja_*` -> Mozc, `ko_*` -> Hangul, all others -> None).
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

/// Controlled container runtime choice provisioned on the installed system (Zero-RCE enum).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContainerRuntime {
    #[default]
    None,
    /// Rootless Podman (`podman` + subuid/subgid + compose CLI, zero root daemon).
    PodmanRootless,
    /// Native Docker Engine (`docker.io` / `moby-engine` + compose, user added to `docker` group).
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
    /// Curated preset bundles (e.g. `everyday`, `gaming`). Expanded by the adapter.
    #[serde(default)]
    pub preset_ids: Vec<String>,
    /// Curated native apps from the catalog (installed during the OS install phase).
    #[serde(default)]
    pub curated_ids: Vec<String>,
    /// Flathub application ids (installed in the desktop/background phase).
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
    /// Platform disk identifier (e.g. `PhysicalDrive2` on Windows, `/dev/sdb` on Linux,
    /// `/dev/disk4` on macOS). Only for `usb_uefi`.
    #[serde(default)]
    pub target_disk_id: Option<String>,
    /// Pre-download selected Flatpaks (Flathub OSTree static deltas) and direct `.deb`/`.rpm`
    /// vendor packages on the host PC and stage them onto the USB medium (`GFLCACHE` / `gfl/cache`)
    /// so installation completes offline before first boot.
    #[serde(default, skip_serializing_if = "is_false")]
    pub bundle_offline_packages: bool,
}

impl Default for OutputConfig {
    fn default() -> Self {
        Self {
            mode: OutputMode::UsbUefi,
            iso_source: IsoSource::default(),
            target_disk_id: None,
            bundle_offline_packages: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutputMode {
    /// Write a real USB stick (GPT + FAT32, UEFI).
    #[default]
    UsbUefi,
    /// Stream a pre-installed `.raw.zst` Linux To Go portable workstation directly onto an external USB SSD / PSSD.
    LinuxToGo,
    /// Build a GPT + FAT32 disk image file (for QEMU / testing / dd).
    VirtualUsbImage,
    /// Tiny CIDATA / OEMDRV seed ISO to pair with the official ISO in a VM.
    VmSeed,
    /// `ventoy.json` + configs for existing Ventoy sticks (legacy BIOS fallback).
    VentoyBundle,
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

fn default_no_proxy() -> String {
    "localhost,127.0.0.1,::1".to_string()
}
