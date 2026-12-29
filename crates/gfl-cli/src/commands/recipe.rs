use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use gfl_adapter::grub::render_gpt3_grub_cfg;
use gfl_adapter::{PayloadGenOptions, generate_payload_with_options};
use gfl_engine::recipe::{
    InitIntentParams, build_initialized_intent, parse_recipe_arg, safe_join_rel,
};
use gfl_schema::{
    ContainerRuntime, GflRecipe, OutputMode, RegionProfile, RemoteCatalog, UserIntent,
    hash_password_yescrypt,
};
use zeroize::{Zeroize, Zeroizing};

use crate::commands::CliError;

pub fn load_intent(path: &Path) -> Result<UserIntent, CliError> {
    let raw = std::fs::read_to_string(path)?;
    let stripped = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
    Ok(serde_json::from_str(stripped)?)
}

/// Resolve the optional login passphrase used to seal Wi-Fi/proxy credentials into `secrets.age`
/// from `--secrets-passphrase-file` or `GFL_SECRETS_PASSPHRASE` env var.
pub fn resolve_secrets_passphrase(
    file: Option<&Path>,
) -> Result<Option<Zeroizing<String>>, CliError> {
    if let Some(p) = file {
        let mut raw = std::fs::read_to_string(p)?;
        let trimmed = raw.trim_end_matches(['\r', '\n']).to_string();
        raw.zeroize();
        if trimmed.is_empty() {
            return Err(CliError::Msg(format!(
                "secrets passphrase file `{}` is empty",
                p.display()
            )));
        }
        return Ok(Some(Zeroizing::new(trimmed)));
    }
    if let Ok(mut env_val) = std::env::var("GFL_SECRETS_PASSPHRASE") {
        let trimmed = env_val.trim_end_matches(['\r', '\n']).to_string();
        env_val.zeroize();
        if !trimmed.is_empty() {
            return Ok(Some(Zeroizing::new(trimmed)));
        }
    }
    Ok(None)
}

fn read_password_from_stdin() -> Result<Zeroizing<String>, CliError> {
    let mut buf = String::new();
    std::io::stdin().read_to_string(&mut buf)?;
    let plain = buf.trim_end_matches(['\r', '\n']).to_string();
    buf.zeroize();
    if plain.is_empty() {
        return Err(CliError::Msg(
            "expected password on stdin (never pass plaintext passwords via CLI flags)".into(),
        ));
    }
    Ok(Zeroizing::new(plain))
}

pub fn cmd_hash_password() -> Result<(), CliError> {
    let plain = read_password_from_stdin()?;
    println!("{}", hash_password_yescrypt(&plain)?);
    Ok(())
}

pub struct InitIntentCliArgs {
    pub recipe: Option<String>,
    pub distro: Option<String>,
    pub user: String,
    pub display_name: Option<String>,
    pub hostname: Option<String>,
    pub ssh_keys: Vec<PathBuf>,
    pub enable_ssh_server: bool,
    pub dev_toolchain: bool,
    pub container_runtime: Option<ContainerRuntime>,
    pub region: Option<RegionProfile>,
    pub locale: Option<String>,
    pub timezone: Option<String>,
    pub keyboard: Option<String>,
    pub use_mirrors: bool,
    pub mode: OutputMode,
    pub shared_gib: Option<u16>,
    pub out: PathBuf,
}

pub fn cmd_init_intent(cat: &RemoteCatalog, args: InitIntentCliArgs) -> Result<(), CliError> {
    let plain = read_password_from_stdin()?;
    let mut ssh_authorized_keys = Vec::new();
    for kp in args.ssh_keys {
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
            recipe_arg: args.recipe.as_deref(),
            distro_override: args.distro.as_deref(),
            user: &args.user,
            display_name: args.display_name.as_deref(),
            hostname: args.hostname.as_deref(),
            plain_password: &plain,
            ssh_authorized_keys,
            enable_ssh_server: args.enable_ssh_server,
            dev_toolchain: args.dev_toolchain,
            container_runtime: args.container_runtime,
            region: args.region,
            locale: args.locale.as_deref(),
            timezone: args.timezone.as_deref(),
            keyboard: args.keyboard.as_deref(),
            use_mirrors: args.use_mirrors,
            output_mode: args.mode,
            shared_exfat_gib: args.shared_gib,
        },
    )?;

    if let Some(parent) = args.out.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    let rendered = serde_json::to_string_pretty(&intent)?;
    write_secret_json_file(&args.out, &format!("{rendered}\n"))?;
    println!(
        "Initialized intent (distro={}, mode={:?}, user={}@{}, ssh_keys={}) -> {}",
        intent.target.distro_id,
        intent.output.mode,
        intent.identity.username,
        intent.identity.hostname,
        intent.identity.ssh_authorized_keys.len(),
        args.out.display()
    );
    Ok(())
}

