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
        ..DownloadOptions::default()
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
async fn captive_portal_200_does_not_clobber_partial_progress() {
    let data = payload(120_000);
    let stalling = MockServer::start([(
        "/releases/test.iso",
        Route::ok(data.clone()).stall_after(40_000),
    )])
    .await;
    // A captive portal or broken CDN ignores `Range` and replies HTTP 200 with a tiny HTML page.
    let captive_portal = MockServer::start([(
        "/releases/test.iso",
        Route::ok(b"<html>Please sign in to Wi-Fi</html>".to_vec()).without_range(),
    )])
    .await;
    let good = MockServer::start([("/releases/test.iso", Route::ok(data.clone()))]).await;

    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("test.iso");
    download_iso_with_fallback(
        &reqwest::Client::new(),
        &spec(data.len(), String::new()),
        &[stalling.base(), captive_portal.base(), good.base()],
        &dest,
        &sha(&data),
        &fast_opts(),
        |_| {},
    )
    .await
    .expect("captive portal 200 skipped without truncating .part");

    assert_eq!(std::fs::read(&dest).unwrap(), data);
    let ranges = good.ranges();
    let resumed = ranges[0]
        .1
        .as_deref()
        .expect("third mirror resumed intact .part");
    let start: u64 = resumed
        .trim_start_matches("bytes=")
        .trim_end_matches('-')
        .parse()
        .unwrap();
    assert!(
        start >= 4096,
        "partial progress was preserved across short 200 response ({start})"
    );
}

#[tokio::test]
async fn reuses_already_verified_cached_iso_and_recovers_from_http_416() {
    let data = payload(60_000);
    let expected = sha(&data);
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("test.iso");
    std::fs::write(&dest, &data).unwrap();

    // Dead mirror proves no network download occurs when `dest` already passes SHA-256.
    let mut cached_events = Vec::new();
    let cached = download_iso_with_fallback(
        &reqwest::Client::new(),
        &spec(data.len(), String::new()),
        &["http://127.0.0.1:9".into()],
        &dest,
        &expected,
        &fast_opts(),
        |e| cached_events.push(e),
    )
    .await
    .expect("cached verified ISO reused");
    assert_eq!(cached, dest);
    assert!(
        cached_events
            .iter()
            .any(|e| matches!(e, DownloadEvent::Verified { .. }))
    );

    // Now simulate a stale `.part` file where the first mirror returns HTTP 416:
    // `.part` must be discarded and the second mirror must start cleanly from offset 0.
    std::fs::remove_file(&dest).unwrap();
    std::fs::write(dir.path().join("test.iso.part"), b"stale-partial-bytes").unwrap();
    let m416 = MockServer::start([("/releases/test.iso", Route::status(416))]).await;
    let good = MockServer::start([("/releases/test.iso", Route::ok(data.clone()))]).await;
    download_iso_with_fallback(
        &reqwest::Client::new(),
        &spec(data.len(), String::new()),
        &[m416.base(), good.base()],
        &dest,
        &expected,
        &fast_opts(),
        |_| {},
    )
    .await
    .expect("416 clears stale .part and downloads cleanly");
    assert_eq!(std::fs::read(&dest).unwrap(), data);
    assert_eq!(good.ranges()[0].1, None);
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

#[tokio::test]
async fn cancellation_aborts_promptly_and_preserves_partial_file_for_resume() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    let data = payload(320_000);
    let stalling = MockServer::start([(
        "/releases/test.iso",
        Route::ok(data.clone()).stall_after(120_000),
    )])
    .await;
    let good = MockServer::start([("/releases/test.iso", Route::ok(data.clone()))]).await;

    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("cancel-resume.iso");
    let cancel_flag = Arc::new(AtomicBool::new(false));
    let cancel_trigger = cancel_flag.clone();

    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(180)).await;
        cancel_trigger.store(true, Ordering::SeqCst);
    });

    // Long stall_timeout (10s) proves cancellation wakes within ~150ms instead of waiting 10s.
    let slow_opts = DownloadOptions {
        stall_timeout: Duration::from_secs(10),
        min_speed_bps: 1,
        attempts_per_mirror: 1,
        ..DownloadOptions::default()
    };
    let started = std::time::Instant::now();
    let iso_spec = spec(data.len(), String::new());
    let mirror_bases = [stalling.base()];
    let expected_sha = sha(&data);
    let err = gfl_download::download_iso_with_fallback_cancellable(
        &reqwest::Client::new(),
        &gfl_download::MirrorDownloadRequest {
            iso: &iso_spec,
            mirror_bases: &mirror_bases,
            dest: &dest,
            expected_sha256: &expected_sha,
            opts: &slow_opts,
            cancel_flag: Some(cancel_flag),
        },
        |_| {},
    )
    .await
    .unwrap_err();
    assert!(matches!(err, gfl_download::DownloadError::Cancelled));
    assert!(started.elapsed() < Duration::from_secs(2));

    let part_path = dir.path().join("cancel-resume.iso.part");
    assert!(
        part_path.exists() && std::fs::metadata(&part_path).unwrap().len() >= 4096,
        ".part file must be preserved on disk after user cancellation"
    );

    // Resuming later against a working mirror sends HTTP Range and completes cleanly.
    let mut saw_progress = false;
    download_iso_with_fallback(
        &reqwest::Client::new(),
        &spec(data.len(), String::new()),
        &[good.base()],
        &dest,
        &sha(&data),
        &fast_opts(),
        |ev| {
            if let DownloadEvent::Progress {
                downloaded, total, ..
            } = ev
                && downloaded == total
            {
                saw_progress = true;
            }
        },
    )
    .await
    .expect("resumes partial download after cancellation");
    assert!(saw_progress);
    assert!(good.ranges()[0].1.is_some());
    assert_eq!(std::fs::read(&dest).unwrap(), data);
}
