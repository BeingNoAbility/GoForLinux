use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Instant;

use gfl_schema::TargetPlanMeta;
use serde::Deserialize;

use super::apps::setup_flatpak_base;
use super::ostree_http::LoopbackOstreeHttpServer;
use crate::sys::{
    AgentPaths, ProxyPolicy, command_exists, probe_url_logged, run_logged, run_logged_net,
    write_file_mode,
};

pub(super) const FLATHUB_FLATPAKREPO: &str =
    include_str!("../../../gfl-adapter/assets/flathub.flatpakrepo");

const FLATPAK_GAME_LAUNCHERS: &[&str] = &[
    "com.valvesoftware.Steam",
    "com.heroicgameslauncher.hgl",
    "net.lutris.Lutris",
    "com.usebottles.bottles",
    "org.prismlauncher.PrismLauncher",
];

pub(super) fn partition_pending_flatpaks<F>(
    ids: &[String],
    mut is_installed: F,
) -> (Vec<String>, Vec<String>)
where
    F: FnMut(&str) -> bool,
{
    let mut installed = Vec::new();
    let mut pending = Vec::new();
    for id in ids {
        if is_installed(id) {
            installed.push(id.clone());
        } else {
            pending.push(id.clone());
        }
    }
    (installed, pending)
}

fn missing_mangohud_refs(meta: &TargetPlanMeta) -> Vec<String> {
    if !meta.gaming_ready
        || !FLATPAK_GAME_LAUNCHERS
            .iter()
            .any(|launcher| flatpak_installed(launcher))
    {
        return Vec::new();
    }
    installed_freedesktop_branches()
        .into_iter()
        .map(|br| format!("org.freedesktop.Platform.VulkanLayer.MangoHud//{br}"))
        .filter(|mh_ref| !flatpak_installed(mh_ref))
        .collect()
}

pub(super) fn flatpak_installed(app_id: &str) -> bool {
    Command::new("flatpak")
        .args(["info", "--system", app_id])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

pub(super) fn all_flatpaks_installed(meta: &TargetPlanMeta) -> bool {
    let ids = &meta.flatpak_ids;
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

pub(super) fn parse_freedesktop_branches_from_list(stdout: &str) -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    for line in stdout.lines() {
        let mut cols = line.split_whitespace();
        let Some(app) = cols.next() else {
            continue;
        };
        let Some(br) = cols.next() else {
            continue;
        };
        if br.is_empty() {
            continue;
        }
        if app == "org.freedesktop.Platform" {
            set.insert(br.to_string());
        } else if app == "org.freedesktop.Platform.GL.default" {
            let normalized = br
                .strip_suffix("-extra")
                .or_else(|| br.strip_suffix("extra"))
                .unwrap_or(br);
            if !normalized.is_empty() {
                set.insert(normalized.to_string());
            }
        }
    }
    set
}

fn installed_freedesktop_branches() -> BTreeSet<String> {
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
        return parse_freedesktop_branches_from_list(&String::from_utf8_lossy(&out.stdout));
    }
    BTreeSet::new()
}

#[derive(Debug, Default, Deserialize)]
struct OfflineCacheManifestSubset {
    #[serde(default)]
    ostree_refs: Vec<String>,
    #[serde(default)]
    online_only_apps: Vec<String>,
}

fn collect_staged_refs_from_heads(repo_dir: &Path) -> Vec<String> {
    let heads_dir = repo_dir.join("refs").join("heads");
    let mut out = Vec::new();
    for kind in ["app", "runtime"] {
        let kind_dir = heads_dir.join(kind);
        let Ok(ids) = fs::read_dir(&kind_dir) else {
            continue;
        };
        for id_ent in ids.flatten() {
            if !id_ent.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            let id_name = id_ent.file_name().to_string_lossy().into_owned();
            let Ok(arches) = fs::read_dir(id_ent.path()) else {
                continue;
            };
            for arch_ent in arches.flatten() {
                if !arch_ent.file_type().is_ok_and(|t| t.is_dir()) {
                    continue;
                }
                let arch_name = arch_ent.file_name().to_string_lossy().into_owned();
                let Ok(branches) = fs::read_dir(arch_ent.path()) else {
                    continue;
                };
                for br_ent in branches.flatten() {
                    if !br_ent.file_type().is_ok_and(|t| t.is_file()) {
                        continue;
                    }
                    let br_name = br_ent.file_name().to_string_lossy().into_owned();
                    out.push(format!("{kind}/{id_name}/{arch_name}/{br_name}"));
                }
            }
        }
    }
    out.sort();
    out
}

