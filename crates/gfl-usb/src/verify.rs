//! Post-flash cryptographic verification (`FlashDigestManifest`, full raw ISO SHA-256 on `P2`,
//! and FAT32 read-back checks on `P1` / `P3`).

use std::collections::BTreeMap;
use std::io::{self, Read, Seek, SeekFrom, Write};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{FLASH_MANIFEST_PATH, OFFLINE_CACHE_LABEL, UsbError, UsbLayout, WriteProgress, gpt};

/// Embedded cryptographic post-flash verification manifest (`P1:/gfl/flash-manifest.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlashDigestManifest {
    pub schema_version: u32,
    pub distro_id: String,
    pub adapter_id: String,
    pub layout: UsbLayout,
    pub iso_size_bytes: u64,
    pub iso_sha256: String,
    pub has_offline_cache: bool,
    /// Verified GPT Disk GUID for [`UsbLayout::Gpt4LinuxToGo`] portable drives.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub l2g_disk_guid: Option<String>,
    /// Verified SHA-256 digests for `P1 (CIDATA)` boot/seed/payload files and `P3 (GFL_VAULT)`
    /// cache manifests (`GFL_VAULT/...`).
    pub verified_files: BTreeMap<String, String>,
}

/// Result returned by [`verify_usb_image`] after validating Primary & Backup GPT CRC-32s,
/// `P1` critical boot/payload digests, and the full untouched `P2` raw ISO SHA-256.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsbVerifyReport {
    pub layout: UsbLayout,
    pub distro_id: String,
    pub adapter_id: String,
    pub has_offline_cache: bool,
    pub verified_files_count: usize,
    pub iso_sha256: String,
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

pub fn sha256_reader_with_progress(
    r: &mut dyn Read,
    total_hint: u64,
    label: &str,
    progress: &mut dyn FnMut(WriteProgress),
) -> io::Result<String> {
    sha256_reader_with_progress_cancellable(r, total_hint, label, None, progress)
}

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
    lower == "gfl-cache-manifest.json" || lower.ends_with(".sqfs")
}

/// Default 1 MiB read-ahead window for [`AlignedReadDevice`] (cuts 6.48 GB ISO verification
/// from ~1.66M 4 KiB syscalls down to ~6,500 1 MiB aligned bursts!).
const DEFAULT_VERIFY_WINDOW_BYTES: usize = 1024 * 1024;

/// 4096-byte aligned page unit so `AlignedReadDevice::block_buf` satisfies Windows
/// `FILE_FLAG_NO_BUFFERING` and Linux `O_DIRECT` buffer-alignment requirements.
#[repr(C, align(4096))]
#[derive(Clone, Copy)]
struct AlignedPage4K([u8; 4096]);

/// Read-only sector-aligned adapter with a 1 MiB 4K-aligned read-ahead window so unaligned
/// `fatfs` and sequential SHA-256 reads succeed rapidly on raw Windows/macOS/Linux block devices
/// requiring 512B/4096B aligned reads (`FILE_FLAG_NO_BUFFERING` / `O_DIRECT`).
pub(crate) struct AlignedReadDevice<R> {
    inner: R,
    pos: u64,
    total_len: u64,
    device_len: u64,
    align: usize,
    window_size: usize,
    cached_window: Option<u64>,
    block_buf: Vec<AlignedPage4K>,
}

impl<R: Read + Seek> AlignedReadDevice<R> {
    pub(crate) fn new(inner: R, total_len: u64, align: usize) -> io::Result<Self> {
        Self::with_device_len(inner, total_len, total_len, align)
    }

