//! Shareable, secret-free setup recipes (`.gfl.json` files and `#r=<base64url>` links).
//!
//! Strictly recursive forbidden-key rejection guarantees that no secret or host-local key
//! (`identity`, `network`, `password`, `wifi`, `proxy`, `safety_mode`, etc.) can appear
//! anywhere in a recipe JSON document, even inside nested objects or arrays.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::de::IgnoredAny;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::SCHEMA_VERSION;
use crate::catalog::{RemoteCatalog, is_safe_distro_id, is_valid_flatpak_id};
use crate::intent::{
    ExperienceConfig, MirrorSelection, RegionProfile, SafetyMode, SoftwareSelection, TargetConfig,
    UserIntent,
};
use crate::validation::ValidationError;

pub const MAX_RECIPE_NAME_CHARS: usize = 80;
pub const MAX_RECIPE_DESCRIPTION_CHARS: usize = 280;
pub const MAX_RECIPE_PRESET_IDS: usize = 64;
pub const MAX_RECIPE_CURATED_IDS: usize = 128;
pub const MAX_RECIPE_FLATPAK_IDS: usize = 256;
pub const MAX_SHARE_CODE_BYTES: usize = 16 * 1024;
const MAX_RAW_JSON_BYTES: usize = 64 * 1024;
const MAX_SHARE_CODE_B64_LEN: usize = MAX_SHARE_CODE_BYTES.div_ceil(3) * 4;

