//! End-to-end scenario tests for `gfl-adapter` + real embedded static musl `gfl-agent` binary.

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
use std::process::{Command, ExitStatus, Output};

/// Retry `Command::output` on transient Linux `ETXTBSY` caused by sibling test threads
/// momentarily holding inherited writable file descriptors across `fork()`/`execve()`.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn output_retry_etxtbsy(cmd: &mut Command) -> Output {
    for _ in 0..20 {
        match cmd.output() {
            Ok(out) => return out,
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(e) => panic!("failed to run command {cmd:?}: {e}"),
        }
    }
    cmd.output().unwrap()
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn status_retry_etxtbsy(cmd: &mut Command) -> ExitStatus {
    for _ in 0..20 {
        match cmd.status() {
            Ok(st) => return st,
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(e) => panic!("failed to run command {cmd:?}: {e}"),
        }
    }
    cmd.status().unwrap()
}

use flate2::read::GzDecoder;
use gfl_adapter::context::GFL_AGENT_BIN;
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
use gfl_adapter::context::{GFL_AGENT_PATH, PLAN_META_PATH, PLAN_SECRETS_PATH};
use gfl_adapter::fedora::{
    ANACONDA_LIVE_DEFAULTS_KS, FEDORA_LIVESYS_LATE_EXTRA_PATH, GFL_LIVE_BOOT_SERVICE_PATH,
    GFL_LIVE_BOOT_WANTS_LINK, KS_SAFE, KS_WIPE, LIVE_OVERLAY_SAFE, LIVE_OVERLAY_WIPE,
};
use gfl_adapter::togo::{TOGO_SEED_DIR, generate_togo_seed_files};
use gfl_adapter::ubuntu::{PAYLOAD_DIR, SEED_DIR, SEED_WIPE_DIR};
use gfl_adapter::{generate_payload, generate_payload_with_pinned_hashes};
use gfl_schema::{
    OverlayFile, ProxyConfig, ProxyMode, RemoteCatalog, SafetyMode, TargetPlanMeta,
    TargetPlanSecrets, UserIntent,
};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn load_catalog() -> RemoteCatalog {
    gfl_catalog::bundled_catalog()
}

fn load_fixture(name: &str) -> UserIntent {
    let raw = fs::read_to_string(repo_root().join("tests/fixtures").join(name)).unwrap();
    serde_json::from_str(&raw).unwrap()
}

fn gunzip(data: &[u8]) -> Vec<u8> {
    let mut dec = GzDecoder::new(data);
    let mut out = Vec::new();
    dec.read_to_end(&mut out).unwrap();
    out
}

/// Parse SVR4 `newc` cpio entries into `(name, mode, bytes)` map.
fn parse_cpio_newc(buf: &[u8]) -> BTreeMap<String, (u32, Vec<u8>)> {
    let mut out = BTreeMap::new();
    let mut pos = 0usize;
    while pos + 110 <= buf.len() {
        let hdr = std::str::from_utf8(&buf[pos..pos + 110]).unwrap();
        assert_eq!(&hdr[0..6], "070701", "expected newc cpio magic at {pos}");
        let mode = u32::from_str_radix(&hdr[14..22], 16).unwrap();
        let filesize = usize::from_str_radix(&hdr[54..62], 16).unwrap();
        let namesize = usize::from_str_radix(&hdr[94..102], 16).unwrap();
        pos += 110;
        let name = std::str::from_utf8(&buf[pos..pos + namesize - 1])
            .unwrap()
            .to_string();
        pos += namesize;
        while !pos.is_multiple_of(4) {
            pos += 1;
        }
        let data = buf[pos..pos + filesize].to_vec();
        pos += filesize;
        while !pos.is_multiple_of(4) {
            pos += 1;
        }
        if name == "TRAILER!!!" {
            break;
        }
        out.insert(name, (mode, data));
    }
    out
}

/// Parse POSIX `ustar` tar entries into `(name, mode, typeflag, bytes)` map.
fn parse_tar_ustar(buf: &[u8]) -> BTreeMap<String, (u32, u8, Vec<u8>)> {
    let mut out = BTreeMap::new();
    let mut pos = 0usize;
    while pos + 512 <= buf.len() {
        let hdr = &buf[pos..pos + 512];
        if hdr.iter().all(|&b| b == 0) {
            break;
        }
        assert_eq!(&hdr[257..263], b"ustar\0", "expected ustar magic at {pos}");
        let name_end = hdr[..100].iter().position(|&b| b == 0).unwrap_or(100);
        let name = std::str::from_utf8(&hdr[..name_end]).unwrap().to_string();
        let mode_s = std::str::from_utf8(&hdr[100..107]).unwrap().trim();
        let mode = u32::from_str_radix(mode_s, 8).unwrap();
        let size_s = std::str::from_utf8(&hdr[124..135]).unwrap().trim();
        let size = usize::from_str_radix(size_s, 8).unwrap();
        let typeflag = hdr[156];
        pos += 512;
        let data = if typeflag == b'5' {
            Vec::new()
        } else {
            let d = buf[pos..pos + size].to_vec();
            let padded = size.div_ceil(512) * 512;
            pos += padded;
            d
        };
        out.insert(name, (mode, typeflag, data));
    }
    out
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn extract_ks_section<'a>(ks: &'a str, header_prefix: &str) -> &'a str {
    let start = ks
        .find(header_prefix)
        .unwrap_or_else(|| panic!("missing Kickstart section `{header_prefix}`"));
    let body_start = ks[start..].find('\n').unwrap() + start + 1;
    let end = ks[body_start..]
        .find("\n%end")
        .map(|off| body_start + off)
        .unwrap_or(ks.len());
    &ks[body_start..end]
}

