//! # gfl-catalog
//!
//! - [`CatalogStore`]: loads `catalog.v1.json` from a remote URL **only if** its Minisign
//!   signature verifies against a pinned public key; otherwise falls back to the last
//!   verified cache, then to the catalog bundled into the binary at build time.
//! - [`flathub`]: a small client for Flathub's public API (search / popular apps), so the
//!   wizard can offer the whole Flathub store without GoForLinux hosting any software.

pub mod flathub;

use std::path::{Path, PathBuf};

use gfl_schema::{RemoteCatalog, SCHEMA_VERSION};
use thiserror::Error;

/// The catalog shipped inside the binary (always available, even fully offline).
pub const BUNDLED_CATALOG_JSON: &str = include_str!("../../../catalog/catalog.v1.json");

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
    let cat: RemoteCatalog =
        serde_json::from_str(BUNDLED_CATALOG_JSON).expect("bundled catalog is valid JSON");
    cat.validate().expect("bundled catalog is consistent");
    cat
}

/// Verify `json` against a Minisign signature and a base64 public key, then parse it.
pub fn verify_and_parse(
    json: &[u8],
    signature: &str,
    public_key_b64: &str,
) -> Result<RemoteCatalog, CatalogError> {
    let pk = minisign_verify::PublicKey::from_base64(public_key_b64)
        .map_err(|e| CatalogError::Signature(format!("bad public key: {e}")))?;
    let sig = minisign_verify::Signature::decode(signature)
        .map_err(|e| CatalogError::Signature(format!("bad signature: {e}")))?;
    pk.verify(json, &sig, false)
        .map_err(|e| CatalogError::Signature(e.to_string()))?;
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
    /// Pinned Minisign public key (base64). `None` disables remote updates entirely.
    trusted_public_key: Option<String>,
}

impl CatalogStore {
    pub fn new(cache_dir: impl Into<PathBuf>, trusted_public_key: Option<String>) -> Self {
        Self {
            cache_dir: cache_dir.into(),
            trusted_public_key,
        }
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
        let bundled = bundled_catalog();
        let mut warnings = Vec::new();

        let Some(pk) = self.trusted_public_key.as_deref() else {
            return LoadedCatalog {
                catalog: bundled,
                source: CatalogSource::Bundled,
                warnings: vec![
                    "no trusted catalog key configured; using the bundled catalog".into(),
                ],
            };
        };

        let cached = match self.read_cache(pk) {
            Ok(c) => c,
            Err(e) => {
                if self.cache_paths().0.exists() {
                    warnings.push(format!("ignoring cached catalog: {e}"));
                }
                None
            }
        };
        let floor = newest(&bundled, cached.as_ref()).generated_at.clone();

        if let Some(url) = url {
            match fetch_signed(client, url, pk).await {
                Ok((cat, json, sig)) if cat.generated_at >= floor => {
                    if let Err(e) = self.write_cache(&json, &sig) {
                        warnings.push(format!("could not cache catalog: {e}"));
                    }
                    return LoadedCatalog {
                        catalog: cat,
                        source: CatalogSource::Remote,
                        warnings,
                    };
                }
                Ok((cat, _, _)) => warnings.push(format!(
                    "remote catalog ({}) is older than local ({floor}); ignored (rollback protection)",
                    cat.generated_at
                )),
                Err(e) => warnings.push(format!("remote catalog unavailable: {e}")),
            }
        }

        match cached {
            Some(c) if c.generated_at >= bundled.generated_at => LoadedCatalog {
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

    fn read_cache(&self, pk: &str) -> Result<Option<RemoteCatalog>, CatalogError> {
        let (json_p, sig_p) = self.cache_paths();
        if !json_p.exists() || !sig_p.exists() {
            return Ok(None);
        }
        let json = std::fs::read(&json_p)?;
        let sig = std::fs::read_to_string(&sig_p)?;
        // The cache is re-verified on every load: a tampered cache is as bad as a tampered CDN.
        verify_and_parse(&json, &sig, pk).map(Some)
    }

    fn write_cache(&self, json: &[u8], sig: &str) -> Result<(), CatalogError> {
        std::fs::create_dir_all(&self.cache_dir)?;
        let (json_p, sig_p) = self.cache_paths();
        atomic_write(&json_p, json)?;
        atomic_write(&sig_p, sig.as_bytes())?;
        Ok(())
    }
}

fn newest<'a>(a: &'a RemoteCatalog, b: Option<&'a RemoteCatalog>) -> &'a RemoteCatalog {
    match b {
        Some(b) if b.generated_at > a.generated_at => b,
        _ => a,
    }
}

fn atomic_write(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, data)?;
    std::fs::rename(&tmp, path)
}

async fn fetch_signed(
    client: &reqwest::Client,
    url: &str,
    pk: &str,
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
        resp.bytes()
            .await
            .map(|b| b.to_vec())
            .map_err(|e| CatalogError::Network(e.to_string()))
    };
    let json = get(url.to_string()).await?;
    let sig_bytes = get(format!("{url}.minisig")).await?;
    let sig = String::from_utf8(sig_bytes)
        .map_err(|_| CatalogError::Signature("signature is not UTF-8".into()))?;
    let cat = verify_and_parse(&json, &sig, pk)?;
    Ok((cat, json, sig))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_catalog_loads() {
        let c = bundled_catalog();
        assert!(c.distros.len() >= 2);
    }
}
