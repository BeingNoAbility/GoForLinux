use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Instant;

use gfl_schema::{TargetPlanMeta, TargetPlanSecrets};

use super::apps::setup_flatpak_base;
use super::ime::effective_flatpak_ids;
use super::ostree_http::LoopbackOstreeHttpServer;
use crate::sys::{
    AgentPaths, command_exists, probe_url, proxy_env_pairs, run_logged, write_file_mode,
};

pub(super) const FLATHUB_FLATPAKREPO: &str =
    include_str!("../../../gfl-adapter/assets/flathub.flatpakrepo");

pub(super) fn flatpak_installed(app_id: &str) -> bool {
    Command::new("flatpak")
        .args(["info", "--system", app_id])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

pub(super) fn all_flatpaks_installed(paths: &AgentPaths, meta: &TargetPlanMeta) -> bool {
    let ids = effective_flatpak_ids(paths, meta);
    if ids.is_empty() {
        return true;
    }
    if !command_exists("flatpak") {
        return false;
    }
    ids.iter().all(|id| flatpak_installed(id))
}

fn ensure_flathub_flatpakrepo(paths: &AgentPaths) -> PathBuf {
    let p = paths.lib_dir.join("flathub.flatpakrepo");
    if !p.is_file() {
        let _ = write_file_mode(&p, FLATHUB_FLATPAKREPO.as_bytes(), 0o644);
    }
    p
}

fn installed_freedesktop_branches() -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    if let Ok(out) = Command::new("flatpak")
        .args([
            "list",
            "--system",
            "--runtime",
            "--columns=application,branch",
        ])
        .output()
        && out.status.success()
    {
        for line in String::from_utf8_lossy(&out.stdout).lines() {
            let mut cols = line.split_whitespace();
            if cols.next() == Some("org.freedesktop.Platform")
                && let Some(br) = cols.next()
                && !br.is_empty()
            {
                set.insert(br.to_string());
            }
        }
    }
    set
}

fn apply_flatpak_gaming_overrides(
    paths: &AgentPaths,
    meta: &TargetPlanMeta,
    allow_online_install: bool,
) {
    if !command_exists("flatpak") {
        return;
    }
    let mut has_launcher = false;
    for launcher in [
        "com.valvesoftware.Steam",
        "com.heroicgameslauncher.hgl",
        "net.lutris.Lutris",
        "com.usebottles.bottles",
        "org.prismlauncher.PrismLauncher",
    ] {
        if flatpak_installed(launcher) {
            has_launcher = true;
            let _ = run_logged(
                paths,
                "flatpak",
                &[
                    "override",
                    "--system",
                    launcher,
                    "--filesystem=/mnt",
                    "--filesystem=/media",
                    "--filesystem=/run/media",
                    "--filesystem=xdg-config/MangoHud:ro",
                ],
                &[],
            );
        }
    }
    if flatpak_installed("net.davidotek.pupgui2") {
        let _ = run_logged(
            paths,
            "flatpak",
            &[
                "override",
                "--system",
                "net.davidotek.pupgui2",
                "--filesystem=xdg-data/Steam",
                "--filesystem=~/.steam",
                "--filesystem=~/.var/app/com.valvesoftware.Steam/data/Steam",
                "--filesystem=~/.var/app/com.heroicgameslauncher.hgl/config/heroic/tools",
                "--filesystem=xdg-data/lutris",
            ],
            &[],
        );
    }
    if allow_online_install && meta.gaming_ready && has_launcher {
        for br in installed_freedesktop_branches() {
            let _ = run_logged(
                paths,
                "flatpak",
                &[
                    "install",
                    "--system",
                    "-y",
                    "--noninteractive",
                    "flathub",
                    &format!("org.freedesktop.Platform.VulkanLayer.MangoHud//{br}"),
                ],
                &[],
            );
        }
    }
}

/// RAII guard that unconditionally restores the system `flathub` remote back to its online
/// HTTPS mirror and clears `--collection-id=` even on early return or error.
struct FlathubRemoteRestoreGuard<'a> {
    paths: &'a AgentPaths,
    restore_url: &'a str,
}

