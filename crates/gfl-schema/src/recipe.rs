//! Shareable, secret-free setup recipes (`.gfl.json` files and `#r=<base64url>` links).
//!
//! A [`GflRecipe`] captures **only** the public, portable part of a setup:
//! distro choice, region profile, desktop experience toggles, and software selections.
//!
//! Security invariants:
//! - No identity/password, Wi-Fi passphrase, proxy URL, or target disk identifier field exists
//!   on [`GflRecipe`], and `#[serde(deny_unknown_fields)]` rejects accidental secret fields on
//!   direct `GflRecipe` deserialization.
//! - [`GflRecipe::parse_json_or_redacted_intent`] accepts either a `.gfl.json` recipe or a
//!   `UserIntent` JSON dump while discarding `identity`, `network`, `mirrors`, `output`, and
//!   `target.safety_mode`.
//! - [`GflRecipe::apply_to_intent`] **always** clamps `target.safety_mode` to
//!   [`SafetyMode::InteractiveStorage`], so an imported link or file can never enable unattended
//!   whole-disk erasure.

use serde::de::IgnoredAny;
use serde::{Deserialize, Serialize};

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
#[serde(deny_unknown_fields)]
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
#[serde(deny_unknown_fields)]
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
#[serde(deny_unknown_fields)]
struct IntentLocalizationSubset {
    #[serde(default)]
    #[allow(dead_code)]
    locale: Option<IgnoredAny>,
    #[serde(default)]
    #[allow(dead_code)]
    timezone: Option<IgnoredAny>,
    #[serde(default)]
    #[allow(dead_code)]
    keyboard_layout: Option<IgnoredAny>,
    #[serde(default)]
    #[allow(dead_code)]
    keyboard_variant: Option<IgnoredAny>,
    #[serde(default)]
    region_profile: RegionProfile,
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
    /// and host locale/timezone/keyboard settings, and clearing stale mirror overrides.
    ///
    /// **Security invariants**:
    /// - Always clamps `base.target.safety_mode` to [`SafetyMode::InteractiveStorage`].
    /// - Strips external `experience.dotfiles_repo` by default (`allow_dotfiles = false`) so
    ///   importing a shared recipe never passively clones a third-party Git repository unless the
    ///   user explicitly opts in via [`Self::apply_to_intent_with_options`].
    pub fn apply_to_intent(&self, base: &mut UserIntent) {
        self.apply_to_intent_with_options(base, false);
    }

    /// Same as [`Self::apply_to_intent`], with an explicit `allow_dotfiles` opt-in for external
    /// read-only `~/dotfiles` repository URLs.
    pub fn apply_to_intent_with_options(&self, base: &mut UserIntent, allow_dotfiles: bool) {
        base.target.distro_id = self.distro_id.clone();
        base.target.include_live_entry = self.include_live_entry;
        base.target.safety_mode = SafetyMode::InteractiveStorage;
        base.localization.region_profile = self.region_profile;
        base.mirrors = Default::default();
        let mut exp = self.experience.clone();
        if !allow_dotfiles {
            exp.dotfiles_repo = None;
        }
        base.experience = exp;
        base.software = self.software.clone();
    }