fn find_staged_file<'a>(files: &'a [OverlayFile], suffix: &str) -> &'a OverlayFile {
    files
        .iter()
        .find(|f| f.path.starts_with(PAYLOAD_DIR) && f.path.ends_with(suffix))
        .unwrap_or_else(|| panic!("missing staged payload file ending with `{suffix}`"))
}

#[test]
fn embedded_static_gfl_agent_is_valid_x86_64_elf_and_runs_version() {
    assert!(
        GFL_AGENT_BIN.starts_with(b"\x7fELF"),
        "gfl-agent must be ELF"
    );
    assert_eq!(GFL_AGENT_BIN[4], 2, "must be 64-bit ELF");
    assert!(
        GFL_AGENT_BIN.len() > 100_000,
        "embedded gfl-agent unexpectedly small: {} bytes",
        GFL_AGENT_BIN.len()
    );

    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let bin = d.path().join("gfl-agent");
        fs::write(&bin, GFL_AGENT_BIN).unwrap();
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
        let out = output_retry_etxtbsy(Command::new(&bin).arg("--version"));
        assert!(
            out.status.success(),
            "gfl-agent --version failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            stdout.contains("gfl-agent"),
            "unexpected --version: {stdout}"
        );
    }
}

#[test]
fn ubuntu_global_and_cn_wipe_staged_payload_executes_cleanly_and_isolates_secrets() {
    let cat = load_catalog();

    // 1. Safe Global profile
    let safe_intent = load_fixture("ubuntu-global.json");
    let safe_p = generate_payload(&safe_intent, &cat).unwrap();
    assert_eq!(safe_p.adapter_id, "ubuntu-subiquity-v1");
    assert!(safe_p.overlay(&format!("{SEED_DIR}/user-data")).is_some());
    assert!(
        safe_p
            .overlay(&format!("{SEED_WIPE_DIR}/user-data"))
            .is_none()
    );

    let safe_ud = safe_p
        .overlay(&format!("{SEED_DIR}/user-data"))
        .unwrap()
        .as_str()
        .unwrap();
    let doc: serde_yaml::Value = serde_yaml::from_str(safe_ud).unwrap();
    assert_eq!(doc["autoinstall"]["interactive-sections"][0], "storage");
    assert!(doc["autoinstall"]["early-commands"].is_null());
    assert!(doc["autoinstall"]["storage"].is_null());

    // 2. CN Wipe profile with authenticated routable LAN HTTP proxy (must NOT leak into user-data or plan-meta.json!)
    let mut cn_intent = load_fixture("ubuntu-cn-wipe.json");
    cn_intent.network.proxy = ProxyConfig {
        mode: ProxyMode::Manual,
        http_url: Some("http://alice:super-secret-pass@10.0.0.2:7890".into()),
        https_url: Some("http://alice:super-secret-pass@10.0.0.2:7890".into()),
        no_proxy: "localhost,127.0.0.1".into(),
        apply_to_target: true,
    };
    let mut pinned = BTreeMap::new();
    pinned.insert("google-chrome".into(), "a".repeat(64));
    let cn_p = generate_payload_with_pinned_hashes(&cn_intent, &cat, &pinned).unwrap();

    let wipe_ud = cn_p
        .overlay(&format!("{SEED_WIPE_DIR}/user-data"))
        .unwrap()
        .as_str()
        .unwrap();
    assert!(
        !wipe_ud.contains("super-secret-pass"),
        "authenticated proxy password must NEVER leak into Subiquity user-data"
    );
    let wipe_doc: serde_yaml::Value = serde_yaml::from_str(wipe_ud).unwrap();
    assert!(
        wipe_doc["autoinstall"]["proxy"].is_null(),
        "proxy with credentials must be omitted from autoinstall.proxy"
    );
    assert_eq!(
        wipe_doc["autoinstall"]["storage"]["layout"]["name"],
        "direct"
    );
    let early0 = wipe_doc["autoinstall"]["early-commands"][0]
        .as_str()
        .unwrap();
    assert!(early0.contains("storage-guard --mode ubuntu-autoinstall"));
    assert!(early0.contains("refusing blind unattended wipe"));

    // Verify secret isolation between plan-meta.json (0644) and plan-secrets.json (0600)
    let meta_file = find_staged_file(&cn_p.overlay_files, "plan-meta.json");
    let secrets_file = find_staged_file(&cn_p.overlay_files, "plan-secrets.json");
    let agent_file = find_staged_file(&cn_p.overlay_files, "gfl-agent");
    assert!(agent_file.contents.starts_with(b"\x7fELF"));

    let meta_str = meta_file.as_str().unwrap();
    assert!(!meta_str.contains("super-secret-pass"));
    assert!(!meta_str.contains("$6$"));
    let meta: TargetPlanMeta = serde_json::from_str(meta_str).unwrap();
    assert_eq!(meta.distro_id, "ubuntu-26.04-lts-desktop");
    assert_eq!(meta.username, cn_intent.identity.username);
    assert!(
        meta.direct_packages
            .iter()
            .filter(|d| d.id == "google-chrome")
            .all(|d| d.sha256.as_deref() == Some(&"a".repeat(64)))
    );

    let secrets: TargetPlanSecrets = serde_json::from_str(secrets_file.as_str().unwrap()).unwrap();
    assert_eq!(
        secrets.proxy_http.as_deref(),
        Some("http://alice:super-secret-pass@10.0.0.2:7890")
    );
    assert!(secrets.password_sha512.is_none());

    // Execute the generated `late-commands[0]` staged copy script with real `/bin/sh`!
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let cdrom = d.path().join("cdrom");
        let target_prefix = d.path().join("stage");
        fs::create_dir_all(&cdrom).unwrap();
        fs::create_dir_all(target_prefix.join("target")).unwrap();
        for f in &cn_p.overlay_files {
            let p = cdrom.join(&f.path);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(&p, &f.contents).unwrap();
        }

        let late0 = wipe_doc["autoinstall"]["late-commands"][0]
            .as_str()
            .unwrap();
        let st = Command::new("/bin/sh")
            .args(["-c", late0])
            .env("GFL_CDROM_DIR", &cdrom)
            .env("GFL_TARGET_PREFIX", &target_prefix)
            .env("GFL_SKIP_HOST_PROBES", "1")
            .status()
            .unwrap();
        assert!(st.success(), "late-commands[0] staged copy script failed");

        let target_root = target_prefix.join("target");
        let installed_meta = target_root.join(PLAN_META_PATH.trim_start_matches('/'));
        let installed_secrets = target_root.join(PLAN_SECRETS_PATH.trim_start_matches('/'));
        let installed_agent = target_root.join(GFL_AGENT_PATH.trim_start_matches('/'));

        assert_eq!(
            fs::metadata(&installed_meta).unwrap().permissions().mode() & 0o777,
            0o644
        );
        assert_eq!(
            fs::metadata(&installed_secrets)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        assert_eq!(
            fs::metadata(&installed_agent).unwrap().permissions().mode() & 0o777,
            0o755
        );

        // Execute the REAL copied static `gfl-agent doctor --json --root-prefix <target>`!
        let doc_out = output_retry_etxtbsy(Command::new(&installed_agent).args([
            "doctor",
            "--json",
            "--root-prefix",
            target_root.to_str().unwrap(),
        ]));
        assert!(
            doc_out.status.success(),
            "gfl-agent doctor failed: {}",
            String::from_utf8_lossy(&doc_out.stderr)
        );
        let rep: serde_json::Value = serde_json::from_slice(&doc_out.stdout).unwrap();
        assert_eq!(rep["distro_id"], "ubuntu-26.04-lts-desktop");
        assert_eq!(rep["region"], "cn");
    }

    // Verify Ventoy Ubuntu bundle emits compact usrmerge-safe & Dracut-symlink-safe injection tar.gz
    // with `/usr/local/bin/gfl-agent`, `scripts/init-bottom/99-gfl-ventoy-agent`,
    // AND `var/lib/dracut/hooks/pre-pivot/99-gfl-ventoy-agent.sh` (NEVER `usr/lib/dracut/hooks/`!).
    let bridge = cn_p
        .ventoy_files
        .iter()
        .find(|f| f.path.ends_with("-agent-bridge.tar.gz"))
        .expect("Ubuntu Ventoy agent bridge tar.gz");
    let entries = parse_tar_ustar(&gunzip(&bridge.contents));
    for name in entries.keys() {
        assert!(
            !name.starts_with("lib/") && name != "lib",
            "Ubuntu Ventoy tar.gz must be usrmerge-safe (no top-level lib/): {name}"
        );
        assert!(
            !name.starts_with("usr/lib/dracut/hooks"),
            "Ubuntu Ventoy tar.gz must NEVER clobber usr/lib/dracut/hooks symlink: {name}"
        );
    }
    let (mode, tf, elf) = entries
        .get("usr/local/bin/gfl-agent")
        .expect("tar.gz must contain usr/local/bin/gfl-agent");
    assert_eq!(*mode, 0o755);
    assert_eq!(*tf, b'0');
    assert!(elf.starts_with(b"\x7fELF"));

    let (hook_mode, hook_tf, hook_bytes) = entries
        .get("scripts/init-bottom/99-gfl-ventoy-agent")
        .expect("Ubuntu Ventoy tar.gz must include init-bottom hook");
    assert_eq!(*hook_mode, 0o755);
    assert_eq!(*hook_tf, b'0');
    let hook_str = std::str::from_utf8(hook_bytes).unwrap();
    assert!(hook_str.contains("prereqs") && hook_str.contains("rootmnt"));

    let (live_inj_mode, live_inj_tf, live_inj_bytes) = entries
        .get("live_injection_7ed136ec_7a61_4b54_adc3_ae494d5106ea/hook.sh")
        .expect("Ubuntu Ventoy tar.gz must include Ventoy LiveInjection hook registering ORDER");
    assert_eq!(*live_inj_mode, 0o755);
    assert_eq!(*live_inj_tf, b'0');
    let live_inj_str = std::str::from_utf8(live_inj_bytes).unwrap();
    assert!(
        live_inj_str.contains("/scripts/init-bottom/ORDER")
            && live_inj_str.contains("/scripts/casper-bottom/ORDER")
            && live_inj_str.contains("99-gfl-ventoy-agent"),
        "Ventoy LiveInjection hook must register 99-gfl-ventoy-agent into initramfs-tools ORDER files"
    );

    let (dracut_mode, dracut_tf, dracut_bytes) = entries
        .get("var/lib/dracut/hooks/pre-pivot/99-gfl-ventoy-agent.sh")
        .expect("Ubuntu Ventoy tar.gz must include canonical var/lib/dracut pre-pivot hook");
    assert_eq!(*dracut_mode, 0o755);
    assert_eq!(*dracut_tf, b'0');
    let dracut_str = std::str::from_utf8(dracut_bytes).unwrap();
    assert!(dracut_str.contains("NEWROOT") && dracut_str.contains("/sysroot"));

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let hook_path = tmp.path().join("99-gfl-ventoy-agent");
        let dracut_path = tmp.path().join("99-gfl-ventoy-agent.sh");
        let fake_agent = tmp.path().join("fake-agent");
        let fake_rootmnt = tmp.path().join("rootmnt");
        let fake_sysroot = tmp.path().join("sysroot");
        std::fs::create_dir_all(&fake_rootmnt).unwrap();
        std::fs::create_dir_all(&fake_sysroot).unwrap();
        std::fs::write(&hook_path, hook_bytes).unwrap();
        std::fs::write(&dracut_path, dracut_bytes).unwrap();
        std::fs::write(&fake_agent, b"\x7fELFFAKEAGENT").unwrap();
        std::fs::set_permissions(&hook_path, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::set_permissions(&dracut_path, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::set_permissions(&fake_agent, std::fs::Permissions::from_mode(0o755)).unwrap();

        // Must support initramfs-tools `prereqs` invocation cleanly.
        let prereq_st = std::process::Command::new("/bin/sh")
            .arg(&hook_path)
            .arg("prereqs")
            .status()
            .unwrap();
        assert!(prereq_st.success());

        // Real execution must stage gfl-agent into `${rootmnt}/usr/local/bin/gfl-agent` (0755).
        let run_st = std::process::Command::new("/bin/sh")
            .arg(&hook_path)
            .env("GFL_VENTOY_SRC", &fake_agent)
            .env("rootmnt", &fake_rootmnt)
            .status()
            .unwrap();
        assert!(run_st.success());
        let copied = fake_rootmnt.join("usr/local/bin/gfl-agent");
        assert_eq!(std::fs::read(&copied).unwrap(), b"\x7fELFFAKEAGENT");
        assert_eq!(
            std::fs::metadata(&copied).unwrap().permissions().mode() & 0o777,
            0o755
        );

        // Dracut pre-pivot hook must stage gfl-agent into `${NEWROOT}/usr/local/bin/gfl-agent` (0755).
        let dracut_st = std::process::Command::new("/bin/sh")
            .arg(&dracut_path)
            .env("GFL_VENTOY_SRC", &fake_agent)
            .env("NEWROOT", &fake_sysroot)
            .status()
            .unwrap();
        assert!(dracut_st.success());
        let dracut_copied = fake_sysroot.join("usr/local/bin/gfl-agent");
        assert_eq!(std::fs::read(&dracut_copied).unwrap(), b"\x7fELFFAKEAGENT");
        assert_eq!(
            std::fs::metadata(&dracut_copied)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o755
        );
    }
}

#[test]
fn fedora_multi_initrd_overlay_and_usrmerge_safe_ventoy_bridge_use_native_systemd_and_rust_agent() {
    let cat = load_catalog();
    let intent = load_fixture("fedora-cn-wipe.json");
    let p = generate_payload(&intent, &cat).unwrap();
    assert_eq!(p.adapter_id, "fedora-anaconda-live-v1");

    let safe_ks = p.overlay(KS_SAFE).unwrap().as_str().unwrap();
    let wipe_ks = p.overlay(KS_WIPE).unwrap().as_str().unwrap();

    // Safe mode keeps local RTC (no --utc) and no --wipe flag; wipe mode enables both.
    assert!(safe_ks.contains("# GFL_INSTALL_MODE=safe\n"));
    assert!(wipe_ks.contains("# GFL_INSTALL_MODE=wipe\n"));
    assert!(safe_ks.contains(&format!("timezone {}\n", intent.localization.timezone)));
    assert!(wipe_ks.contains(&format!(
        "timezone {} --utc\n",
        intent.localization.timezone
    )));
    assert!(safe_ks.contains("/usr/local/bin/gfl-agent ks-pre --mode live\n"));
    assert!(wipe_ks.contains("/usr/local/bin/gfl-agent ks-pre --mode live --wipe\n"));
    assert!(safe_ks.contains("/usr/local/bin/gfl-agent cache-mount --copy-agent\n"));
    assert!(safe_ks.contains("/usr/local/bin/gfl-agent cache-umount\n"));
    assert!(safe_ks.contains("/usr/local/bin/gfl-agent apply --stage install"));
    assert!(safe_ks.contains("/usr/local/bin/gfl-agent apply --stage register-firstboot"));
    assert!(!safe_ks.contains("provision.sh"));

    // Verify multi-initrd `live-overlay-{safe,wipe}.img` cpio archives place Kickstart, static
    // ELF `gfl-agent`, and native `gfl-live-boot.service` (+ multi-user.target.wants symlink)
    // under `updates/` for Dracut's `20-apply-live-updates.sh` — ZERO `livesys-late` coupling!
    for (img_path, expected_ks) in [(LIVE_OVERLAY_SAFE, safe_ks), (LIVE_OVERLAY_WIPE, wipe_ks)] {
        let raw_gz = &p.overlay(img_path).unwrap().contents;
        let entries = parse_cpio_newc(&gunzip(raw_gz));
        let (ks_mode, ks_bytes) = entries
            .get(&format!("updates/{ANACONDA_LIVE_DEFAULTS_KS}"))
            .expect("live-overlay missing updates/usr/share/anaconda/interactive-defaults.ks");
        assert_eq!(*ks_mode & 0o777, 0o600);
        assert_eq!(std::str::from_utf8(ks_bytes).unwrap(), expected_ks);
        assert!(expected_ks.contains("umask 077\n"));

        let (ag_mode, ag_bytes) = entries
            .get("updates/usr/local/bin/gfl-agent")
            .expect("live-overlay missing updates/usr/local/bin/gfl-agent");
        assert_eq!(*ag_mode & 0o777, 0o755);
        assert!(ag_bytes.starts_with(b"\x7fELF"));

        let (svc_mode, svc_bytes) = entries
            .get(&format!("updates/{GFL_LIVE_BOOT_SERVICE_PATH}"))
            .expect("live-overlay missing updates/etc/systemd/system/gfl-live-boot.service");
        assert_eq!(*svc_mode & 0o777, 0o644);
        let svc_str = std::str::from_utf8(svc_bytes).unwrap();
        assert!(svc_str.contains("ExecStart=/usr/local/bin/gfl-agent live-boot"));
        assert!(svc_str.contains("Before=display-manager.service"));

        let (link_mode, link_target) = entries
            .get(&format!("updates/{GFL_LIVE_BOOT_WANTS_LINK}"))
            .expect("live-overlay missing multi-user.target.wants symlink");
        assert_eq!(*link_mode & 0o170_000, 0o120_000);
        assert_eq!(
            std::str::from_utf8(link_target).unwrap(),
            format!("/{GFL_LIVE_BOOT_SERVICE_PATH}")
        );
    }

    // Verify Ventoy live-bridge.tar.gz is strictly usrmerge-safe, lands in Dracut 111+'s canonical
    // `var/lib/dracut/hooks/pre-pivot/` directory, and installs `gfl-live-boot.service`.
    let bridge = p
        .ventoy_files
        .iter()
        .find(|f| f.path.ends_with("-live-bridge.tar.gz"))
        .expect("Fedora Ventoy live bridge tar.gz");
    let tar_entries = parse_tar_ustar(&gunzip(&bridge.contents));
    for name in tar_entries.keys() {
        assert!(
            !name.starts_with("lib/") && name != "lib",
            "usrmerge violation: tar.gz must NEVER contain top-level `lib/` entry: {name}"
        );
        assert!(
            !name.starts_with("usr/lib/dracut/hooks"),
            "tar.gz must use var/lib/dracut/hooks/ instead of clobbering usr/lib/dracut/hooks symlink: {name}"
        );
    }
    assert!(tar_entries.contains_key("var/lib/dracut/hooks/pre-pivot/99-gfl-ventoy-live.sh"));
    assert!(tar_entries.contains_key(GFL_LIVE_BOOT_SERVICE_PATH));
    let (_, _, elf) = tar_entries.get("usr/local/bin/gfl-agent").unwrap();
    assert!(elf.starts_with(b"\x7fELF"));

    // Verify Fedora Live Safe & FullWipe use GRUB multi-initrd (`extra_initrds`) with ZERO
    // `inst.updates=`, ZERO `liveinst`, and ZERO `inst.ks=`, while TryLive has zero extra initrds!
    let safe_entry = p
        .boot_menu
        .entries
        .iter()
        .find(|e| e.kind == gfl_schema::BootEntryKind::SafeInstall)
        .expect("Fedora SafeInstall boot entry");
    assert_eq!(
        safe_entry.extra_initrds,
        vec![format!("/{LIVE_OVERLAY_SAFE}")]
    );
    assert!(safe_entry.extra_args.is_empty());

    let live_entry = p
        .boot_menu
        .entries
        .iter()
        .find(|e| e.kind == gfl_schema::BootEntryKind::TryLive)
        .expect("Fedora TryLive boot entry");
    assert!(live_entry.extra_initrds.is_empty());
    assert!(live_entry.extra_args.is_empty());

    let wipe_entry = p
        .boot_menu
        .entries
        .iter()
        .find(|e| e.kind == gfl_schema::BootEntryKind::FullWipe)
        .expect("Fedora FullWipe boot entry");
    assert_eq!(
        wipe_entry.extra_initrds,
        vec![format!("/{LIVE_OVERLAY_WIPE}")]
    );
    assert!(wipe_entry.extra_args.is_empty());

    // Mode 4 (unmodified official ISO VM seed) retains 1-line `livesys-session-late-extra` forwarder.
    let vm_updates = p
        .vm_seed_files
        .iter()
        .find(|f| f.path == "updates.img")
        .expect("Fedora VM seed updates.img");
    let vm_entries = parse_cpio_newc(&gunzip(&vm_updates.contents));
    let (_, vm_late) = vm_entries
        .get(FEDORA_LIVESYS_LATE_EXTRA_PATH)
        .expect("VM seed updates.img missing 1-line livesys forwarder");
    assert!(
        std::str::from_utf8(vm_late)
            .unwrap()
            .contains("/usr/local/bin/gfl-agent live-boot")
    );
    assert!(
        p.vm_seed_kernel_args
            .iter()
            .any(|a| a == "systemd.mount-extra=LABEL=OEMDRV:/run/gfl-seed:iso9660:ro")
            && p.vm_seed_kernel_args
                .iter()
                .any(|a| a == "inst.updates=file:///run/gfl-seed/updates.img")
            && p.vm_seed_kernel_args.iter().any(|a| a == "liveinst"),
        "Fedora VM seed must mount OEMDRV and pass inst.updates + liveinst: {:?}",
        p.vm_seed_kernel_args
    );

    // Execute the REAL compiled static `gfl-agent ks-pre --mode live` from the generated `%pre`!
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        use std::os::unix::fs::PermissionsExt;
        let pre = extract_ks_section(safe_ks, "%pre ");
        assert!(pre.trim() == "/usr/local/bin/gfl-agent ks-pre --mode live");
        let d = tempfile::tempdir().unwrap();
        let agent = d.path().join("gfl-agent");
        fs::write(&agent, GFL_AGENT_BIN).unwrap();
        fs::set_permissions(&agent, fs::Permissions::from_mode(0o755)).unwrap();
        let orig_ks = d.path().join("orig.ks");
        let tmp_dir = d.path().join("tmp");
        fs::write(
            &orig_ks,
            "%anaconda\npwpolicy root --minlen=6\n%end\n\
             %post\necho dropped-post\n%end\n\
             services --enabled=sddm\n\
             user --name=conflict-fedora --password=bad\n",
        )
        .unwrap();
        let st = status_retry_etxtbsy(
            Command::new(&agent)
                .args(["ks-pre", "--mode", "live"])
                .env("GFL_KS_TMP_DIR", &tmp_dir)
                .env("GFL_ORIG_KS", &orig_ks),
        );
        assert!(st.success(), "gfl-agent ks-pre --mode live exited non-zero");
        let upstream = fs::read_to_string(tmp_dir.join("gfl-upstream-defaults.ks")).unwrap();
        assert!(upstream.contains("%anaconda"));
        assert!(upstream.contains("pwpolicy root"));
        assert!(upstream.contains("services --enabled=sddm"));
        assert!(!upstream.contains("dropped-post"));
        assert!(!upstream.contains("conflict-fedora"));
    }
}

