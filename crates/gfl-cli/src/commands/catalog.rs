#[cfg(feature = "maintainer-tools")]
use std::path::Path;
use std::path::PathBuf;

use gfl_engine::catalog::{
    export_enriched_catalog_file, verify_catalog_live, verify_catalog_offline,
};
use gfl_schema::{RegionProfile, RemoteCatalog};

use crate::commands::CliError;

pub fn cmd_catalog(
    cat: &RemoteCatalog,
    region: RegionProfile,
    as_json: bool,
) -> Result<(), CliError> {
    if as_json {
        println!("{}", serde_json::to_string_pretty(cat)?);
        return Ok(());
    }
    println!(
        "GoForLinux Catalog (schema v{}, generated {})",
        cat.schema_version, cat.generated_at
    );
    println!("\nDistributions:");
    for d in &cat.distros {
        let badge = d
            .scene_badge_i18n
            .get("en")
            .map(String::as_str)
            .unwrap_or("");
        let togo_tag = if d.togo.is_some() { " [To-Go]" } else { "" };
        println!(
            "  - {:<26} {:<36} ({:.2} GiB){}  {}",
            d.id,
            d.name,
            d.iso.size_bytes as f64 / (1024.0 * 1024.0 * 1024.0),
            togo_tag,
            badge
        );
    }
    println!("\nCurated presets for region `{}`:", region.as_str());
    for p in cat.presets_for_region(region) {
        let name = p.name_i18n.get("en").map(String::as_str).unwrap_or(&p.id);
        println!(
            "  - {:<12} {} (native: {:?}, flatpak: {:?})",
            p.id, name, p.curated_ids, p.flatpak_ids
        );
    }
    println!("\nCurated apps for region `{}`:", region.as_str());
    for a in cat.apps_for_region(region) {
        println!("  - {:<12} {:<26} [{}]", a.id, a.name, a.category);
    }
    Ok(())
}

pub async fn cmd_verify_catalog(
    catalog: PathBuf,
    sig: Option<PathBuf>,
    pubkeys: Vec<String>,
    allow_unsigned: bool,
    live: bool,
) -> Result<(), CliError> {
    let (verified_cat, used_sig) = verify_catalog_offline(&catalog, sig, &pubkeys, allow_unsigned)?;
    if let Some(sig_path) = used_sig {
        println!(
            "OK verified Minisign signature ({}) & schema v{} (generated {}, {} distros, {} pools, {} apps)",
            sig_path.display(),
            verified_cat.schema_version,
            verified_cat.generated_at,
            verified_cat.distros.len(),
            verified_cat.mirror_pools.len(),
            verified_cat.curated_apps.len()
        );
    } else {
        println!(
            "OK verified unsigned schema v{} (--allow-unsigned; generated {}, {} distros, {} pools, {} apps)",
            verified_cat.schema_version,
            verified_cat.generated_at,
            verified_cat.distros.len(),
            verified_cat.mirror_pools.len(),
            verified_cat.curated_apps.len()
        );
    }
    if live {
        verify_catalog_live(&verified_cat).await?;
    }
    Ok(())
}

pub fn cmd_export_enriched_catalog(
    catalog: Option<PathBuf>,
    out: PathBuf,
    set_generated_at: Option<String>,
) -> Result<(), CliError> {
    let enriched =
        export_enriched_catalog_file(catalog.as_deref(), &out, set_generated_at.as_deref())?;
    println!(
        "OK exported enriched catalog -> `{}` ({} distros, {} pools, {} apps, generated {})",
        out.display(),
        enriched.distros.len(),
        enriched.mirror_pools.len(),
        enriched.curated_apps.len(),
        enriched.generated_at
    );
    Ok(())
}

#[cfg(feature = "maintainer-tools")]
pub fn generate_catalog_keypair_files(
    out_pub: &Path,
    out_key: &Path,
    comment: Option<&str>,
    password: Option<String>,
    force: bool,
) -> Result<String, CliError> {
    use std::io::Write as _;

    if !force && (out_pub.exists() || out_key.exists()) {
        return Err(CliError::Msg(format!(
            "refusing to overwrite existing key file (`{}` or `{}`); pass `--force` to overwrite",
            out_pub.display(),
            out_key.display()
        )));
    }
    let kp = match password {
        Some(pw) if !pw.is_empty() => {
            minisign::KeyPair::generate_encrypted_keypair(minisign::KeyAlgorithm::Ed25519, Some(pw))
                .map_err(|e| CliError::Msg(format!("Minisign keygen failed: {e}")))?
        }
        _ => minisign::KeyPair::generate_unencrypted_keypair(minisign::KeyAlgorithm::Ed25519)
            .map_err(|e| CliError::Msg(format!("Minisign keygen failed: {e}")))?,
    };
    let label = comment.unwrap_or("goforlinux-catalog-ed25519");
    let pk_b64 = kp.pk.to_base64();
    let pk_box = kp
        .pk
        .to_box()
        .map_err(|e| CliError::Msg(format!("Minisign public key box error: {e}")))?
        .into_string();
    let sk_box = kp
        .sk
        .to_box(Some(label))
        .map_err(|e| CliError::Msg(format!("Minisign secret key box error: {e}")))?
        .into_string();

    if let Some(parent) = out_pub.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    if let Some(parent) = out_key.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(out_pub, pk_box.as_bytes())?;

    // Atomic `0o600` creation on Unix so the secret key is never briefly world-readable.
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        if force && out_key.exists() {
            let _ = std::fs::remove_file(out_key);
        }
        let mut f = std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(out_key)?;
        f.write_all(sk_box.as_bytes())?;
        f.sync_all()?;
    }
    #[cfg(not(unix))]
    {
        std::fs::write(out_key, sk_box.as_bytes())?;
    }

    Ok(pk_b64)
}

