//! End-to-end adapter tests over the four reference scenarios
//! (Ubuntu/Fedora × global/cn, safe/wipe).

use std::path::{Path, PathBuf};
use std::process::Command;

use gfl_adapter::context::ProvisionContext;
use gfl_adapter::generate_payload;
use gfl_schema::{BootEntryKind, GeneratedPayload, RemoteCatalog, UserIntent};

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

/// Pull every `echo <b64> | base64 -d > /target<path>` out of the late-commands.
fn decode_late_command_files(user_data: &str) -> Vec<(String, Vec<u8>)> {
    let doc: serde_yaml::Value = serde_yaml::from_str(user_data).unwrap();
    let cmds = doc["autoinstall"]["late-commands"].as_sequence().unwrap();
    let mut out = Vec::new();
    for c in cmds {
        let c = c.as_str().unwrap();
        if let Some(rest) = c.split("&& echo ").nth(1) {
            let (b64, tail) = rest.split_once(" | base64 -d > /target").unwrap();
            let path = tail.split_whitespace().next().unwrap().to_string();
            let decoded = bash_ok(&format!("echo {b64} | base64 -d"));
            out.push((path, decoded.into_bytes()));
        }
    }
    out
}

#[test]
fn ubuntu_global_safe_user_data() {
    let (i, p) = generate("ubuntu-global.json");
    let ud = text(&p, "gfl/seed/user-data");
    assert!(ud.starts_with("#cloud-config\n"));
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
    assert!(
        p.overlay("gfl/seed-wipe/user-data").is_none(),
        "no wipe seed unless requested"
    );

    let titles: Vec<_> = p.boot_menu.entries.iter().map(|e| e.kind).collect();
    assert_eq!(titles, [BootEntryKind::SafeInstall, BootEntryKind::TryLive]);
    assert!(
        p.boot_menu.entries.iter().all(|e| e.title.is_ascii()),
        "GRUB titles stay ASCII"
    );
}

