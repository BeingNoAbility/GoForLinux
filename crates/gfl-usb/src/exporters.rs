//! Standalone VM seed ISO exporter (`CIDATA`) for pairing with untouched official ISOs in
//! QEMU / KVM / Hyper-V / VirtualBox / VMware.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use gfl_schema::GeneratedPayload;
use hadris_iso::read::PathSeparator;
use hadris_iso::write::options::{CreationFeatures, IsoFormatOptions};
use hadris_iso::write::{File as IsoFile, InputFiles, IsoImageWriter};

use crate::UsbError;

static TEMP_FILE_SEQ: AtomicU64 = AtomicU64::new(0);

fn write_and_sync(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Ok(meta) = std::fs::symlink_metadata(path)
        && meta.file_type().is_symlink()
    {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("refusing to overwrite symlink `{}`", path.display()),
        ));
    }
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("gfl-out");
    let seq = TEMP_FILE_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_path = parent.join(format!(".{file_name}.gfl-tmp-{}-{seq}", std::process::id()));
    let mut f = crate::offline_stage::open_create_new_nofollow(&tmp_path)?;
    let res = (|| -> std::io::Result<()> {
        f.write_all(bytes)?;
        f.flush()?;
        f.sync_all()?;
        Ok(())
    })();
    drop(f);
    if let Err(e) = res {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(e);
    }
    #[cfg(windows)]
    let rename_res = {
        let mut last_err = None;
        let mut ok = false;
        for attempt in 0..5 {
            match std::fs::rename(&tmp_path, path) {
                Ok(()) => {
                    ok = true;
                    break;
                }
                Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied && attempt < 4 => {
                    last_err = Some(e);
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                Err(e) => {
                    last_err = Some(e);
                    break;
                }
            }
        }
        if ok {
            Ok(())
        } else {
            Err(last_err.unwrap_or_else(|| std::io::Error::other("rename failed")))
        }
    };
    #[cfg(not(windows))]
    let rename_res = std::fs::rename(&tmp_path, path);

    if let Err(e) = rename_res {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(e);
    }
    Ok(())
}

#[derive(Default)]
struct SeedDirNode {
    subdirs: std::collections::BTreeMap<String, SeedDirNode>,
    files: Vec<(String, Vec<u8>)>,
}

impl SeedDirNode {
    fn insert(&mut self, rel_path: &str, contents: Vec<u8>) {
        let parts: Vec<&str> = rel_path.split('/').filter(|s| !s.is_empty()).collect();
        let Some((leaf, dirs)) = parts.split_last() else {
            return;
        };
        let mut cur = self;
        for &d in dirs {
            cur = cur.subdirs.entry(d.to_string()).or_default();
        }
        cur.files.push(((*leaf).to_string(), contents));
    }

    fn into_iso_files(self) -> Vec<IsoFile> {
        let mut out = Vec::with_capacity(self.subdirs.len() + self.files.len());
        for (dir_name, child) in self.subdirs {
            out.push(IsoFile::Directory {
                name: Arc::new(dir_name),
                children: child.into_iso_files(),
            });
        }
        for (file_name, contents) in self.files {
            out.push(IsoFile::File {
                name: Arc::new(file_name),
                contents,
            });
        }
        out
    }
}

/// Build a tiny ISO (labelled `CIDATA`) holding the unattended Ubuntu autoinstall config and
/// staged `gfl-agent` payload, plus a `<out>.README.txt` with boot instructions.
pub fn export_vm_seed_iso(payload: &GeneratedPayload, out_iso: &Path) -> Result<(), UsbError> {
    let mut tree = SeedDirNode::default();
    for f in &payload.vm_seed_files {
        crate::check_rel_path(&f.path)?;
        tree.insert(&f.path, f.contents.clone());
    }
    let files: Vec<IsoFile> = tree.into_iso_files();
    let input = InputFiles {
        path_separator: PathSeparator::ForwardSlash,
        files,
    };
    let options = IsoFormatOptions {
        volume_name: payload.vm_seed_label.clone(),
        system_id: None,
        volume_set_id: None,
        publisher_id: Some("GOFORLINUX".into()),
        preparer_id: None,
        application_id: None,
        sector_size: 2048,
        path_separator: PathSeparator::ForwardSlash,
        features: CreationFeatures::extensions(),
        strict_charset: false,
    };
    if let Some(parent) = out_iso.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    let mut out: File = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(out_iso)?;
    IsoImageWriter::create(&mut out, input, options)
        .map_err(|e| UsbError::NotAnIso(format!("{e:?}")))?;
    out.flush()?;
    let _ = out.sync_all();

    let readme = format!(
        "GoForLinux VM seed ({label})\n\n\
         1. Attach the official ISO ({distro}) as the first CD/DVD drive.\n\
         2. Attach this seed ISO as a second CD/DVD drive.\n\
         3. At the GRUB menu press `e` and insert BEFORE `---` on the `linux` line:\n     {args}\n\
         4. Press Ctrl+X (or F10) to boot.\n\n\
         QEMU example (UEFI):\n  qemu-system-x86_64 -enable-kvm -m 4096 -machine q35 \\\n\
         \x20   -drive if=pflash,format=raw,readonly=on,file=/usr/share/OVMF/OVMF_CODE_4M.fd \\\n\
         \x20   -drive if=pflash,format=raw,file=OVMF_VARS_4M.fd \\\n\
         \x20   -cdrom <official.iso> -drive file={seed},media=cdrom,readonly=on \\\n\
         \x20   -drive file=disk.qcow2,if=virtio\n",
        label = payload.vm_seed_label,
        distro = payload.distro_id,
        args = payload.vm_seed_kernel_args.join(" "),
        seed = out_iso
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("seed.iso"),
    );
    let mut readme_path = out_iso.as_os_str().to_owned();
    readme_path.push(".README.txt");
    write_and_sync(Path::new(&readme_path), readme.as_bytes())?;
    Ok(())
}