    pub(crate) fn with_device_len(
        inner: R,
        total_len: u64,
        device_len: u64,
        align: usize,
    ) -> io::Result<Self> {
        let align = align.max(4096);
        if !align.is_power_of_two() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("sector_align ({align}) must be a power of two"),
            ));
        }
        let window_size = DEFAULT_VERIFY_WINDOW_BYTES.max(align);
        let pages = window_size / 4096;
        Ok(Self {
            inner,
            pos: 0,
            total_len,
            device_len: device_len.max(total_len),
            align,
            window_size,
            cached_window: None,
            block_buf: vec![AlignedPage4K([0u8; 4096]); pages],
        })
    }

    fn buf_as_slice(&self) -> &[u8] {
        // SAFETY: `AlignedPage4K` is `#[repr(C, align(4096))]` wrapping `[u8; 4096]` with no padding.
        unsafe {
            std::slice::from_raw_parts(self.block_buf.as_ptr().cast::<u8>(), self.window_size)
        }
    }

    fn load_window(&mut self, win_idx: u64) -> io::Result<usize> {
        let off = win_idx * self.window_size as u64;
        if off >= self.total_len {
            return Ok(0);
        }
        let valid = ((self.total_len - off) as usize).min(self.window_size);
        if self.cached_window != Some(win_idx) {
            self.inner.seek(SeekFrom::Start(off))?;
            let aligned_want = valid.div_ceil(self.align) * self.align;
            let avail_on_dev = self.device_len.saturating_sub(off);
            let read_target = if (aligned_want as u64) <= avail_on_dev {
                aligned_want.min(self.window_size)
            } else {
                // On 512e raw devices where `device_len` is a multiple of 512 but not 4096, round
                // up to 512 if it fits within `device_len`, else exact `valid` for regular files.
                let aligned_512 = valid.div_ceil(512) * 512;
                if (aligned_512 as u64) <= avail_on_dev {
                    aligned_512.min(self.window_size)
                } else {
                    valid
                }
            };
            // SAFETY: `AlignedPage4K` is `#[repr(C, align(4096))]` wrapping `[u8; 4096]` with no padding.
            let raw_buf = unsafe {
                std::slice::from_raw_parts_mut(
                    self.block_buf.as_mut_ptr().cast::<u8>(),
                    self.window_size,
                )
            };
            raw_buf[..read_target].fill(0);
            let mut got = 0usize;
            while got < valid {
                let n = self.inner.read(&mut raw_buf[got..read_target])?;
                if n == 0 {
                    break;
                }
                got += n;
            }
            if got < valid {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "short sector read while verifying device",
                ));
            }
            self.cached_window = Some(win_idx);
        }
        Ok(valid)
    }
}

impl<R: Read + Seek> Read for AlignedReadDevice<R> {
    fn read(&mut self, mut buf: &mut [u8]) -> io::Result<usize> {
        let mut total = 0usize;
        while !buf.is_empty() && self.pos < self.total_len {
            let win_idx = self.pos / self.window_size as u64;
            let in_win = (self.pos % self.window_size as u64) as usize;
            let valid = self.load_window(win_idx)?;
            if in_win >= valid {
                break;
            }
            let take = buf.len().min(valid - in_win);
            buf[..take].copy_from_slice(&self.buf_as_slice()[in_win..in_win + take]);
            self.pos += take as u64;
            buf = &mut buf[take..];
            total += take;
        }
        Ok(total)
    }
}

impl<R: Read + Seek> Seek for AlignedReadDevice<R> {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        let next = match pos {
            SeekFrom::Start(n) => n as i128,
            SeekFrom::Current(d) => self.pos as i128 + d as i128,
            SeekFrom::End(d) => self.total_len as i128 + d as i128,
        };
        if next < 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "seek before start of device",
            ));
        }
        self.pos = next as u64;
        Ok(self.pos)
    }
}

/// Read-only partition window passed to `fatfs::FileSystem::new` (rejects any write attempt).
pub(crate) struct ReadOnlyFatSlice<'a, R> {
    inner: &'a mut R,
    start: u64,
    len: u64,
    pos: u64,
}

impl<'a, R: Read + Seek> ReadOnlyFatSlice<'a, R> {
    pub(crate) fn new(inner: &'a mut R, start: u64, len: u64) -> io::Result<Self> {
        inner.seek(SeekFrom::Start(start))?;
        Ok(Self {
            inner,
            start,
            len,
            pos: 0,
        })
    }
}

impl<R: Read + Seek> Read for ReadOnlyFatSlice<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.pos >= self.len {
            return Ok(0);
        }
        let max = ((self.len - self.pos) as usize).min(buf.len());
        let n = self.inner.read(&mut buf[..max])?;
        self.pos += n as u64;
        Ok(n)
    }
}

