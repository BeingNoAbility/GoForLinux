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

    // Independent check with dosfstools (mandatory on Linux CI).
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
    } else if cfg!(target_os = "linux") && std::env::var_os("CI").is_some() {
        panic!("CI requires /usr/sbin/fsck.vfat (dosfstools) to validate generated FAT32 volumes");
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
            "linux /images/pxeboot/vmlinuz root=live:CDLABEL=GOFORLINUX rd.live.image quiet rhgb\n    initrd /images/pxeboot/initrd.img /gfl/live-overlay-safe.img"
        ),
        "{cfg}"
    );
    assert!(!cfg.contains("Fedora-KDE-Live-45'"), "{cfg}");
    assert_eq!(
        read_fat(&img, "gfl/ks-safe.cfg"),
        p.overlay("gfl/ks-safe.cfg").unwrap().contents
    );
    assert_eq!(
        read_fat(&img, "gfl/live-overlay-safe.img"),
        p.overlay("gfl/live-overlay-safe.img").unwrap().contents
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
                "linux /boot/x86_64/loader/linux root=live:CDLABEL=GOFORLINUX rd.live.image quiet rhgb\n    initrd /boot/x86_64/loader/initrd /gfl/live-overlay-safe.img"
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
            cancel: None,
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
        gfl_usb::gpt::EFI_SYSTEM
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

    // Independent validation of Partition 2 with `xorriso` (mandatory on Linux CI).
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
    } else if cfg!(target_os = "linux") && std::env::var_os("CI").is_some() {
        panic!("CI requires /usr/bin/xorriso to validate generated DualEspIso9660 partitions");
    }

    // Independent validation of Partition 1 (`GFLBOOT` ESP) with `fsck.vfat` (mandatory on Linux CI).
    if Path::new("/usr/sbin/fsck.vfat").exists() {
        use std::io::{Read as _, Seek as _, SeekFrom};
        let mut p1_buf = vec![0u8; p1_len as usize];
        let mut f_rd = std::fs::File::open(&img).unwrap();
        f_rd.seek(SeekFrom::Start(p1_off)).unwrap();
        f_rd.read_exact(&mut p1_buf).unwrap();
        let p1_file = d.path().join("part1-esp.img");
        std::fs::write(&p1_file, &p1_buf).unwrap();
        let out = std::process::Command::new("/usr/sbin/fsck.vfat")
            .arg("-n")
            .arg(&p1_file)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "fsck.vfat on DualEspIso9660 P1 ESP failed:\n{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    } else if cfg!(target_os = "linux") && std::env::var_os("CI").is_some() {
        panic!("CI requires /usr/sbin/fsck.vfat to validate generated ESP FAT32 partitions");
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
    // Regression guard: nested `gfl-payload/*` files MUST be stored in a proper ISO 9660
    // `gfl-payload` directory (never flattened into root filenames containing literal `/`).
    assert!(
        names
            .iter()
            .any(|n| n.starts_with("gfl-payload/") && n.ends_with("gfl-agent")),
        "expected nested gfl-payload/*gfl-agent in CIDATA seed ISO, got {names:?}"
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

#[test]
fn verify_usb_image_passes_single_and_dual_with_gflcache_and_catches_1byte_bitflips() {
    use std::io::{Read as _, Seek as _, SeekFrom, Write as _};

    let d = tempfile::tempdir().unwrap();
    let iso = d.path().join("u.iso");
    ubuntu_iso(&iso);
    let p = payload("ubuntu-global.json");

    // 1. SingleFat32 build + OS auto-mount noise (`System Volume Information`, `.Spotlight-V100`)
    let single_img = d.path().join("single.img");
    build_virtual_usb(&iso, &p, &single_img, &mut |_| {}).unwrap();
    {
        let (off, len) = partition_bounds(&single_img);
        let f = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&single_img)
            .unwrap();
        let fs = fatfs::FileSystem::new(
            gfl_usb::PartitionSlice::new(&f, off, len),
            fatfs::FsOptions::new(),
        )
        .unwrap();
        {
            let svi = fs
                .root_dir()
                .create_dir("System Volume Information")
                .unwrap();
            svi.create_file("WPSettings.dat")
                .unwrap()
                .write_all(b"WIN_NOISE")
                .unwrap();
            let sp = fs.root_dir().create_dir(".Spotlight-V100").unwrap();
            sp.create_file("Store-V2")
                .unwrap()
                .write_all(b"MAC_NOISE")
                .unwrap();
        }
        fs.unmount().unwrap();
    }

    let single_len = std::fs::metadata(&single_img).unwrap().len();
    {
        let mut rd = std::fs::File::open(&single_img).unwrap();
        let rep = gfl_usb::verify_usb_image(&mut rd, single_len).unwrap();
        assert!(rep.gpt_valid);
        assert_eq!(rep.layout, UsbLayout::SingleFat32);
        assert_eq!(rep.distro_id, "ubuntu-26.04-lts-desktop");
        assert!(!rep.has_offline_cache);
        assert!(rep.verified_files_count >= 10);
    }

    // Flip 1 byte in `boot/grub/grub.cfg` on SingleFat32 -> `verify_usb_image` MUST fail!
    let grub_corrupted = d.path().join("single-grub-bitflip.img");
    std::fs::copy(&single_img, &grub_corrupted).unwrap();
    {
        let raw = std::fs::read(&grub_corrupted).unwrap();
        let needle = b"search --no-floppy --set=root --label GOFORLINUX";
        let pos = raw
            .windows(needle.len())
            .position(|w| w == needle)
            .expect("located rendered grub.cfg bytes in SingleFat32 image");
        let mut f = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&grub_corrupted)
            .unwrap();
        f.seek(SeekFrom::Start(pos as u64 + 10)).unwrap();
        f.write_all(&[raw[pos + 10] ^ 0x01]).unwrap();
        f.flush().unwrap();

        f.seek(SeekFrom::Start(0)).unwrap();
        let err = gfl_usb::verify_usb_image(&mut f, single_len).unwrap_err();
        assert!(
            err.to_string().contains("grub.cfg"),
            "expected grub.cfg SHA-256 mismatch, got: {err}"
        );
    }

    // 2. DualEspIso9660 + GFLCACHE build + 1-byte bitflip in `gfl.env` (`00-gfl.env`)!
    let cache_dir = d.path().join("stage-cache");
    std::fs::create_dir_all(cache_dir.join("direct")).unwrap();
    std::fs::write(cache_dir.join("direct/chrome.deb"), b"!<arch>\nCHROME_PKG").unwrap();
    std::fs::write(
        cache_dir.join("gfl-cache-manifest.json"),
        br#"{"schema_version":1,"distro_id":"ubuntu-26.04-lts-desktop"}"#,
    )
    .unwrap();

    let dual_img = d.path().join("dual-cache.img");
    let dual_bytes = 280 * 1024 * 1024u64;
    let mut dual_file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(&dual_img)
        .unwrap();
    dual_file.set_len(dual_bytes).unwrap();

    write_usb_device_with_options(
        &dual_file,
        dual_bytes,
        4096,
        &iso,
        &p,
        UsbWriteOptions {
            max_single_fat32_bytes: None,
            force_layout: Some(UsbLayout::DualEspIso9660),
            iso9660_max_extent_bytes: None,
            offline_cache_dir: Some(cache_dir),
            cancel: None,
        },
        &mut |_| {},
    )
    .unwrap();
    dual_file.sync_all().unwrap();

    dual_file.seek(SeekFrom::Start(0)).unwrap();
    let dual_rep = gfl_usb::verify_usb_image(&mut dual_file, dual_bytes).unwrap();
    assert!(dual_rep.gpt_valid);
    assert_eq!(dual_rep.layout, UsbLayout::DualEspIso9660);
    assert!(dual_rep.has_offline_cache);

    // Locate `00-plan-meta.json` contents (`"ubuntu_codename"`) inside Partition 2 and flip 1 bit!
    let mut raw_dual = Vec::new();
    dual_file.seek(SeekFrom::Start(0)).unwrap();
    dual_file.read_to_end(&mut raw_dual).unwrap();
    let env_needle = br#""ubuntu_codename": "resolute""#;
    let env_pos = raw_dual
        .windows(env_needle.len())
        .rposition(|w| w == env_needle)
        .expect("located staged 00-plan-meta.json bytes in DualEspIso9660 Partition 2");
    dual_file.seek(SeekFrom::Start(env_pos as u64 + 4)).unwrap();
    dual_file
        .write_all(&[raw_dual[env_pos + 4] ^ 0x01])
        .unwrap();
    dual_file.flush().unwrap();

    dual_file.seek(SeekFrom::Start(0)).unwrap();
    let env_err = gfl_usb::verify_usb_image(&mut dual_file, dual_bytes).unwrap_err();
    assert!(
        env_err.to_string().contains("plan-meta.json"),
        "expected plan-meta.json SHA-256 mismatch, got: {env_err}"
    );

    // 3. Verify that critical ISO payload files (`casper/vmlinuz`, `casper/initrd`, `LiveOS/squashfs.img`)
    //    are included in `flash-manifest.json` and 1-byte kernel/squashfs bitflips are caught via
    //    constant-RAM streaming extent hashing!
    let fed_iso = d.path().join("f-verify.iso");
    fedora_iso(&fed_iso);
    let fed_p = payload("fedora-global.json");
    let fed_img = d.path().join("fed-dual-verify.img");
    let fed_bytes = 160 * 1024 * 1024u64;
    let mut fed_file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(&fed_img)
        .unwrap();
    fed_file.set_len(fed_bytes).unwrap();
    write_usb_device_with_options(
        &fed_file,
        fed_bytes,
        4096,
        &fed_iso,
        &fed_p,
        UsbWriteOptions {
            max_single_fat32_bytes: None,
            force_layout: Some(UsbLayout::DualEspIso9660),
            iso9660_max_extent_bytes: Some(32 * 1024),
            offline_cache_dir: None,
            cancel: None,
        },
        &mut |_| {},
    )
    .unwrap();
    fed_file.sync_all().unwrap();
    fed_file.seek(SeekFrom::Start(0)).unwrap();
    gfl_usb::verify_usb_image(&mut fed_file, fed_bytes).unwrap();

    // Flip 1 byte inside `LiveOS/squashfs.img` (100,000 bytes of 0x09 split across 4 extents!)
    let mut raw_fed = Vec::new();
    fed_file.seek(SeekFrom::Start(0)).unwrap();
    fed_file.read_to_end(&mut raw_fed).unwrap();
    let sq_needle = [9u8; 4096];
    let sq_pos = raw_fed
        .windows(sq_needle.len())
        .rposition(|w| w == sq_needle)
        .expect("located LiveOS/squashfs.img bytes in DualEspIso9660 Partition 2");
    fed_file.seek(SeekFrom::Start(sq_pos as u64 + 123)).unwrap();
    fed_file.write_all(&[9u8 ^ 0x01]).unwrap();
    fed_file.flush().unwrap();
    fed_file.seek(SeekFrom::Start(0)).unwrap();
    let sq_err = gfl_usb::verify_usb_image(&mut fed_file, fed_bytes).unwrap_err();
    assert!(
        sq_err.to_string().contains("squashfs.img"),
        "expected LiveOS/squashfs.img SHA-256 mismatch, got: {sq_err}"
    );
}

