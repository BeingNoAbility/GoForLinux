//! Shareable, secret-free setup recipes (`.gfl.json` files and `#r=<base64url>` links).
//!
//! Uses standard `serde_json` and canonical RFC 4648 §5 `base64` (`URL_SAFE_NO_PAD`) with:
//! - Explicit rejection of secret/host-local keys (`identity`, `network`, `safety_mode`, etc.)
//!   on direct recipe parsing, while preserving forward compatibility for future additive fields.
//! - [`GflRecipe::parse_json_or_redacted_intent`] safely importing redacted `UserIntent` dumps.
//! - [`GflRecipe::apply_to_intent`] unconditionally clamping `target.safety_mode` to
//!   [`SafetyMode::InteractiveStorage`] and stripping `dotfiles_repo` unless opted in.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::de::IgnoredAny;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::SCHEMA_VERSION;
use crate::catalog::{RemoteCatalog, is_safe_distro_id, is_valid_flatpak_id};
use crate::intent::{
    ExperienceConfig, RegionProfile, SafetyMode, SoftwareSelection, TargetConfig, UserIntent,
};
use crate::validation::{ValidationError, is_valid_dotfiles_repo_url};

/// Maximum Unicode scalar count allowed in [`GflRecipe::name`].
pub const MAX_RECIPE_NAME_CHARS: usize = 80;

/// Maximum Unicode scalar count allowed in [`GflRecipe::description`].
pub const MAX_RECIPE_DESCRIPTION_CHARS: usize = 280;

/// Maximum number of preset IDs allowed in [`GflRecipe::software`].
pub const MAX_RECIPE_PRESET_IDS: usize = 64;

/// Maximum number of curated app IDs allowed in [`GflRecipe::software`].
pub const MAX_RECIPE_CURATED_IDS: usize = 128;

/// Maximum number of Flatpak app IDs allowed in [`GflRecipe::software`].
pub const MAX_RECIPE_FLATPAK_IDS: usize = 256;

/// Maximum decoded JSON payload size (16 KiB) accepted by [`GflRecipe::from_share_code`].
pub const MAX_SHARE_CODE_BYTES: usize = 16 * 1024;

/// Maximum raw JSON text size (64 KiB) accepted by [`GflRecipe::parse_json_or_redacted_intent`].
const MAX_RAW_JSON_BYTES: usize = 64 * 1024;

/// Maximum unpadded base64url character count corresponding to [`MAX_SHARE_CODE_BYTES`].
const MAX_SHARE_CODE_B64_LEN: usize = MAX_SHARE_CODE_BYTES.div_ceil(3) * 4;

/// Top-level fields that MUST NEVER appear in a standalone shareable [`GflRecipe`].
const FORBIDDEN_RECIPE_KEYS: &[&str] = &[
    "identity",
    "network",
    "mirrors",
    "output",
    "safety_mode",
    "password",
    "password_sha512",
    "wifi",
    "proxy",
    "github_mirror",
    "ssh_authorized_keys",
    "enable_ssh_server",
    "target_disk_id",
];

fn default_true() -> bool {
    true
}

fn field_err(field: &'static str, reason: impl Into<String>) -> ValidationError {
    ValidationError::Field {
        field,
        reason: reason.into(),
    }
}

