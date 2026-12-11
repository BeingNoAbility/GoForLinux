//! Real-firmware UEFI Secure Boot smoke test.
//!
//! Packs the host's Microsoft-signed Ubuntu `shimx64.efi` + Canonical-signed
//! `gcdx64.efi.signed` into a synthetic ISO, builds a pure-Rust GPT+FAT32 UEFI disk image
//! via [`gfl_usb::build_virtual_usb`], and boots it under QEMU + `OVMF_CODE_4M.ms.fd`
//! (real Microsoft Secure Boot keys enforced).
//!
//! Run manually or in CI with:
//! `cargo test -p gfl-usb --test qemu_secure_boot -- --ignored --nocapture`

use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use gfl_schema::{RemoteCatalog, UserIntent};
use gfl_usb::build_virtual_usb;
use hadris_iso::read::PathSeparator;
use hadris_iso::write::options::{CreationFeatures, IsoFormatOptions};
use hadris_iso::write::{File as IsoFile, InputFiles, IsoImageWriter};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn file(name: &str, contents: Vec<u8>) -> IsoFile {
    IsoFile::File {
        name: Arc::new(name.to_string()),
        contents,
    }
}

fn dir(name: &str, children: Vec<IsoFile>) -> IsoFile {
    IsoFile::Directory {
        name: Arc::new(name.to_string()),
        children,
    }
}

fn first_existing<'a>(label: &str, candidates: &[&'a str]) -> &'a Path {
    for &c in candidates {
        let p = Path::new(c);
        if p.exists() {
            return p;
        }
    }
    panic!(
        "missing required host file for {label}; checked: {}",
        candidates.join(", ")
    );
}