#[cfg(feature = "maintainer-tools")]
#[allow(clippy::too_many_arguments)]
pub fn sign_catalog_file(
    catalog_path: &Path,
    secret_key_path: &Path,
    out_sig: Option<PathBuf>,
    set_generated_at: Option<&str>,
    enrich_builtins: bool,
    trusted_comment: Option<&str>,
    untrusted_comment: Option<&str>,
    password: Option<String>,
    verify_trusted_ring: bool,
) -> Result<(PathBuf, String, RemoteCatalog), CliError> {
    use gfl_catalog::{TRUSTED_CATALOG_PUBKEYS, verify_and_parse_any};
    use gfl_engine::catalog::default_minisig_path;

    if set_generated_at.is_some() || enrich_builtins {
        let mut parsed: RemoteCatalog = serde_json::from_slice(&std::fs::read(catalog_path)?)?;
        if enrich_builtins {
            gfl_catalog::augment_v04_builtins(&mut parsed);
        }
        if let Some(ts) = set_generated_at {
            parsed.generated_at = ts.trim().to_string();
        }
        parsed.validate()?;
        let mut pretty = serde_json::to_string_pretty(&parsed)?;
        pretty.push('\n');
        std::fs::write(catalog_path, pretty.as_bytes())?;
    }

    let json_bytes = std::fs::read(catalog_path)?;
    let parsed_before: RemoteCatalog = serde_json::from_slice(&json_bytes)?;
    if parsed_before.schema_version != gfl_schema::SCHEMA_VERSION {
        return Err(CliError::Msg(format!(
            "unsupported catalog schema_version {} (expected {})",
            parsed_before.schema_version,
            gfl_schema::SCHEMA_VERSION
        )));
    }
    parsed_before.validate()?;

    let sk_box_str = std::fs::read_to_string(secret_key_path)?;
    let sk_box = minisign::SecretKeyBox::from_string(&sk_box_str)
        .map_err(|e| CliError::Msg(format!("invalid Minisign secret key file: {e}")))?;
    let sk = sk_box.into_secret_key(password).or_else(|_| {
        minisign::SecretKeyBox::from_string(&sk_box_str)
            .map_err(|e| CliError::Msg(format!("invalid Minisign secret key: {e}")))?
            .into_unencrypted_secret_key()
            .map_err(|e| {
                CliError::Msg(format!(
                    "failed to unlock Minisign secret key (set GFL_MINISIGN_PASSWORD if encrypted): {e}"
                ))
            })
    })?;
    let pk = minisign::PublicKey::from_secret_key(&sk)
        .map_err(|e| CliError::Msg(format!("could not derive Minisign public key: {e}")))?;
    let pk_b64 = pk.to_base64();

    let default_trusted = format!(
        "GoForLinux catalog.v1.json ({})",
        parsed_before.generated_at
    );
    let t_comment = trusted_comment.unwrap_or(&default_trusted);
    let u_comment = untrusted_comment.unwrap_or("goforlinux-catalog-ed25519");

    let sig_box = minisign::sign(
        Some(&pk),
        &sk,
        std::io::Cursor::new(&json_bytes),
        Some(t_comment),
        Some(u_comment),
    )
    .map_err(|e| CliError::Msg(format!("Minisign signing failed: {e}")))?;
    let sig_str = sig_box.into_string();

    let verified = verify_and_parse_any(&json_bytes, &sig_str, &[pk_b64.as_str()])?;
    if verify_trusted_ring {
        verify_and_parse_any(&json_bytes, &sig_str, TRUSTED_CATALOG_PUBKEYS)?;
    }

    let sig_dest = out_sig.unwrap_or_else(|| default_minisig_path(catalog_path));
    if let Some(parent) = sig_dest.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&sig_dest, sig_str.as_bytes())?;
    Ok((sig_dest, pk_b64, verified))
}

#[cfg(feature = "maintainer-tools")]
pub fn cmd_keygen_catalog(
    out_pub: PathBuf,
    out_key: PathBuf,
    comment: Option<String>,
    force: bool,
) -> Result<(), CliError> {
    let pw = std::env::var("GFL_MINISIGN_PASSWORD")
        .ok()
        .filter(|s| !s.is_empty());
    let pk_b64 = generate_catalog_keypair_files(&out_pub, &out_key, comment.as_deref(), pw, force)?;
    println!("Generated Minisign Ed25519 catalog keypair:");
    println!("  Public key (base64): {pk_b64}");
    println!("  Public key file    : {}", out_pub.display());
    println!("  Secret key file    : {}", out_key.display());
    Ok(())
}

#[cfg(feature = "maintainer-tools")]
#[allow(clippy::too_many_arguments)]
pub fn cmd_sign_catalog(
    catalog: PathBuf,
    secret_key: PathBuf,
    out_sig: Option<PathBuf>,
    set_generated_at: Option<String>,
    enrich_builtins: bool,
    trusted_comment: Option<String>,
    untrusted_comment: Option<String>,
    verify_trusted_ring: bool,
) -> Result<(), CliError> {
    let pw = std::env::var("GFL_MINISIGN_PASSWORD")
        .ok()
        .filter(|s| !s.is_empty());
    let (sig_path, pk_b64, verified) = sign_catalog_file(
        &catalog,
        &secret_key,
        out_sig,
        set_generated_at.as_deref(),
        enrich_builtins,
        trusted_comment.as_deref(),
        untrusted_comment.as_deref(),
        pw,
        verify_trusted_ring,
    )?;
    println!(
        "OK signed & verified `{}` -> `{}` (pubkey `{}`, generated {})",
        catalog.display(),
        sig_path.display(),
        pk_b64,
        verified.generated_at
    );
    Ok(())
}
