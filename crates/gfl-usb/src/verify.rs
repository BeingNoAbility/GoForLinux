//! Post-flash cryptographic verification (`FlashDigestManifest`, streaming extent SHA-256).

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::PathBuf;

use gfl_schema::{GeneratedPayload, VOLUME_LABEL};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::iso::{IsoAnalysis, IsoEntry};
use crate::iso9660::ISO_SECTOR;
use crate::target::PartitionSlice;
use crate::{
    DUAL_ESP_LABEL, FLASH_MANIFEST_PATH, GrubTargetPlan, OFFLINE_CACHE_LABEL, UsbError, UsbLayout,
    WriteProgress, gpt, render_grub_outputs, strip_grub_device_prefix,
};

/// Embedded cryptographic post-flash verification manifest (`/gfl/flash-manifest.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlashDigestManifest {
    pub schema_version: u32,
    pub distro_id: String,
    pub adapter_id: String,
    pub layout: UsbLayout,
    pub has_offline_cache: bool,
    pub verified_files: BTreeMap<String, String>,
    /// Exact SHA-256 of the rendered `EFI/BOOT/grub.cfg` mirrored onto Partition 1 (`GFLBOOT`)
    /// in `DualEspIso9660` mode when `grub_cfg_paths` does not include `EFI/BOOT/grub.cfg`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub esp_efi_boot_grub_sha256: Option<String>,
}

/// Result returned by [`verify_usb_image`] after validating Primary & Backup GPT CRC-32s and
/// re-hashing all listed files across partitions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsbVerifyReport {
    pub layout: UsbLayout,
    pub distro_id: String,
    pub adapter_id: String,
    pub has_offline_cache: bool,
    pub verified_files_count: usize,
    pub gpt_valid: bool,
}

pub(crate) fn sha256_hex_reader(r: &mut dyn Read) -> io::Result<String> {
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = r.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

/// Stream-compute the lowercase hex SHA-256 of `r`, emitting [`WriteProgress`] callbacks.
pub fn sha256_reader_with_progress(
    r: &mut dyn Read,
    total_hint: u64,
    label: &str,
    progress: &mut dyn FnMut(WriteProgress),
) -> io::Result<String> {
    sha256_reader_with_progress_cancellable(r, total_hint, label, None, progress)
}

/// Same as [`sha256_reader_with_progress`], aborting with `ErrorKind::Interrupted` when `cancel`
/// is flipped between 256 KiB chunks.
pub fn sha256_reader_with_progress_cancellable(
    r: &mut dyn Read,
    total_hint: u64,
    label: &str,
    cancel: Option<&std::sync::atomic::AtomicBool>,
    progress: &mut dyn FnMut(WriteProgress),
) -> io::Result<String> {
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    let mut done = 0u64;
    loop {
        if cancel.is_some_and(|c| c.load(std::sync::atomic::Ordering::Relaxed)) {
            return Err(io::Error::other("SHA-256 verification cancelled by user"));
        }
        let n = r.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        done += n as u64;
        progress(WriteProgress {
            bytes_done: done,
            bytes_total: total_hint.max(done).max(1),
            current: label.to_string(),
        });
    }
    Ok(hex::encode(hasher.finalize()))
}

fn is_critical_iso_payload_file(lower_path: &str, boot_paths_lower: &BTreeSet<String>) -> bool {
    if lower_path.starts_with("efi/boot/") || boot_paths_lower.contains(lower_path) {
        return true;
    }
    // Kernels, initrds, and live rootfs squashfs images across Ubuntu/Debian/Fedora/Kiwi ISOs.
    let is_kernel = lower_path == "vmlinuz"
        || lower_path.ends_with("/vmlinuz")
        || lower_path.contains("/vmlinuz-")
        || lower_path.contains("/vmlinuz.")
        || lower_path.ends_with("/loader/linux");
    let is_initrd = lower_path == "initrd"
        || lower_path.ends_with("/initrd")
        || lower_path.contains("/initrd.")
        || lower_path.contains("/initrd-")
        || lower_path.ends_with("/initramfs.img");
    let is_rootfs = lower_path == "liveos/squashfs.img"
        || (lower_path.starts_with("casper/") && lower_path.ends_with(".squashfs"))
        || (lower_path.starts_with("live/") && lower_path.ends_with(".squashfs"));
    is_kernel || is_initrd || is_rootfs
}

/// Streaming pass-through reader that computes the SHA-256 digest of every byte read
/// without requiring a separate pre-flash read pass over multi-gigabyte ISO/cache files.
pub(crate) struct Sha256TeeReader<R> {
    inner: R,
    hasher: Sha256,
}

impl<R: Read> Sha256TeeReader<R> {
    pub(crate) fn new(inner: R) -> Self {
        Self {
            inner,
            hasher: Sha256::new(),
        }
    }

    pub(crate) fn finalize_hex(self) -> String {
        hex::encode(self.hasher.finalize())
    }
}

impl<R: Read> Read for Sha256TeeReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        if n > 0 {
            self.hasher.update(&buf[..n]);
        }
        Ok(n)
    }
}