    /// Validate schema version, title/description bounds, identifier syntax, and optional
    /// catalog membership (`distro_id`, `preset_ids`, and `curated_ids`).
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
            cat.distro(&self.distro_id)
                .map_err(|e| field_err("distro_id", e.to_string()))?;
            for pid in &self.software.preset_ids {
                let preset = cat
                    .preset(pid)
                    .map_err(|e| field_err("software.preset_ids", e.to_string()))?;
                if !crate::catalog::region_matches(&preset.regions, self.region_profile) {
                    return Err(field_err(
                        "software.preset_ids",
                        format!(
                            "preset `{pid}` is not offered in region `{}`",
                            self.region_profile.as_str()
                        ),
                    ));
                }
            }
            for cid in &self.software.curated_ids {
                let app = cat
                    .app(cid)
                    .map_err(|e| field_err("software.curated_ids", e.to_string()))?;
                if !crate::catalog::region_matches(&app.regions, self.region_profile) {
                    return Err(field_err(
                        "software.curated_ids",
                        format!(
                            "curated app `{cid}` is not offered in region `{}`",
                            self.region_profile.as_str()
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
        let val =
            mini_json::parse_value(raw).map_err(|e| field_err("recipe", format!("JSON: {e}")))?;
        let Some(entries) = val.as_object() else {
            return Err(field_err("recipe", "expected a top-level JSON object"));
        };

        let has_target = entries.iter().any(|(k, _)| k == "target");
        let has_distro_id = entries.iter().any(|(k, _)| k == "distro_id");

        let recipe = if has_target && !has_distro_id {
            let env = IntentImportEnvelope::deserialize(&val)
                .map_err(|e| field_err("recipe", e.to_string()))?;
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
            Self::deserialize(&val).map_err(|e| field_err("recipe", e.to_string()))?
        };

        recipe.validate(catalog)?;
        Ok(recipe)
    }

    /// Serialize this recipe to compact canonical JSON after structural validation.
    pub fn to_json(&self) -> Result<String, ValidationError> {
        self.validate(None)?;
        mini_json::to_string(self).map_err(|e| field_err("recipe", e.to_string()))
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
        Ok(base64url_encode(json.as_bytes()))
    }

    /// Encode this recipe as a `goforlinux://recipe?r=<base64url>` desktop deep-link URL.
    ///
    /// Uses a `?r=` query parameter rather than a `#` fragment so Windows/Chromium external
    /// protocol handlers never strip the payload during OS shell handoff.
    pub fn to_deep_link(&self) -> Result<String, ValidationError> {
        Ok(format!("goforlinux://recipe?r={}", self.to_share_code()?))
    }

    /// Decode and validate a [`GflRecipe`] from a raw `<base64url>` token, `#r=<base64url>`,
    /// `r=<base64url>`, or a full URL containing `#r=<base64url>`.
    ///
    /// Enforces a hard [`MAX_SHARE_CODE_BYTES`] (16 KiB) decoded cap before allocation.
    pub fn from_share_code(
        code: &str,
        catalog: Option<&RemoteCatalog>,
    ) -> Result<Self, ValidationError> {
        let token = extract_share_token(code)?;
        let unpadded = strip_optional_b64_padding(token)?;

        // Check decoded upper bound BEFORE allocating or decoding.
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

        let bytes = base64url_decode(unpadded)?;
        if bytes.len() > MAX_SHARE_CODE_BYTES {
            return Err(field_err(
                "share_code",
                format!("share code exceeds {MAX_SHARE_CODE_BYTES}-byte maximum decoded size"),
            ));
        }

        let json_str = std::str::from_utf8(&bytes)
            .map_err(|_| field_err("share_code", "decoded payload is not valid UTF-8"))?;
        let val = mini_json::parse_value(json_str)
            .map_err(|e| field_err("share_code", format!("invalid recipe JSON: {e}")))?;
        let recipe = Self::deserialize(&val).map_err(|e| field_err("share_code", e.to_string()))?;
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
    if without_eq.is_empty() || without_eq.len() % 4 == 1 {
        return Err(field_err("share_code", "invalid base64url length"));
    }
    Ok(without_eq)
}

const B64URL_ALPHABET: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

fn base64url_encode(data: &[u8]) -> String {
    let out_len = (data.len() * 4).div_ceil(3);
    let mut out = String::with_capacity(out_len);
    let (chunks, rem) = data.as_chunks::<3>();
    for c in chunks {
        let n = ((c[0] as u32) << 16) | ((c[1] as u32) << 8) | (c[2] as u32);
        out.push(B64URL_ALPHABET[((n >> 18) & 0x3f) as usize] as char);
        out.push(B64URL_ALPHABET[((n >> 12) & 0x3f) as usize] as char);
        out.push(B64URL_ALPHABET[((n >> 6) & 0x3f) as usize] as char);
        out.push(B64URL_ALPHABET[(n & 0x3f) as usize] as char);
    }
    match rem.len() {
        1 => {
            let n = (rem[0] as u32) << 16;
            out.push(B64URL_ALPHABET[((n >> 18) & 0x3f) as usize] as char);
            out.push(B64URL_ALPHABET[((n >> 12) & 0x3f) as usize] as char);
        }
        2 => {
            let n = ((rem[0] as u32) << 16) | ((rem[1] as u32) << 8);
            out.push(B64URL_ALPHABET[((n >> 18) & 0x3f) as usize] as char);
            out.push(B64URL_ALPHABET[((n >> 12) & 0x3f) as usize] as char);
            out.push(B64URL_ALPHABET[((n >> 6) & 0x3f) as usize] as char);
        }
        _ => {}
    }
    out
}

fn decode_b64url_val(b: u8) -> Option<u32> {
    match b {
        b'A'..=b'Z' => Some((b - b'A') as u32),
        b'a'..=b'z' => Some((b - b'a' + 26) as u32),
        b'0'..=b'9' => Some((b - b'0' + 52) as u32),
        b'-' => Some(62),
        b'_' => Some(63),
        _ => None,
    }
}

fn base64url_decode(unpadded: &str) -> Result<Vec<u8>, ValidationError> {
    let raw = unpadded.as_bytes();
    let cap = (raw.len() / 4) * 3 + (raw.len() % 4).saturating_sub(1);
    let mut out = Vec::with_capacity(cap);

    let (chunks, rem) = raw.as_chunks::<4>();
    for c in chunks {
        let a = decode_b64url_val(c[0])
            .ok_or_else(|| field_err("share_code", "invalid base64url character"))?;
        let b = decode_b64url_val(c[1])
            .ok_or_else(|| field_err("share_code", "invalid base64url character"))?;
        let d = decode_b64url_val(c[2])
            .ok_or_else(|| field_err("share_code", "invalid base64url character"))?;
        let e = decode_b64url_val(c[3])
            .ok_or_else(|| field_err("share_code", "invalid base64url character"))?;
        let n = (a << 18) | (b << 12) | (d << 6) | e;
        out.push(((n >> 16) & 0xff) as u8);
        out.push(((n >> 8) & 0xff) as u8);
        out.push((n & 0xff) as u8);
    }
    match rem.len() {
        0 => {}
        2 => {
            let a = decode_b64url_val(rem[0])
                .ok_or_else(|| field_err("share_code", "invalid base64url character"))?;
            let b = decode_b64url_val(rem[1])
                .ok_or_else(|| field_err("share_code", "invalid base64url character"))?;
            let n = (a << 18) | (b << 12);
            out.push(((n >> 16) & 0xff) as u8);
        }
        3 => {
            let a = decode_b64url_val(rem[0])
                .ok_or_else(|| field_err("share_code", "invalid base64url character"))?;
            let b = decode_b64url_val(rem[1])
                .ok_or_else(|| field_err("share_code", "invalid base64url character"))?;
            let c = decode_b64url_val(rem[2])
                .ok_or_else(|| field_err("share_code", "invalid base64url character"))?;
            let n = (a << 18) | (b << 12) | (c << 6);
            out.push(((n >> 16) & 0xff) as u8);
            out.push(((n >> 8) & 0xff) as u8);
        }
        _ => return Err(field_err("share_code", "invalid base64url length")),
    }

    Ok(out)
}

/// Self-contained RFC 8259 JSON parser, `serde::Deserializer`, and `serde::Serializer` so
/// `gfl-schema` stays lightweight without adding external runtime JSON dependencies.
mod mini_json {
    use std::fmt;

    use serde::de::{
        self, DeserializeSeed, EnumAccess, IntoDeserializer, MapAccess, SeqAccess, VariantAccess,
        Visitor,
    };
    use serde::ser::{
        self, SerializeMap, SerializeSeq, SerializeStruct, SerializeStructVariant, SerializeTuple,
        SerializeTupleStruct, SerializeTupleVariant,
    };
    use serde::{Serialize, forward_to_deserialize_any};

    const MAX_JSON_DEPTH: usize = 32;

    #[derive(Debug, Clone, PartialEq)]
    pub(super) struct JsonError(String);

    impl fmt::Display for JsonError {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str(&self.0)
        }
    }

    impl std::error::Error for JsonError {}

    impl de::Error for JsonError {
        fn custom<T: fmt::Display>(msg: T) -> Self {
            Self(msg.to_string())
        }
    }

    impl ser::Error for JsonError {
        fn custom<T: fmt::Display>(msg: T) -> Self {
            Self(msg.to_string())
        }
    }

    #[derive(Debug, Clone, PartialEq)]
    pub(super) enum JsonNum {
        Pos(u64),
        Neg(i64),
        Float(f64),
    }

    #[derive(Debug, Clone, PartialEq)]
    pub(super) enum JsonValue {
        Null,
        Bool(bool),
        Number(JsonNum),
        Str(String),
        Array(Vec<JsonValue>),
        Object(Vec<(String, JsonValue)>),
    }

    impl JsonValue {
        pub(super) fn as_object(&self) -> Option<&[(String, JsonValue)]> {
            match self {
                JsonValue::Object(entries) => Some(entries),
                _ => None,
            }
        }
    }

    pub(super) fn parse_value(input: &str) -> Result<JsonValue, JsonError> {
        let mut p = Parser {
            bytes: input.as_bytes(),
            pos: 0,
        };
        let v = p.parse_val(0)?;
        p.skip_ws();
        if p.pos != p.bytes.len() {
            return Err(JsonError(format!(
                "unexpected trailing characters at byte {}",
                p.pos
            )));
        }
        Ok(v)
    }

    struct Parser<'a> {
        bytes: &'a [u8],
        pos: usize,
    }

    impl<'a> Parser<'a> {
        fn skip_ws(&mut self) {
            while let Some(&b) = self.bytes.get(self.pos) {
                if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                    self.pos += 1;
                } else {
                    break;
                }
            }
        }

        fn peek(&self) -> Option<u8> {
            self.bytes.get(self.pos).copied()
        }

        fn parse_val(&mut self, depth: usize) -> Result<JsonValue, JsonError> {
            if depth > MAX_JSON_DEPTH {
                return Err(JsonError("JSON nesting depth exceeded".into()));
            }
            self.skip_ws();
            let Some(b) = self.peek() else {
                return Err(JsonError("unexpected end of JSON".into()));
            };
            match b {
                b'n' => self.parse_literal(b"null", JsonValue::Null),
                b't' => self.parse_literal(b"true", JsonValue::Bool(true)),
                b'f' => self.parse_literal(b"false", JsonValue::Bool(false)),
                b'"' => self.parse_string().map(JsonValue::Str),
                b'[' => self.parse_array(depth + 1),
                b'{' => self.parse_object(depth + 1),
                b'-' | b'0'..=b'9' => self.parse_number(),
                _ => Err(JsonError(format!(
                    "unexpected byte 0x{b:02x} at position {}",
                    self.pos
                ))),
            }
        }

        fn parse_literal(&mut self, lit: &[u8], val: JsonValue) -> Result<JsonValue, JsonError> {
            if self.bytes.get(self.pos..self.pos + lit.len()) == Some(lit) {
                self.pos += lit.len();
                Ok(val)
            } else {
                Err(JsonError(format!("invalid literal at byte {}", self.pos)))
            }
        }

        fn parse_hex4(&mut self) -> Result<u16, JsonError> {
            let Some(slice) = self.bytes.get(self.pos..self.pos + 4) else {
                return Err(JsonError("incomplete \\uXXXX escape".into()));
            };
            let mut acc = 0u16;
            for &c in slice {
                let d = match c {
                    b'0'..=b'9' => (c - b'0') as u16,
                    b'a'..=b'f' => (c - b'a' + 10) as u16,
                    b'A'..=b'F' => (c - b'A' + 10) as u16,
                    _ => return Err(JsonError("invalid hex digit in \\uXXXX escape".into())),
                };
                acc = (acc << 4) | d;
            }
            self.pos += 4;
            Ok(acc)
        }

        fn parse_string(&mut self) -> Result<String, JsonError> {
            if self.peek() != Some(b'"') {
                return Err(JsonError("expected `\"`".into()));
            }
            self.pos += 1;
            let mut out = String::new();
            while self.pos < self.bytes.len() {
                let b = self.bytes[self.pos];
                if b == b'"' {
                    self.pos += 1;
                    return Ok(out);
                }
                if b < 0x20 {
                    return Err(JsonError("unescaped control character in string".into()));
                }
                if b == b'\\' {
                    self.pos += 1;
                    let Some(esc) = self.peek() else {
                        return Err(JsonError("unterminated escape sequence".into()));
                    };
                    self.pos += 1;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{0008}'),
                        b'f' => out.push('\u{000C}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let hi = self.parse_hex4()?;
                            let code = if (0xD800..=0xDBFF).contains(&hi) {
                                if self.bytes.get(self.pos..self.pos + 2) != Some(b"\\u") {
                                    return Err(JsonError("unpaired high UTF-16 surrogate".into()));
                                }
                                self.pos += 2;
                                let lo = self.parse_hex4()?;
                                if !(0xDC00..=0xDFFF).contains(&lo) {
                                    return Err(JsonError("invalid low UTF-16 surrogate".into()));
                                }
                                0x10000 + (((hi as u32 - 0xD800) << 10) | (lo as u32 - 0xDC00))
                            } else if (0xDC00..=0xDFFF).contains(&hi) {
                                return Err(JsonError("unpaired low UTF-16 surrogate".into()));
                            } else {
                                hi as u32
                            };
                            let ch = char::from_u32(code)
                                .ok_or_else(|| JsonError("invalid Unicode scalar".into()))?;
                            out.push(ch);
                        }
                        _ => return Err(JsonError("invalid JSON escape character".into())),
                    }
                    continue;
                }

                // Consume contiguous plain UTF-8 bytes up to next quote, backslash, or control byte.
                let start = self.pos;
                while let Some(&c) = self.bytes.get(self.pos) {
                    if c == b'"' || c == b'\\' || c < 0x20 {
                        break;
                    }
                    self.pos += 1;
                }
                let chunk = std::str::from_utf8(&self.bytes[start..self.pos])
                    .map_err(|_| JsonError("invalid UTF-8 in JSON string".into()))?;
                out.push_str(chunk);
            }
            Err(JsonError("unterminated JSON string".into()))
        }

        fn parse_number(&mut self) -> Result<JsonValue, JsonError> {
            let start = self.pos;
            let neg = if self.peek() == Some(b'-') {
                self.pos += 1;
                true
            } else {
                false
            };

            match self.peek() {
                Some(b'0') => {
                    self.pos += 1;
                    if matches!(self.peek(), Some(b'0'..=b'9')) {
                        return Err(JsonError("leading zeros are not allowed".into()));
                    }
                }
                Some(b'1'..=b'9') => {
                    self.pos += 1;
                    while matches!(self.peek(), Some(b'0'..=b'9')) {
                        self.pos += 1;
                    }
                }
                _ => return Err(JsonError("invalid JSON number".into())),
            }

            let mut is_float = false;
            if self.peek() == Some(b'.') {
                is_float = true;
                self.pos += 1;
                if !matches!(self.peek(), Some(b'0'..=b'9')) {
                    return Err(JsonError("expected digit after decimal point".into()));
                }
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            if matches!(self.peek(), Some(b'e' | b'E')) {
                is_float = true;
                self.pos += 1;
                if matches!(self.peek(), Some(b'+' | b'-')) {
                    self.pos += 1;
                }
                if !matches!(self.peek(), Some(b'0'..=b'9')) {
                    return Err(JsonError("expected digit in exponent".into()));
                }
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }

            let s = std::str::from_utf8(&self.bytes[start..self.pos])
                .map_err(|_| JsonError("invalid number UTF-8".into()))?;
            if !is_float {
                if neg {
                    if let Ok(i) = s.parse::<i64>() {
                        return Ok(JsonValue::Number(JsonNum::Neg(i)));
                    }
                } else if let Ok(u) = s.parse::<u64>() {
                    return Ok(JsonValue::Number(JsonNum::Pos(u)));
                }
            }
            let f = s
                .parse::<f64>()
                .map_err(|_| JsonError("invalid floating-point number".into()))?;
            if !f.is_finite() {
                return Err(JsonError("non-finite JSON number".into()));
            }
            Ok(JsonValue::Number(JsonNum::Float(f)))
        }

        fn parse_array(&mut self, depth: usize) -> Result<JsonValue, JsonError> {
            self.pos += 1; // '['
            self.skip_ws();
            let mut items = Vec::new();
            if self.peek() == Some(b']') {
                self.pos += 1;
                return Ok(JsonValue::Array(items));
            }
            loop {
                items.push(self.parse_val(depth)?);
                self.skip_ws();
                match self.peek() {
                    Some(b',') => {
                        self.pos += 1;
                    }
                    Some(b']') => {
                        self.pos += 1;
                        return Ok(JsonValue::Array(items));
                    }
                    _ => return Err(JsonError("expected `,` or `]` in array".into())),
                }
            }
        }

        fn parse_object(&mut self, depth: usize) -> Result<JsonValue, JsonError> {
            self.pos += 1; // '{'
            self.skip_ws();
            let mut entries: Vec<(String, JsonValue)> = Vec::new();
            if self.peek() == Some(b'}') {
                self.pos += 1;
                return Ok(JsonValue::Object(entries));
            }
            loop {
                self.skip_ws();
                let key = self.parse_string()?;
                if entries.iter().any(|(k, _)| k == &key) {
                    return Err(JsonError(format!("duplicate object key `{key}`")));
                }
                self.skip_ws();
                if self.peek() != Some(b':') {
                    return Err(JsonError("expected `:` after object key".into()));
                }
                self.pos += 1;
                let val = self.parse_val(depth)?;
                entries.push((key, val));
                self.skip_ws();
                match self.peek() {
                    Some(b',') => {
                        self.pos += 1;
                    }
                    Some(b'}') => {
                        self.pos += 1;
                        return Ok(JsonValue::Object(entries));
                    }
                    _ => return Err(JsonError("expected `,` or `}` in object".into())),
                }
            }
        }
    }

    impl<'de> de::Deserializer<'de> for &'de JsonValue {
        type Error = JsonError;

        fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
            match self {
                JsonValue::Null => visitor.visit_unit(),
                JsonValue::Bool(b) => visitor.visit_bool(*b),
                JsonValue::Number(JsonNum::Pos(u)) => visitor.visit_u64(*u),
                JsonValue::Number(JsonNum::Neg(i)) => visitor.visit_i64(*i),
                JsonValue::Number(JsonNum::Float(f)) => visitor.visit_f64(*f),
                JsonValue::Str(s) => visitor.visit_borrowed_str(s),
                JsonValue::Array(items) => visitor.visit_seq(SliceSeq { iter: items.iter() }),
                JsonValue::Object(entries) => visitor.visit_map(ObjMap {
                    iter: entries.iter(),
                    pending: None,
                }),
            }
        }

        fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Self::Error> {
            match self {
                JsonValue::Null => visitor.visit_none(),
                _ => visitor.visit_some(self),
            }
        }

        fn deserialize_enum<V: Visitor<'de>>(
            self,
            _name: &'static str,
            _variants: &'static [&'static str],
            visitor: V,
        ) -> Result<V::Value, Self::Error> {
            match self {
                JsonValue::Str(s) => visitor.visit_enum(s.as_str().into_deserializer()),
                JsonValue::Object(entries) if entries.len() == 1 => {
                    let (k, v) = &entries[0];
                    visitor.visit_enum(ObjEnum {
                        variant: k.as_str(),
                        value: v,
                    })
                }
                _ => Err(JsonError(
                    "expected string or single-key enum object".into(),
                )),
            }
        }

        fn deserialize_ignored_any<V: Visitor<'de>>(
            self,
            visitor: V,
        ) -> Result<V::Value, Self::Error> {
            visitor.visit_unit()
        }

        forward_to_deserialize_any! {
            bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
            bytes byte_buf unit unit_struct newtype_struct seq tuple
            tuple_struct map struct identifier
        }
    }

    struct SliceSeq<'a> {
        iter: std::slice::Iter<'a, JsonValue>,
    }

    impl<'de> SeqAccess<'de> for SliceSeq<'de> {
        type Error = JsonError;

        fn next_element_seed<T: DeserializeSeed<'de>>(
            &mut self,
            seed: T,
        ) -> Result<Option<T::Value>, Self::Error> {
            match self.iter.next() {
                Some(v) => seed.deserialize(v).map(Some),
                None => Ok(None),
            }
        }
    }

    struct ObjMap<'a> {
        iter: std::slice::Iter<'a, (String, JsonValue)>,
        pending: Option<&'a JsonValue>,
    }

    impl<'de> MapAccess<'de> for ObjMap<'de> {
        type Error = JsonError;

        fn next_key_seed<K: DeserializeSeed<'de>>(
            &mut self,
            seed: K,
        ) -> Result<Option<K::Value>, Self::Error> {
            match self.iter.next() {
                Some((k, v)) => {
                    self.pending = Some(v);
                    seed.deserialize(k.as_str().into_deserializer()).map(Some)
                }
                None => Ok(None),
            }
        }

        fn next_value_seed<V: DeserializeSeed<'de>>(
            &mut self,
            seed: V,
        ) -> Result<V::Value, Self::Error> {
            let v = self
                .pending
                .take()
                .ok_or_else(|| JsonError("missing map value".into()))?;
            seed.deserialize(v)
        }
    }

    struct ObjEnum<'a> {
        variant: &'a str,
        value: &'a JsonValue,
    }

    impl<'de> EnumAccess<'de> for ObjEnum<'de> {
        type Error = JsonError;
        type Variant = &'de JsonValue;

        fn variant_seed<V: DeserializeSeed<'de>>(
            self,
            seed: V,
        ) -> Result<(V::Value, Self::Variant), Self::Error> {
            let v = seed.deserialize(self.variant.into_deserializer())?;
            Ok((v, self.value))
        }
    }

    impl<'de> VariantAccess<'de> for &'de JsonValue {
        type Error = JsonError;

        fn unit_variant(self) -> Result<(), Self::Error> {
            match self {
                JsonValue::Null => Ok(()),
                _ => Err(JsonError("expected unit variant".into())),
            }
        }

        fn newtype_variant_seed<T: DeserializeSeed<'de>>(
            self,
            seed: T,
        ) -> Result<T::Value, Self::Error> {
            seed.deserialize(self)
        }

        fn tuple_variant<V: Visitor<'de>>(
            self,
            _len: usize,
            visitor: V,
        ) -> Result<V::Value, Self::Error> {
            de::Deserializer::deserialize_seq(self, visitor)
        }

        fn struct_variant<V: Visitor<'de>>(
            self,
            _fields: &'static [&'static str],
            visitor: V,
        ) -> Result<V::Value, Self::Error> {
            de::Deserializer::deserialize_map(self, visitor)
        }
    }

    pub(super) fn to_string<T: Serialize + ?Sized>(value: &T) -> Result<String, JsonError> {
        let mut ser = Serializer {
            out: String::with_capacity(256),
        };
        value.serialize(&mut ser)?;
        Ok(ser.out)
    }

    struct Serializer {
        out: String,
    }

    impl Serializer {
        fn write_escaped_str(&mut self, s: &str) {
            self.out.push('"');
            for ch in s.chars() {
                match ch {
                    '"' => self.out.push_str("\\\""),
                    '\\' => self.out.push_str("\\\\"),
                    '\u{0008}' => self.out.push_str("\\b"),
                    '\u{000C}' => self.out.push_str("\\f"),
                    '\n' => self.out.push_str("\\n"),
                    '\r' => self.out.push_str("\\r"),
                    '\t' => self.out.push_str("\\t"),
                    c if (c as u32) < 0x20 => {
                        use std::fmt::Write;
                        let _ = write!(self.out, "\\u{:04x}", c as u32);
                    }
                    c => self.out.push(c),
                }
            }
            self.out.push('"');
        }
    }

    impl<'a> ser::Serializer for &'a mut Serializer {
        type Ok = ();
        type Error = JsonError;
        type SerializeSeq = Compound<'a>;
        type SerializeTuple = Compound<'a>;
        type SerializeTupleStruct = Compound<'a>;
        type SerializeTupleVariant = Compound<'a>;
        type SerializeMap = Compound<'a>;
        type SerializeStruct = Compound<'a>;
        type SerializeStructVariant = Compound<'a>;

        fn serialize_bool(self, v: bool) -> Result<(), Self::Error> {
            self.out.push_str(if v { "true" } else { "false" });
            Ok(())
        }

        fn serialize_i8(self, v: i8) -> Result<(), Self::Error> {
            self.serialize_i64(v as i64)
        }

        fn serialize_i16(self, v: i16) -> Result<(), Self::Error> {
            self.serialize_i64(v as i64)
        }

        fn serialize_i32(self, v: i32) -> Result<(), Self::Error> {
            self.serialize_i64(v as i64)
        }

        fn serialize_i64(self, v: i64) -> Result<(), Self::Error> {
            self.out.push_str(&v.to_string());
            Ok(())
        }

        fn serialize_u8(self, v: u8) -> Result<(), Self::Error> {
            self.serialize_u64(v as u64)
        }

        fn serialize_u16(self, v: u16) -> Result<(), Self::Error> {
            self.serialize_u64(v as u64)
        }

        fn serialize_u32(self, v: u32) -> Result<(), Self::Error> {
            self.serialize_u64(v as u64)
        }

        fn serialize_u64(self, v: u64) -> Result<(), Self::Error> {
            self.out.push_str(&v.to_string());
            Ok(())
        }

        fn serialize_f32(self, v: f32) -> Result<(), Self::Error> {
            self.serialize_f64(v as f64)
        }

        fn serialize_f64(self, v: f64) -> Result<(), Self::Error> {
            if !v.is_finite() {
                return Err(JsonError("cannot serialize non-finite float".into()));
            }
            self.out.push_str(&v.to_string());
            Ok(())
        }

        fn serialize_char(self, v: char) -> Result<(), Self::Error> {
            let mut buf = [0u8; 4];
            self.serialize_str(v.encode_utf8(&mut buf))
        }

        fn serialize_str(self, v: &str) -> Result<(), Self::Error> {
            self.write_escaped_str(v);
            Ok(())
        }

        fn serialize_bytes(self, v: &[u8]) -> Result<(), Self::Error> {
            let mut seq = self.serialize_seq(Some(v.len()))?;
            for b in v {
                SerializeSeq::serialize_element(&mut seq, b)?;
            }
            SerializeSeq::end(seq)
        }

        fn serialize_none(self) -> Result<(), Self::Error> {
            self.out.push_str("null");
            Ok(())
        }

        fn serialize_some<T: ?Sized + Serialize>(self, value: &T) -> Result<(), Self::Error> {
            value.serialize(self)
        }

        fn serialize_unit(self) -> Result<(), Self::Error> {
            self.out.push_str("null");
            Ok(())
        }

        fn serialize_unit_struct(self, _name: &'static str) -> Result<(), Self::Error> {
            self.serialize_unit()
        }

        fn serialize_unit_variant(
            self,
            _name: &'static str,
            _variant_index: u32,
            variant: &'static str,
        ) -> Result<(), Self::Error> {
            self.serialize_str(variant)
        }

        fn serialize_newtype_struct<T: ?Sized + Serialize>(
            self,
            _name: &'static str,
            value: &T,
        ) -> Result<(), Self::Error> {
            value.serialize(self)
        }

        fn serialize_newtype_variant<T: ?Sized + Serialize>(
            self,
            _name: &'static str,
            _variant_index: u32,
            variant: &'static str,
            value: &T,
        ) -> Result<(), Self::Error> {
            self.out.push('{');
            self.write_escaped_str(variant);
            self.out.push(':');
            value.serialize(&mut *self)?;
            self.out.push('}');
            Ok(())
        }

        fn serialize_seq(self, _len: Option<usize>) -> Result<Self::SerializeSeq, Self::Error> {
            self.out.push('[');
            Ok(Compound {
                ser: self,
                first: true,
                close_outer: false,
            })
        }

        fn serialize_tuple(self, len: usize) -> Result<Self::SerializeTuple, Self::Error> {
            self.serialize_seq(Some(len))
        }

        fn serialize_tuple_struct(
            self,
            _name: &'static str,
            len: usize,
        ) -> Result<Self::SerializeTupleStruct, Self::Error> {
            self.serialize_seq(Some(len))
        }

        fn serialize_tuple_variant(
            self,
            _name: &'static str,
            _variant_index: u32,
            variant: &'static str,
            _len: usize,
        ) -> Result<Self::SerializeTupleVariant, Self::Error> {
            self.out.push('{');
            self.write_escaped_str(variant);
            self.out.push_str(":[");
            Ok(Compound {
                ser: self,
                first: true,
                close_outer: true,
            })
        }

        fn serialize_map(self, _len: Option<usize>) -> Result<Self::SerializeMap, Self::Error> {
            self.out.push('{');
            Ok(Compound {
                ser: self,
                first: true,
                close_outer: false,
            })
        }

        fn serialize_struct(
            self,
            _name: &'static str,
            len: usize,
        ) -> Result<Self::SerializeStruct, Self::Error> {
            self.serialize_map(Some(len))
        }

        fn serialize_struct_variant(
            self,
            _name: &'static str,
            _variant_index: u32,
            variant: &'static str,
            _len: usize,
        ) -> Result<Self::SerializeStructVariant, Self::Error> {
            self.out.push('{');
            self.write_escaped_str(variant);
            self.out.push_str(":{");
            Ok(Compound {
                ser: self,
                first: true,
                close_outer: true,
            })
        }
    }

    struct Compound<'a> {
        ser: &'a mut Serializer,
        first: bool,
        close_outer: bool,
    }

    impl SerializeSeq for Compound<'_> {
        type Ok = ();
        type Error = JsonError;

        fn serialize_element<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), JsonError> {
            if !self.first {
                self.ser.out.push(',');
            }
            self.first = false;
            value.serialize(&mut *self.ser)
        }

        fn end(self) -> Result<(), JsonError> {
            self.ser.out.push(']');
            Ok(())
        }
    }

    impl SerializeTuple for Compound<'_> {
        type Ok = ();
        type Error = JsonError;

        fn serialize_element<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), JsonError> {
            SerializeSeq::serialize_element(self, value)
        }

        fn end(self) -> Result<(), JsonError> {
            SerializeSeq::end(self)
        }
    }

    impl SerializeTupleStruct for Compound<'_> {
        type Ok = ();
        type Error = JsonError;

        fn serialize_field<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), JsonError> {
            SerializeSeq::serialize_element(self, value)
        }

        fn end(self) -> Result<(), JsonError> {
            SerializeSeq::end(self)
        }
    }

    impl SerializeTupleVariant for Compound<'_> {
        type Ok = ();
        type Error = JsonError;

        fn serialize_field<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), JsonError> {
            SerializeSeq::serialize_element(self, value)
        }

        fn end(self) -> Result<(), JsonError> {
            self.ser.out.push(']');
            if self.close_outer {
                self.ser.out.push('}');
            }
            Ok(())
        }
    }

    impl SerializeMap for Compound<'_> {
        type Ok = ();
        type Error = JsonError;

        fn serialize_key<T: ?Sized + Serialize>(&mut self, key: &T) -> Result<(), JsonError> {
            if !self.first {
                self.ser.out.push(',');
            }
            self.first = false;
            key.serialize(&mut *self.ser)?;
            self.ser.out.push(':');
            Ok(())
        }

        fn serialize_value<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), JsonError> {
            value.serialize(&mut *self.ser)
        }

        fn end(self) -> Result<(), JsonError> {
            self.ser.out.push('}');
            Ok(())
        }
    }

    impl SerializeStruct for Compound<'_> {
        type Ok = ();
        type Error = JsonError;

        fn serialize_field<T: ?Sized + Serialize>(
            &mut self,
            key: &'static str,
            value: &T,
        ) -> Result<(), JsonError> {
            SerializeMap::serialize_key(self, key)?;
            SerializeMap::serialize_value(self, value)
        }

        fn end(self) -> Result<(), JsonError> {
            self.ser.out.push('}');
            Ok(())
        }
    }

    impl SerializeStructVariant for Compound<'_> {
        type Ok = ();
        type Error = JsonError;

        fn serialize_field<T: ?Sized + Serialize>(
            &mut self,
            key: &'static str,
            value: &T,
        ) -> Result<(), JsonError> {
            SerializeMap::serialize_key(self, key)?;
            SerializeMap::serialize_value(self, value)
        }

        fn end(self) -> Result<(), JsonError> {
            self.ser.out.push('}');
            if self.close_outer {
                self.ser.out.push('}');
            }
            Ok(())
        }
    }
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
                },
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

        // 1) Raw base64url token
        let r1 = GflRecipe::from_share_code(&code, Some(&cat)).expect("decode raw share code");
        assert_eq!(r1, recipe);

        // 2) `#r=<base64url>` fragment
        let frag = format!("#r={code}");
        let r2 = GflRecipe::from_share_code(&frag, Some(&cat)).expect("decode #r= fragment");
        assert_eq!(r2, recipe);

        // 3) Full URL with query string and multiple hash params
        let full_url = format!(
            "https://beingnoability.github.io/GoForLinux/?utm_source=youtube#lang=zh-CN&r={code}&step=1"
        );
        let r3 = GflRecipe::from_share_code(&full_url, Some(&cat)).expect("decode full URL");
        assert_eq!(r3, recipe);

        // URL missing `#r=` must fail cleanly.
        assert!(GflRecipe::from_share_code("https://example.com/#other=123", None).is_err());
        assert!(GflRecipe::from_share_code("https://example.com/", None).is_err());
    }

    #[test]
    fn parse_json_or_redacted_intent_handles_recipe_and_redacted_intent() {
        let intent = sample_full_intent();
        let cat = bundled_test_catalog();

        // 1) Pretty-printed GflRecipe JSON (including omitted optional fields & defaults)
        let minimal_recipe_json = r#"{
            "schema_version": 1,
            "distro_id": "ubuntu-26.04-lts-desktop"
        }"#;
        let parsed_min = GflRecipe::parse_json_or_redacted_intent(minimal_recipe_json, Some(&cat))
            .expect("parse minimal recipe");
        assert!(parsed_min.include_live_entry, "default must be true");
        assert_eq!(parsed_min.region_profile, RegionProfile::Global);

        // 2) Redacted UserIntent JSON (`password_sha512: "<redacted>"`, `wifi.psk: "<redacted>"`)
        let redacted_json = serde_json::to_string_pretty(&intent.redacted()).unwrap();
        // Direct GflRecipe deserialization MUST reject UserIntent dumps via deny_unknown_fields:
        assert!(serde_json::from_str::<GflRecipe>(&redacted_json).is_err());

        // `parse_json_or_redacted_intent` safely strips identity/network/mirrors/output/safety_mode:
        let imported = GflRecipe::parse_json_or_redacted_intent(&redacted_json, Some(&cat))
            .expect("import redacted UserIntent");
        assert_eq!(imported.distro_id, "fedora-kde-45");
        assert!(!imported.include_live_entry);
        assert_eq!(imported.region_profile, RegionProfile::Cn);
        assert_eq!(imported.experience, intent.experience);
        assert_eq!(imported.software, intent.software);
        assert_eq!(imported.name, None);

        // 3) GflRecipe JSON polluted with an unexpected `safety_mode` or `identity` field is rejected:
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
        let original_locale = base.localization.locale.clone();
        let original_tz = base.localization.timezone.clone();
        let original_kb = base.localization.keyboard_layout.clone();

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

        assert_eq!(
            base.target.safety_mode,
            SafetyMode::InteractiveStorage,
            "shared recipes must NEVER leave FullWipeUnattended enabled"
        );
        assert_eq!(base.target.distro_id, "ubuntu-26.04-lts-desktop");
        assert!(base.target.include_live_entry);
        assert_eq!(base.localization.region_profile, RegionProfile::Global);
        assert_eq!(base.software, recipe.software);

        // Stale cross-distro speed-test mirrors are cleared:
        assert_eq!(base.mirrors, MirrorSelection::default());

        // Host-local & secret fields remain untouched:
        assert_eq!(base.identity, original_identity);
        assert_eq!(base.network, original_network);
        assert_eq!(base.output, original_output);
        assert_eq!(base.localization.locale, original_locale);
        assert_eq!(base.localization.timezone, original_tz);
        assert_eq!(base.localization.keyboard_layout, original_kb);
    }

    #[test]
    fn enforces_collection_caps_and_region_eligibility() {
        let cat = bundled_test_catalog();
        let base = GflRecipe::from_intent(&sample_full_intent(), None, None);

        let mut too_many_presets = base.clone();
        too_many_presets.software.preset_ids =
            vec!["gaming".to_string(); MAX_RECIPE_PRESET_IDS + 1];
        assert!(matches!(
            too_many_presets.validate(None),
            Err(ValidationError::Field {
                field: "software.preset_ids",
                ..
            })
        ));

        let mut too_many_curated = base.clone();
        too_many_curated.software.curated_ids =
            vec!["vscode".to_string(); MAX_RECIPE_CURATED_IDS + 1];
        assert!(matches!(
            too_many_curated.validate(None),
            Err(ValidationError::Field {
                field: "software.curated_ids",
                ..
            })
        ));

        let mut too_many_flatpaks = base.clone();
        too_many_flatpaks.software.flatpak_ids =
            vec!["org.videolan.VLC".to_string(); MAX_RECIPE_FLATPAK_IDS + 1];
        assert!(matches!(
            too_many_flatpaks.validate(None),
            Err(ValidationError::Field {
                field: "software.flatpak_ids",
                ..
            })
        ));

        // `cn_daily` and `wechat` are `cn`-only in catalog.v1.json: rejected for `Global`, allowed for `Cn`.
        let mut off_region_preset = base.clone();
        off_region_preset.region_profile = RegionProfile::Global;
        off_region_preset.software.preset_ids = vec!["cn_daily".to_string()];
        off_region_preset.software.curated_ids.clear();
        assert!(matches!(
            off_region_preset.validate(Some(&cat)),
            Err(ValidationError::Field {
                field: "software.preset_ids",
                ..
            })
        ));

        let mut off_region_app = base;
        off_region_app.region_profile = RegionProfile::Global;
        off_region_app.software.preset_ids.clear();
        off_region_app.software.curated_ids = vec!["wechat".to_string()];
        assert!(matches!(
            off_region_app.validate(Some(&cat)),
            Err(ValidationError::Field {
                field: "software.curated_ids",
                ..
            })
        ));
    }

    #[test]
    fn rejects_oversized_share_code_and_invalid_fields() {
        let huge_payload = vec![b'a'; MAX_SHARE_CODE_BYTES + 1];
        let huge_code = base64url_encode(&huge_payload);
        let err = GflRecipe::from_share_code(&huge_code, None).unwrap_err();
        assert!(
            matches!(&err, ValidationError::Field { field: "share_code", reason } if reason.contains("16384")),
            "unexpected error for oversized share code: {err:?}"
        );

        // Bad schema_version
        let mut bad_ver = GflRecipe::from_intent(&sample_full_intent(), None, None);
        bad_ver.schema_version = 99;
        assert_eq!(
            bad_ver.validate(None),
            Err(ValidationError::SchemaVersion {
                found: 99,
                expected: SCHEMA_VERSION
            })
        );

        // Name > 80 chars or containing control chars
        let mut bad_name = GflRecipe::from_intent(
            &sample_full_intent(),
            Some("x".repeat(MAX_RECIPE_NAME_CHARS + 1)),
            None,
        );
        assert!(bad_name.validate(None).is_err());
        bad_name.name = Some("Bad\nTitle".to_string());
        assert!(bad_name.validate(None).is_err());

        // Description > 280 chars or containing control chars
        let mut bad_desc = GflRecipe::from_intent(
            &sample_full_intent(),
            None,
            Some("d".repeat(MAX_RECIPE_DESCRIPTION_CHARS + 1)),
        );
        assert!(bad_desc.validate(None).is_err());
        bad_desc.description = Some("Bad\x07Desc".to_string());
        assert!(bad_desc.validate(None).is_err());
    }

    #[test]
    fn rejects_unknown_catalog_ids_and_bad_flatpak_ids() {
        let cat = bundled_test_catalog();
        let base = GflRecipe::from_intent(&sample_full_intent(), None, None);

        let mut unknown_distro = base.clone();
        unknown_distro.distro_id = "arch-rolling-99".to_string();
        // Syntax-only passes without catalog, fails against catalog:
        assert!(unknown_distro.validate(None).is_ok());
        assert!(matches!(
            unknown_distro.validate(Some(&cat)),
            Err(ValidationError::Field {
                field: "distro_id",
                ..
            })
        ));

        let mut unknown_preset = base.clone();
        unknown_preset.software.preset_ids = vec!["nonexistent_pack".to_string()];
        assert!(unknown_preset.validate(None).is_ok());
        assert!(matches!(
            unknown_preset.validate(Some(&cat)),
            Err(ValidationError::Field {
                field: "software.preset_ids",
                ..
            })
        ));

        let mut unknown_app = base.clone();
        unknown_app.software.curated_ids = vec!["nonexistent_app".to_string()];
        assert!(unknown_app.validate(None).is_ok());
        assert!(matches!(
            unknown_app.validate(Some(&cat)),
            Err(ValidationError::Field {
                field: "software.curated_ids",
                ..
            })
        ));

        let mut bad_flatpak = base;
        bad_flatpak.software.flatpak_ids = vec!["evil; rm -rf /".to_string()];
        assert!(matches!(
            bad_flatpak.validate(None),
            Err(ValidationError::Field {
                field: "software.flatpak_ids",
                ..
            })
        ));
    }

    #[test]
    fn deep_link_and_query_string_share_urls_roundtrip_cleanly() {
        let cat = bundled_test_catalog();
        let recipe = GflRecipe::from_intent(
            &sample_full_intent(),
            Some("CS101 Deep Link".into()),
            Some("Zero-secret protocol test".into()),
        );
        let deep = recipe.to_deep_link().unwrap();
        assert!(deep.starts_with("goforlinux://recipe?r="), "{deep}");

        let decoded_deep = GflRecipe::from_share_code(&deep, Some(&cat)).unwrap();
        assert_eq!(decoded_deep, recipe);

        let multi_query = format!(
            "goforlinux://open?utm_source=pages&r={}&lang=zh-CN#top",
            recipe.to_share_code().unwrap()
        );
        let decoded_multi = GflRecipe::from_share_code(&multi_query, Some(&cat)).unwrap();
        assert_eq!(decoded_multi, recipe);

        assert!(GflRecipe::from_share_code("goforlinux://recipe?foo=bar", Some(&cat)).is_err());
    }

    #[test]
    fn dotfiles_repo_url_enforces_https_no_creds_and_strips_on_default_import() {
        use crate::validation::is_valid_dotfiles_repo_url;

        assert!(is_valid_dotfiles_repo_url(
            "https://github.com/alex/dotfiles"
        ));
        assert!(is_valid_dotfiles_repo_url(
            "https://gitlab.com/team/sub/dotfiles.git"
        ));
        assert!(!is_valid_dotfiles_repo_url(
            "http://github.com/alex/dotfiles"
        ));
        assert!(!is_valid_dotfiles_repo_url(
            "git@github.com:alex/dotfiles.git"
        ));
        assert!(!is_valid_dotfiles_repo_url(
            "ssh://github.com/alex/dotfiles.git"
        ));
        assert!(!is_valid_dotfiles_repo_url(
            "https://user:ghp_secret@github.com/alex/dotfiles"
        ));
        assert!(!is_valid_dotfiles_repo_url(
            "https://github.com/alex/dotfiles?hook=1"
        ));
        assert!(!is_valid_dotfiles_repo_url(
            "https://github.com/alex/../etc/passwd"
        ));
        assert!(!is_valid_dotfiles_repo_url(
            "https://github.com/-upload-pack/repo"
        ));
        assert!(!is_valid_dotfiles_repo_url(
            "https://localhost/alex/dotfiles"
        ));

        let mut author = sample_full_intent();
        author.experience.dotfiles_repo = Some("https://github.com/alex/dotfiles.git".to_string());
        let recipe = GflRecipe::from_intent(&author, Some("Dev Rig".into()), None);
        let code = recipe.to_share_code().unwrap();
        let decoded = GflRecipe::from_share_code(&code, None).unwrap();
        assert_eq!(
            decoded.experience.dotfiles_repo.as_deref(),
            Some("https://github.com/alex/dotfiles.git")
        );

        // Default import strips external dotfiles_repo (Zero-RCE / no passive clone).
        let mut target = sample_full_intent();
        target.experience.dotfiles_repo = None;
        decoded.apply_to_intent(&mut target);
        assert_eq!(target.experience.dotfiles_repo, None);

        // Explicit user opt-in preserves the validated HTTPS dotfiles_repo.
        decoded.apply_to_intent_with_options(&mut target, true);
        assert_eq!(
            target.experience.dotfiles_repo.as_deref(),
            Some("https://github.com/alex/dotfiles.git")
        );
    }
}
