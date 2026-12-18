//! # gfl-catalog
//!
//! - [`CatalogStore`]: loads `catalog.v1.json` from a remote URL **only if** its Minisign
//!   signature verifies against the compile-time Ed25519 key rotation ring (or caller-supplied
//!   keys); otherwise falls back to the last verified cache, then to the catalog bundled into
//!   the binary at build time.
//! - [`flathub`]: a small client for Flathub's public API (search / popular apps), so the
//!   wizard can offer the whole Flathub store without GoForLinux hosting any software.

pub mod builtins;
pub mod flathub;

pub use builtins::{LEGACY_CATALOG_CUTOFF, augment_v03_builtins, augment_v04_builtins};

use std::io::Write;
use std::path::{Path, PathBuf};

use gfl_schema::{RemoteCatalog, SCHEMA_VERSION};
use thiserror::Error;

/// Default HTTPS endpoint hosting the signed hot-updatable catalog.
pub const DEFAULT_CATALOG_URL: &str =
    "https://beingnoability.github.io/GoForLinux/catalog/catalog.v1.json";

/// Active Ed25519 Minisign public key (base64) used to sign `catalog.v1.json` (offline cold key).
pub const PRIMARY_CATALOG_PUBKEY: &str = "RWRFj3c6tqprekvoG0vzgaVTuBy6P8QrwxQagbNUuGdMK5O6NaT5I0SY";

/// Cold-storage backup Ed25519 Minisign public key (base64) for seamless key rotation.
pub const BACKUP_CATALOG_PUBKEY: &str = "RWQ126BPARdXOVZrGt4fIdUS84EQpuND8/TOBNpO/WWc1BOzFnqylgkg";

/// Dedicated GitHub Actions CI Ed25519 Minisign public key (base64) for signing first-party
/// Linux To Go `SHA256SUMS.minisig` releases (`secrets.GFL_TOGO_MINISIGN_KEY`).
///
/// Intentionally excluded from [`TRUSTED_CATALOG_PUBKEYS`] so a CI key compromise can never sign
/// or tamper with `catalog.v1.json`.
pub const TOGO_RELEASE_PUBKEY: &str = "RWQtjUE3n8gXkjEpamt477VhT8BEnxZU73/dTBfvtozJR2OJGZI/sGDa";

/// Compile-time trusted Minisign public key rotation ring for `catalog.v1.json` ONLY.
pub const TRUSTED_CATALOG_PUBKEYS: &[&str] = &[PRIMARY_CATALOG_PUBKEY, BACKUP_CATALOG_PUBKEY];

/// Compile-time trusted Minisign public key ring for first-party release checksums
/// (`SHA256SUMS.minisig`), accepting either the dedicated To-Go CI key or catalog offline keys.
pub const TRUSTED_CHECKSUM_PUBKEYS: &[&str] = &[
    TOGO_RELEASE_PUBKEY,
    PRIMARY_CATALOG_PUBKEY,
    BACKUP_CATALOG_PUBKEY,
];

/// The catalog shipped inside the binary (always available, even fully offline).
pub const BUNDLED_CATALOG_JSON: &str = include_str!("../../../catalog/catalog.v1.json");

/// Minisign detached signature corresponding to [`BUNDLED_CATALOG_JSON`].
pub const BUNDLED_CATALOG_MINISIG: &str = include_str!("../../../catalog/catalog.v1.json.minisig");

/// Hard cap (4 MiB) on remote JSON/signature responses so captive portals cannot OOM the client.
pub(crate) const MAX_METADATA_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug, Error)]
pub enum CatalogError {
    #[error("network error: {0}")]
    Network(String),
    #[error("signature verification failed: {0}")]
    Signature(String),
    #[error("invalid catalog JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("catalog rejected: {0}")]
    Rejected(String),
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
}