pub(crate) fn is_manifest_verified_cache_file(rel: &str) -> bool {
    let lower = rel.to_ascii_lowercase();
    lower == "gfl-cache-manifest.json" || lower.starts_with("direct/")
}

/// Zero-I/O manifest planner that determines exact critical ISO / GFLCACHE paths up-front,
/// computes exact serialized byte size via fixed 64-hex placeholders, and collects real digests
/// on the fly via [`Sha256TeeReader`] while partitions are written once.
pub(crate) struct FlashDigestManifestPlan {
    distro_id: String,
    adapter_id: String,
    layout: UsbLayout,
    has_offline_cache: bool,
    esp_efi_boot_grub_sha256: Option<String>,
    /// Lowercase ISO paths that `populate_inner` must tee-hash while streaming.
    critical_iso_paths_lower: BTreeSet<String>,
    /// Verified file digests (`verified_files`); populated incrementally during streaming writes.
    pub(crate) verified_files: BTreeMap<String, String>,
    /// Exact serialized length of the finalized pretty-printed `FlashDigestManifest` JSON.
    expected_json_bytes: u64,
}

impl FlashDigestManifestPlan {
    pub(crate) fn build(
        analysis: &IsoAnalysis,
        entries: &[IsoEntry],
        payload: &GeneratedPayload,
        layout: UsbLayout,
        best_grub_source: Option<&str>,
        grub_plan: &[GrubTargetPlan],
        cache_entries: Option<&[(String, PathBuf, u64)]>,
    ) -> Result<Self, UsbError> {
        let grub_outputs = render_grub_outputs(analysis, payload, best_grub_source, grub_plan);
        let dual_mirrors_efi_boot_grub = layout == UsbLayout::DualEspIso9660
            && !grub_outputs.is_empty()
            && !grub_outputs
                .iter()
                .any(|(p, _)| p.eq_ignore_ascii_case("EFI/BOOT/grub.cfg"));
        let mut grub_targets_lower: BTreeSet<String> = payload
            .boot_menu
            .grub_cfg_paths
            .iter()
            .map(|p| p.to_ascii_lowercase())
            .chain(grub_outputs.iter().map(|(p, _)| p.to_ascii_lowercase()))
            .collect();
        if dual_mirrors_efi_boot_grub {
            grub_targets_lower.insert("efi/boot/grub.cfg".to_string());
        }
        let overlay_lower: BTreeSet<String> = payload
            .overlay_files
            .iter()
            .map(|f| f.path.to_ascii_lowercase())
            .collect();

        let mut boot_paths_lower = BTreeSet::new();
        for raw in [
            payload.boot_menu.default_kernel.as_str(),
            payload.boot_menu.default_initrd.as_str(),
        ] {
            let rel = strip_grub_device_prefix(raw);
            if !rel.is_empty() {
                boot_paths_lower.insert(rel.to_ascii_lowercase());
            }
        }
        for entry in &payload.boot_menu.entries {
            if let Some(ref k) = entry.kernel_override {
                let rel = strip_grub_device_prefix(k);
                if !rel.is_empty() {
                    boot_paths_lower.insert(rel.to_ascii_lowercase());
                }
            }
            if let Some(ref i) = entry.initrd_override {
                let rel = strip_grub_device_prefix(i);
                if !rel.is_empty() {
                    boot_paths_lower.insert(rel.to_ascii_lowercase());
                }
            }
        }

        const PLACEHOLDER_SHA256: &str =
            "0000000000000000000000000000000000000000000000000000000000000000";

        let mut critical_iso_paths_lower = BTreeSet::new();
        let mut skeleton_files = BTreeMap::new();
        let mut verified_files = BTreeMap::new();

        // 1. Critical ISO entries: register in skeleton only (stream-hashed during `populate`).
        for e in entries.iter().filter(|e| !e.is_dir) {
            let lower = e.path.to_ascii_lowercase();
            if is_critical_iso_payload_file(&lower, &boot_paths_lower)
                && !grub_targets_lower.contains(&lower)
                && !overlay_lower.contains(&lower)
            {
                critical_iso_paths_lower.insert(lower);
                skeleton_files.insert(e.path.clone(), PLACEHOLDER_SHA256.to_string());
            }
        }

        // 2. In-memory overlay files (fast, zero disk I/O).
        for f in &payload.overlay_files {
            if f.path.eq_ignore_ascii_case(FLASH_MANIFEST_PATH) {
                continue;
            }
            let digest = hex::encode(Sha256::digest(&f.contents));
            skeleton_files.insert(f.path.clone(), digest.clone());
            verified_files.insert(f.path.clone(), digest);
        }

        // 3. In-memory rendered GRUB configs (fast, zero disk I/O).
        for (path, rendered) in &grub_outputs {
            let digest = hex::encode(Sha256::digest(rendered.as_bytes()));
            skeleton_files.insert(path.clone(), digest.clone());
            verified_files.insert(path.clone(), digest);
        }
        let esp_efi_boot_grub_sha256 = if dual_mirrors_efi_boot_grub {
            grub_outputs
                .first()
                .map(|(_, first_rendered)| hex::encode(Sha256::digest(first_rendered.as_bytes())))
        } else {
            None
        };

        // 4. GFLCACHE entries: register in skeleton only (stream-hashed while writing GFLCACHE).
        if let Some(c_entries) = cache_entries {
            for (rel, _, _) in c_entries {
                if is_manifest_verified_cache_file(rel) {
                    skeleton_files
                        .insert(format!("GFLCACHE/{rel}"), PLACEHOLDER_SHA256.to_string());
                }
            }
        }

        let has_offline_cache = cache_entries.is_some();
        let skeleton_manifest = FlashDigestManifest {
            schema_version: 1,
            distro_id: payload.distro_id.clone(),
            adapter_id: payload.adapter_id.clone(),
            layout,
            has_offline_cache,
            verified_files: skeleton_files,
            esp_efi_boot_grub_sha256: esp_efi_boot_grub_sha256.clone(),
        };
        let expected_json_bytes = serde_json::to_vec_pretty(&skeleton_manifest)
            .map_err(|e| UsbError::Layout(format!("failed to size flash manifest: {e}")))?
            .len() as u64;

        Ok(Self {
            distro_id: payload.distro_id.clone(),
            adapter_id: payload.adapter_id.clone(),
            layout,
            has_offline_cache,
            esp_efi_boot_grub_sha256,
            critical_iso_paths_lower,
            verified_files,
            expected_json_bytes,
        })
    }

