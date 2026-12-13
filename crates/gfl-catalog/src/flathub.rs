//! Minimal client for Flathub's public API (`https://flathub.org/api/v2`).
//!
//! GoForLinux never hosts or repackages apps: the wizard browses Flathub directly and only
//! records app ids; installation happens on the target machine from Flathub (or a mirror).

use serde::{Deserialize, Serialize};

use crate::{CatalogError, MAX_METADATA_BYTES, read_bounded_bytes};

pub const DEFAULT_API_BASE: &str = "https://flathub.org/api/v2";

/// Compact app card for the wizard's store grid.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FlathubAppCard {
    pub app_id: String,
    pub name: String,
    pub summary: String,
    pub icon_url: Option<String>,
    pub category: Option<String>,
    pub developer: Option<String>,
    pub verified: bool,
    pub installs_last_month: Option<u64>,
    pub is_free_license: Option<bool>,
}

#[derive(Debug, Deserialize)]
struct Hits {
    #[serde(default)]
    hits: Vec<RawHit>,
}

#[derive(Debug, Deserialize)]
struct RawHit {
    app_id: Option<String>,
    name: Option<String>,
    summary: Option<String>,
    icon: Option<String>,
    main_categories: Option<serde_json::Value>,
    developer_name: Option<String>,
    verification_verified: Option<bool>,
    installs_last_month: Option<u64>,
    is_free_license: Option<bool>,
}

impl RawHit {
    fn into_card(self) -> Option<FlathubAppCard> {
        let app_id = self.app_id?;
        if !gfl_schema::is_valid_flatpak_id(&app_id) {
            return None;
        }
        let category = match self.main_categories {
            Some(serde_json::Value::String(s)) => Some(s),
            Some(serde_json::Value::Array(a)) => {
                a.first().and_then(|v| v.as_str()).map(str::to_string)
            }
            _ => None,
        };
        Some(FlathubAppCard {
            name: self.name.unwrap_or_else(|| app_id.clone()),
            app_id,
            summary: self.summary.unwrap_or_default(),
            icon_url: self
                .icon
                .filter(|u| u.starts_with("https://") && gfl_schema::is_safe_url(u)),
            category,
            developer: self.developer_name,
            verified: self.verification_verified.unwrap_or(false),
            installs_last_month: self.installs_last_month,
            is_free_license: self.is_free_license,
        })
    }
}

pub struct FlathubClient {
    client: reqwest::Client,
    api_base: String,
}

impl FlathubClient {
    pub fn new(client: reqwest::Client) -> Self {
        Self::with_base(client, DEFAULT_API_BASE)
    }

    pub fn with_base(client: reqwest::Client, api_base: impl Into<String>) -> Self {
        Self {
            client,
            api_base: api_base.into().trim_end_matches('/').to_string(),
        }
    }

    /// Full-text search (`POST /search`).
    pub async fn search(
        &self,
        query: &str,
        limit: usize,
    ) -> Result<Vec<FlathubAppCard>, CatalogError> {
        let body = serde_json::json!({ "query": query, "hits_per_page": limit.clamp(1, 100) });
        let resp = self
            .client
            .post(format!("{}/search", self.api_base))
            .json(&body)
            .timeout(std::time::Duration::from_secs(10))
            .send()
            .await
            .map_err(|e| CatalogError::Network(e.to_string()))?;
        Self::parse(resp, limit).await
    }

    /// Most popular apps (`GET /collection/popular`).
    pub async fn popular(&self, limit: usize) -> Result<Vec<FlathubAppCard>, CatalogError> {
        let resp = self
            .client
            .get(format!(
                "{}/collection/popular?page=1&per_page={}",
                self.api_base,
                limit.clamp(1, 100)
            ))
            .timeout(std::time::Duration::from_secs(10))
            .send()
            .await
            .map_err(|e| CatalogError::Network(e.to_string()))?;
        Self::parse(resp, limit).await
    }

    async fn parse(
        resp: reqwest::Response,
        limit: usize,
    ) -> Result<Vec<FlathubAppCard>, CatalogError> {
        if !resp.status().is_success() {
            return Err(CatalogError::Network(format!(
                "Flathub API HTTP {}",
                resp.status().as_u16()
            )));
        }
        let bytes = read_bounded_bytes(resp, MAX_METADATA_BYTES).await?;
        let hits: Hits = serde_json::from_slice(&bytes)?;
        Ok(hits
            .hits
            .into_iter()
            .filter_map(RawHit::into_card)
            .take(limit)
            .collect())
    }
}