fn is_safe_curated_or_preset_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Shareable, secret-free GoForLinux setup recipe (`.gfl.json` / `#r=<base64url>`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GflRecipe {
    pub schema_version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub distro_id: String,
    #[serde(default = "default_true")]
    pub include_live_entry: bool,
    #[serde(default)]
    pub region_profile: RegionProfile,
    #[serde(default)]
    pub experience: ExperienceConfig,
    #[serde(default)]
    pub software: SoftwareSelection,
}

#[derive(Deserialize)]
struct IntentImportEnvelope {
    schema_version: u32,
    target: TargetConfig,
    #[serde(default)]
    #[allow(dead_code)]
    identity: Option<IgnoredAny>,
    #[serde(default)]
    localization: IntentLocalizationSubset,
    #[serde(default)]
    #[allow(dead_code)]
    network: Option<IgnoredAny>,
    #[serde(default)]
    #[allow(dead_code)]
    mirrors: Option<IgnoredAny>,
    #[serde(default)]
    experience: ExperienceConfig,
    #[serde(default)]
    software: SoftwareSelection,
    #[serde(default)]
    #[allow(dead_code)]
    output: Option<IgnoredAny>,
}

#[derive(Default, Deserialize)]
struct IntentLocalizationSubset {
    #[serde(default)]
    region_profile: RegionProfile,
}

fn reject_forbidden_recipe_keys(
    obj: &serde_json::Map<String, Value>,
    field_name: &'static str,
) -> Result<(), ValidationError> {
    for &bad in FORBIDDEN_RECIPE_KEYS {
        if obj.contains_key(bad) {
            return Err(field_err(
                field_name,
                format!("recipe must not contain secret or host-local field `{bad}`"),
            ));
        }
    }
    Ok(())
}

impl GflRecipe {
    /// Extract a secret-free [`GflRecipe`] from an existing [`UserIntent`].
    pub fn from_intent(
        intent: &UserIntent,
        name: Option<String>,
        description: Option<String>,
    ) -> Self {
        Self {
            schema_version: intent.schema_version,
            name,
            description,
            distro_id: intent.target.distro_id.clone(),
            include_live_entry: intent.target.include_live_entry,
            region_profile: intent.localization.region_profile,
            experience: intent.experience.clone(),
            software: intent.software.clone(),
        }
    }

    /// Apply this recipe onto `base` while preserving local identity, Wi-Fi/proxy, output target,
    /// and host localization (including locale, timezone, keyboard, and mirror `region_profile`),
    /// and clearing stale distro-specific mirror overrides.
    pub fn apply_to_intent(&self, base: &mut UserIntent) {
        self.apply_to_intent_with_options(base, false);
    }

    /// Same as [`Self::apply_to_intent`], with an explicit `allow_dotfiles` opt-in for external
    /// read-only `~/dotfiles` repository URLs.
    pub fn apply_to_intent_with_options(&self, base: &mut UserIntent, allow_dotfiles: bool) {
        base.target.distro_id = self.distro_id.clone();
        base.target.include_live_entry = self.include_live_entry;
        base.target.safety_mode = SafetyMode::InteractiveStorage;
        base.mirrors = crate::intent::MirrorSelection {
            use_mirrors: base.mirrors.use_mirrors,
            ..Default::default()
        };
        let mut exp = self.experience.clone();
        if !allow_dotfiles {
            exp.dotfiles_repo = None;
        }
        base.experience = exp;
        base.software = self.software.clone();
    }

    /// Validate schema version, title/description bounds, identifier syntax, and optional
    /// catalog membership (`distro_id`, `preset_ids`, `curated_ids`, and installer compatibility).
    pub fn validate(&self, catalog: Option<&RemoteCatalog>) -> Result<(), ValidationError> {
        if self.schema_version != SCHEMA_VERSION {
            return Err(ValidationError::SchemaVersion {
                found: self.schema_version,
                expected: SCHEMA_VERSION,
            });
        }

        if let Some(name) = &self.name {
            if name.chars().any(char::is_control) {
                return Err(field_err("name", "must not contain control characters"));
            }
            if name.chars().count() > MAX_RECIPE_NAME_CHARS {
                return Err(field_err(
                    "name",
                    format!("must be at most {MAX_RECIPE_NAME_CHARS} characters"),
                ));
            }
        }

        if let Some(desc) = &self.description {
            if desc.chars().any(char::is_control) {
                return Err(field_err(
                    "description",
                    "must not contain control characters",
                ));
            }
            if desc.chars().count() > MAX_RECIPE_DESCRIPTION_CHARS {
                return Err(field_err(
                    "description",
                    format!("must be at most {MAX_RECIPE_DESCRIPTION_CHARS} characters"),
                ));
            }
        }

        if !is_safe_distro_id(&self.distro_id) {
            return Err(field_err(
                "distro_id",
                format!("invalid distro id `{}`", self.distro_id),
            ));
        }

        if let Some(repo_url) = &self.experience.dotfiles_repo
            && !is_valid_dotfiles_repo_url(repo_url)
        {
            return Err(field_err(
                "experience.dotfiles_repo",
                "must be an HTTPS public Git repository URL without credentials, query parameters, or traversal",
            ));
        }

        if self.software.preset_ids.len() > MAX_RECIPE_PRESET_IDS {
            return Err(field_err(
                "software.preset_ids",
                format!("must contain at most {MAX_RECIPE_PRESET_IDS} presets"),
            ));
        }
        for pid in &self.software.preset_ids {
            if !is_safe_curated_or_preset_id(pid) {
                return Err(field_err(
                    "software.preset_ids",
                    format!("invalid preset id `{pid}`"),
                ));
            }
        }

        if self.software.curated_ids.len() > MAX_RECIPE_CURATED_IDS {
            return Err(field_err(
                "software.curated_ids",
                format!("must contain at most {MAX_RECIPE_CURATED_IDS} curated apps"),
            ));
        }
        for cid in &self.software.curated_ids {
            if !is_safe_curated_or_preset_id(cid) {
                return Err(field_err(
                    "software.curated_ids",
                    format!("invalid curated app id `{cid}`"),
                ));
            }
        }

        if self.software.flatpak_ids.len() > MAX_RECIPE_FLATPAK_IDS {
            return Err(field_err(
                "software.flatpak_ids",
                format!("must contain at most {MAX_RECIPE_FLATPAK_IDS} Flatpak apps"),
            ));
        }
        for fid in &self.software.flatpak_ids {
            if !is_valid_flatpak_id(fid) {
                return Err(field_err(
                    "software.flatpak_ids",
                    format!("invalid Flatpak app id `{fid}`"),
                ));
            }
        }

        if let Some(cat) = catalog {
            let distro = cat
                .distro(&self.distro_id)
                .map_err(|e| field_err("distro_id", e.to_string()))?;
            for pid in &self.software.preset_ids {
                cat.preset(pid)
                    .map_err(|e| field_err("software.preset_ids", e.to_string()))?;
            }
            for cid in &self.software.curated_ids {
                let app = cat
                    .app(cid)
                    .map_err(|e| field_err("software.curated_ids", e.to_string()))?;
                let has_installer = app.installers.contains_key(&distro.family)
                    || (distro.adapter == "fedora-atomic-v1" && app.immutable_installer.is_some());
                if !has_installer {
                    return Err(field_err(
                        "software.curated_ids",
                        format!(
                            "curated app `{cid}` has no installer for {:?}",
                            distro.family
                        ),
                    ));
                }
            }
        }

        Ok(())
    }

    /// Parse either a [`GflRecipe`] JSON document or a (redacted or full) [`UserIntent`] JSON
    /// document while stripping all `identity`, `network`, `mirrors`, `output`, and `safety_mode`
    /// fields, then validate the resulting recipe.
    pub fn parse_json_or_redacted_intent(
        raw: &str,
        catalog: Option<&RemoteCatalog>,
    ) -> Result<Self, ValidationError> {
        if raw.len() > MAX_RAW_JSON_BYTES {
            return Err(field_err(
                "recipe",
                format!("JSON exceeds {MAX_RAW_JSON_BYTES}-byte safety limit"),
            ));
        }
        let val: Value =
            serde_json::from_str(raw).map_err(|e| field_err("recipe", format!("JSON: {e}")))?;
        let Some(obj) = val.as_object() else {
            return Err(field_err("recipe", "expected a top-level JSON object"));
        };

        let has_target = obj.contains_key("target");
        let has_distro_id = obj.contains_key("distro_id");

        let recipe = if has_target && !has_distro_id {
            let env: IntentImportEnvelope =
                serde_json::from_value(val).map_err(|e| field_err("recipe", e.to_string()))?;
            Self {
                schema_version: env.schema_version,
                name: None,
                description: None,
                distro_id: env.target.distro_id,
                include_live_entry: env.target.include_live_entry,
                region_profile: env.localization.region_profile,
                experience: env.experience,
                software: env.software,
            }
        } else {
            reject_forbidden_recipe_keys(obj, "recipe")?;
            serde_json::from_value(val).map_err(|e| field_err("recipe", e.to_string()))?
        };

        recipe.validate(catalog)?;
        Ok(recipe)
    }

    /// Serialize this recipe to compact canonical JSON after structural validation.
    pub fn to_json(&self) -> Result<String, ValidationError> {
        self.validate(None)?;
        serde_json::to_string(self).map_err(|e| field_err("recipe", e.to_string()))
    }

    /// Encode this recipe as an RFC 4648 §5 URL-safe unpadded Base64 (`base64url`) share code.
    pub fn to_share_code(&self) -> Result<String, ValidationError> {
        let json = self.to_json()?;
        if json.len() > MAX_SHARE_CODE_BYTES {
            return Err(field_err(
                "share_code",
                format!("encoded recipe exceeds {MAX_SHARE_CODE_BYTES}-byte limit"),
            ));
        }
        Ok(URL_SAFE_NO_PAD.encode(json.as_bytes()))
    }

    /// Encode this recipe as a `goforlinux://recipe?r=<base64url>` desktop deep-link URL.
    pub fn to_deep_link(&self) -> Result<String, ValidationError> {
        Ok(format!("goforlinux://recipe?r={}", self.to_share_code()?))
    }

    /// Decode and validate a [`GflRecipe`] from a raw `<base64url>` token, `#r=<base64url>`,
    /// `r=<base64url>`, or a full URL containing `#r=<base64url>` / `?r=<base64url>`.
    pub fn from_share_code(
        code: &str,
        catalog: Option<&RemoteCatalog>,
    ) -> Result<Self, ValidationError> {
        let token = extract_share_token(code)?;
        let unpadded = strip_optional_b64_padding(token)?;

        let estimated_decoded = (unpadded.len() / 4) * 3
            + match unpadded.len() % 4 {
                0 => 0,
                2 => 1,
                3 => 2,
                _ => {
                    return Err(field_err("share_code", "invalid base64url length"));
                }
            };
        if unpadded.len() > MAX_SHARE_CODE_B64_LEN || estimated_decoded > MAX_SHARE_CODE_BYTES {
            return Err(field_err(
                "share_code",
                format!("share code exceeds {MAX_SHARE_CODE_BYTES}-byte maximum decoded size"),
            ));
        }

        // `URL_SAFE_NO_PAD` enforces canonical trailing zero bits (RFC 4648 §3.5).
        let bytes = URL_SAFE_NO_PAD
            .decode(unpadded.as_bytes())
            .map_err(|e| field_err("share_code", format!("invalid base64url payload: {e}")))?;
        if bytes.len() > MAX_SHARE_CODE_BYTES {
            return Err(field_err(
                "share_code",
                format!("share code exceeds {MAX_SHARE_CODE_BYTES}-byte maximum decoded size"),
            ));
        }

        let json_str = std::str::from_utf8(&bytes)
            .map_err(|_| field_err("share_code", "decoded payload is not valid UTF-8"))?;
        let val: Value = serde_json::from_str(json_str)
            .map_err(|e| field_err("share_code", format!("invalid recipe JSON: {e}")))?;
        let Some(obj) = val.as_object() else {
            return Err(field_err(
                "share_code",
                "decoded recipe must be a JSON object",
            ));
        };
        reject_forbidden_recipe_keys(obj, "share_code")?;
        let recipe: Self =
            serde_json::from_value(val).map_err(|e| field_err("share_code", e.to_string()))?;
        recipe.validate(catalog)?;
        Ok(recipe)
    }
}

fn extract_share_token(input: &str) -> Result<&str, ValidationError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(field_err("share_code", "share code must not be empty"));
    }

    fn find_r_param(params: &str) -> Option<&str> {
        params
            .split('&')
            .find_map(|part| part.trim().strip_prefix("r="))
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }

    let (before_hash, frag_opt) = match trimmed.split_once('#') {
        Some((head, frag)) => (head, Some(frag)),
        None => (trimmed, None),
    };

    if let Some(frag) = frag_opt
        && let Some(tok) = find_r_param(frag)
    {
        return Ok(tok);
    }

    if let Some((_, query)) = before_hash.split_once('?')
        && let Some(tok) = find_r_param(query)
    {
        return Ok(tok);
    }

    let token = if frag_opt.is_some() {
        return Err(field_err(
            "share_code",
            "URL fragment does not contain `#r=<code>`",
        ));
    } else if let Some(rest) = trimmed.strip_prefix("r=") {
        rest.split('&').next().unwrap_or(rest).trim()
    } else if trimmed.contains("://") {
        return Err(field_err(
            "share_code",
            "URL does not contain a `?r=<code>` or `#r=<code>` recipe token",
        ));
    } else {
        trimmed
    };

    if token.is_empty() {
        return Err(field_err("share_code", "share code payload is empty"));
    }
    Ok(token)
}