/// Parse and sanity-check the bundled catalog.
pub fn bundled_catalog() -> RemoteCatalog {
    let mut cat: RemoteCatalog =
        serde_json::from_str(BUNDLED_CATALOG_JSON).expect("bundled catalog is valid JSON");
    if cat.generated_at.as_str() <= LEGACY_CATALOG_CUTOFF {
        augment_v04_builtins(&mut cat);
    }
    cat.validate().expect("bundled catalog is consistent");
    cat
}

/// Verify `json` against a Minisign signature using any public key in `public_keys_b64`, then
/// parse and validate the catalog.
pub fn verify_and_parse_any(
    json: &[u8],
    signature: &str,
    public_keys_b64: &[&str],
) -> Result<RemoteCatalog, CatalogError> {
    if public_keys_b64.is_empty() {
        return Err(CatalogError::Signature(
            "no trusted public keys provided".into(),
        ));
    }
    let sig = minisign_verify::Signature::decode(signature)
        .map_err(|e| CatalogError::Signature(format!("bad signature: {e}")))?;

    let mut last_err = String::from("no key matched signature");
    let mut verified = false;
    for pk_b64 in public_keys_b64 {
        let pk = match minisign_verify::PublicKey::from_base64(pk_b64) {
            Ok(pk) => pk,
            Err(e) => {
                last_err = format!("bad public key: {e}");
                continue;
            }
        };
        match pk.verify(json, &sig, false) {
            Ok(()) => {
                verified = true;
                break;
            }
            Err(e) => {
                last_err = e.to_string();
            }
        }
    }
    if !verified {
        return Err(CatalogError::Signature(last_err));
    }

    let mut cat: RemoteCatalog = serde_json::from_slice(json)?;
    if cat.schema_version != SCHEMA_VERSION {
        return Err(CatalogError::Rejected(format!(
            "schema_version {} unsupported (expected {SCHEMA_VERSION})",
            cat.schema_version
        )));
    }
    // Only enrich legacy baseline catalogs; newer signed remote catalogs have full authority
    // to add, modify, or revoke distros, mirror entries, and curated apps.
    if cat.generated_at.as_str() <= LEGACY_CATALOG_CUTOFF {
        augment_v04_builtins(&mut cat);
    }
    cat.validate()
        .map_err(|e| CatalogError::Rejected(e.to_string()))?;
    Ok(cat)
}

