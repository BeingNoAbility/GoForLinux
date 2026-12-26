//! Signed catalog loading and Flathub client tests (offline, mock server).

use std::io::Cursor;

use gfl_catalog::flathub::FlathubClient;
use gfl_catalog::{BUNDLED_CATALOG_JSON, CatalogSource, CatalogStore, verify_and_parse};
use gfl_testkit::{MockServer, Route};
use minisign::{KeyAlgorithm, KeyPair};

fn keypair() -> KeyPair {
    KeyPair::generate_unencrypted_keypair(KeyAlgorithm::Ed25519).unwrap()
}

fn sign(kp: &KeyPair, data: &[u8]) -> String {
    minisign::sign(
        Some(&kp.pk),
        &kp.sk,
        Cursor::new(data),
        Some("goforlinux catalog"),
        None,
    )
    .unwrap()
    .into_string()
}

fn newer_catalog_json() -> String {
    let mut cat: gfl_schema::RemoteCatalog = serde_json::from_str(BUNDLED_CATALOG_JSON).unwrap();
    cat.generated_at = "2099-01-01T00:00:00Z".into();
    cat.expires_at = Some("2099-07-01T00:00:00Z".into());
    serde_json::to_string_pretty(&cat).unwrap()
}

fn older_catalog_json() -> String {
    BUNDLED_CATALOG_JSON.replace(
        &gfl_catalog::bundled_catalog().generated_at,
        "2020-01-01T00:00:00Z",
    )
}

#[test]
fn signature_accepts_valid_and_rejects_tampered() {
    let kp = keypair();
    let pk = kp.pk.to_base64();
    let json = newer_catalog_json();
    let sig = sign(&kp, json.as_bytes());
    assert!(verify_and_parse(json.as_bytes(), &sig, &pk).is_ok());

    let tampered = json.replace("https://releases.ubuntu.com", "https://evil.example");
    assert!(
        verify_and_parse(tampered.as_bytes(), &sig, &pk).is_err(),
        "tampered JSON must fail"
    );

    let other = keypair();
    assert!(
        verify_and_parse(json.as_bytes(), &sig, &other.pk.to_base64()).is_err(),
        "foreign key must fail"
    );
}

#[tokio::test]
async fn store_prefers_verified_remote_then_cache_then_bundled() {
    let kp = keypair();
    let pk = kp.pk.to_base64();
    let json = newer_catalog_json();
    let sig = sign(&kp, json.as_bytes());
    let server = MockServer::start([
        ("/catalog.v1.json", Route::ok(json.clone())),
        ("/catalog.v1.json.minisig", Route::ok(sig.clone())),
    ])
    .await;
    let dir = tempfile::tempdir().unwrap();
    let store = CatalogStore::new(dir.path(), Some(pk.clone()));
    let client = reqwest::Client::new();

    // 1) Remote, verified → used and cached.
    let loaded = store
        .load(&client, Some(&server.url("/catalog.v1.json")))
        .await;
    assert_eq!(
        loaded.source,
        CatalogSource::Remote,
        "{:?}",
        loaded.warnings
    );
    assert_eq!(loaded.catalog.generated_at, "2099-01-01T00:00:00Z");
    assert!(dir.path().join("catalog.v1.json.minisig").exists());

    // 2) Remote tampered → rejected; verified cache wins.
    server.set_route(
        "/catalog.v1.json",
        Route::ok(json.replace("Ubuntu", "Evil")),
    );
    let loaded = store
        .load(&client, Some(&server.url("/catalog.v1.json")))
        .await;
    assert_eq!(loaded.source, CatalogSource::Cache);
    assert!(
        loaded.warnings.iter().any(|w| w.contains("signature")),
        "{:?}",
        loaded.warnings
    );

    // 3) Cache tampered on disk → ignored; bundled wins (remote still bad).
    std::fs::write(
        dir.path().join("catalog.v1.json"),
        json.replace("Ubuntu", "Evil"),
    )
    .unwrap();
    let loaded = store
        .load(&client, Some(&server.url("/catalog.v1.json")))
        .await;
    assert_eq!(loaded.source, CatalogSource::Bundled);
}

#[tokio::test]
async fn rollback_to_older_signed_catalog_is_refused() {
    let kp = keypair();
    let json = older_catalog_json();
    let sig = sign(&kp, json.as_bytes());
    let server = MockServer::start([
        ("/c.json", Route::ok(json)),
        ("/c.json.minisig", Route::ok(sig)),
    ])
    .await;
    let dir = tempfile::tempdir().unwrap();
    let store = CatalogStore::new(dir.path(), Some(kp.pk.to_base64()));
    let loaded = store
        .load(&reqwest::Client::new(), Some(&server.url("/c.json")))
        .await;
    assert_eq!(loaded.source, CatalogSource::Bundled);
    assert!(
        loaded.warnings.iter().any(|w| w.contains("rollback")),
        "{:?}",
        loaded.warnings
    );
}

#[tokio::test]
async fn no_key_means_bundled_only() {
    let dir = tempfile::tempdir().unwrap();
    let store = CatalogStore::new(dir.path(), None);
    let loaded = store
        .load(&reqwest::Client::new(), Some("http://127.0.0.1:9/never"))
        .await;
    assert_eq!(loaded.source, CatalogSource::Bundled);
}

#[tokio::test]
async fn flathub_search_parses_and_filters_cards() {
    let body = r#"{"hits":[
        {"app_id":"com.discordapp.Discord","name":"Discord","summary":"Talk, play, hang out",
         "icon":"https://dl.flathub.org/media/x","main_categories":"network","developer_name":"Discord Inc.",
         "verification_verified":true,"installs_last_month":150778,"is_free_license":false},
        {"app_id":"bad id; rm -rf","name":"Evil"},
        {"app_id":"org.videolan.VLC","name":"VLC","summary":"Media player","icon":"http://insecure/icon",
         "main_categories":["audiovideo"]}
    ],"query":"x"}"#;
    let server = MockServer::start([
        ("/api/v2/search", Route::ok(body)),
        ("/api/v2/collection/popular", Route::ok(body)),
    ])
    .await;
    let fh = FlathubClient::with_base(reqwest::Client::new(), server.url("/api/v2"));

    let cards = fh.search("discord", 10).await.unwrap();
    assert_eq!(cards.len(), 2, "invalid ids are dropped");
    assert_eq!(cards[0].app_id, "com.discordapp.Discord");
    assert!(cards[0].verified);
    assert_eq!(cards[0].category.as_deref(), Some("network"));
    assert_eq!(cards[1].category.as_deref(), Some("audiovideo"));
    assert_eq!(cards[1].icon_url, None, "non-https icons are dropped");

    let sent = String::from_utf8(server.bodies("/api/v2/search")[0].clone()).unwrap();
    assert!(sent.contains("\"query\":\"discord\""), "{sent}");

    assert_eq!(fh.popular(1).await.unwrap().len(), 1);
}