    pub(crate) fn expected_json_bytes(&self) -> u64 {
        self.expected_json_bytes
    }

    pub(crate) fn should_hash_iso_entry(&self, iso_rel_path: &str) -> bool {
        self.critical_iso_paths_lower
            .contains(&iso_rel_path.to_ascii_lowercase())
    }

    pub(crate) fn record_digest(&mut self, path: &str, sha256_hex: String) {
        self.verified_files.insert(path.to_string(), sha256_hex);
    }

    pub(crate) fn finish(self) -> Result<FlashDigestManifest, UsbError> {
        let recorded_lower: BTreeSet<String> = self
            .verified_files
            .keys()
            .map(|k| k.to_ascii_lowercase())
            .collect();
        for req in &self.critical_iso_paths_lower {
            if !recorded_lower.contains(req) {
                return Err(UsbError::Layout(format!(
                    "internal error: critical ISO file `{req}` was not hashed during flash"
                )));
            }
        }
        Ok(FlashDigestManifest {
            schema_version: 1,
            distro_id: self.distro_id,
            adapter_id: self.adapter_id,
            layout: self.layout,
            has_offline_cache: self.has_offline_cache,
            verified_files: self.verified_files,
            esp_efi_boot_grub_sha256: self.esp_efi_boot_grub_sha256,
        })
    }
}

/// Read-only `PartitionSlice` adapter satisfying `fatfs::ReadWriteSeek` (`Read + Write + Seek`)
/// while rejecting any write attempt (`PermissionDenied`) and treating `flush()` on clean unmounts
/// as a no-op so `verify_usb_image` only requires `T: Read + Seek`.
pub(crate) struct ReadOnlyFatSlice<T> {
    slice: PartitionSlice<T>,
}

impl<T> ReadOnlyFatSlice<T> {
    pub fn new(inner: T, start: u64, len: u64) -> Self {
        Self {
            slice: PartitionSlice::new(inner, start, len),
        }
    }
}

impl<T: Read + Seek> Read for ReadOnlyFatSlice<T> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.slice.read(buf)
    }
}

impl<T> Seek for ReadOnlyFatSlice<T> {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.slice.seek(pos)
    }
}

impl<T> Write for ReadOnlyFatSlice<T> {
    fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "read-only FAT verification slice",
        ))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

const READ_CACHE_SLOTS: usize = 4;
const READ_CACHE_WINDOW_BYTES: usize = 1024 * 1024;

struct ReadCacheSlot {
    start: u64,
    len: usize,
    tick: u64,
    buf: crate::target::AlignedBuf4K,
}

/// Sector-aligned read-only wrapper with a small multi-slot LRU cache so [`verify_usb_image`] and
/// `verify_linux_togo_device` work transparently on both regular image files and raw physical disk
/// handles without thrashing between the FAT table and data clusters during large file readback.
pub(crate) struct AlignedReadDevice<'a, T: Read + Seek> {
    inner: &'a mut T,
    device_len: u64,
    align: usize,
    pos: u64,
    tick: u64,
    slots: Vec<ReadCacheSlot>,
}

impl<'a, T: Read + Seek> AlignedReadDevice<'a, T> {
    pub(crate) fn with_align(
        inner: &'a mut T,
        device_len: u64,
        sector_align: usize,
    ) -> Result<Self, UsbError> {
        let align = sector_align.max(512);
        if !align.is_power_of_two() {
            return Err(UsbError::Io(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("sector_align ({sector_align}) must be a power of two"),
            )));
        }
        let usable_len = (device_len / gpt::LBA) * gpt::LBA;
        let win_cap = READ_CACHE_WINDOW_BYTES.max(align);
        let slots = (0..READ_CACHE_SLOTS)
            .map(|_| ReadCacheSlot {
                start: 0,
                len: 0,
                tick: 0,
                buf: crate::target::AlignedBuf4K::zeroed(win_cap),
            })
            .collect();
        Ok(Self {
            inner,
            device_len: usable_len,
            align,
            pos: 0,
            tick: 0,
            slots,
        })
    }
}

