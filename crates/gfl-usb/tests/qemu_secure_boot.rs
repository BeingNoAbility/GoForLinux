//! Real-firmware UEFI Secure Boot end-to-end verification tests.
//!
//! Packs the host's Microsoft-signed Ubuntu `shimx64.efi` + Canonical-signed
//! `gcdx64.efi.signed` into a synthetic ISO, builds BOTH:
//! - [`UsbLayout::SingleFat32`] (`GOFORLINUX` single FAT32 ESP+Data partition)
//! - [`UsbLayout::DualEspIso9660`] (`GFLBOOT` 96 MiB FAT32 ESP + pure-Rust ISO 9660 Level 3
//!   + Rock Ridge `GOFORLINUX` data partition)
//!
//! Boots each image under QEMU (`-enable-kvm` when `/dev/kvm` is writable, TCG fallback in CI)
//! with `OVMF_CODE_4M.ms.fd` (real Microsoft Secure Boot keys enforced), injects COM1 serial
//! output + root-partition probe into the FAT32 boot `grub.cfg` without touching signed EFI
//! binaries or Partition 2, and asserts on the live serial log that:
//! 1. Microsoft Secure Boot accepted our GPT + FAT32 + signed `shim` + signed `grub` with ZERO
//!    policy violations.
//! 2. GRUB resolved `--label GOFORLINUX` (including our pure-Rust ISO 9660 Rock Ridge Partition 2
//!    in `DualEspIso9660`!) and verified `/gfl/payload/00-plan-meta.json` exists on `$root`.
//! 3. GRUB parsed our rendered `grub.cfg` cleanly and displayed GoForLinux's boot menu entries.
//!
//! Run manually or in CI with:
//! `cargo test -p gfl-usb --test qemu_secure_boot -- --ignored --nocapture`

use std::fs::OpenOptions;
use std::io::{Cursor, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gfl_schema::{RemoteCatalog, UserIntent};
use gfl_usb::{
    UsbLayout, UsbWriteOptions, analyze, gpt, image_size_for_layout, target::PartitionSlice,
    write_usb_device_with_options,
};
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

/// Strip ANSI/VT100 escape sequences from QEMU GRUB serial output so assertions are deterministic.
fn strip_ansi(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            if matches!(chars.peek(), Some('[')) {
                chars.next();
                for nc in chars.by_ref() {
                    if nc.is_ascii_alphabetic() || nc == '~' {
                        break;
                    }
                }
            }
            continue;
        }
        if c == '\r' {
            continue;
        }
        out.push(c);
    }
    out
}

/// Inject GRUB COM1 serial directives + `$root` payload probe into every `grub.cfg` inside
/// Partition 1 (FAT32) of `usb_img` so real-firmware boot output is captured over `-serial`.
fn inject_serial_probe_into_boot_grub(usb_img: &Path) {
    let mut img = OpenOptions::new()
        .read(true)
        .write(true)
        .open(usb_img)
        .expect("open virtual usb image");
    let img_len = img.metadata().expect("stat usb image").len();
    let parts = gpt::verify_gpt(&mut img, img_len).expect("verify GPT partitions");
    let p1 = parts.first().expect("GPT partition 1 missing");
    let p1_off = p1.first_lba * gpt::LBA;
    let p1_len = (p1.last_lba - p1.first_lba + 1) * gpt::LBA;

    let slice = PartitionSlice::new(&mut img, p1_off, p1_len);
    let fs = fatfs::FileSystem::new(slice, fatfs::FsOptions::new()).expect("mount FAT32 P1");
    let root = fs.root_dir();

    let preamble = "\
serial --unit=0 --speed=115200
terminal_input console serial
terminal_output console serial
";
    let root_probe = "\n\
if [ -f /gfl/payload/00-plan-meta.json ]; then
  echo \"GFL_QEMU_ROOT_OK=${root}\"
else
  echo \"GFL_QEMU_ROOT_MISSING=${root}\"
fi
";

    for cfg_path in ["boot/grub/grub.cfg", "EFI/BOOT/grub.cfg"] {
        let Ok(mut f) = root.open_file(cfg_path) else {
            continue;
        };
        let mut content = String::new();
        f.read_to_string(&mut content).expect("read grub.cfg");

        let mut patched = String::with_capacity(content.len() + 256);
        patched.push_str(preamble);
        if let Some(idx) = content.find("set default=0") {
            patched.push_str(&content[..idx]);
            patched.push_str(root_probe);
            patched.push_str(&content[idx..]);
        } else {
            patched.push_str(&content);
            patched.push_str(root_probe);
        }

        f.seek(SeekFrom::Start(0)).expect("seek grub.cfg");
        f.truncate().expect("truncate grub.cfg");
        f.write_all(patched.as_bytes()).expect("write grub.cfg");
        f.flush().expect("flush grub.cfg");
    }
    drop(root);
    fs.unmount().expect("unmount FAT32 P1");
}