pub(super) fn load_staged_flatpak_manifest(
    cache_dir: &Path,
    repo_dir: &Path,
) -> (Vec<String>, BTreeSet<String>) {
    let candidates = [
        cache_dir.join("gfl-cache-manifest.json"),
        repo_dir.join("gfl-cache-manifest.json"),
        PathBuf::from("/var/lib/gfl/staging/gfl-cache-manifest.json"),
    ];
    let parsed = candidates
        .iter()
        .find_map(|p| {
            fs::read_to_string(p)
                .ok()
                .and_then(|raw| serde_json::from_str::<OfflineCacheManifestSubset>(&raw).ok())
        })
        .unwrap_or_default();
    let ostree_refs = if parsed.ostree_refs.is_empty() {
        collect_staged_refs_from_heads(repo_dir)
    } else {
        parsed.ostree_refs
    };
    let online_only: BTreeSet<String> = parsed.online_only_apps.into_iter().collect();
    (ostree_refs, online_only)
}

fn ostree_ref_id(full_ref: &str) -> Option<&str> {
    let mut parts = full_ref.split('/');
    let _kind = parts.next()?;
    let id = parts.next()?;
    let _arch = parts.next()?;
    let _branch = parts.next()?;
    if parts.next().is_some() || id.is_empty() {
        return None;
    }
    Some(id)
}

fn is_runtime_extension_id(id: &str) -> bool {
    id.contains(".GL.")
        || id.contains(".VulkanLayer.")
        || id.contains(".Addon.")
        || id.contains(".Locale")
        || id.contains(".VAAPI.")
        || id.contains(".ffmpeg")
        || id.contains(".openh264")
}

/// Plan the deterministic offline `--no-related` Flatpak install sequence:
/// 1. Staged base platform runtimes (`org.kde.Platform`, `org.gnome.Platform`, `org.freedesktop.Platform`)
/// 2. Staged non-requested runtime extensions (`GL.default`, `VulkanLayer.MangoHud`, etc.)
/// 3. Requested `app/` targets from `ids` (excluding `online_only_apps`)
/// 4. Requested `runtime/` targets from `ids` (e.g. `org.fcitx.Fcitx5.Addon.*`, excluding `online_only_apps`)
pub(super) fn plan_offline_sideload_targets(
    ids: &[String],
    staged_refs: &[String],
    online_only: &BTreeSet<String>,
) -> (Vec<String>, Vec<(String, String)>) {
    let requested_set: BTreeSet<&str> = ids.iter().map(String::as_str).collect();
    let mut staged_by_id: BTreeMap<&str, &str> = BTreeMap::new();
    for r in staged_refs {
        if let Some(id) = ostree_ref_id(r) {
            staged_by_id.entry(id).or_insert(r.as_str());
        }
    }

    let mut base_platforms = Vec::new();
    let mut runtime_extensions = Vec::new();
    let mut dep_app_targets: Vec<(String, String)> = Vec::new();
    for r in staged_refs {
        let Some(id) = ostree_ref_id(r) else {
            continue;
        };
        if requested_set.contains(id) {
            continue;
        }
        if r.starts_with("app/") {
            if !online_only.contains(id) && !dep_app_targets.iter().any(|(k, _)| k == id) {
                dep_app_targets.push((id.to_string(), r.clone()));
            }
            continue;
        }
        if !r.starts_with("runtime/") {
            continue;
        }
        if is_runtime_extension_id(id) {
            if !runtime_extensions.contains(r) {
                runtime_extensions.push(r.clone());
            }
        } else if !base_platforms.contains(r) {
            base_platforms.push(r.clone());
        }
    }
    let mut pre_runtime_refs = base_platforms;
    pre_runtime_refs.extend(runtime_extensions);

    let mut app_targets: Vec<(String, String)> = dep_app_targets;
    let mut addon_targets: Vec<(String, String)> = Vec::new();
    for id in ids {
        if online_only.contains(id) {
            continue;
        }
        let install_ref = staged_by_id
            .get(id.as_str())
            .map(|r| (*r).to_string())
            .unwrap_or_else(|| id.clone());
        if install_ref.starts_with("runtime/") {
            addon_targets.push((id.clone(), install_ref));
        } else {
            app_targets.push((id.clone(), install_ref));
        }
    }
    app_targets.extend(addon_targets);
    (pre_runtime_refs, app_targets)
}