/// Keys that MUST NEVER appear anywhere (top-level or nested) in a shareable [`GflRecipe`].
const FORBIDDEN_RECIPE_KEYS: &[&str] = &[
    "identity",
    "network",
    "mirrors",
    "output",
    "safety_mode",
    "password",
    "password_hash",
    "password_sha512",
    "passphrase",
    "secrets_passphrase",
    "login_passphrase",
    "psk",
    "wifi",
    "wifi_psk",
    "proxy",
    "proxy_http",
    "proxy_https",
    "proxy_url",
    "http_url",
    "https_url",
    "socks_url",
    "no_proxy",
    "secret",
    "secrets",
    "credentials",
    "private_key",
    "token",
    "auth_token",
    "api_key",
    "username",
    "hostname",
    "display_name",
    "auto_login",
    "ssh_authorized_keys",
    "enable_ssh_server",
    "git_name",
    "git_email",
    "git_user",
    "target_disk_id",
    "target_disk_serial",
    "togo_nonce",
    "togo_disk_guid",
    "gpt_seed",
    "l2g_seed",
    "dotfiles_repo",
    "__proto__",
    "constructor",
    "prototype",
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

/// Recursively scan any JSON value and reject forbidden secret/host-local keys at any depth.
fn reject_forbidden_recipe_keys(
    val: &Value,
    field_name: &'static str,
) -> Result<(), ValidationError> {
    match val {
        Value::Object(map) => {
            for (k, v) in map {
                if FORBIDDEN_RECIPE_KEYS.contains(&k.as_str()) {
                    return Err(field_err(
                        field_name,
                        format!("recipe must not contain secret or host-local field `{k}`"),
                    ));
                }
                reject_forbidden_recipe_keys(v, field_name)?;
            }
            Ok(())
        }
        Value::Array(items) => {
            for item in items {
                reject_forbidden_recipe_keys(item, field_name)?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

impl GflRecipe {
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

    /// Apply this recipe onto `base`, unconditionally clamping `safety_mode` to
    /// [`SafetyMode::InteractiveStorage`] and preserving local identity/network/output.
    ///
    /// Explicit regional recipes (`cn`/`jp`/`kr`) activate that region on the recipient,
    /// whereas generic `global` recipes preserve the recipient's local regional mirror profile.
    pub fn apply_to_intent(&self, base: &mut UserIntent) {
        base.target.distro_id = self.distro_id.clone();
        base.target.include_live_entry = self.include_live_entry;
        base.target.safety_mode = SafetyMode::InteractiveStorage;
        if self.region_profile != RegionProfile::Global {
            base.localization.region_profile = self.region_profile;
        }
        base.mirrors = MirrorSelection {
            use_mirrors: base.mirrors.use_mirrors,
            ..Default::default()
        };
        base.experience = self.experience.clone();
        base.software = self.software.clone();
    }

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
                if !app.installers.contains_key(&distro.family) {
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
        let recipe = if obj.contains_key("target") && !obj.contains_key("distro_id") {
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
            reject_forbidden_recipe_keys(&val, "recipe")?;
            serde_json::from_value(val).map_err(|e| field_err("recipe", e.to_string()))?
        };
        recipe.validate(catalog)?;
        Ok(recipe)
    }

    pub fn to_json(&self) -> Result<String, ValidationError> {
        self.validate(None)?;
        serde_json::to_string(self).map_err(|e| field_err("recipe", e.to_string()))
    }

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

    pub fn to_deep_link(&self) -> Result<String, ValidationError> {
        Ok(format!("goforlinux://recipe?r={}", self.to_share_code()?))
    }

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
                _ => return Err(field_err("share_code", "invalid base64url length")),
            };
        if unpadded.len() > MAX_SHARE_CODE_B64_LEN || estimated_decoded > MAX_SHARE_CODE_BYTES {
            return Err(field_err(
                "share_code",
                format!("share code exceeds {MAX_SHARE_CODE_BYTES}-byte maximum decoded size"),
            ));
        }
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
        if !val.is_object() {
            return Err(field_err(
                "share_code",
                "decoded recipe must be a JSON object",
            ));
        }
        reject_forbidden_recipe_keys(&val, "share_code")?;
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
    fn find_r(params: &str) -> Option<&str> {
        params
            .split('&')
            .find_map(|p| p.trim().strip_prefix("r="))
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }
    let (before_hash, frag_opt) = match trimmed.split_once('#') {
        Some((h, f)) => (h, Some(f)),
        None => (trimmed, None),
    };
    if let Some(frag) = frag_opt
        && let Some(tok) = find_r(frag)
    {
        return Ok(tok);
    }
    if let Some((_, query)) = before_hash.split_once('?')
        && let Some(tok) = find_r(query)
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
        IdentityConfig, ImePreset, LocalizationConfig, NetworkConfig, OutputConfig, OutputMode,
        ProxyConfig, ProxyMode, WifiConfig, WifiSecurity,
    };
    use crate::validation::hash_password_sha512;

    fn sample_full_intent() -> UserIntent {
        UserIntent {
            schema_version: SCHEMA_VERSION,
            target: TargetConfig {
                distro_id: "ubuntu-26.04-lts-desktop".to_string(),
                safety_mode: SafetyMode::FullWipeUnattended,
                include_live_entry: false,
                target_disk_serial: Some("SERIAL-123".into()),
            },
            identity: IdentityConfig {
                display_name: "Alex Chen".to_string(),
                username: "alex".to_string(),
                password_sha512: hash_password_sha512("super-secret-pass").unwrap(),
                hostname: "alex-rig".to_string(),
                auto_login: false,
                ssh_authorized_keys: vec![
                    "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl alex@key".to_string(),
                ],
                enable_ssh_server: true,
                git_name: Some("Alex Secret Git".to_string()),
                git_email: Some("alex.private@corp.example".to_string()),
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
            },
            mirrors: MirrorSelection::default(),
            experience: ExperienceConfig {
                ime_preset: ImePreset::Pinyin,
                cjk_font_tuning: true,
                auto_gpu_driver: true,
                multimedia_codecs: true,
                gaming_ready: true,
                desktop_layout: crate::DesktopLayout::Windows,
                dev_toolchain: true,
                container_runtime: crate::ContainerRuntime::PodmanRootless,
                zero_snap_experience: true,
                ..Default::default()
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
                ..Default::default()
            },
        }
    }

    fn bundled_test_catalog() -> RemoteCatalog {
        serde_json::from_str(include_str!("../../../catalog/catalog.v1.json"))
            .expect("valid catalog.v1.json")
    }

    #[test]
    fn from_intent_strips_all_secrets_and_rejects_nested_forbidden_keys() {
        let intent = sample_full_intent();
        let cat = bundled_test_catalog();
        let recipe = GflRecipe::from_intent(
            &intent,
            Some("CN Dev Pack".to_string()),
            Some("Ubuntu 26.04 LTS + Zero-Snap Flatpak + VS Code".to_string()),
        );
        recipe.validate(Some(&cat)).expect("valid recipe");
        let json = recipe.to_json().unwrap();
        for forbidden in [
            "alex",
            "$6$",
            "Studio-6G",
            "top-secret-wifi-psk",
            "7890",
            "PhysicalDrive2",
            "SERIAL-123",
            "full_wipe_unattended",
            "ssh-ed25519",
        ] {
            assert!(!json.contains(forbidden), "leaked `{forbidden}`");
        }

        // Recursive rejection must catch secret keys hidden inside nested objects/arrays!
        let nested_polluted = r#"{
            "schema_version": 1,
            "distro_id": "ubuntu-26.04-lts-desktop",
            "extra": { "nested": [{ "psk": "leaked-wifi" }] }
        }"#;
        assert!(GflRecipe::parse_json_or_redacted_intent(nested_polluted, Some(&cat)).is_err());
    }

    #[test]
    fn share_code_roundtrip_and_safety_clamp() {
        let mut base = sample_full_intent();
        let cat = bundled_test_catalog();
        let recipe = GflRecipe::from_intent(&base, Some("Safe Setup".into()), None);
        let code = recipe.to_share_code().unwrap();
        let decoded = GflRecipe::from_share_code(
            &format!("https://beingnoability.github.io/GoForLinux/#r={code}"),
            Some(&cat),
        )
        .unwrap();
        assert_eq!(decoded, recipe);

        decoded.apply_to_intent(&mut base);
        assert_eq!(base.target.safety_mode, SafetyMode::InteractiveStorage);
        assert_eq!(base.identity.username, "alex");

        // Explicit regional recipe ("cn") activates on a default "global" base intent,
        // while a generic "global" recipe preserves a recipient's local "cn" mirrors.
        let mut global_base = sample_full_intent();
        global_base.localization.region_profile = RegionProfile::Global;
        decoded.apply_to_intent(&mut global_base);
        assert_eq!(global_base.localization.region_profile, RegionProfile::Cn);

        let mut global_recipe = decoded.clone();
        global_recipe.region_profile = RegionProfile::Global;
        global_recipe.apply_to_intent(&mut global_base);
        assert_eq!(global_base.localization.region_profile, RegionProfile::Cn);
    }
}