/// Verify `json` against a Minisign signature and a single base64 public key, then parse it.
pub fn verify_and_parse(
    json: &[u8],
    signature: &str,
    public_key_b64: &str,
) -> Result<RemoteCatalog, CatalogError> {
    verify_and_parse_any(json, signature, &[public_key_b64])
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CatalogSource {
    Remote,
    Cache,
    Bundled,
}

#[derive(Debug, Clone)]
pub struct LoadedCatalog {
    pub catalog: RemoteCatalog,
    pub source: CatalogSource,
    /// Human-readable reason when we had to fall back.
    pub warnings: Vec<String>,
}

/// Remote catalog loader with verified cache and bundled fallback.
pub struct CatalogStore {
    cache_dir: PathBuf,
    /// Pinned Minisign public key ring (base64). Empty disables remote updates entirely.
    trusted_public_keys: Vec<String>,
}

impl CatalogStore {
    /// Create a store pinned to zero or one Minisign public key.
    pub fn new(cache_dir: impl Into<PathBuf>, trusted_public_key: Option<String>) -> Self {
        Self {
            cache_dir: cache_dir.into(),
            trusted_public_keys: trusted_public_key.into_iter().collect(),
        }
    }

    /// Create a store pinned to an explicit rotation ring of Minisign public keys.
    pub fn with_keys<I, S>(cache_dir: impl Into<PathBuf>, keys: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            cache_dir: cache_dir.into(),
            trusted_public_keys: keys.into_iter().map(Into::into).collect(),
        }
    }

    /// Create a store pre-configured with the compile-time [`TRUSTED_CATALOG_PUBKEYS`] ring.
    pub fn default_trusted(cache_dir: impl Into<PathBuf>) -> Self {
        Self::with_keys(cache_dir, TRUSTED_CATALOG_PUBKEYS.iter().copied())
    }

    /// Active trusted Minisign public keys configured on this store.
    pub fn trusted_public_keys(&self) -> &[String] {
        &self.trusted_public_keys
    }

    fn cache_paths(&self) -> (PathBuf, PathBuf) {
        (
            self.cache_dir.join("catalog.v1.json"),
            self.cache_dir.join("catalog.v1.json.minisig"),
        )
    }

    /// Load the freshest *trustworthy* catalog. Never fails.
    ///
    /// Rollback protection: a verified catalog older than the bundled/cached one is ignored.
    pub async fn load(&self, client: &reqwest::Client, url: Option<&str>) -> LoadedCatalog {
        self.load_with_mirror(client, url, None).await
    }

    /// Like [`Self::load`], trying an optional HTTPS `github_mirror` first for GitHub/Pages
    /// endpoints before falling back to `url`. Ed25519 Minisign verification against
    /// `self.trusted_public_keys` is enforced identically on mirrored and direct responses.
    pub async fn load_with_mirror(
        &self,
        client: &reqwest::Client,
        url: Option<&str>,
        github_mirror: Option<&str>,
    ) -> LoadedCatalog {
        let bundled = bundled_catalog();
        let mut warnings = Vec::new();

        if self.trusted_public_keys.is_empty() {
            return LoadedCatalog {
                catalog: bundled,
                source: CatalogSource::Bundled,
                warnings: vec![
                    "no trusted catalog key configured; using the bundled catalog".into(),
                ],
            };
        }

        let keys_owned = self.trusted_public_keys.clone();
        let cache_dir = self.cache_dir.clone();
        let cached = match tokio::task::spawn_blocking(move || {
            let refs: Vec<&str> = keys_owned.iter().map(String::as_str).collect();
            read_cache_sync(&cache_dir, &refs)
        })
        .await
        {
            Ok(Ok(c)) => c,
            Ok(Err(e)) => {
                if self.cache_paths().0.exists() {
                    warnings.push(format!("ignoring cached catalog: {e}"));
                }
                None
            }
            Err(e) => {
                warnings.push(format!("ignoring cached catalog: {e}"));
                None
            }
        };
        let floor = newest(&bundled, cached.as_ref()).generated_at.clone();

        if let Some(url) = url {
            let keys_refs: Vec<&str> = self
                .trusted_public_keys
                .iter()
                .map(String::as_str)
                .collect();
            let json_candidates = gfl_schema::build_github_candidate_urls(url, github_mirror);
            let sig_candidates =
                gfl_schema::build_github_candidate_urls(&format!("{url}.minisig"), github_mirror);
            let mut last_err: Option<CatalogError> = None;
            let mut fetched = None;
            for (idx, json_url) in json_candidates.iter().enumerate() {
                let sig_url = sig_candidates
                    .get(idx)
                    .cloned()
                    .unwrap_or_else(|| format!("{json_url}.minisig"));
                match fetch_signed_pair(client, json_url, &sig_url, &keys_refs).await {
                    Ok(ok) => {
                        fetched = Some(ok);
                        break;
                    }
                    Err(e) => {
                        last_err = Some(e);
                    }
                }
            }
            match fetched {
                Some((cat, json, sig)) if cat.generated_at > floor => {
                    let cache_dir = self.cache_dir.clone();
                    let write_res = tokio::task::spawn_blocking(move || {
                        write_cache_sync(&cache_dir, &json, &sig)
                    })
                    .await;
                    match write_res {
                        Ok(Ok(())) => {}
                        Ok(Err(e)) => warnings.push(format!("could not cache catalog: {e}")),
                        Err(e) => warnings.push(format!("could not cache catalog: {e}")),
                    }
                    return LoadedCatalog {
                        catalog: cat,
                        source: CatalogSource::Remote,
                        warnings,
                    };
                }
                Some((cat, _, _)) if cat.generated_at == floor => {
                    // Identical timestamp to local catalog; keep local without rewriting cache
                    // or emitting a false rollback warning.
                }
                Some((cat, _, _)) => warnings.push(format!(
                    "remote catalog ({}) is older than local ({floor}); ignored (rollback protection)",
                    cat.generated_at
                )),
                None => {
                    if let Some(e) = last_err {
                        warnings.push(format!("remote catalog unavailable: {e}"));
                    }
                }
            }
        }

        match cached {
            Some(c) if c.generated_at > bundled.generated_at => LoadedCatalog {
                catalog: c,
                source: CatalogSource::Cache,
                warnings,
            },
            _ => LoadedCatalog {
                catalog: bundled,
                source: CatalogSource::Bundled,
                warnings,
            },
        }
    }
}