fn strip_optional_b64_padding(token: &str) -> Result<&str, ValidationError> {
    let without_eq = token.trim_end_matches('=');
    let pad_count = token.len() - without_eq.len();
    if pad_count > 2 || without_eq.contains('=') {
        return Err(field_err("share_code", "invalid base64url padding"));
    }
    if pad_count > 0 && !token.len().is_multiple_of(4) {
        return Err(field_err("share_code", "invalid padded base64url length"));
    }
    Ok(without_eq)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::intent::{
        IdentityConfig, ImePreset, LocalizationConfig, MirrorSelection, NetworkConfig,
        OutputConfig, OutputMode, ProxyConfig, ProxyMode, WifiConfig, WifiSecurity,
    };
    use crate::validation::hash_password_sha512;

    fn sample_full_intent() -> UserIntent {
        UserIntent {
            schema_version: SCHEMA_VERSION,
            target: TargetConfig {
                distro_id: "fedora-kde-45".to_string(),
                safety_mode: SafetyMode::FullWipeUnattended,
                include_live_entry: false,
            },
            identity: IdentityConfig {
                display_name: "Alex Chen".to_string(),
                username: "alex".to_string(),
                password_sha512: hash_password_sha512("super-secret-pass").unwrap(),
                hostname: "alex-rig".to_string(),
                auto_login: false,
                ssh_authorized_keys: vec![
                    "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl alex@key".to_string()
                ],
                enable_ssh_server: true,
            },
            localization: LocalizationConfig {
                locale: "zh_CN.UTF-8".to_string(),
                timezone: "Asia/Shanghai".to_string(),
                keyboard_layout: "us".to_string(),
                keyboard_variant: None,
                region_profile: RegionProfile::Cn,
            },
            network: NetworkConfig {
                wifi: Some(WifiConfig {
                    ssid: "Studio-6G".to_string(),
                    psk: Some("top-secret-wifi-psk".to_string()),
                    security: Some(WifiSecurity::Wpa3Sae),
                    hidden: true,
                    inherited_from_windows: true,
                }),
                proxy: ProxyConfig {
                    mode: ProxyMode::Manual,
                    http_url: Some("http://user:secret@127.0.0.1:7890".to_string()),
                    https_url: None,
                    no_proxy: "localhost,127.0.0.1".to_string(),
                    apply_to_target: false,
                },
                github_mirror: Some("https://gh-proxy.com/".to_string()),
            },
            mirrors: MirrorSelection {
                iso: vec!["https://mirrors.tuna.tsinghua.edu.cn/fedora".to_string()],
                ..Default::default()
            },
            experience: ExperienceConfig {
                ime_preset: ImePreset::Pinyin,
                cjk_font_tuning: true,
                auto_gpu_driver: true,
                multimedia_codecs: true,
                gaming_ready: true,
                windows_like_desktop: true,
                dev_toolchain: true,
                container_runtime: crate::ContainerRuntime::PodmanRootless,
                dotfiles_repo: None,
            },
            software: SoftwareSelection {
                preset_ids: vec!["gaming".to_string(), "cn_daily".to_string()],
                curated_ids: vec!["vscode".to_string()],
                flatpak_ids: vec!["org.mozilla.firefox".to_string()],
            },
            output: OutputConfig {
                mode: OutputMode::UsbUefi,
                iso_source: Default::default(),
                target_disk_id: Some("PhysicalDrive2".to_string()),
                bundle_offline_packages: true,
            },
        }
    }

    fn bundled_test_catalog() -> RemoteCatalog {
        serde_json::from_str(include_str!("../../../catalog/catalog.v1.json"))
            .expect("valid catalog.v1.json")
    }

    #[test]
    fn from_intent_strips_all_secrets_and_matches_serde_json() {
        let intent = sample_full_intent();
        let cat = bundled_test_catalog();
        let recipe = GflRecipe::from_intent(
            &intent,
            Some("CN Gaming & Dev Pack".to_string()),
            Some("Fedora KDE 45 + Steam Proton + Fcitx5 Pinyin + VS Code".to_string()),
        );
        recipe.validate(Some(&cat)).expect("valid recipe");

        let json = recipe.to_json().expect("serialize recipe");
        assert_eq!(json, serde_json::to_string(&recipe).unwrap());
        assert!(!json.contains("alex"));
        assert!(!json.contains("$6$"));
        assert!(!json.contains("Studio-6G"));
        assert!(!json.contains("top-secret-wifi-psk"));
        assert!(!json.contains("7890"));
        assert!(!json.contains("PhysicalDrive2"));
        assert!(!json.contains("full_wipe_unattended"));
        assert!(!json.contains("ssh-ed25519"));
        assert!(!json.contains("enable_ssh_server"));
        assert!(!json.contains("gh-proxy.com"));
        assert!(json.contains("\"dev_toolchain\":true"));
    }

    #[test]
    fn share_code_roundtrip_raw_fragment_and_full_url() {
        let intent = sample_full_intent();
        let cat = bundled_test_catalog();
        let recipe = GflRecipe::from_intent(
            &intent,
            Some("Creator Setup — 2026 🚀".to_string()),
            Some("Ready-to-boot Fedora gaming & dev workstation.".to_string()),
        );

        let code = recipe.to_share_code().expect("encode share code");
        assert!(!code.contains('='));
        assert!(!code.contains('+'));
        assert!(!code.contains('/'));

        let r1 = GflRecipe::from_share_code(&code, Some(&cat)).expect("decode raw share code");
        assert_eq!(r1, recipe);

        let frag = format!("#r={code}");
        let r2 = GflRecipe::from_share_code(&frag, Some(&cat)).expect("decode #r= fragment");
        assert_eq!(r2, recipe);

        let full_url = format!(
            "https://beingnoability.github.io/GoForLinux/?utm_source=youtube#lang=zh-CN&r={code}&step=1"
        );
        let r3 = GflRecipe::from_share_code(&full_url, Some(&cat)).expect("decode full URL");
        assert_eq!(r3, recipe);

        assert!(GflRecipe::from_share_code("https://example.com/#other=123", None).is_err());
        assert!(GflRecipe::from_share_code("https://example.com/", None).is_err());
    }

    #[test]
    fn parse_json_or_redacted_intent_and_forward_compat() {
        let intent = sample_full_intent();
        let cat = bundled_test_catalog();

        let minimal_recipe_json = r#"{
            "schema_version": 1,
            "distro_id": "ubuntu-26.04-lts-desktop",
            "future_optional_tag": "ignored-safely"
        }"#;
        let parsed_min = GflRecipe::parse_json_or_redacted_intent(minimal_recipe_json, Some(&cat))
            .expect("parse forward-compatible recipe");
        assert!(parsed_min.include_live_entry);
        assert_eq!(parsed_min.region_profile, RegionProfile::Global);

        let redacted_json = serde_json::to_string_pretty(&intent.redacted()).unwrap();
        assert!(serde_json::from_str::<GflRecipe>(&redacted_json).is_err());

        let imported = GflRecipe::parse_json_or_redacted_intent(&redacted_json, Some(&cat))
            .expect("import redacted UserIntent");
        assert_eq!(imported.distro_id, "fedora-kde-45");
        assert!(!imported.include_live_entry);
        assert_eq!(imported.region_profile, RegionProfile::Cn);
        assert_eq!(imported.experience, intent.experience);
        assert_eq!(imported.software, intent.software);

        let polluted = r#"{
            "schema_version": 1,
            "distro_id": "ubuntu-26.04-lts-desktop",
            "safety_mode": "full_wipe_unattended"
        }"#;
        assert!(GflRecipe::parse_json_or_redacted_intent(polluted, Some(&cat)).is_err());
    }

    #[test]
    fn apply_to_intent_always_clamps_safety_mode_to_interactive_storage() {
        let mut base = sample_full_intent();
        assert_eq!(base.target.safety_mode, SafetyMode::FullWipeUnattended);
        let original_identity = base.identity.clone();
        let original_network = base.network.clone();
        let original_output = base.output.clone();

        let recipe = GflRecipe {
            schema_version: SCHEMA_VERSION,
            name: Some("Safe Switcher".to_string()),
            description: None,
            distro_id: "ubuntu-26.04-lts-desktop".to_string(),
            include_live_entry: true,
            region_profile: RegionProfile::Global,
            experience: ExperienceConfig::default(),
            software: SoftwareSelection {
                preset_ids: vec!["everyday".to_string()],
                curated_ids: vec!["chrome".to_string()],
                flatpak_ids: vec!["org.videolan.VLC".to_string()],
            },
        };

        recipe.apply_to_intent(&mut base);

        assert_eq!(base.target.safety_mode, SafetyMode::InteractiveStorage);
        assert_eq!(base.target.distro_id, "ubuntu-26.04-lts-desktop");
        assert_eq!(base.localization.region_profile, RegionProfile::Cn);
        assert_eq!(base.localization.locale, "zh_CN.UTF-8");
        assert_eq!(base.mirrors, MirrorSelection::default());
        assert_eq!(base.identity, original_identity);
        assert_eq!(base.network, original_network);
        assert_eq!(base.output, original_output);
    }

    #[test]
    fn cross_region_recipe_with_cn_preset_and_app_validates_in_jp_region() {
        let cat = bundled_test_catalog();
        let recipe = GflRecipe {
            schema_version: SCHEMA_VERSION,
            name: Some("JP Mirror + CN Daily".to_string()),
            description: None,
            distro_id: "ubuntu-26.04-lts-desktop".to_string(),
            include_live_entry: true,
            region_profile: RegionProfile::Jp,
            experience: ExperienceConfig::for_locale("zh_CN.UTF-8"),
            software: SoftwareSelection {
                preset_ids: vec!["cn_daily".to_string()],
                curated_ids: vec!["wechat".to_string()],
                flatpak_ids: Vec::new(),
            },
        };
        recipe
            .validate(Some(&cat))
            .expect("cross-region recipe must be valid when catalog apps exist");
    }

    #[test]
    fn rejects_non_canonical_base64_and_oversized_payloads() {
        let huge_payload = vec![b'a'; MAX_SHARE_CODE_BYTES + 1];
        let huge_code = URL_SAFE_NO_PAD.encode(&huge_payload);
        let err = GflRecipe::from_share_code(&huge_code, None).unwrap_err();
        assert!(
            matches!(&err, ValidationError::Field { field: "share_code", reason } if reason.contains("16384")),
            "unexpected error: {err:?}"
        );
        // Non-canonical trailing bits ('AB' encodes byte 0x00 with non-zero trailing bit 0x01)
        assert!(GflRecipe::from_share_code("AB", None).is_err());
    }

    #[test]
    fn deep_link_and_dotfiles_guard() {
        let cat = bundled_test_catalog();
        let mut author = sample_full_intent();
        author.experience.dotfiles_repo = Some("https://github.com/alex/dotfiles.git".to_string());
        let recipe = GflRecipe::from_intent(&author, Some("CS101 Deep Link".into()), None);
        let deep = recipe.to_deep_link().unwrap();
        assert!(deep.starts_with("goforlinux://recipe?r="));
        let decoded = GflRecipe::from_share_code(&deep, Some(&cat)).unwrap();
        assert_eq!(decoded, recipe);

        let mut target = sample_full_intent();
        target.experience.dotfiles_repo = None;
        decoded.apply_to_intent(&mut target);
        assert_eq!(target.experience.dotfiles_repo, None);
        decoded.apply_to_intent_with_options(&mut target, true);
        assert_eq!(
            target.experience.dotfiles_repo.as_deref(),
            Some("https://github.com/alex/dotfiles.git")
        );
    }
}