impl<T: Read + Seek> Read for AlignedReadDevice<'_, T> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() || self.pos >= self.device_len {
            return Ok(0);
        }
        let max_want = (out.len() as u64).min(self.device_len - self.pos) as usize;
        let mut rem = &mut out[..max_want];
        let align_u64 = self.align as u64;

        while !rem.is_empty() {
            if let Some(hit_idx) = self
                .slots
                .iter()
                .position(|s| s.len > 0 && self.pos >= s.start && self.pos < s.start + s.len as u64)
            {
                self.tick = self.tick.wrapping_add(1);
                let slot = &mut self.slots[hit_idx];
                slot.tick = self.tick;
                let off = (self.pos - slot.start) as usize;
                let n = rem.len().min(slot.len - off);
                rem[..n].copy_from_slice(&slot.buf[off..off + n]);
                self.pos += n as u64;
                rem = &mut rem[n..];
                continue;
            }

            let victim_idx = self
                .slots
                .iter()
                .enumerate()
                .min_by_key(|(_, s)| if s.len == 0 { 0 } else { s.tick })
                .map(|(i, _)| i)
                .unwrap_or(0);
            let slot_cap = self.slots[victim_idx].buf.len();

            let block_off = (self.pos / align_u64) * align_u64;
            let avail_from_block = self.device_len.saturating_sub(block_off);
            let want_window = (slot_cap as u64).min(avail_from_block) as usize;
            let aligned_window = if want_window >= self.align {
                (want_window / self.align) * self.align
            } else {
                (want_window / (gpt::LBA as usize)) * (gpt::LBA as usize)
            };
            if aligned_window == 0 {
                break;
            }
            self.inner.seek(SeekFrom::Start(block_off))?;
            let slot = &mut self.slots[victim_idx];
            // Invalidate victim slot before overwriting `slot.buf` so a mid-read I/O error
            // can never leave `slot.start`/`slot.len` pointing at partially clobbered bytes.
            slot.len = 0;
            let mut filled = 0usize;
            while filled < aligned_window {
                match self.inner.read(&mut slot.buf[filled..aligned_window]) {
                    Ok(0) => break,
                    Ok(n) => filled += n,
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(e) => return Err(e),
                }
            }
            if filled == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "unexpected EOF reading USB block device",
                ));
            }
            self.tick = self.tick.wrapping_add(1);
            slot.start = block_off;
            slot.len = filled;
            slot.tick = self.tick;

            let in_block = (self.pos - block_off) as usize;
            if in_block >= slot.len {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "short read on USB block device",
                ));
            }
            let n = rem.len().min(slot.len - in_block);
            rem[..n].copy_from_slice(&slot.buf[in_block..in_block + n]);
            self.pos += n as u64;
            rem = &mut rem[n..];
        }
        Ok(max_want - rem.len())
    }
}

impl<T: Read + Seek> Seek for AlignedReadDevice<'_, T> {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        let next = match pos {
            SeekFrom::Start(o) => o as i128,
            SeekFrom::End(o) => self.device_len as i128 + o as i128,
            SeekFrom::Current(o) => self.pos as i128 + o as i128,
        };
        if next < 0 || next > self.device_len as i128 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "seek outside USB device bounds",
            ));
        }
        self.pos = next as u64;
        Ok(self.pos)
    }
}

fn is_os_automount_noise(name: &str) -> bool {
    name.eq_ignore_ascii_case("System Volume Information")
        || name.eq_ignore_ascii_case(".Spotlight-V100")
        || name.eq_ignore_ascii_case(".fseventsd")
        || name.eq_ignore_ascii_case(".Trashes")
        || name.starts_with("._")
}

/// Walk root entries of a mounted FAT32 filesystem (ignoring Windows/macOS auto-mount metadata
/// folders) to confirm directory cluster chains are readable and free of structural corruption.
pub(crate) fn sanity_walk_fat_root<T: fatfs::ReadWriteSeek>(
    fs: &fatfs::FileSystem<T>,
) -> Result<(), UsbError> {
    for item in fs.root_dir().iter() {
        let entry = item?;
        let name = entry.file_name();
        if name == "." || name == ".." || is_os_automount_noise(&name) {
            continue;
        }
        if entry.is_dir() {
            for sub in entry.to_dir().iter() {
                let _ = sub?;
            }
        }
    }
    Ok(())
}

fn verify_fat_file_digest<T: fatfs::ReadWriteSeek>(
    fs: &fatfs::FileSystem<T>,
    rel_path: &str,
    expected_sha256: &str,
    part_label: &str,
) -> Result<(), UsbError> {
    let clean = rel_path.trim_start_matches('/');
    let mut f = fs.root_dir().open_file(clean).map_err(|e| {
        UsbError::Layout(format!(
            "missing or unreadable file `{clean}` on `{part_label}` partition: {e}"
        ))
    })?;
    let actual = sha256_hex_reader(&mut f).map_err(|e| {
        UsbError::Layout(format!(
            "I/O error hashing `{clean}` on `{part_label}` partition: {e}"
        ))
    })?;
    if !actual.eq_ignore_ascii_case(expected_sha256) {
        return Err(UsbError::Layout(format!(
            "SHA-256 mismatch for `{clean}` on `{part_label}`: expected {}, got {actual}",
            expected_sha256.to_ascii_lowercase()
        )));
    }
    Ok(())
}