fn cache_paths_for(cache_dir: &Path) -> (PathBuf, PathBuf) {
    (
        cache_dir.join("catalog.v1.json"),
        cache_dir.join("catalog.v1.json.minisig"),
    )
}

fn read_cache_sync(
    cache_dir: &Path,
    keys_refs: &[&str],
) -> Result<Option<RemoteCatalog>, CatalogError> {
    let (json_p, sig_p) = cache_paths_for(cache_dir);
    if !json_p.exists() || !sig_p.exists() {
        return Ok(None);
    }
    let json = std::fs::read(&json_p)?;
    let sig = std::fs::read_to_string(&sig_p)?;
    verify_and_parse_any(&json, &sig, keys_refs).map(Some)
}

fn write_cache_sync(cache_dir: &Path, json: &[u8], sig: &str) -> Result<(), CatalogError> {
    std::fs::create_dir_all(cache_dir)?;
    let (json_p, sig_p) = cache_paths_for(cache_dir);
    atomic_write(&json_p, json)?;
    atomic_write(&sig_p, sig.as_bytes())?;
    #[cfg(unix)]
    if let Ok(dir) = std::fs::File::open(cache_dir) {
        let _ = dir.sync_all();
    }
    Ok(())
}

fn newest<'a>(a: &'a RemoteCatalog, b: Option<&'a RemoteCatalog>) -> &'a RemoteCatalog {
    match b {
        Some(b) if b.generated_at > a.generated_at => b,
        _ => a,
    }
}

