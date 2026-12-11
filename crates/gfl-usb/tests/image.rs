//! Image/volume writer tests with synthetic Ubuntu- and Fedora-shaped ISOs.

use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gfl_schema::{GeneratedPayload, RemoteCatalog, UserIntent};
use gfl_usb::iso::{FAT32_MAX_FILE, read_volume_label, walk_iso};
use gfl_usb::{
    IsoAnalysis, analyze, build_virtual_usb, check_layout, export_ventoy_bundle,
    export_vm_seed_iso, write_to_directory,
};
use hadris_iso::read::PathSeparator;
use hadris_iso::write::options::{CreationFeatures, IsoFormatOptions};
use hadris_iso::write::{File as IsoFile, InputFiles, IsoImageWriter};

const LONG_NAME: &str =
    "linux-modules-extra-6.17.0-1001-generic_6.17.0-1001.1_amd64_with_a_really_long_suffix.deb";
const EFI_BIN: &[u8] = b"MZ\x90\x00 pretend this is a Microsoft-signed shimx64.efi \x00\xff\xfe";

const UBUNTU_GRUB: &str = "set timeout=30\nloadfont unicode\nmenuentry \"Try or Install Ubuntu\" {\n\tset gfxpayload=keep\n\tlinux\t/casper/vmlinuz  --- quiet splash\n\tinitrd\t/casper/initrd\n}\n";
const FEDORA_GRUB: &str = "search --no-floppy --set=root -l 'Fedora-KDE-Live-45'\nmenuentry 'Start Fedora-KDE-Live 45' {\n\tlinux /images/pxeboot/vmlinuz root=live:CDLABEL=Fedora-KDE-Live-45 rd.live.image quiet rhgb\n\tinitrd /images/pxeboot/initrd.img\n}\n";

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
    gfl_usb::read_file_from_image(img, off, len, path).unwrap_or_else(|e| panic!("{path}: {e}"))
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
    assert_eq!(
        report.grub_cfgs_written,
        ["EFI/BOOT/grub.cfg"],
        "boot/grub2 absent on this ISO → skipped"
    );
    let cfg = String::from_utf8(read_fat(&img, "EFI/BOOT/grub.cfg")).unwrap();
    assert!(cfg.contains("root=live:CDLABEL=GOFORLINUX rd.live.image quiet rhgb inst.ks=hd:LABEL=GOFORLINUX:/gfl/ks-safe.cfg liveinst"), "{cfg}");
    assert!(!cfg.contains("Fedora-KDE-Live-45'"), "{cfg}");
    assert_eq!(
        read_fat(&img, "gfl/ks-safe.cfg"),
        p.overlay("gfl/ks-safe.cfg").unwrap().contents
    );
    assert_eq!(read_fat(&img, "LiveOS/squashfs.img").len(), 100_000);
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
    assert!(d.path().join("seed.iso.README.txt").exists());

    let pf = payload("fedora-global.json");
    let out = d.path().join("oemdrv.iso");
    export_vm_seed_iso(&pf, &out).unwrap();
    assert_eq!(read_volume_label(&out).unwrap(), "OEMDRV");
}

#[test]
fn ventoy_bundle_layout() {
    let d = tempfile::tempdir().unwrap();
    let p = payload("fedora-cn-wipe.json");
    let written = export_ventoy_bundle(&p, d.path()).unwrap();
    assert!(written.contains(&"ventoy/ventoy.json".to_string()));
    assert!(d.path().join("gfl/ventoy/fedora-full-wipe.ks").exists());
}

#[test]
fn oversized_or_non_uefi_isos_are_rejected() {
    let mut a = IsoAnalysis {
        volume_label: "X".into(),
        file_count: 1,
        dir_count: 0,
        total_file_bytes: FAT32_MAX_FILE + 1,
        largest_file: Some(("big.squashfs".into(), FAT32_MAX_FILE + 1)),
        oversized_files: vec!["big.squashfs".into()],
        has_uefi_x64_loader: true,
        symlinks_skipped: 0,
    };
    assert!(
        check_layout(&a)
            .unwrap_err()
            .to_string()
            .contains("dual-partition")
    );
    a.oversized_files.clear();
    a.has_uefi_x64_loader = false;
    assert!(
        check_layout(&a)
            .unwrap_err()
            .to_string()
            .contains("BOOTX64.EFI")
    );
}