fn run_secure_boot_case(layout: UsbLayout) {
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
    let usb_img = tmp.path().join(format!("goforlinux-{layout:?}.img"));
    let ovmf_vars = tmp.path().join("OVMF_VARS.fd");
    let serial_log = tmp.path().join("serial.log");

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

    // 2. Generate GoForLinux payload and build our pure-Rust UEFI disk image in requested layout.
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

    let (analysis, _) = analyze(&iso_path).expect("analyze synthetic ISO");
    let overlay_bytes: u64 = payload
        .overlay_files
        .iter()
        .map(|f| f.contents.len() as u64)
        .sum::<u64>()
        .saturating_add(64 * 1024);
    let img_size = image_size_for_layout(&analysis, overlay_bytes, layout);
    let img_file = OpenOptions::new()
        .create(true)
        .truncate(true)
        .read(true)
        .write(true)
        .open(&usb_img)
        .expect("create virtual usb image");
    img_file
        .set_len(img_size)
        .expect("preallocate virtual usb image");

    let write_opts = UsbWriteOptions {
        force_layout: Some(layout),
        ..Default::default()
    };
    let report = write_usb_device_with_options(
        img_file,
        img_size,
        512,
        &iso_path,
        &payload,
        write_opts,
        &mut |_| {},
    )
    .expect("write_usb_device_with_options");
    assert_eq!(report.layout, layout);

    inject_serial_probe_into_boot_grub(&usb_img);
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
        &format!("file:{}", serial_log.display()),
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

    let max_wait = if kvm_writable {
        Duration::from_secs(20)
    } else {
        Duration::from_secs(45)
    };
    let start = Instant::now();
    let mut clean_serial = String::new();
    while start.elapsed() < max_wait {
        if let Ok(raw) = std::fs::read_to_string(&serial_log) {
            clean_serial = strip_ansi(&raw);
            if clean_serial.contains("GFL_QEMU_ROOT_OK=") && clean_serial.contains("GoForLinux") {
                // Give GRUB 400ms to finish painting menu entries.
                std::thread::sleep(Duration::from_millis(400));
                if let Ok(raw2) = std::fs::read_to_string(&serial_log) {
                    clean_serial = strip_ansi(&raw2);
                }
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(250));
    }

    if let Some(stdin) = child.stdin.as_mut() {
        let _ = writeln!(stdin, "quit");
        let _ = stdin.flush();
    }
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "QEMU exited with {}: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );

    println!(
        "=== QEMU Secure Boot [{layout:?}] serial output ({:.2}s, kvm={kvm_writable}) ===\n{clean_serial}\n=== END ===",
        start.elapsed().as_secs_f32()
    );

    // Hard assertions: ZERO Secure Boot policy failure, real $root payload found, real GRUB menu rendered!
    for forbidden in [
        "Security Violation",
        "Access Denied",
        "BdsDxe: failed to load",
        "GFL_QEMU_ROOT_MISSING",
    ] {
        assert!(
            !clean_serial.contains(forbidden),
            "QEMU Secure Boot [{layout:?}] failed with `{forbidden}` in serial output:\n{clean_serial}"
        );
    }
    // Fail on any missing config/payload file errors while ignoring optional `.mod` dynamic
    // module warnings (e.g. GRUB 2.14 probing `/boot/grub/x86_64-efi/all_video.mod` on a
    // synthetic minimal ISO that does not bundle external GRUB module directories).
    for line in clean_serial.lines() {
        if line.contains("error: file") && !line.contains(".mod' not found") {
            panic!(
                "QEMU Secure Boot [{layout:?}] reported unexpected file error `{line}`:\n{clean_serial}"
            );
        }
    }

    let expected_gpt_part = match layout {
        UsbLayout::SingleFat32 => "gpt1",
        UsbLayout::DualEspIso9660 => "gpt2",
    };
    assert!(
        clean_serial.contains("GFL_QEMU_ROOT_OK=") && clean_serial.contains(expected_gpt_part),
        "expected GRUB to resolve GOFORLINUX on `{expected_gpt_part}` and find /gfl/payload/00-plan-meta.json, got:\n{clean_serial}"
    );
    assert!(
        clean_serial.contains("GoForLinux"),
        "expected GoForLinux GRUB boot menu entries in COM1 serial output, got:\n{clean_serial}"
    );
    assert!(
        clean_serial.contains("Safe Preconfigured Install") || clean_serial.contains("Ubuntu"),
        "expected Ubuntu Safe Preconfigured Install menu item in COM1 serial output, got:\n{clean_serial}"
    );
}

#[test]
#[ignore = "requires qemu-system-x86_64, OVMF_CODE_4M.ms.fd, and Ubuntu signed shim/grub"]
fn uefi_secure_boot_single_fat32_renders_goforlinux_menu() {
    run_secure_boot_case(UsbLayout::SingleFat32);
}

#[test]
#[ignore = "requires qemu-system-x86_64, OVMF_CODE_4M.ms.fd, and Ubuntu signed shim/grub"]
fn uefi_secure_boot_dual_esp_iso9660_renders_goforlinux_menu() {
    run_secure_boot_case(UsbLayout::DualEspIso9660);
}
