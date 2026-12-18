//! Target-side provisioning plan contracts consumed by `gfl-agent`.
//!
//! Deliberately split into two files on the installed Linux system:
//! - [`TargetPlanMeta`] (`0644 /usr/local/lib/goforlinux/plan-meta.json`): strictly secret-free
//!   metadata readable by both root (`gfl-agent apply`) and unprivileged desktop sessions
//!   (`gfl-agent desktop-check` and `gfl-agent doctor`).
//! - [`TargetPlanSecrets`] (`0600 /usr/local/lib/goforlinux/plan-secrets.json`): root-only
//!   credentials (authenticated proxy URLs, ephemeral To-Go password hash).

use serde::{Deserialize, Serialize};

use crate::catalog::DistroFamily;
use crate::intent::{ContainerRuntime, ImePreset, RegionProfile};

/// One direct vendor `.deb` or `.rpm` installer entry in [`TargetPlanMeta`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DirectPackagePlan {
    pub id: String,
    /// `"deb"` or `"rpm"`.
    pub ext: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
}

/// Secret-free provisioning metadata stored as `0644 /usr/local/lib/goforlinux/plan-meta.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TargetPlanMeta {
    pub schema_version: u32,
    pub gfl_version: String,
    pub distro_id: String,
    pub family: DistroFamily,
    pub is_atomic: bool,
    pub is_togo: bool,
    pub dualboot_safe: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ubuntu_codename: Option<String>,
    pub fedora_version: String,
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
    pub cjk_font_tuning: bool,
    pub multimedia_codecs: bool,
    pub auto_gpu_driver: bool,
    pub gaming_ready: bool,
    pub windows_like_desktop: bool,
    pub dev_toolchain: bool,
    pub container_runtime: ContainerRuntime,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dotfiles_repo: Option<String>,
    pub recipe_share_url: String,
    pub auto_login: bool,
    pub enable_ssh_server: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ssh_authorized_keys: Vec<String>,
    /// Whether regional third-party mirrors are enabled (`false` = official upstream endpoints only).
    #[serde(default = "default_true")]
    pub use_mirrors: bool,
    pub dnf_override: bool,
    #[serde(default)]
    pub pkg_mirrors: Vec<String>,
    #[serde(default)]
    pub rpmfusion_mirrors: Vec<String>,
    #[serde(default)]
    pub flathub_mirrors: Vec<String>,
    #[serde(default)]
    pub apt_packages: Vec<String>,
    #[serde(default)]
    pub dnf_packages: Vec<String>,
    #[serde(default)]
    pub needs_rpmfusion: bool,
    #[serde(default)]
    pub direct_packages: Vec<DirectPackagePlan>,
    #[serde(default)]
    pub flatpak_ids: Vec<String>,
}

/// Root-only secret provisioning payload stored as `0600 /usr/local/lib/goforlinux/plan-secrets.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TargetPlanSecrets {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy_http: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy_https: Option<String>,
    #[serde(default)]
    pub no_proxy: String,
    /// Present ONLY in ephemeral Linux To Go `GFLSEED` payloads; wiped immediately after seeding.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password_sha512: Option<String>,
}

fn default_true() -> bool {
    true
}