struct IsoVerifyExtentPlan<'a> {
    clean_path: &'a str,
    expected_sha256: &'a str,
    total_size: u64,
    extents: Vec<(u64, u64)>,
}

/// Stream-hash every extent of an ISO 9660 file directly from `reader` in 256 KiB chunks so even
/// multi-GiB `squashfs.img` files verify in constant memory without loading the whole file.
fn verify_iso_extents_streaming<R: Read + Seek>(
    reader: &mut R,
    part_offset: u64,
    part_len: u64,
    plan: &IsoVerifyExtentPlan<'_>,
    buf: &mut [u8],
) -> Result<(), UsbError> {
    let mut hasher = Sha256::new();
    let mut hashed_total = 0u64;
    for &(ext_off, ext_len) in &plan.extents {
        let ext_end = ext_off.checked_add(ext_len).ok_or_else(|| {
            UsbError::NotAnIso(format!(
                "extent offset overflow for ISO file `{}`",
                plan.clean_path
            ))
        })?;
        if ext_end > part_len {
            return Err(UsbError::Layout(format!(
                "ISO file `{}` extent ({ext_off}..{ext_end}) exceeds partition length ({part_len})",
                plan.clean_path
            )));
        }
        reader.seek(SeekFrom::Start(part_offset + ext_off))?;
        let mut remaining = ext_len;
        while remaining > 0 {
            let want = remaining.min(buf.len() as u64) as usize;
            let n = reader.read(&mut buf[..want])?;
            if n == 0 {
                return Err(UsbError::Layout(format!(
                    "truncated ISO file `{}` ({hashed_total} of {} bytes)",
                    plan.clean_path, plan.total_size
                )));
            }
            hasher.update(&buf[..n]);
            remaining -= n as u64;
            hashed_total += n as u64;
        }
    }
    if hashed_total != plan.total_size {
        return Err(UsbError::Layout(format!(
            "truncated ISO file `{}` ({hashed_total} of {} bytes)",
            plan.clean_path, plan.total_size
        )));
    }
    let actual = hex::encode(hasher.finalize());
    if !actual.eq_ignore_ascii_case(plan.expected_sha256) {
        return Err(UsbError::Layout(format!(
            "SHA-256 mismatch for `{}` on `GOFORLINUX` ISO 9660 partition: expected {}, got {actual}",
            plan.clean_path,
            plan.expected_sha256.to_ascii_lowercase()
        )));
    }
    Ok(())
}

/// Post-flash cryptographic USB / disk-image verifier:
/// 1. Validates Protective MBR + Primary & Backup GPT headers and partition entry array CRC-32s.
/// 2. Reads `/gfl/flash-manifest.json` from `SingleFat32` Partition 1 (`fatfs`) or
///    `DualEspIso9660` Partition 2 (`hadris_iso`).
/// 3. Stream-hashes every listed file across Partition 1 (`FAT32`), Partition 2 (`ISO 9660` if dual,
///    streaming extent-by-extent in constant RAM), and `GFLCACHE` (`FAT32` if `has_offline_cache`),
///    ignoring OS auto-mount noise (`System Volume Information`, `.Spotlight-V100`, `.fseventsd`,
///    `.Trashes`).
pub fn verify_usb_image<T: Read + Seek>(
    device: &mut T,
    device_len: u64,
) -> Result<UsbVerifyReport, UsbError> {
    verify_usb_image_aligned(device, device_len, 4096)
}

