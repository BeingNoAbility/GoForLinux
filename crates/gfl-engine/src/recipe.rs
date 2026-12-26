//! Shareable recipe parsing, intent initialization (validate-after-all-overrides), and safe path joins.

use std::path::{Path, PathBuf};

use gfl_platform::native_host_service;
use gfl_schema::{
    ContainerRuntime, ExperienceConfig, GflRecipe, IdentityConfig, LocalizationConfig,
    RegionProfile, RemoteCatalog, SafetyMode, SoftwareSelection, TargetConfig, UserIntent,
    hash_password_sha512,
};

use crate::EngineError;

/// Parse a `.gfl.json` file path, raw JSON, `#r=` share code, URL, or `goforlinux://` deep link.
pub fn parse_recipe_arg(raw_arg: &str, cat: &RemoteCatalog) -> Result<GflRecipe, EngineError> {
    let arg = raw_arg.trim();
    if arg.starts_with("#r=")
        || arg.starts_with("r=")
        || arg.starts_with("goforlinux://")
        || arg.contains("#r=")
        || arg.contains("?r=")
    {
        return Ok(GflRecipe::from_share_code(arg, Some(cat))?);
    }
    let candidate_path = Path::new(arg);
    if candidate_path.exists() || arg.ends_with(".json") {
        let content = std::fs::read_to_string(candidate_path)?;
        let trimmed = content.trim_start_matches('\u{feff}').trim();
        if trimmed.starts_with('{') {
            return Ok(GflRecipe::parse_json_or_redacted_intent(
                trimmed,
                Some(cat),
            )?);
        }
        return Ok(GflRecipe::from_share_code(trimmed, Some(cat))?);
    }
    let no_bom = arg.trim_start_matches('\u{feff}').trim();
    if no_bom.starts_with('{') {
        Ok(GflRecipe::parse_json_or_redacted_intent(no_bom, Some(cat))?)
    } else {
        Ok(GflRecipe::from_share_code(no_bom, Some(cat))?)
    }
}

/// Parameters for initializing a fresh [`UserIntent`] from host defaults + optional recipe +
/// explicit CLI overrides.
pub struct InitIntentParams<'a> {
    pub recipe_arg: Option<&'a str>,
    pub allow_recipe_dotfiles: bool,
    pub distro_override: Option<&'a str>,
    pub user: &'a str,
    pub display_name: Option<&'a str>,
    pub hostname: Option<&'a str>,
    pub plain_password: &'a str,
    pub ssh_authorized_keys: Vec<String>,
    pub enable_ssh_server: bool,
    pub dev_toolchain: bool,
    pub container_runtime: Option<ContainerRuntime>,
    pub dotfiles_repo: Option<&'a str>,
    pub region: Option<RegionProfile>,
    pub locale: Option<&'a str>,
    pub timezone: Option<&'a str>,
    pub keyboard: Option<&'a str>,
    pub use_mirrors: bool,
    pub github_mirror: Option<&'a str>,
}