#[test]
#[ignore = "requires qemu-system-x86_64, OVMF_CODE_4M.ms.fd, and Ubuntu signed shim/grub"]
fn uefi_secure_boot_loads_goforlinux_grub_menu() {
    let shim = first_existing(
        "Microsoft-signed shim",
        &[
            "/usr/lib/shim/shimx64.efi.dualsigned",
            "/usr/lib/shim/shimx64.efi.signed.latest",
            "/usr/lib/shim/shimx64.efi.signed",
        ],
    );
    let grub = first_existing(
        "Canonical-signed GRUB EFI",
        &[
            "/usr/lib/grub/x86_64-efi-signed/gcdx64.efi.signed",
            "/usr/lib/grub/x86_64-efi-signed/grubx64.efi.signed",
        ],
    );
    let mok = first_existing(
        "MokManager EFI",
        &["/usr/lib/shim/mmx64.efi.signed", "/usr/lib/shim/mmx64.efi"],
    );
    let (ovmf_code, ovmf_vars_tmpl) = if Path::new("/usr/share/OVMF/OVMF_CODE_4M.ms.fd").exists()
        && Path::new("/usr/share/OVMF/OVMF_VARS_4M.ms.fd").exists()
    {
        (
            Path::new("/usr/share/OVMF/OVMF_CODE_4M.ms.fd"),
            Path::new("/usr/share/OVMF/OVMF_VARS_4M.ms.fd"),
        )
    } else {
        (
            first_existing("OVMF_CODE.ms.fd", &["/usr/share/OVMF/OVMF_CODE.ms.fd"]),
            first_existing("OVMF_VARS.ms.fd", &["/usr/share/OVMF/OVMF_VARS.ms.fd"]),
        )
    };

    let tmp = tempfile::tempdir().unwrap();
    let iso_path = tmp.path().join("ubuntu-signed-stub.iso");
    let usb_img = tmp.path().join("goforlinux-usb.img");
    let ovmf_vars = tmp.path().join("OVMF_VARS.fd");
    let screendump = tmp.path().join("grub-screen.ppm");

    // 1. Pack a minimal ISO with real Microsoft-signed shim + Canonical-signed GRUB.
    let orig_grub = "set timeout=30\nmenuentry \"Try or Install Ubuntu\" {\n  linux /casper/vmlinuz --- quiet splash\n  initrd /casper/initrd\n}\n";
    let input = InputFiles {
        path_separator: PathSeparator::ForwardSlash,
        files: vec![
            dir(
                "EFI",
                vec![dir(
                    "BOOT",
                    vec![
                        file("BOOTX64.EFI", std::fs::read(shim).unwrap()),
                        file("grubx64.efi", std::fs::read(grub).unwrap()),
                        file("mmx64.efi", std::fs::read(mok).unwrap()),
                    ],
                )],
            ),
            dir(
                "boot",
                vec![dir(
                    "grub",
                    vec![file("grub.cfg", orig_grub.as_bytes().to_vec())],
                )],
            ),
            dir(".disk", vec![file("info", b"Ubuntu 26.04.1 LTS".to_vec())]),
            dir(
                "casper",
                vec![
                    file("vmlinuz", vec![0u8; 4096]),
                    file("initrd", vec![0u8; 4096]),
                ],
            ),
        ],
    };
    let opts = IsoFormatOptions {
        volume_name: "Ubuntu 26.04.1 LTS amd64".into(),
        system_id: None,
        volume_set_id: None,
        publisher_id: None,
        preparer_id: None,
        application_id: None,
        sector_size: 2048,
        path_separator: PathSeparator::ForwardSlash,
        features: CreationFeatures::extensions(),
        strict_charset: false,
    };
    let mut buf = Cursor::new(vec![0u8; 16 * 1024 * 1024]);
    IsoImageWriter::create(&mut buf, input, opts).unwrap();
    std::fs::write(&iso_path, buf.into_inner()).unwrap();

    // 2. Generate GoForLinux payload and build our pure-Rust GPT+FAT32 UEFI image.
    let cat: RemoteCatalog = serde_json::from_str(
        &std::fs::read_to_string(repo_root().join("catalog/catalog.v1.json")).unwrap(),
    )
    .unwrap();
    let intent: UserIntent = serde_json::from_str(
        &std::fs::read_to_string(repo_root().join("tests/fixtures/ubuntu-global.json")).unwrap(),
    )
    .unwrap();
    let mut payload = gfl_adapter::generate_payload(&intent, &cat).unwrap();
    payload.boot_menu.timeout_secs = 60;

    build_virtual_usb(&iso_path, &payload, &usb_img, &mut |_| {}).unwrap();
    std::fs::copy(ovmf_vars_tmpl, &ovmf_vars).unwrap();

    // 3. Boot under QEMU + Microsoft Secure Boot OVMF (KVM when accessible, TCG fallback in CI).
    let kvm_writable = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/kvm")
        .is_ok();

    let mut cmd = Command::new("qemu-system-x86_64");
    cmd.args([
        "-machine",
        "q35,smm=on",
        "-m",
        "1024",
        "-global",
        "driver=cfi.pflash01,property=secure,value=on",
        "-drive",
        &format!(
            "if=pflash,format=raw,unit=0,readonly=on,file={}",
            ovmf_code.display()
        ),
        "-drive",
        &format!("if=pflash,format=raw,unit=1,file={}", ovmf_vars.display()),
        "-device",
        "qemu-xhci,id=xhci",
        "-drive",
        &format!(
            "id=gflusb,file={},format=raw,if=none,readonly=on",
            usb_img.display()
        ),
        "-device",
        "usb-storage,bus=xhci.0,drive=gflusb,bootindex=1",
        "-display",
        "none",
        "-vga",
        "std",
        "-monitor",
        "stdio",
        "-serial",
        "none",
    ]);
    if kvm_writable {
        cmd.args(["-enable-kvm", "-cpu", "host"]);
    } else {
        cmd.args(["-cpu", "max"]);
    }
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn qemu-system-x86_64");

    // Allow extra boot budget when running under software TCG emulation on unprivileged CI VMs.
    let boot_wait = if kvm_writable {
        Duration::from_secs(7)
    } else {
        Duration::from_secs(18)
    };
    std::thread::sleep(boot_wait);
    {
        let stdin = child.stdin.as_mut().unwrap();
        writeln!(stdin, "screendump {}", screendump.display()).unwrap();
        stdin.flush().unwrap();
        std::thread::sleep(Duration::from_millis(800));
        writeln!(stdin, "quit").unwrap();
        stdin.flush().unwrap();
    }
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "QEMU exited with {}: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(screendump.exists(), "QEMU screendump was not created");
    let ppm_len = std::fs::metadata(&screendump).unwrap().len();
    assert!(
        ppm_len > 10_000,
        "unexpectedly small screendump ({ppm_len} bytes)"
    );

    if let Ok(copy_to) = std::env::var("GFL_SAVE_SCREENDUMP") {
        std::fs::copy(&screendump, &copy_to).unwrap();
        println!("Saved UEFI Secure Boot screendump ({ppm_len} bytes) -> {copy_to}");
    }
}