impl Drop for FlathubRemoteRestoreGuard<'_> {
    fn drop(&mut self) {
        let _ = run_logged(
            self.paths,
            "flatpak",
            &[
                "remote-modify",
                "--system",
                "--collection-id=",
                &format!("--url={}", self.restore_url),
                "flathub",
            ],
            &[],
        );
    }
}

/// Offline Flatpak sideload from `<GFLCACHE>/.ostree/repo` over an ephemeral loopback HTTP/1.1
/// server so `libostree` uses our Flathub `indexed-deltas` with full GPG signature verification
/// and zero external internet access.
///
/// **P0 Fix**: Always restores `--url=<online_mirror>` and clears `--collection-id=` via RAII guard
/// so future `flatpak update` calls against CN/global mirrors work cleanly.
pub(super) fn flatpak_offline_sideload(
    paths: &AgentPaths,
    meta: &TargetPlanMeta,
    cache_dir: &Path,
) -> bool {
    let ids = effective_flatpak_ids(paths, meta);
    if ids.is_empty() || paths.is_sandboxed() {
        return true;
    }
    if all_flatpaks_installed(paths, meta) {
        return true;
    }
    let repo_dir = cache_dir.join(".ostree/repo");
    if !repo_dir.join("summary.idx").is_file() || !command_exists("flatpak") {
        return false;
    }
    let Ok(http_server) = LoopbackOstreeHttpServer::start(&repo_dir) else {
        paths.log("failed to bind loopback HTTP server for offline Flatpak static-delta repo");
        return false;
    };
    let loopback_url = http_server.base_url();

    // Bypass any configured system proxy when talking to 127.0.0.1!
    let no_proxy_env: &[(&str, &str)] = &[
        ("HTTP_PROXY", ""),
        ("HTTPS_PROXY", ""),
        ("http_proxy", ""),
        ("https_proxy", ""),
        ("NO_PROXY", "127.0.0.1,localhost"),
        ("no_proxy", "127.0.0.1,localhost"),
    ];

    let repo_file = ensure_flathub_flatpakrepo(paths);
    if !run_logged(
        paths,
        "flatpak",
        &[
            "remote-add",
            "--system",
            "--if-not-exists",
            "flathub",
            &repo_file.to_string_lossy(),
        ],
        no_proxy_env,
    ) {
        return false;
    }
    let _ = run_logged(
        paths,
        "flatpak",
        &["remote-modify", "--system", "--enable", "flathub"],
        no_proxy_env,
    );
    let _ = run_logged(
        paths,
        "flatpak",
        &["remote-modify", "--system", "--no-filter", "flathub"],
        no_proxy_env,
    );

    let url_arg = format!("--url={loopback_url}");
    if !run_logged(
        paths,
        "flatpak",
        &[
            "remote-modify",
            "--system",
            "--collection-id=",
            &url_arg,
            "flathub",
        ],
        no_proxy_env,
    ) {
        return false;
    }

    let restore_url = meta
        .flathub_mirrors
        .first()
        .map(String::as_str)
        .unwrap_or("https://dl.flathub.org/repo");
    let _restore_guard = FlathubRemoteRestoreGuard { paths, restore_url };

    paths.log(&format!(
        "sideloading {} Flatpak app(s) offline via loopback static-delta mirror {} ({})",
        ids.len(),
        loopback_url,
        repo_dir.display()
    ));
    for id in &ids {
        if flatpak_installed(id) {
            paths.clear_failure(&format!("flatpak:{id}"));
            continue;
        }
        paths.progress(&format!("Installing pre-downloaded Flatpak offline: {id}"));
        if run_logged(
            paths,
            "flatpak",
            &[
                "install",
                "--system",
                "-y",
                "--noninteractive",
                "flathub",
                id,
            ],
            no_proxy_env,
        ) {
            paths.clear_failure(&format!("flatpak:{id}"));
            paths.mark_done("offline-cache-used");
        }
    }
    if meta.gaming_ready {
        for br in installed_freedesktop_branches() {
            let _ = run_logged(
                paths,
                "flatpak",
                &[
                    "install",
                    "--system",
                    "-y",
                    "--noninteractive",
                    "flathub",
                    &format!("org.freedesktop.Platform.VulkanLayer.MangoHud//{br}"),
                ],
                no_proxy_env,
            );
        }
    }

    drop(_restore_guard);
    drop(http_server);
    // Do NOT trigger online MangoHud downloads during the offline sideload stage.
    apply_flatpak_gaming_overrides(paths, meta, false);
    all_flatpaks_installed(paths, meta)
}

