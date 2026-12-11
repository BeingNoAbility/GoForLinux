//! Downloader behaviour against local mock mirrors.

use std::time::Duration;

use gfl_download::{
    DownloadEvent, DownloadOptions, download_iso_with_fallback, resolve_expected_sha256,
    sha256_file,
};
use gfl_schema::IsoSpec;
use gfl_testkit::{MockServer, Route};
use sha2::{Digest, Sha256};

fn payload(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i * 31 % 251) as u8).collect()
}

fn spec(len: usize, checksum_url: String) -> IsoSpec {
    IsoSpec {
        filename: "test.iso".into(),
        size_bytes: len as u64,
        sha256: None,
        checksum_url,
        relative_path: "releases/test.iso".into(),
    }
}

fn sha(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}

fn fast_opts() -> DownloadOptions {
    DownloadOptions {
        stall_timeout: Duration::from_millis(400),
        min_speed_bps: 1,
        attempts_per_mirror: 1,
    }
}

#[tokio::test]
async fn stalled_mirror_resumes_on_next_mirror() {
    let data = payload(300_000);
    let stalling = MockServer::start([(
        "/a/releases/test.iso",
        Route::ok(data.clone()).stall_after(100_000),
    )])
    .await;
    let good = MockServer::start([("/b/releases/test.iso", Route::ok(data.clone()))]).await;
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("out/test.iso");
    let mut events = Vec::new();

    let path = download_iso_with_fallback(
        &reqwest::Client::new(),
        &spec(data.len(), String::new()),
        &[stalling.url("/a"), good.url("/b")],
        &dest,
        &sha(&data),
        &fast_opts(),
        |e| events.push(e),
    )
    .await
    .expect("download succeeds via second mirror");

    assert_eq!(std::fs::read(&path).unwrap(), data);
    assert!(!dir.path().join("out/test.iso.part").exists());
    // The second mirror was asked to resume, not to start over.
    let ranges = good.ranges();
    let resumed_from = ranges[0].1.as_deref().expect("Range header sent");
    let start: u64 = resumed_from
        .trim_start_matches("bytes=")
        .trim_end_matches('-')
        .parse()
        .unwrap();
    assert!(start >= 4096, "resumed from {start}");
    assert!(events.iter().any(
        |e| matches!(e, DownloadEvent::MirrorFailed { reason, .. } if reason.contains("stalled"))
    ));
    assert!(
        events
            .iter()
            .any(|e| matches!(e, DownloadEvent::Verified { .. }))
    );
}

#[tokio::test]
async fn corrupt_mirror_is_discarded_and_next_mirror_restarts() {
    let data = payload(50_000);
    let mut bad = data.clone();
    bad[1234] ^= 0xFF;
    let evil = MockServer::start([("/releases/test.iso", Route::ok(bad))]).await;
    let good = MockServer::start([("/releases/test.iso", Route::ok(data.clone()))]).await;
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("test.iso");
    let mut events = Vec::new();

    download_iso_with_fallback(
        &reqwest::Client::new(),
        &spec(data.len(), String::new()),
        &[evil.base(), good.base()],
        &dest,
        &sha(&data),
        &fast_opts(),
        |e| events.push(e),
    )
    .await
    .unwrap();

    assert_eq!(sha256_file(&dest).unwrap(), sha(&data));
    assert_eq!(
        good.ranges()[0].1,
        None,
        "after a mismatch the next mirror starts from zero"
    );
    assert!(events.iter().any(
        |e| matches!(e, DownloadEvent::MirrorFailed { reason, .. } if reason.contains("checksum"))
    ));
}

#[tokio::test]
async fn all_mirrors_failing_leaves_no_final_file() {
    let data = payload(10_000);
    let dead = MockServer::start([("/releases/test.iso", Route::status(500))]).await;
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("test.iso");
    let err = download_iso_with_fallback(
        &reqwest::Client::new(),
        &spec(data.len(), String::new()),
        &[dead.base(), "http://127.0.0.1:9".into()],
        &dest,
        &sha(&data),
        &fast_opts(),
        |_| {},
    )
    .await
    .unwrap_err();
    assert!(err.to_string().contains("HTTP 500"), "{err}");
    assert!(!dest.exists());
}

#[tokio::test]
async fn server_ignoring_range_restarts_cleanly() {
    let data = payload(80_000);
    let stalling = MockServer::start([(
        "/releases/test.iso",
        Route::ok(data.clone()).stall_after(20_000),
    )])
    .await;
    let no_range = MockServer::start([(
        "/releases/test.iso",
        Route::ok(data.clone()).without_range(),
    )])
    .await;
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("test.iso");
    download_iso_with_fallback(
        &reqwest::Client::new(),
        &spec(data.len(), String::new()),
        &[stalling.base(), no_range.base()],
        &dest,
        &sha(&data),
        &fast_opts(),
        |_| {},
    )
    .await
    .unwrap();
    assert_eq!(std::fs::read(&dest).unwrap(), data);
}

#[tokio::test]
async fn expected_hash_comes_from_official_checksum_file() {
    let data = payload(1000);
    let sums = format!("{}  test.iso\n{}  other.iso\n", sha(&data), sha(b"x"));
    let official = MockServer::start([("/SHA256SUMS", Route::ok(sums))]).await;
    let iso = spec(data.len(), official.url("/SHA256SUMS"));
    assert_eq!(
        resolve_expected_sha256(&reqwest::Client::new(), &iso)
            .await
            .unwrap(),
        sha(&data)
    );

    let mut pinned = iso.clone();
    pinned.sha256 = Some(sha(b"pinned").to_uppercase());
    assert_eq!(
        resolve_expected_sha256(&reqwest::Client::new(), &pinned)
            .await
            .unwrap(),
        sha(b"pinned")
    );
}