impl<R: Read + Seek> Write for ReadOnlyFatSlice<'_, R> {
    fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "ReadOnlyFatSlice forbids writes",
        ))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<R: Read + Seek> Seek for ReadOnlyFatSlice<'_, R> {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        let next = match pos {
            SeekFrom::Start(n) => n as i128,
            SeekFrom::Current(d) => self.pos as i128 + d as i128,
            SeekFrom::End(d) => self.len as i128 + d as i128,
        };
        if next < 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "seek before partition start",
            ));
        }
        let next = next as u64;
        self.inner.seek(SeekFrom::Start(self.start + next))?;
        self.pos = next;
        Ok(next)
    }
}

fn open_fat_file_ci<'a, T: Read + Write + Seek>(
    fs: &'a fatfs::FileSystem<T>,
    rel_path: &str,
) -> Result<fatfs::File<'a, T>, UsbError> {
    let parts: Vec<&str> = rel_path.split('/').filter(|s| !s.is_empty()).collect();
    let Some((leaf, dirs)) = parts.split_last() else {
        return Err(UsbError::UnsafePath(rel_path.to_string()));
    };
    let mut cur = fs.root_dir();
    for &d in dirs {
        let next = cur
            .iter()
            .filter_map(Result::ok)
            .find(|e| e.is_dir() && e.file_name().eq_ignore_ascii_case(d))
            .ok_or_else(|| {
                UsbError::Layout(format!(
                    "verification failed: missing directory `{d}` for `{rel_path}`"
                ))
            })?;
        cur = next.to_dir();
    }
    let file_entry = cur
        .iter()
        .filter_map(Result::ok)
        .find(|e| e.is_file() && e.file_name().eq_ignore_ascii_case(leaf))
        .ok_or_else(|| {
            UsbError::Layout(format!("verification failed: missing file `{rel_path}`"))
        })?;
    Ok(file_entry.to_file())
}

/// Cryptographically verify a flashed GPT 3-Partition USB image or raw block device (`512`-byte
/// sector alignment).
pub fn verify_usb_image<R: Read + Seek>(
    dev: &mut R,
    total_bytes: u64,
    progress: &mut dyn FnMut(WriteProgress),
) -> Result<UsbVerifyReport, UsbError> {
    verify_usb_image_aligned(dev, total_bytes, 512, progress)
}

/// Cryptographically verify a flashed GPT 3-Partition USB image or raw block device with explicit
/// physical sector alignment (`sector_align`, e.g. `4096` for 4Kn / Windows raw drives).
pub fn verify_usb_image_aligned<R: Read + Seek>(
    dev: &mut R,
    total_bytes: u64,
    sector_align: usize,
    progress: &mut dyn FnMut(WriteProgress),
) -> Result<UsbVerifyReport, UsbError> {
    verify_usb_image_aligned_cancellable(dev, total_bytes, sector_align, None, progress)
}