#[test]
fn pure_rust_exfat_passes_real_fsck_exfat() {
    let d = tempfile::tempdir().unwrap();
    let part_path = d.path().join("exfat-64m.img");
    let part_bytes = 64 * 1024 * 1024u64;
    let mut f = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(&part_path)
        .unwrap();
    f.set_len(part_bytes).unwrap();
    let (_geo, lbl) =
        gfl_usb::format_exfat(&mut f, 0, part_bytes, "GFL_EXFAT", "seed-fsck").unwrap();
    assert_eq!(lbl, "GFL_EXFAT");
    f.sync_all().unwrap();
    drop(f);

    if Path::new("/usr/sbin/fsck.exfat").exists() {
        let out = std::process::Command::new("/usr/sbin/fsck.exfat")
            .args(["-n", part_path.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "fsck.exfat -n rejected pure-Rust exFAT volume:\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    } else if cfg!(target_os = "linux") && std::env::var_os("CI").is_some() {
        panic!("CI requires /usr/sbin/fsck.exfat (exfatprogs) to validate generated exFAT volumes");
    }
}

#[test]
fn ventoy_multi_recipe_lifecycle_sidecars_inspect_cache_merge_and_granular_removal() {
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join("ISO")).unwrap();
    std::fs::create_dir_all(d.path().join("ventoy")).unwrap();
    std::fs::write(
        d.path()
            .join("ISO/Fedora-KDE-Desktop-Live-45-1.4.x86_64.iso"),
        b"stub-fedora-iso",
    )
    .unwrap();

    // Seed an existing custom user injection rule for the SAME Fedora ISO + another ISO to prove
    // `replace_templates == false` deduplicates `(image, archive)` without clobbering unrelated rules!
    std::fs::write(
        d.path().join("ventoy/ventoy.json"),
        r#"{
  "injection": [
    { "image": "/ISO/Fedora-KDE-Desktop-Live-45-1.4.x86_64.iso", "archive": "/custom/user-drivers.tar.gz" },
    { "image": "/ISO/other.iso", "archive": "/custom/other.tar.gz" }
  ]
}"#,
    )
    .unwrap();

    // 1. Export Fedora recipe #1 (`fedora-global`, user `alex`) and Ubuntu recipe (`ubuntu-global`).
    let p_fed1 = payload("fedora-global.json");
    let p_ubu = payload("ubuntu-global.json");
    export_ventoy_bundle(&p_fed1, d.path()).unwrap();
    export_ventoy_bundle(&p_ubu, d.path()).unwrap();

    // Export Fedora recipe #2 (`gamer@gamer-rig`) on the SAME Fedora ISO (`replace_templates = false`).
    let mut fed2_intent: UserIntent = serde_json::from_str(
        &std::fs::read_to_string(root().join("tests/fixtures/fedora-global.json")).unwrap(),
    )
    .unwrap();
    fed2_intent.identity.username = "gamer".into();
    fed2_intent.identity.hostname = "gamer-rig".into();
    let cat: RemoteCatalog = serde_json::from_str(
        &std::fs::read_to_string(root().join("catalog/catalog.v1.json")).unwrap(),
    )
    .unwrap();
    let p_fed2 = gfl_adapter::generate_payload(&fed2_intent, &cat).unwrap();
    export_ventoy_bundle(&p_fed2, d.path()).unwrap();

    // Verify zero-secret `.meta.json` sidecar was created with zero password/Wi-Fi secrets!
    let meta_files: Vec<_> = std::fs::read_dir(d.path().join("gfl/ventoy"))
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".meta.json"))
        .collect();
    assert_eq!(meta_files.len(), 3);
    for mf in &meta_files {
        let txt = std::fs::read_to_string(mf.path()).unwrap();
        assert!(
            !txt.contains("$6$"),
            "sidecar must never contain password hashes"
        );
    }

    // Verify `injection` preserved `/custom/user-drivers.tar.gz` and `/custom/other.tar.gz`,
    // deduplicated `(Fedora.iso, /gfl/ventoy/fedora-kde-45-live-bridge.tar.gz)` to 1 entry,
    // AND registered Ubuntu's `/gfl/ventoy/ubuntu-26.04-lts-desktop-agent-bridge.tar.gz`!
    let vjson: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(d.path().join("ventoy/ventoy.json")).unwrap(),
    )
    .unwrap();
    let injs = vjson["injection"].as_array().unwrap();
    assert_eq!(
        injs.len(),
        4,
        "expected 2 custom + 1 deduplicated Fedora bridge + 1 Ubuntu agent bridge: {injs:?}"
    );

    // 2. Verify `export_offline_cache_to_ventoy` merges `gfl/cache/direct/` across coexisting recipes!
    let cache1 = d.path().join("stage1");
    std::fs::create_dir_all(cache1.join("direct")).unwrap();
    std::fs::write(cache1.join("direct/chrome.deb"), b"!<arch>\nDEB").unwrap();
    std::fs::write(
        cache1.join("gfl-cache-manifest.json"),
        r#"{"schema_version":1,"distro_id":"ubuntu-26.04-lts-desktop","direct_packages":[{"app_id":"chrome","filename":"chrome.deb","sha256":"aa","size_bytes":11}],"flatpak_apps":[],"ostree_refs":[],"total_bytes":11}"#,
    )
    .unwrap();
    gfl_usb::export_offline_cache_to_ventoy(&cache1, d.path()).unwrap();

    let cache2 = d.path().join("stage2");
    std::fs::create_dir_all(cache2.join("direct")).unwrap();
    std::fs::write(
        cache2.join("direct/discord.rpm"),
        [0xED, 0xAB, 0xEE, 0xDB, 1, 2, 3, 4],
    )
    .unwrap();
    std::fs::write(
        cache2.join("gfl-cache-manifest.json"),
        r#"{"schema_version":1,"distro_id":"fedora-kde-45","direct_packages":[{"app_id":"discord","filename":"discord.rpm","sha256":"bb","size_bytes":8}],"flatpak_apps":[],"ostree_refs":[],"total_bytes":8}"#,
    )
    .unwrap();
    gfl_usb::export_offline_cache_to_ventoy(&cache2, d.path()).unwrap();

    assert!(d.path().join("gfl/cache/direct/chrome.deb").is_file());
    assert!(d.path().join("gfl/cache/direct/discord.rpm").is_file());
    let merged_cache_mf: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(d.path().join("gfl/cache/gfl-cache-manifest.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        merged_cache_mf["direct_packages"].as_array().unwrap().len(),
        2,
        "merged manifest must retain direct installers from both coexisting recipes"
    );

    // 3. `inspect_ventoy_recipes` surfaces all 3 recipes with `iso_exists_on_drive` accuracy!
    let recipes = gfl_usb::inspect_ventoy_recipes(d.path()).unwrap();
    assert_eq!(recipes.len(), 3);
    let gamer_rec = recipes
        .iter()
        .find(|r| r.template_path.contains("gamer-rig"))
        .unwrap();
    assert_eq!(gamer_rec.distro_id.as_deref(), Some("fedora-kde-45"));
    assert_eq!(
        gamer_rec.safety_mode.as_deref(),
        Some("interactive_storage")
    );
    assert!(gamer_rec.profile_label.contains("gamer@gamer-rig"));
    assert!(gamer_rec.iso_exists_on_drive);
    let ubu_rec = recipes
        .iter()
        .find(|r| r.distro_id.as_deref() == Some("ubuntu-26.04-lts-desktop"))
        .unwrap();
    assert!(!ubu_rec.iso_exists_on_drive);

    // 4. `remove_ventoy_recipe` rejects traversal / non-GFL paths and removes recipes granularly!
    for bad in [
        "/gfl/ventoy/../../ventoy/ventoy.json",
        "/custom/user.ks",
        "gfl/ventoy/no-leading-slash.ks",
    ] {
        assert!(
            gfl_usb::remove_ventoy_recipe(d.path(), bad).is_err(),
            "{bad}"
        );
    }

    // Remove Fedora recipe #1; Fedora recipe #2 still needs `fedora-kde-45-live-bridge.tar.gz`!
    let fed1_tpl = recipes
        .iter()
        .find(|r| {
            r.distro_id.as_deref() == Some("fedora-kde-45")
                && !r.template_path.contains("gamer-rig")
        })
        .unwrap()
        .template_path
        .clone();
    assert!(gfl_usb::remove_ventoy_recipe(d.path(), &fed1_tpl).unwrap());
    assert!(!d.path().join(fed1_tpl.trim_start_matches('/')).exists());
    assert!(
        d.path()
            .join("gfl/ventoy/fedora-kde-45-live-bridge.tar.gz")
            .exists()
    );

    // Now remove the LAST Fedora recipe (`gamer-rig`): GoForLinux bridge injection + tar.gz are pruned,
    // while `/custom/user-drivers.tar.gz` and Ubuntu remain untouched!
    assert!(gfl_usb::remove_ventoy_recipe(d.path(), &gamer_rec.template_path).unwrap());
    assert!(
        !d.path()
            .join("gfl/ventoy/fedora-kde-45-live-bridge.tar.gz")
            .exists()
    );
    let remaining = gfl_usb::inspect_ventoy_recipes(d.path()).unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(
        remaining[0].distro_id.as_deref(),
        Some("ubuntu-26.04-lts-desktop")
    );

    // 5. `replace_templates = true` deletes replaced template + `.meta.json` files from disk (zero orphans)!
    let mut ubu2_intent: UserIntent = serde_json::from_str(
        &std::fs::read_to_string(root().join("tests/fixtures/ubuntu-global.json")).unwrap(),
    )
    .unwrap();
    ubu2_intent.identity.username = "bob".into();
    ubu2_intent.identity.hostname = "bob-laptop".into();
    let p_ubu2 = gfl_adapter::generate_payload(&ubu2_intent, &cat).unwrap();
    let old_ubu_rel = ubu_rec.template_path.trim_start_matches('/').to_string();
    let old_ubu_meta = old_ubu_rel.replace(".yaml", ".meta.json");
    assert!(d.path().join(&old_ubu_rel).exists());
    assert!(d.path().join(&old_ubu_meta).exists());

    gfl_usb::export_ventoy_bundle_with_mode(&p_ubu2, d.path(), None, true).unwrap();
    assert!(
        !d.path().join(&old_ubu_rel).exists() && !d.path().join(&old_ubu_meta).exists(),
        "replace_templates=true must delete superseded template and .meta.json from disk"
    );
}

