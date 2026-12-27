//! Catalog, recipe import/export, mirror speedtest, Flathub search, validation, and payload preview.

use std::path::Path;
use std::sync::atomic::Ordering;

use gfl_adapter::generate_payload_with_passphrase;
use gfl_adapter::grub::render_gpt3_grub_cfg;
use gfl_catalog::flathub::{FlathubAppCard, FlathubClient};
use gfl_engine::speedtest::{DistroSpeedtestBundle, run_distro_speedtest_bundle_with_options};
use gfl_mirror::ProbeConfig;
use gfl_schema::{
    GflRecipe, ProxyConfig, RegionProfile, RemoteCatalog, UserIntent, ValidationError,
    hash_password_yescrypt,
};
use serde::{Deserialize, Serialize};
use tauri::State;
use zeroize::Zeroize;

use crate::commands::client_for_proxy;
use crate::state::AppState;

const MAX_STARTUP_RECIPE_ARG_BYTES: usize = 24_576;
const MAX_STARTUP_RECIPE_FILE_BYTES: u64 = 65_536;

#[derive(Debug, Clone, Serialize)]
pub struct CatalogResponse {
    pub catalog: RemoteCatalog,
    pub source: String,
    pub warnings: Vec<String>,
}

pub type SpeedtestBundle = DistroSpeedtestBundle;

