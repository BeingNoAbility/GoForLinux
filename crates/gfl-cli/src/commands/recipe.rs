use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use gfl_adapter::grub::render_grub_cfg;
use gfl_adapter::{generate_payload, generate_togo_seed_files};
use gfl_engine::recipe::{
    InitIntentParams, build_initialized_intent, parse_recipe_arg, safe_join_rel,
};
use gfl_schema::{
    ContainerRuntime, GflRecipe, OutputMode, RegionProfile, RemoteCatalog, UserIntent,
    hash_password_sha512,
};
use gfl_usb::TOGO_SEED_LABEL;

use crate::commands::CliError;

pub fn load_intent(path: &Path) -> Result<UserIntent, CliError> {
    let raw = std::fs::read_to_string(path)?;
    Ok(serde_json::from_str(&raw)?)
}

pub fn cmd_hash_password(password: Option<String>) -> Result<(), CliError> {
    let plain = match password {
        Some(p) => p,
        None => {
            let mut buf = String::new();
            std::io::stdin().read_to_string(&mut buf)?;
            buf.trim_end_matches(['\r', '\n']).to_string()
        }
    };
    println!("{}", hash_password_sha512(&plain)?);
    Ok(())
}

pub struct InitIntentCliArgs {
    pub recipe: Option<String>,
    pub distro: Option<String>,
    pub user: String,
    pub display_name: Option<String>,
    pub hostname: Option<String>,
    pub password: Option<String>,
    pub ssh_keys: Vec<PathBuf>,
    pub enable_ssh_server: bool,
    pub dev_toolchain: bool,
    pub container_runtime: Option<ContainerRuntime>,
    pub dotfiles_repo: Option<String>,
    pub allow_recipe_dotfiles: bool,
    pub region: Option<RegionProfile>,
    pub locale: Option<String>,
    pub timezone: Option<String>,
    pub keyboard: Option<String>,
    pub use_mirrors: bool,
    pub github_mirror: Option<String>,
    pub out: PathBuf,
}

pub fn cmd_init_intent(cat: &RemoteCatalog, args: InitIntentCliArgs) -> Result<(), CliError> {
    let InitIntentCliArgs {
        recipe,
        distro,
        user,
        display_name,
        hostname,
        password,
        ssh_keys,
        enable_ssh_server,
        dev_toolchain,
        container_runtime,
        dotfiles_repo,
        allow_recipe_dotfiles,
        region,
        locale,
        timezone,
        keyboard,
        use_mirrors,
        github_mirror,
        out,
    } = args;
    let plain = match password {
        Some(p) => p,
        None => {
            let mut buf = String::new();
            std::io::stdin().read_to_string(&mut buf)?;
            buf.trim_end_matches(['\r', '\n']).to_string()
        }
    };
    let mut ssh_authorized_keys = Vec::new();
    for kp in ssh_keys {
        let raw = std::fs::read_to_string(&kp)?;
        for line in raw.lines() {
            let trimmed = line.trim();
            if !trimmed.is_empty() && !trimmed.starts_with('#') {
                ssh_authorized_keys.push(trimmed.to_string());
            }
        }
    }
    let intent = build_initialized_intent(
        cat,
        InitIntentParams {
            recipe_arg: recipe.as_deref(),
            allow_recipe_dotfiles,
            distro_override: distro.as_deref(),
            user: &user,
            display_name: display_name.as_deref(),
            hostname: hostname.as_deref(),
            plain_password: &plain,
            ssh_authorized_keys,
            enable_ssh_server,
            dev_toolchain,
            container_runtime,
            dotfiles_repo: dotfiles_repo.as_deref(),
            region,
            locale: locale.as_deref(),
            timezone: timezone.as_deref(),
            keyboard: keyboard.as_deref(),
            use_mirrors,
            github_mirror: github_mirror.as_deref(),
        },
    )?;

    if let Some(parent) = out.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    let rendered = serde_json::to_string_pretty(&intent)?;
    write_secret_json_file(&out, &format!("{rendered}\n"))?;
    println!(
        "Initialized intent (distro={}, user={}@{}, ssh_keys={}) -> {}",
        intent.target.distro_id,
        intent.identity.username,
        intent.identity.hostname,
        intent.identity.ssh_authorized_keys.len(),
        out.display()
    );
    Ok(())
}