#[test]
fn ubuntu_env_carries_values_safely() {
    let (_, p) = generate("ubuntu-global.json");
    let files = decode_late_command_files(text(&p, "gfl/seed/user-data"));
    let env = files
        .iter()
        .find(|(p, _)| p.ends_with("/gfl.env"))
        .expect("gfl.env written");
    let env = String::from_utf8(env.1.clone()).unwrap();
    let out = bash_ok(&format!(
        "{env}\nprintf '%s\\n' \"$GFL_FAMILY\" \"$GFL_UBUNTU_CODENAME\" \"$GFL_GAMING\" \"${{GFL_PKG_MIRRORS[0]}}\" \
         \"${{GFL_PKG_MIRRORS[-1]}}\" \"${{#GFL_FLATPAKS[@]}}\" \"${{GFL_APT_PACKAGES[*]}}\" \"${{GFL_DIRECT_IDS[*]}}\""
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
    assert_eq!(
        lines[7], "chrome vscode",
        "vendor packages (steam comes from the archive)"
    );
    // Secrets never land in gfl.env.
    assert!(!env.contains("word"), "Wi-Fi PSK must not be in gfl.env");

    let nm = files
        .iter()
        .find(|(p, _)| p.ends_with(".nmconnection"))
        .expect("wifi profile");
    let nm = String::from_utf8(nm.1.clone()).unwrap();
    assert!(nm.contains("key-mgmt=wpa-psk"));
    assert!(nm.contains("psk=pa$$ 'word' \"x\" `id`"));
    let mode_cmd = text(&p, "gfl/seed/user-data")
        .contains("chmod 600 /target/etc/NetworkManager/system-connections/");
    assert!(mode_cmd, "nmconnection must be 0600");
}

#[test]
fn ubuntu_cn_wipe_has_both_seeds_and_cn_mirrors() {
    let (_, p) = generate("ubuntu-cn-wipe.json");
    let wipe: serde_yaml::Value =
        serde_yaml::from_str(text(&p, "gfl/seed-wipe/user-data")).unwrap();
    let ai = &wipe["autoinstall"];
    assert_eq!(ai["storage"]["layout"]["name"], "direct");
    assert!(ai.get("interactive-sections").is_none());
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
    // VM seed uses the mode the user picked (wipe).
    let vm = p
        .vm_seed_files
        .iter()
        .find(|f| f.path == "user-data")
        .unwrap();
    assert!(vm.as_str().unwrap().contains("storage:"));
    assert_eq!(p.vm_seed_label, "CIDATA");

    let files = decode_late_command_files(text(&p, "gfl/seed/user-data"));
    let env = String::from_utf8(
        files
            .iter()
            .find(|(p, _)| p.ends_with("/gfl.env"))
            .unwrap()
            .1
            .clone(),
    )
    .unwrap();
    let out = bash_ok(&format!(
        "{env}\nprintf '%s\\n' \"$GFL_IME\" \"$GFL_CJK_FONTS\" \"${{GFL_FLATHUB_MIRRORS[0]}}\" \"$GFL_PROXY_HTTP\" \"${{GFL_FLATPAKS[*]}}\""
    ));
    let l: Vec<&str> = out.lines().collect();
    assert_eq!(l[0], "pinyin");
    assert_eq!(l[1], "1");
    assert_eq!(l[2], "https://mirrors.ustc.edu.cn/flathub");
    assert_eq!(l[3], "http://192.168.1.2:7890");
    assert_eq!(l[4], "com.qq.QQ com.wps.Office org.videolan.VLC");
}

#[test]
fn fedora_global_kickstart() {
    let (_, p) = generate("fedora-global.json");
    let ks = text(&p, "gfl/ks-safe.cfg");
    assert!(ks.contains("lang en_US.UTF-8\n"));
    assert!(ks.contains("keyboard --xlayouts='us'\n"));
    assert!(ks.contains("timezone America/Los_Angeles\n"));
    assert!(ks.contains(
        "user --name=sam --gecos=\"Sam O'Neil\" --groups=wheel --iscrypted --password=$6$"
    ));
    assert!(
        !ks.contains("clearpart"),
        "safe mode leaves storage interactive"
    );
    assert!(!ks.contains("autopart"));
    assert!(p.overlay("gfl/ks-wipe.cfg").is_none());
    // Kickstart section markers must only appear where we put them.
    let markers: Vec<&str> = ks.lines().filter(|l| l.starts_with('%')).collect();
    assert_eq!(
        markers,
        ["%post --log=/var/log/goforlinux-ks-post.log", "%end"]
    );
    assert_eq!(p.boot_menu.grub_cfg_paths[0], "EFI/BOOT/grub.cfg");
    let safe = &p.boot_menu.entries[0];
    assert_eq!(
        safe.extra_args,
        ["inst.ks=hd:LABEL=GOFORLINUX:/gfl/ks-safe.cfg", "liveinst"]
    );
}

/// Every heredoc in the kickstart must decode to exactly the installed file.
#[test]
fn fedora_kickstart_embeds_files_losslessly() {
    let (i, p) = generate("fedora-cn-wipe.json");
    let ks = text(&p, "gfl/ks-wipe.cfg");
    assert!(
        ks.contains(
            "zerombr\nclearpart --all --initlabel --disklabel=gpt\nautopart --type=btrfs\n"
        )
    );
    let cat = catalog();
    let ctx = ProvisionContext::build(&i, cat.distro(&i.target.distro_id).unwrap(), &cat).unwrap();
    let expected = ctx.installed_files();
    let mut found = 0;
    let mut rest = ks;
    while let Some(start) = rest.find("base64 -d > ") {
        let after = &rest[start + "base64 -d > ".len()..];
        let (path, after) = after.split_once(" <<'GFL_B64_EOF'\n").unwrap();
        let (b64, after) = after.split_once("\nGFL_B64_EOF\n").unwrap();
        let decoded = bash_ok(&format!("base64 -d <<'EOF'\n{b64}\nEOF"));
        let want = expected
            .iter()
            .find(|f| f.path == path)
            .unwrap_or_else(|| panic!("unexpected {path}"));
        assert_eq!(decoded.as_bytes(), &want.contents[..], "{path}");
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
    let out = bash_ok(&format!(
        "{env}\nprintf '%s\\n' \"$GFL_FAMILY\" \"$GFL_FEDORA_VERSION\" \"$GFL_DNF_OVERRIDE\" \"${{GFL_RPMFUSION_MIRRORS[0]}}\" \"${{GFL_RPMFUSION_MIRRORS[-1]}}\""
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

#[test]
fn fedora_global_keeps_metalink_and_resolves_rpmfusion_steam() {
    let i = intent("fedora-global.json");
    let cat = catalog();
    let ctx = ProvisionContext::build(&i, cat.distro(&i.target.distro_id).unwrap(), &cat).unwrap();
    let env = ctx.render_env();
    let out = bash_ok(&format!(
        "{env}\nprintf '%s\\n' \"$GFL_DNF_OVERRIDE\" \"$GFL_DNF_NEEDS_RPMFUSION\" \"${{GFL_DNF_PACKAGES[*]}}\" \"${{GFL_DIRECT_IDS[*]}}\""
    ));
    let l: Vec<&str> = out.lines().collect();
    assert_eq!(l, ["0", "1", "steam", "chrome vscode"]);
}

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
    assert_eq!(p.ventoy_files.len(), 2);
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
/// the first Flathub mirror is broken, so installs must fail over to the second one,
/// and an app that never installs must be recorded for the Retry shortcut.
#[test]
fn flatpak_stage_fails_over_between_mirrors() {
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
GFL_FLATHUB_MIRRORS=( 'https://broken.example/flathub' 'https://good.example/flathub' )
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

fn write_exec(p: &Path, content: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(p, content).unwrap();
    std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755)).unwrap();
}
