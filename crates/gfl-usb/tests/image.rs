//! Image/volume writer tests with synthetic Ubuntu- and Fedora-shaped ISOs.

use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gfl_schema::{GeneratedPayload, RemoteCatalog, UserIntent};
use gfl_usb::iso::{FAT32_MAX_FILE, read_volume_label, walk_iso};
use gfl_usb::{
    DUAL_ESP_BYTES, DUAL_ESP_LABEL, IsoAnalysis, UsbLayout, UsbWriteOptions, analyze,
    build_virtual_usb, check_fat32_single_layout, check_layout, export_ventoy_bundle,
    export_vm_seed_iso, image_size_for, preflight_iso, read_file_from_image,
    read_file_from_iso_image, select_usb_layout, write_to_directory, write_usb_device,
    write_usb_device_with_options,
};
use hadris_iso::read::PathSeparator;
use hadris_iso::write::options::{CreationFeatures, IsoFormatOptions};
use hadris_iso::write::{File as IsoFile, InputFiles, IsoImageWriter};

const LONG_NAME: &str =
    "linux-modules-extra-6.17.0-1001-generic_6.17.0-1001.1_amd64_with_a_really_long_suffix.deb";
const EFI_BIN: &[u8] = b"MZ\x90\x00 pretend this is a Microsoft-signed shimx64.efi \x00\xff\xfe";

const UBUNTU_GRUB: &str = "set timeout=30\nloadfont unicode\nmenuentry \"Try or Install Ubuntu\" {\n\tset gfxpayload=keep\n\tlinux\t/casper/vmlinuz  --- quiet splash\n\tinitrd\t/casper/initrd\n}\n";
const FEDORA_GRUB: &str = "search --no-floppy --set=root -l 'Fedora-KDE-Live-45'\nmenuentry 'Start Fedora-KDE-Live 45' {\n\tlinux /images/pxeboot/vmlinuz root=live:CDLABEL=Fedora-KDE-Live-45 rd.live.image quiet rhgb\n\tinitrd /images/pxeboot/initrd.img\n}\n";
const FEDORA_KIWI_EFI_STUB: &str = "search --no-floppy --fs-uuid --set=root 2026-04-15-00-00-00-00\nset prefix=($root)/boot/grub2\nconfigfile ($prefix)/grub.cfg\n";
const FEDORA_KIWI_GRUB2: &str = "search --no-floppy --set=root -l 'Fedora-KDE-Live-45'\nmenuentry 'Start Fedora-KDE-Live 45' {\n\tlinux ($root)/boot/x86_64/loader/linux 'root=live:CDLABEL=Fedora-KDE-Live-45' rd.live.image quiet rhgb\n\tinitrd ($root)/boot/x86_64/loader/initrd\n}\n";

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn payload(fixture: &str) -> GeneratedPayload {
    let cat: RemoteCatalog = serde_json::from_str(
        &std::fs::read_to_string(root().join("catalog/catalog.v1.json")).unwrap(),
    )
    .unwrap();
    let i: UserIntent = serde_json::from_str(
        &std::fs::read_to_string(root().join("tests/fixtures").join(fixture)).unwrap(),
    )
    .unwrap();
    gfl_adapter::generate_payload(&i, &cat).unwrap()
}

fn file(name: &str, contents: &[u8]) -> IsoFile {
    IsoFile::File {
        name: Arc::new(name.to_string()),
        contents: contents.to_vec(),
    }
}

fn dir(name: &str, children: Vec<IsoFile>) -> IsoFile {
    IsoFile::Directory {
        name: Arc::new(name.to_string()),
        children,
    }
}