pub fn cmd_generate(
    cat: &RemoteCatalog,
    intent_path: PathBuf,
    out: PathBuf,
) -> Result<(), CliError> {
    let intent = load_intent(&intent_path)?;
    std::fs::create_dir_all(&out)?;
    if intent.output.mode == OutputMode::LinuxToGo {
        let spec = cat.distro(&intent.target.distro_id)?;
        let seed_files = generate_togo_seed_files(&intent, spec, cat, &BTreeMap::new())?;
        for f in &seed_files {
            let dest = safe_join_rel(&out, &f.path)?;
            if let Some(p) = dest.parent() {
                std::fs::create_dir_all(p)?;
            }
            std::fs::write(&dest, &f.contents)?;
        }
        println!(
            "Generated {} Linux To Go ({}) seed files for {} -> {}",
            seed_files.len(),
            TOGO_SEED_LABEL,
            spec.id,
            out.display()
        );
    } else {
        let payload = generate_payload(&intent, cat)?;
        for f in &payload.overlay_files {
            let dest = safe_join_rel(&out, &f.path)?;
            if let Some(p) = dest.parent() {
                std::fs::create_dir_all(p)?;
            }
            std::fs::write(&dest, &f.contents)?;
        }
        let grub = render_grub_cfg(&payload.boot_menu, None, None);
        let first_grub_path = payload
            .boot_menu
            .grub_cfg_paths
            .first()
            .ok_or_else(|| CliError::Msg("adapter produced no GRUB config path".into()))?;
        let grub_path = safe_join_rel(&out, first_grub_path)?;
        if let Some(p) = grub_path.parent() {
            std::fs::create_dir_all(p)?;
        }
        std::fs::write(&grub_path, grub)?;
        println!(
            "Generated {} overlay files + preview {} for {} -> {}",
            payload.overlay_files.len(),
            first_grub_path,
            payload.distro_id,
            out.display()
        );
    }
    Ok(())
}

pub fn cmd_recipe_export(
    cat: &RemoteCatalog,
    intent_path: PathBuf,
    name: Option<String>,
    description: Option<String>,
    out: Option<PathBuf>,
    share_code: bool,
) -> Result<(), CliError> {
    let intent = load_intent(&intent_path)?;
    let clean_name = name.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let clean_desc = description
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let recipe = GflRecipe::from_intent(&intent, clean_name, clean_desc);
    recipe.validate(Some(cat))?;
    let rendered = if share_code {
        format!("#r={}", recipe.to_share_code()?)
    } else {
        serde_json::to_string_pretty(&recipe)?
    };
    if let Some(out_path) = out {
        if let Some(parent) = out_path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&out_path, format!("{rendered}\n"))?;
        println!("Exported recipe -> {}", out_path.display());
    } else {
        println!("{rendered}");
    }
    Ok(())
}

pub fn cmd_recipe_import(
    cat: &RemoteCatalog,
    recipe: String,
    base_intent: PathBuf,
    allow_dotfiles: bool,
    out: PathBuf,
) -> Result<(), CliError> {
    let parsed_recipe = parse_recipe_arg(&recipe, cat)?;
    let mut intent = load_intent(&base_intent)?;
    parsed_recipe.apply_to_intent_with_options(&mut intent, allow_dotfiles);
    if let Err(errs) = intent.validate() {
        return Err(CliError::Validation(
            errs.into_iter()
                .next()
                .expect("non-empty validation errors"),
        ));
    }
    if let Some(parent) = out.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    let rendered = serde_json::to_string_pretty(&intent)?;
    write_secret_json_file(&out, &format!("{rendered}\n"))?;
    println!(
        "Imported recipe (distro={}, safety_mode=interactive_storage) -> {}",
        intent.target.distro_id,
        out.display()
    );
    Ok(())
}

/// Write an intent JSON file containing password hashes / optional Wi-Fi PSKs or proxy credentials
/// with restrictive `0600` permissions on Unix.
fn write_secret_json_file(path: &std::path::Path, content: &str) -> Result<(), CliError> {
    use std::io::Write;
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts.open(path)?;
    file.write_all(content.as_bytes())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}