pub(super) fn flatpak_online_stage(
    paths: &AgentPaths,
    meta: &TargetPlanMeta,
    secrets: &TargetPlanSecrets,
    deadline: Instant,
) {
    let ids = effective_flatpak_ids(paths, meta);
    if ids.is_empty() || paths.is_sandboxed() {
        return;
    }
    if !command_exists("flatpak") {
        let _ = setup_flatpak_base(paths, meta);
    }
    if !command_exists("flatpak") {
        for id in &ids {
            paths.record_failure(&format!("flatpak:{id}"));
        }
        return;
    }

    let repo_file = ensure_flathub_flatpakrepo(paths);
    let envs = proxy_env_pairs(secrets);
    let env_refs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (*k, v.as_str())).collect();

    if !run_logged(
        paths,
        "flatpak",
        &[
            "remote-add",
            "--system",
            "--if-not-exists",
            "flathub",
            &repo_file.to_string_lossy(),
        ],
        &env_refs,
    ) {
        for id in &ids {
            paths.record_failure(&format!("flatpak:{id}"));
        }
        return;
    }
    let _ = run_logged(
        paths,
        "flatpak",
        &["remote-modify", "--system", "--enable", "flathub"],
        &env_refs,
    );
    let _ = run_logged(
        paths,
        "flatpak",
        &["remote-modify", "--system", "--no-filter", "flathub"],
        &env_refs,
    );
    let _ = run_logged(
        paths,
        "flatpak",
        &["remote-modify", "--system", "--collection-id=", "flathub"],
        &env_refs,
    );

    let mirrors: Vec<String> = if meta.flathub_mirrors.is_empty() {
        vec!["https://dl.flathub.org/repo".into()]
    } else {
        meta.flathub_mirrors.clone()
    };

    let mut active_idx = None;
    for (idx, m) in mirrors.iter().enumerate() {
        if probe_url(&format!("{}/summary.idx", m.trim_end_matches('/')), secrets)
            && run_logged(
                paths,
                "flatpak",
                &[
                    "remote-modify",
                    "--system",
                    &format!("--url={m}"),
                    "flathub",
                ],
                &env_refs,
            )
        {
            paths.log(&format!("Flathub mirror selected: {m}"));
            active_idx = Some(idx);
            break;
        }
    }
    let Some(mut cur_idx) = active_idx else {
        for id in &ids {
            paths.record_failure(&format!("flatpak:{id}"));
        }
        return;
    };

    let total = ids.len();
    for (i, id) in ids.iter().enumerate() {
        if flatpak_installed(id) {
            paths.clear_failure(&format!("flatpak:{id}"));
            continue;
        }
        if Instant::now() >= deadline {
            paths.log(&format!("time budget exhausted; deferring {id}"));
            paths.record_failure(&format!("flatpak:{id}"));
            continue;
        }
        paths.progress(&format!("Preparing your apps ({}/{total}): {id}", i + 1));
        let mut ok = false;
        for step in 0..mirrors.len() {
            if step > 0 {
                cur_idx = (cur_idx + 1) % mirrors.len();
                let m = &mirrors[cur_idx];
                if !probe_url(&format!("{}/summary.idx", m.trim_end_matches('/')), secrets) {
                    continue;
                }
                let _ = run_logged(
                    paths,
                    "flatpak",
                    &[
                        "remote-modify",
                        "--system",
                        &format!("--url={m}"),
                        "flathub",
                    ],
                    &env_refs,
                );
            }
            if run_logged(
                paths,
                "flatpak",
                &[
                    "install",
                    "--system",
                    "-y",
                    "--noninteractive",
                    "flathub",
                    id,
                ],
                &env_refs,
            ) {
                ok = true;
                break;
            }
        }
        if ok {
            paths.clear_failure(&format!("flatpak:{id}"));
        } else {
            paths.record_failure(&format!("flatpak:{id}"));
        }
    }
    apply_flatpak_gaming_overrides(paths, meta, true);
}
