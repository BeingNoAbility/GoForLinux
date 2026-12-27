//! Real-firmware UEFI Secure Boot end-to-end verification test for our GPT 3-Partition raw ISO
//! layout (`P1 EF00 FAT32 CIDATA` + `P2 Raw ISO` + `P3 exFAT GFL_VAULT`).
//!
//! Run on Linux/CI with OVMF + `shim-signed` + `grub-efi-amd64-signed`:
//! `cargo test -p gfl-usb --test qemu_secure_boot -- --ignored --nocapture`

use std::fs::OpenOptions;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gfl_schema::{RemoteCatalog, UserIntent};
use gfl_usb::{
    EfiBootBinaries, UsbWriteOptions, build_virtual_usb_with_options, gpt, target::PartitionSlice,
};
use hadris_iso::read::PathSeparator;
use hadris_iso::write::options::{CreationFeatures, IsoFormatOptions};
use hadris_iso::write::{File as IsoFile, InputFiles, IsoImageWriter};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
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
        if c != '\r' {
            out.push(c);
        }
    }
    out
}

fn inject_serial_probe_into_p1_grub(usb_img: &Path) {
    let mut img = OpenOptions::new()
        .read(true)
        .write(true)
        .open(usb_img)
        .expect("open virtual usb image");
    let img_len = img.metadata().unwrap().len();
    let parts = gpt::verify_gpt(&mut img, img_len).expect("valid GPT");
    let p1 = &parts[0];
    let slice = PartitionSlice::new(img, p1.byte_offset(), p1.byte_len());
    let fs = fatfs::FileSystem::new(slice, fatfs::FsOptions::new()).expect("mount P1 FAT32");

    let efi_ubuntu = fs.root_dir().open_dir("EFI/ubuntu").expect("EFI/ubuntu");
    let mut f = efi_ubuntu
        .open_file("grub.cfg")
        .expect("EFI/ubuntu/grub.cfg");
    let mut orig = String::new();
    f.read_to_string(&mut orig).unwrap();
    drop(f);

    let probe = "\
serial --speed=115200 --unit=0 --word=8 --parity=no --stop=1
terminal_input --append serial
terminal_output --append serial
set pager=0
search --no-floppy --set=isoroot --file /.disk/info
echo \"=== GFL_SECURE_BOOT_GPT3_OK isoroot=$isoroot ===\"
if [ -f \"($isoroot)/casper/vmlinuz\" ]; then
    echo \"=== GFL_ISO_KERNEL_VISIBLE ===\"
fi
if [ -f \"/user-data\" ]; then
    echo \"=== GFL_CIDATA_SEED_VISIBLE ===\"
fi
";
    let patched = format!("{probe}\n{orig}");
    {
        let mut wf = efi_ubuntu.open_file("grub.cfg").unwrap();
        wf.seek(SeekFrom::Start(0)).unwrap();
        wf.write_all(patched.as_bytes()).unwrap();
        wf.truncate().unwrap();
        wf.flush().unwrap();
    }
    drop(efi_ubuntu);
    fs.unmount().expect("unmount P1 FAT32");
}

#[test]
#[ignore = "requires Linux QEMU + OVMF Secure Boot + signed shim/grub binaries"]
fn qemu_ovmf_secure_boot_boots_gpt3_raw_iso_layout() {
    let (ovmf_code, ovmf_vars_src) = if Path::new("/usr/share/OVMF/OVMF_CODE_4M.ms.fd").exists()
        && Path::new("/usr/share/OVMF/OVMF_VARS_4M.ms.fd").exists()
    {
        (
            Path::new("/usr/share/OVMF/OVMF_CODE_4M.ms.fd"),
            Path::new("/usr/share/OVMF/OVMF_VARS_4M.ms.fd"),
        )
    } else {
        (
            first_existing(
                "OVMF_CODE Secure Boot",
                &[
                    "/usr/share/OVMF/OVMF_CODE.ms.fd",
                    "/usr/share/OVMF/OVMF_CODE_4M.secboot.fd",
                ],
            ),
            first_existing(
                "OVMF_VARS Secure Boot",
                &[
                    "/usr/share/OVMF/OVMF_VARS.ms.fd",
                    "/usr/share/OVMF/OVMF_VARS_4M.fd",
                ],
            ),
        )
    };
    let shim = first_existing(
        "Microsoft-signed shim",
        &[
            "/usr/lib/shim/shimx64.efi.dualsigned",
            "/usr/lib/shim/shimx64.efi.signed.latest",
            "/usr/lib/shim/shimx64.efi.signed",
        ],
    );
    let mm = first_existing(
        "MokManager",
        &["/usr/lib/shim/mmx64.efi.signed", "/usr/lib/shim/mmx64.efi"],
    );
    let grub = first_existing(
        "Canonical-signed disk GRUB",
        &["/usr/lib/grub/x86_64-efi-signed/grubx64.efi.signed"],
    );

    let tmp = tempfile::tempdir().unwrap();
    let iso_path = tmp.path().join("ubuntu-synthetic.iso");
    let mut iso_f = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(&iso_path)
        .unwrap();
    IsoImageWriter::create(
        &mut iso_f,
        InputFiles {
            path_separator: PathSeparator::ForwardSlash,
            files: vec![
                IsoFile::Directory {
                    name: Arc::new(".disk".into()),
                    children: vec![IsoFile::File {
                        name: Arc::new("info".into()),
                        contents: b"Ubuntu 26.04.1 LTS".to_vec(),
                    }],
                },
                IsoFile::Directory {
                    name: Arc::new("casper".into()),
                    children: vec![
                        IsoFile::File {
                            name: Arc::new("vmlinuz".into()),
                            contents: vec![0x90; 4096],
                        },
                        IsoFile::File {
                            name: Arc::new("initrd".into()),
                            contents: vec![0x90; 4096],
                        },
                    ],
                },
            ],
        },
        IsoFormatOptions {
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
        },
    )
    .unwrap();
    iso_f.flush().unwrap();

    let cat: RemoteCatalog = serde_json::from_str(
        &std::fs::read_to_string(repo_root().join("catalog/catalog.v1.json")).unwrap(),
    )
    .unwrap();
    let intent: UserIntent = serde_json::from_str(
        &std::fs::read_to_string(repo_root().join("tests/fixtures/ubuntu-global.json")).unwrap(),
    )
    .unwrap();
    let mut payload = gfl_adapter::generate_payload_with_passphrase(
        &intent,
        &cat,
        Some("QemuSecureBootPass2026"),
    )
    .unwrap();
    payload.boot_menu.timeout_secs = 60;

    let usb_img = tmp.path().join("gfl-gpt3-sb.img");
    let opts = UsbWriteOptions {
        efi_binaries: Some(EfiBootBinaries {
            shim_x64: std::fs::read(shim).unwrap(),
            mm_x64: std::fs::read(mm).unwrap(),
            grub_x64: std::fs::read(grub).unwrap(),
        }),
        offline_cache_dir: None,
        cancel: None,
        ..Default::default()
    };
    build_virtual_usb_with_options(&iso_path, &payload, &usb_img, &opts, &mut |_| {}).unwrap();
    inject_serial_probe_into_p1_grub(&usb_img);

    let ovmf_vars = tmp.path().join("OVMF_VARS.fd");
    std::fs::copy(ovmf_vars_src, &ovmf_vars).unwrap();
    let serial_log = tmp.path().join("serial.log");

    // Check read+write access to `/dev/kvm` rather than mere existence (CI runners may expose
    // `/dev/kvm` without runner-user write permission).
    let kvm_writable = OpenOptions::new()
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
        "-no-reboot",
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
        Duration::from_secs(25)
    } else {
        Duration::from_secs(60)
    };
    let deadline = Instant::now() + max_wait;
    let mut clean = String::new();
    while Instant::now() < deadline {
        if let Ok(raw) = std::fs::read_to_string(&serial_log) {
            clean = strip_ansi(&raw);
            if clean.contains("GFL_CIDATA_SEED_VISIBLE") {
                std::thread::sleep(Duration::from_millis(300));
                if let Ok(raw2) = std::fs::read_to_string(&serial_log) {
                    clean = strip_ansi(&raw2);
                }
                break;
            }
        }
        if let Ok(Some(_)) = child.try_wait() {
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    if let Some(stdin) = child.stdin.as_mut() {
        let _ = writeln!(stdin, "quit");
        let _ = stdin.flush();
    }
    let output = child.wait_with_output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(
        clean.contains("GFL_SECURE_BOOT_GPT3_OK"),
        "missing GFL_SECURE_BOOT_GPT3_OK (kvm={kvm_writable}, status={:?}):\n--- serial ---\n{clean}\n--- qemu stderr ---\n{stderr}",
        output.status
    );
    assert!(
        clean.contains("GFL_ISO_KERNEL_VISIBLE"),
        "missing GFL_ISO_KERNEL_VISIBLE:\n--- serial ---\n{clean}\n--- qemu stderr ---\n{stderr}"
    );
    assert!(
        clean.contains("GFL_CIDATA_SEED_VISIBLE"),
        "missing GFL_CIDATA_SEED_VISIBLE:\n--- serial ---\n{clean}\n--- qemu stderr ---\n{stderr}"
    );
}