/// Build a validated [`UserIntent`] applying ALL explicit overrides BEFORE running `validate()`
/// once at the end (prevents premature validation failure on unusual host defaults that the user
/// explicitly overrode via `--locale` / `--timezone` / `--keyboard`).
pub fn build_initialized_intent(
    cat: &RemoteCatalog,
    params: InitIntentParams<'_>,
) -> Result<UserIntent, EngineError> {
    let host = native_host_service().detect_host_defaults();
    let password_sha512 = hash_password_sha512(params.plain_password)?;
    let clean_user = params.user.trim();
    let derived_host = format!(
        "{}-pc",
        clean_user.trim_start_matches('_').replace('_', "-")
    );
    let effective_locale = params
        .locale
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&host.posix_locale)
        .to_string();
    let effective_region = params.region.unwrap_or(host.region_profile);
    let default_distro_id = cat
        .distros
        .first()
        .map(|d| d.id.clone())
        .ok_or_else(|| EngineError::Msg("catalog contains no distributions".into()))?;
    let mut intent = UserIntent {
        schema_version: gfl_schema::SCHEMA_VERSION,
        target: TargetConfig {
            distro_id: default_distro_id,
            safety_mode: SafetyMode::InteractiveStorage,
            include_live_entry: true,
        },
        identity: IdentityConfig {
            display_name: params
                .display_name
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(clean_user)
                .to_string(),
            username: clean_user.to_string(),
            password_sha512,
            hostname: params
                .hostname
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(&derived_host)
                .to_string(),
            auto_login: true,
            ssh_authorized_keys: params.ssh_authorized_keys,
            enable_ssh_server: params.enable_ssh_server,
        },
        localization: LocalizationConfig {
            locale: effective_locale.clone(),
            timezone: host.timezone,
            keyboard_layout: host.keyboard_layout,
            keyboard_variant: host.keyboard_variant,
            region_profile: effective_region,
        },
        network: Default::default(),
        mirrors: Default::default(),
        experience: ExperienceConfig {
            windows_like_desktop: true,
            ..ExperienceConfig::for_locale(&effective_locale)
        },
        software: SoftwareSelection {
            preset_ids: vec!["everyday".to_string()],
            curated_ids: Vec::new(),
            flatpak_ids: Vec::new(),
        },
        output: Default::default(),
    };

    if let Some(raw_recipe) = params.recipe_arg {
        let parsed = parse_recipe_arg(raw_recipe, cat)?;
        parsed.apply_to_intent_with_options(&mut intent, params.allow_recipe_dotfiles);
    }
    if let Some(d) = params.distro_override {
        cat.distro(d)?;
        intent.target.distro_id = d.to_string();
    }
    if params.dev_toolchain {
        intent.experience.dev_toolchain = true;
    }
    if let Some(rp) = params.region {
        intent.localization.region_profile = rp;
    }
    if let Some(ct) = params.container_runtime {
        intent.experience.container_runtime = ct;
    }
    if let Some(df) = params
        .dotfiles_repo
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        intent.experience.dotfiles_repo = Some(df.to_string());
    }
    if let Some(loc) = params.locale.map(str::trim).filter(|s| !s.is_empty()) {
        intent.localization.locale = loc.to_string();
    }
    if let Some(tz) = params.timezone.map(str::trim).filter(|s| !s.is_empty()) {
        intent.localization.timezone = tz.to_string();
    }
    if let Some(kb) = params.keyboard.map(str::trim).filter(|s| !s.is_empty()) {
        intent.localization.keyboard_layout = kb.to_string();
    }
    intent.mirrors.use_mirrors = params.use_mirrors;
    if let Some(gm) = params
        .github_mirror
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        intent.network.github_mirror = Some(if gm.contains("{url}") {
            gm.to_string()
        } else {
            gm.trim_end_matches('/').to_string()
        });
    }

    if let Err(errs) = intent.validate() {
        return Err(EngineError::Validation(
            errs.into_iter()
                .next()
                .expect("non-empty validation errors"),
        ));
    }
    Ok(intent)
}

