//! # gfl-catalog
//!
//! - [`CatalogStore`]: loads `catalog.v1.json` from one or more static mirrors **only if** its
//!   Ed25519 Minisign signature verifies against the compile-time rotation ring, its `generated_at`
//!   does not roll back, and its `expires_at` has not expired (anti-freeze protection).
//! - [`flathub`]: public Flathub search client.

pub mod flathub;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use gfl_schema::{RemoteCatalog, SCHEMA_VERSION};
use thiserror::Error;

/// Default HTTPS endpoint hosting the signed hot-updatable catalog.
pub const DEFAULT_CATALOG_URL: &str =
    "https://beingnoability.github.io/GoForLinux/catalog/catalog.v1.json";

/// Active Ed25519 Minisign public key (base64) used to sign `catalog.v1.json` (offline cold key).
pub const PRIMARY_CATALOG_PUBKEY: &str = "RWRFj3c6tqprekvoG0vzgaVTuBy6P8QrwxQagbNUuGdMK5O6NaT5I0SY";

/// Cold-storage backup Ed25519 Minisign public key (base64) for seamless key rotation.
pub const BACKUP_CATALOG_PUBKEY: &str = "RWQ126BPARdXOVZrGt4fIdUS84EQpuND8/TOBNpO/WWc1BOzFnqylgkg";

/// Compile-time trusted Minisign public key rotation ring for `catalog.v1.json`.
pub const TRUSTED_CATALOG_PUBKEYS: &[&str] = &[PRIMARY_CATALOG_PUBKEY, BACKUP_CATALOG_PUBKEY];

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

/// Format current UTC wall-clock time as canonical RFC 3339 (`YYYY-MM-DDTHH:MM:SSZ`) without
/// pulling in external datetime crates.
pub fn current_rfc3339_utc() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    unix_secs_to_rfc3339_utc(secs)
}

fn unix_secs_to_rfc3339_utc(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let hh = rem / 3600;
    let mm = (rem % 3600) / 60;
    let ss = rem % 60;
    // Howard Hinnant civil-from-days algorithm (exact proleptic Gregorian UTC).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    format!("{year:04}-{m:02}-{d:02}T{hh:02}:{mm:02}:{ss:02}Z")
}

/// Parse and sanity-check the bundled catalog.
pub fn bundled_catalog() -> RemoteCatalog {
    let cat: RemoteCatalog =
        serde_json::from_str(BUNDLED_CATALOG_JSON).expect("bundled catalog is valid JSON");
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
            Err(e) => last_err = e.to_string(),
        }
    }
    if !verified {
        return Err(CatalogError::Signature(last_err));
    }

    let cat: RemoteCatalog = serde_json::from_slice(json)?;
    if cat.schema_version != SCHEMA_VERSION {
        return Err(CatalogError::Rejected(format!(
            "schema_version {} unsupported (expected {SCHEMA_VERSION})",
            cat.schema_version
        )));
    }
    cat.validate()
        .map_err(|e| CatalogError::Rejected(e.to_string()))?;
    Ok(cat)
}

pub fn verify_and_parse(
    json: &[u8],
    signature: &str,
    public_key_b64: &str,
) -> Result<RemoteCatalog, CatalogError> {
    verify_and_parse_any(json, signature, &[public_key_b64])
}

/// Enforce anti-freeze catalog expiration (`expires_at` present and `>= now_utc`).
pub fn check_not_expired(cat: &RemoteCatalog, now_utc: &str) -> Result<(), CatalogError> {
    let Some(exp) = cat.expires_at.as_deref() else {
        return Err(CatalogError::Rejected(
            "catalog missing required anti-freeze `expires_at` timestamp".into(),
        ));
    };
    if exp < now_utc {
        return Err(CatalogError::Rejected(format!(
            "catalog expired at {exp} (now {now_utc}; anti-freeze protection)"
        )));
    }
    Ok(())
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
    pub warnings: Vec<String>,
}

/// Remote catalog loader with verified cache, anti-rollback, anti-freeze (`expires_at`), and
/// bundled offline fallback.
pub struct CatalogStore {
    cache_dir: PathBuf,
    trusted_public_keys: Vec<String>,
}

impl CatalogStore {
    pub fn new(cache_dir: impl Into<PathBuf>, trusted_public_key: Option<String>) -> Self {
        Self {
            cache_dir: cache_dir.into(),
            trusted_public_keys: trusted_public_key.into_iter().collect(),
        }
    }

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

    pub fn default_trusted(cache_dir: impl Into<PathBuf>) -> Self {
        Self::with_keys(cache_dir, TRUSTED_CATALOG_PUBKEYS.iter().copied())
    }

    pub fn trusted_public_keys(&self) -> &[String] {
        &self.trusted_public_keys
    }

    /// Load the freshest trustworthy catalog from a single optional remote URL. Never fails.
    pub async fn load(&self, client: &reqwest::Client, url: Option<&str>) -> LoadedCatalog {
        let urls: Vec<&str> = url.into_iter().collect();
        self.load_from_urls(client, &urls).await
    }