pub fn cmd_generate(
    cat: &RemoteCatalog,
    intent_path: PathBuf,
    out: PathBuf,
    secrets_passphrase_file: Option<PathBuf>,
) -> Result<(), CliError> {
    let intent = load_intent(&intent_path)?;
    let passphrase = resolve_secrets_passphrase(secrets_passphrase_file.as_deref())?;
    std::fs::create_dir_all(&out)?;
    let payload = generate_payload_with_options(
        &intent,
        cat,
        &PayloadGenOptions {
            secrets_passphrase: passphrase.as_deref().map(String::as_str),
            vault_sha256: BTreeMap::new(),
            l2g_seed_override: None,
        },
    )?;
    for f in &payload.overlay_files {
        let dest = safe_join_rel(&out, &f.path)?;
        if let Some(p) = dest.parent() {
            std::fs::create_dir_all(p)?;
        }
        std::fs::write(&dest, &f.contents)?;
    }
    let first_grub_path = payload
        .boot_menu
        .grub_cfg_paths
        .first()
        .ok_or_else(|| CliError::Msg("adapter produced no GRUB config path".into()))?;
    let has_staged_grub = payload
        .overlay_files
        .iter()
        .any(|f| f.path.eq_ignore_ascii_case(first_grub_path));
    if !has_staged_grub {
        let grub = render_gpt3_grub_cfg(&payload.boot_menu);
        let grub_path = safe_join_rel(&out, first_grub_path)?;
        if let Some(p) = grub_path.parent() {
            std::fs::create_dir_all(p)?;
        }
        std::fs::write(&grub_path, grub)?;
    }
    println!(
        "Generated {} overlay files ({}) for {} -> {}",
        payload.overlay_files.len(),
        first_grub_path,
        payload.distro_id,
        out.display()
    );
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
    out: PathBuf,
) -> Result<(), CliError> {
    let parsed_recipe = parse_recipe_arg(&recipe, cat)?;
    let mut intent = load_intent(&base_intent)?;
    parsed_recipe.apply_to_intent(&mut intent);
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

#[cfg(test)]
mod tests {
    use super::*;
    use gfl_catalog::bundled_catalog;
    use gfl_schema::OutputMode;

    #[test]
    fn load_intent_accepts_utf8_bom_json() {
        let cat = bundled_catalog();
        let intent = build_initialized_intent(
            &cat,
            InitIntentParams {
                recipe_arg: None,
                distro_override: Some("ubuntu-26.04-lts-desktop"),
                user: "alex",
                display_name: Some("Alex"),
                hostname: Some("alex-box"),
                plain_password: "correct-horse-battery",
                ssh_authorized_keys: vec![],
                enable_ssh_server: false,
                dev_toolchain: false,
                container_runtime: None,
                region: None,
                locale: Some("zh_CN.UTF-8"),
                timezone: Some("Asia/Shanghai"),
                keyboard: Some("us"),
                use_mirrors: true,
                output_mode: OutputMode::LinuxToGo,
                shared_exfat_gib: Some(16),
            },
        )
        .unwrap();
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("bom-intent.json");
        let bom_json = format!("\u{feff}{}", serde_json::to_string_pretty(&intent).unwrap());
        std::fs::write(&p, bom_json).unwrap();
        let loaded = load_intent(&p).expect("load_intent must strip UTF-8 BOM");
        assert_eq!(loaded.output.mode, OutputMode::LinuxToGo);
        assert_eq!(loaded.output.togo_shared_exfat_gib, 16);
        assert!(!loaded.experience.auto_gpu_driver);
    }
}