/// Same as [`verify_usb_image_aligned`] with cooperative cancellation support.
pub fn verify_usb_image_aligned_cancellable<R: Read + Seek>(
    dev: &mut R,
    total_bytes: u64,
    sector_align: usize,
    cancel: Option<&std::sync::atomic::AtomicBool>,
    progress: &mut dyn FnMut(WriteProgress),
) -> Result<UsbVerifyReport, UsbError> {
    let check_cancel = || -> Result<(), UsbError> {
        if cancel.is_some_and(|c| c.load(std::sync::atomic::Ordering::Relaxed)) {
            Err(UsbError::Cancelled)
        } else {
            Ok(())
        }
    };
    check_cancel()?;
    let usable_bytes = (total_bytes / gpt::LBA) * gpt::LBA;
    let mut aligned = AlignedReadDevice::new(dev, usable_bytes, sector_align)?;
    let (disk_guid, parts) = gpt::verify_gpt_with_disk_guid(&mut aligned, usable_bytes)?;
    if parts.len() < 2 {
        return Err(UsbError::Layout(format!(
            "expected GPT partition layout (>= 2 partitions), found {}",
            parts.len()
        )));
    }

    // 1. Open P1 (`CIDATA`, FAT32) and read `/gfl/flash-manifest.json`.
    let p1 = &parts[0];
    let p2 = &parts[1];
    let p3 = parts.get(2);

    let (manifest, p1_checked) = {
        let slice = ReadOnlyFatSlice::new(&mut aligned, p1.byte_offset(), p1.byte_len())?;
        let fs = fatfs::FileSystem::new(slice, fatfs::FsOptions::new()).map_err(|e| {
            UsbError::Layout(format!("P1 (CIDATA) FAT32 failed mount verification: {e}"))
        })?;
        const MAX_FLASH_MANIFEST_BYTES: u64 = 4 * 1024 * 1024;
        let mut mf = open_fat_file_ci(&fs, FLASH_MANIFEST_PATH)?;
        let mut raw = Vec::new();
        (&mut mf)
            .take(MAX_FLASH_MANIFEST_BYTES + 1)
            .read_to_end(&mut raw)?;
        if raw.len() as u64 > MAX_FLASH_MANIFEST_BYTES {
            return Err(UsbError::Layout(format!(
                "{FLASH_MANIFEST_PATH} exceeds maximum allowed size ({MAX_FLASH_MANIFEST_BYTES} bytes)"
            )));
        }
        let manifest: FlashDigestManifest = serde_json::from_slice(&raw)
            .map_err(|e| UsbError::Layout(format!("corrupt {FLASH_MANIFEST_PATH}: {e}")))?;

        let mut checked = 0usize;
        let cache_prefix = format!("{OFFLINE_CACHE_LABEL}/");
        for (rel, expected) in &manifest.verified_files {
            check_cancel()?;
            if rel.starts_with(&cache_prefix) {
                continue;
            }
            let mut f = open_fat_file_ci(&fs, rel)?;
            let actual = sha256_hex_reader(&mut f)?;
            if !actual.eq_ignore_ascii_case(expected) {
                return Err(UsbError::Layout(format!(
                    "P1 verification mismatch for `{rel}`: expected {expected}, got {actual}"
                )));
            }
            checked += 1;
        }
        (manifest, checked)
    };

    // 1b. Verify GPT-4 Linux To Go partition types, Disk GUID, and P3 exFAT signature.
    if manifest.layout == UsbLayout::Gpt4LinuxToGo {
        if parts.len() != 4 {
            return Err(UsbError::Layout(format!(
                "expected 4 partitions for GPT-4 Linux To Go, found {}",
                parts.len()
            )));
        }
        if parts[0].type_guid != gpt::guid_bytes(gpt::EFI_SYSTEM)
            || parts[1].type_guid != gpt::guid_bytes(gpt::LINUX_FILESYSTEM_DATA)
            || parts[2].type_guid != gpt::guid_bytes(gpt::BASIC_DATA)
            || parts[3].type_guid != gpt::guid_bytes(gpt::LINUX_FILESYSTEM_DATA)
        {
            return Err(UsbError::Layout(
                "GPT-4 Linux To Go partition type GUIDs do not match EF00/Linux/Basic/Linux contract"
                    .into(),
            ));
        }
        if let Some(ref exp_guid) = manifest.l2g_disk_guid {
            let actual_guid = gfl_schema::format_gpt_guid_mixed_endian(&disk_guid);
            if !actual_guid.eq_ignore_ascii_case(exp_guid) {
                return Err(UsbError::Layout(format!(
                    "GPT-4 Linux To Go Disk GUID mismatch: expected {exp_guid}, got {actual_guid}"
                )));
            }
        }
        let mut p3_sig = [0u8; 16];
        aligned.seek(SeekFrom::Start(parts[2].byte_offset()))?;
        aligned.read_exact(&mut p3_sig)?;
        if &p3_sig[3..11] != b"EXFAT   " {
            return Err(UsbError::Layout(
                "GPT-4 Linux To Go P3 (GFL_VAULT) is missing EXFAT filesystem signature".into(),
            ));
        }
    }

    // 2. Stream-verify the ENTIRE untouched official ISO stored on P2 (`0..iso_size_bytes`).
    if manifest.iso_size_bytes == 0 || manifest.iso_size_bytes > p2.byte_len() {
        return Err(UsbError::Layout(format!(
            "P2 size ({} bytes) smaller than manifest iso_size_bytes ({})",
            p2.byte_len(),
            manifest.iso_size_bytes
        )));
    }
    aligned.seek(SeekFrom::Start(p2.byte_offset()))?;
    let mut limited = (&mut aligned).take(manifest.iso_size_bytes);
    let actual_iso_sha = sha256_reader_with_progress_cancellable(
        &mut limited,
        manifest.iso_size_bytes,
        "Verifying untouched ISO on P2",
        cancel,
        progress,
    )
    .map_err(|e| {
        if cancel.is_some_and(|c| c.load(std::sync::atomic::Ordering::Relaxed)) {
            UsbError::Cancelled
        } else {
            UsbError::Io(e)
        }
    })?;
    if !actual_iso_sha.eq_ignore_ascii_case(&manifest.iso_sha256) {
        return Err(UsbError::Layout(format!(
            "P2 raw ISO SHA-256 mismatch: expected {}, got {actual_iso_sha}",
            manifest.iso_sha256
        )));
    }

    // 3. Verify P3 (`GFL_VAULT`) manifest/vault digests when offline cache was written.
    let mut total_checked = p1_checked + 1; // +1 for full raw ISO on P2
    if manifest.has_offline_cache {
        let p3_part = p3.ok_or_else(|| {
            UsbError::Layout(
                "manifest declares offline cache, but GPT Partition 3 (GFL_VAULT) is missing"
                    .into(),
            )
        })?;
        let cache_prefix = format!("{OFFLINE_CACHE_LABEL}/");
        let mut p3_head = [0u8; 16];
        aligned.seek(SeekFrom::Start(p3_part.byte_offset()))?;
        aligned.read_exact(&mut p3_head)?;
        if &p3_head[3..11] == b"EXFAT   " {
            for (rel, expected) in &manifest.verified_files {
                check_cancel()?;
                if let Some(sub) = rel.strip_prefix(&cache_prefix) {
                    let actual = crate::exfat::verify_exfat_root_file_sha256_cancellable(
                        &mut aligned,
                        p3_part.byte_offset(),
                        p3_part.byte_len(),
                        sub,
                        cancel,
                        progress,
                    )?;
                    if !actual.eq_ignore_ascii_case(expected) {
                        return Err(UsbError::Layout(format!(
                            "P3 exFAT verification mismatch for `{sub}`: expected {expected}, got {actual}"
                        )));
                    }
                    total_checked += 1;
                }
            }
        } else {
            let slice =
                ReadOnlyFatSlice::new(&mut aligned, p3_part.byte_offset(), p3_part.byte_len())?;
            let fs = fatfs::FileSystem::new(slice, fatfs::FsOptions::new()).map_err(|e| {
                UsbError::Layout(format!(
                    "P3 ({OFFLINE_CACHE_LABEL}) FAT32 failed mount verification: {e}"
                ))
            })?;
            for (rel, expected) in &manifest.verified_files {
                check_cancel()?;
                if let Some(sub) = rel.strip_prefix(&cache_prefix) {
                    let mut f = open_fat_file_ci(&fs, sub)?;
                    let actual = sha256_hex_reader(&mut f)?;
                    if !actual.eq_ignore_ascii_case(expected) {
                        return Err(UsbError::Layout(format!(
                            "P3 verification mismatch for `{sub}`: expected {expected}, got {actual}"
                        )));
                    }
                    total_checked += 1;
                }
            }
        }
    }

    Ok(UsbVerifyReport {
        layout: manifest.layout,
        distro_id: manifest.distro_id,
        adapter_id: manifest.adapter_id,
        has_offline_cache: manifest.has_offline_cache,
        verified_files_count: total_checked,
        iso_sha256: actual_iso_sha,
        gpt_valid: true,
    })
}

