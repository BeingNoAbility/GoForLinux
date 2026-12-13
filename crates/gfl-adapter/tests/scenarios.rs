//! End-to-end adapter tests over the four reference scenarios
//! (Ubuntu/Fedora × global/cn, safe/wipe) plus secret isolation, single-disk wipe guards,
//! chroot-safe NVIDIA/Secure Boot tri-state handling, and captive-portal/laptop hardening.

#[cfg(target_os = "linux")]
use std::os::unix::fs::PermissionsExt;
#[cfg(target_os = "linux")]
use std::path::Path;
use std::path::PathBuf;
#[cfg(target_os = "linux")]
use std::process::Command;

use gfl_adapter::context::ProvisionContext;
use gfl_adapter::fedora::{ANACONDA_LIVE_DEFAULTS_KS, UPDATES_SAFE, UPDATES_WIPE};
use gfl_adapter::generate_payload;
use gfl_adapter::ubuntu::{PAYLOAD_DIR, VM_PAYLOAD_DIR, staged_payload_filename};
use gfl_schema::{BootEntryKind, GeneratedPayload, ProxyMode, RemoteCatalog, UserIntent};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn catalog() -> RemoteCatalog {
    serde_json::from_str(&std::fs::read_to_string(root().join("catalog/catalog.v1.json")).unwrap())
        .unwrap()
}

fn intent(name: &str) -> UserIntent {
    serde_json::from_str(
        &std::fs::read_to_string(root().join("tests/fixtures").join(name)).unwrap(),
    )
    .unwrap()
}

fn generate(name: &str) -> (UserIntent, GeneratedPayload) {
    let i = intent(name);
    let p = generate_payload(&i, &catalog()).unwrap_or_else(|e| panic!("{name}: {e}"));
    (i, p)
}

fn text<'a>(p: &'a GeneratedPayload, path: &str) -> &'a str {
    p.overlay(path)
        .unwrap_or_else(|| panic!("missing {path}"))
        .as_str()
        .unwrap()
}

#[cfg(target_os = "linux")]
fn bash_ok(script: &str) -> String {
    let o = Command::new("bash").arg("-c").arg(script).output().unwrap();
    assert!(
        o.status.success(),
        "bash failed: {}\n{}",
        String::from_utf8_lossy(&o.stderr),
        script
    );
    String::from_utf8_lossy(&o.stdout).into_owned()
}

#[cfg(target_os = "linux")]
fn bash_syntax_ok(label: &str, content: &str) {
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("s.sh");
    std::fs::write(&f, content).unwrap();
    let o = Command::new("bash").arg("-n").arg(&f).output().unwrap();
    assert!(
        o.status.success(),
        "{label}: bash -n failed: {}",
        String::from_utf8_lossy(&o.stderr)
    );
}

/// Pure-Rust RFC 4648 standard base64 decoder (ignoring ASCII whitespace) so embedded payload
/// verification runs identically on Windows and Linux without external shell binaries.
fn decode_base64_standard(input: &str) -> Vec<u8> {
    fn val(b: u8) -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }

    let filtered: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    assert!(
        filtered.len().is_multiple_of(4),
        "base64 length must be a multiple of 4"
    );
    let mut out = Vec::with_capacity(filtered.len() / 4 * 3);
    for chunk in filtered.as_chunks::<4>().0 {
        let a = val(chunk[0]).expect("valid base64 char 0");
        let b = val(chunk[1]).expect("valid base64 char 1");
        out.push((a << 2) | (b >> 4));
        if chunk[2] != b'=' {
            let c = val(chunk[2]).expect("valid base64 char 2");
            out.push((b << 4) | (c >> 2));
            if chunk[3] != b'=' {
                let d = val(chunk[3]).expect("valid base64 char 3");
                out.push((c << 6) | d);
            }
        } else {
            assert_eq!(chunk[3], b'=', "invalid base64 padding");
        }
    }
    out
}

/// Pull every embedded base64 file out of a Ventoy standalone `user-data` template.
fn decode_ventoy_embedded_files(user_data: &str) -> Vec<(String, Vec<u8>)> {
    let doc: serde_yaml::Value = serde_yaml::from_str(user_data).unwrap();
    let cmds = doc["autoinstall"]["late-commands"].as_sequence().unwrap();
    let mut out = Vec::new();
    for c in cmds {
        let c = c.as_str().unwrap();
        if let Some(rest) = c.split("&& printf %s ").nth(1) {
            let (b64, tail) = rest
                .split_once(" | base64 -d > \"${GFL_TARGET_PREFIX:-}/target")
                .unwrap();
            let path = tail.split('"').next().unwrap().to_string();
            out.push((path, decode_base64_standard(b64)));
        }
    }
    out
}

/// Read a staged payload file by suffix (e.g. `-gfl.env` or `.nmconnection`) from `overlay_files`.
fn staged_overlay_file<'a>(p: &'a GeneratedPayload, suffix: &str) -> &'a [u8] {
    &p.overlay_files
        .iter()
        .find(|f| f.path.starts_with(&format!("{PAYLOAD_DIR}/")) && f.path.ends_with(suffix))
        .unwrap_or_else(|| panic!("missing staged overlay file *{suffix}"))
        .contents
}

#[test]
fn ubuntu_global_safe_user_data() {
    let (i, p) = generate("ubuntu-global.json");
    let ud = text(&p, "gfl/seed/user-data");
    assert!(ud.starts_with("#cloud-config\n"));
    assert!(
        !ud.contains("base64 -d"),
        "staged user-data must not inline base64 blobs into Subiquity logs"
    );
    assert!(
        !ud.contains("pa$$") && !ud.contains("`id`"),
        "Wi-Fi PSK must never appear in user-data"
    );

    let doc: serde_yaml::Value = serde_yaml::from_str(ud).unwrap();
    let ai = &doc["autoinstall"];
    assert_eq!(ai["version"], 1);
    assert_eq!(ai["refresh-installer"]["update"], false);
    assert_eq!(ai["interactive-sections"][0], "storage");
    assert!(
        ai.get("storage").is_none(),
        "safe mode must not define storage"
    );
    assert_eq!(ai["keyboard"]["layout"], "de");
    assert_eq!(ai["keyboard"]["variant"], "nodeadkeys");
    assert_eq!(ai["identity"]["username"], "alex");
    assert_eq!(
        ai["identity"]["password"].as_str().unwrap(),
        i.identity.password_sha512
    );
    assert_eq!(ai["apt"]["geoip"], false);
    assert_eq!(ai["apt"]["primary"][0]["uri"], "https://ftp.fau.de/ubuntu");
    assert_eq!(ai["drivers"]["install"], false);
    assert_eq!(ai["oem"]["install"], false);
    assert_eq!(ai["source"]["search_drivers"], false);
    assert!(
        p.overlay("gfl/seed-wipe/user-data").is_none(),
        "no wipe seed unless requested"
    );

    // Every InstalledFile is staged in both `gfl/payload/*` and CIDATA `gfl-payload/*`.
    let cat = catalog();
    let ctx = ProvisionContext::build(&i, cat.distro(&i.target.distro_id).unwrap(), &cat).unwrap();
    for (idx, f) in ctx.installed_files().iter().enumerate() {
        assert!(
            !f.contents.contains(&b'\r'),
            "Linux provisioning asset {} must never contain CR (\\r) bytes on any host OS",
            f.path
        );
        let name = staged_payload_filename(idx, f);
        let ov = p
            .overlay(&format!("{PAYLOAD_DIR}/{name}"))
            .unwrap_or_else(|| panic!("missing overlay {PAYLOAD_DIR}/{name}"));
        assert_eq!(ov.contents, f.contents);
        let vm = p
            .vm_seed_files
            .iter()
            .find(|vf| vf.path == format!("{VM_PAYLOAD_DIR}/{name}"))
            .unwrap_or_else(|| panic!("missing vm_seed {VM_PAYLOAD_DIR}/{name}"));
        assert_eq!(vm.contents, f.contents);
    }

    let titles: Vec<_> = p.boot_menu.entries.iter().map(|e| e.kind).collect();
    assert_eq!(titles, [BootEntryKind::SafeInstall, BootEntryKind::TryLive]);
    assert!(
        p.boot_menu.entries.iter().all(|e| e.title.is_ascii()),
        "GRUB titles stay ASCII"
    );
}

#[test]
fn ubuntu_staged_payload_materializes_files_and_isolates_wifi_and_proxy_secrets() {
    let mut i = intent("ubuntu-global.json");
    i.network.proxy.mode = ProxyMode::Manual;
    i.network.proxy.http_url = Some("http://corpuser:UltraSecretProxyToken42@10.0.0.2:8080".into());
    i.network.proxy.https_url = None;

    let cat = catalog();
    let p = generate_payload(&i, &cat).unwrap();

    // Ventoy user-data embeds `0600 gfl.env` in base64 `late-commands`, so its `autoinstall.proxy`
    // field MUST still omit credentials (never leaking plaintext credentials into Subiquity logs).
    for vt in &p.ventoy_files {
        let vt_doc: serde_yaml::Value = serde_yaml::from_str(vt.as_str().unwrap()).unwrap();
        assert!(
            vt_doc["autoinstall"].get("proxy").is_none(),
            "authenticated proxy must never be injected into autoinstall.proxy (even in Ventoy)"
        );
    }

    // `socks5://` and `socks5h://` proxies must also be omitted from `autoinstall.proxy`.
    {
        let mut socks_i = i.clone();
        socks_i.network.proxy.http_url = Some("socks5://127.0.0.1:1080".into());
        let socks_p = generate_payload(&socks_i, &cat).unwrap();
        let socks_doc: serde_yaml::Value =
            serde_yaml::from_str(text(&socks_p, "gfl/seed/user-data")).unwrap();
        assert!(socks_doc["autoinstall"].get("proxy").is_none());
        let socks_vt: serde_yaml::Value =
            serde_yaml::from_str(socks_p.ventoy_files[0].as_str().unwrap()).unwrap();
        assert!(socks_vt["autoinstall"].get("proxy").is_none());
    }

    for ud in [
        text(&p, "gfl/seed/user-data"),
        p.vm_seed_files[0].as_str().unwrap(),
    ] {
        assert!(!ud.contains("base64 -d"), "no base64 in staged user-data");
        assert!(
            !ud.contains("UltraSecretProxyToken42"),
            "authenticated proxy password must not leak into user-data"
        );
        assert!(
            !ud.contains("pa$$"),
            "Wi-Fi PSK must not leak into user-data"
        );
        let b64_secret = "VWx0cmFTZWNyZXRQcm94eVRva2VuNDI";
        assert!(
            !ud.contains(b64_secret),
            "base64-encoded proxy secret must not appear in user-data"
        );
    }

    let doc: serde_yaml::Value = serde_yaml::from_str(text(&p, "gfl/seed/user-data")).unwrap();
    let stage_cmd = doc["autoinstall"]["late-commands"][0].as_str().unwrap();
    assert!(stage_cmd.contains("install -D -m "));

    let env = String::from_utf8(staged_overlay_file(&p, "-gfl.env").to_vec()).unwrap();
    assert!(env.contains("GFL_FAMILY='ubuntu'\n"), "{env}");
    assert!(env.contains("GFL_UBUNTU_CODENAME='resolute'\n"), "{env}");
    assert!(env.contains("GFL_GAMING='1'\n"), "{env}");
    assert!(
        env.contains("GFL_PROXY_HTTPS='http://corpuser:UltraSecretProxyToken42@10.0.0.2:8080'\n"),
        "{env}"
    );
    assert!(!env.contains("word"), "Wi-Fi PSK must not be in gfl.env");

    #[cfg(target_os = "linux")]
    {
        // Execute `late-commands[0]` against a mock `/cdrom/gfl/payload` tree and verify `/target` files + modes.
        bash_syntax_ok("ubuntu-staged-late-command", stage_cmd);

        let tmp = tempfile::tempdir().unwrap();
        let cdrom = tmp.path().join("cdrom");
        let target_prefix = tmp.path().join("mnt");
        for ov in &p.overlay_files {
            if ov.path.starts_with("gfl/payload/") {
                let dst = cdrom.join(&ov.path);
                std::fs::create_dir_all(dst.parent().unwrap()).unwrap();
                std::fs::write(&dst, &ov.contents).unwrap();
            }
        }
        let o = Command::new("sh")
            .arg("-c")
            .arg(stage_cmd)
            .env("GFL_CDROM_DIR", &cdrom)
            .env("GFL_TARGET_PREFIX", &target_prefix)
            .env("GFL_SKIP_HOST_PROBES", "1")
            .output()
            .unwrap();
        assert!(
            o.status.success(),
            "staged copy script failed: {}",
            String::from_utf8_lossy(&o.stderr)
        );

        let ctx =
            ProvisionContext::build(&i, cat.distro(&i.target.distro_id).unwrap(), &cat).unwrap();
        for f in ctx.installed_files() {
            let materialized = target_prefix.join(format!("target{}", f.path));
            assert_eq!(
                std::fs::read(&materialized).unwrap(),
                f.contents,
                "{}",
                f.path
            );
            let mode = std::fs::metadata(&materialized)
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, f.mode, "mode mismatch on {}", f.path);
        }

        let out = bash_ok(&format!(
            "{env}\nprintf '%s\\n' \"$GFL_FAMILY\" \"$GFL_UBUNTU_CODENAME\" \"$GFL_GAMING\" \"${{GFL_PKG_MIRRORS[0]}}\" \
             \"${{GFL_PKG_MIRRORS[-1]}}\" \"${{#GFL_FLATPAKS[@]}}\" \"${{GFL_APT_PACKAGES[*]}}\" \"${{GFL_DIRECT_IDS[*]}}\" \"$GFL_PROXY_HTTPS\""
        ));
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines[0], "ubuntu");
        assert_eq!(lines[1], "resolute");
        assert_eq!(lines[2], "1", "gaming preset enables gaming tools");
        assert_eq!(lines[3], "https://ftp.fau.de/ubuntu");
        assert_eq!(
            lines[4], "https://archive.ubuntu.com/ubuntu",
            "official mirror is the last fallback"
        );
        assert_eq!(lines[5], "5", "discord, heroic, protonup + vlc, spotify");
        assert_eq!(lines[6], "steam-installer");
        assert_eq!(lines[7], "chrome vscode");
        assert_eq!(
            lines[8], "http://corpuser:UltraSecretProxyToken42@10.0.0.2:8080",
            "authenticated proxy lives safely in 0600 gfl.env"
        );
    }

    let nm = String::from_utf8(staged_overlay_file(&p, ".nmconnection").to_vec()).unwrap();
    assert!(nm.contains("ssid=Home Net \"5G\" $HOME\n"), "{nm}");
    assert!(nm.contains("key-mgmt=wpa-psk"));
    assert!(nm.contains("psk=pa$$ 'word' \"x\" `id`"));
}