#[derive(Debug, Clone, Serialize)]
pub struct FieldValidationError {
    pub field: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct PayloadPreview {
    pub adapter_id: String,
    pub distro_id: String,
    pub volume_label: String,
    pub overlay_paths: Vec<String>,
    pub grub_cfg_preview: String,
    pub primary_manifest_path: String,
    pub primary_manifest_preview: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct RecipeExportResponse {
    pub recipe: GflRecipe,
    pub json: String,
    pub share_code: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct AppUpdateInfo {
    pub current_version: String,
    pub latest_version: String,
    pub release_url: String,
    pub published_at: Option<String>,
    pub prerelease: bool,
}

#[derive(Debug, Deserialize)]
struct GithubReleaseSummary {
    tag_name: String,
    html_url: String,
    draft: bool,
    prerelease: bool,
    published_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ParsedSemver {
    major: u64,
    minor: u64,
    patch: u64,
    prerelease: Vec<String>,
}

fn parse_semver(raw: &str) -> Option<ParsedSemver> {
    let trimmed = raw.trim().strip_prefix('v').unwrap_or(raw.trim());
    let without_build = trimmed.split('+').next()?;
    let (core, pre) = match without_build.split_once('-') {
        Some((c, p)) if !p.is_empty() => (c, Some(p)),
        Some(_) => return None,
        None => (without_build, None),
    };
    let mut nums = core.split('.');
    let major = nums.next()?.parse::<u64>().ok()?;
    let minor = nums.next()?.parse::<u64>().ok()?;
    let patch = nums.next()?.parse::<u64>().ok()?;
    if nums.next().is_some() {
        return None;
    }
    let prerelease = pre
        .map(|p| p.split('.').map(String::from).collect())
        .unwrap_or_default();
    Some(ParsedSemver {
        major,
        minor,
        patch,
        prerelease,
    })
}

fn compare_semver(a: &ParsedSemver, b: &ParsedSemver) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    match (a.major, a.minor, a.patch).cmp(&(b.major, b.minor, b.patch)) {
        Ordering::Equal => {}
        non_eq => return non_eq,
    }
    match (a.prerelease.is_empty(), b.prerelease.is_empty()) {
        (true, true) => Ordering::Equal,
        (true, false) => Ordering::Greater,
        (false, true) => Ordering::Less,
        (false, false) => {
            for (la, lb) in a.prerelease.iter().zip(b.prerelease.iter()) {
                let ord = match (la.parse::<u64>(), lb.parse::<u64>()) {
                    (Ok(na), Ok(nb)) => na.cmp(&nb),
                    (Ok(_), Err(_)) => Ordering::Less,
                    (Err(_), Ok(_)) => Ordering::Greater,
                    (Err(_), Err(_)) => la.cmp(lb),
                };
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            a.prerelease.len().cmp(&b.prerelease.len())
        }
    }
}

pub const OFFICIAL_RELEASES_URL_PREFIX: &str =
    "https://github.com/BeingNoAbility/GoForLinux/releases/";

/// Validate that a release URL points strictly to the official GoForLinux GitHub Releases path.
pub fn validate_official_release_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if !trimmed.starts_with(OFFICIAL_RELEASES_URL_PREFIX) {
        return Err("Only official GoForLinux GitHub release URLs are permitted.".into());
    }
    let lower = trimmed.to_ascii_lowercase();
    if trimmed.len() > 256
        || trimmed.contains("..")
        || trimmed.contains('\\')
        || lower.contains("%2e")
        || lower.contains("%2f")
        || lower.contains("%5c")
        || trimmed.bytes().any(|b| {
            b <= 0x20
                || b >= 0x7f
                || matches!(
                    b,
                    b'"' | b'\''
                        | b'<'
                        | b'>'
                        | b'`'
                        | b'\0'
                        | b'?'
                        | b'#'
                        | b'&'
                        | b'|'
                        | b';'
                        | b'$'
                        | b'('
                        | b')'
                )
        })
    {
        return Err("Official release URL contains prohibited characters.".into());
    }
    let parsed =
        reqwest::Url::parse(trimmed).map_err(|_| "Malformed official release URL.".to_string())?;
    let suffix = parsed
        .path()
        .strip_prefix("/BeingNoAbility/GoForLinux/releases/")
        .unwrap_or("");
    if parsed.scheme() != "https"
        || parsed.host_str() != Some("github.com")
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.port().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
        || suffix.is_empty()
    {
        return Err("Only official GoForLinux GitHub release URLs are permitted.".into());
    }
    Ok(parsed.as_str().to_string())
}

fn select_newer_release(
    current_version: &str,
    releases: &[GithubReleaseSummary],
) -> Option<AppUpdateInfo> {
    let cur = parse_semver(current_version)?;
    let include_prereleases = !cur.prerelease.is_empty();
    let mut best: Option<(ParsedSemver, &GithubReleaseSummary, String)> = None;

    for rel in releases {
        if rel.draft || (!include_prereleases && rel.prerelease) {
            continue;
        }
        let Ok(validated_url) = validate_official_release_url(&rel.html_url) else {
            continue;
        };
        let Some(ver) = parse_semver(&rel.tag_name) else {
            continue;
        };
        if !include_prereleases && !ver.prerelease.is_empty() {
            continue;
        }
        if compare_semver(&ver, &cur) != std::cmp::Ordering::Greater {
            continue;
        }
        let is_better = best
            .as_ref()
            .is_none_or(|(b_ver, _, _)| compare_semver(&ver, b_ver) == std::cmp::Ordering::Greater);
        if is_better {
            best = Some((ver, rel, validated_url));
        }
    }

    best.map(|(_, rel, release_url)| AppUpdateInfo {
        current_version: current_version.to_string(),
        latest_version: rel
            .tag_name
            .trim()
            .strip_prefix('v')
            .unwrap_or(rel.tag_name.trim())
            .to_string(),
        release_url,
        published_at: rel.published_at.clone(),
        prerelease: rel.prerelease,
    })
}

const APP_RELEASES_API_URL: &str =
    "https://api.github.com/repos/BeingNoAbility/GoForLinux/releases?per_page=10";

/// Silent, non-blocking check for newer official GoForLinux releases.
///
/// Uses a strict 4-second timeout and honors any configured manual proxy.
/// Offline hosts, DNS errors, timeouts, rate limits, or malformed responses ALWAYS return
/// `Ok(None)` silently so the UI never displays intrusive update error popups.
#[tauri::command]
pub async fn check_app_update(
    proxy: Option<ProxyConfig>,
    state: State<'_, AppState>,
) -> Result<Option<AppUpdateInfo>, String> {
    let current = env!("CARGO_PKG_VERSION");
    let client = match proxy {
        Some(ref p) => match client_for_proxy(&state.client, p) {
            Ok(c) => c,
            Err(e) => {
                tracing::debug!(error = %e, "Skipping silent app update check (proxy error)");
                return Ok(None);
            }
        },
        None => state.client.clone(),
    };

    let req = client
        .get(APP_RELEASES_API_URL)
        .header(reqwest::header::ACCEPT, "application/vnd.github+json")
        .header(reqwest::header::USER_AGENT, format!("GoForLinux/{current}"))
        .timeout(std::time::Duration::from_secs(4));

    let mut resp = match req.send().await {
        Ok(r) if r.status().is_success() => r,
        Ok(r) => {
            tracing::debug!(status = %r.status(), "Silent app update check got non-200 status");
            return Ok(None);
        }
        Err(e) => {
            tracing::debug!(error = %e, "Silent app update check failed (offline/timeout)");
            return Ok(None);
        }
    };

    const MAX_RELEASES_API_BYTES: usize = 256 * 1024;
    if resp
        .content_length()
        .is_some_and(|n| n > MAX_RELEASES_API_BYTES as u64)
    {
        tracing::debug!("Silent app update check skipped: response exceeds 256 KiB cap");
        return Ok(None);
    }
    let mut body = Vec::new();
    while let Ok(Some(chunk)) = resp.chunk().await {
        if body.len().saturating_add(chunk.len()) > MAX_RELEASES_API_BYTES {
            tracing::debug!("Silent app update check aborted: body exceeded 256 KiB cap");
            return Ok(None);
        }
        body.extend_from_slice(&chunk);
    }
    let releases = match serde_json::from_slice::<Vec<GithubReleaseSummary>>(&body) {
        Ok(list) => list,
        Err(e) => {
            tracing::debug!(error = %e, "Silent app update check failed to parse releases JSON");
            return Ok(None);
        }
    };

    Ok(select_newer_release(current, &releases))
}

fn parse_deep_link_uri_only(arg: &str, catalog: &RemoteCatalog) -> Option<GflRecipe> {
    let trimmed = arg.trim().trim_matches('"');
    if trimmed.is_empty() || trimmed.len() > MAX_STARTUP_RECIPE_ARG_BYTES {
        return None;
    }
    if trimmed.starts_with("goforlinux://") {
        return GflRecipe::from_share_code(trimmed, Some(catalog)).ok();
    }
    None
}

fn parse_single_startup_recipe_arg(arg: &str, catalog: &RemoteCatalog) -> Option<GflRecipe> {
    let trimmed = arg.trim().trim_matches('"');
    if trimmed.is_empty() || trimmed.len() > MAX_STARTUP_RECIPE_ARG_BYTES {
        return None;
    }
    if trimmed.starts_with("goforlinux://")
        || trimmed.starts_with("#r=")
        || trimmed.starts_with("r=")
        || trimmed.contains("#r=")
        || trimmed.contains("?r=")
    {
        return GflRecipe::from_share_code(trimmed, Some(catalog)).ok();
    }
    if (trimmed.ends_with(".gfl.json") || trimmed.ends_with(".json"))
        && !trimmed.starts_with(r"\\")
        && !trimmed.starts_with("//")
    {
        let p = Path::new(trimmed);
        let meta = std::fs::symlink_metadata(p).ok()?;
        if meta.file_type().is_symlink()
            || !meta.is_file()
            || meta.len() == 0
            || meta.len() > MAX_STARTUP_RECIPE_FILE_BYTES
        {
            return None;
        }
        let raw = std::fs::read_to_string(p).ok()?;
        return GflRecipe::parse_json_or_redacted_intent(
            raw.trim_start_matches('\u{feff}').trim(),
            Some(catalog),
        )
        .ok();
    }
    None
}

pub fn extract_startup_recipe_from_args<I, S>(args: I, catalog: &RemoteCatalog) -> Option<GflRecipe>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut iter = args.into_iter();
    while let Some(item) = iter.next() {
        let s = item.as_ref();
        if s == "--open-url" {
            // Strictly accept only `goforlinux://` deep-link URIs under `--open-url` (never local
            // or UNC `.json` filesystem paths) and stop scanning trailing untrusted arguments.
            return iter
                .next()
                .and_then(|url_arg| parse_deep_link_uri_only(url_arg.as_ref(), catalog));
        }
        if s.starts_with('-') {
            continue;
        }
        if let Some(recipe) = parse_single_startup_recipe_arg(s, catalog) {
            return Some(recipe);
        }
    }
    None
}

#[tauri::command]
pub async fn get_startup_recipe(state: State<'_, AppState>) -> Result<Option<GflRecipe>, String> {
    if let Some(pending) = state.pending_deep_link_recipe.lock().await.take() {
        return Ok(Some(pending));
    }
    if state.startup_recipe_consumed.load(Ordering::SeqCst) {
        return Ok(None);
    }
    let catalog = state.catalog.read().await.catalog.clone();
    let args: Vec<String> = std::env::args().skip(1).collect();
    Ok(extract_startup_recipe_from_args(args, &catalog))
}

#[tauri::command]
pub async fn ack_startup_recipe(state: State<'_, AppState>) -> Result<(), String> {
    state.startup_recipe_consumed.store(true, Ordering::SeqCst);
    *state.pending_deep_link_recipe.lock().await = None;
    Ok(())
}

#[tauri::command]
pub async fn get_catalog(state: State<'_, AppState>) -> Result<CatalogResponse, String> {
    let snap = state.refresh_catalog().await;
    Ok(CatalogResponse {
        catalog: snap.catalog,
        source: snap.source.to_string(),
        warnings: snap.warnings,
    })
}

#[tauri::command]
pub async fn export_recipe(
    intent: UserIntent,
    name: Option<String>,
    description: Option<String>,
    state: State<'_, AppState>,
) -> Result<RecipeExportResponse, String> {
    let cat = state.catalog.read().await.catalog.clone();
    let clean_name = name.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let clean_desc = description
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let recipe = GflRecipe::from_intent(&intent, clean_name, clean_desc);
    recipe.validate(Some(&cat)).map_err(|e| e.to_string())?;
    let json = serde_json::to_string_pretty(&recipe).map_err(|e| e.to_string())?;
    let share_code = format!("#r={}", recipe.to_share_code().map_err(|e| e.to_string())?);
    Ok(RecipeExportResponse {
        recipe,
        json,
        share_code,
    })
}

fn write_redacted_recipe_file(
    dest_path: &str,
    intent: &UserIntent,
    name: Option<String>,
    description: Option<String>,
    cat: &RemoteCatalog,
) -> Result<u64, String> {
    use std::io::Write;

    let trimmed = dest_path.trim();
    if trimmed.is_empty() {
        return Err("Please choose a destination path for the recipe file.".to_string());
    }
    let dest = std::path::PathBuf::from(trimmed);
    let is_json = dest
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("json"));
    if !is_json {
        return Err("Recipe files must use a `.json` or `.gfl.json` extension.".to_string());
    }
    if let Ok(meta) = std::fs::symlink_metadata(&dest)
        && (meta.file_type().is_symlink() || meta.is_dir())
    {
        return Err("Refusing to write recipe to a symbolic link or directory.".to_string());
    }

    let clean_name = name.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let clean_desc = description
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let recipe = GflRecipe::from_intent(intent, clean_name, clean_desc);
    recipe.validate(Some(cat)).map_err(|e| e.to_string())?;
    let json = serde_json::to_string_pretty(&recipe).map_err(|e| e.to_string())?;
    let payload = format!("{json}\n");

    if let Some(parent) = dest.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create directory `{}`: {e}", parent.display()))?;
    }

    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
        opts.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let mut file = opts
        .open(&dest)
        .map_err(|e| format!("Failed to open `{}` for writing: {e}", dest.display()))?;
    let fmeta = file.metadata().map_err(|e| e.to_string())?;
    if !fmeta.file_type().is_file() {
        return Err("Refusing to write recipe to a non-regular file.".to_string());
    }
    file.write_all(payload.as_bytes())
        .map_err(|e| format!("Failed to write recipe file `{}`: {e}", dest.display()))?;
    file.sync_all().ok();
    Ok(payload.len() as u64)
}