/// Same as [`verify_usb_image`], with an explicit physical I/O `sector_align` (e.g. from
/// `RawUsbDevice.sector_align`) so 512e drives with non-4K-multiple sector counts and USB bridges
/// with `> 4 KiB` transfer granularity verify cleanly without seek/length misalignment.
pub fn verify_usb_image_aligned<T: Read + Seek>(
    device: &mut T,
    device_len: u64,
    sector_align: usize,
) -> Result<UsbVerifyReport, UsbError> {
    let usable_len = (device_len / gpt::LBA) * gpt::LBA;
    let mut reader = AlignedReadDevice::with_align(device, usable_len, sector_align)?;
    let parts = gpt::verify_gpt(&mut reader, usable_len)
        .map_err(|e| UsbError::Layout(format!("GPT verification failed: {e}")))?;
    if parts.is_empty() {
        return Err(UsbError::Layout(
            "GPT partition table contains zero partitions".into(),
        ));
    }

    let is_dual = parts.len() >= 2
        && (parts[0].name.eq_ignore_ascii_case(DUAL_ESP_LABEL)
            || parts[0].type_guid == gpt::guid_bytes(gpt::EFI_SYSTEM)
            || parts[1].type_guid == gpt::guid_bytes(gpt::LINUX_FILESYSTEM_DATA));

    const MAX_FLASH_MANIFEST_BYTES: u64 = 4 * 1024 * 1024;
    let manifest: FlashDigestManifest = if is_dual {
        let iso = hadris_iso::read::IsoImage::open(PartitionSlice::new(
            &mut reader,
            parts[1].byte_offset(),
            parts[1].byte_len(),
        ))
        .map_err(|e| UsbError::NotAnIso(format!("Partition 2 ISO 9660 mount failed: {e:?}")))?;
        let entry = iso
            .find_path(FLASH_MANIFEST_PATH)
            .map_err(|e| UsbError::NotAnIso(format!("{e:?}")))?
            .ok_or_else(|| {
                UsbError::Layout(format!(
                    "missing `/{FLASH_MANIFEST_PATH}` on Partition 2 (`GOFORLINUX`)"
                ))
            })?;
        if entry.total_size() > MAX_FLASH_MANIFEST_BYTES {
            return Err(UsbError::Layout(format!(
                "`/{FLASH_MANIFEST_PATH}` exceeds 4 MiB safety cap ({} bytes)",
                entry.total_size()
            )));
        }
        let raw = iso
            .read_file(&entry)
            .map_err(|e| UsbError::NotAnIso(format!("{e:?}")))?;
        serde_json::from_slice(&raw)
            .map_err(|e| UsbError::Layout(format!("invalid `{FLASH_MANIFEST_PATH}` JSON: {e}")))?
    } else {
        let fs = fatfs::FileSystem::new(
            ReadOnlyFatSlice::new(&mut reader, parts[0].byte_offset(), parts[0].byte_len()),
            fatfs::FsOptions::new(),
        )
        .map_err(|e| UsbError::Layout(format!("Partition 1 FAT32 mount failed: {e}")))?;
        let mut raw = Vec::new();
        fs.root_dir()
            .open_file(FLASH_MANIFEST_PATH)
            .map_err(|e| {
                UsbError::Layout(format!(
                    "missing `/{FLASH_MANIFEST_PATH}` on Partition 1 (`GOFORLINUX`): {e}"
                ))
            })?
            .take(MAX_FLASH_MANIFEST_BYTES + 1)
            .read_to_end(&mut raw)?;
        if raw.len() as u64 > MAX_FLASH_MANIFEST_BYTES {
            return Err(UsbError::Layout(format!(
                "`/{FLASH_MANIFEST_PATH}` exceeds 4 MiB safety cap"
            )));
        }
        serde_json::from_slice(&raw)
            .map_err(|e| UsbError::Layout(format!("invalid `{FLASH_MANIFEST_PATH}` JSON: {e}")))?
    };

    if manifest.schema_version != 1 {
        return Err(UsbError::Layout(format!(
            "unsupported flash manifest schema_version {}",
            manifest.schema_version
        )));
    }
    if manifest.verified_files.is_empty() {
        return Err(UsbError::Layout(
            "flash manifest `verified_files` is empty".into(),
        ));
    }
    let expected_layout = if is_dual {
        UsbLayout::DualEspIso9660
    } else {
        UsbLayout::SingleFat32
    };
    if manifest.layout != expected_layout {
        return Err(UsbError::Layout(format!(
            "flash manifest layout {:?} does not match GPT partition layout {:?}",
            manifest.layout, expected_layout
        )));
    }

    let mut main_entries: Vec<(&str, &str)> = Vec::new();
    let mut cache_entries: Vec<(&str, &str)> = Vec::new();
    for (k, v) in &manifest.verified_files {
        if let Some(rel) = k.strip_prefix("GFLCACHE/") {
            cache_entries.push((rel, v.as_str()));
        } else {
            main_entries.push((k.as_str(), v.as_str()));
        }
    }

    match manifest.layout {
        UsbLayout::SingleFat32 => {
            let fs = fatfs::FileSystem::new(
                ReadOnlyFatSlice::new(&mut reader, parts[0].byte_offset(), parts[0].byte_len()),
                fatfs::FsOptions::new(),
            )?;
            sanity_walk_fat_root(&fs)?;
            for (rel, exp_sha) in &main_entries {
                verify_fat_file_digest(&fs, rel, exp_sha, VOLUME_LABEL)?;
            }
        }
        UsbLayout::DualEspIso9660 => {
            // 1. Resolve extents on Partition 2 (`GOFORLINUX` ISO 9660 Level 3 + Rock Ridge), then
            //    drop `IsoImage` and stream-hash every extent in constant memory!
            let p2_off = parts[1].byte_offset();
            let p2_len = parts[1].byte_len();
            let plans: Vec<IsoVerifyExtentPlan<'_>> = {
                let iso = hadris_iso::read::IsoImage::open(PartitionSlice::new(
                    &mut reader,
                    p2_off,
                    p2_len,
                ))
                .map_err(|e| UsbError::NotAnIso(format!("{e:?}")))?;
                let mut out = Vec::with_capacity(main_entries.len());
                for &(rel, exp_sha) in &main_entries {
                    let clean = rel.trim_start_matches('/');
                    let entry = iso
                        .find_path(clean)
                        .map_err(|e| {
                            UsbError::NotAnIso(format!(
                                "corrupt ISO 9660 directory reading `{clean}`: {e:?}"
                            ))
                        })?
                        .ok_or_else(|| {
                            UsbError::Layout(format!(
                                "missing file `{clean}` on `GOFORLINUX` ISO 9660 partition"
                            ))
                        })?;
                    let extents = entry
                        .extents()
                        .map(|e| (e.sector.0 as u64 * ISO_SECTOR, u64::from(e.length)))
                        .collect();
                    out.push(IsoVerifyExtentPlan {
                        clean_path: clean,
                        expected_sha256: exp_sha,
                        total_size: entry.total_size(),
                        extents,
                    });
                }
                out
            };
            let mut stream_buf = vec![0u8; 256 * 1024];
            for plan in &plans {
                verify_iso_extents_streaming(&mut reader, p2_off, p2_len, plan, &mut stream_buf)?;
            }

            // 2. Verify Partition 1 (`GFLBOOT` FAT32 ESP) for all UEFI bootloaders, rendered GRUB
            //    configs, `gfl/README.txt`, and `gfl/intent.redacted.json` mirrored onto the ESP.
            {
                let esp_fs = fatfs::FileSystem::new(
                    ReadOnlyFatSlice::new(&mut reader, parts[0].byte_offset(), parts[0].byte_len()),
                    fatfs::FsOptions::new(),
                )?;
                sanity_walk_fat_root(&esp_fs)?;
                let mut first_grub_digest: Option<&str> = None;
                let mut saw_efi_boot_grub = false;
                for (rel, exp_sha) in &main_entries {
                    let lower = rel.to_ascii_lowercase();
                    let is_grub = lower.ends_with("/grub.cfg") || lower == "grub.cfg";
                    if is_grub && first_grub_digest.is_none() {
                        first_grub_digest = Some(*exp_sha);
                    }
                    if lower == "efi/boot/grub.cfg" {
                        saw_efi_boot_grub = true;
                    }
                    let mirrored_on_esp = lower.starts_with("efi/")
                        || is_grub
                        || lower == "gfl/readme.txt"
                        || lower == "gfl/intent.redacted.json";
                    if mirrored_on_esp {
                        verify_fat_file_digest(&esp_fs, rel, exp_sha, DUAL_ESP_LABEL)?;
                    }
                }
                if !saw_efi_boot_grub
                    && let Some(exp_grub_sha) = manifest
                        .esp_efi_boot_grub_sha256
                        .as_deref()
                        .or(first_grub_digest)
                {
                    verify_fat_file_digest(
                        &esp_fs,
                        "EFI/BOOT/grub.cfg",
                        exp_grub_sha,
                        DUAL_ESP_LABEL,
                    )?;
                }
            }
        }
    }

    if manifest.has_offline_cache || !cache_entries.is_empty() {
        let cache_idx = match manifest.layout {
            UsbLayout::SingleFat32 => 1,
            UsbLayout::DualEspIso9660 => 2,
        };
        let cache_part = parts.get(cache_idx).ok_or_else(|| {
            UsbError::Layout(format!(
                "expected `{OFFLINE_CACHE_LABEL}` partition at GPT slot {} is missing",
                cache_idx + 1
            ))
        })?;
        if !cache_part.name.eq_ignore_ascii_case(OFFLINE_CACHE_LABEL) {
            return Err(UsbError::Layout(format!(
                "GPT partition {} has name `{}` (expected `{OFFLINE_CACHE_LABEL}`)",
                cache_idx + 1,
                cache_part.name
            )));
        }
        let cache_fs = fatfs::FileSystem::new(
            ReadOnlyFatSlice::new(&mut reader, cache_part.byte_offset(), cache_part.byte_len()),
            fatfs::FsOptions::new(),
        )?;
        sanity_walk_fat_root(&cache_fs)?;
        for (rel, exp_sha) in &cache_entries {
            verify_fat_file_digest(&cache_fs, rel, exp_sha, OFFLINE_CACHE_LABEL)?;
        }
    }

    Ok(UsbVerifyReport {
        layout: manifest.layout,
        distro_id: manifest.distro_id,
        adapter_id: manifest.adapter_id,
        has_offline_cache: manifest.has_offline_cache,
        verified_files_count: manifest.verified_files.len(),
        gpt_valid: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Fat32Builder;
    use crate::target::TargetFs;

    struct CountingReader {
        data: Vec<u8>,
        pos: u64,
        read_calls: usize,
        bytes_read: u64,
    }

    impl Seek for CountingReader {
        fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
            let next = match pos {
                SeekFrom::Start(o) => o as i128,
                SeekFrom::End(o) => self.data.len() as i128 + o as i128,
                SeekFrom::Current(o) => self.pos as i128 + o as i128,
            };
            self.pos = next.clamp(0, self.data.len() as i128) as u64;
            Ok(self.pos)
        }
    }

    impl Read for CountingReader {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let start = self.pos as usize;
            let n = buf.len().min(self.data.len().saturating_sub(start));
            buf[..n].copy_from_slice(&self.data[start..start + n]);
            self.pos += n as u64;
            self.read_calls += 1;
            self.bytes_read += n as u64;
            Ok(n)
        }
    }

    #[test]
    fn aligned_read_device_avoids_fat_vs_data_cache_thrashing() {
        // Regression ratchet: verifying a multi-MiB file on FAT32 with `fatfs` bounces between
        // FAT table and data clusters on every cluster boundary. With a multi-slot LRU cache,
        // total bytes read from the raw USB device must remain ~1x the file size (never 16x!).
        let vol_bytes = 40 * 1024 * 1024u64;
        let mut img = vec![0u8; vol_bytes as usize];
        let payload = vec![0x3Cu8; 4 * 1024 * 1024]; // 4 MiB (8,192 clusters @ 512 B/cluster)
        let expected_sha = hex::encode(Sha256::digest(&payload));
        {
            let mut cur = io::Cursor::new(&mut img);
            let mut b = Fat32Builder::new(&mut cur, 0, vol_bytes, "VERIFY", "seed").unwrap();
            b.create_dir_all("LiveOS").unwrap();
            b.write_file(
                "LiveOS/squashfs.img",
                &mut payload.as_slice(),
                payload.len() as u64,
            )
            .unwrap();
            b.finish().unwrap();
        }

        let mut raw = CountingReader {
            data: img,
            pos: 0,
            read_calls: 0,
            bytes_read: 0,
        };
        {
            let mut reader = AlignedReadDevice::with_align(&mut raw, vol_bytes, 4096).unwrap();
            let fs = fatfs::FileSystem::new(
                ReadOnlyFatSlice::new(&mut reader, 0, vol_bytes),
                fatfs::FsOptions::new(),
            )
            .unwrap();
            verify_fat_file_digest(&fs, "LiveOS/squashfs.img", &expected_sha, "VERIFY").unwrap();
        }
        assert!(
            raw.bytes_read <= 8 * 1024 * 1024,
            "expected <= 8 MiB raw reads for 4 MiB FAT32 file (zero FAT/data thrash), got {} MiB in {} calls",
            raw.bytes_read / (1024 * 1024),
            raw.read_calls
        );
    }

    #[test]
    fn aligned_read_device_invalidates_victim_slot_on_partial_read_error() {
        struct FlakyReader {
            data: Vec<u8>,
            pos: u64,
            fail_after_bytes: Option<usize>,
        }
        impl Seek for FlakyReader {
            fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
                let next = match pos {
                    SeekFrom::Start(o) => o as i128,
                    SeekFrom::End(o) => self.data.len() as i128 + o as i128,
                    SeekFrom::Current(o) => self.pos as i128 + o as i128,
                };
                self.pos = next.clamp(0, self.data.len() as i128) as u64;
                Ok(self.pos)
            }
        }
        impl Read for FlakyReader {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                if let Some(limit) = self.fail_after_bytes.take() {
                    let n = limit
                        .min(buf.len())
                        .min(self.data.len() - self.pos as usize);
                    buf[..n].copy_from_slice(&self.data[self.pos as usize..self.pos as usize + n]);
                    self.pos += n as u64;
                    if n > 0 {
                        // Next read inside the same refill loop will fail after partial clobber.
                        self.fail_after_bytes = Some(0);
                        return Ok(n);
                    }
                    return Err(io::Error::other("simulated transient read error"));
                }
                let start = self.pos as usize;
                let n = buf.len().min(self.data.len().saturating_sub(start));
                buf[..n].copy_from_slice(&self.data[start..start + n]);
                self.pos += n as u64;
                Ok(n)
            }
        }

        // 5 distinct 1 MiB windows so the 5th read evicts slot 0.
        let mut data = vec![0u8; 5 * READ_CACHE_WINDOW_BYTES];
        for i in 0..5u8 {
            let off = (i as usize) * READ_CACHE_WINDOW_BYTES;
            data[off..off + READ_CACHE_WINDOW_BYTES].fill(0x10 + i);
        }
        let mut raw = FlakyReader {
            data,
            pos: 0,
            fail_after_bytes: None,
        };
        let dev_len = raw.data.len() as u64;
        let mut reader = AlignedReadDevice::with_align(&mut raw, dev_len, 4096).unwrap();
        let mut b = [0u8; 4096];

        // Fill all 4 LRU slots with windows 0..4.
        for i in 0..4u64 {
            reader
                .seek(SeekFrom::Start(i * READ_CACHE_WINDOW_BYTES as u64))
                .unwrap();
            reader.read_exact(&mut b).unwrap();
            assert!(b.iter().all(|&x| x == 0x10 + i as u8));
        }

        // Inject a partial-then-error refill while reading window 4 (evicting slot 0).
        reader.inner.fail_after_bytes = Some(4096);
        reader
            .seek(SeekFrom::Start(4 * READ_CACHE_WINDOW_BYTES as u64))
            .unwrap();
        assert!(reader.read(&mut b).is_err());

        // Seeking back to window 0 MUST re-read window 0 (0x10), never returning clobbered 0x14 bytes!
        reader.seek(SeekFrom::Start(0)).unwrap();
        reader.read_exact(&mut b).unwrap();
        assert!(
            b.iter().all(|&x| x == 0x10),
            "victim slot served corrupted bytes after failed refill: first byte = {:#x}",
            b[0]
        );
    }
}