#[test]
fn ubuntu_cn_wipe_has_both_seeds_cn_mirrors_and_single_disk_guard() {
    let (i, p) = generate("ubuntu-cn-wipe.json");
    let wipe_raw = text(&p, "gfl/seed-wipe/user-data");
    assert!(
        !wipe_raw.contains("largest"),
        "FullWipeUnattended must never emit blind `size: largest`"
    );
    assert!(
        !wipe_raw.contains("12345678abc") && !wipe_raw.contains("base64 -d"),
        "wipe user-data must not leak Wi-Fi passphrase or inline base64"
    );
    let wipe: serde_yaml::Value = serde_yaml::from_str(wipe_raw).unwrap();
    let ai = &wipe["autoinstall"];
    assert_eq!(ai["storage"]["layout"]["name"], "direct");
    assert!(ai.get("interactive-sections").is_none());
    assert!(
        ai["early-commands"]
            .as_sequence()
            .is_some_and(|s| !s.is_empty()),
        "wipe mode must guard disk selection in early-commands"
    );
    assert_eq!(ai["proxy"], "http://192.168.1.2:7890");
    assert_eq!(
        ai["apt"]["primary"][0]["uri"],
        "https://mirrors.ustc.edu.cn/ubuntu"
    );
    assert!(
        p.overlay("gfl/seed/user-data").is_some(),
        "safe entry always exists"
    );
    let kinds: Vec<_> = p.boot_menu.entries.iter().map(|e| e.kind).collect();
    assert_eq!(
        kinds,
        [
            BootEntryKind::SafeInstall,
            BootEntryKind::TryLive,
            BootEntryKind::FullWipe
        ]
    );
    let wipe_entry = p
        .boot_menu
        .entries
        .iter()
        .find(|e| e.kind == BootEntryKind::FullWipe)
        .unwrap();
    assert!(wipe_entry.title.contains("ERASES ENTIRE DISK"));
    assert!(
        wipe_entry
            .extra_args
            .iter()
            .any(|a| a.contains("/cdrom/gfl/seed-wipe/"))
    );
    // VM seed uses the mode the user picked (wipe) + staged gfl-payload/*.
    let vm = p
        .vm_seed_files
        .iter()
        .find(|f| f.path == "user-data")
        .unwrap();
    assert!(vm.as_str().unwrap().contains("storage:"));
    assert!(vm.as_str().unwrap().contains("early-commands:"));
    assert_eq!(p.vm_seed_label, "CIDATA");

    // Ventoy standalone YAML templates stay self-contained AND include the wipe guard.
    assert_eq!(p.ventoy_files.len(), 2);
    let vt_wipe = p
        .ventoy_files
        .iter()
        .find(|f| f.path.ends_with("-full-wipe.yaml"))
        .unwrap()
        .as_str()
        .unwrap();
    assert!(vt_wipe.contains("early-commands:"));
    assert!(!vt_wipe.contains("largest"));
    let cat = catalog();
    let ctx = ProvisionContext::build(&i, cat.distro(&i.target.distro_id).unwrap(), &cat).unwrap();
    let vt_decoded = decode_ventoy_embedded_files(vt_wipe);
    assert_eq!(vt_decoded.len(), ctx.installed_files().len());
    for f in ctx.installed_files() {
        let got = &vt_decoded
            .iter()
            .find(|(path, _)| path == &f.path)
            .unwrap()
            .1;
        assert_eq!(got, &f.contents);
    }

    let env = String::from_utf8(staged_overlay_file(&p, "-gfl.env").to_vec()).unwrap();
    assert!(env.contains("GFL_IME='pinyin'\n"), "{env}");
    assert!(env.contains("GFL_CJK_FONTS='1'\n"), "{env}");
    assert!(
        env.contains("GFL_PROXY_HTTP='http://192.168.1.2:7890'\n")
            && env.contains("GFL_PROXY_HTTPS='http://192.168.1.2:7890'\n"),
        "single-port HTTP proxy must also populate GFL_PROXY_HTTPS:\n{env}"
    );

    #[cfg(target_os = "linux")]
    {
        let out = bash_ok(&format!(
            "{env}\nprintf '%s\\n' \"$GFL_IME\" \"$GFL_CJK_FONTS\" \"${{GFL_FLATHUB_MIRRORS[0]}}\" \"$GFL_PROXY_HTTP\" \"$GFL_PROXY_HTTPS\" \"${{GFL_FLATPAKS[*]}}\""
        ));
        let l: Vec<&str> = out.lines().collect();
        assert_eq!(l[0], "pinyin");
        assert_eq!(l[1], "1");
        assert_eq!(l[2], "https://mirrors.ustc.edu.cn/flathub");
        assert_eq!(l[3], "http://192.168.1.2:7890");
        assert_eq!(
            l[4], "http://192.168.1.2:7890",
            "single-port HTTP proxy must also populate GFL_PROXY_HTTPS"
        );
        assert_eq!(l[5], "com.qq.QQ com.wps.Office org.videolan.VLC");

        // Execute the Ubuntu `early-commands[0]` storage guard against synthetic /sys/block topologies!
        let guard_script = ai["early-commands"][0].as_str().unwrap();
        bash_syntax_ok("ubuntu-early-storage-guard", guard_script);

        // Case 1: Single internal NVMe (512 GiB) + USB installer stick + <8 GiB disk + /cdrom virtio stick.
        {
            let tmp = tempfile::tempdir().unwrap();
            let sys_block = tmp.path().join("sys/block");
            let pci_root = tmp.path().join("sys/devices/pci0000:00");
            let usb_root = pci_root.join("usb1/1-2");
            std::fs::create_dir_all(&pci_root).unwrap();
            std::fs::create_dir_all(&usb_root).unwrap();

            make_mock_block(&sys_block, "loop0", 4_000_000, false, false, &pci_root, &[]);
            make_mock_block(&sys_block, "sr0", 8_000_000, true, true, &pci_root, &[]);
            make_mock_block(
                &sys_block,
                "nvme0n1",
                1_000_000_000,
                false,
                false,
                &pci_root,
                &[],
            );
            make_mock_block(
                &sys_block,
                "sda",
                64_000_000,
                false,
                false,
                &usb_root,
                &["sda1"],
            );
            make_mock_block(&sys_block, "sdb", 8_000_000, false, false, &pci_root, &[]); // < 8 GiB
            make_mock_block(
                &sys_block,
                "vda",
                32_000_000,
                false,
                false,
                &pci_root,
                &["vda1"],
            );

            let mounts = tmp.path().join("mounts");
            std::fs::write(&mounts, "/dev/vda1 /cdrom vfat ro 0 0\n").unwrap();
            let ai_file = tmp.path().join("autoinstall.yaml");
            std::fs::write(&ai_file, wipe_raw).unwrap();
            let log_file = tmp.path().join("guard.log");

            run_guard(
                guard_script,
                &sys_block,
                &mounts,
                &tmp.path().join("by-label"),
                &ai_file,
                &log_file,
            );
            let updated: serde_yaml::Value =
                serde_yaml::from_str(&std::fs::read_to_string(&ai_file).unwrap()).unwrap();
            assert_eq!(
                updated["autoinstall"]["storage"]["layout"]["match"]["path"],
                "/dev/nvme0n1"
            );
            assert!(updated["autoinstall"].get("interactive-sections").is_none());
        }

        // Case 2: Multi-disk PC (512 GiB NVMe + 2 TiB SATA backup HDD) -> refuses blind wipe, goes interactive!
        {
            let tmp = tempfile::tempdir().unwrap();
            let sys_block = tmp.path().join("sys/block");
            let pci_root = tmp.path().join("sys/devices/pci0000:00");
            std::fs::create_dir_all(&pci_root).unwrap();
            make_mock_block(
                &sys_block,
                "nvme0n1",
                1_000_000_000,
                false,
                false,
                &pci_root,
                &[],
            );
            make_mock_block(
                &sys_block,
                "sda",
                4_000_000_000,
                false,
                false,
                &pci_root,
                &[],
            );

            let mounts = tmp.path().join("mounts");
            std::fs::write(&mounts, "").unwrap();
            let ai_file = tmp.path().join("autoinstall.yaml");
            std::fs::write(&ai_file, wipe_raw).unwrap();
            let log_file = tmp.path().join("guard.log");

            run_guard(
                guard_script,
                &sys_block,
                &mounts,
                &tmp.path().join("by-label"),
                &ai_file,
                &log_file,
            );
            let updated: serde_yaml::Value =
                serde_yaml::from_str(&std::fs::read_to_string(&ai_file).unwrap()).unwrap();
            assert!(
                updated["autoinstall"].get("storage").is_none(),
                "multi-disk system must drop autoinstall.storage"
            );
            assert_eq!(updated["autoinstall"]["interactive-sections"][0], "storage");
            let log = std::fs::read_to_string(&log_file).unwrap();
            assert!(log.contains("found 2 qualifying internal disk(s)"), "{log}");
        }

        // Case 3: Zero qualifying internal disks -> falls back to interactive storage.
        {
            let tmp = tempfile::tempdir().unwrap();
            let sys_block = tmp.path().join("sys/block");
            std::fs::create_dir_all(&sys_block).unwrap();
            let mounts = tmp.path().join("mounts");
            std::fs::write(&mounts, "").unwrap();
            let ai_file = tmp.path().join("autoinstall.yaml");
            std::fs::write(&ai_file, wipe_raw).unwrap();
            let log_file = tmp.path().join("guard.log");

            run_guard(
                guard_script,
                &sys_block,
                &mounts,
                &tmp.path().join("by-label"),
                &ai_file,
                &log_file,
            );
            let updated: serde_yaml::Value =
                serde_yaml::from_str(&std::fs::read_to_string(&ai_file).unwrap()).unwrap();
            assert!(updated["autoinstall"].get("storage").is_none());
            assert_eq!(updated["autoinstall"]["interactive-sections"][0], "storage");
        }
    }
}

#[cfg(target_os = "linux")]
fn make_mock_block(
    sys_block: &Path,
    name: &str,
    sectors: u64,
    ro: bool,
    removable: bool,
    device_target: &Path,
    partitions: &[&str],
) {
    let dir = sys_block.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("size"), format!("{sectors}\n")).unwrap();
    std::fs::write(dir.join("ro"), if ro { "1\n" } else { "0\n" }).unwrap();
    std::fs::write(dir.join("removable"), if removable { "1\n" } else { "0\n" }).unwrap();
    let dev_node = device_target.join(format!("dev-{name}"));
    std::fs::create_dir_all(&dev_node).unwrap();
    std::os::unix::fs::symlink(&dev_node, dir.join("device")).unwrap();
    for p in partitions {
        std::fs::create_dir_all(dir.join(p)).unwrap();
    }
}

#[cfg(target_os = "linux")]
fn run_guard(
    script: &str,
    sys_block: &Path,
    mounts: &Path,
    by_label: &Path,
    ai_file: &Path,
    log_file: &Path,
) {
    let o = Command::new("sh")
        .arg("-c")
        .arg(script)
        .env("GFL_SYS_BLOCK_DIR", sys_block)
        .env("GFL_PROCMOUNTS", mounts)
        .env("GFL_BY_LABEL_DIR", by_label)
        .env("GFL_AUTOINSTALL_PATH", ai_file)
        .env("GFL_STORAGE_GUARD_LOG", log_file)
        .env("GFL_SKIP_HOST_PROBES", "1")
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "guard failed: {}",
        String::from_utf8_lossy(&o.stderr)
    );
}

#[cfg(target_os = "linux")]
fn extract_kickstart_pre(ks: &str) -> &str {
    let (_, after) = ks
        .split_once("%pre --log=/tmp/goforlinux-ks-pre.log\n")
        .expect("%pre header");
    let (pre, _) = after.split_once("\n%end\n").expect("%pre %end");
    pre
}

#[test]
fn fedora_global_kickstart_and_live_updates_archive() {
    let (_, p) = generate("fedora-global.json");
    let ks = text(&p, "gfl/ks-safe.cfg");
    assert!(ks.contains("%include /tmp/gfl-upstream-defaults.ks\n"));
    assert!(ks.contains("%include /tmp/gfl-storage.ks\n"));
    assert!(ks.contains("graphical\n"));
    assert!(ks.contains("lang en_US.UTF-8\n"));
    assert!(ks.contains("keyboard --xlayouts='us'\n"));
    assert!(ks.contains("timezone America/Los_Angeles\n"));
    assert!(ks.contains(
        "user --name=sam --gecos=\"Sam O'Neil\" --groups=wheel --iscrypted --password=$6$"
    ));
    let top_level = ks.split("\n%pre ").next().unwrap();
    assert!(
        !top_level.contains("clearpart") && !top_level.contains("autopart"),
        "safe mode leaves top-level storage interactive"
    );
    assert!(p.overlay("gfl/ks-wipe.cfg").is_none());
    assert!(p.overlay(UPDATES_WIPE).is_none());

    // Kickstart `%` markers must only appear where we explicitly emit them (zero `%` lines inside %pre/%post).
    let markers: Vec<&str> = ks.lines().filter(|l| l.starts_with('%')).collect();
    assert_eq!(
        markers,
        [
            "%include /tmp/gfl-upstream-defaults.ks",
            "%include /tmp/gfl-storage.ks",
            "%pre --log=/tmp/goforlinux-ks-pre.log",
            "%end",
            "%post --nochroot --log=/tmp/goforlinux-ks-cache-mount.log",
            "%end",
            "%post --log=/var/log/goforlinux-ks-post.log",
            "%end",
            "%post --nochroot --log=/tmp/goforlinux-ks-cache-umount.log",
            "%end"
        ]
    );
    assert_eq!(p.boot_menu.grub_cfg_paths[0], "EFI/BOOT/grub.cfg");
    assert_eq!(p.boot_menu.default_kernel, "/boot/x86_64/loader/linux");
    assert_eq!(p.boot_menu.default_initrd, "/boot/x86_64/loader/initrd");
    assert_eq!(
        p.vm_seed_kernel_args,
        ["inst.updates=hd:LABEL=OEMDRV:/updates.img", "liveinst"],
        "VM OEMDRV seed overlays interactive-defaults.ks via inst.updates + liveinst on Fedora Live ISOs"
    );
    let safe = &p.boot_menu.entries[0];
    assert_eq!(
        safe.extra_args,
        [
            "inst.updates=file:///run/initramfs/live/gfl/updates-safe.img",
            "liveinst"
        ]
    );

    let updates_bytes = &p
        .overlay(UPDATES_SAFE)
        .expect("updates-safe.img overlay")
        .contents;
    assert_eq!(unpack_updates_img_ks(updates_bytes), ks);
}

#[cfg(target_os = "linux")]
#[test]
fn fedora_pre_preserves_upstream_defaults_and_guards_single_disk_wipe() {
    let (_, safe_p) = generate("fedora-global.json");
    let safe_pre = extract_kickstart_pre(text(&safe_p, "gfl/ks-safe.cfg"));
    bash_syntax_ok("fedora-safe-pre", safe_pre);

    let (_, wipe_p) = generate("fedora-cn-wipe.json");
    let wipe_pre = extract_kickstart_pre(text(&wipe_p, "gfl/ks-wipe.cfg"));
    bash_syntax_ok("fedora-wipe-pre", wipe_pre);

    let tmp = tempfile::tempdir().unwrap();
    let rootfsbase = tmp.path().join("rootfsbase");
    let anaconda_dir = rootfsbase.join("usr/share/anaconda");
    std::fs::create_dir_all(&anaconda_dir).unwrap();
    std::fs::write(
        anaconda_dir.join("interactive-defaults.ks"),
        "# Fedora Live defaults\n\
         %include /usr/share/anaconda/live-sub.ks\n\
         %ksappend /usr/share/anaconda/extra.ks\n\
         liveimg --url=\"file:///run/install/repo/LiveOS/squashfs.img\"\n\
         selinux --enforcing\n\
         graphical\n\
         lang fr_FR.UTF-8\n\
         keyboard us\n\
         timezone UTC\n\
         bootloader --location=mbr \\\n\
           --append=\"rhgb quiet\"\n\
         volgroup vg0 pv.01\n\
         logvol / --vgname=vg0 --size=8192 --name=root\n\
         btrfs / --data=single --label=fedora btrfs.01\n\
         raid / --level=1 --device=md0 raid.01 raid.02\n\
         mount /dev/sda1 /boot\n\
         nvdimm use --namespace=namespace0.0\n\
         clearpart --none\n\
         autopart\n\
         reboot --eject\n\
         %post\n\
         echo should_not_leak_into_include\n\
         %end\n",
    )
    .unwrap();

    // 1. Safe mode: upstream `%include`/`%ksappend` + `liveimg` + `selinux` preserved, controlled directives (including continuations) & `%post` stripped, storage empty.
    let ks_tmp_safe = tmp.path().join("tmp-safe");
    let o = Command::new("bash")
        .arg("-c")
        .arg(safe_pre)
        .env("GFL_ROOTFSBASE", &rootfsbase)
        .env("GFL_KS_TMP_DIR", &ks_tmp_safe)
        .output()
        .unwrap();
    assert!(o.status.success());
    let upstream_out =
        std::fs::read_to_string(ks_tmp_safe.join("gfl-upstream-defaults.ks")).unwrap();
    assert!(
        upstream_out.contains("%include /usr/share/anaconda/live-sub.ks"),
        "{upstream_out}"
    );
    assert!(
        upstream_out.contains("%ksappend /usr/share/anaconda/extra.ks"),
        "{upstream_out}"
    );
    assert!(upstream_out.contains("liveimg --url="), "{upstream_out}");
    assert!(
        upstream_out.contains("selinux --enforcing"),
        "{upstream_out}"
    );
    for forbidden in [
        "graphical",
        "lang ",
        "keyboard",
        "timezone",
        "bootloader",
        "--append=",
        "volgroup",
        "logvol",
        "btrfs ",
        "raid ",
        "mount ",
        "nvdimm",
        "clearpart",
        "autopart",
        "reboot",
        "%post",
        "should_not_leak_into_include",
    ] {
        assert!(
            !upstream_out.contains(forbidden),
            "leaked {forbidden} in:\n{upstream_out}"
        );
    }
    let safe_storage = std::fs::read_to_string(ks_tmp_safe.join("gfl-storage.ks")).unwrap();
    assert!(!safe_storage.contains("clearpart") && !safe_storage.contains("autopart"));

    // 2. Wipe mode with 1 internal NVMe + live USB backing `/run/initramfs/live`: pins `--only-use=nvme0n1`!
    let sys_one = tmp.path().join("sys-one");
    let pci = tmp.path().join("pci");
    let usb = pci.join("usb2/2-1");
    std::fs::create_dir_all(&usb).unwrap();
    make_mock_block(&sys_one, "nvme0n1", 500_000_000, false, false, &pci, &[]);
    make_mock_block(&sys_one, "sda", 64_000_000, false, true, &usb, &["sda1"]);
    make_mock_block(&sys_one, "vda", 32_000_000, false, false, &pci, &["vda1"]);
    let mounts = tmp.path().join("mounts");
    std::fs::write(&mounts, "/dev/vda1 /run/initramfs/live vfat ro 0 0\n").unwrap();

    let ks_tmp_one = tmp.path().join("tmp-one");
    let o = Command::new("bash")
        .arg("-c")
        .arg(wipe_pre)
        .env("GFL_ROOTFSBASE", &rootfsbase)
        .env("GFL_KS_TMP_DIR", &ks_tmp_one)
        .env("GFL_SYS_BLOCK_DIR", &sys_one)
        .env("GFL_PROCMOUNTS", &mounts)
        .env("GFL_BY_LABEL_DIR", tmp.path().join("by-label"))
        .env("GFL_SKIP_HOST_PROBES", "1")
        .output()
        .unwrap();
    assert!(o.status.success());
    let storage_one = std::fs::read_to_string(ks_tmp_one.join("gfl-storage.ks")).unwrap();
    assert_eq!(
        storage_one,
        "zerombr\n\
         ignoredisk --only-use=nvme0n1\n\
         clearpart --drives=nvme0n1 --all --initlabel --disklabel=gpt\n\
         autopart --type=btrfs\n"
    );

    // 3. Wipe mode with 2 internal disks (`nvme0n1` + `sdb`): drops back to interactive spoke!
    make_mock_block(&sys_one, "sdb", 2_000_000_000, false, false, &pci, &[]);
    let ks_tmp_two = tmp.path().join("tmp-two");
    let o = Command::new("bash")
        .arg("-c")
        .arg(wipe_pre)
        .env("GFL_ROOTFSBASE", &rootfsbase)
        .env("GFL_KS_TMP_DIR", &ks_tmp_two)
        .env("GFL_SYS_BLOCK_DIR", &sys_one)
        .env("GFL_PROCMOUNTS", &mounts)
        .env("GFL_BY_LABEL_DIR", tmp.path().join("by-label"))
        .env("GFL_SKIP_HOST_PROBES", "1")
        .output()
        .unwrap();
    assert!(o.status.success());
    let storage_two = std::fs::read_to_string(ks_tmp_two.join("gfl-storage.ks")).unwrap();
    assert!(
        !storage_two.contains("clearpart") && !storage_two.contains("autopart"),
        "multi-disk machine must not emit clearpart/autopart:\n{storage_two}"
    );
}