/// Safely join a forward-slash relative path under `root`, rejecting traversal or drive prefixes.
pub fn safe_join_rel(root: &Path, rel: &str) -> Result<PathBuf, EngineError> {
    let bad = rel.is_empty()
        || rel.starts_with('/')
        || rel.contains('\\')
        || rel.contains(':')
        || rel
            .split('/')
            .any(|c| c.is_empty() || c == "." || c == "..");
    if bad {
        return Err(EngineError::Msg(format!(
            "refusing unsafe relative output path `{rel}`"
        )));
    }
    Ok(rel
        .split('/')
        .fold(root.to_path_buf(), |acc, c| acc.join(c)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gfl_catalog::bundled_catalog;
    use gfl_schema::MirrorSelection;

    #[test]
    fn verify_offline_cache_manifest_rejects_tampered_direct_package() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("direct")).unwrap();
        let pkg_path = d.path().join("direct/vscode.rpm");
        std::fs::write(&pkg_path, b"ORIGINAL_RPM").unwrap();
        let good_sha = gfl_download::sha256_file(&pkg_path).unwrap();
        let mf = gfl_download::OfflineCacheManifest {
            schema_version: 1,
            distro_id: "fedora-kde-45".into(),
            direct_packages: vec![gfl_download::StagedDirectPackage {
                app_id: "vscode".into(),
                filename: "vscode.rpm".into(),
                sha256: good_sha,
                size_bytes: 12,
            }],
            flatpak_apps: vec![],
            ostree_refs: vec![],
            online_only_apps: vec![],
            total_bytes: 12,
        };
        std::fs::write(
            d.path().join("gfl-cache-manifest.json"),
            serde_json::to_vec(&mf).unwrap(),
        )
        .unwrap();

        assert!(crate::offline::verify_offline_cache_manifest_hashes(d.path()).is_ok());

        // Tamper 1 byte -> must fail closed!
        std::fs::write(&pkg_path, b"TAMPERED_RPM").unwrap();
        let err = crate::offline::verify_offline_cache_manifest_hashes(d.path()).unwrap_err();
        assert!(err.to_string().contains("SHA-256 mismatch"));
    }

    #[test]
    fn init_intent_applies_overrides_before_validating() {
        let cat = bundled_catalog();
        let intent = build_initialized_intent(
            &cat,
            InitIntentParams {
                recipe_arg: None,
                allow_recipe_dotfiles: false,
                distro_override: Some("fedora-kde-45"),
                user: "alex",
                display_name: Some("Alex"),
                hostname: Some("alex-box"),
                plain_password: "correct-horse-battery",
                ssh_authorized_keys: vec![],
                enable_ssh_server: true,
                dev_toolchain: true,
                container_runtime: Some(ContainerRuntime::Docker),
                dotfiles_repo: Some("https://github.com/alex/dotfiles.git"),
                region: Some(RegionProfile::Cn),
                locale: Some("zh_CN.UTF-8"),
                timezone: Some("Asia/Shanghai"),
                keyboard: Some("us"),
                use_mirrors: true,
                github_mirror: None,
            },
        )
        .unwrap();
        assert_eq!(intent.target.distro_id, "fedora-kde-45");
        assert_eq!(intent.localization.locale, "zh_CN.UTF-8");
        assert_eq!(intent.localization.timezone, "Asia/Shanghai");
        assert_eq!(
            intent.experience.container_runtime,
            ContainerRuntime::Docker
        );
        assert_eq!(intent.mirrors, MirrorSelection::default());
    }

    #[test]
    fn init_intent_decouples_region_from_locale_ime_and_cjk_fonts() {
        let cat = bundled_catalog();
        let intent = build_initialized_intent(
            &cat,
            InitIntentParams {
                recipe_arg: None,
                allow_recipe_dotfiles: false,
                distro_override: Some("bazzite-kde"),
                user: "alex",
                display_name: None,
                hostname: None,
                plain_password: "correct-horse-battery",
                ssh_authorized_keys: vec![],
                enable_ssh_server: false,
                dev_toolchain: false,
                container_runtime: None,
                dotfiles_repo: None,
                region: Some(RegionProfile::Jp),
                locale: Some("zh_CN.UTF-8"),
                timezone: Some("Asia/Shanghai"),
                keyboard: Some("us"),
                use_mirrors: true,
                github_mirror: None,
            },
        )
        .unwrap();
        assert_eq!(intent.localization.region_profile, RegionProfile::Jp);
        assert_eq!(intent.localization.locale, "zh_CN.UTF-8");
        assert_eq!(intent.experience.ime_preset, gfl_schema::ImePreset::Pinyin);
        assert!(intent.experience.cjk_font_tuning);
    }
}