#[test]
fn bazzite_atomic_pre_script_handles_percent_end_and_strips_conflicting_directives() {
    let cat = load_catalog();
    let mut intent = load_fixture("fedora-global.json");
    intent.target.distro_id = "bazzite-kde".into();
    intent.target.safety_mode = SafetyMode::FullWipeUnattended;
    let p = generate_payload(&intent, &cat).unwrap();
    assert_eq!(p.adapter_id, "fedora-atomic-v1");

    let safe_ks = p.overlay(KS_SAFE).unwrap().as_str().unwrap();
    let wipe_ks = p.overlay(KS_WIPE).unwrap().as_str().unwrap();

    // Safe entry MUST NOT have `--utc` even when wipe_enabled == true!
    assert!(safe_ks.contains(&format!("timezone {}\n", intent.localization.timezone)));
    assert!(wipe_ks.contains(&format!(
        "timezone {} --utc\n",
        intent.localization.timezone
    )));
    assert!(safe_ks.contains("/usr/local/share/goforlinux/setup-receipt.html"));
    let bazzite_wipe = p
        .boot_menu
        .entries
        .iter()
        .find(|e| e.kind == gfl_schema::BootEntryKind::FullWipe)
        .expect("Bazzite FullWipe boot entry");
    assert!(
        bazzite_wipe
            .extra_args
            .iter()
            .any(|a| a == "inst.ks=hd:LABEL=GOFORLINUX:/gfl/ks-wipe.cfg"),
        "Bazzite FullWipe must pass inst.ks: {:?}",
        bazzite_wipe.extra_args
    );

    // Execute the REAL compiled static `gfl-agent ks-pre --mode atomic` against a synthetic
    // upstream Bazzite Kickstart containing `ostreecontainer`, `%post ... %end`, and post-`%end` conflicts!
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        use std::os::unix::fs::PermissionsExt;
        let pre = extract_ks_section(safe_ks, "%pre ");
        assert!(pre.trim() == "/usr/local/bin/gfl-agent ks-pre --mode atomic");
        let d = tempfile::tempdir().unwrap();
        let agent = d.path().join("gfl-agent");
        fs::write(&agent, GFL_AGENT_BIN).unwrap();
        fs::set_permissions(&agent, fs::Permissions::from_mode(0o755)).unwrap();
        let orig_ks = d.path().join("orig.ks");
        let tmp_dir = d.path().join("tmp");
        fs::write(
            &orig_ks,
            "ostreecontainer --url=/run/install/repo/bazzite --transport=oci\n\
             %post\n\
             echo keep-me-inside-post\n\
             %end\n\
             user --name=conflict-user --password=bad\n\
             timezone UTC --utc\n\
             services --enabled=NetworkManager\n",
        )
        .unwrap();

        let st = status_retry_etxtbsy(
            Command::new(&agent)
                .args(["ks-pre", "--mode", "atomic"])
                .env("GFL_KS_TMP_DIR", &tmp_dir)
                .env("GFL_ORIG_KS", &orig_ks),
        );
        assert!(
            st.success(),
            "gfl-agent ks-pre --mode atomic exited non-zero"
        );

        let upstream = fs::read_to_string(tmp_dir.join("gfl-upstream-defaults.ks")).unwrap();
        assert!(upstream.contains("ostreecontainer --url=/run/install/repo/bazzite"));
        assert!(upstream.contains("echo keep-me-inside-post"));
        assert!(upstream.contains("%end"));
        assert!(upstream.contains("services --enabled=NetworkManager"));
        assert!(
            !upstream.contains("conflict-user"),
            "ks-pre must reset section at %end and strip post-%end conflicting `user`:\n{upstream}"
        );
        assert!(
            !upstream.contains("timezone UTC"),
            "ks-pre must strip post-%end conflicting `timezone`:\n{upstream}"
        );
    }
}