/// Every heredoc in the kickstart must decode to exactly the installed file.
#[test]
fn fedora_kickstart_embeds_files_losslessly() {
    let (i, p) = generate("fedora-cn-wipe.json");
    let ks = text(&p, "gfl/ks-wipe.cfg");
    assert!(
        ks.contains("graphical\n"),
        "full wipe uses graphical mode with satisfied storage spokes for visible progress"
    );
    assert!(ks.contains("%include /tmp/gfl-upstream-defaults.ks\n"));
    assert!(ks.contains("%include /tmp/gfl-storage.ks\n"));
    assert!(ks.contains("ignoredisk --only-use=$candidates\n"));
    assert!(ks.contains("clearpart --drives=$candidates --all --initlabel --disklabel=gpt\n"));
    let updates_wipe = &p.overlay(UPDATES_WIPE).expect("updates-wipe.img").contents;
    assert_eq!(unpack_updates_img_ks(updates_wipe), ks);

    let cat = catalog();
    let ctx = ProvisionContext::build(&i, cat.distro(&i.target.distro_id).unwrap(), &cat).unwrap();
    let expected = ctx.installed_files();
    let mut found = 0;
    let mut rest = ks;
    while let Some(start) = rest.find("base64 -d > ") {
        let after = &rest[start + "base64 -d > ".len()..];
        let (path, after) = after.split_once(" <<'GFL_B64_EOF'\n").unwrap();
        let (b64, after) = after.split_once("\nGFL_B64_EOF\n").unwrap();
        let decoded = decode_base64_standard(b64);
        let want = expected
            .iter()
            .find(|f| f.path == path)
            .unwrap_or_else(|| panic!("unexpected {path}"));
        assert_eq!(decoded, want.contents, "{path}");
        found += 1;
        rest = after;
    }
    assert_eq!(found, expected.len());

    let env = String::from_utf8(
        expected
            .iter()
            .find(|f| f.path.ends_with("gfl.env"))
            .unwrap()
            .contents
            .clone(),
    )
    .unwrap();
    assert!(env.contains("GFL_FAMILY='fedora'\n"), "{env}");
    assert!(env.contains("GFL_FEDORA_VERSION='45'\n"), "{env}");
    assert!(env.contains("GFL_DNF_OVERRIDE='1'\n"), "{env}");
    assert!(
        env.contains("https://mirrors.tuna.tsinghua.edu.cn/rpmfusion")
            && env.contains("https://download1.rpmfusion.org"),
        "{env}"
    );

    #[cfg(target_os = "linux")]
    {
        let out = bash_ok(&format!(
            "{env}\nprintf '%s\\n' \"$GFL_FAMILY\" \"$GFL_FEDORA_VERSION\" \"$GFL_DNF_OVERRIDE\" \"${{GFL_RPMFUSION_MIRRORS[0]}}\" \"${{GFL_RPMFUSION_MIRRORS[${{#GFL_RPMFUSION_MIRRORS[@]}}-1]}}\""
        ));
        let l: Vec<&str> = out.lines().collect();
        assert_eq!(
            l,
            [
                "fedora",
                "45",
                "1",
                "https://mirrors.tuna.tsinghua.edu.cn/rpmfusion",
                "https://download1.rpmfusion.org"
            ]
        );
    }
}

#[test]
fn fedora_global_keeps_metalink_and_resolves_rpmfusion_steam() {
    let i = intent("fedora-global.json");
    let cat = catalog();
    let ctx = ProvisionContext::build(&i, cat.distro(&i.target.distro_id).unwrap(), &cat).unwrap();
    let env = ctx.render_env();
    assert!(env.contains("GFL_DNF_OVERRIDE='0'\n"), "{env}");
    assert!(env.contains("GFL_DNF_NEEDS_RPMFUSION='1'\n"), "{env}");
    assert!(env.contains("GFL_DNF_PACKAGES=(\n  'steam'\n)\n"), "{env}");
    assert!(
        env.contains("GFL_DIRECT_IDS=(\n  'chrome'\n  'vscode'\n)\n"),
        "{env}"
    );

    #[cfg(target_os = "linux")]
    {
        let out = bash_ok(&format!(
            "{env}\nprintf '%s\\n' \"$GFL_DNF_OVERRIDE\" \"$GFL_DNF_NEEDS_RPMFUSION\" \"${{GFL_DNF_PACKAGES[*]}}\" \"${{GFL_DIRECT_IDS[*]}}\""
        ));
        let l: Vec<&str> = out.lines().collect();
        assert_eq!(l, ["0", "1", "steam", "chrome vscode"]);
    }
}

#[cfg(target_os = "linux")]
#[test]
fn all_scripts_pass_bash_syntax_check() {
    for f in [
        "ubuntu-global.json",
        "ubuntu-cn-wipe.json",
        "fedora-global.json",
        "fedora-cn-wipe.json",
    ] {
        let i = intent(f);
        let cat = catalog();
        let ctx =
            ProvisionContext::build(&i, cat.distro(&i.target.distro_id).unwrap(), &cat).unwrap();
        for file in ctx.installed_files() {
            if file.path.ends_with(".sh") || file.path.ends_with(".env") {
                bash_syntax_ok(
                    &format!("{f}:{}", file.path),
                    std::str::from_utf8(&file.contents).unwrap(),
                );
            }
        }
    }
}

#[test]
fn ventoy_and_readme_outputs() {
    let (_, p) = generate("fedora-cn-wipe.json");
    let v: serde_json::Value = serde_json::from_str(&p.ventoy_json).unwrap();
    assert_eq!(
        v["auto_install"][0]["image"],
        "/Fedora-KDE-Desktop-Live-45-1.4.x86_64.iso"
    );
    assert_eq!(
        v["auto_install"][0]["template"].as_array().unwrap().len(),
        2
    );
    assert_eq!(
        v["auto_install"][0]["template"][0],
        "/gfl/ventoy/fedora-kde-45--lisi-safe.ks"
    );
    assert_eq!(
        v["injection"][0]["archive"],
        "/gfl/ventoy/fedora-kde-45-live-bridge.tar.gz"
    );
    assert_eq!(p.ventoy_files.len(), 3);
    assert_eq!(p.boot_menu.timeout_secs, 15);
    let redacted = text(&p, "gfl/intent.redacted.json");
    assert!(!redacted.contains("rOSFkZBTX7k4"));

    let (_, u) = generate("ubuntu-global.json");
    assert!(text(&u, "gfl/README.txt").contains("Wi-Fi password"));
}

#[test]
fn invalid_intent_is_rejected_before_rendering() {
    let mut i = intent("ubuntu-global.json");
    i.identity.username = "root".into();
    assert!(generate_payload(&i, &catalog()).is_err());
    let mut i = intent("ubuntu-global.json");
    i.target.distro_id = "nonexistent".into();
    assert!(generate_payload(&i, &catalog()).is_err());
}

/// Exercise lib.sh's first-boot Flatpak stage with stubbed `flatpak`/`curl`:
/// the first two Flathub mirrors are broken, so installs must fail over to the third one,
/// and an app that never installs must be recorded for the Retry shortcut.
#[cfg(target_os = "linux")]
#[test]
fn flatpak_stage_fails_over_across_multiple_mirrors() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let bin = d.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    write_exec(
        &bin.join("flatpak"),
        r#"#!/usr/bin/env bash
state="$STUB_DIR/remote-url"
case "$1" in
  remote-add) exit 0 ;;
  remote-modify)
    for a in "$@"; do case $a in --url=*) echo "${a#--url=}" > "$state" ;; esac; done; exit 0 ;;
  info) grep -qx "$3" "$STUB_DIR/installed" 2>/dev/null; exit $? ;;
  install)
    id="${@: -1}"
    [ "$id" = "org.never.Works" ] && exit 1
    grep -q good "$state" || exit 1
    echo "$id" >> "$STUB_DIR/installed"; exit 0 ;;
esac
exit 0
"#,
    );
    write_exec(&bin.join("curl"), "#!/usr/bin/env bash\nexit 0\n");
    write_exec(
        &bin.join("timeout"),
        "#!/usr/bin/env bash\nshift\nexec \"$@\"\n",
    );

    let lib = std::fs::read_to_string(root().join("crates/gfl-adapter/assets/lib.sh")).unwrap();
    std::fs::write(d.join("lib.sh"), lib).unwrap();
    let script = format!(
        r#"
set -u
export PATH="{bin}:$PATH" STUB_DIR="{d}"
GFL_LIB_DIR="{d}" GFL_STATE_DIR="{d}/state" GFL_LOG="{d}/log"
GFL_FLATHUB_MIRRORS=( 'https://broken1.example/flathub' 'https://broken2.example/flathub' 'https://good.example/flathub' )
. "{d}/lib.sh"
gfl_flatpak_stage $(( $(date +%s) + 600 )) org.videolan.VLC com.spotify.Client org.never.Works
cat "{d}/installed"; echo ---; cat "{d}/state/failed"
"#,
        bin = bin.display(),
        d = d.display()
    );
    let out = bash_ok(&script);
    assert_eq!(
        out.trim(),
        "org.videolan.VLC\ncom.spotify.Client\n---\nflatpak:org.never.Works",
        "{out}"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn fedora_nvidia_secure_boot_defers_in_chroot_and_resolves_on_firstboot() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let bin = d.join("bin");
    std::fs::create_dir_all(&bin).unwrap();

    // Stub lspci reporting an NVIDIA GeForce GPU, rpm reporting rpmfusion already installed,
    // dnf recording installed packages, and mokutil absent/failing in chroot.
    write_exec(
        &bin.join("lspci"),
        "#!/usr/bin/env bash\necho '01:00.0 VGA compatible controller [0300]: NVIDIA Corporation AD104 [10de:2786]'\n",
    );
    write_exec(&bin.join("rpm"), "#!/usr/bin/env bash\nexit 0\n");
    write_exec(
        &bin.join("dnf"),
        "#!/usr/bin/env bash\necho \"$*\" >> \"$STUB_DIR/dnf.calls\"\nexit 0\n",
    );
    write_exec(&bin.join("mokutil"), "#!/usr/bin/env bash\nexit 1\n");

    let lib = root().join("crates/gfl-adapter/assets/lib.sh");
    let fedora_sh = root().join("crates/gfl-adapter/assets/distro-fedora.sh");

    // 1. Inside Stage 1 %post chroot (no efivars mounted): state is `unknown`, gfl_gpu_drivers returns 1!
    let efi_chroot = d.join("efi-chroot");
    std::fs::create_dir_all(efi_chroot.join("efivars")).unwrap();
    let out_chroot = bash_ok(&format!(
        r#"
set -u
export PATH="{bin}:$PATH" STUB_DIR="{d}"
GFL_STATE_DIR="{d}/state" GFL_LOG="{d}/log" GFL_USERNAME="nobody"
GFL_FORCE_IN_CHROOT=1 GFL_SYS_EFI_DIR="{efi}" GFL_ROOT_PREFIX="{d}/root1"
. "{lib}"
. "{fedora_sh}"
printf 'state=%s\n' "$(gfl_secure_boot_state)"
if gfl_step gpu "Checking graphics drivers" gfl_gpu_drivers; then
  echo "step=ok"
else
  echo "step=deferred"
fi
[ -e "{d}/state/step-gpu.done" ] && echo "latched=yes" || echo "latched=no"
"#,
        bin = bin.display(),
        d = d.display(),
        efi = efi_chroot.display(),
        lib = lib.display(),
        fedora_sh = fedora_sh.display(),
    ));
    assert!(out_chroot.contains("state=unknown\n"), "{out_chroot}");
    assert!(out_chroot.contains("step=deferred\n"), "{out_chroot}");
    assert!(
        out_chroot.contains("latched=no"),
        "must NOT latch step-gpu.done in chroot when Secure Boot is unknown:\n{out_chroot}"
    );
    assert!(!d.join("dnf.calls").exists());

    // 2. First boot with efivars SecureBoot = 0 (disabled): installs akmod-nvidia!
    let efi_off = d.join("efi-off");
    std::fs::create_dir_all(efi_off.join("efivars")).unwrap();
    std::fs::write(
        efi_off.join("efivars/SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c"),
        [0x06, 0x00, 0x00, 0x00, 0x00],
    )
    .unwrap();
    let out_off = bash_ok(&format!(
        r#"
set -u
export PATH="{bin}:$PATH" STUB_DIR="{d}"
GFL_STATE_DIR="{d}/state" GFL_LOG="{d}/log" GFL_USERNAME="nobody"
GFL_FORCE_IN_CHROOT=0 GFL_SYS_EFI_DIR="{efi}" GFL_ROOT_PREFIX="{d}/root2"
. "{lib}"
. "{fedora_sh}"
printf 'state=%s\n' "$(gfl_secure_boot_state)"
gfl_step gpu "Checking graphics drivers" gfl_gpu_drivers && echo "step=ok"
"#,
        bin = bin.display(),
        d = d.display(),
        efi = efi_off.display(),
        lib = lib.display(),
        fedora_sh = fedora_sh.display(),
    ));
    assert!(out_off.contains("state=disabled\nstep=ok"), "{out_off}");
    let dnf_calls = std::fs::read_to_string(d.join("dnf.calls")).unwrap();
    assert!(
        dnf_calls.contains("install akmod-nvidia xorg-x11-drv-nvidia-cuda"),
        "{dnf_calls}"
    );

    // 3. First boot with efivars SecureBoot = 1 (enabled): writes guide + .desktop launcher and returns 0!
    let efi_on = d.join("efi-on");
    std::fs::create_dir_all(efi_on.join("efivars")).unwrap();
    std::fs::write(
        efi_on.join("efivars/SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c"),
        [0x06, 0x00, 0x00, 0x00, 0x01],
    )
    .unwrap();
    let out_on = bash_ok(&format!(
        r#"
set -u
export PATH="{bin}:$PATH" STUB_DIR="{d}"
GFL_STATE_DIR="{d}/state-on" GFL_LOG="{d}/log" GFL_USERNAME="nobody"
GFL_FORCE_IN_CHROOT=0 GFL_SYS_EFI_DIR="{efi}" GFL_ROOT_PREFIX="{d}/root3"
. "{lib}"
. "{fedora_sh}"
printf 'state=%s\n' "$(gfl_secure_boot_state)"
gfl_step gpu "Checking graphics drivers" gfl_gpu_drivers && echo "step=ok"
"#,
        bin = bin.display(),
        d = d.display(),
        efi = efi_on.display(),
        lib = lib.display(),
        fedora_sh = fedora_sh.display(),
    ));
    assert!(out_on.contains("state=enabled\nstep=ok"), "{out_on}");
    let guide =
        std::fs::read_to_string(d.join("root3/usr/share/goforlinux/NVIDIA-SECURE-BOOT.txt"))
            .unwrap();
    assert!(guide.contains("rpmfusion.org/Howto/Secure%20Boot"));
    let launcher = std::fs::read_to_string(
        d.join("root3/usr/share/applications/goforlinux-nvidia-sb.desktop"),
    )
    .unwrap();
    assert!(launcher.contains("Setup NVIDIA Driver (Secure Boot Guide)"));

    // 4. Non-chroot Legacy BIOS boot (/sys/firmware/efi absent) -> `disabled`.
    let out_bios = bash_ok(&format!(
        r#"
export PATH="{bin}:$PATH"
GFL_FORCE_IN_CHROOT=0 GFL_SYS_EFI_DIR="{d}/no-such-efi"
. "{lib}"
gfl_secure_boot_state
"#,
        bin = bin.display(),
        d = d.display(),
        lib = lib.display(),
    ));
    assert_eq!(out_bios.trim(), "disabled");

    // 5. Non-chroot UEFI VM/motherboard with populated `efivars` but NO `SecureBoot-*` variable
    //    (e.g. QEMU `OVMF_CODE_4M.fd` without Secure Boot) -> `disabled` and installs `akmod-nvidia`!
    let efi_nosb = d.join("efi-nosb");
    std::fs::create_dir_all(efi_nosb.join("efivars")).unwrap();
    std::fs::write(
        efi_nosb.join("efivars/Boot0001-8be4df61-93ca-11d2-aa0d-00e098032b8c"),
        [0x07, 0x00, 0x00, 0x00, 0x01, 0x00],
    )
    .unwrap();
    let _ = std::fs::remove_file(d.join("dnf.calls"));
    let out_nosb = bash_ok(&format!(
        r#"
set -u
export PATH="{bin}:$PATH" STUB_DIR="{d}"
GFL_STATE_DIR="{d}/state-nosb" GFL_LOG="{d}/log" GFL_USERNAME="nobody"
GFL_FORCE_IN_CHROOT=0 GFL_SYS_EFI_DIR="{efi}" GFL_ROOT_PREFIX="{d}/root4"
. "{lib}"
. "{fedora_sh}"
printf 'state=%s\n' "$(gfl_secure_boot_state)"
gfl_step gpu "Checking graphics drivers" gfl_gpu_drivers && echo "step=ok"
"#,
        bin = bin.display(),
        d = d.display(),
        efi = efi_nosb.display(),
        lib = lib.display(),
        fedora_sh = fedora_sh.display(),
    ));
    assert!(out_nosb.contains("state=disabled\nstep=ok"), "{out_nosb}");
    let dnf_nosb = std::fs::read_to_string(d.join("dnf.calls")).unwrap();
    assert!(
        dnf_nosb.contains("install akmod-nvidia xorg-x11-drv-nvidia-cuda"),
        "{dnf_nosb}"
    );
}

#[test]
fn captive_portal_magic_bytes_regdom_and_firstboot_unit_hardening() {
    let unit =
        std::fs::read_to_string(root().join("crates/gfl-adapter/assets/gfl-firstboot.service"))
            .unwrap();
    assert!(unit.contains("network-online.target"));
    assert!(unit.contains("NetworkManager-wait-online.service"));
    let provision =
        std::fs::read_to_string(root().join("crates/gfl-adapter/assets/provision.sh")).unwrap();
    assert!(provision.contains("exec env GFL_INHIBITED=1 systemd-inhibit"));
    assert!(provision.contains("sleep:handle-lid-switch:idle"));
    assert!(!provision.contains("sleep:handle-lid-switch:shutdown:idle"));
    assert!(provision.contains("gfl_apply_wifi_regdom"));

    #[cfg(target_os = "linux")]
    {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        let bin = d.join("bin");
        std::fs::create_dir_all(&bin).unwrap();

        // Stub curl serving HTML captive portal, corrupt binaries, 416-on-Range, or valid .deb/.rpm/OSTree payloads.
        write_exec(
            &bin.join("curl"),
            r#"#!/usr/bin/env bash
out=""
url=""
has_range=0
while [ $# -gt 0 ]; do
  case "$1" in
    -o) out="$2"; shift 2 ;;
    -r) has_range=1; shift 2 ;;
    --connect-timeout|--max-time|--retry|--speed-limit|--speed-time) shift 2 ;;
    -*) shift ;;
    *) url="$1"; shift ;;
  esac
done
emit() {
  if [ -n "$out" ]; then
    cat > "$out"
  else
    cat
  fi
}
case "$url" in
  *no-range-ok*)
    if [ "$has_range" = 1 ]; then
      exit 22
    fi
    printf 'REPO_METADATA_OK_AFTER_416_RETRY' | emit
    exit 23
    ;;
  *portal-doctype*) printf '  \n<!DOCTYPE html><html><body>Login</body></html>' | emit ;;
  *portal-html*) printf '\t<HTML lang="en"><body>Captive</body></HTML>' | emit ;;
  *valid-ostree*) printf '\x00\x01OSTREE_SUMMARY\x00\xff' | emit ;;
  *valid.deb) printf '!<arch>\ndebian-binary   ' | emit ;;
  *portal.deb) printf '<html><body>Hotel Wi-Fi Login</body></html>' | emit ;;
  *valid.rpm) printf '\xed\xab\xee\xdb\x03\x00\x00\x00' | emit ;;
  *portal.rpm) printf '<!doctype html><title>Sign in</title>' | emit ;;