fn apply_flatpak_gaming_overrides(
    paths: &AgentPaths,
    meta: &TargetPlanMeta,
    allow_online_install: bool,
    policy: &ProxyPolicy,
) {
    if !command_exists("flatpak") {
        return;
    }
    let mut has_launcher = false;
    for launcher in FLATPAK_GAME_LAUNCHERS {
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
            let mh_ref = format!("org.freedesktop.Platform.VulkanLayer.MangoHud//{br}");
            if flatpak_installed(&mh_ref) {
                continue;
            }
            let _ = run_logged_net(
                paths,
                "flatpak",
                &[
                    "install",
                    "--system",
                    "-y",
                    "--noninteractive",
                    "flathub",
                    &mh_ref,
                ],
                &[],
                policy,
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
        let _ = run_logged_net(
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
            &ProxyPolicy::DirectOnly,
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
    let ids = &meta.flatpak_ids;
    if ids.is_empty() || paths.is_sandboxed() {
        return true;
    }
    if all_flatpaks_installed(meta) {
        return true;
    }
    let repo_dir = if cache_dir.join(".ostree/repo/summary.idx").is_file() {
        cache_dir.join(".ostree/repo")
    } else {
        cache_dir.to_path_buf()
    };
    if !repo_dir.join("summary.idx").is_file() || !command_exists("flatpak") {
        return false;
    }
    let Ok(http_server) = LoopbackOstreeHttpServer::start(&repo_dir) else {
        paths.log("failed to bind loopback HTTP server for offline Flatpak static-delta repo");
        return false;
    };
    let loopback_url = http_server.base_url();

    let repo_file = ensure_flathub_flatpakrepo(paths);
    if !run_logged_net(
        paths,
        "flatpak",
        &[
            "remote-add",
            "--system",
            "--if-not-exists",
            "flathub",
            &repo_file.to_string_lossy(),
        ],
        &[],
        &ProxyPolicy::DirectOnly,
    ) {
        return false;
    }
    let _ = run_logged_net(
        paths,
        "flatpak",
        &["remote-modify", "--system", "--enable", "flathub"],
        &[],
        &ProxyPolicy::DirectOnly,
    );
    let _ = run_logged_net(
        paths,
        "flatpak",
        &["remote-modify", "--system", "--no-filter", "flathub"],
        &[],
        &ProxyPolicy::DirectOnly,
    );

    let url_arg = format!("--url={loopback_url}");
    if !run_logged_net(
        paths,
        "flatpak",
        &[
            "remote-modify",
            "--system",
            "--collection-id=",
            &url_arg,
            "flathub",
        ],
        &[],
        &ProxyPolicy::DirectOnly,
    ) {
        return false;
    }

    let restore_url = meta
        .flathub_mirrors
        .first()
        .map(String::as_str)
        .unwrap_or("https://dl.flathub.org/repo");
    let _restore_guard = FlathubRemoteRestoreGuard { paths, restore_url };

    let (staged_refs, online_only_apps) = load_staged_flatpak_manifest(cache_dir, &repo_dir);
    let (pre_runtime_refs, requested_targets) =
        plan_offline_sideload_targets(ids, &staged_refs, &online_only_apps);

    for skipped in ids.iter().filter(|id| online_only_apps.contains(*id)) {
        paths.log(&format!(
            "deferring Extra Data Flatpak `{skipped}` to online stage (not eligible for offline install)"
        ));
    }

    paths.log(&format!(
        "sideloading {} staged runtime/extension ref(s) and {} target Flatpak(s) offline via loopback static-delta mirror {} ({})",
        pre_runtime_refs.len(),
        requested_targets.len(),
        loopback_url,
        repo_dir.display()
    ));

    // Install staged base platforms & runtime extensions first with `--no-related` so Flatpak
    // never attempts 404 requests for unbundled 185 MiB `.Locale` or host-specific `GL.nvidia-*`
    // auto-extensions against the offline loopback server.
    for rt_ref in &pre_runtime_refs {
        if flatpak_installed(rt_ref) {
            continue;
        }
        paths.progress(&format!(
            "Installing pre-downloaded Flatpak runtime offline: {rt_ref}"
        ));
        if run_logged_net(
            paths,
            "flatpak",
            &[
                "install",
                "--system",
                "-y",
                "--noninteractive",
                "--no-related",
                "flathub",
                rt_ref,
            ],
            &[],
            &ProxyPolicy::DirectOnly,
        ) {
            paths.mark_done("offline-cache-used");
        }
    }

    for (id, install_ref) in &requested_targets {
        if flatpak_installed(id) {
            paths.clear_failure(&format!("flatpak:{id}"));
            continue;
        }
        paths.progress(&format!("Installing pre-downloaded Flatpak offline: {id}"));
        if run_logged_net(
            paths,
            "flatpak",
            &[
                "install",
                "--system",
                "-y",
                "--noninteractive",
                "--no-related",
                "flathub",
                install_ref,
            ],
            &[],
            &ProxyPolicy::DirectOnly,
        ) {
            paths.clear_failure(&format!("flatpak:{id}"));
            paths.mark_done("offline-cache-used");
        }
    }

    if meta.gaming_ready {
        for br in installed_freedesktop_branches() {
            let mh_ref = format!("org.freedesktop.Platform.VulkanLayer.MangoHud//{br}");
            if flatpak_installed(&mh_ref) {
                continue;
            }
            let _ = run_logged_net(
                paths,
                "flatpak",
                &[
                    "install",
                    "--system",
                    "-y",
                    "--noninteractive",
                    "--no-related",
                    "flathub",
                    &mh_ref,
                ],
                &[],
                &ProxyPolicy::DirectOnly,
            );
        }
    }

    drop(_restore_guard);
    drop(http_server);
    // Do NOT trigger online MangoHud downloads during the offline sideload stage.
    apply_flatpak_gaming_overrides(paths, meta, false, &ProxyPolicy::DirectOnly);
    all_flatpaks_installed(meta)
}

pub(super) fn flatpak_online_stage(
    paths: &AgentPaths,
    meta: &TargetPlanMeta,
    policy: &ProxyPolicy,
    deadline: Instant,
) {
    let ids = &meta.flatpak_ids;
    if ids.is_empty() || paths.is_sandboxed() {
        return;
    }
    if !command_exists("flatpak") {
        let _ = setup_flatpak_base(paths, meta, policy);
    }
    if !command_exists("flatpak") {
        for id in ids {
            paths.record_failure(&format!("flatpak:{id}"));
        }
        return;
    }

    let (installed_ids, pending_ids) = partition_pending_flatpaks(ids, flatpak_installed);
    for id in &installed_ids {
        paths.clear_failure(&format!("flatpak:{id}"));
    }

    let missing_mangohud = missing_mangohud_refs(meta);
    if pending_ids.is_empty() && missing_mangohud.is_empty() {
        paths.log(&format!(
            "all {} Flatpak target(s) already installed; skipping online Flathub probes",
            installed_ids.len()
        ));
        apply_flatpak_gaming_overrides(paths, meta, false, policy);
        return;
    }

    let repo_file = ensure_flathub_flatpakrepo(paths);
    if !run_logged_net(
        paths,
        "flatpak",
        &[
            "remote-add",
            "--system",
            "--if-not-exists",
            "flathub",
            &repo_file.to_string_lossy(),
        ],
        &[],
        policy,
    ) {
        for id in &pending_ids {
            paths.record_failure(&format!("flatpak:{id}"));
        }
        return;
    }
    let _ = run_logged_net(
        paths,
        "flatpak",
        &["remote-modify", "--system", "--enable", "flathub"],
        &[],
        policy,
    );
    let _ = run_logged_net(
        paths,
        "flatpak",
        &["remote-modify", "--system", "--no-filter", "flathub"],
        &[],
        policy,
    );
    let _ = run_logged_net(
        paths,
        "flatpak",
        &["remote-modify", "--system", "--collection-id=", "flathub"],
        &[],
        policy,
    );

    let mirrors: Vec<String> = if meta.flathub_mirrors.is_empty() {
        vec!["https://dl.flathub.org/repo".into()]
    } else {
        meta.flathub_mirrors.clone()
    };

    let mut active_idx = None;
    for (idx, m) in mirrors.iter().enumerate() {
        if probe_url_logged(
            paths,
            &format!("{}/summary.idx", m.trim_end_matches('/')),
            policy,
        ) && run_logged_net(
            paths,
            "flatpak",
            &[
                "remote-modify",
                "--system",
                &format!("--url={m}"),
                "flathub",
            ],
            &[],
            policy,
        ) {
            paths.log(&format!("Flathub mirror selected: {m}"));
            active_idx = Some(idx);
            break;
        }
    }
    let Some(mut cur_idx) = active_idx else {
        for id in &pending_ids {
            paths.record_failure(&format!("flatpak:{id}"));
        }
        return;
    };

    let total = pending_ids.len();
    for (i, id) in pending_ids.iter().enumerate() {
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
                if !probe_url_logged(
                    paths,
                    &format!("{}/summary.idx", m.trim_end_matches('/')),
                    policy,
                ) {
                    continue;
                }
                let _ = run_logged_net(
                    paths,
                    "flatpak",
                    &[
                        "remote-modify",
                        "--system",
                        &format!("--url={m}"),
                        "flathub",
                    ],
                    &[],
                    policy,
                );
            }
            if run_logged_net(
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
                &[],
                policy,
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
    apply_flatpak_gaming_overrides(paths, meta, true, policy);
}
