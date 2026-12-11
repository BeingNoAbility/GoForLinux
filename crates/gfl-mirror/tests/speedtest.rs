//! Speed-test behaviour against a local mock server (deterministic, offline).

use std::time::Duration;

use gfl_mirror::{ProbeConfig, build_client, rank_pool};
use gfl_schema::{MirrorEntry, MirrorPool, PoolKind};
use gfl_testkit::{MockServer, Route};

fn entry(id: &str, base: String, regions: &[&str], official: bool) -> MirrorEntry {
    MirrorEntry {
        id: id.into(),
        name: id.into(),
        regions: regions.iter().map(|s| s.to_string()).collect(),
        base_url: base,
        official,
    }
}

#[tokio::test]
async fn ranks_fast_first_drops_dead_and_keeps_official() {
    let sample = vec![7u8; 256 * 1024];
    let fast = MockServer::start([("/repo/probe.bin", Route::ok(sample.clone()))]).await;
    let slow = MockServer::start([(
        "/repo/probe.bin",
        Route::ok(sample.clone())
            .with_delay(Duration::from_millis(150))
            .throttled(400_000),
    )])
    .await;
    let dead = MockServer::start([("/repo/probe.bin", Route::status(503))]).await;
    let hung = MockServer::start([(
        "/repo/probe.bin",
        Route::ok(sample.clone()).with_delay(Duration::from_secs(10)),
    )])
    .await;
    let official = MockServer::start([(
        "/repo/probe.bin",
        Route::ok(sample.clone())
            .with_delay(Duration::from_millis(250))
            .throttled(200_000),
    )])
    .await;

    let pool = MirrorPool {
        kind: PoolKind::Apt,
        probe_path: "probe.bin".into(),
        mirrors: vec![
            entry("official", official.url("/repo"), &["global"], true),
            entry("slow", slow.url("/repo"), &["eu"], false),
            entry("dead", dead.url("/repo"), &["eu"], false),
            entry("hung", hung.url("/repo"), &["eu"], false),
            entry("fast", fast.url("/repo"), &["eu"], false),
            entry("far-away", fast.url("/elsewhere"), &["cn"], false),
        ],
    };
    let cfg = ProbeConfig {
        timeout: Duration::from_millis(1500),
        top_n: 2,
        ..Default::default()
    };
    let tags = vec!["eu".to_string(), "global".to_string()];
    let report = rank_pool(&build_client(), "test", &pool, None, &tags, &cfg).await;

    // Region filter: the `cn` mirror is never probed for an EU user.
    assert!(report.results.iter().all(|r| r.mirror_id != "far-away"));
    assert_eq!(report.results.len(), 5);

    let ids: Vec<_> = report
        .results
        .iter()
        .map(|r| (r.mirror_id.as_str(), r.reachable))
        .collect();
    assert_eq!(ids[0], ("fast", true), "{ids:?}");
    let dead_r = report
        .results
        .iter()
        .find(|r| r.mirror_id == "dead")
        .unwrap();
    assert!(!dead_r.reachable);
    assert_eq!(dead_r.http_status, Some(503));
    let hung_r = report
        .results
        .iter()
        .find(|r| r.mirror_id == "hung")
        .unwrap();
    assert!(!hung_r.reachable);
    assert!(hung_r.error.as_deref().unwrap().contains("timed out"));

    // top_n = 2 reachable mirrors + official appended if it did not make the cut.
    assert_eq!(report.ordered_fallback_urls[0], fast.url("/repo"));
    assert_eq!(
        report.ordered_fallback_urls.last().unwrap(),
        &official.url("/repo")
    );
    assert!(report.ordered_fallback_urls.len() <= 3);
    assert!(!report.ordered_fallback_urls.contains(&dead.url("/repo")));
}

#[tokio::test]
async fn offline_falls_back_to_catalog_order() {
    let dead = MockServer::start([]).await; // every path 404
    let pool = MirrorPool {
        kind: PoolKind::Flathub,
        probe_path: "summary.idx".into(),
        mirrors: vec![
            entry("official", dead.url("/official"), &["global"], true),
            entry("regional", dead.url("/regional"), &["cn"], false),
        ],
    };
    let tags = vec!["cn".to_string(), "global".to_string()];
    let report = rank_pool(
        &build_client(),
        "flathub",
        &pool,
        None,
        &tags,
        &ProbeConfig::default(),
    )
    .await;
    assert!(report.results.iter().all(|r| !r.reachable));
    assert_eq!(
        report.ordered_fallback_urls,
        vec![dead.url("/regional"), dead.url("/official")]
    );
}