esac
exit 0
"#,
        );
        write_exec(
            &bin.join("iw"),
            "#!/usr/bin/env bash\necho \"$*\" >> \"$STUB_DIR/iw.calls\"\n",
        );

        let lib = root().join("crates/gfl-adapter/assets/lib.sh");
        let out = bash_ok(&format!(
            r#"
set -u
export PATH="{bin}:$PATH" STUB_DIR="{d}"
GFL_LOG="{d}/log"
. "{lib}"
gfl_probe "https://mirror.example/portal-doctype" && echo "p1=accept" || echo "p1=reject"
gfl_probe "https://mirror.example/portal-html" && echo "p2=accept" || echo "p2=reject"
gfl_probe "https://mirror.example/valid-ostree" && echo "p3=accept" || echo "p3=reject"
gfl_probe "https://mirror.example/no-range-ok" && echo "p4=accept" || echo "p4=reject"

gfl_download "https://mirror.example/portal.deb" "{d}/a.deb" && echo "d1=accept" || echo "d1=reject"
gfl_download "https://mirror.example/valid.deb" "{d}/b.deb" && echo "d2=accept" || echo "d2=reject"
gfl_download "https://mirror.example/portal.rpm" "{d}/a.rpm" && echo "r1=accept" || echo "r1=reject"
gfl_download "https://mirror.example/valid.rpm" "{d}/b.rpm" && echo "r2=accept" || echo "r2=reject"

GFL_REGION=cn GFL_LOCALE=en_US.UTF-8 gfl_apply_wifi_regdom
GFL_REGION=global GFL_LOCALE=de_DE.UTF-8 gfl_apply_wifi_regdom
GFL_REGION=global GFL_LOCALE=en_GB.UTF-8 gfl_apply_wifi_regdom
cat "{d}/iw.calls"
"#,
            bin = bin.display(),
            d = d.display(),
            lib = lib.display(),
        ));
        assert!(
            out.contains("p1=reject\np2=reject\np3=accept\np4=accept\n"),
            "captive portal probe check failed:\n{out}"
        );
        assert!(
            out.contains("d1=reject\nd2=accept\nr1=reject\nr2=accept\n"),
            "package magic-byte check failed:\n{out}"
        );
        assert!(!d.join("a.deb").exists() && !d.join("a.rpm").exists());
        assert!(d.join("b.deb").exists() && d.join("b.rpm").exists());
        assert!(
            out.contains("reg set CN\nreg set DE\nreg set GB"),
            "Wi-Fi regdom hints failed:\n{out}"
        );
    }
}