fn atomic_write(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let fname = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("catalog");
    let mut rnd = [0u8; 4];
    let _ = getrandom::fill(&mut rnd);
    let nonce = u32::from_le_bytes(rnd);
    let tmp = path.with_file_name(format!(".{fname}.{nonce:08x}.tmp"));
    let write_res = (|| -> std::io::Result<()> {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
        Ok(())
    })();
    if let Err(e) = write_res {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    let res = std::fs::rename(&tmp, path);
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    res
}

pub(crate) async fn read_bounded_bytes(
    resp: reqwest::Response,
    max_bytes: usize,
) -> Result<Vec<u8>, CatalogError> {
    gfl_http::read_bounded_bytes(resp, max_bytes, false, None, None)
        .await
        .map_err(|e| CatalogError::Network(e.to_string()))
}

async fn fetch_signed_pair(
    client: &reqwest::Client,
    json_url: &str,
    sig_url: &str,
    keys_refs: &[&str],
) -> Result<(RemoteCatalog, Vec<u8>, String), CatalogError> {
    let get = |u: String| async move {
        let resp = client
            .get(&u)
            .timeout(std::time::Duration::from_secs(10))
            .send()
            .await
            .map_err(|e| CatalogError::Network(e.to_string()))?;
        if !resp.status().is_success() {
            return Err(CatalogError::Network(format!(
                "{u}: HTTP {}",
                resp.status().as_u16()
            )));
        }
        read_bounded_bytes(resp, MAX_METADATA_BYTES).await
    };
    let json = get(json_url.to_string()).await?;
    let sig_bytes = get(sig_url.to_string()).await?;
    let sig = String::from_utf8(sig_bytes)
        .map_err(|_| CatalogError::Signature("signature is not UTF-8".into()))?;
    let cat = verify_and_parse_any(&json, &sig, keys_refs)?;
    Ok((cat, json, sig))
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use gfl_testkit::{MockServer, Route};
    use minisign::{KeyAlgorithm, KeyPair};

    use super::*;

    fn gen_keypair() -> KeyPair {
        KeyPair::generate_unencrypted_keypair(KeyAlgorithm::Ed25519).unwrap()
    }

    fn sign_bytes(kp: &KeyPair, data: &[u8]) -> String {
        minisign::sign(
            Some(&kp.pk),
            &kp.sk,
            Cursor::new(data),
            Some("goforlinux catalog rotation test"),
            None,
        )
        .unwrap()
        .into_string()
    }

    #[test]
    fn bundled_catalog_loads_and_verifies_against_trusted_pubkeys() {
        assert_eq!(PRIMARY_CATALOG_PUBKEY.len(), 56);
        assert!(PRIMARY_CATALOG_PUBKEY.starts_with("RW"));
        assert_eq!(BACKUP_CATALOG_PUBKEY.len(), 56);
        assert!(BACKUP_CATALOG_PUBKEY.starts_with("RW"));
        assert_eq!(TOGO_RELEASE_PUBKEY.len(), 56);
        assert!(TOGO_RELEASE_PUBKEY.starts_with("RW"));
        assert_ne!(PRIMARY_CATALOG_PUBKEY, BACKUP_CATALOG_PUBKEY);
        assert_ne!(TOGO_RELEASE_PUBKEY, PRIMARY_CATALOG_PUBKEY);
        assert_ne!(TOGO_RELEASE_PUBKEY, BACKUP_CATALOG_PUBKEY);
        assert!(
            !TRUSTED_CATALOG_PUBKEYS.contains(&TOGO_RELEASE_PUBKEY),
            "CI To-Go signing key must not be trusted for catalog.v1.json"
        );
        assert!(TRUSTED_CHECKSUM_PUBKEYS.contains(&TOGO_RELEASE_PUBKEY));

        let c = bundled_catalog();
        assert!(c.distros.len() >= 4);
        assert_eq!(c.generated_at, "2026-12-14T09:00:00Z");

        let verified = verify_and_parse_any(
            BUNDLED_CATALOG_JSON.as_bytes(),
            BUNDLED_CATALOG_MINISIG,
            TRUSTED_CATALOG_PUBKEYS,
        )
        .expect("bundled catalog + minisig must verify against TRUSTED_CATALOG_PUBKEYS");
        assert_eq!(verified, c);

        // Empty key ring must fail closed.
        assert!(
            verify_and_parse_any(
                BUNDLED_CATALOG_JSON.as_bytes(),
                BUNDLED_CATALOG_MINISIG,
                &[]
            )
            .is_err()
        );
    }

    #[tokio::test]
    async fn key_rotation_accepts_secondary_key_and_rejects_untrusted_third_key() {
        let key1 = gen_keypair();
        let key2 = gen_keypair();
        let key3 = gen_keypair();

        let bundled_ts = bundled_catalog().generated_at;
        let newer_json = BUNDLED_CATALOG_JSON.replace(&bundled_ts, "2099-06-01T00:00:00Z");
        let sig_by_key2 = sign_bytes(&key2, newer_json.as_bytes());
        let sig_by_key3 = sign_bytes(&key3, newer_json.as_bytes());

        // Secondary key in a 2-key ring verifies cleanly via verify_and_parse_any.
        let ring = [key1.pk.to_base64(), key2.pk.to_base64()];
        let ring_refs: Vec<&str> = ring.iter().map(String::as_str).collect();
        assert!(verify_and_parse_any(newer_json.as_bytes(), &sig_by_key2, &ring_refs).is_ok());
        assert!(verify_and_parse_any(newer_json.as_bytes(), &sig_by_key3, &ring_refs).is_err());

        let client = reqwest::Client::new();

        // Untrusted key #3 over HTTP is rejected and falls back safely to Bundled.
        let bad_server = MockServer::start([
            ("/catalog.v1.json", Route::ok(newer_json.clone())),
            ("/catalog.v1.json.minisig", Route::ok(sig_by_key3)),
        ])
        .await;
        let dir_untrusted = tempfile::tempdir().unwrap();
        let store_untrusted = CatalogStore::with_keys(dir_untrusted.path(), ring.clone());
        let fallback = store_untrusted
            .load(&client, Some(&bad_server.url("/catalog.v1.json")))
            .await;
        assert_eq!(fallback.source, CatalogSource::Bundled);
        assert!(
            fallback.warnings.iter().any(|w| w.contains("signature")),
            "{:?}",
            fallback.warnings
        );

        // Secondary key #2 in `[key1, key2]` loads from Remote and persists to Cache.
        let good_server = MockServer::start([
            ("/catalog.v1.json", Route::ok(newer_json)),
            ("/catalog.v1.json.minisig", Route::ok(sig_by_key2)),
        ])
        .await;
        let dir_rotated = tempfile::tempdir().unwrap();
        let store_rotated = CatalogStore::with_keys(dir_rotated.path(), ring);
        let loaded = store_rotated
            .load(&client, Some(&good_server.url("/catalog.v1.json")))
            .await;
        assert_eq!(
            loaded.source,
            CatalogSource::Remote,
            "{:?}",
            loaded.warnings
        );
        assert_eq!(loaded.catalog.generated_at, "2099-06-01T00:00:00Z");

        // Offline reload verifies cached signature against key #2 in the ring.
        let cached = store_rotated.load(&client, None).await;
        assert_eq!(cached.source, CatalogSource::Cache);
        assert_eq!(cached.catalog.generated_at, "2099-06-01T00:00:00Z");
    }

    #[tokio::test]
    async fn rollback_protection_ignores_older_signed_remote_catalog() {
        let key1 = gen_keypair();
        let key2 = gen_keypair();
        let bundled = bundled_catalog();
        let older_json =
            BUNDLED_CATALOG_JSON.replace(&bundled.generated_at, "2024-01-01T00:00:00Z");
        let older_sig = sign_bytes(&key2, older_json.as_bytes());

        let server = MockServer::start([
            ("/catalog.v1.json", Route::ok(older_json)),
            ("/catalog.v1.json.minisig", Route::ok(older_sig)),
        ])
        .await;
        let dir = tempfile::tempdir().unwrap();
        let store = CatalogStore::with_keys(dir.path(), [key1.pk.to_base64(), key2.pk.to_base64()]);
        let loaded = store
            .load(
                &reqwest::Client::new(),
                Some(&server.url("/catalog.v1.json")),
            )
            .await;

        assert_eq!(loaded.source, CatalogSource::Bundled);
        assert_eq!(loaded.catalog.generated_at, bundled.generated_at);
        assert!(
            loaded.warnings.iter().any(|w| w.contains("rollback")),
            "{:?}",
            loaded.warnings
        );
    }

    #[test]
    fn bazzite_builtins_and_atomic_software_resolution_work_without_breaking_minisig() {
        let cat = bundled_catalog();
        let bz = cat.distro("bazzite-kde").expect("bazzite-kde present");
        let bznv = cat
            .distro("bazzite-nvidia")
            .expect("bazzite-nvidia present");
        assert_eq!(bz.adapter, "fedora-atomic-v1");
        assert_eq!(bznv.adapter, "fedora-atomic-v1");
        assert!(bz.scene_badge_i18n.contains_key("ja-JP"));
        assert!(bz.scene_badge_i18n.contains_key("ko-KR"));

        let mut intent = gfl_schema::UserIntent {
            schema_version: gfl_schema::SCHEMA_VERSION,
            target: gfl_schema::TargetConfig {
                distro_id: "bazzite-kde".into(),
                safety_mode: gfl_schema::SafetyMode::InteractiveStorage,
                include_live_entry: true,
            },
            identity: gfl_schema::IdentityConfig {
                display_name: "Alex".into(),
                username: "alex".into(),
                password_sha512: gfl_schema::hash_password_sha512("correct-horse").unwrap(),
                hostname: "alex-bazzite".into(),
                auto_login: false,
                ssh_authorized_keys: Vec::new(),
                enable_ssh_server: false,
            },
            localization: gfl_schema::LocalizationConfig {
                locale: "ja_JP.UTF-8".into(),
                timezone: "Asia/Tokyo".into(),
                keyboard_layout: "jp".into(),
                keyboard_variant: None,
                region_profile: gfl_schema::RegionProfile::Cn,
            },
            network: Default::default(),
            mirrors: Default::default(),
            experience: Default::default(),
            software: gfl_schema::SoftwareSelection {
                preset_ids: vec!["gaming".into(), "everyday".into(), "cn_daily".into()],
                curated_ids: vec!["vscode".into()],
                flatpak_ids: Vec::new(),
            },
            output: Default::default(),
        };
        let resolved = cat.resolve_software_for_distro(&intent, bz).unwrap();
        assert!(
            resolved.native.is_empty(),
            "fedora-atomic-v1 must not schedule native dnf/rpm apps"
        );
        assert!(!resolved.needs_rpmfusion);
        assert!(resolved.gaming_ready);
        assert!(
            resolved
                .flatpak_ids
                .contains(&"com.google.Chrome".to_string())
        );
        assert!(
            resolved
                .flatpak_ids
                .contains(&"com.visualstudio.code".to_string())
        );
        assert!(
            resolved
                .flatpak_ids
                .contains(&"com.tencent.WeChat".to_string())
        );
        assert!(
            !resolved
                .flatpak_ids
                .iter()
                .any(|x| x.to_ascii_lowercase().contains("steam"))
        );

        intent.target.distro_id = "fedora-kde-45".into();
        let fedora_spec = cat.distro("fedora-kde-45").unwrap();
        let fedora_resolved = cat
            .resolve_software_for_distro(&intent, fedora_spec)
            .unwrap();
        assert!(!fedora_resolved.native.is_empty());
    }

    #[test]
    fn newer_signed_catalog_can_revoke_builtins_without_reinjection() {
        let key = gen_keypair();
        let mut revoked: RemoteCatalog = serde_json::from_str(BUNDLED_CATALOG_JSON).unwrap();
        revoked.generated_at = "2027-01-01T00:00:00Z".into();
        revoked.distros.retain(|d| d.id != "bazzite-kde");
        if let Some(fh) = revoked.mirror_pools.get_mut("flathub") {
            fh.mirrors.retain(|m| m.id != "sjtu");
        }
        let newer_json = serde_json::to_string_pretty(&revoked).unwrap();
        let sig = sign_bytes(&key, newer_json.as_bytes());
        let parsed = verify_and_parse(newer_json.as_bytes(), &sig, &key.pk.to_base64()).unwrap();

        // Newer signed catalog omits bazzite-kde and sjtu flathub mirror; builtins must NOT re-inject them.
        assert!(parsed.distro("bazzite-kde").is_err());
        let fh_mirrors = &parsed.mirror_pools.get("flathub").unwrap().mirrors;
        assert!(!fh_mirrors.iter().any(|m| m.id == "sjtu"));
    }
}
