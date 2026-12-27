//! Wave 3 real-artifact verification suite:
//! - Deterministic cross-platform SquashFS v4.0 + exFAT `GFL_VAULT` cryptographic round-trip
//!   (runs in standard `cargo test`).
//! - Real Linux kernel `fsck.exfat` + `mount -t exfat -o ro,loop` + nested `mount -t squashfs`
//!   proof (`#[ignore]`, run on Linux host / `GFL-Ubuntu-Dev`).
//! - Real Ubuntu 26.04 LTS ISO `casper/minimal.manifest.full` reader + sealed-secrets GPT3
//!   virtual USB builder (`#[ignore]`, driven by `GFL_REAL_UBUNTU_ISO`).

use std::fs::{self, File, OpenOptions};
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

use gfl_download::{pack_directory_to_squashfs, read_iso_baseline_manifest};
use gfl_schema::{RemoteCatalog, UserIntent};
use gfl_usb::exfat::verify_exfat_root_file_sha256;
use gfl_usb::{
    EfiBootBinaries, ExfatRootFile, UsbLayout, UsbWriteOptions, build_virtual_usb_with_options,
    format_exfat_with_files, verify_usb_image,
};

fn build_sample_apt_dir(root: &Path) -> Vec<u8> {
    fs::create_dir_all(root.join("pool")).unwrap();
    fs::write(
        root.join("Packages"),
        b"Package: flatpak\nVersion: 1.16.0-1\nArchitecture: amd64\nFilename: pool/demo.deb\n\n",
    )
    .unwrap();
    fs::write(
        root.join("Release"),
        b"Origin: GoForLinux-Local\nLabel: GFL-Vault\nSuite: resolute\nComponents: main\nArchitectures: amd64\n",
    )
    .unwrap();
    // 256 KiB pseudo-random payload exercising multi-block uncompressed SquashFS storage.
    let mut deb = vec![0u8; 256 * 1024];
    let mut x = 0x9E37_79B9_7F4A_7C15u64;
    for chunk in deb.as_chunks_mut::<8>().0 {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        chunk.copy_from_slice(&x.to_le_bytes());
    }
    fs::write(root.join("pool/demo.deb"), &deb).unwrap();
    deb
}

fn sha256_file_hex(path: &Path) -> String {
    let mut f = File::open(path).unwrap();
    let mut buf = Vec::new();
    f.read_to_end(&mut buf).unwrap();
    // Use gfl_usb's streaming helper so we don't need an extra direct sha2 dep in gfl-engine.
    let len = buf.len() as u64;
    gfl_usb::sha256_reader_with_progress(&mut Cursor::new(buf), len, "hash", &mut |_| {}).unwrap()
}