/// Pure-Rust RFC 1952 stored-deflate gunzip + IEEE CRC-32 verifier so `updates.img` archives
/// are validated identically on Windows and Linux.
fn gunzip_stored_rfc1952(gz: &[u8]) -> Vec<u8> {
    assert!(gz.len() >= 18, "gzip stream too short");
    assert_eq!(&gz[..4], &[0x1f, 0x8b, 0x08, 0x00], "RFC 1952 header");
    let mut pos = 10usize;
    let mut raw = Vec::new();
    loop {
        let hdr = gz[pos];
        assert_eq!(hdr & 0b110, 0, "expected RFC 1951 stored block (BTYPE=00)");
        let is_final = (hdr & 1) != 0;
        let len = u16::from_le_bytes([gz[pos + 1], gz[pos + 2]]);
        let nlen = u16::from_le_bytes([gz[pos + 3], gz[pos + 4]]);
        assert_eq!(len, !nlen, "RFC 1951 stored block LEN/NLEN mismatch");
        pos += 5;
        let end = pos + usize::from(len);
        raw.extend_from_slice(&gz[pos..end]);
        pos = end;
        if is_final {
            break;
        }
    }
    assert_eq!(pos + 8, gz.len(), "RFC 1952 8-byte trailer");
    let expected_crc = u32::from_le_bytes(gz[pos..pos + 4].try_into().unwrap());
    let expected_isize = u32::from_le_bytes(gz[pos + 4..pos + 8].try_into().unwrap());

    let mut crc = 0xffff_ffffu32;
    for &b in &raw {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    assert_eq!(!crc, expected_crc, "RFC 1952 CRC-32 mismatch");
    assert_eq!(raw.len() as u32, expected_isize, "RFC 1952 ISIZE mismatch");
    raw
}

fn unpack_updates_img_ks(updates_bytes: &[u8]) -> String {
    let raw = gunzip_stored_rfc1952(updates_bytes);
    assert_eq!(raw.len() % 512, 0, "512-byte cpio block padding");
    let mut pos = 0usize;
    let mut found_ks = None;
    while pos + 110 <= raw.len() {
        assert_eq!(&raw[pos..pos + 6], b"070701", "SVR4 newc magic");
        let filesize =
            usize::from_str_radix(std::str::from_utf8(&raw[pos + 54..pos + 62]).unwrap(), 16)
                .unwrap();
        let namesize =
            usize::from_str_radix(std::str::from_utf8(&raw[pos + 94..pos + 102]).unwrap(), 16)
                .unwrap();
        let name_start = pos + 110;
        let name = std::str::from_utf8(&raw[name_start..name_start + namesize - 1]).unwrap();
        let mut data_start = name_start + namesize;
        while !data_start.is_multiple_of(4) {
            data_start += 1;
        }
        let data = &raw[data_start..data_start + filesize];
        if name == "TRAILER!!!" {
            break;
        }
        if name == ANACONDA_LIVE_DEFAULTS_KS {
            found_ks = Some(String::from_utf8(data.to_vec()).unwrap());
        }
        pos = data_start + filesize;
        while !pos.is_multiple_of(4) {
            pos += 1;
        }
    }

    // Also cross-verify with external `gzip` and `/bin/cpio` on Unix hosts.
    #[cfg(target_os = "linux")]
    {
        let dir = tempfile::tempdir().unwrap();
        let img_path = dir.path().join("updates.img");
        std::fs::write(&img_path, updates_bytes).unwrap();
        let cpio_out = dir.path().join("raw.cpio");
        bash_ok(&format!(
            "gzip -dc '{}' > '{}'",
            img_path.display(),
            cpio_out.display()
        ));
        assert_eq!(std::fs::read(&cpio_out).unwrap(), raw);

        if Command::new("bash")
            .arg("-c")
            .arg("command -v cpio >/dev/null 2>&1")
            .status()
            .unwrap()
            .success()
        {
            let unpack_dir = dir.path().join("unpacked");
            std::fs::create_dir_all(&unpack_dir).unwrap();
            bash_ok(&format!(
                "cd '{}' && gzip -dc '{}' | cpio -idu --quiet",
                unpack_dir.display(),
                img_path.display()
            ));
            let via_cpio =
                std::fs::read_to_string(unpack_dir.join(ANACONDA_LIVE_DEFAULTS_KS)).unwrap();
            assert_eq!(Some(via_cpio.as_str()), found_ks.as_deref());
        }
    }

    found_ks.expect("interactive-defaults.ks present in updates.img")
}

#[cfg(target_os = "linux")]
fn write_exec(p: &Path, content: &str) {
    std::fs::write(p, content).unwrap();
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[cfg(target_os = "linux")]
#[test]
fn storage_guards_handle_ahci_hotplug_sata_lsblk_pairs_and_dm_loop_slaves() {
    let (_, u_p) = generate("ubuntu-cn-wipe.json");
    let u_wipe_raw = text(&u_p, "gfl/seed-wipe/user-data");
    let u_wipe: serde_yaml::Value = serde_yaml::from_str(u_wipe_raw).unwrap();
    let u_guard = u_wipe["autoinstall"]["early-commands"][0].as_str().unwrap();

    let (_, f_p) = generate("fedora-cn-wipe.json");
    let f_pre = extract_kickstart_pre(text(&f_p, "gfl/ks-wipe.cfg"));

    // 1. AHCI Hot-Plug desktop: `nvme0n1` (removable=0) + internal PCI/ATA `sda` (removable=1, non-USB)
    //    MUST count BOTH disks (2 qualifying internal disks) and drop back to interactive storage!
    {
        let tmp = tempfile::tempdir().unwrap();
        let sys_block = tmp.path().join("sys/block");
        let pci_ata = tmp.path().join("sys/devices/pci0000:00/0000:00:17.0/ata1");
        let usb_root = tmp.path().join("sys/devices/pci0000:00/usb1/1-1");
        std::fs::create_dir_all(&pci_ata).unwrap();
        std::fs::create_dir_all(&usb_root).unwrap();

        make_mock_block(
            &sys_block,
            "nvme0n1",
            1_000_000_000,
            false,
            false,
            &pci_ata,
            &[],
        );
        make_mock_block(&sys_block, "sda", 2_000_000_000, false, true, &pci_ata, &[]);
        make_mock_block(
            &sys_block,
            "sdb",
            64_000_000,
            false,
            true,
            &usb_root,
            &["sdb1"],
        );
        make_mock_block(
            &sys_block,
            "mmcblk0",
            64_000_000,
            false,
            true,
            &pci_ata,
            &["mmcblk0p1"],
        );

        let mounts = tmp.path().join("mounts");
        std::fs::write(&mounts, "").unwrap();
        let ai_file = tmp.path().join("autoinstall.yaml");
        std::fs::write(&ai_file, u_wipe_raw).unwrap();
        let log_file = tmp.path().join("guard.log");

        run_guard(
            u_guard,
            &sys_block,
            &mounts,
            &tmp.path().join("by-label"),
            &ai_file,
            &log_file,
        );
        let updated: serde_yaml::Value =
            serde_yaml::from_str(&std::fs::read_to_string(&ai_file).unwrap()).unwrap();
        assert!(
            updated["autoinstall"].get("storage").is_none(),
            "Ubuntu guard must drop to interactive when AHCI hot-plug SATA disk is present"
        );
        assert_eq!(updated["autoinstall"]["interactive-sections"][0], "storage");
        let u_log = std::fs::read_to_string(&log_file).unwrap();
        assert!(
            u_log.contains("found 2 qualifying internal disk(s)"),
            "{u_log}"
        );

        // Same topology on Fedora `%pre`:
        let ks_tmp = tmp.path().join("ks-tmp");
        let o = Command::new("bash")
            .arg("-c")
            .arg(f_pre)
            .env("GFL_ROOTFSBASE", tmp.path().join("no-rootfs"))
            .env("GFL_KS_TMP_DIR", &ks_tmp)
            .env("GFL_SYS_BLOCK_DIR", &sys_block)
            .env("GFL_PROCMOUNTS", &mounts)
            .env("GFL_BY_LABEL_DIR", tmp.path().join("by-label"))
            .env("GFL_SKIP_HOST_PROBES", "1")
            .output()
            .unwrap();
        assert!(o.status.success());
        let f_storage = std::fs::read_to_string(ks_tmp.join("gfl-storage.ks")).unwrap();
        assert!(
            !f_storage.contains("clearpart") && f_storage.contains("found 2 internal disk(s)"),
            "Fedora guard must drop to interactive on AHCI hot-plug SATA:\n{f_storage}"
        );
    }

    // 2. Partitionless `lsblk -P` (`PKNAME="" LABEL="GOFORLINUX"` & `LABEL="Ventoy"`) +
    //    `dm-0` / `loop0` `slaves` backing physical disks -> excludes all media disks and selects `nvme0n1`!
    {
        let tmp = tempfile::tempdir().unwrap();
        let sys_block = tmp.path().join("sys/block");
        let sys_class = tmp.path().join("sys/class/block");
        let pci = tmp.path().join("sys/devices/pci0000:00");
        let bin = tmp.path().join("bin");
        std::fs::create_dir_all(&pci).unwrap();
        std::fs::create_dir_all(&sys_class).unwrap();
        std::fs::create_dir_all(&bin).unwrap();

        make_mock_block(
            &sys_block,
            "nvme0n1",
            1_000_000_000,
            false,
            false,
            &pci,
            &[],
        );
        make_mock_block(&sys_block, "vda", 64_000_000, false, false, &pci, &[]);
        make_mock_block(&sys_block, "vdb", 64_000_000, false, false, &pci, &[]);
        make_mock_block(&sys_block, "vdc", 64_000_000, false, false, &pci, &["vdc1"]);
        std::fs::create_dir_all(sys_class.join("dm-0/slaves/vdc1")).unwrap();
        make_mock_block(&sys_block, "vdd", 64_000_000, false, false, &pci, &["vdd1"]);
        make_mock_block(&sys_block, "loop0", 8_000_000, true, false, &pci, &[]);
        std::fs::create_dir_all(sys_block.join("loop0/loop")).unwrap();
        std::fs::write(
            sys_block.join("loop0/loop/backing_file"),
            "/mnt/isohost/isos/ubuntu.iso\n",
        )
        .unwrap();

        write_exec(
            &bin.join("lsblk"),
            "#!/usr/bin/env bash\n\
             if [ \"$1\" != \"-Ppo\" ]; then exit 1; fi\n\
             echo 'NAME=\"/dev/nvme0n1\" PKNAME=\"\" LABEL=\"\"'\n\
             echo 'NAME=\"/dev/vda\" PKNAME=\"\" LABEL=\"GOFORLINUX\"'\n\
             echo 'NAME=\"/dev/vdb\" PKNAME=\"\" LABEL=\"Ventoy\"'\n",
        );

        let mounts = tmp.path().join("mounts");
        std::fs::write(
            &mounts,
            "/dev/dm-0 /cdrom iso9660 ro 0 0\n\
             /dev/loop0 /run/initramfs/live iso9660 ro 0 0\n\
             /dev/vdd1 /mnt/isohost exfat ro 0 0\n",
        )
        .unwrap();

        let path_env = format!(
            "{}:{}",
            bin.display(),
            std::env::var("PATH").unwrap_or_default()
        );

        let ai_file = tmp.path().join("autoinstall.yaml");
        std::fs::write(&ai_file, u_wipe_raw).unwrap();
        let log_file = tmp.path().join("guard.log");
        let o = Command::new("sh")
            .arg("-c")
            .arg(u_guard)
            .env("PATH", &path_env)
            .env("GFL_SYS_BLOCK_DIR", &sys_block)
            .env("GFL_SYS_CLASS_BLOCK_DIR", &sys_class)
            .env("GFL_PROCMOUNTS", &mounts)
            .env("GFL_BY_LABEL_DIR", tmp.path().join("by-label"))
            .env("GFL_AUTOINSTALL_PATH", &ai_file)
            .env("GFL_STORAGE_GUARD_LOG", &log_file)
            .env("GFL_SKIP_HOST_PROBES", "1")
            .env("GFL_TEST_ENABLE_LSBLK", "1")
            .output()
            .unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        let updated: serde_yaml::Value =
            serde_yaml::from_str(&std::fs::read_to_string(&ai_file).unwrap()).unwrap();
        assert_eq!(
            updated["autoinstall"]["storage"]["layout"]["match"]["path"],
            "/dev/nvme0n1"
        );

        let ks_tmp = tmp.path().join("ks-tmp");
        let o = Command::new("bash")
            .arg("-c")
            .arg(f_pre)
            .env("PATH", &path_env)
            .env("GFL_ROOTFSBASE", tmp.path().join("no-rootfs"))
            .env("GFL_KS_TMP_DIR", &ks_tmp)
            .env("GFL_SYS_BLOCK_DIR", &sys_block)
            .env("GFL_SYS_CLASS_BLOCK_DIR", &sys_class)
            .env("GFL_PROCMOUNTS", &mounts)
            .env("GFL_BY_LABEL_DIR", tmp.path().join("by-label"))
            .env("GFL_SKIP_HOST_PROBES", "1")
            .env("GFL_TEST_ENABLE_LSBLK", "1")
            .output()
            .unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        let f_storage = std::fs::read_to_string(ks_tmp.join("gfl-storage.ks")).unwrap();
        assert!(
            f_storage.contains("ignoredisk --only-use=nvme0n1\n"),
            "Fedora guard failed to exclude partitionless/dm/loop media:\n{f_storage}"
        );
    }
}

#[cfg(target_os = "linux")]
#[test]
fn fedora_ventoy_live_bridge_targz_unpacks_cleanly_and_dualboot_rtc_tuning_works() {
    use std::process::Command;

    let (_, p) = generate("fedora-cn-wipe.json");
    let bridge = p
        .ventoy_files
        .iter()
        .find(|f| f.path == "gfl/ventoy/fedora-kde-45-live-bridge.tar.gz")
        .expect("ventoy live bridge tar.gz present");

    let tmp = tempfile::tempdir().unwrap();
    let archive_path = tmp.path().join("bridge.tar.gz");
    let extract_dir = tmp.path().join("extracted");
    std::fs::create_dir_all(&extract_dir).unwrap();
    std::fs::write(&archive_path, &bridge.contents).unwrap();

    let out = Command::new("tar")
        .arg("-xzf")
        .arg(&archive_path)
        .arg("-C")
        .arg(&extract_dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let hook = extract_dir.join("usr/lib/dracut/hooks/pre-pivot/99-gfl-ventoy-live.sh");
    assert!(hook.is_file(), "dracut pre-pivot hook unpacked cleanly");
    let hook_txt = std::fs::read_to_string(&hook).unwrap();
    assert!(hook_txt.contains("/sysroot/usr/share/anaconda/interactive-defaults.ks"));
    assert!(hook_txt.contains("/usr/bin/liveinst"));

    // Verify dual-boot RTC LOCAL + GRUB os-prober tuning from lib.sh
    let fake_root = tmp.path().join("root");
    std::fs::create_dir_all(fake_root.join("etc/default")).unwrap();
    std::fs::write(fake_root.join("etc/adjtime"), "0.0 0 0.0\n0\nUTC\n").unwrap();
    std::fs::write(
        fake_root.join("etc/default/grub"),
        "GRUB_TIMEOUT=0\nGRUB_TIMEOUT_STYLE=hidden\n#GRUB_DISABLE_OS_PROBER=false\n",
    )
    .unwrap();

    let lib_sh = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/lib.sh");
    let tune = Command::new("bash")
        .arg("-c")
        .arg(format!(
            "source '{}' && GFL_ROOT_PREFIX='{}' GFL_SKIP_HOST_PROBES=1 gfl_dualboot_tuning",
            lib_sh.display(),
            fake_root.display()
        ))
        .output()
        .unwrap();
    assert!(
        tune.status.success(),
        "{}",
        String::from_utf8_lossy(&tune.stderr)
    );

    let adj = std::fs::read_to_string(fake_root.join("etc/adjtime")).unwrap();
    assert!(adj.ends_with("LOCAL\n"), "expected LOCAL RTC, got: {adj}");
    let grub = std::fs::read_to_string(fake_root.join("etc/default/grub")).unwrap();
    assert!(grub.contains("GRUB_DISABLE_OS_PROBER=false"));
    assert!(grub.contains("GRUB_TIMEOUT=10"));
    assert!(grub.contains("GRUB_TIMEOUT_STYLE=menu"));
}

#[cfg(target_os = "linux")]
#[test]
fn sprint_42_nonblocking_firstboot_ssh_gaming_doctor_and_ntfs_helper() {
    // 1. Verify gfl-firstboot.service no longer blocks display-manager / gdm / sddm / plasmalogin!
    let unit =
        std::fs::read_to_string(root().join("crates/gfl-adapter/assets/gfl-firstboot.service"))
            .unwrap();
    assert!(
        !unit.contains("Before="),
        "gfl-firstboot.service must not block display-manager.service:\n{unit}"
    );

    // 2. Verify SSH public key rendering, redaction, key-only sshd hardening, gaming sysctl, and CN dev mirrors.
    let mut i = intent("ubuntu-cn-wipe.json");
    i.identity.ssh_authorized_keys = vec![
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl lab@ws"
            .into(),
    ];
    i.identity.enable_ssh_server = true;
    i.experience.dev_toolchain = true;
    i.experience.gaming_ready = true;

    let cat = catalog();
    let p = generate_payload(&i, &cat).unwrap();
    let redacted = text(&p, "gfl/intent.redacted.json");
    assert!(
        !redacted.contains("IOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl"),
        "SSH public key must be redacted in intent.redacted.json"
    );
    assert!(redacted.contains("<redacted-ssh-key>"));

    let tmp = tempfile::tempdir().unwrap();
    let fake_root = tmp.path().join("root");
    std::fs::create_dir_all(fake_root.join("home").join(&i.identity.username)).unwrap();
    std::fs::create_dir_all(fake_root.join("etc")).unwrap();
    std::fs::write(
        fake_root.join("etc/os-release"),
        "PRETTY_NAME=\"Ubuntu 26.04.1 LTS\"\n",
    )
    .unwrap();

    let lib_dir = fake_root.join("usr/local/lib/goforlinux");
    std::fs::create_dir_all(&lib_dir).unwrap();
    let ctx = ProvisionContext::build(&i, cat.distro(&i.target.distro_id).unwrap(), &cat).unwrap();
    for f in ctx.installed_files() {
        let dst = fake_root.join(f.path.trim_start_matches('/'));
        std::fs::create_dir_all(dst.parent().unwrap()).unwrap();
        std::fs::write(&dst, &f.contents).unwrap();
        std::fs::set_permissions(&dst, std::fs::Permissions::from_mode(f.mode)).unwrap();
    }

    // Run offlinefirstboot fast-exit (`GFL_FORCE_OFFLINE=1` simulating campus captive portal / no Wi-Fi)
    let state_dir = fake_root.join("var/lib/goforlinux");
    let log_file = fake_root.join("var/log/goforlinux.log");
    std::fs::create_dir_all(log_file.parent().unwrap()).unwrap();
    let fb = Command::new("bash")
        .arg(lib_dir.join("provision.sh"))
        .arg("firstboot")
        .env("GFL_INHIBITED", "1")
        .env("GFL_FORCE_OFFLINE", "1")
        .env("GFL_ROOT_PREFIX", &fake_root)
        .env("GFL_STATE_DIR", &state_dir)
        .env("GFL_LOG", &log_file)
        .env("GFL_SKIP_HOST_PROBES", "1")
        .output()
        .unwrap();
    assert!(
        fb.status.success(),
        "{}",
        String::from_utf8_lossy(&fb.stderr)
    );

    // Offline fast-exit must complete immediately, mark firstboot.done, record deferred items,
    // write bilingual retry shortcut, gaming sysctl, CN dev mirrors, and 0600 authorized_keys + key-only sshd drop-in!
    assert!(state_dir.join("firstboot.done").exists());
    let failed = std::fs::read_to_string(state_dir.join("failed")).unwrap();
    assert!(failed.contains("step:native-incomplete"), "{failed}");
    assert!(failed.contains("flatpak:com.qq.QQ"), "{failed}");

    let retry_desktop =
        std::fs::read_to_string(fake_root.join("usr/share/applications/goforlinux-retry.desktop"))
            .unwrap();
    assert!(retry_desktop.contains("Name[zh_CN]=继续完成 GoForLinux 软件安装"));

    let sysctl_gaming =
        std::fs::read_to_string(fake_root.join("etc/sysctl.d/99-goforlinux-gaming.conf")).unwrap();
    assert!(sysctl_gaming.contains("vm.max_map_count = 2147483642"));

    let auth_keys_path = fake_root
        .join("home")
        .join(&i.identity.username)
        .join(".ssh/authorized_keys");
    let auth_keys = std::fs::read_to_string(&auth_keys_path).unwrap();
    assert!(auth_keys.contains("ssh-ed25519 AAAAC3NzaC1lZDI1NTE5"));
    assert_eq!(
        std::fs::metadata(&auth_keys_path)
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    let sshd_dropin =
        std::fs::read_to_string(fake_root.join("etc/ssh/sshd_config.d/60-goforlinux-keyonly.conf"))
            .unwrap();
    assert!(sshd_dropin.contains("PasswordAuthentication no"));
    assert!(sshd_dropin.contains("PermitRootLogin no"));

    let pip_conf =
        std::fs::read_to_string(fake_root.join("etc/skel/.config/pip/pip.conf")).unwrap();
    assert!(pip_conf.contains("pypi.tuna.tsinghua.edu.cn"));
    let cargo_conf =
        std::fs::read_to_string(fake_root.join("etc/skel/.cargo/config.toml")).unwrap();
    assert!(cargo_conf.contains("mirrors.tuna.tsinghua.edu.cn/crates.io-index"));

    // 3. Run `/usr/local/bin/gfl-doctor --json` against `fake_root` and parse valid JSON!
    let doctor_out = Command::new("bash")
        .arg(fake_root.join("usr/local/bin/gfl-doctor"))
        .arg("--json")
        .env("GFL_ROOT_PREFIX", &fake_root)
        .output()
        .unwrap();
    assert!(
        doctor_out.status.success(),
        "{}",
        String::from_utf8_lossy(&doctor_out.stderr)
    );
    let doc_json: serde_json::Value =
        serde_json::from_slice(&doctor_out.stdout).expect("valid gfl-doctor JSON");
    assert_eq!(doc_json["distro_id"], "ubuntu-26.04-lts-desktop");
    assert_eq!(doc_json["vm_max_map_count"], 2_147_483_642u64);
    assert_eq!(doc_json["firstboot_done"], true);
    assert_eq!(
        doc_json["ok"], false,
        "pending deferred apps should report ok=false"
    );
    assert!(doc_json["failed_count"].as_u64().unwrap() >= 2);

    // 4. Run `/usr/local/bin/gfl-ntfs-steam-helper` on a synthetic mounted NTFS SteamLibrary!
    let ntfs_lib = tmp.path().join("ntfs-drive/SteamLibrary");
    std::fs::create_dir_all(ntfs_lib.join("steamapps/compatdata/730/pfx")).unwrap();
    std::fs::write(
        ntfs_lib.join("steamapps/compatdata/730/pfx/user.reg"),
        "WINE REGISTRY Version 2\n",
    )
    .unwrap();
    let linux_compat = tmp.path().join("linux-home-compat");
    let helper_out = Command::new("bash")
        .arg(fake_root.join("usr/local/bin/gfl-ntfs-steam-helper"))
        .arg(&ntfs_lib)
        .env("GFL_LINUX_COMPAT_BASE", &linux_compat)
        .output()
        .unwrap();
    assert!(
        helper_out.status.success(),
        "{}",
        String::from_utf8_lossy(&helper_out.stderr)
    );
    let compat_link = ntfs_lib.join("steamapps/compatdata");
    assert!(
        compat_link
            .symlink_metadata()
            .unwrap()
            .file_type()
            .is_symlink(),
        "compatdata must become a symlink to Linux ext4/btrfs storage"
    );
    assert!(
        compat_link.join("730/pfx/user.reg").is_file(),
        "existing Proton prefix data must migrate intact across symlink"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn sprint_51_mangohud_branch_gamemode_localized_desktop_and_mok_toast() {
    let tmp = tempfile::tempdir().unwrap();
    let mock_bin = tmp.path().join("bin");
    std::fs::create_dir_all(&mock_bin).unwrap();
    let calls_log = tmp.path().join("calls.log");

    // Mock `flatpak`, `getent`, `id`, `usermod`, `notify-send`
    std::fs::write(
        mock_bin.join("flatpak"),
        format!(
            "#!/usr/bin/env bash\n\
             echo \"flatpak $*\" >> '{}'\n\
             if [ \"$1\" = \"info\" ] && [ \"$3\" = \"com.heroicgameslauncher.hgl\" ]; then exit 0; fi\n\
             if [ \"$1\" = \"info\" ] && [ \"$3\" = \"net.davidotek.pupgui2\" ]; then exit 0; fi\n\
             if [ \"$1\" = \"info\" ]; then exit 1; fi\n\
             if [ \"$1\" = \"list\" ]; then\n\
               printf 'org.freedesktop.Platform\\t24.08\\norg.freedesktop.Platform\\t25.08\\norg.kde.Platform\\t6.8\\n'\n\
               exit 0\n\
             fi\n\
             exit 0\n",
            calls_log.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(
        mock_bin.join("flatpak"),
        std::fs::Permissions::from_mode(0o755),
    )
    .unwrap();

    std::fs::write(
        mock_bin.join("getent"),
        "#!/usr/bin/env bash\n\
         if [ \"$1\" = \"group\" ] && [ \"$2\" = \"gamemode\" ]; then echo 'gamemode:x:991:'; exit 0; fi\n\
         exec /usr/bin/getent \"$@\"\n",
    )
    .unwrap();
    std::fs::set_permissions(
        mock_bin.join("getent"),
        std::fs::Permissions::from_mode(0o755),
    )
    .unwrap();

    std::fs::write(
        mock_bin.join("id"),
        "#!/usr/bin/env bash\n\
         if [ \"$1\" = \"-nG\" ]; then echo 'wheel audio video'; exit 0; fi\n\
         exec /usr/bin/id \"$@\"\n",
    )
    .unwrap();
    std::fs::set_permissions(mock_bin.join("id"), std::fs::Permissions::from_mode(0o755)).unwrap();

    std::fs::write(
        mock_bin.join("usermod"),
        format!(
            "#!/usr/bin/env bash\necho \"usermod $*\" >> '{}'\nexit 0\n",
            calls_log.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(
        mock_bin.join("usermod"),
        std::fs::Permissions::from_mode(0o755),
    )
    .unwrap();

    std::fs::write(
        mock_bin.join("notify-send"),
        format!(
            "#!/usr/bin/env bash\necho \"notify-send $*\" >> '{}'\nexit 0\n",
            calls_log.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(
        mock_bin.join("notify-send"),
        std::fs::Permissions::from_mode(0o755),
    )
    .unwrap();

    let lib_sh = root().join("crates/gfl-adapter/assets/lib.sh");
    let state_dir = tmp.path().join("state");
    std::fs::create_dir_all(&state_dir).unwrap();
    // Simulate step-gaming-offline ALREADY marked done before gamemode package was installed!
    std::fs::write(state_dir.join("step-gaming-offline.done"), "").unwrap();

    let path_env = format!(
        "{}:{}",
        mock_bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let out = Command::new("bash")
        .arg("-c")
        .arg(format!(
            "source '{}' && GFL_GAMING=1 GFL_USERNAME=player1 gfl_sync_gamemode_group && GFL_GAMING=1 gfl_apply_flatpak_gaming_overrides",
            lib_sh.display()
        ))
        .env("PATH", &path_env)
        .env("GFL_STATE_DIR", &state_dir)
        .env("GFL_LOG", tmp.path().join("gfl.log"))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let calls = std::fs::read_to_string(&calls_log).unwrap();
    assert!(
        calls.contains("usermod -aG gamemode player1"),
        "must add user to gamemode group post-install:\n{calls}"
    );
    assert!(
        calls.contains("org.freedesktop.Platform.VulkanLayer.MangoHud//24.08")
            && calls.contains("org.freedesktop.Platform.VulkanLayer.MangoHud//25.08"),
        "must install MangoHud VulkanLayer matching each installed freedesktop runtime branch:\n{calls}"
    );
    assert!(
        calls.contains("--filesystem=xdg-config/MangoHud:ro"),
        "must expose MangoHud config dir to Flatpak launchers:\n{calls}"
    );

    // Verify localized Desktop (`~/桌面`) shortcut migration + honest Fedora Secure Boot MOK toast!
    let fake_home = tmp.path().join("home-zh");
    std::fs::create_dir_all(fake_home.join("Desktop")).unwrap();
    std::fs::create_dir_all(fake_home.join(".config")).unwrap();
    std::fs::write(
        fake_home.join(".config/user-dirs.dirs"),
        "XDG_DESKTOP_DIR=\"$HOME/桌面\"\n",
    )
    .unwrap();
    std::fs::write(
        fake_home.join("Desktop/goforlinux-nvidia-sb.desktop"),
        "[Desktop Entry]\nName=Setup NVIDIA\n",
    )
    .unwrap();

    let mut i = intent("fedora-global.json");
    i.localization.locale = "zh_CN.UTF-8".into();
    let cat = catalog();
    let ctx = ProvisionContext::build(&i, cat.distro(&i.target.distro_id).unwrap(), &cat).unwrap();
    let lib_dir = tmp.path().join("gfl-lib");
    std::fs::create_dir_all(&lib_dir).unwrap();
    for f in ctx.installed_files() {
        if let Some(rel) = f.path.strip_prefix("/usr/local/lib/goforlinux/") {
            let dst = lib_dir.join(rel);
            std::fs::create_dir_all(dst.parent().unwrap()).unwrap();
            std::fs::write(&dst, &f.contents).unwrap();
        }
    }
    std::fs::write(state_dir.join("native.done"), "").unwrap();
    std::fs::write(state_dir.join("firstboot.done"), "").unwrap();
    std::fs::write(state_dir.join("nvidia-mok-pending"), "").unwrap();

    let dc = Command::new("bash")
        .arg(lib_dir.join("provision.sh"))
        .arg("desktop-check")
        .env("PATH", &path_env)
        .env("HOME", &fake_home)
        .env("GFL_STATE_DIR", &state_dir)
        .env("GFL_LOG", tmp.path().join("gfl.log"))
        .output()
        .unwrap();
    assert!(
        dc.status.success(),
        "{}",
        String::from_utf8_lossy(&dc.stderr)
    );

    assert!(
        fake_home
            .join("桌面/goforlinux-nvidia-sb.desktop")
            .is_file(),
        "shortcut must migrate from ~/Desktop to localized ~/桌面"
    );
    assert!(
        !fake_home
            .join("Desktop/goforlinux-nvidia-sb.desktop")
            .exists(),
        "stale ~/Desktop copy must be cleaned up"
    );
    let calls_after = std::fs::read_to_string(&calls_log).unwrap();
    assert!(
        calls_after.contains("NVIDIA 独显待签名启用"),
        "desktop-check must show honest Secure Boot MOK reminder instead of false success:\n{calls_after}"
    );
    assert!(
        !fake_home
            .join(".cache/goforlinux-welcome-complete.seen")
            .exists(),
        "welcome-complete must remain unset while nvidia-mok-pending is active"
    );

    // Verify gfl-ntfs-steam-helper rejects sudo/root and symlinks both compatdata and shadercache!
    let helper_script = root().join("crates/gfl-adapter/assets/gfl-ntfs-steam-helper.sh");
    let ntfs_dir = tmp.path().join("ntfs2/SteamLibrary");
    std::fs::create_dir_all(ntfs_dir.join("steamapps/shadercache/730")).unwrap();
    let sudo_attempt = Command::new("bash")
        .arg(&helper_script)
        .arg(&ntfs_dir)
        .env("SUDO_USER", "player1")
        .env_remove("GFL_ALLOW_ROOT_FOR_TEST")
        .output()
        .unwrap();
    assert!(
        !sudo_attempt.status.success(),
        "gfl-ntfs-steam-helper must refuse sudo invocation"
    );

    let ok_attempt = Command::new("bash")
        .arg(&helper_script)
        .arg(&ntfs_dir)
        .env("GFL_ALLOW_ROOT_FOR_TEST", "1")
        .env("GFL_LINUX_COMPAT_BASE", tmp.path().join("compat-out"))
        .env("GFL_LINUX_SHADER_BASE", tmp.path().join("shader-out"))
        .output()
        .unwrap();
    assert!(
        ok_attempt.status.success(),
        "{}",
        String::from_utf8_lossy(&ok_attempt.stderr)
    );
    assert!(
        ntfs_dir
            .join("steamapps/compatdata")
            .symlink_metadata()
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert!(
        ntfs_dir
            .join("steamapps/shadercache")
            .symlink_metadata()
            .unwrap()
            .file_type()
            .is_symlink()
    );
}

#[cfg(target_os = "linux")]
#[test]
fn sprint_52_container_runtime_setup_receipt_qr_and_ntfs_fstab_helper() {
    let mut i = intent("ubuntu-global.json");
    i.identity.username = "labuser".into();
    i.identity.hostname = "lab-node01".into();
    i.experience.dev_toolchain = true;
    i.experience.container_runtime = gfl_schema::ContainerRuntime::PodmanRootless;
    i.identity.enable_ssh_server = true;
    i.identity.ssh_authorized_keys = vec![
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIG4rT3vTt99Ox5kndS4HmgTrKBT8SKzhK4rhGkEVGlCI ta@lab"
            .into(),
    ];

    let cat = catalog();
    let p = generate_payload(&i, &cat).unwrap();

    // 1. Multi-recipe Ventoy template slug includes username + distinct hostname
    let vt: serde_json::Value = serde_json::from_str(&p.ventoy_json).unwrap();
    assert_eq!(
        vt["auto_install"][0]["template"][0],
        "/gfl/ventoy/ubuntu-26.04-lts-desktop--labuser-lab-node01-safe.yaml"
    );

    // 2. Materialize staged payload and verify zero-secret setup-receipt.html + QR SVG
    let tmp = tempfile::tempdir().unwrap();
    let staged_dir = tmp.path().join("cdrom/gfl/payload");
    std::fs::create_dir_all(&staged_dir).unwrap();
    for f in &p.overlay_files {
        if let Some(rel) = f.path.strip_prefix("gfl/payload/") {
            std::fs::write(staged_dir.join(rel), &f.contents).unwrap();
        }
    }
    let ud: serde_yaml::Value = serde_yaml::from_str(text(&p, "gfl/seed/user-data")).unwrap();
    let copy_cmd = ud["autoinstall"]["late-commands"][0].as_str().unwrap();
    let target_root = tmp.path().join("rootfs");
    std::fs::create_dir_all(target_root.join("target")).unwrap();
    let status = std::process::Command::new("bash")
        .arg("-c")
        .arg(copy_cmd)
        .env("GFL_CDROM_DIR", tmp.path().join("cdrom"))
        .env("GFL_TARGET_PREFIX", &target_root)
        .env("GFL_SKIP_HOST_PROBES", "1")
        .status()
        .unwrap();
    assert!(status.success());

    let installed = target_root.join("target");
    let receipt =
        std::fs::read_to_string(installed.join("usr/share/goforlinux/setup-receipt.html")).unwrap();
    assert!(receipt.contains(r#"<svg xmlns="http://www.w3.org/2000/svg""#));
    assert!(receipt.contains("https://beingnoability.github.io/GoForLinux/#r="));
    assert!(receipt.contains("Rootless Podman"));
    assert!(
        !receipt.contains("$6$"),
        "receipt must never contain password hashes"
    );
    assert!(
        !receipt.contains("AAAAC3NzaC1lZDI1NTE5"),
        "receipt must never contain SSH authorized keys"
    );

    // 3. Run offline container sync & gfl-doctor --json
    let state_dir = installed.join("var/lib/goforlinux");
    std::fs::create_dir_all(&state_dir).unwrap();
    std::fs::write(state_dir.join("native.done"), b"").unwrap();
    std::fs::write(state_dir.join("firstboot.done"), b"").unwrap();

    let lib_dir = installed.join("usr/local/lib/goforlinux");
    let sync_out = std::process::Command::new("bash")
        .arg("-c")
        .arg(r#"source "$GFL_LIB_DIR/gfl.env" && source "$GFL_LIB_DIR/lib.sh" && gfl_sync_container_access"#)
        .env("GFL_LIB_DIR", &lib_dir)
        .env("GFL_ROOT_PREFIX", &installed)
        .env("GFL_STATE_DIR", &state_dir)
        .env("GFL_SKIP_HOST_PROBES", "1")
        .output()
        .unwrap();
    assert!(sync_out.status.success());
    let subuid = std::fs::read_to_string(installed.join("etc/subuid")).unwrap();
    assert!(subuid.contains("labuser:100000:65536"));

    let doc_out = std::process::Command::new("bash")
        .arg(installed.join("usr/local/bin/gfl-doctor"))
        .arg("--json")
        .env("GFL_ROOT_PREFIX", &installed)
        .env("GFL_LIB_DIR", &lib_dir)
        .env("GFL_STATE_DIR", &state_dir)
        .output()
        .unwrap();
    assert!(doc_out.status.success());
    let doc_json: serde_json::Value = serde_json::from_slice(&doc_out.stdout).unwrap();
    assert_eq!(doc_json["ok"], true);
    assert_eq!(doc_json["dev_toolchain"], true);
    assert_eq!(doc_json["container_runtime"], "podman_rootless");
    assert_eq!(doc_json["container_ready"], true);
    assert_eq!(doc_json["ssh_server_enabled"], true);
    assert_eq!(doc_json["ssh_keys_count"], 1);
    assert_eq!(doc_json["receipt_present"], true);
    assert!(
        doc_json["recipe_share_url"]
            .as_str()
            .unwrap()
            .starts_with("https://beingnoability.github.io/GoForLinux/#r=")
    );

    // 4. Verify gfl-ntfs-steam-helper --print-fstab and idempotent --setup-fstab
    let helper = installed.join("usr/local/bin/gfl-ntfs-steam-helper");
    let steam_lib = tmp.path().join("ntfs-drive/SteamLibrary");
    std::fs::create_dir_all(steam_lib.join("steamapps")).unwrap();
    let print_out = std::process::Command::new("bash")
        .arg(&helper)
        .arg("--print-fstab")
        .arg(&steam_lib)
        .env("GFL_ALLOW_ROOT_FOR_TEST", "1")
        .env("GFL_TEST_NTFS_UUID", "A1B2-C3D4")
        .env("GFL_TEST_NTFS_FSTYPE", "ntfs3")
        .output()
        .unwrap();
    assert!(
        print_out.status.success(),
        "{}",
        String::from_utf8_lossy(&print_out.stderr)
    );
    let line = String::from_utf8(print_out.stdout).unwrap();
    assert!(line.contains("UUID=A1B2-C3D4 /mnt/windows-games-a1b2c3d4 ntfs3 "));
    assert!(line.contains("windows_names,nofail,x-gvfs-show 0 0"));

    let fake_fstab = tmp.path().join("etc/fstab");
    for _ in 0..2 {
        let setup_out = std::process::Command::new("bash")
            .arg(&helper)
            .arg("--setup-fstab")
            .arg(&steam_lib)
            .env("GFL_ALLOW_ROOT_FOR_TEST", "1")
            .env("GFL_SKIP_MOUNT_APPLY", "1")
            .env("GFL_TEST_NTFS_UUID", "A1B2-C3D4")
            .env("GFL_TEST_NTFS_FSTYPE", "ntfs3")
            .env("GFL_FSTAB_PATH", &fake_fstab)
            .env("GFL_MNT_ROOT_PREFIX", tmp.path())
            .env("GFL_LINUX_COMPAT_BASE", tmp.path().join("compat"))
            .env("GFL_LINUX_SHADER_BASE", tmp.path().join("shader"))
            .output()
            .unwrap();
        assert!(
            setup_out.status.success(),
            "{}",
            String::from_utf8_lossy(&setup_out.stderr)
        );
    }
    let fstab_contents = std::fs::read_to_string(&fake_fstab).unwrap();
    assert_eq!(
        fstab_contents.matches("UUID=A1B2-C3D4").count(),
        1,
        "repeated --setup-fstab runs must be strictly idempotent"
    );
    assert!(steam_lib.join("steamapps/compatdata").is_symlink());
    assert!(steam_lib.join("steamapps/shadercache").is_symlink());
}

#[cfg(target_os = "linux")]
#[test]
fn sprint_54_bazzite_atomic_offline_gflcache_sideload_and_sandboxed_dotfiles() {
    let mut cat = catalog();
    cat.mirror_pools.insert(
        "bazzite-releases".into(),
        gfl_schema::MirrorPool {
            kind: gfl_schema::PoolKind::Iso,
            probe_path: "bazzite-stable-amd64.iso-CHECKSUM".into(),
            mirrors: vec![gfl_schema::MirrorEntry {
                id: "official".into(),
                name: "Bazzite".into(),
                regions: vec!["global".into()],
                base_url: "https://download.bazzite.gg".into(),
                official: true,
            }],
        },
    );
    cat.distros.push(gfl_schema::DistroSpec {
        id: "bazzite-kde".into(),
        family: gfl_schema::DistroFamily::Fedora,
        adapter: "fedora-atomic-v1".into(),
        name: "Bazzite Desktop".into(),
        version: "45".into(),
        codename: None,
        arch: "x86_64".into(),
        scene_badge_i18n: Default::default(),
        summary_i18n: Default::default(),
        iso: gfl_schema::IsoSpec {
            filename: "bazzite-stable-amd64.iso".into(),
            size_bytes: 7_907_770_368,
            sha256: None,
            checksum_url: "https://download.bazzite.gg/bazzite-stable-amd64.iso-CHECKSUM".into(),
            relative_path: "bazzite-stable-amd64.iso".into(),
        },
        togo: None,
        pools: gfl_schema::DistroPools {
            iso: "bazzite-releases".into(),
            pkg: "fedora".into(),
            rpmfusion: None,
            flathub: "flathub".into(),
        },
    });
    let bazzite = cat.distro("bazzite-kde").expect("bazzite-kde in catalog");

    let mut intent = intent("fedora-cn-wipe.json");
    intent.target.distro_id = "bazzite-kde".into();
    intent.experience.gaming_ready = true;
    intent.experience.dotfiles_repo = Some("https://github.com/alex/dotfiles.git".into());
    intent.software.preset_ids = vec!["gaming".into(), "everyday".into(), "cn_daily".into()];
    intent.software.curated_ids = vec!["vscode".into()];
    intent.output.bundle_offline_packages = true;

    let ctx = ProvisionContext::build(&intent, bazzite, &cat).unwrap();
    assert!(ctx.is_atomic());
    assert!(ctx.software.native.is_empty());
    assert!(
        ctx.software
            .flatpak_ids
            .contains(&"com.google.Chrome".to_string())
    );
    assert!(
        ctx.software
            .flatpak_ids
            .contains(&"com.visualstudio.code".to_string())
    );
    assert!(
        ctx.software
            .flatpak_ids
            .contains(&"com.tencent.WeChat".to_string())
    );

    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("root");
    let lib_dir = root.join("usr/local/lib/goforlinux");
    let state_dir = root.join("var/lib/goforlinux");
    let home_dir = root.join("home").join(&intent.identity.username);
    let bin_dir = tmp.path().join("mock-bin");
    let cache_dir = tmp.path().join("gflcache");
    std::fs::create_dir_all(&lib_dir).unwrap();
    std::fs::create_dir_all(&state_dir).unwrap();
    std::fs::create_dir_all(&home_dir).unwrap();
    std::fs::create_dir_all(&bin_dir).unwrap();
    std::fs::create_dir_all(cache_dir.join(".ostree/repo")).unwrap();
    std::fs::write(cache_dir.join(".ostree/repo/summary.idx"), b"IDX").unwrap();

    for f in ctx.installed_files() {
        let rel = f.path.trim_start_matches('/');
        let dst = root.join(rel);
        std::fs::create_dir_all(dst.parent().unwrap()).unwrap();
        std::fs::write(&dst, &f.contents).unwrap();
        std::fs::set_permissions(&dst, std::fs::Permissions::from_mode(f.mode)).unwrap();
    }

    // Verify Bazzite installed setup-receipt.html under writable `/usr/local/share`, NOT `/usr/share`!
    assert!(
        root.join("usr/local/share/goforlinux/setup-receipt.html")
            .is_file()
    );
    assert!(
        !root
            .join("usr/share/goforlinux/setup-receipt.html")
            .exists()
    );

    // Mock `flatpak` + `git` binaries recording exact arguments to verify 100% offline file:// sideload
    // and hardened zero-hook git clone flags!
    let fp_db = tmp.path().join("fp-installed");
    std::fs::create_dir_all(&fp_db).unwrap();
    let fp_log = tmp.path().join("flatpak.log");
    let mock_flatpak = bin_dir.join("flatpak");
    std::fs::write(
        &mock_flatpak,
        format!(
            "#!/usr/bin/env bash\n\
             echo \"$*\" >> '{}'\n\
             case \"$1\" in\n\
               remote-add|remote-modify|override) exit 0 ;;\n\
               install)\n\
                 for app; do :; done\n\
                 app=\"${{app%%//*}}\"\n\
                 touch '{}/'\"$app\"\n\
                 exit 0 ;;\n\
               info)\n\
                 for app; do :; done\n\
                 [ -f '{}/'\"$app\" ] && exit 0 || exit 1 ;;\n\
               list) echo 'org.freedesktop.Platform\t24.08' ; exit 0 ;;\n\
             esac\n\
             exit 0\n",
            fp_log.display(),
            fp_db.display(),
            fp_db.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&mock_flatpak, std::fs::Permissions::from_mode(0o755)).unwrap();

    let mock_dconf = bin_dir.join("dconf");
    std::fs::write(&mock_dconf, "#!/usr/bin/env bash\nexit 0\n").unwrap();
    std::fs::set_permissions(&mock_dconf, std::fs::Permissions::from_mode(0o755)).unwrap();

    let git_log = tmp.path().join("git.log");
    let mock_git = bin_dir.join("git");
    std::fs::write(
        &mock_git,
        format!(
            "#!/usr/bin/env bash\n\
             echo \"PROMPT=${{GIT_TERMINAL_PROMPT:-}} SMUDGE=${{GIT_LFS_SKIP_SMUDGE:-}} ARGS=$*\" >> '{}'\n\
             for dest; do :; done\n\
             mkdir -p \"$dest/.git\"\n\
             exit 0\n",
            git_log.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&mock_git, std::fs::Permissions::from_mode(0o755)).unwrap();

    let orig_path = std::env::var("PATH").unwrap_or_default();
    let test_path = format!("{}:{orig_path}", bin_dir.display());

    // 1. Run `provision.sh install` completely OFFLINE (`GFL_FORCE_OFFLINE=1`) — Flatpaks must STILL
    //    sideload 100% offline from `GFLCACHE` and atomic `native` stage must finish cleanly!
    let status_install = Command::new("bash")
        .arg(lib_dir.join("provision.sh"))
        .arg("install")
        .env("PATH", &test_path)
        .env("GFL_ROOT_PREFIX", &root)
        .env("GFL_STATE_DIR", &state_dir)
        .env("GFL_LOG", tmp.path().join("gfl.log"))
        .env("GFL_SKIP_HOST_PROBES", "1")
        .env("GFL_FORCE_OFFLINE", "1")
        .env("GFL_OFFLINE_CACHE_DIR", &cache_dir)
        .status()
        .unwrap();
    assert!(status_install.success());

    let fp_calls = std::fs::read_to_string(&fp_log).unwrap();
    assert!(
        fp_calls.contains(&format!(
            "--url=file://{}/.ostree/repo",
            cache_dir.display()
        )),
        "expected file:// GFLCACHE sideload URL in:\n{fp_calls}"
    );
    assert!(
        fp_calls.contains("--url=https://mirrors.ustc.edu.cn/flathub"),
        "expected Flathub mirror restored after offline sideload in:\n{fp_calls}"
    );
    assert!(fp_db.join("com.google.Chrome").is_file());
    assert!(fp_db.join("com.visualstudio.code").is_file());
    assert!(fp_db.join("com.tencent.WeChat").is_file());

    // 2. Now allow network for `dotfiles` clone during `firstboot` (or install) and verify zero-hook flags!
    let status_fb = Command::new("bash")
        .arg(lib_dir.join("provision.sh"))
        .arg("firstboot")
        .env("PATH", &test_path)
        .env("GFL_INHIBITED", "1")
        .env("GFL_ROOT_PREFIX", &root)
        .env("GFL_STATE_DIR", &state_dir)
        .env("GFL_LOG", tmp.path().join("gfl.log"))
        .env("GFL_SKIP_HOST_PROBES", "1")
        .env("GFL_FORCE_OFFLINE", "1")
        .env("GFL_OFFLINE_CACHE_DIR", &cache_dir)
        .status()
        .unwrap();
    assert!(status_fb.success());

    // Simulate online git clone directly via `gfl_clone_dotfiles` (in case `gfl_wait_network` probed real HTTP in sandbox)
    let status_df = Command::new("bash")
        .arg("-c")
        .arg(format!(
            ". '{}'/gfl.env && . '{}'/lib.sh && gfl_clone_dotfiles",
            lib_dir.display(),
            lib_dir.display()
        ))
        .env("PATH", &test_path)
        .env("GFL_ROOT_PREFIX", &root)
        .env("GFL_STATE_DIR", &state_dir)
        .env("GFL_LOG", tmp.path().join("gfl.log"))
        .env("GFL_SKIP_HOST_PROBES", "1")
        .status()
        .unwrap();
    assert!(status_df.success());

    let git_calls = std::fs::read_to_string(&git_log).unwrap();
    assert!(git_calls.contains("PROMPT=0 SMUDGE=1"));
    assert!(git_calls.contains("--depth 1 --no-recurse-submodules"));
    assert!(git_calls.contains("core.hooksPath=/dev/null"));
    assert!(git_calls.contains("protocol.allow=never"));

    // 3. Verify `gfl-doctor --json` reports atomic_immutable, offline_cache_used, dotfiles_cloned, receipt_present!
    let doc_out = Command::new("bash")
        .arg(root.join("usr/local/bin/gfl-doctor"))
        .arg("--json")
        .env("PATH", &test_path)
        .env("GFL_ROOT_PREFIX", &root)
        .env("GFL_LIB_DIR", &lib_dir)
        .env("GFL_STATE_DIR", &state_dir)
        .output()
        .unwrap();
    assert!(doc_out.status.success());
    let doc_json: serde_json::Value = serde_json::from_slice(&doc_out.stdout).unwrap();
    assert_eq!(doc_json["atomic_immutable"], true);
    assert_eq!(doc_json["offline_cache_used"], true);
    assert_eq!(doc_json["dotfiles_cloned"], true);
    assert_eq!(doc_json["receipt_present"], true);
}

#[test]
fn phase6_togo_seed_renderer_and_sc01_pinned_hashes() {
    use std::collections::BTreeMap;

    let ids: Vec<&str> = gfl_adapter::adapters()
        .into_iter()
        .map(|a| a.adapter_id())
        .collect();
    assert_eq!(
        ids,
        [
            "ubuntu-subiquity-v1",
            "fedora-anaconda-live-v1",
            "fedora-atomic-v1"
        ]
    );

    let cat = catalog();
    let i = intent("ubuntu-global.json");
    let chrome_sha = "1111111111111111111111111111111111111111111111111111111111111111";
    let vscode_sha = "2222222222222222222222222222222222222222222222222222222222222222";
    let mut pinned = BTreeMap::new();
    pinned.insert("chrome".to_string(), chrome_sha.to_string());
    pinned.insert("vscode".to_string(), vscode_sha.to_string());

    let p = gfl_adapter::generate_payload_with_pinned_hashes(&i, &cat, &pinned).unwrap();
    let ud = text(&p, "gfl/seed/user-data");
    assert!(
        ud.contains("mount -o ro,nosuid,nodev,noexec /dev/disk/by-label/GFLCACHE"),
        "Ubuntu late-commands must mount GFLCACHE with ro,nosuid,nodev,noexec:\n{ud}"
    );
    let env = String::from_utf8(staged_overlay_file(&p, "-gfl.env").to_vec()).unwrap();
    assert!(
        env.contains(&format!(
            "GFL_DIRECT_SHA256=(\n  '{chrome_sha}'\n  '{vscode_sha}'\n)\n"
        )),
        "pinned direct SHA-256 hashes must populate GFL_DIRECT_SHA256 in gfl.env:\n{env}"
    );

    let distro = cat.distro(&i.target.distro_id).unwrap();
    let seed_files =
        gfl_adapter::generate_togo_seed_files(&i, distro, &cat, &pinned).expect("togo seed files");

    let find_seed = |rel: &str| -> &gfl_schema::OverlayFile {
        seed_files
            .iter()
            .find(|f| f.path == rel)
            .unwrap_or_else(|| panic!("missing togo seed file {rel}"))
    };

    for f in &seed_files {
        assert!(
            !f.contents.contains(&b'\r'),
            "togo seed asset {} must not contain CR bytes",
            f.path
        );
    }

    let togo_env = find_seed("gfl/togo/gfl.env").as_str().unwrap();
    assert!(togo_env.contains("GFL_TOGO='1'\n"), "{togo_env}");
    assert!(
        togo_env.contains("GFL_DUALBOOT_SAFE='0'\n"),
        "Linux To Go must keep UTC RTC instead of mutating borrowed host PC clocks:\n{togo_env}"
    );
    assert!(togo_env.contains(chrome_sha) && togo_env.contains(vscode_sha));
    assert!(!togo_env.contains(&i.identity.password_sha512));

    let pw_file = find_seed("gfl/togo/password.sha512").as_str().unwrap();
    assert_eq!(pw_file.trim(), i.identity.password_sha512);

    assert!(find_seed("gfl/togo/lib.sh").executable);
    assert!(find_seed("gfl/togo/provision.sh").executable);
    assert!(find_seed("gfl/togo/distro-ubuntu.sh").executable);
    assert!(find_seed("gfl/togo/gfl-togo-init.sh").executable);
    assert!(find_seed("gfl/togo/gfl-doctor").executable);
    assert!(find_seed("gfl/togo/gfl-ntfs-steam-helper").executable);

    let early_unit = find_seed("gfl/togo/gfl-togo-early.service")
        .as_str()
        .unwrap();
    assert!(early_unit.contains("Before=systemd-user-sessions.service display-manager.service"));
    assert!(early_unit.contains("ConditionPathExists=!/var/lib/goforlinux/togo-seeded.done"));
    assert!(early_unit.contains(
        "ExecStart=/usr/bin/bash /usr/local/lib/goforlinux/gfl-togo-init.sh grow-and-seed"
    ));

    let wifi_kf = find_seed("gfl/togo/goforlinux-wifi.nmconnection")
        .as_str()
        .unwrap();
    assert!(wifi_kf.contains("psk=pa$$ 'word' \"x\" `id`"));

    let receipt = find_seed("gfl/togo/setup-receipt.html").as_str().unwrap();
    assert!(receipt.contains("<svg "));
    assert!(!receipt.contains("$6$") && !receipt.contains("pa$$"));

    let desktop = find_seed("gfl/togo/goforlinux-receipt.desktop")
        .as_str()
        .unwrap();
    assert!(
        desktop.lines().all(|l| !l.starts_with(char::is_whitespace)),
        "desktop entry lines must have no leading whitespace:\n{desktop}"
    );

    let redacted = find_seed("gfl/togo/intent.redacted.json").as_str().unwrap();
    assert!(!redacted.contains("$6$") && !redacted.contains("pa$$"));
}

#[cfg(target_os = "linux")]
#[test]
fn phase6_togo_init_enforces_iron_laws_1_3_4_and_wipes_gflseed_secrets() {
    use sha2::{Digest, Sha256};
    use std::collections::BTreeMap;

    let togo_init_src =
        std::fs::read_to_string(root().join("crates/gfl-adapter/assets/gfl-togo-init.sh")).unwrap();
    bash_syntax_ok("gfl-togo-init.sh", &togo_init_src);

    let mut i = intent("ubuntu-cn-wipe.json");
    i.output.mode = gfl_schema::OutputMode::LinuxToGo;
    i.identity.auto_login = true;
    i.identity.enable_ssh_server = true;
    i.identity.ssh_authorized_keys = vec![
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl togo@ssd"
            .into(),
    ];
    i.experience.dev_toolchain = true;
    i.experience.gaming_ready = true;
    i.experience.container_runtime = gfl_schema::ContainerRuntime::Docker;
    i.network.proxy.mode = ProxyMode::Manual;
    i.network.proxy.http_url = Some("http://devuser:SecretProxyPass99@10.0.0.2:7890".into());
    i.network.proxy.https_url = None;
    i.software.curated_ids = vec!["chrome".into(), "vscode".into()];

    let valid_chrome_deb =
        b"!<arch>\ndebian-binary   1700000000  0     0     100644  4         `\n2.0\n";
    let chrome_sha = hex::encode(Sha256::digest(valid_chrome_deb));
    let wrong_wechat_sha = "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff";

    let mut pinned = BTreeMap::new();
    pinned.insert("chrome".into(), chrome_sha);
    pinned.insert("vscode".into(), wrong_wechat_sha.into());
    pinned.insert("wechat".into(), wrong_wechat_sha.into());

    let cat = catalog();
    let distro = cat.distro(&i.target.distro_id).unwrap();
    let seed_files = gfl_adapter::generate_togo_seed_files(&i, distro, &cat, &pinned).unwrap();

    let tmp = tempfile::tempdir().unwrap();
    let seed_dir = tmp.path().join("gflseed");
    for f in &seed_files {
        let dst = seed_dir.join(&f.path);
        std::fs::create_dir_all(dst.parent().unwrap()).unwrap();
        std::fs::write(&dst, &f.contents).unwrap();
        if f.executable {
            std::fs::set_permissions(&dst, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }

    // Prepare GFLCACHE with:
    //  - `chrome.deb`: valid `!<arch>` magic + matching pinned SHA-256 -> MUST install!
    //  - `vscode.deb`: HTML captive portal body -> MUST be rejected by magic-byte check!
    //  - `wechat.deb`: valid `!<arch>` magic + mismatched pinned SHA-256 -> MUST be rejected!
    //  - `.ostree/repo/summary.idx`: Flatpak offline repository -> MUST sideload!
    let cache_dir = tmp.path().join("gflcache");
    std::fs::create_dir_all(cache_dir.join("direct")).unwrap();
    std::fs::create_dir_all(cache_dir.join(".ostree/repo")).unwrap();
    std::fs::write(cache_dir.join("direct/chrome.deb"), valid_chrome_deb).unwrap();
    std::fs::write(
        cache_dir.join("direct/vscode.deb"),
        b"<!DOCTYPE html><html>Captive Portal</html>",
    )
    .unwrap();
    std::fs::write(
        cache_dir.join("direct/wechat.deb"),
        b"!<arch>\ndebian-binary   tampered-payload\n",
    )
    .unwrap();
    std::fs::write(cache_dir.join(".ostree/repo/summary.idx"), b"IDX").unwrap();

    // Prepare target root filesystem with stale swap + btrfs defaults + static NVIDIA xorg.conf
    let fake_root = tmp.path().join("rootfs");
    std::fs::create_dir_all(fake_root.join("etc/X11/xorg.conf.d")).unwrap();
    std::fs::create_dir_all(fake_root.join("etc/gdm3")).unwrap();
    std::fs::write(
        fake_root.join("etc/fstab"),
        "# Initial golden image fstab\n\
         UUID=1111-2222 /boot/efi vfat umask=0077 0 1\n\
         UUID=aaaa-bbbb / btrfs defaults,relatime 0 0\n\
         UUID=dead-swap none swap sw 0 0\n",
    )
    .unwrap();
    std::fs::write(
        fake_root.join("etc/X11/xorg.conf"),
        "Section \"Device\"\n  Driver \"nvidia\"\nEndSection\n",
    )
    .unwrap();
    std::fs::write(
        fake_root.join("etc/X11/xorg.conf.d/20-nvidia-static.conf"),
        "Section \"OutputClass\"\n  Driver \"nvidia\"\nEndSection\n",
    )
    .unwrap();

    // Mock system tools to observe exact invocations
    let mock_bin = tmp.path().join("mock-bin");
    std::fs::create_dir_all(&mock_bin).unwrap();
    let calls_log = tmp.path().join("calls.log");

    for tool in ["btrfs", "swapoff", "useradd", "usermod"] {
        write_exec(
            &mock_bin.join(tool),
            &format!(
                "#!/usr/bin/env bash\necho \"{tool} $*\" >> '{}'\nexit 0\n",
                calls_log.display()
            ),
        );
    }
    write_exec(
        &mock_bin.join("id"),
        "#!/usr/bin/env bash\nif [ \"$1\" = \"-u\" ]; then exit 1; fi\nexec /usr/bin/id \"$@\"\n",
    );
    write_exec(
        &mock_bin.join("getent"),
        "#!/usr/bin/env bash\n\
         if [ \"$1\" = \"group\" ] && { [ \"$2\" = \"sudo\" ] || [ \"$2\" = \"wheel\" ]; }; then\n\
           echo \"$2:x:27:\"; exit 0\n\
         fi\n\
         exit 1\n",
    );
    write_exec(
        &mock_bin.join("chpasswd"),
        &format!(
            "#!/usr/bin/env bash\nread -r line\necho \"chpasswd $* < $line\" >> '{}'\nexit 0\n",
            calls_log.display()
        ),
    );
    write_exec(
        &mock_bin.join("dpkg"),
        &format!(
            "#!/usr/bin/env bash\necho \"dpkg $*\" >> '{}'\nexit 0\n",
            calls_log.display()
        ),
    );
    let fp_db = tmp.path().join("fp-db");
    std::fs::create_dir_all(&fp_db).unwrap();
    write_exec(
        &mock_bin.join("flatpak"),
        &format!(
            "#!/usr/bin/env bash\n\
             echo \"flatpak $*\" >> '{}'\n\
             case \"$1\" in\n\
               install)\n\
                 for app; do :; done\n\
                 touch '{}/'\"${{app%%//*}}\"\n\
                 exit 0 ;;\n\
               info)\n\
                 for app; do :; done\n\
                 [ -f '{}/'\"$app\" ] && exit 0 || exit 1 ;;\n\
               list) exit 0 ;;\n\
             esac\n\
             exit 0\n",
            calls_log.display(),
            fp_db.display(),
            fp_db.display()
        ),
    );

    let seed_dev_img = tmp.path().join("gflseed-part.img");
    std::fs::write(&seed_dev_img, vec![0xA5_u8; 4096]).unwrap();

    let test_path = format!(
        "{}:{}",
        mock_bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let init_script = seed_dir.join("gfl/togo/gfl-togo-init.sh");
    let out = Command::new("bash")
        .arg(&init_script)
        .arg("grow-and-seed")
        .env("PATH", &test_path)
        .env("GFL_ROOT_PREFIX", &fake_root)
        .env("GFL_SEED_DIR", &seed_dir)
        .env("GFL_OFFLINE_CACHE_DIR", &cache_dir)
        .env("GFL_SKIP_HOST_PROBES", "1")
        .env("GFL_TEST_RUN_GROWFS", "1")
        .env("GFL_TEST_ROOT_FSTYPE", "btrfs")
        .env("GFL_TEST_RUN_SWAPOFF", "1")
        .env("GFL_TEST_RUN_USER_TOOLS", "1")
        .env("GFL_TEST_SEED_BLOCK_DEV", &seed_dev_img)
        .env("GFL_TEST_WIPE_SEED_DEV_FILE", &seed_dev_img)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "gfl-togo-init.sh failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let calls = std::fs::read_to_string(&calls_log).unwrap();

    // 1. Online rootfs expansion
    assert!(
        calls.contains("btrfs filesystem resize max /"),
        "expected online btrfs resize in:\n{calls}"
    );

    // 2. Iron Law 1: Flash Wear Protection
    assert!(
        calls.contains("swapoff -a"),
        "expected swapoff -a:\n{calls}"
    );
    let fstab = std::fs::read_to_string(fake_root.join("etc/fstab")).unwrap();
    assert!(
        !fstab.contains("dead-swap") && !fstab.contains(" swap "),
        "disk swap must be stripped from /etc/fstab:\n{fstab}"
    );
    assert!(
        fstab.contains("compress=zstd:1")
            && fstab.contains("noatime")
            && fstab.contains("ssd")
            && !fstab.contains("relatime"),
        "btrfs root must enforce compress=zstd:1,noatime,ssd:\n{fstab}"
    );
    let journald =
        std::fs::read_to_string(fake_root.join("etc/systemd/journald.conf.d/90-gfl-togo.conf"))
            .unwrap();
    assert!(journald.contains("SystemMaxUse=64M") && journald.contains("RuntimeMaxUse=32M"));
    let zram = std::fs::read_to_string(fake_root.join("etc/systemd/zram-generator.conf")).unwrap();
    assert!(zram.contains("[zram0]") && zram.contains("compression-algorithm = zstd"));

    // 3. Iron Law 4: Cross-Machine Roaming & Host-Disk Isolation
    assert!(
        !fake_root.join("etc/X11/xorg.conf").exists()
            && !fake_root
                .join("etc/X11/xorg.conf.d/20-nvidia-static.conf")
                .exists(),
        "static Xorg GPU configs must be removed for cross-PC GPU roaming"
    );
    let dracut =
        std::fs::read_to_string(fake_root.join("etc/dracut.conf.d/90-gfl-togo-universal.conf"))
            .unwrap();
    assert!(dracut.contains("hostonly=\"no\""));
    let initramfs = std::fs::read_to_string(
        fake_root.join("etc/initramfs-tools/conf.d/90-gfl-togo-universal.conf"),
    )
    .unwrap();
    assert!(initramfs.contains("MODULES=most"));
    let udev_rule = std::fs::read_to_string(
        fake_root.join("etc/udev/rules.d/90-gfl-togo-protect-host-disks.rules"),
    )
    .unwrap();
    assert!(udev_rule.contains(
        "SUBSYSTEM==\"block\", ENV{ID_BUS}!=\"usb\", KERNEL==\"nvme*|sd*|vd*|mmcblk*\", ENV{UDISKS_AUTO}=\"0\""
    ));
    let sleep_conf =
        std::fs::read_to_string(fake_root.join("etc/systemd/sleep.conf.d/90-gfl-togo.conf"))
            .unwrap();
    assert!(
        sleep_conf.contains("AllowHibernation=no")
            && sleep_conf.contains("AllowHybridSleep=no")
            && sleep_conf.contains("AllowSuspendThenHibernate=no")
    );

    // 4. Iron Law 3: Identity, Locale, UTC RTC, 0600 Secrets & CN/Docker Proxy Drop-ins
    assert!(calls.contains("useradd -m -s /bin/bash -c Zhang San zhangsan"));
    assert!(calls.contains(&format!(
        "chpasswd -e < zhangsan:{}",
        i.identity.password_sha512
    )));
    let shadow = std::fs::read_to_string(fake_root.join("etc/shadow")).unwrap();
    assert!(shadow.contains(&format!("zhangsan:{}:", i.identity.password_sha512)));
    assert_eq!(
        std::fs::metadata(fake_root.join("etc/shadow"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    assert_eq!(
        std::fs::read_to_string(fake_root.join("etc/hostname"))
            .unwrap()
            .trim(),
        "zhangsan-pc"
    );
    assert_eq!(
        std::fs::read_to_string(fake_root.join("etc/locale.conf"))
            .unwrap()
            .trim(),
        "LANG=zh_CN.UTF-8"
    );
    assert!(
        std::fs::read_to_string(fake_root.join("etc/adjtime"))
            .unwrap()
            .ends_with("UTC\n"),
        "To-Go SSD must use UTC RTC so borrowed host Windows clocks are not shifted"
    );
    assert_eq!(
        std::fs::read_link(fake_root.join("etc/localtime"))
            .unwrap()
            .to_str()
            .unwrap(),
        "/usr/share/zoneinfo/Asia/Shanghai"
    );

    for secret_target in [
        fake_root.join("usr/local/lib/goforlinux/gfl.env"),
        fake_root.join("etc/NetworkManager/system-connections/goforlinux-wifi.nmconnection"),
        fake_root.join("home/zhangsan/.ssh/authorized_keys"),
        fake_root.join("etc/systemd/system/docker.service.d/95-goforlinux-proxy.conf"),
    ] {
        assert!(
            secret_target.is_file(),
            "missing expected secret file {}",
            secret_target.display()
        );
        let mode = std::fs::metadata(&secret_target)
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(
            mode,
            0o600,
            "{} must be strictly 0600, got {:o}",
            secret_target.display(),
            mode
        );
    }
    let docker_proxy = std::fs::read_to_string(
        fake_root.join("etc/systemd/system/docker.service.d/95-goforlinux-proxy.conf"),
    )
    .unwrap();
    assert!(docker_proxy.contains("http://devuser:SecretProxyPass99@10.0.0.2:7890"));

    // Verify CN Astral uv, GOPROXY, and container registry mirror files
    for uv_path in [
        fake_root.join("etc/skel/.config/uv/uv.toml"),
        fake_root.join("home/zhangsan/.config/uv/uv.toml"),
    ] {
        let uv_toml = std::fs::read_to_string(&uv_path).unwrap();
        assert!(uv_toml.contains("[[index]]"));
        assert!(uv_toml.contains("url = \"https://pypi.tuna.tsinghua.edu.cn/simple\""));
        assert!(uv_toml.contains("default = true"));
    }
    let cn_env =
        std::fs::read_to_string(fake_root.join("etc/environment.d/60-goforlinux-cn-dev.conf"))
            .unwrap();
    assert!(cn_env.contains("GOPROXY=https://goproxy.cn,direct"));
    let cn_reg = std::fs::read_to_string(
        fake_root.join("etc/containers/registries.conf.d/60-goforlinux-cn.conf"),
    )
    .unwrap();
    assert!(cn_reg.contains("prefix = \"docker.io\""));

    // 5. SC-01 Direct package magic + pinned SHA-256 verification & Flatpak offline sideload
    let state_dir = fake_root.join("var/lib/goforlinux");
    assert!(
        state_dir.join("direct-chrome.done").is_file(),
        "valid magic + matching SHA-256 chrome.deb must install from GFLCACHE"
    );
    assert!(
        !state_dir.join("direct-vscode.done").is_file(),
        "HTML captive-portal vscode.deb must be rejected by magic-byte check"
    );
    assert!(
        !state_dir.join("direct-wechat.done").is_file(),
        "hash-mismatched wechat.deb must be rejected by pinned SHA-256 check"
    );
    assert!(fp_db.join("com.qq.QQ").is_file());
    assert!(fp_db.join("org.videolan.VLC").is_file());

    // 6. Cryptographic GFLSEED Secret Wipe
    assert!(
        !seed_dir.join("gfl/togo/gfl.env").exists(),
        "gfl.env must be wiped from GFLSEED"
    );
    assert!(
        !seed_dir.join("gfl/togo/password.sha512").exists(),
        "password.sha512 must be wiped from GFLSEED"
    );
    assert!(
        !seed_dir
            .join("gfl/togo/goforlinux-wifi.nmconnection")
            .exists(),
        "Wi-Fi nmconnection must be wiped from GFLSEED"
    );
    assert!(seed_dir.join("gfl-seeded.done").is_file());
    assert!(state_dir.join("togo-seeded.done").is_file());
    let wiped_bytes = std::fs::read(&seed_dev_img).unwrap();
    assert!(
        wiped_bytes.iter().all(|&b| b == 0),
        "backing GFLSEED partition device must be completely zero-filled"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn phase6_doctor_multi_gpu_sysfs_bazzite_receipt_path_and_docker_systemd_check() {
    let tmp = tempfile::tempdir().unwrap();
    let root_dir = tmp.path().join("atomic-root");
    let lib_dir = root_dir.join("usr/local/lib/goforlinux");
    let state_dir = root_dir.join("var/lib/goforlinux");
    let pci_dir = root_dir.join("sys/bus/pci/devices");
    std::fs::create_dir_all(&lib_dir).unwrap();
    std::fs::create_dir_all(&state_dir).unwrap();
    std::fs::create_dir_all(&pci_dir).unwrap();

    // Install gfl-doctor and simulate Bazzite /usr/local/share/goforlinux/setup-receipt.html
    let doctor_src =
        std::fs::read_to_string(root().join("crates/gfl-adapter/assets/gfl-doctor.sh")).unwrap();
    let doctor_bin = tmp.path().join("gfl-doctor");
    write_exec(&doctor_bin, &doctor_src);

    std::fs::write(
        lib_dir.join("gfl.env"),
        "GFL_DISTRO_ID='bazzite-nvidia'\n\
         GFL_ATOMIC='1'\n\
         GFL_USERNAME='gamer'\n\
         GFL_CONTAINER_RUNTIME='docker'\n",
    )
    .unwrap();
    std::fs::write(state_dir.join("native.done"), b"").unwrap();
    std::fs::write(state_dir.join("firstboot.done"), b"").unwrap();
    std::fs::write(state_dir.join("step-container-runtime.done"), b"").unwrap();
    let local_receipt = root_dir.join("usr/local/share/goforlinux/setup-receipt.html");
    std::fs::create_dir_all(local_receipt.parent().unwrap()).unwrap();
    std::fs::write(&local_receipt, "<html>receipt</html>").unwrap();

    // Synthetic hybrid laptop sysfs: Intel iGPU (0x030000 -> i915) + NVIDIA dGPU (0x030200 -> nvidia) + NIC (0x020000)
    let drv_root = tmp.path().join("drivers");
    std::fs::create_dir_all(drv_root.join("i915")).unwrap();
    std::fs::create_dir_all(drv_root.join("nvidia")).unwrap();

    let igpu = pci_dir.join("0000:00:02.0");
    std::fs::create_dir_all(&igpu).unwrap();
    std::fs::write(igpu.join("class"), "0x030000\n").unwrap();
    std::fs::write(igpu.join("vendor"), "0x8086\n").unwrap();
    std::fs::write(igpu.join("device"), "0x46a6\n").unwrap();
    std::os::unix::fs::symlink(drv_root.join("i915"), igpu.join("driver")).unwrap();

    let dgpu = pci_dir.join("0000:01:00.0");
    std::fs::create_dir_all(&dgpu).unwrap();
    std::fs::write(dgpu.join("class"), "0x030200\n").unwrap();
    std::fs::write(dgpu.join("vendor"), "0x10de\n").unwrap();
    std::fs::write(dgpu.join("device"), "0x28e0\n").unwrap();
    std::os::unix::fs::symlink(drv_root.join("nvidia"), dgpu.join("driver")).unwrap();

    let nic = pci_dir.join("0000:02:00.0");
    std::fs::create_dir_all(&nic).unwrap();
    std::fs::write(nic.join("class"), "0x020000\n").unwrap();
    std::fs::write(nic.join("vendor"), "0x8086\n").unwrap();
    std::fs::write(nic.join("device"), "0x15f3\n").unwrap();

    let human_out = Command::new("bash")
        .arg(&doctor_bin)
        .env("GFL_ROOT_PREFIX", &root_dir)
        .output()
        .unwrap();
    assert!(human_out.status.success());
    let human = String::from_utf8(human_out.stdout).unwrap();
    assert!(
        human.contains("xdg-open /usr/local/share/goforlinux/setup-receipt.html"),
        "Bazzite receipt path must point to /usr/local/share:\n{human}"
    );
    assert!(
        !human.contains("xdg-open /usr/share/goforlinux/setup-receipt.html"),
        "must not print non-existent /usr/share receipt path:\n{human}"
    );
    assert!(
        human.contains("0000:00:02.0")
            && human.contains("driver: i915")
            && human.contains("0000:01:00.0")
            && human.contains("driver: nvidia"),
        "all 0x0300/0x0302 GPUs and bound drivers must appear:\n{human}"
    );

    let json_out = Command::new("bash")
        .arg(&doctor_bin)
        .arg("--json")
        .env("GFL_ROOT_PREFIX", &root_dir)
        .output()
        .unwrap();
    assert!(json_out.status.success());
    let doc_json: serde_json::Value = serde_json::from_slice(&json_out.stdout).unwrap();
    assert_eq!(
        doc_json["receipt_path"],
        "/usr/local/share/goforlinux/setup-receipt.html"
    );
    let gpus = doc_json["gpus"].as_array().unwrap();
    assert_eq!(gpus.len(), 2);
    assert_eq!(gpus[0]["driver"], "i915");
    assert_eq!(gpus[1]["driver"], "nvidia");

    // Verify live Docker readiness checks `systemctl is-active --quiet docker.service || docker.socket`
    let mock_bin = tmp.path().join("docker-bin");
    std::fs::create_dir_all(&mock_bin).unwrap();
    write_exec(&mock_bin.join("docker"), "#!/usr/bin/env bash\nexit 0\n");
    write_exec(
        &mock_bin.join("id"),
        "#!/usr/bin/env bash\nif [ \"$1\" = \"-nG\" ]; then echo 'wheel docker'; exit 0; fi\nexec /usr/bin/id \"$@\"\n",
    );
    let active_unit_file = tmp.path().join("active-unit");
    std::fs::write(&active_unit_file, "none").unwrap();
    write_exec(
        &mock_bin.join("systemctl"),
        &format!(
            "#!/usr/bin/env bash\n\
             if [ \"$1\" = \"is-active\" ]; then\n\
               for u; do :; done\n\
               [ \"$u\" = \"$(cat '{}')\" ] && exit 0 || exit 3\n\
             fi\n\
             exit 0\n",
            active_unit_file.display()
        ),
    );
    let test_path = format!(
        "{}:{}",
        mock_bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );

    // Neither docker.service nor docker.socket active -> container_ready = false
    let inactive_out = Command::new("bash")
        .arg(&doctor_bin)
        .arg("--json")
        .env("PATH", &test_path)
        .env("GFL_ROOT_PREFIX", "")
        .env("GFL_LIB_DIR", &lib_dir)
        .env("GFL_STATE_DIR", &state_dir)
        .env("GFL_SYS_PCI_DIR", &pci_dir)
        .output()
        .unwrap();
    assert!(inactive_out.status.success());
    let inactive_json: serde_json::Value = serde_json::from_slice(&inactive_out.stdout).unwrap();
    assert_eq!(
        inactive_json["container_ready"], false,
        "Docker must report container_ready=false when neither docker.service nor docker.socket is active"
    );

    // Activate docker.socket -> container_ready = true
    std::fs::write(&active_unit_file, "docker.socket").unwrap();
    let active_out = Command::new("bash")
        .arg(&doctor_bin)
        .arg("--json")
        .env("PATH", &test_path)
        .env("GFL_ROOT_PREFIX", "")
        .env("GFL_LIB_DIR", &lib_dir)
        .env("GFL_STATE_DIR", &state_dir)
        .env("GFL_SYS_PCI_DIR", &pci_dir)
        .output()
        .unwrap();
    assert!(active_out.status.success());
    let active_json: serde_json::Value = serde_json::from_slice(&active_out.stdout).unwrap();
    assert_eq!(
        active_json["container_ready"], true,
        "Docker must report container_ready=true when docker.socket is active"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn phase6_togo_live_boot_wipes_gflseed_before_sideload_and_keeps_atomic_firstboot_armed() {
    use std::collections::BTreeMap;

    let mut i = intent("ubuntu-cn-wipe.json");
    i.target.distro_id = "bazzite-kde".into();
    i.output.mode = gfl_schema::OutputMode::LinuxToGo;
    i.identity.enable_ssh_server = true;
    i.experience.ime_preset = gfl_schema::ImePreset::Pinyin;
    i.experience.container_runtime = gfl_schema::ContainerRuntime::Docker;
    i.software.curated_ids.clear();
    i.software.flatpak_ids = vec!["org.videolan.VLC".into()];

    let mut cat = catalog();
    cat.distros.push(gfl_schema::DistroSpec {
        id: "bazzite-kde".into(),
        family: gfl_schema::DistroFamily::Fedora,
        adapter: "fedora-atomic-v1".into(),
        name: "Bazzite Desktop".into(),
        version: "45".into(),
        codename: None,
        arch: "x86_64".into(),
        scene_badge_i18n: Default::default(),
        summary_i18n: Default::default(),
        iso: gfl_schema::IsoSpec {
            filename: "bazzite-stable-amd64.iso".into(),
            size_bytes: 7_907_770_368,
            sha256: None,
            checksum_url: "https://download.bazzite.gg/bazzite-stable-amd64.iso-CHECKSUM".into(),
            relative_path: "bazzite-stable-amd64.iso".into(),
        },
        togo: None,
        pools: gfl_schema::DistroPools {
            iso: "fedora".into(),
            pkg: "fedora".into(),
            rpmfusion: None,
            flathub: "flathub".into(),
        },
    });
    let distro = cat.distro("bazzite-kde").unwrap();
    let seed_files =
        gfl_adapter::generate_togo_seed_files(&i, distro, &cat, &BTreeMap::new()).unwrap();

    let tmp = tempfile::tempdir().unwrap();
    let seed_dir = tmp.path().join("gflseed");
    for f in &seed_files {
        let dst = seed_dir.join(&f.path);
        std::fs::create_dir_all(dst.parent().unwrap()).unwrap();
        std::fs::write(&dst, &f.contents).unwrap();
        if f.executable {
            std::fs::set_permissions(&dst, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }

    let cache_dir = tmp.path().join("gflcache");
    std::fs::create_dir_all(cache_dir.join(".ostree/repo")).unwrap();
    std::fs::write(cache_dir.join(".ostree/repo/summary.idx"), b"IDX").unwrap();

    let fake_root = tmp.path().join("atomic-rootfs");
    std::fs::create_dir_all(fake_root.join("etc")).unwrap();
    std::fs::write(
        fake_root.join("etc/fstab"),
        "LABEL=GFLROOT / btrfs defaults 0 0\n",
    )
    .unwrap();

    let mock_bin = tmp.path().join("mock-bin");
    std::fs::create_dir_all(&mock_bin).unwrap();
    let calls_log = tmp.path().join("calls.log");
    std::fs::write(&calls_log, "").unwrap();
    for tool in [
        "btrfs", "swapoff", "useradd", "usermod", "chpasswd", "flatpak",
    ] {
        write_exec(
            &mock_bin.join(tool),
            &format!(
                "#!/usr/bin/env bash\necho \"{tool} $*\" >> '{}'\nexit 0\n",
                calls_log.display()
            ),
        );
    }

    let seed_dev_img = tmp.path().join("gflseed-part.img");
    std::fs::write(&seed_dev_img, vec![0xA5_u8; 4096]).unwrap();

    let test_path = format!(
        "{}:{}",
        mock_bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let init_script = seed_dir.join("gfl/togo/gfl-togo-init.sh");
    let out = Command::new("bash")
        .arg(&init_script)
        .arg("grow-and-seed")
        .env("PATH", &test_path)
        .env("GFL_ROOT_PREFIX", &fake_root)
        .env("GFL_SEED_DIR", &seed_dir)
        .env("GFL_OFFLINE_CACHE_DIR", &cache_dir)
        .env("GFL_SKIP_HOST_PROBES", "1")
        .env("GFL_TOGO_DEFER_SIDELOAD", "1")
        .env("GFL_TEST_SEED_BLOCK_DEV", &seed_dev_img)
        .env("GFL_TEST_WIPE_SEED_DEV_FILE", &seed_dev_img)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "gfl-togo-init.sh live-defer mode failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let calls = std::fs::read_to_string(&calls_log).unwrap();
    assert!(
        !calls.contains("flatpak "),
        "live early boot (< 45s) MUST NOT synchronously sideload multi-GiB Flatpaks before wiping GFLSEED:\n{calls}"
    );

    let state_dir = fake_root.join("var/lib/goforlinux");
    assert!(
        !state_dir.join("native.done").exists(),
        "Bazzite To-Go must NOT prematurely mark native.done before distro-fedora-atomic.sh runs IME/sshd/docker"
    );
    assert!(
        fake_root
            .join("etc/systemd/system/multi-user.target.wants/gfl-firstboot.service")
            .is_symlink(),
        "gfl-firstboot.service must be armed to handle GFLCACHE sideload + Atomic IME/sshd/docker"
    );
    assert!(state_dir.join("togo-seeded.done").is_file());
    assert!(!seed_dir.join("gfl/togo/gfl.env").exists());
    assert!(!seed_dir.join("gfl/togo/password.sha512").exists());
    let wiped = std::fs::read(&seed_dev_img).unwrap();
    assert!(wiped.iter().all(|&b| b == 0));
}

#[cfg(target_os = "linux")]
#[test]
fn bazzite_ventoy_dracut_hook_prevents_duplicate_interactive_defaults_execution() {
    let mut cat = catalog();
    cat.distros.push(gfl_schema::DistroSpec {
        id: "bazzite-kde".into(),
        family: gfl_schema::DistroFamily::Fedora,
        adapter: "fedora-atomic-v1".into(),
        name: "Bazzite KDE".into(),
        version: "45".into(),
        codename: None,
        arch: "x86_64".into(),
        scene_badge_i18n: Default::default(),
        summary_i18n: Default::default(),
        iso: gfl_schema::IsoSpec {
            filename: "bazzite-stable-amd64.iso".into(),
            size_bytes: 7_907_770_368,
            sha256: None,
            checksum_url: "https://download.bazzite.gg/bazzite-stable-amd64.iso-CHECKSUM".into(),
            relative_path: "bazzite-stable-amd64.iso".into(),
        },
        togo: None,
        pools: gfl_schema::DistroPools {
            iso: "fedora".into(),
            pkg: "fedora".into(),
            rpmfusion: None,
            flathub: "flathub".into(),
        },
    });
    let mut i = intent("fedora-global.json");
    i.target.distro_id = "bazzite-kde".into();
    let payload = generate_payload(&i, &cat).unwrap();

    let bridge = payload
        .ventoy_files
        .iter()
        .find(|f| f.path.ends_with("-live-bridge.tar.gz"))
        .expect("bazzite live-bridge.tar.gz");
    let tmp = tempfile::tempdir().unwrap();
    let gz_path = tmp.path().join("bridge.tar.gz");
    std::fs::write(&gz_path, &bridge.contents).unwrap();
    let gunzip_out = Command::new("gzip")
        .args(["-dc", gz_path.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(gunzip_out.status.success());
    let tar_str = String::from_utf8_lossy(&gunzip_out.stdout);
    let hook_start = tar_str.find("#!/bin/sh").expect("hook shebang");
    let hook_end = tar_str[hook_start..]
        .find('\0')
        .map(|off| hook_start + off)
        .unwrap_or(tar_str.len());
    let hook_body = &tar_str[hook_start..hook_end];
    bash_syntax_ok("bazzite-ventoy-dracut-hook", hook_body);

    // Simulate an inst.stage2 Bazzite sysroot (NO /sysroot/usr/bin/liveinst) with upstream interactive-defaults.ks
    let fake_root = tmp.path();
    let sysroot_anaconda = fake_root.join("sysroot/usr/share/anaconda");
    let ventoy_dir = fake_root.join("ventoy");
    std::fs::create_dir_all(&sysroot_anaconda).unwrap();
    std::fs::create_dir_all(&ventoy_dir).unwrap();

    let upstream_ks_content = "lang en_US.UTF-8\nostreecontainer --url=/run/install/repo/bazzite-stable --transport=oci --no-signature-verification\n%post\nbootc usr-overlay || true\n%end\n";
    std::fs::write(
        sysroot_anaconda.join("interactive-defaults.ks"),
        upstream_ks_content,
    )
    .unwrap();
    let safe_ks = payload
        .ventoy_files
        .iter()
        .find(|f| f.path.ends_with("-safe.ks"))
        .unwrap();
    std::fs::write(ventoy_dir.join("autoinstall"), &safe_ks.contents).unwrap();

    // Rewrite absolute /ventoy and /sysroot paths to fake_root for unprivileged host execution
    let relocated_hook = hook_body
        .replace("/ventoy", ventoy_dir.to_str().unwrap())
        .replace("/sysroot", fake_root.join("sysroot").to_str().unwrap());
    let hook_path = fake_root.join("run-hook.sh");
    std::fs::write(&hook_path, relocated_hook).unwrap();

    let status = Command::new("sh").arg(&hook_path).status().unwrap();
    assert!(status.success());

    // 1. Upstream interactive-defaults.ks is backed up to gfl-orig-interactive-defaults.ks
    let backed_up =
        std::fs::read_to_string(sysroot_anaconda.join("gfl-orig-interactive-defaults.ks")).unwrap();
    assert_eq!(backed_up, upstream_ks_content);
    // 2. Active interactive-defaults.ks is truncated to 0 bytes so Anaconda does not execute it twice alongside inst.ks
    let active_len = std::fs::metadata(sysroot_anaconda.join("interactive-defaults.ks"))
        .unwrap()
        .len();
    assert_eq!(active_len, 0);

    // 3. Running %pre with GFL_ORIG_KS pointing to gfl-orig-interactive-defaults.ks extracts ostreecontainer once
    let ks_str = std::str::from_utf8(&safe_ks.contents).unwrap();
    let pre_script = extract_kickstart_pre(ks_str);
    let ks_tmp = fake_root.join("ks-tmp");
    let pre_path = fake_root.join("run-pre.sh");
    std::fs::write(&pre_path, pre_script).unwrap();
    let pre_status = Command::new("bash")
        .arg(&pre_path)
        .env("GFL_KS_TMP_DIR", &ks_tmp)
        .env("GFL_ROOTFSBASE", fake_root.join("empty-rootfsbase"))
        .env("GFL_INSTALL_REPO", fake_root.join("empty-repo"))
        .env("GFL_ANACONDA_POST_SCRIPTS", fake_root.join("empty-post"))
        .env(
            "GFL_ORIG_KS",
            sysroot_anaconda.join("gfl-orig-interactive-defaults.ks"),
        )
        .status()
        .unwrap();
    assert!(pre_status.success());
    let extracted = std::fs::read_to_string(ks_tmp.join("gfl-upstream-defaults.ks")).unwrap();
    assert_eq!(
        extracted.matches("ostreecontainer ").count(),
        1,
        "expected exactly one ostreecontainer directive in:\n{extracted}"
    );
    assert!(extracted.contains("bootc usr-overlay"));
}