/// Verify a Tier-2 [`UsbLayout::RawIsoPassThrough`] flash by streaming `0..iso_size_bytes` from
/// LBA 0 and confirming exact SHA-256 match.
pub fn verify_raw_iso_device<R: Read + Seek>(
    dev: &mut R,
    iso_size_bytes: u64,
    expected_sha256: &str,
    sector_align: usize,
    progress: &mut dyn FnMut(WriteProgress),
) -> Result<String, UsbError> {
    verify_raw_iso_device_cancellable(
        dev,
        iso_size_bytes,
        iso_size_bytes,
        expected_sha256,
        sector_align,
        None,
        progress,
    )
}

/// Same as [`verify_raw_iso_device`] with full `device_bytes` (so odd 2 KiB ISO tails round up
/// cleanly to `sector_align` on `FILE_FLAG_NO_BUFFERING` / `O_DIRECT` raw block devices) and
/// cooperative cancellation support.
pub fn verify_raw_iso_device_cancellable<R: Read + Seek>(
    dev: &mut R,
    device_bytes: u64,
    iso_size_bytes: u64,
    expected_sha256: &str,
    sector_align: usize,
    cancel: Option<&std::sync::atomic::AtomicBool>,
    progress: &mut dyn FnMut(WriteProgress),
) -> Result<String, UsbError> {
    let usable_dev_bytes = (device_bytes / gpt::LBA) * gpt::LBA;
    let mut aligned =
        AlignedReadDevice::with_device_len(dev, iso_size_bytes, usable_dev_bytes, sector_align)?;
    aligned.seek(SeekFrom::Start(0))?;
    let mut limited = (&mut aligned).take(iso_size_bytes);
    let actual = sha256_reader_with_progress_cancellable(
        &mut limited,
        iso_size_bytes,
        "Verifying raw ISO pass-through",
        cancel,
        progress,
    )
    .map_err(|e| {
        if cancel.is_some_and(|c| c.load(std::sync::atomic::Ordering::Relaxed)) {
            UsbError::Cancelled
        } else {
            UsbError::Io(e)
        }
    })?;
    if !actual.eq_ignore_ascii_case(expected_sha256) {
        return Err(UsbError::Layout(format!(
            "raw ISO pass-through SHA-256 mismatch: expected {expected_sha256}, got {actual}"
        )));
    }
    Ok(actual)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Strict4KReadOnlyDisk {
        data: Vec<u8>,
        pos: u64,
    }

    impl Seek for Strict4KReadOnlyDisk {
        fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
            let SeekFrom::Start(off) = pos else {
                panic!("strict 4K device requires SeekFrom::Start");
            };
            assert_eq!(off % 4096, 0, "unaligned seek offset {off}");
            self.pos = off;
            Ok(off)
        }
    }

    impl Read for Strict4KReadOnlyDisk {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            assert_eq!(self.pos % 4096, 0, "unaligned read cursor {}", self.pos);
            assert_eq!(buf.len() % 4096, 0, "unaligned read len {}", buf.len());
            assert_eq!(buf.as_ptr() as usize % 4096, 0, "unaligned read buffer ptr");
            let start = self.pos as usize;
            let end = start + buf.len();
            assert!(end <= self.data.len(), "read past end of strict disk");
            buf.copy_from_slice(&self.data[start..end]);
            self.pos = end as u64;
            Ok(buf.len())
        }
    }

    #[test]
    fn verify_raw_iso_handles_odd_2kib_iso_tail_on_strict_4k_device() {
        // Odd 2 KiB ISO size (1 MiB + 2048 bytes) on a 2 MiB strict 4K raw block device.
        let iso_len = 1024 * 1024 + 2048usize;
        let dev_len = 2 * 1024 * 1024usize;
        let mut backing = vec![0xAAu8; dev_len];
        for (i, b) in backing[..iso_len].iter_mut().enumerate() {
            *b = (i.wrapping_mul(31) & 0xFF) as u8;
        }
        let expected = hex::encode(Sha256::digest(&backing[..iso_len]));
        let mut disk = Strict4KReadOnlyDisk {
            data: backing,
            pos: 0,
        };
        let actual = verify_raw_iso_device_cancellable(
            &mut disk,
            dev_len as u64,
            iso_len as u64,
            &expected,
            4096,
            None,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(actual, expected);
    }
}