#[test]
fn pack_squashfs_and_stage_onto_exfat_vault_verifies_roundtrip() {
    let tmp = tempfile::tempdir().unwrap();
    let src_dir = tmp.path().join("apt-src");
    build_sample_apt_dir(&src_dir);

    let sqfs_path = tmp.path().join("apt-local.sqfs");
    let sqfs_size = pack_directory_to_squashfs(&src_dir, &sqfs_path).unwrap();
    assert!(sqfs_size >= 256 * 1024, "sqfs too small: {sqfs_size}");

    // Confirm standard SquashFS 4.0 magic (`hsqs`) and GZIP compressor ID (`1`) with uncompressed data blocks.
    let sqfs_bytes = fs::read(&sqfs_path).unwrap();
    assert_eq!(&sqfs_bytes[0..4], b"hsqs");
    let comp_id = u16::from_le_bytes([sqfs_bytes[20], sqfs_bytes[21]]);
    assert_eq!(comp_id, 1, "expected Linux-kernel GZIP compressor ID=1");

    let manifest_bytes = br#"{"schema_version":2,"vault":"apt-local.sqfs"}"#.to_vec();
    let manifest_path = tmp.path().join("gfl-cache-manifest.json");
    fs::write(&manifest_path, &manifest_bytes).unwrap();

    let expected_sqfs_sha = sha256_file_hex(&sqfs_path);
    let expected_manifest_sha = sha256_file_hex(&manifest_path);

    let vault_img = tmp.path().join("gfl-vault-exfat.img");
    let vault_bytes = 64 * 1024 * 1024u64;
    let mut f = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(&vault_img)
        .unwrap();
    f.set_len(vault_bytes).unwrap();

    let mut r1 = File::open(&manifest_path).unwrap();
    let mut r2 = File::open(&sqfs_path).unwrap();
    let mut files = [
        ExfatRootFile {
            name: "gfl-cache-manifest.json",
            size: manifest_bytes.len() as u64,
            reader: &mut r1,
        },
        ExfatRootFile {
            name: "apt-local.sqfs",
            size: sqfs_size,
            reader: &mut r2,
        },
    ];
    format_exfat_with_files(&mut f, 0, vault_bytes, "GFL_VAULT", "wave3", &mut files).unwrap();
    drop(r1);
    drop(r2);

    let got_manifest_sha =
        verify_exfat_root_file_sha256(&mut f, 0, vault_bytes, "gfl-cache-manifest.json").unwrap();
    let got_sqfs_sha =
        verify_exfat_root_file_sha256(&mut f, 0, vault_bytes, "apt-local.sqfs").unwrap();
    assert_eq!(got_manifest_sha, expected_manifest_sha);
    assert_eq!(got_sqfs_sha, expected_sqfs_sha);
    f.sync_all().unwrap();
    drop(f);

    #[cfg(target_os = "linux")]
    {
        for fsck_bin in ["fsck.exfat", "/usr/sbin/fsck.exfat", "/sbin/fsck.exfat"] {
            if let Ok(out) = std::process::Command::new(fsck_bin)
                .args(["-n"])
                .arg(&vault_img)
                .output()
            {
                assert!(
                    out.status.success(),
                    "{fsck_bin} -n failed on pure-Rust exFAT with files:\n{}\n{}",
                    String::from_utf8_lossy(&out.stdout),
                    String::from_utf8_lossy(&out.stderr)
                );
                println!(
                    "fsck.exfat -n PASSED:\n{}",
                    String::from_utf8_lossy(&out.stdout)
                );
                break;
            }
        }
        if let Ok(out) = std::process::Command::new("unsquashfs")
            .args(["-ll"])
            .arg(&sqfs_path)
            .output()
        {
            assert!(
                out.status.success(),
                "unsquashfs -ll failed:\n{}\n{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
        }
    }

    #[cfg(windows)]
    {
        let seven_zip = Path::new(r"C:\Program Files\7-Zip\7z.exe");
        if seven_zip.is_file() {
            for (label, target) in [("SquashFS 4.0", &sqfs_path), ("exFAT", &vault_img)] {
                let out = std::process::Command::new(seven_zip)
                    .args(["t"])
                    .arg(target)
                    .output()
                    .expect("run 7z t");
                assert!(
                    out.status.success(),
                    "7-Zip independent parser failed on {label}:\n{}\n{}",
                    String::from_utf8_lossy(&out.stdout),
                    String::from_utf8_lossy(&out.stderr)
                );
                println!("7-Zip independent {label} verification PASSED!");
            }
        }
    }
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires Linux host with sudo mount -t exfat / squashfs and fsck.exfat"]
fn linux_kernel_mounts_generated_exfat_and_nested_squashfs() {
    use std::process::Command;

    struct MountGuard(PathBuf);
    impl Drop for MountGuard {
        fn drop(&mut self) {
            let _ = Command::new("sudo")
                .args(["umount", "-l"])
                .arg(&self.0)
                .status();
        }
    }

    let tmp = tempfile::tempdir().unwrap();
    let src_dir = tmp.path().join("apt-src");
    let expected_deb = build_sample_apt_dir(&src_dir);

    let sqfs_path = tmp.path().join("apt-local.sqfs");
    let sqfs_size = pack_directory_to_squashfs(&src_dir, &sqfs_path).unwrap();
    let manifest_bytes = br#"{"schema_version":2,"vault":"apt-local.sqfs"}"#.to_vec();
    let manifest_path = tmp.path().join("gfl-cache-manifest.json");
    fs::write(&manifest_path, &manifest_bytes).unwrap();

    let vault_img = tmp.path().join("gfl-vault-exfat.img");
    let vault_bytes = 64 * 1024 * 1024u64;
    let mut f = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(&vault_img)
        .unwrap();
    f.set_len(vault_bytes).unwrap();

    let mut r1 = File::open(&manifest_path).unwrap();
    let mut r2 = File::open(&sqfs_path).unwrap();
    let mut files = [
        ExfatRootFile {
            name: "gfl-cache-manifest.json",
            size: manifest_bytes.len() as u64,
            reader: &mut r1,
        },
        ExfatRootFile {
            name: "apt-local.sqfs",
            size: sqfs_size,
            reader: &mut r2,
        },
    ];
    format_exfat_with_files(
        &mut f,
        0,
        vault_bytes,
        "GFL_VAULT",
        "linux-kernel",
        &mut files,
    )
    .unwrap();
    f.sync_all().unwrap();
    drop(f);

    let fsck = Command::new("fsck.exfat")
        .args(["-n"])
        .arg(&vault_img)
        .output()
        .expect("run fsck.exfat");
    assert!(
        fsck.status.success(),
        "fsck.exfat failed: {}\n{}",
        String::from_utf8_lossy(&fsck.stdout),
        String::from_utf8_lossy(&fsck.stderr)
    );

    let mnt_vault = tmp.path().join("mnt-vault");
    let mnt_sqfs = tmp.path().join("mnt-sqfs");
    fs::create_dir_all(&mnt_vault).unwrap();
    fs::create_dir_all(&mnt_sqfs).unwrap();

    let st1 = Command::new("sudo")
        .args(["mount", "-t", "exfat", "-o", "ro,loop"])
        .arg(&vault_img)
        .arg(&mnt_vault)
        .status()
        .expect("mount exfat");
    assert!(st1.success(), "Linux kernel mount -t exfat failed!");
    let _g1 = MountGuard(mnt_vault.clone());

    assert_eq!(
        fs::read(mnt_vault.join("gfl-cache-manifest.json")).unwrap(),
        manifest_bytes
    );

    let st2 = Command::new("sudo")
        .args(["mount", "-t", "squashfs", "-o", "ro,loop"])
        .arg(mnt_vault.join("apt-local.sqfs"))
        .arg(&mnt_sqfs)
        .status()
        .expect("mount squashfs");
    assert!(st2.success(), "Linux kernel mount -t squashfs failed!");
    let _g2 = MountGuard(mnt_sqfs.clone());

    assert_eq!(
        fs::read(mnt_sqfs.join("Packages")).unwrap(),
        fs::read(src_dir.join("Packages")).unwrap()
    );
    assert_eq!(
        fs::read(mnt_sqfs.join("Release")).unwrap(),
        fs::read(src_dir.join("Release")).unwrap()
    );
    assert_eq!(
        fs::read(mnt_sqfs.join("pool/demo.deb")).unwrap(),
        expected_deb
    );
    println!(
        "LINUX KERNEL PROOF OK: fsck.exfat + mount -t exfat + nested mount -t squashfs verified 100%!"
    );
}

#[test]
#[ignore = "requires GFL_REAL_UBUNTU_ISO pointing to real Ubuntu 26.04 LTS ISO"]
fn real_ubuntu_iso_manifest_and_gpt3_sealed_image() {
    let iso_path =
        PathBuf::from(std::env::var("GFL_REAL_UBUNTU_ISO").expect("set GFL_REAL_UBUNTU_ISO"));
    let baseline = read_iso_baseline_manifest(&iso_path).expect("read ISO baseline manifest");
    println!(
        "Real Ubuntu 26.04 ISO baseline manifest parsed: {} packages (apt={:?}, systemd={:?})",
        baseline.len(),
        baseline.get("apt"),
        baseline.get("systemd")
    );
    assert!(
        baseline.len() > 500,
        "unexpectedly small ISO manifest: {}",
        baseline.len()
    );
    assert!(baseline.contains_key("apt"));
    assert!(baseline.contains_key("systemd"));

    let Ok(out_raw) = std::env::var("GFL_OUT_GPT3_RAW") else {
        return;
    };
    let efi_dir = PathBuf::from(std::env::var("GFL_EFI_DIR").expect("set GFL_EFI_DIR"));
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let cat: RemoteCatalog = serde_json::from_str(
        &fs::read_to_string(repo_root.join("catalog/catalog.v1.json")).unwrap(),
    )
    .unwrap();
    let intent: UserIntent = serde_json::from_str(
        &fs::read_to_string(repo_root.join("tests/fixtures/ubuntu-global.json")).unwrap(),
    )
    .unwrap();
    let payload = gfl_adapter::generate_payload_with_passphrase(
        &intent,
        &cat,
        Some("Wave3-Sealed-Pass-2026!"),
    )
    .unwrap();

    // Stage a real SquashFS vault in a temp directory so P3 uses the exFAT + flat .sqfs path.
    let tmp = tempfile::tempdir().unwrap();
    let apt_src = tmp.path().join("apt-src");
    build_sample_apt_dir(&apt_src);
    let cache_dir = tmp.path().join("vault-stage");
    fs::create_dir_all(&cache_dir).unwrap();
    pack_directory_to_squashfs(&apt_src, &cache_dir.join("apt-local.sqfs")).unwrap();
    fs::write(
        cache_dir.join("gfl-cache-manifest.json"),
        b"{\"schema_version\":2,\"vault\":\"apt-local.sqfs\"}\n",
    )
    .unwrap();

    let efi = EfiBootBinaries {
        shim_x64: fs::read(efi_dir.join("shimx64.efi.dualsigned")).unwrap(),
        mm_x64: fs::read(efi_dir.join("mmx64.efi")).unwrap(),
        grub_x64: fs::read(efi_dir.join("grubx64.efi.signed")).unwrap(),
    };
    let out_path = PathBuf::from(&out_raw);
    let opts = UsbWriteOptions {
        efi_binaries: Some(efi),
        offline_cache_dir: Some(cache_dir),
        cancel: None,
        ..Default::default()
    };
    let rep =
        build_virtual_usb_with_options(&iso_path, &payload, &out_path, &opts, &mut |_| {}).unwrap();
    assert_eq!(rep.layout, UsbLayout::Gpt3Partition);
    let img_len = fs::metadata(&out_path).unwrap().len();
    let mut f = File::open(&out_path).unwrap();
    let vrep = verify_usb_image(&mut f, img_len, &mut |_| {}).unwrap();
    assert!(vrep.gpt_valid);
    assert!(vrep.has_offline_cache);
    println!(
        "Wave-2 GPT3 sealed-secrets virtual USB verified: {} bytes, iso_sha256={}, verified_files={}",
        img_len, vrep.iso_sha256, vrep.verified_files_count
    );
}

#[test]
#[ignore = "requires GFL_REAL_UBUNTU_ISO + GFL_L2G_TARGET_PATH (mounted 64 GiB dynamic VHDX raw disk) + GFL_L2G_TARGET_BYTES"]
fn real_l2g_gpt4_device_write_and_verify() {
    use std::collections::BTreeMap;

    use gfl_adapter::{PayloadGenOptions, generate_payload_with_options};
    use gfl_engine::build_http_client_for_proxy;
    use gfl_engine::download::{EfiAcquireRequest, acquire_paired_ubuntu_efi_binaries};
    use gfl_schema::{
        AccentColor, ColorScheme, DesktopLayout, ExperienceConfig, IdentityConfig, L2gGptIds,
        LocalizationConfig, NetworkConfig, OutputConfig, OutputMode, RegionProfile, SCHEMA_VERSION,
        SafetyMode, TargetConfig, WifiConfig, WifiSecurity, hash_password_yescrypt,
    };
    use gfl_usb::{verify_usb_image_aligned, write_usb_device};

    let iso_path =
        PathBuf::from(std::env::var("GFL_REAL_UBUNTU_ISO").expect("set GFL_REAL_UBUNTU_ISO"));
    let target_path =
        PathBuf::from(std::env::var("GFL_L2G_TARGET_PATH").expect("set GFL_L2G_TARGET_PATH"));
    let target_bytes: u64 = std::env::var("GFL_L2G_TARGET_BYTES")
        .expect("set GFL_L2G_TARGET_BYTES")
        .parse()
        .expect("valid byte count");
    let ssh_pubkey = std::env::var("GFL_L2G_SSH_PUBKEY_PATH")
        .ok()
        .and_then(|p| fs::read_to_string(p).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let cat: RemoteCatalog = serde_json::from_str(
        &fs::read_to_string(repo_root.join("catalog/catalog.v1.json")).unwrap(),
    )
    .unwrap();

    let mut intent = UserIntent {
        schema_version: SCHEMA_VERSION,
        target: TargetConfig {
            distro_id: "ubuntu-26.04-lts-desktop".into(),
            safety_mode: SafetyMode::InteractiveStorage,
            include_live_entry: true,
            target_disk_serial: None,
        },
        identity: IdentityConfig {
            display_name: "GFL L2G Tester".into(),
            username: "gfluser".into(),
            password_sha512: hash_password_yescrypt("GflL2gE2ePass!26").unwrap(),
            hostname: "gfl-l2g-e2e".into(),
            auto_login: false,
            ssh_authorized_keys: ssh_pubkey.into_iter().collect(),
            enable_ssh_server: true,
            git_name: Some("GFL E2E".into()),
            git_email: Some("e2e@goforlinux.test".into()),
        },
        localization: LocalizationConfig {
            locale: "zh_CN.UTF-8".into(),
            timezone: "Asia/Shanghai".into(),
            keyboard_layout: "us".into(),
            keyboard_variant: None,
            region_profile: RegionProfile::Cn,
        },
        network: NetworkConfig {
            wifi: Some(WifiConfig {
                ssid: "GflTestWiFi".into(),
                psk: Some("GflTestWifiSecret99".into()),
                security: Some(WifiSecurity::WpaPsk),
                hidden: false,
                inherited_from_windows: false,
            }),
            proxy: Default::default(),
        },
        mirrors: Default::default(),
        experience: ExperienceConfig {
            color_scheme: ColorScheme::Dark,
            accent_color: AccentColor::Teal,
            desktop_layout: DesktopLayout::Windows,
            zero_snap_experience: true,
            togo_nvidia_open: false,
            ..Default::default()
        },
        software: Default::default(),
        output: OutputConfig {
            mode: OutputMode::LinuxToGo,
            togo_shared_exfat_gib: 8,
            ..Default::default()
        },
    };
    intent.mirrors.use_mirrors = true;
    intent.validate().expect("valid L2G intent");

    let spec = cat.distro(&intent.target.distro_id).unwrap();
    let client = build_http_client_for_proxy(&intent.network.proxy).unwrap();
    let efi_cache = gfl_engine::default_cache_root().join("isos");
    let rt = tokio::runtime::Runtime::new().unwrap();
    let paired_efi = rt
        .block_on(acquire_paired_ubuntu_efi_binaries(
            &client,
            &EfiAcquireRequest {
                cat: &cat,
                spec,
                cache_dir: Some(&efi_cache),
                region: intent.localization.region_profile,
                timezone: &intent.localization.timezone,
                preferred_pkg_mirrors: &intent.mirrors.pkg,
                use_mirrors: intent.mirrors.use_mirrors,
            },
        ))
        .expect("acquire paired Canonical Ubuntu 26.04 EFI binaries");

    let payload = generate_payload_with_options(
        &intent,
        &cat,
        &PayloadGenOptions {
            secrets_passphrase: Some("GflL2gE2ePass!26"),
            vault_sha256: BTreeMap::new(),
            l2g_seed_override: Some("gfl-phase-a-hyperv-e2e-seed"),
        },
    )
    .expect("generate L2G Stage-0 payload");
    let l2g = payload.l2g.as_ref().expect("l2g spec");
    let ids = L2gGptIds::from_seed(&l2g.gpt_seed);

    let mut dev = OpenOptions::new()
        .read(true)
        .write(true)
        .open(&target_path)
        .expect("open target raw disk/image");

    let opts = UsbWriteOptions {
        efi_binaries: Some(paired_efi),
        offline_cache_dir: None,
        cancel: None,
        ..Default::default()
    };
    let rep = write_usb_device(
        &iso_path,
        &payload,
        &mut dev,
        target_bytes,
        4096,
        &opts,
        &mut |_| {},
    )
    .expect("write GPT-4 L2G disk");
    assert_eq!(rep.layout, UsbLayout::Gpt4LinuxToGo);

    let vrep =
        verify_usb_image_aligned(&mut dev, target_bytes, 4096, &mut |_| {}).expect("verify GPT-4");
    assert_eq!(vrep.layout, UsbLayout::Gpt4LinuxToGo);
    assert!(vrep.gpt_valid);

    println!(
        "RUST_L2G_FLASHED layout={:?} disk_guid={} p1={} p2={} p3={} p4={} root_uuid={} iso_sha256={} verified_files={}",
        vrep.layout,
        ids.disk_guid,
        ids.p1_partuuid,
        ids.p2_partuuid,
        ids.p3_partuuid,
        ids.p4_partuuid,
        ids.root_fs_uuid,
        vrep.iso_sha256,
        vrep.verified_files_count
    );
}