fn make_iso(path: &Path, label: &str, files: Vec<IsoFile>) {
    let input = InputFiles {
        path_separator: PathSeparator::ForwardSlash,
        files,
    };
    let opts = IsoFormatOptions {
        volume_name: label.to_string(),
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
    let mut buf = Cursor::new(vec![0u8; 8 * 1024 * 1024]);
    IsoImageWriter::create(&mut buf, input, opts).unwrap();
    std::fs::write(path, buf.into_inner()).unwrap();
}

fn ubuntu_iso(path: &Path) {
    make_iso(
        path,
        "Ubuntu 26.04.1 LTS amd64",
        vec![
            dir(
                "EFI",
                vec![dir(
                    "BOOT",
                    vec![
                        file("BOOTX64.EFI", EFI_BIN),
                        file("grubx64.efi", b"grub-signed"),
                    ],
                )],
            ),
            dir(
                "boot",
                vec![dir("grub", vec![file("grub.cfg", UBUNTU_GRUB.as_bytes())])],
            ),
            dir(
                "casper",
                vec![
                    file("vmlinuz", &[1u8; 70_000]),
                    file("initrd", &[2u8; 50_000]),
                ],
            ),
            dir(".disk", vec![file("info", b"Ubuntu 26.04.1 LTS")]),
            dir("pool", vec![dir("main", vec![file(LONG_NAME, b"deb")])]),
            dir(
                "many",
                (0..300)
                    .map(|i| {
                        file(
                            &format!("package-number-{i:03}-with-a-long-name.deb"),
                            format!("{i}").as_bytes(),
                        )
                    })
                    .collect(),
            ),
        ],
    );
}

fn fedora_iso(path: &Path) {
    make_iso(
        path,
        "Fedora-KDE-Live-45",
        vec![
            dir(
                "EFI",
                vec![dir(
                    "BOOT",
                    vec![
                        file("BOOTX64.EFI", EFI_BIN),
                        file("grubx64.efi", b"grub"),
                        file("grub.cfg", FEDORA_GRUB.as_bytes()),
                    ],
                )],
            ),
            dir(
                "images",
                vec![dir(
                    "pxeboot",
                    vec![file("vmlinuz", b"k"), file("initrd.img", b"i")],
                )],
            ),
            dir("LiveOS", vec![file("squashfs.img", &[9u8; 100_000])]),
        ],
    );
}

fn fedora_kiwi_iso(path: &Path) {
    make_iso(
        path,
        "Fedora-KDE-Live-45",
        vec![
            dir(
                "EFI",
                vec![dir(
                    "BOOT",
                    vec![
                        file("BOOTX64.EFI", EFI_BIN),
                        file("grubx64.efi", b"grub"),
                        file("grub.cfg", FEDORA_KIWI_EFI_STUB.as_bytes()),
                    ],
                )],
            ),
            dir(
                "boot",
                vec![
                    dir(
                        "grub2",
                        vec![file("grub.cfg", FEDORA_KIWI_GRUB2.as_bytes())],
                    ),
                    dir(
                        "x86_64",
                        vec![dir(
                            "loader",
                            vec![file("linux", b"kiwi-k"), file("initrd", b"kiwi-i")],
                        )],
                    ),
                ],
            ),
            dir("LiveOS", vec![file("squashfs.img", &[9u8; 100_000])]),
        ],
    );
}

fn partition_bounds(img: &Path) -> (u64, u64) {
    let disk = gpt::GptConfig::new()
        .writable(false)
        .open(img)
        .expect("valid GPT");
    let parts = disk.partitions();
    assert_eq!(parts.len(), 1);
    let p = parts.values().next().unwrap();
    assert_eq!(
        p.part_type_guid.guid.to_string().to_uppercase(),
        gfl_usb::gpt::BASIC_DATA
    );
    assert_eq!(p.first_lba, 2048, "1 MiB aligned");
    (p.first_lba * 512, (p.last_lba - p.first_lba + 1) * 512)
}

fn read_fat(img: &Path, path: &str) -> Vec<u8> {
    let (off, len) = partition_bounds(img);
    read_file_from_image(img, off, len, path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

#[test]
fn analyzes_rock_ridge_tree() {
    let d = tempfile::tempdir().unwrap();
    let iso = d.path().join("u.iso");
    ubuntu_iso(&iso);
    assert_eq!(read_volume_label(&iso).unwrap(), "Ubuntu 26.04.1 LTS amd64");
    let (a, entries) = analyze(&iso).unwrap();
    assert!(a.has_uefi_x64_loader);
    assert_eq!(a.file_count, 307);
    assert!(a.oversized_files.is_empty());
    assert!(
        entries
            .iter()
            .any(|e| e.path == format!("pool/main/{LONG_NAME}")),
        "RR keeps names > 64 chars"
    );
    assert!(entries.iter().any(|e| e.path == ".disk/info"));
    assert!(walk_iso(&iso).is_ok());
}

#[test]
fn ubuntu_virtual_usb_is_valid_gpt_fat32_with_patched_grub() {
    let d = tempfile::tempdir().unwrap();
    let iso = d.path().join("u.iso");
    ubuntu_iso(&iso);
    let p = payload("ubuntu-global.json");
    let img = d.path().join("usb.img");
    let mut events = 0;
    let report = build_virtual_usb(&iso, &p, &img, &mut |_| events += 1).unwrap();
    assert!(events > 0);
    assert_eq!(report.layout, UsbLayout::SingleFat32);
    assert_eq!(report.grub_cfgs_written, ["boot/grub/grub.cfg"]);

    // Signed boot binaries are copied byte-for-byte.
    assert_eq!(read_fat(&img, "EFI/BOOT/BOOTX64.EFI"), EFI_BIN);
    assert_eq!(read_fat(&img, "casper/vmlinuz"), vec![1u8; 70_000]);
    assert_eq!(read_fat(&img, &format!("pool/main/{LONG_NAME}")), b"deb");
    assert_eq!(read_fat(&img, ".disk/info"), b"Ubuntu 26.04.1 LTS");
    // Multi-cluster directories with hundreds of LFN entries.
    for i in [0, 157, 299] {
        assert_eq!(
            read_fat(
                &img,
                &format!("many/package-number-{i:03}-with-a-long-name.deb")
            ),
            format!("{i}").as_bytes()
        );
    }
    // Overlay.
    assert_eq!(
        read_fat(&img, "gfl/seed/user-data"),
        p.overlay("gfl/seed/user-data").unwrap().contents
    );
    // GRUB menu regenerated against the ISO's own config.
    let cfg = String::from_utf8(read_fat(&img, "boot/grub/grub.cfg")).unwrap();
    assert!(cfg.contains("search --no-floppy --set=root --label GOFORLINUX"));
    assert!(
        cfg.contains(
            "linux /casper/vmlinuz autoinstall \"ds=nocloud;s=/cdrom/gfl/seed/\" --- quiet splash"
        ),
        "{cfg}"
    );
    assert!(cfg.contains("Try Ubuntu 26.04 LTS Live Desktop"));
    assert!(cfg.contains("Advanced options (original boot menu)"));

    // Volume label is GOFORLINUX.
    let (off, len) = partition_bounds(&img);
    let f = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&img)
        .unwrap();
    let fs = fatfs::FileSystem::new(
        gfl_usb::PartitionSlice::new(&f, off, len),
        fatfs::FsOptions::new(),
    )
    .unwrap();
    assert_eq!(fs.volume_label(), "GOFORLINUX");
    assert_eq!(fs.fat_type(), fatfs::FatType::Fat32);

    // Independent check with dosfstools when available.
    if Path::new("/usr/sbin/fsck.vfat").exists() {
        let part = d.path().join("part.img");
        let data = std::fs::read(&img).unwrap();
        std::fs::write(&part, &data[off as usize..(off + len) as usize]).unwrap();
        let out = std::process::Command::new("/usr/sbin/fsck.vfat")
            .arg("-n")
            .arg(&part)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "fsck.vfat: {}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

#[test]
fn fedora_label_is_rewritten_in_efi_grub_cfg() {
    let d = tempfile::tempdir().unwrap();
    let iso = d.path().join("f.iso");
    fedora_iso(&iso);
    let p = payload("fedora-global.json");
    let img = d.path().join("usb.img");
    let report = build_virtual_usb(&iso, &p, &img, &mut |_| {}).unwrap();
    assert_eq!(report.layout, UsbLayout::SingleFat32);
    assert_eq!(
        report.grub_cfgs_written,
        ["EFI/BOOT/grub.cfg"],
        "boot/grub2 absent on this ISO → skipped"
    );
    let cfg = String::from_utf8(read_fat(&img, "EFI/BOOT/grub.cfg")).unwrap();
    assert!(
        cfg.contains(
            "root=live:CDLABEL=GOFORLINUX rd.live.image quiet rhgb inst.updates=file:///run/initramfs/live/gfl/updates-safe.img liveinst"
        ),
        "{cfg}"
    );
    assert!(!cfg.contains("Fedora-KDE-Live-45'"), "{cfg}");
    assert_eq!(
        read_fat(&img, "gfl/ks-safe.cfg"),
        p.overlay("gfl/ks-safe.cfg").unwrap().contents
    );
    assert_eq!(
        read_fat(&img, "gfl/updates-safe.img"),
        p.overlay("gfl/updates-safe.img").unwrap().contents
    );
    assert_eq!(read_fat(&img, "LiveOS/squashfs.img").len(), 100_000);
}

#[test]
fn fedora_kiwi_configfile_stub_resolves_real_grub2_kernel_and_preflight_guards_capacity() {
    let d = tempfile::tempdir().unwrap();
    let kiwi = d.path().join("fedora-kiwi.iso");
    fedora_kiwi_iso(&kiwi);
    let p_fedora = payload("fedora-global.json");

    // Preflight accepts valid ISO + sufficient capacity, and rejects undersized USB capacity.
    assert!(preflight_iso(&kiwi, &p_fedora, Some(8 * 1024 * 1024 * 1024)).is_ok());
    assert!(
        preflight_iso(&kiwi, &p_fedora, Some(1024 * 1024)).is_err(),
        "undersized target capacity must fail preflight before formatting"
    );

    let img = d.path().join("kiwi-usb.img");
    let report = build_virtual_usb(&kiwi, &p_fedora, &img, &mut |_| {}).unwrap();
    assert_eq!(
        report.grub_cfgs_written,
        ["EFI/BOOT/grub.cfg", "boot/grub2/grub.cfg"]
    );
    let efi_cfg = String::from_utf8(read_fat(&img, "EFI/BOOT/grub.cfg")).unwrap();
    assert!(
        efi_cfg.contains("set prefix=($root)/boot/grub2\ninsmod all_video")
            && efi_cfg.contains(
                "linux /boot/x86_64/loader/linux root=live:CDLABEL=GOFORLINUX rd.live.image quiet rhgb inst.updates=file:///run/initramfs/live/gfl/updates-safe.img liveinst"
            ),
        "EFI configfile stub must be replaced with real Kiwi loader entry:\n{efi_cfg}"
    );
    assert!(
        efi_cfg.contains("'root=live:CDLABEL=GOFORLINUX'"),
        "submenu must preserve closing quote:\n{efi_cfg}"
    );

    // Passing a Fedora ISO when the user selected Ubuntu must fail cleanly in preflight.
    let p_ubuntu = payload("ubuntu-global.json");
    let err = preflight_iso(&kiwi, &p_ubuntu, None).unwrap_err();
    assert!(
        err.to_string().contains("/casper/vmlinuz"),
        "expected distro/ISO mismatch diagnostic, got: {err}"
    );
}

#[test]
fn dual_esp_iso9660_layout_streams_4k_aligned_boot_esp_and_level3_multi_extent_data() {
    let d = tempfile::tempdir().unwrap();
    let iso = d.path().join("u.iso");
    ubuntu_iso(&iso);
    let p = payload("ubuntu-global.json");

    let img = d.path().join("dual-usb.img");
    let img_bytes = 136 * 1024 * 1024u64; // 96 MiB ESP + ~38 MiB ISO9660 Partition 2 + 2 MiB GPT
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(&img)
        .unwrap();
    file.set_len(img_bytes).unwrap();

    let report = write_usb_device_with_options(
        &file,
        img_bytes,
        4096,
        &iso,
        &p,
        UsbWriteOptions {
            max_single_fat32_bytes: None,
            force_layout: Some(UsbLayout::DualEspIso9660),
            // Split >= 32 KiB files (`casper/vmlinuz` = 70,000B, `casper/initrd` = 50,000B)
            // across multiple ISO 9660 Level 3 extents!
            iso9660_max_extent_bytes: Some(32 * 1024),
            offline_cache_dir: None,
        },
        &mut |_| {},
    )
    .unwrap();
    file.sync_all().unwrap();
    assert_eq!(report.layout, UsbLayout::DualEspIso9660);

    // 1. Verify GPT has 2 1-MiB-aligned partitions with expected types and names.
    let disk = gpt::GptConfig::new()
        .writable(false)
        .open(&img)
        .expect("valid dual-partition GPT");
    assert_eq!(disk.partitions().len(), 2);
    let p1 = &disk.partitions()[&1];
    let p2 = &disk.partitions()[&2];
    assert_eq!(
        p1.part_type_guid.guid.to_string().to_uppercase(),
        gfl_usb::gpt::BASIC_DATA
    );
    assert_eq!(p1.name, DUAL_ESP_LABEL);
    assert_eq!(p1.first_lba, 2048);
    let p1_off = p1.first_lba * 512;
    let p1_len = (p1.last_lba - p1.first_lba + 1) * 512;
    assert_eq!(p1_len, DUAL_ESP_BYTES);

    assert_eq!(
        p2.part_type_guid.guid.to_string().to_uppercase(),
        gfl_usb::gpt::LINUX_FILESYSTEM_DATA
    );
    assert_eq!(p2.name, "GOFORLINUX");
    assert_eq!(p2.first_lba, p1.last_lba + 1);
    assert_eq!(p2.first_lba % 2048, 0);
    let p2_off = p2.first_lba * 512;
    let p2_len = (p2.last_lba - p2.first_lba + 1) * 512;

    // 2. Verify Partition 1 (`GFLBOOT` FAT32) carries signed EFI binaries, README, and regenerated GRUB configs.
    {
        let fs = fatfs::FileSystem::new(
            gfl_usb::PartitionSlice::new(&file, p1_off, p1_len),
            fatfs::FsOptions::new(),
        )
        .unwrap();
        assert_eq!(fs.volume_label(), DUAL_ESP_LABEL);
        assert_eq!(fs.fat_type(), fatfs::FatType::Fat32);
    }
    assert_eq!(
        read_file_from_image(&img, p1_off, p1_len, "EFI/BOOT/BOOTX64.EFI").unwrap(),
        EFI_BIN
    );
    assert_eq!(
        read_file_from_image(&img, p1_off, p1_len, "gfl/README.txt").unwrap(),
        p.overlay("gfl/README.txt").unwrap().contents
    );
    assert_eq!(
        read_file_from_image(&img, p1_off, p1_len, "gfl/intent.redacted.json").unwrap(),
        p.overlay("gfl/intent.redacted.json").unwrap().contents
    );
    for cfg_path in ["boot/grub/grub.cfg", "EFI/BOOT/grub.cfg"] {
        let cfg = String::from_utf8(read_file_from_image(&img, p1_off, p1_len, cfg_path).unwrap())
            .unwrap();
        assert!(cfg.contains("search --no-floppy --set=root --label GOFORLINUX"));
    }

    // 3. Verify Partition 2 (`GOFORLINUX` ISO 9660 Level 3 + Rock Ridge) carries full tree,
    //    multi-extent files, long Rock Ridge names, overlay files, and regenerated GRUB config.
    assert_eq!(
        read_file_from_iso_image(&img, p2_off, p2_len, "EFI/BOOT/BOOTX64.EFI").unwrap(),
        EFI_BIN
    );
    assert_eq!(
        read_file_from_iso_image(&img, p2_off, p2_len, "casper/vmlinuz").unwrap(),
        vec![1u8; 70_000]
    );
    assert_eq!(
        read_file_from_iso_image(&img, p2_off, p2_len, "casper/initrd").unwrap(),
        vec![2u8; 50_000]
    );
    assert_eq!(
        read_file_from_iso_image(&img, p2_off, p2_len, &format!("pool/main/{LONG_NAME}")).unwrap(),
        b"deb"
    );
    assert_eq!(
        read_file_from_iso_image(&img, p2_off, p2_len, ".disk/info").unwrap(),
        b"Ubuntu 26.04.1 LTS"
    );
    assert_eq!(
        read_file_from_iso_image(&img, p2_off, p2_len, "gfl/seed/user-data").unwrap(),
        p.overlay("gfl/seed/user-data").unwrap().contents
    );
    let p2_grub = String::from_utf8(
        read_file_from_iso_image(&img, p2_off, p2_len, "boot/grub/grub.cfg").unwrap(),
    )
    .unwrap();
    assert!(p2_grub.contains("search --no-floppy --set=root --label GOFORLINUX"));

    // Confirm `casper/vmlinuz` inside Partition 2 genuinely used ISO 9660 Level 3 multi-extents.
    let iso_p2 =
        hadris_iso::read::IsoImage::open(gfl_usb::PartitionSlice::new(&file, p2_off, p2_len))
            .unwrap();
    let vmlinuz_entry = iso_p2.find_path("casper/vmlinuz").unwrap().unwrap();
    assert!(vmlinuz_entry.is_multi_extent());
    assert_eq!(vmlinuz_entry.extents().count(), 3);

    // Independent validation of Partition 2 with `xorriso` (libisofs) when installed.
    if Path::new("/usr/bin/xorriso").exists() {
        use std::io::{Read as _, Seek as _, SeekFrom};
        let pvd_sectors = iso_p2.read_pvd().unwrap().volume_space_size.read() as usize;
        let mut slice_buf = vec![0u8; pvd_sectors * 2048];
        let mut f_rd = std::fs::File::open(&img).unwrap();
        f_rd.seek(SeekFrom::Start(p2_off)).unwrap();
        f_rd.read_exact(&mut slice_buf).unwrap();
        let p2_file = d.path().join("part2.iso");
        std::fs::write(&p2_file, &slice_buf).unwrap();

        let out = std::process::Command::new("/usr/bin/xorriso")
            .args([
                "-indev",
                p2_file.to_str().unwrap(),
                "-lsl",
                "/gfl/seed",
                "/casper",
                "--",
            ])
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            out.status.success()
                && stdout.contains("user-data")
                && stdout.contains("70000")
                && stdout.contains("vmlinuz"),
            "xorriso validation failed:\nstdout: {stdout}\nstderr: {stderr}"
        );
    }
}

#[test]
fn single_fat32_caps_partition_when_max_single_fat32_bytes_is_set() {
    let d = tempfile::tempdir().unwrap();
    let iso = d.path().join("f.iso");
    fedora_iso(&iso);
    let p = payload("fedora-global.json");

    let img = d.path().join("capped.img");
    let disk_bytes = 160 * 1024 * 1024u64;
    let cap_bytes = 112 * 1024 * 1024u64;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(&img)
        .unwrap();
    file.set_len(disk_bytes).unwrap();

    let report = write_usb_device(
        &file,
        disk_bytes,
        4096,
        &iso,
        &p,
        Some(cap_bytes),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(report.layout, UsbLayout::SingleFat32);
    let (_, part_len) = partition_bounds(&img);
    assert_eq!(part_len, cap_bytes);
}

#[test]
fn writes_to_a_mounted_directory() {
    let d = tempfile::tempdir().unwrap();
    let iso = d.path().join("u.iso");
    ubuntu_iso(&iso);
    let p = payload("ubuntu-cn-wipe.json");
    let mount = d.path().join("E_drive");
    std::fs::create_dir_all(&mount).unwrap();
    write_to_directory(&iso, &p, &mount, &mut |_| {}).unwrap();
    assert_eq!(
        std::fs::read(mount.join("EFI/BOOT/BOOTX64.EFI")).unwrap(),
        EFI_BIN
    );
    assert!(mount.join("gfl/seed-wipe/user-data").exists());
    let cfg = std::fs::read_to_string(mount.join("boot/grub/grub.cfg")).unwrap();
    assert!(cfg.contains("ERASES ENTIRE DISK"));
    assert!(cfg.contains("/cdrom/gfl/seed-wipe/"));
}

#[test]
fn vm_seed_iso_reads_back_with_label_and_names() {
    let d = tempfile::tempdir().unwrap();
    let p = payload("ubuntu-global.json");
    let out = d.path().join("seed.iso");
    export_vm_seed_iso(&p, &out).unwrap();
    assert_eq!(read_volume_label(&out).unwrap(), "CIDATA");
    let (entries, _) = walk_iso(&out).unwrap();
    let names: Vec<_> = entries.iter().map(|e| e.path.as_str()).collect();
    assert!(
        names.contains(&"user-data") && names.contains(&"meta-data"),
        "{names:?}"
    );
    let ud = gfl_usb::iso::read_iso_file(&out, &entries, "user-data")
        .unwrap()
        .unwrap();
    assert_eq!(ud, p.vm_seed_files[0].contents);
    let readme = std::fs::read_to_string(d.path().join("seed.iso.README.txt")).unwrap();
    assert!(readme.contains("BEFORE `---`"), "{readme}");

    let pf = payload("fedora-global.json");
    let out = d.path().join("oemdrv.iso");
    export_vm_seed_iso(&pf, &out).unwrap();
    assert_eq!(read_volume_label(&out).unwrap(), "OEMDRV");
}

#[test]
fn ventoy_bundle_merges_bom_existing_json_and_refuses_corrupt_json() {
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join("ventoy")).unwrap();
    // Include a UTF-8 BOM + uppercase ISO entry to exercise BOM stripping and case-insensitive dedup.
    std::fs::write(
        d.path().join("ventoy/ventoy.json"),
        "\u{feff}{\"control\":[{\"VTOY_MENU_LANGUAGE\":\"en_US\"}],\"auto_install\":[{\"image\":\"/archlinux.iso\",\"template\":[\"/arch.ks\"]},{\"image\":\"/FEDORA-KDE-DESKTOP-LIVE-45-1.4.X86_64.ISO\",\"template\":[\"/old.ks\"]}]}",
    )
    .unwrap();
    let p = payload("fedora-cn-wipe.json");
    let written = export_ventoy_bundle(&p, d.path()).unwrap();
    assert!(written.contains(&"ventoy/ventoy.json".to_string()));
    assert!(
        d.path()
            .join("gfl/ventoy/fedora-kde-45--lisi-full-wipe.ks")
            .exists()
    );

    let merged: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(d.path().join("ventoy/ventoy.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(merged["control"][0]["VTOY_MENU_LANGUAGE"], "en_US");
    assert_eq!(
        merged["auto_install"].as_array().unwrap().len(),
        2,
        "case-insensitive ISO entry must be merged in-place rather than creating a second image object"
    );
    let fed_tpls = merged["auto_install"][1]["template"].as_array().unwrap();
    assert!(
        fed_tpls.iter().any(|v| v == "/old.ks"),
        "coexistence mode must preserve existing templates on the same ISO"
    );
    assert!(
        fed_tpls
            .iter()
            .any(|v| v == "/gfl/ventoy/fedora-kde-45--lisi-safe.ks"),
        "coexistence mode must append the new profile-slugged template"
    );

    // Exporting a second distinct user recipe for the SAME Fedora ISO appends alongside lisi!
    let mut second_intent: gfl_schema::UserIntent = serde_json::from_str(
        &std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../tests/fixtures/fedora-global.json"),
        )
        .unwrap(),
    )
    .unwrap();
    second_intent.identity.username = "gamer".into();
    second_intent.identity.hostname = "gamer-rig".into();
    let cat: gfl_schema::RemoteCatalog = serde_json::from_str(
        &std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../catalog/catalog.v1.json"),
        )
        .unwrap(),
    )
    .unwrap();
    let p2 = gfl_adapter::generate_payload(&second_intent, &cat).unwrap();
    export_ventoy_bundle(&p2, d.path()).unwrap();
    let listed = gfl_usb::list_ventoy_templates_for_images(
        d.path(),
        "fedora-kde-45",
        &["/Fedora-KDE-Desktop-Live-45-1.4.x86_64.iso".to_string()],
    );
    assert!(listed.contains(&"/old.ks".to_string()));
    assert!(listed.contains(&"/gfl/ventoy/fedora-kde-45--lisi-safe.ks".to_string()));
    assert!(listed.contains(&"/gfl/ventoy/fedora-kde-45--gamer-rig-safe.ks".to_string()));

    // `replace_templates = true` replaces old templates for that ISO while keeping /archlinux.iso untouched!
    gfl_usb::export_ventoy_bundle_with_mode(&p2, d.path(), None, true).unwrap();
    let after_replace = gfl_usb::list_ventoy_templates_for_images(
        d.path(),
        "fedora-kde-45",
        &["/Fedora-KDE-Desktop-Live-45-1.4.x86_64.iso".to_string()],
    );
    assert_eq!(
        after_replace,
        vec!["/gfl/ventoy/fedora-kde-45--gamer-rig-safe.ks".to_string()]
    );

    // Malformed user ventoy.json must not be silently overwritten.
    std::fs::write(d.path().join("ventoy/ventoy.json"), "{ broken json").unwrap();
    assert!(export_ventoy_bundle(&p, d.path()).is_err());
}

#[test]
fn oversized_isos_route_to_dual_partition_while_fat32_dir_and_non_uefi_are_rejected() {
    let mut a = IsoAnalysis {
        volume_label: "X".into(),
        file_count: 1,
        dir_count: 0,
        total_file_bytes: FAT32_MAX_FILE + 1,
        largest_file: Some(("big.squashfs".into(), FAT32_MAX_FILE + 1)),
        oversized_files: vec!["big.squashfs".into()],
        has_uefi_x64_loader: true,
        has_udf_descriptors: false,
        symlinks_skipped: 0,
    };
    // Raw/virtual USB engine routes `>= 4 GiB` UEFI ISOs to `DualEspIso9660`!
    assert_eq!(select_usb_layout(&a).unwrap(), UsbLayout::DualEspIso9660);
    assert!(check_layout(&a).is_ok());
    assert!(image_size_for(&a, 0) > DUAL_ESP_BYTES + FAT32_MAX_FILE);

    // Mounted FAT32 directory writer still rejects `>= 4 GiB` files cleanly.
    assert!(
        check_fat32_single_layout(&a)
            .unwrap_err()
            .to_string()
            .contains("dual-partition")
    );

    a.oversized_files.clear();
    assert_eq!(select_usb_layout(&a).unwrap(), UsbLayout::SingleFat32);

    a.has_uefi_x64_loader = false;
    assert!(
        check_layout(&a)
            .unwrap_err()
            .to_string()
            .contains("BOOTX64.EFI")
    );
}

#[test]
fn ventoy_auto_discovers_iso_in_subfolder_and_merges_injection_plugin() {
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join("ISO")).unwrap();
    std::fs::write(
        d.path()
            .join("ISO/Fedora-KDE-Desktop-Live-45-1.4.x86_64.iso"),
        b"stub-iso",
    )
    .unwrap();

    let p = payload("fedora-cn-wipe.json");
    let matches = gfl_usb::scan_ventoy_dir_isos(
        d.path(),
        &p.distro_id,
        "Fedora-KDE-Desktop-Live-45-1.4.x86_64.iso",
    );
    assert_eq!(
        matches,
        vec!["/ISO/Fedora-KDE-Desktop-Live-45-1.4.x86_64.iso"]
    );

    let written = export_ventoy_bundle(&p, d.path()).unwrap();
    assert!(written.contains(&"gfl/ventoy/fedora-kde-45-live-bridge.tar.gz".to_string()));

    let doc: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(d.path().join("ventoy/ventoy.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        doc["auto_install"][0]["image"],
        "/ISO/Fedora-KDE-Desktop-Live-45-1.4.x86_64.iso"
    );
    assert_eq!(
        doc["injection"][0]["image"],
        "/ISO/Fedora-KDE-Desktop-Live-45-1.4.x86_64.iso"
    );
}