#[test]
fn linux_togo_seed_files_executed_by_real_gfl_agent_seed_and_wipe_secrets() {
    let cat = load_catalog();
    let intent = load_fixture("ubuntu-cn-wipe.json");
    let distro = cat.distro(&intent.target.distro_id).unwrap();

    let files = generate_togo_seed_files(&intent, distro, &cat, &BTreeMap::new()).unwrap();
    let find = |suffix: &str| {
        files
            .iter()
            .find(|f| f.path == format!("{TOGO_SEED_DIR}/{suffix}"))
            .unwrap_or_else(|| panic!("missing To-Go seed file {suffix}"))
    };

    let meta_file = find("plan-meta.json");
    let secrets_file = find("plan-secrets.json");
    let agent_file = find("gfl-agent");
    assert!(agent_file.contents.starts_with(b"\x7fELF"));
    let secrets: TargetPlanSecrets = serde_json::from_str(secrets_file.as_str().unwrap()).unwrap();
    assert_eq!(
        secrets.password_sha512.as_deref(),
        Some(intent.identity.password_sha512.as_str())
    );
    assert!(!meta_file.as_str().unwrap().contains("$6$"));

    // Run the REAL static `gfl-agent togo-init --action grow-and-seed` in a tempdir root + seed!
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let root_dir = d.path().join("rootfs");
        let seed_dir = d.path().join("gflseed");
        fs::create_dir_all(root_dir.join("etc")).unwrap();
        fs::write(
            root_dir.join("etc/fstab"),
            "LABEL=GFLROOT / btrfs defaults 0 0\n/swapfile none swap sw 0 0\n",
        )
        .unwrap();

        for f in &files {
            let p = seed_dir.join(&f.path);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(&p, &f.contents).unwrap();
        }
        let agent_bin = d.path().join("gfl-agent");
        fs::write(&agent_bin, &agent_file.contents).unwrap();
        fs::set_permissions(&agent_bin, fs::Permissions::from_mode(0o755)).unwrap();

        let out = output_retry_etxtbsy(Command::new(&agent_bin).args([
            "togo-init",
            "--action",
            "grow-and-seed",
            "--root-prefix",
            root_dir.to_str().unwrap(),
            "--seed-dir",
            seed_dir.to_str().unwrap(),
        ]));
        assert!(
            out.status.success(),
            "gfl-agent togo-init failed:\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );

        // Verify user & password hash seeded, fstab hardened, and GFLSEED secrets wiped!
        let passwd = fs::read_to_string(root_dir.join("etc/passwd")).unwrap();
        assert!(passwd.contains(&format!("{}:", intent.identity.username)));
        let shadow = fs::read_to_string(root_dir.join("etc/shadow")).unwrap();
        assert!(shadow.contains(&intent.identity.password_sha512));

        let fstab = fs::read_to_string(root_dir.join("etc/fstab")).unwrap();
        assert!(!fstab.contains("swap"));
        assert!(fstab.contains("compress=zstd:1"));
        assert!(fstab.contains("noatime"));

        // Installed persistent plan-secrets.json must be 0600 and have password_sha512 stripped!
        let installed_secrets_path = root_dir.join(PLAN_SECRETS_PATH.trim_start_matches('/'));
        assert_eq!(
            fs::metadata(&installed_secrets_path)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        let installed_secrets: TargetPlanSecrets =
            serde_json::from_str(&fs::read_to_string(&installed_secrets_path).unwrap()).unwrap();
        assert!(installed_secrets.password_sha512.is_none());

        // Ephemeral GFLSEED secrets must have been overwritten & unlinked!
        assert!(
            !seed_dir
                .join(format!("{TOGO_SEED_DIR}/plan-secrets.json"))
                .exists()
        );
        assert!(
            !seed_dir
                .join(format!("{TOGO_SEED_DIR}/goforlinux-wifi.nmconnection"))
                .exists()
        );
        assert!(seed_dir.join("gfl-seeded.done").is_file());
        assert!(
            root_dir
                .join("var/lib/goforlinux/togo-seeded.done")
                .is_file()
        );
        // Fresh `gfl-agent` copied into `/usr/local/bin/gfl-agent`!
        assert!(root_dir.join("usr/local/bin/gfl-agent").is_file());

        // Run `gfl-agent doctor --json` against the seeded To-Go root!
        let doc = output_retry_etxtbsy(
            Command::new(root_dir.join("usr/local/bin/gfl-agent")).args([
                "doctor",
                "--json",
                "--root-prefix",
                root_dir.to_str().unwrap(),
            ]),
        );
        assert!(doc.status.success());
        let rep: serde_json::Value = serde_json::from_slice(&doc.stdout).unwrap();
        assert_eq!(rep["distro_id"], "ubuntu-26.04-lts-desktop");
        assert_eq!(rep["rtc_clock"], "UTC");
    }
}

#[test]
fn setup_receipt_renders_valid_qr_svg_and_escapes_html_injection() {
    let cat = load_catalog();
    let intent = load_fixture("ubuntu-global.json");
    let mut distro = cat.distro(&intent.target.distro_id).unwrap().clone();
    distro.name = "Ubuntu <script>alert(1)</script>".into();
    let ctx = gfl_adapter::context::ProvisionContext::build(&intent, &distro, &cat).unwrap();
    let html = gfl_adapter::receipt::render_setup_receipt_html(&ctx);
    assert!(html.contains("<svg "));
    assert!(html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
    assert!(!html.contains("<script>alert(1)</script>"));
}

#[test]
fn ubuntu_ventoy_isolates_secrets_out_of_yaml_and_use_mirrors_false_forces_official_sources() {
    let cat = load_catalog();
    let mut intent = load_fixture("ubuntu-cn-wipe.json");
    intent.network.wifi = Some(gfl_schema::WifiConfig {
        ssid: "CorpWiFi".into(),
        psk: Some("SuperSecretWifiPass123!".into()),
        security: None,
        hidden: false,
        inherited_from_windows: false,
    });
    intent.network.proxy = gfl_schema::ProxyConfig {
        mode: gfl_schema::ProxyMode::Manual,
        http_url: Some("http://proxyuser:ProxySecret999@10.0.0.2:7890".into()),
        https_url: Some("http://proxyuser:ProxySecret999@10.0.0.2:7890".into()),
        no_proxy: "localhost,127.0.0.1".into(),
        apply_to_target: true,
    };

    let payload = gfl_adapter::generate_payload(&intent, &cat).unwrap();
    let vt_yaml = payload
        .ventoy_files
        .iter()
        .find(|f| f.path.ends_with("-safe.yaml"))
        .expect("Ubuntu Ventoy safe YAML");
    let yaml_str = std::str::from_utf8(&vt_yaml.contents).unwrap();
    assert!(
        !yaml_str.contains("base64 -d"),
        "Ubuntu Ventoy YAML must not embed base64 secrets: {yaml_str}"
    );
    assert!(
        !yaml_str.contains("SuperSecretWifiPass123!"),
        "Wi-Fi PSK leaked into Ubuntu Ventoy YAML"
    );
    assert!(
        !yaml_str.contains("ProxySecret999"),
        "Proxy password leaked into Ubuntu Ventoy YAML"
    );
    assert!(
        yaml_str.contains("stage-payload") && yaml_str.contains("--ventoy-subdir"),
        "Ubuntu Ventoy YAML must invoke gfl-agent stage-payload"
    );

    // Shared bridge tar.gz must be strictly secret-free (contains ONLY gfl-agent + initramfs hooks,
    // zero `var/lib/gfl-vp/` or credentials that would outlive a deleted profile).
    let bridge = payload
        .ventoy_files
        .iter()
        .find(|f| f.path.ends_with("-agent-bridge.tar.gz"))
        .unwrap();
    let entries = parse_tar_ustar(&gunzip(&bridge.contents));
    assert!(
        entries.contains_key("usr/local/bin/gfl-agent"),
        "bridge tar.gz must carry usr/local/bin/gfl-agent"
    );
    assert!(
        entries
            .keys()
            .all(|k| !k.starts_with("var/lib/gfl-vp/") && !k.ends_with("plan-secrets.json")),
        "shared bridge tar.gz must not embed per-profile var/lib/gfl-vp/ or secrets"
    );
    for (k, (_, _, body)) in &entries {
        if let Ok(s) = std::str::from_utf8(body) {
            assert!(
                !s.contains("ProxySecret999") && !s.contains("SuperSecretWifiPass123!"),
                "secret leaked into shared bridge tar.gz entry `{k}`"
            );
        }
    }

    // Per-profile staged payload directory carries manifest + isolated plan-secrets.json.
    let secrets_overlay = payload
        .ventoy_files
        .iter()
        .find(|f| f.path.contains("-payload/") && f.path.ends_with("plan-secrets.json"))
        .expect("per-profile Ventoy payload dir must carry staged plan-secrets.json");
    assert!(
        std::str::from_utf8(&secrets_overlay.contents)
            .unwrap()
            .contains("ProxySecret999")
    );

    // Now disable mirrors (`use_mirrors = false`) even under China profile -> strictly official URLs!
    intent.mirrors.use_mirrors = false;
    intent.mirrors.pkg = vec!["https://mirrors.tuna.tsinghua.edu.cn/ubuntu".into()];
    intent.mirrors.flathub = vec!["https://mirrors.sjtu.edu.cn/flathub".into()];
    let distro = cat.distro(&intent.target.distro_id).unwrap();
    let ctx = gfl_adapter::context::ProvisionContext::build(&intent, distro, &cat).unwrap();
    assert_eq!(ctx.pkg_mirrors, vec!["https://archive.ubuntu.com/ubuntu"]);
    assert_eq!(ctx.flathub_mirrors, vec!["https://dl.flathub.org/repo"]);
    let meta = ctx.build_plan_meta();
    assert!(!meta.use_mirrors);
    assert!(!meta.dnf_override);
}

#[test]
fn host_only_and_apply_to_target_false_proxies_never_propagate_to_target_payloads() {
    let cat = load_catalog();
    let base = load_fixture("ubuntu-cn-wipe.json");

    // 1. Default `apply_to_target: false` with routable LAN proxy -> never written to target OS.
    let mut host_only_scope = base.clone();
    host_only_scope.network.proxy = ProxyConfig {
        mode: ProxyMode::Manual,
        http_url: Some("http://192.168.1.2:7890".into()),
        https_url: Some("http://192.168.1.2:7890".into()),
        no_proxy: "localhost,127.0.0.1".into(),
        apply_to_target: false,
    };
    host_only_scope
        .validate()
        .expect("host-only scope is valid");
    let p_host = generate_payload(&host_only_scope, &cat).unwrap();
    let ud_host: serde_yaml::Value = serde_yaml::from_str(
        p_host
            .overlay(&format!("{SEED_DIR}/user-data"))
            .unwrap()
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert!(
        ud_host["autoinstall"]["proxy"].is_null(),
        "apply_to_target=false must not emit autoinstall.proxy"
    );
    let sec_host: TargetPlanSecrets = serde_json::from_str(
        find_staged_file(&p_host.overlay_files, "plan-secrets.json")
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert!(sec_host.proxy_http.is_none());
    assert!(sec_host.proxy_https.is_none());
    assert!(sec_host.no_proxy.is_empty());

    // 2. `apply_to_target: true` + loopback `127.0.0.1:7890` -> rejected by validate() AND
    //    defense-in-depth stripped by ProvisionContext / Ubuntu adapter even if validate() is bypassed.
    let mut loopback_target = base.clone();
    loopback_target.network.proxy = ProxyConfig {
        mode: ProxyMode::Manual,
        http_url: Some("http://127.0.0.1:7890".into()),
        https_url: Some("http://127.0.0.1:7890".into()),
        no_proxy: "localhost,127.0.0.1".into(),
        apply_to_target: true,
    };
    assert!(loopback_target.validate().is_err());
    assert!(generate_payload(&loopback_target, &cat).is_err());
    let distro = cat.distro(&loopback_target.target.distro_id).unwrap();
    let ctx =
        gfl_adapter::context::ProvisionContext::build(&loopback_target, distro, &cat).unwrap();
    let sec_loop = ctx.build_plan_secrets(false);
    assert!(sec_loop.proxy_http.is_none());
    assert!(sec_loop.proxy_https.is_none());
    assert!(sec_loop.no_proxy.is_empty());

    // 3. `apply_to_target: true` + empty `http_url: Some("")` + routable `https_url` -> propagates cleanly!
    let mut https_only = base;
    https_only.network.proxy = ProxyConfig {
        mode: ProxyMode::Manual,
        http_url: Some("".into()),
        https_url: Some("http://192.168.1.2:7890".into()),
        no_proxy: "localhost,127.0.0.1".into(),
        apply_to_target: true,
    };
    let ctx_https =
        gfl_adapter::context::ProvisionContext::build(&https_only, distro, &cat).unwrap();
    let sec_https = ctx_https.build_plan_secrets(false);
    assert!(sec_https.proxy_http.is_none());
    assert_eq!(
        sec_https.proxy_https.as_deref(),
        Some("http://192.168.1.2:7890")
    );
    assert_eq!(sec_https.no_proxy, "localhost,127.0.0.1");
}
