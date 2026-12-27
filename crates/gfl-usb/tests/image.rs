//! Integration tests for GPT 3-Partition USB image creation, cryptographic post-flash
//! verification, Raw ISO Pass-Through, VM Seed ISO export, and FAT32/exFAT USB restore.

use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use gfl_schema::{BootEntry, BootEntryKind, BootMenu, GeneratedPayload, OverlayFile};
use gfl_usb::{
    EfiBootBinaries, MAX_RESTORE_FAT32_BYTES, UsbError, UsbLayout, UsbWriteOptions,
    build_virtual_usb_with_options, export_vm_seed_iso, gpt, restore_usb_device,
    verify_raw_iso_device, verify_usb_image, verify_usb_image_aligned, write_raw_iso_passthrough,
    write_usb_device,
};
use hadris_iso::read::PathSeparator;
use hadris_iso::write::options::{CreationFeatures, IsoFormatOptions};
use hadris_iso::write::{File as IsoFile, InputFiles, IsoImageWriter};
use sha2::{Digest, Sha256};

fn build_synthetic_ubuntu_iso(out: &Path) -> String {
    let files = vec![
        IsoFile::Directory {
            name: Arc::new("EFI".into()),
            children: vec![IsoFile::Directory {
                name: Arc::new("BOOT".into()),
                children: vec![
                    IsoFile::File {
                        name: Arc::new("BOOTX64.EFI".into()),
                        contents: b"MZ_FAKE_ISO_SHIM".to_vec(),
                    },
                    IsoFile::File {
                        name: Arc::new("grubx64.efi".into()),
                        contents: b"MZ_FAKE_ISO_GRUB".to_vec(),
                    },
                ],
            }],
        },
        IsoFile::Directory {
            name: Arc::new("casper".into()),
            children: vec![
                IsoFile::File {
                    name: Arc::new("vmlinuz".into()),
                    contents: vec![0x55; 65536],
                },
                IsoFile::File {
                    name: Arc::new("initrd".into()),
                    contents: vec![0xAA; 65536],
                },
            ],
        },
        IsoFile::Directory {
            name: Arc::new(".disk".into()),
            children: vec![IsoFile::File {
                name: Arc::new("info".into()),
                contents: b"Ubuntu 26.04.1 LTS \"Resolute Raccoon\" - amd64".to_vec(),
            }],
        },
    ];
    let mut f = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(out)
        .unwrap();
    IsoImageWriter::create(
        &mut f,
        InputFiles {
            path_separator: PathSeparator::ForwardSlash,
            files,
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
    f.flush().unwrap();
    let bytes = std::fs::read(out).unwrap();
    hex::encode(Sha256::digest(&bytes))
}

fn sample_payload() -> GeneratedPayload {
    GeneratedPayload {
        adapter_id: "ubuntu-subiquity-v1".into(),
        distro_id: "ubuntu-26.04-lts-desktop".into(),
        volume_label: "CIDATA".into(),
        overlay_files: vec![
            OverlayFile::text("user-data", "#cloud-config\nautoinstall:\n  version: 1\n"),
            OverlayFile::text("meta-data", "instance-id: gfl-test\n"),
            OverlayFile::text(
                "EFI/ubuntu/grub.cfg",
                "# synthetic test grub.cfg\nset timeout=5\n",
            ),
            OverlayFile::text("gfl/payload/manifest.json", "[]\n"),
            OverlayFile::binary("gfl/payload/00-gfl-agent", b"\x7fELF_TEST_AGENT".to_vec()),
        ],
        boot_menu: BootMenu {
            grub_cfg_paths: vec!["EFI/ubuntu/grub.cfg".into()],
            timeout_secs: 15,
            default_kernel: "/casper/vmlinuz".into(),
            default_initrd: "/casper/initrd".into(),
            default_base_args: vec![],
            default_post_args: vec!["quiet".into(), "splash".into()],
            uses_triple_dash: true,
            entries: vec![
                BootEntry::standard(
                    BootEntryKind::SafeInstall,
                    "GoForLinux: Safe Preconfigured Install",
                    vec!["autoinstall".into(), "gfl.mode=safe".into()],
                ),
                BootEntry::standard(BootEntryKind::TryLive, "Try Ubuntu Live Desktop", vec![]),
            ],
        },
        vm_seed_label: "CIDATA".into(),
        vm_seed_files: vec![
            OverlayFile::text("user-data", "#cloud-config\nautoinstall:\n  version: 1\n"),
            OverlayFile::text("meta-data", "instance-id: gfl-vm\n"),
        ],
        vm_seed_kernel_args: vec!["autoinstall".into(), "gfl.mode=safe".into()],
        l2g: None,
    }
}

#[test]
fn gpt3_virtual_usb_preserves_untouched_iso_verifies_cryptographically_and_catches_tampering() {
    let tmp = tempfile::tempdir().unwrap();
    let iso_path = tmp.path().join("ubuntu.iso");
    let iso_sha = build_synthetic_ubuntu_iso(&iso_path);
    let iso_len = std::fs::metadata(&iso_path).unwrap().len();
    let payload = sample_payload();
    let out_img = tmp.path().join("gfl-gpt3.img");

    let opts = UsbWriteOptions {
        efi_binaries: Some(EfiBootBinaries {
            shim_x64: b"MZ_PAIRED_APT_SHIM".to_vec(),
            mm_x64: b"MZ_PAIRED_APT_MM".to_vec(),
            grub_x64: b"MZ_PAIRED_APT_GRUB".to_vec(),
        }),
        offline_cache_dir: None,
        cancel: None,
        ..Default::default()
    };

    let rep =
        build_virtual_usb_with_options(&iso_path, &payload, &out_img, &opts, &mut |_| {}).unwrap();
    assert_eq!(rep.grub_cfgs_written, vec!["EFI/ubuntu/grub.cfg"]);

    // Reserved P1 paths (EFI/BOOT/*, *.efi, flash-manifest.json) must be refused fail-closed.
    for forbidden in [
        "EFI/BOOT/BOOTX64.EFI",
        "efi/boot/grubx64.efi",
        "EFI/ubuntu/custom.EFI",
        "GFL/FLASH-MANIFEST.JSON",
        "gfl/flash-manifest.json/nested",
    ] {
        let mut evil = sample_payload();
        evil.overlay_files
            .push(OverlayFile::binary(forbidden, b"EVIL".to_vec()));
        let evil_img = tmp.path().join("evil.img");
        assert!(
            build_virtual_usb_with_options(&iso_path, &evil, &evil_img, &opts, &mut |_| {})
                .is_err(),
            "overlay path `{forbidden}` must be rejected"
        );
    }
    assert_eq!(rep.layout, UsbLayout::Gpt3Partition);
    assert_eq!(rep.iso_size_bytes, iso_len);
    assert_eq!(rep.iso_sha256, iso_sha);
    assert_eq!(rep.grub_cfgs_written, vec!["EFI/ubuntu/grub.cfg"]);
    assert!(rep.vault_partition.is_some());

    // Verify GPT 3-partition types (P1=EF00, P2=LINUX_FILESYSTEM_DATA, P3=BASIC_DATA) + digests!
    let img_len = std::fs::metadata(&out_img).unwrap().len();
    let mut f = File::open(&out_img).unwrap();
    let parts = gpt::verify_gpt(&mut f, img_len).unwrap();
    assert_eq!(parts.len(), 3);
    assert_eq!(parts[0].type_guid, gpt::guid_bytes(gpt::EFI_SYSTEM));
    assert_eq!(
        parts[1].type_guid,
        gpt::guid_bytes(gpt::LINUX_FILESYSTEM_DATA)
    );
    assert_eq!(parts[2].type_guid, gpt::guid_bytes(gpt::BASIC_DATA));

    // Verify P2 bytes match the original untouched ISO 100% byte-for-byte!
    let mut p2_bytes = vec![0u8; iso_len as usize];
    f.seek(SeekFrom::Start(parts[1].byte_offset())).unwrap();
    f.read_exact(&mut p2_bytes).unwrap();
    assert_eq!(p2_bytes, std::fs::read(&iso_path).unwrap());

    // Run full cryptographic verifier (both 512B and 4096B aligned).
    let vrep = verify_usb_image(&mut f, img_len, &mut |_| {}).unwrap();
    assert!(vrep.gpt_valid);
    assert_eq!(vrep.layout, UsbLayout::Gpt3Partition);
    assert_eq!(vrep.iso_sha256, iso_sha);
    assert!(!vrep.has_offline_cache);

    let vrep4k = verify_usb_image_aligned(&mut f, img_len, 4096, &mut |_| {}).unwrap();
    assert_eq!(vrep4k, vrep);

    // Flip 1 byte inside P2 (raw ISO) -> verifier MUST fail closed!
    drop(f);
    {
        let mut wf = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&out_img)
            .unwrap();
        wf.seek(SeekFrom::Start(parts[1].byte_offset() + 32768))
            .unwrap();
        let mut b = [0u8; 1];
        wf.read_exact(&mut b).unwrap();
        b[0] ^= 0xFF;
        wf.seek(SeekFrom::Start(parts[1].byte_offset() + 32768))
            .unwrap();
        wf.write_all(&b).unwrap();
    }
    let mut rf = File::open(&out_img).unwrap();
    let err = verify_usb_image(&mut rf, img_len, &mut |_| {}).unwrap_err();
    assert!(err.to_string().contains("SHA-256 mismatch"), "{err}");
}

#[test]
fn gpt3_with_offline_cache_stages_and_verifies_p3_vault() {
    let tmp = tempfile::tempdir().unwrap();
    let iso_path = tmp.path().join("ubuntu.iso");
    build_synthetic_ubuntu_iso(&iso_path);
    let cache_dir = tmp.path().join("cache");
    std::fs::create_dir_all(cache_dir.join(".ostree/repo")).unwrap();
    std::fs::write(
        cache_dir.join("gfl-cache-manifest.json"),
        b"{\"schema_version\":2}\n",
    )
    .unwrap();
    std::fs::write(cache_dir.join(".ostree/repo/summary.idx"), b"IDX").unwrap();

    let out_img = tmp.path().join("gfl-with-cache.img");
    let opts = UsbWriteOptions {
        efi_binaries: None, // exercises fallback ISO EFI binary extraction
        offline_cache_dir: Some(cache_dir),
        cancel: None,
        ..Default::default()
    };
    let rep =
        build_virtual_usb_with_options(&iso_path, &sample_payload(), &out_img, &opts, &mut |_| {})
            .unwrap();
    assert!(rep.vault_partition.is_some());

    let img_len = std::fs::metadata(&out_img).unwrap().len();
    let mut f = File::open(&out_img).unwrap();
    let vrep = verify_usb_image(&mut f, img_len, &mut |_| {}).unwrap();
    assert!(vrep.has_offline_cache);
    assert!(vrep.verified_files_count >= 5);
}

#[test]
fn raw_iso_passthrough_streams_verifies_and_honors_cancellation() {
    let tmp = tempfile::tempdir().unwrap();
    let iso_path = tmp.path().join("raw.iso");
    let iso_sha = build_synthetic_ubuntu_iso(&iso_path);
    let iso_len = std::fs::metadata(&iso_path).unwrap().len();

    let target_img = tmp.path().join("usb.img");
    let dev_len = 8 * 1024 * 1024u64;
    let f = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(&target_img)
        .unwrap();
    f.set_len(dev_len).unwrap();

    let rep = write_raw_iso_passthrough(&iso_path, f, dev_len, 4096, None, &mut |_| {}).unwrap();
    assert_eq!(rep.layout, UsbLayout::RawIsoPassThrough);
    assert_eq!(rep.iso_sha256, iso_sha);

    let mut rf = File::open(&target_img).unwrap();
    let checked = verify_raw_iso_device(&mut rf, iso_len, &iso_sha, 4096, &mut |_| {}).unwrap();
    assert_eq!(checked, iso_sha);

    // Pre-cancelled flag aborts cleanly with UsbError::Cancelled.
    let cancel = Arc::new(AtomicBool::new(true));
    let f2 = OpenOptions::new()
        .read(true)
        .write(true)
        .open(&target_img)
        .unwrap();
    let err = write_raw_iso_passthrough(&iso_path, f2, dev_len, 512, Some(cancel), &mut |_| {})
        .unwrap_err();
    assert!(matches!(err, UsbError::Cancelled));
}

#[test]
fn vm_seed_iso_and_fat32_restore_work_cleanly() {
    let tmp = tempfile::tempdir().unwrap();
    let seed_iso = tmp.path().join("seed.iso");
    export_vm_seed_iso(&sample_payload(), &seed_iso).unwrap();
    assert!(seed_iso.is_file());
    assert!(tmp.path().join("seed.iso.README.txt").is_file());

    // Restore a 128 MiB image as clean FAT32.
    let usb_img = tmp.path().join("restore.img");
    let dev_len = 128 * 1024 * 1024u64;
    let f = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(&usb_img)
        .unwrap();
    f.set_len(dev_len).unwrap();
    assert!(dev_len <= MAX_RESTORE_FAT32_BYTES);
    let r = restore_usb_device(f, dev_len, 512, "MY_USB").unwrap();
    assert_eq!(r.filesystem, "fat32");
    assert_eq!(r.volume_label, "MY_USB");
}

#[test]
fn write_usb_device_rejects_too_small_disk_cleanly() {
    let tmp = tempfile::tempdir().unwrap();
    let iso_path = tmp.path().join("ubuntu.iso");
    build_synthetic_ubuntu_iso(&iso_path);

    let tiny_img = tmp.path().join("tiny.img");
    let f = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(&tiny_img)
        .unwrap();
    f.set_len(32 * 1024 * 1024).unwrap();
    let err = write_usb_device(
        &iso_path,
        &sample_payload(),
        f,
        32 * 1024 * 1024,
        512,
        &UsbWriteOptions::default(),
        &mut |_| {},
    )
    .unwrap_err();
    assert!(err.to_string().contains("too small"), "{err}");
}