#[test]
fn ventoy_replace_templates_removes_obsolete_ubuntu_payload_dirs_and_preserves_referenced() {
    let cat: RemoteCatalog = serde_json::from_str(
        &std::fs::read_to_string(root().join("catalog/catalog.v1.json")).unwrap(),
    )
    .unwrap();
    let base_ubu: UserIntent = serde_json::from_str(
        &std::fs::read_to_string(root().join("tests/fixtures/ubuntu-global.json")).unwrap(),
    )
    .unwrap();

    let mut alice_intent = base_ubu.clone();
    alice_intent.identity.username = "alice".into();
    alice_intent.identity.hostname = "alice-box".into();
    let p_alice = gfl_adapter::generate_payload(&alice_intent, &cat).unwrap();

    let mut shared_intent = base_ubu.clone();
    shared_intent.identity.username = "shared".into();
    shared_intent.identity.hostname = "shared-box".into();
    let p_shared = gfl_adapter::generate_payload(&shared_intent, &cat).unwrap();

    let mut carol_intent = base_ubu.clone();
    carol_intent.identity.username = "carol".into();
    carol_intent.identity.hostname = "carol-box".into();
    let p_carol = gfl_adapter::generate_payload(&carol_intent, &cat).unwrap();

    let mut bob_intent = base_ubu.clone();
    bob_intent.identity.username = "bob".into();
    bob_intent.identity.hostname = "bob-laptop".into();
    let p_bob = gfl_adapter::generate_payload(&bob_intent, &cat).unwrap();

    // Dash-prefixed sibling slug (`alice-box-2` has `alice-box-` as prefix!)
    let mut alice2_intent = base_ubu;
    alice2_intent.identity.username = "alice".into();
    alice2_intent.identity.hostname = "alice-box-2".into();
    let p_alice2 = gfl_adapter::generate_payload(&alice2_intent, &cat).unwrap();

    let d = tempfile::tempdir().unwrap();
    let primary_iso = "/ubuntu-26.04-desktop-amd64.iso";
    let alt_iso = "/ISO/ubuntu-26.04-alt.iso";

    // Seed primary ISO with `alice` + `shared`, and secondary ISO with `carol` + `shared`.
    gfl_usb::export_ventoy_bundle_with_mode(&p_alice, d.path(), Some(primary_iso), false).unwrap();
    gfl_usb::export_ventoy_bundle_with_mode(&p_shared, d.path(), Some(primary_iso), false).unwrap();
    gfl_usb::export_ventoy_bundle_with_mode(&p_carol, d.path(), Some(alt_iso), false).unwrap();
    gfl_usb::export_ventoy_bundle_with_mode(&p_shared, d.path(), Some(alt_iso), false).unwrap();

    let payload_dir = |slug: &str| {
        d.path().join(format!(
            "gfl/ventoy/ubuntu-26.04-lts-desktop--{slug}-payload"
        ))
    };
    let alice_payload = payload_dir("alice-box");
    let shared_payload = payload_dir("shared-box");
    let carol_payload = payload_dir("carol-box");
    let bob_payload = payload_dir("bob-laptop");

    assert!(
        alice_payload.join("manifest.json").is_file(),
        "expected Ubuntu Ventoy payload dir at {}",
        alice_payload.display()
    );
    assert!(shared_payload.join("manifest.json").is_file());
    assert!(carol_payload.join("manifest.json").is_file());

    // Replace templates on `primary_iso` with `bob`:
    // - `alice` is no longer referenced anywhere -> payload dir MUST be deleted.
    // - `shared` is still referenced by `alt_iso` -> payload dir MUST be preserved.
    // - `carol` belongs to `alt_iso` -> payload dir MUST be preserved.
    gfl_usb::export_ventoy_bundle_with_mode(&p_bob, d.path(), Some(primary_iso), true).unwrap();

    assert!(
        !alice_payload.exists(),
        "obsolete Ubuntu payload dir with staged secrets must be removed on replace_templates=true"
    );
    assert!(
        shared_payload.join("manifest.json").is_file(),
        "payload dir still referenced by another ISO must be preserved"
    );
    assert!(
        carol_payload.join("manifest.json").is_file(),
        "payload dir for unrelated ISO must be preserved"
    );
    assert!(
        bob_payload.join("manifest.json").is_file(),
        "newly exported Ubuntu payload dir must exist"
    );

    let alice2_payload = payload_dir("alice-box-2");

    // Replacing `alice-box` with dash-prefixed sibling `alice-box-2` (`replace_templates = true`)
    // MUST still remove `alice-box-payload` rather than treating `alice-box-2-safe.yaml` as a
    // prefix match for `alice-box`.
    gfl_usb::export_ventoy_bundle_with_mode(&p_alice, d.path(), Some(primary_iso), true).unwrap();
    assert!(alice_payload.join("manifest.json").is_file());
    gfl_usb::export_ventoy_bundle_with_mode(&p_alice2, d.path(), Some(primary_iso), true).unwrap();
    assert!(
        !alice_payload.exists(),
        "replacing `alice-box` with dash-prefixed sibling `alice-box-2` must delete `alice-box-payload`"
    );
    assert!(alice2_payload.join("manifest.json").is_file());

    // Coexisting `alice-box` + `alice-box-2`: removing `alice-box` via `remove_ventoy_recipe`
    // must likewise delete `alice-box-payload` while preserving `alice-box-2-payload`.
    gfl_usb::export_ventoy_bundle_with_mode(&p_alice, d.path(), Some(primary_iso), false).unwrap();
    assert!(alice_payload.join("manifest.json").is_file());
    assert!(
        gfl_usb::remove_ventoy_recipe(
            d.path(),
            "/gfl/ventoy/ubuntu-26.04-lts-desktop--alice-box-safe.yaml"
        )
        .unwrap()
    );
    assert!(
        !alice_payload.exists(),
        "removing `alice-box` recipe must delete `alice-box-payload` even when `alice-box-2` remains"
    );
    assert!(alice2_payload.join("manifest.json").is_file());

    // Restore `bob` on primary_iso before the symlink safety check.
    gfl_usb::export_ventoy_bundle_with_mode(&p_bob, d.path(), Some(primary_iso), true).unwrap();
    assert!(bob_payload.join("manifest.json").is_file());

    #[cfg(unix)]
    {
        // Safety: if an obsolete `-payload` path is a symlink to an external directory,
        // `replace_templates = true` MUST NOT follow or delete the external target.
        let external = tempfile::tempdir().unwrap();
        let sentinel = external.path().join("do-not-delete.txt");
        std::fs::write(&sentinel, b"precious").unwrap();

        std::fs::remove_dir_all(&bob_payload).unwrap();
        std::os::unix::fs::symlink(external.path(), &bob_payload).unwrap();

        gfl_usb::export_ventoy_bundle_with_mode(&p_alice, d.path(), Some(primary_iso), true)
            .unwrap();
        assert!(
            sentinel.is_file(),
            "symlinked payload directory must never be followed or deleted"
        );
    }
}