    /// Load from an ordered list of static catalog mirrors (multi-active static failover).
    pub async fn load_from_urls(&self, client: &reqwest::Client, urls: &[&str]) -> LoadedCatalog {
        self.load_from_urls_at(client, urls, &current_rfc3339_utc())
            .await
    }

    async fn load_from_urls_at(
        &self,
        client: &reqwest::Client,
        urls: &[&str],
        now_utc: &str,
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
        let now_owned = now_utc.to_string();
        let cached = match tokio::task::spawn_blocking(move || {
            let refs: Vec<&str> = keys_owned.iter().map(String::as_str).collect();
            let c = read_cache_sync(&cache_dir, &refs)?;
            if let Some(ref cat) = c {
                check_not_expired(cat, &now_owned)?;
            }
            Ok::<_, CatalogError>(c)
        })
        .await
        {
            Ok(Ok(c)) => c,
            Ok(Err(e)) => {
                if cache_paths_for(&self.cache_dir).0.exists() {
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

        if !urls.is_empty() {
            let keys_refs: Vec<&str> = self
                .trusted_public_keys
                .iter()
                .map(String::as_str)
                .collect();
            let mut last_err: Option<CatalogError> = None;
            let mut fetched = None;
            for &json_url in urls {
                let sig_url = format!("{json_url}.minisig");
                match fetch_signed_pair(client, json_url, &sig_url, &keys_refs, now_utc).await {
                    Ok(ok) => {
                        fetched = Some(ok);
                        break;
                    }
                    Err(e) => last_err = Some(e),
                }
            }
            match fetched {
                Some((cat, json, sig)) if cat.generated_at > floor => {
                    let cache_dir = self.cache_dir.clone();
                    match tokio::task::spawn_blocking(move || {
                        write_cache_sync(&cache_dir, &json, &sig)
                    })
                    .await
                    {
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
                Some((cat, _, _)) if cat.generated_at == floor => {}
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
    now_utc: &str,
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
    check_not_expired(&cat, now_utc)?;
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
            Some("goforlinux catalog test"),
            None,
        )
        .unwrap()
        .into_string()
    }

    #[test]
    fn bundled_catalog_loads_and_verifies_against_trusted_pubkeys() {
        assert_eq!(PRIMARY_CATALOG_PUBKEY.len(), 56);
        assert_eq!(BACKUP_CATALOG_PUBKEY.len(), 56);
        assert_ne!(PRIMARY_CATALOG_PUBKEY, BACKUP_CATALOG_PUBKEY);

        let c = bundled_catalog();
        assert_eq!(c.distros.len(), 1);
        assert_eq!(c.distros[0].id, "ubuntu-26.04-lts-desktop");
        assert!(c.expires_at.is_some());

        let verified = verify_and_parse_any(
            BUNDLED_CATALOG_JSON.as_bytes(),
            BUNDLED_CATALOG_MINISIG,
            TRUSTED_CATALOG_PUBKEYS,
        )
        .expect("bundled catalog + minisig must verify");
        assert_eq!(verified, c);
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
    async fn anti_freeze_rejects_expired_remote_catalog() {
        let kp = gen_keypair();
        let mut expired: RemoteCatalog = serde_json::from_str(BUNDLED_CATALOG_JSON).unwrap();
        expired.generated_at = "2027-01-01T00:00:00Z".into();
        expired.expires_at = Some("2027-02-01T00:00:00Z".into());
        let json = serde_json::to_string_pretty(&expired).unwrap();
        let sig = sign_bytes(&kp, json.as_bytes());

        let server = MockServer::start([
            ("/catalog.v1.json", Route::ok(json)),
            ("/catalog.v1.json.minisig", Route::ok(sig)),
        ])
        .await;
        let dir = tempfile::tempdir().unwrap();
        let store = CatalogStore::new(dir.path(), Some(kp.pk.to_base64()));
        let loaded = store
            .load_from_urls_at(
                &reqwest::Client::new(),
                &[&server.url("/catalog.v1.json")],
                "2027-03-01T00:00:00Z",
            )
            .await;
        assert_eq!(loaded.source, CatalogSource::Bundled);
        assert!(
            loaded.warnings.iter().any(|w| w.contains("expired")),
            "{:?}",
            loaded.warnings
        );
    }

    #[tokio::test]
    async fn key_rotation_and_rollback_protection() {
        let key1 = gen_keypair();
        let key2 = gen_keypair();
        let mut newer: RemoteCatalog = serde_json::from_str(BUNDLED_CATALOG_JSON).unwrap();
        newer.generated_at = "2099-06-01T00:00:00Z".into();
        newer.expires_at = Some("2099-12-01T00:00:00Z".into());
        let newer_json = serde_json::to_string_pretty(&newer).unwrap();
        let sig2 = sign_bytes(&key2, newer_json.as_bytes());

        let server = MockServer::start([
            ("/catalog.v1.json", Route::ok(newer_json)),
            ("/catalog.v1.json.minisig", Route::ok(sig2)),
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
        assert_eq!(loaded.source, CatalogSource::Remote);
        assert_eq!(loaded.catalog.generated_at, "2099-06-01T00:00:00Z");
    }
}
