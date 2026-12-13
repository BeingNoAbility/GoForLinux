//! Catalog, recipe import/export, mirror speedtest, Flathub search, validation, and payload preview.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::Ordering;

use gfl_adapter::grub::render_grub_cfg;
use gfl_adapter::{generate_payload, generate_togo_seed_files};
use gfl_catalog::flathub::{FlathubAppCard, FlathubClient};
use gfl_mirror::{ProbeConfig, rank_pool};
use gfl_schema::{
    DistroSpec, GflRecipe, MirrorSpeedReport, OutputMode, ProxyConfig, RegionProfile,
    RemoteCatalog, UserIntent, ValidationError, hash_password_sha512, region_tags,
};
use gfl_usb::{TOGO_ROOT_LABEL, TOGO_SEED_LABEL};
use serde::Serialize;
use tauri::State;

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

#[derive(Debug, Clone, Serialize)]
pub struct SpeedtestBundle {
    pub distro_id: String,
    pub iso: MirrorSpeedReport,
    pub pkg: MirrorSpeedReport,
    pub flathub: MirrorSpeedReport,
    pub rpmfusion: Option<MirrorSpeedReport>,
}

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
    if trimmed.ends_with(".gfl.json") || trimmed.ends_with(".json") {
        let p = Path::new(trimmed);
        let meta = std::fs::metadata(p).ok()?;
        if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_STARTUP_RECIPE_FILE_BYTES {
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
            if let Some(url_arg) = iter.next()
                && let Some(recipe) = parse_single_startup_recipe_arg(url_arg.as_ref(), catalog)
            {
                return Some(recipe);
            }
            continue;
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
pub fn ack_startup_recipe(state: State<'_, AppState>) {
    state.startup_recipe_consumed.store(true, Ordering::SeqCst);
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
    proxy: Option<ProxyConfig>,
    state: State<'_, AppState>,
) -> Result<SpeedtestBundle, String> {
    let client = match proxy {
        Some(ref p) => client_for_proxy(&state.client, p)?,
        None => state.client.clone(),
    };
    let cat = state.catalog.read().await.catalog.clone();
    let spec = cat.distro(&distro_id).map_err(|e| e.to_string())?;
    let tags = region_tags(region, &timezone);
    let cfg = ProbeConfig::default();

    let iso_pool = cat.pool(spec, &spec.pools.iso).map_err(|e| e.to_string())?;
    let pkg_pool = cat.pool(spec, &spec.pools.pkg).map_err(|e| e.to_string())?;
    let fh_pool = cat
        .pool(spec, &spec.pools.flathub)
        .map_err(|e| e.to_string())?;
    let rf_pool = match spec.pools.rpmfusion.as_deref() {
        Some(rf_id) => Some((rf_id, cat.pool(spec, rf_id).map_err(|e| e.to_string())?)),
        None => None,
    };

    let iso_fut = rank_pool(
        &client,
        &spec.pools.iso,
        iso_pool,
        Some(spec.iso.relative_path.as_str()),
        &tags,
        &cfg,
    );
    let pkg_fut = rank_pool(&client, &spec.pools.pkg, pkg_pool, None, &tags, &cfg);
    let fh_fut = rank_pool(&client, &spec.pools.flathub, fh_pool, None, &tags, &cfg);
    let rf_fut = async {
        match rf_pool {
            Some((rf_id, pool)) => Some(rank_pool(&client, rf_id, pool, None, &tags, &cfg).await),
            None => None,
        }
    };

    let (iso, pkg, flathub, rpmfusion) = tokio::join!(iso_fut, pkg_fut, fh_fut, rf_fut);
    Ok(SpeedtestBundle {
        distro_id,
        iso,
        pkg,
        flathub,
        rpmfusion,
    })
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
pub fn hash_password(plain: String) -> Result<String, String> {
    hash_password_sha512(&plain).map_err(|e| e.to_string())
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

pub fn render_togo_preview(
    intent: &UserIntent,
    spec: &DistroSpec,
    cat: &RemoteCatalog,
) -> Result<PayloadPreview, String> {
    let seed_files =
        generate_togo_seed_files(intent, spec, cat, &BTreeMap::new()).map_err(|e| e.to_string())?;
    let primary = seed_files
        .iter()
        .find(|f| f.path == "plan-meta.json" || f.path.ends_with("/plan-meta.json"))
        .and_then(|f| f.as_str().map(|txt| (f.path.clone(), txt.to_string())))
        .or_else(|| {
            seed_files
                .iter()
                .find_map(|f| f.as_str().map(|txt| (f.path.clone(), txt.to_string())))
        })
        .unwrap_or_default();
    let img_note = spec
        .togo
        .as_ref()
        .map(|tg| format!("{} ({})", tg.filename, tg.root_fs))
        .unwrap_or_else(|| "Custom local .raw.zst portable image".to_string());
    let boot_preview = format!(
        "# GoForLinux — Linux To Go Portable SSD Workstation ({})\n\
         # System Image : {}\n\
         # Partition 1  : ESP (FAT32) -> /EFI/BOOT/BOOTX64.EFI (UEFI removable boot path)\n\
         # Partition 2  : {} -> Expanded across full USB SSD capacity + Backup GPT relocated to end of disk\n\
         # Partition 3  : {} (32 MiB FAT32) -> First-boot plan-meta.json + gfl-agent seed imported by gfl-togo-early.service\n\
         # Partition 4  : GFLCACHE (optional FAT32) -> Offline Flatpak & package repository\n",
        spec.name, img_note, TOGO_ROOT_LABEL, TOGO_SEED_LABEL
    );
    Ok(PayloadPreview {
        adapter_id: format!("linux-togo ({})", spec.adapter),
        distro_id: spec.id.clone(),
        volume_label: TOGO_SEED_LABEL.to_string(),
        overlay_paths: seed_files.iter().map(|f| f.path.clone()).collect(),
        grub_cfg_preview: boot_preview,
        primary_manifest_path: primary.0,
        primary_manifest_preview: primary.1,
    })
}

#[tauri::command]
pub async fn preview_payload(
    intent: UserIntent,
    state: State<'_, AppState>,
) -> Result<PayloadPreview, String> {
    let cat = state.catalog.read().await.catalog.clone();
    if intent.output.mode == OutputMode::LinuxToGo {
        let spec = cat
            .distro(&intent.target.distro_id)
            .map_err(|e| e.to_string())?;
        return render_togo_preview(&intent, spec, &cat);
    }
    let payload = generate_payload(&intent, &cat).map_err(|e| e.to_string())?;
    let grub_cfg_preview = render_grub_cfg(&payload.boot_menu, None, None);
    let primary = payload
        .overlay_files
        .iter()
        .find_map(|f| f.as_str().map(|txt| (f.path.clone(), txt.to_string())))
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
        OutputConfig, SafetyMode, SoftwareSelection, TargetConfig,
    };

    #[test]
    fn render_togo_preview_generates_plan_meta_and_gfl_agent_seed_files() {
        let cat = bundled_catalog();
        let spec = cat.distro("ubuntu-26.04-lts-desktop").unwrap();
        let intent = UserIntent {
            schema_version: 1,
            target: TargetConfig {
                distro_id: spec.id.clone(),
                safety_mode: SafetyMode::InteractiveStorage,
                include_live_entry: true,
            },
            identity: IdentityConfig {
                display_name: "Alex".into(),
                username: "alex".into(),
                password_sha512: hash_password_sha512("secret123").unwrap(),
                hostname: "alex-togo".into(),
                auto_login: true,
                ssh_authorized_keys: Vec::new(),
                enable_ssh_server: false,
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
                mode: OutputMode::LinuxToGo,
                iso_source: IsoSource {
                    kind: IsoSourceKind::Download,
                    local_path: None,
                },
                target_disk_id: Some("PhysicalDrive2".into()),
                bundle_offline_packages: false,
            },
        };
        let preview = render_togo_preview(&intent, spec, &cat).unwrap();
        assert_eq!(preview.volume_label, "GFLSEED");
        assert_eq!(preview.primary_manifest_path, "gfl/togo/plan-meta.json");
        assert!(
            preview
                .overlay_paths
                .contains(&"gfl/togo/plan-meta.json".to_string())
        );
        assert!(
            preview
                .overlay_paths
                .contains(&"gfl/togo/gfl-agent".to_string())
        );
        assert!(preview.grub_cfg_preview.contains("BOOTX64.EFI"));
        assert!(
            preview
                .primary_manifest_preview
                .contains("\"is_togo\": true")
        );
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
            experience: ExperienceConfig::for_region(RegionProfile::Global),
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
}