#[tauri::command]
pub async fn save_recipe_file(
    dest_path: String,
    intent: UserIntent,
    name: Option<String>,
    description: Option<String>,
    state: State<'_, AppState>,
) -> Result<u64, String> {
    let cat = state.catalog.read().await.catalog.clone();
    tokio::task::spawn_blocking(move || {
        write_redacted_recipe_file(&dest_path, &intent, name, description, &cat)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn import_recipe(input: String, state: State<'_, AppState>) -> Result<GflRecipe, String> {
    let cat = state.catalog.read().await.catalog.clone();
    let trimmed = input.trim_start_matches('\u{feff}').trim();
    if trimmed.starts_with('{') {
        GflRecipe::parse_json_or_redacted_intent(trimmed, Some(&cat)).map_err(|e| e.to_string())
    } else {
        GflRecipe::from_share_code(trimmed, Some(&cat)).map_err(|e| e.to_string())
    }
}

#[tauri::command]
pub async fn run_speedtest(
    distro_id: String,
    region: RegionProfile,
    timezone: String,
    use_mirrors: Option<bool>,
    proxy: Option<ProxyConfig>,
    state: State<'_, AppState>,
) -> Result<SpeedtestBundle, String> {
    let client = match proxy {
        Some(ref p) => client_for_proxy(&state.client, p)?,
        None => state.client.clone(),
    };
    let cat = state.catalog.read().await.catalog.clone();
    run_distro_speedtest_bundle_with_options(
        &client,
        &cat,
        &distro_id,
        region,
        &timezone,
        use_mirrors.unwrap_or(true),
        &ProbeConfig::default(),
    )
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn flathub_search(
    query: String,
    limit: usize,
    proxy: Option<ProxyConfig>,
    state: State<'_, AppState>,
) -> Result<Vec<FlathubAppCard>, String> {
    let client = match proxy {
        Some(ref p) => client_for_proxy(&state.client, p)?,
        None => state.client.clone(),
    };
    let fh = FlathubClient::new(client);
    if query.trim().is_empty() {
        fh.popular(limit).await.map_err(|e| e.to_string())
    } else {
        fh.search(query.trim(), limit)
            .await
            .map_err(|e| e.to_string())
    }
}

#[tauri::command]
pub fn hash_password(mut plain: String) -> Result<String, String> {
    let res = hash_password_yescrypt(&plain).map_err(|e| e.to_string());
    plain.zeroize();
    res
}

#[tauri::command]
pub fn validate_intent(intent: UserIntent) -> Result<(), Vec<FieldValidationError>> {
    intent.validate().map_err(|errs| {
        errs.into_iter()
            .map(|e| match e {
                ValidationError::Field { field, reason } => FieldValidationError {
                    field: field.to_string(),
                    reason,
                },
                other => FieldValidationError {
                    field: "intent".to_string(),
                    reason: other.to_string(),
                },
            })
            .collect()
    })
}

#[tauri::command]
pub async fn preview_payload(
    intent: UserIntent,
    state: State<'_, AppState>,
) -> Result<PayloadPreview, String> {
    let cat = state.catalog.read().await.catalog.clone();
    // Use an ephemeral placeholder passphrase strictly for read-only payload preview so
    // previewing an intent with Wi-Fi or target proxy accurately renders `secrets.age` &
    // `pam-auth-update` without transmitting the user's real login password over preview IPC.
    let payload = generate_payload_with_passphrase(&intent, &cat, Some("gfl-preview-ephemeral"))
        .map_err(|e| e.to_string())?;
    let grub_cfg_preview = render_gpt3_grub_cfg(&payload.boot_menu);
    let primary = payload
        .overlay_files
        .iter()
        .find(|f| f.path == "user-data")
        .or_else(|| payload.overlay_files.first())
        .and_then(|f| f.as_str().map(|txt| (f.path.clone(), txt.to_string())))
        .unwrap_or_default();
    Ok(PayloadPreview {
        adapter_id: payload.adapter_id,
        distro_id: payload.distro_id,
        volume_label: payload.volume_label,
        overlay_paths: payload
            .overlay_files
            .iter()
            .map(|f| f.path.clone())
            .collect(),
        grub_cfg_preview,
        primary_manifest_path: primary.0,
        primary_manifest_preview: primary.1,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use gfl_catalog::bundled_catalog;
    use gfl_schema::{
        ExperienceConfig, IdentityConfig, IsoSource, IsoSourceKind, LocalizationConfig,
        OutputConfig, OutputMode, SafetyMode, SoftwareSelection, TargetConfig,
    };

    #[test]
    fn preview_payload_generates_cidata_user_data_and_gpt3_grub_cfg() {
        let cat = bundled_catalog();
        let spec = cat.distro("ubuntu-26.04-lts-desktop").unwrap();
        let intent = UserIntent {
            schema_version: 1,
            target: TargetConfig {
                distro_id: spec.id.clone(),
                safety_mode: SafetyMode::InteractiveStorage,
                include_live_entry: true,
                target_disk_serial: None,
            },
            identity: IdentityConfig {
                display_name: "Alex".into(),
                username: "alex".into(),
                password_sha512: hash_password_yescrypt("secret123").unwrap(),
                hostname: "alex-pc".into(),
                auto_login: false,
                ssh_authorized_keys: Vec::new(),
                enable_ssh_server: false,
                git_name: None,
                git_email: None,
            },
            localization: LocalizationConfig {
                locale: "en_US.UTF-8".into(),
                timezone: "UTC".into(),
                keyboard_layout: "us".into(),
                keyboard_variant: None,
                region_profile: RegionProfile::Global,
            },
            network: Default::default(),
            mirrors: Default::default(),
            experience: ExperienceConfig::default(),
            software: SoftwareSelection::default(),
            output: OutputConfig {
                mode: OutputMode::UsbUefi,
                iso_source: IsoSource {
                    kind: IsoSourceKind::Download,
                    local_path: None,
                },
                target_disk_id: Some("PhysicalDrive2".into()),
                bundle_offline_packages: false,
                ..Default::default()
            },
        };
        let payload =
            generate_payload_with_passphrase(&intent, &cat, Some("gfl-preview-ephemeral")).unwrap();
        let grub_cfg = render_gpt3_grub_cfg(&payload.boot_menu);
        assert_eq!(payload.volume_label, "CIDATA");
        assert!(payload.overlay_files.iter().any(|f| f.path == "user-data"));
        assert!(grub_cfg.contains("search --no-floppy --set=isoroot --file /.disk/info"));
    }

    #[test]
    fn extract_startup_recipe_accepts_deep_link_open_url_flag_and_ignores_bogus_args() {
        let cat = bundled_catalog();
        let recipe = GflRecipe {
            schema_version: 1,
            name: Some("Pages Deep Link".into()),
            description: None,
            distro_id: "ubuntu-26.04-lts-desktop".into(),
            include_live_entry: true,
            region_profile: RegionProfile::Global,
            experience: ExperienceConfig::for_locale("en_US.UTF-8"),
            software: SoftwareSelection {
                preset_ids: vec!["everyday".into()],
                curated_ids: Vec::new(),
                flatpak_ids: Vec::new(),
            },
        };
        let deep = recipe.to_deep_link().unwrap();
        let matched =
            extract_startup_recipe_from_args(["--some-flag", "--open-url", &deep], &cat).unwrap();
        assert_eq!(matched, recipe);
        assert!(
            extract_startup_recipe_from_args(
                ["--open-url", "goforlinux://recipe?r=not_valid_b64!!"],
                &cat
            )
            .is_none()
        );
    }

    #[test]
    fn select_newer_release_handles_semver_prereleases_and_stable_channel() {
        let releases = vec![
            GithubReleaseSummary {
                tag_name: "v1.0.1-rc.1".into(),
                html_url: "https://github.com/BeingNoAbility/GoForLinux/releases/tag/v1.0.1-rc.1"
                    .into(),
                draft: false,
                prerelease: true,
                published_at: Some("2026-12-20T00:00:00Z".into()),
            },
            GithubReleaseSummary {
                tag_name: "v1.0.0".into(),
                html_url: "https://github.com/BeingNoAbility/GoForLinux/releases/tag/v1.0.0".into(),
                draft: false,
                prerelease: false,
                published_at: Some("2026-12-19T00:00:00Z".into()),
            },
            GithubReleaseSummary {
                tag_name: "v1.0.0-rc.2".into(),
                html_url: "https://github.com/BeingNoAbility/GoForLinux/releases/tag/v1.0.0-rc.2"
                    .into(),
                draft: false,
                prerelease: true,
                published_at: Some("2026-12-18T12:00:00Z".into()),
            },
            GithubReleaseSummary {
                tag_name: "togo-images-latest".into(),
                html_url:
                    "https://github.com/BeingNoAbility/GoForLinux/releases/tag/togo-images-latest"
                        .into(),
                draft: false,
                prerelease: false,
                published_at: None,
            },
        ];

        // Running 1.0.0-rc.1 sees newer prerelease or stable -> picks highest valid tag (1.0.1-rc.1)
        let rc_up = select_newer_release("1.0.0-rc.1", &releases).unwrap();
        assert_eq!(rc_up.latest_version, "1.0.1-rc.1");

        // Running 1.0.0 stable ignores v1.0.1-rc.1 prerelease and returns None
        assert!(select_newer_release("1.0.0", &releases).is_none());

        // Running 0.5.0-rc.3 sees newer release
        let older_up = select_newer_release("0.5.0-rc.3", &releases).unwrap();
        assert_eq!(older_up.latest_version, "1.0.1-rc.1");

        // Running 0.9.0 stable ignores prereleases and picks 1.0.0 stable
        let stable_up = select_newer_release("0.9.0", &releases).unwrap();
        assert_eq!(stable_up.latest_version, "1.0.0");
        assert!(!stable_up.prerelease);
    }

    #[test]
    fn select_newer_release_rejects_untrusted_release_urls() {
        let untrusted = vec![
            GithubReleaseSummary {
                tag_name: "v9.9.9".into(),
                html_url: "https://evil.example/BeingNoAbility/GoForLinux/releases/tag/v9.9.9"
                    .into(),
                draft: false,
                prerelease: false,
                published_at: None,
            },
            GithubReleaseSummary {
                tag_name: "v9.9.8".into(),
                html_url: "javascript:alert(1)".into(),
                draft: false,
                prerelease: false,
                published_at: None,
            },
            GithubReleaseSummary {
                tag_name: "v9.9.7".into(),
                html_url: "https://github.com/Attacker/GoForLinux/releases/tag/v9.9.7".into(),
                draft: false,
                prerelease: false,
                published_at: None,
            },
            GithubReleaseSummary {
                tag_name: "v9.9.6".into(),
                html_url: "https://github.com/BeingNoAbility/GoForLinux/releases/../../evil/repo"
                    .into(),
                draft: false,
                prerelease: false,
                published_at: None,
            },
            GithubReleaseSummary {
                tag_name: "v9.9.5".into(),
                html_url: "http://github.com/BeingNoAbility/GoForLinux/releases/tag/v9.9.5".into(),
                draft: false,
                prerelease: false,
                published_at: None,
            },
            GithubReleaseSummary {
                tag_name: "v9.9.4".into(),
                html_url:
                    "https://github.com/BeingNoAbility/GoForLinux/releases/tag/v9.9.4\" --evil"
                        .into(),
                draft: false,
                prerelease: false,
                published_at: None,
            },
            GithubReleaseSummary {
                tag_name: "v9.9.3".into(),
                html_url:
                    "https://github.com/BeingNoAbility/GoForLinux/releases/%2e%2e/%2e%2e/Attacker/Evil"
                        .into(),
                draft: false,
                prerelease: false,
                published_at: None,
            },
            GithubReleaseSummary {
                tag_name: "v9.9.2".into(),
                html_url:
                    "https://github.com/BeingNoAbility/GoForLinux/releases/%2E%2E/evil"
                        .into(),
                draft: false,
                prerelease: false,
                published_at: None,
            },
            GithubReleaseSummary {
                tag_name: "v9.9.1".into(),
                html_url: "https://github.com/BeingNoAbility/GoForLinux/releases/tag/v9.9.1?x=1"
                    .into(),
                draft: false,
                prerelease: false,
                published_at: None,
            },
            GithubReleaseSummary {
                tag_name: "v9.9.0".into(),
                html_url: "https://github.com/BeingNoAbility/GoForLinux/releases/".into(),
                draft: false,
                prerelease: false,
                published_at: None,
            },
        ];
        assert!(select_newer_release("1.0.0", &untrusted).is_none());

        // When a legitimate release coexists with spoofed higher tags, only the trusted URL wins.
        let mut mixed = untrusted;
        mixed.push(GithubReleaseSummary {
            tag_name: "v1.1.0".into(),
            html_url: "https://github.com/BeingNoAbility/GoForLinux/releases/tag/v1.1.0".into(),
            draft: false,
            prerelease: false,
            published_at: Some("2026-12-25T00:00:00Z".into()),
        });
        let picked = select_newer_release("1.0.0", &mixed).unwrap();
        assert_eq!(picked.latest_version, "1.1.0");
        assert_eq!(
            picked.release_url,
            "https://github.com/BeingNoAbility/GoForLinux/releases/tag/v1.1.0"
        );
    }

    #[test]
    fn write_redacted_recipe_file_enforces_extension_no_symlinks_and_zero_secrets() {
        let dir = tempfile::tempdir().unwrap();
        let cat = bundled_catalog();
        let intent = UserIntent {
            schema_version: 1,
            target: TargetConfig {
                distro_id: cat.distros[0].id.clone(),
                safety_mode: SafetyMode::InteractiveStorage,
                include_live_entry: true,
                target_disk_serial: None,
            },
            identity: IdentityConfig {
                display_name: "Alex".into(),
                username: "alex".into(),
                password_sha512: "$y$j9T$secret$hash".into(),
                hostname: "alex-pc".into(),
                auto_login: false,
                ssh_authorized_keys: Vec::new(),
                enable_ssh_server: false,
                git_name: Some("Alex Local".into()),
                git_email: Some("private@local.test".into()),
            },
            localization: LocalizationConfig {
                locale: "en_US.UTF-8".into(),
                timezone: "UTC".into(),
                keyboard_layout: "us".into(),
                keyboard_variant: None,
                region_profile: RegionProfile::Global,
            },
            network: gfl_schema::NetworkConfig {
                wifi: Some(gfl_schema::WifiConfig {
                    ssid: "SecretNet".into(),
                    psk: Some("UltraSecretPsk!".into()),
                    security: Some(gfl_schema::WifiSecurity::WpaPsk),
                    hidden: false,
                    inherited_from_windows: false,
                }),
                ..Default::default()
            },
            mirrors: Default::default(),
            experience: ExperienceConfig::default(),
            software: SoftwareSelection::default(),
            output: OutputConfig {
                mode: OutputMode::UsbUefi,
                iso_source: IsoSource {
                    kind: IsoSourceKind::Download,
                    local_path: None,
                },
                target_disk_id: Some("PhysicalDrive2".into()),
                bundle_offline_packages: false,
                ..Default::default()
            },
        };

        // Rejects non-.json extension
        let bad_ext = dir.path().join("recipe.txt");
        assert!(
            write_redacted_recipe_file(bad_ext.to_str().unwrap(), &intent, None, None, &cat)
                .is_err()
        );

        // Writes valid redacted .gfl.json with zero secrets
        let good = dir.path().join("my-setup.gfl.json");
        let written =
            write_redacted_recipe_file(good.to_str().unwrap(), &intent, None, None, &cat).unwrap();
        assert!(written > 20);
        let raw = std::fs::read_to_string(&good).unwrap();
        assert!(!raw.contains("UltraSecretPsk"));
        assert!(!raw.contains("private@local.test"));
        assert!(!raw.contains("$y$j9T$secret"));
        let parsed = GflRecipe::parse_json_or_redacted_intent(&raw, Some(&cat)).unwrap();
        assert_eq!(parsed.distro_id, cat.distros[0].id);

        // Rejects symlink destination
        let link = dir.path().join("link.gfl.json");
        #[cfg(unix)]
        let linked = std::os::unix::fs::symlink(&good, &link).is_ok();
        #[cfg(windows)]
        let linked = std::os::windows::fs::symlink_file(&good, &link).is_ok();
        if linked {
            assert!(
                write_redacted_recipe_file(link.to_str().unwrap(), &intent, None, None, &cat)
                    .is_err()
            );
        }
    }
}
