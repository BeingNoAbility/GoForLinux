//! Write targets: a mounted directory, a partition slice, or a sector-aligned raw block device.

use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crate::UsbError;

/// Default aligned staging window size (1 MiB) for [`AlignedSectorDevice`].
const DEFAULT_ALIGNED_WINDOW_BYTES: usize = 1024 * 1024;

#[repr(C, align(4096))]
#[derive(Clone, Copy)]
struct Page4K([u8; 4096]);

/// 4096-byte-aligned byte buffer satisfying Windows raw `\\.\PhysicalDriveN` (`DO_DIRECT_IO` /
/// `STORAGE_ADAPTER_DESCRIPTOR.AlignmentMask`) user-space memory pointer alignment requirements.
pub(crate) struct AlignedBuf4K {
    pages: Vec<Page4K>,
    len: usize,
}

impl AlignedBuf4K {
    pub(crate) fn zeroed(len: usize) -> Self {
        let count = len.div_ceil(4096).max(1);
        Self {
            pages: vec![Page4K([0u8; 4096]); count],
            len,
        }
    }
}

impl std::ops::Deref for AlignedBuf4K {
    type Target = [u8];

    #[inline]
    fn deref(&self) -> &[u8] {
        // SAFETY: `Page4K` is `#[repr(C, align(4096))]` containing `[u8; 4096]` with no padding,
        // and `self.pages.len() * 4096 >= self.len`.
        unsafe { std::slice::from_raw_parts(self.pages.as_ptr().cast::<u8>(), self.len) }
    }
}

impl std::ops::DerefMut for AlignedBuf4K {
    #[inline]
    fn deref_mut(&mut self) -> &mut [u8] {
        // SAFETY: Same layout invariants as `Deref`; `&mut self` guarantees exclusive access.
        unsafe { std::slice::from_raw_parts_mut(self.pages.as_mut_ptr().cast::<u8>(), self.len) }
    }
}

/// Minimal filesystem sink used by [`crate::populate`].
pub trait TargetFs {
    fn create_dir_all(&mut self, path: &str) -> Result<(), UsbError>;
    fn write_file(&mut self, path: &str, data: &mut dyn Read, len: u64) -> Result<(), UsbError>;
}

fn copy_exact(
    data: &mut dyn Read,
    out: &mut dyn Write,
    len: u64,
    path: &str,
) -> Result<(), UsbError> {
    let n = io::copy(&mut data.take(len), out)?;
    if n != len {
        return Err(UsbError::Io(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            format!("{path}: wrote {n} of {len} bytes"),
        )));
    }
    Ok(())
}

/// A directory on the host filesystem (e.g. the root of a freshly formatted USB volume).
pub struct DirTarget {
    root: PathBuf,
}

impl DirTarget {
    pub fn new(root: impl AsRef<Path>) -> Self {
        Self {
            root: root.as_ref().to_path_buf(),
        }
    }

    fn resolve(&self, rel: &str) -> PathBuf {
        rel.split('/').fold(self.root.clone(), |p, c| p.join(c))
    }
}

impl TargetFs for DirTarget {
    fn create_dir_all(&mut self, path: &str) -> Result<(), UsbError> {
        crate::check_rel_path(path)?;
        std::fs::create_dir_all(self.resolve(path))?;
        Ok(())
    }

    fn write_file(&mut self, path: &str, data: &mut dyn Read, len: u64) -> Result<(), UsbError> {
        crate::check_rel_path(path)?;
        let p = self.resolve(path);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let raw_file = crate::offline_stage::open_write_nofollow(&p)?;
        let mut f = io::BufWriter::with_capacity(1 << 20, raw_file);
        copy_exact(data, &mut f, len, path)?;
        f.flush()?;
        f.into_inner()
            .map_err(|e| UsbError::Io(e.into_error()))?
            .sync_all()?;
        Ok(())
    }
}

/// A window `[start, start+len)` of an underlying device/image (one partition).
pub struct PartitionSlice<T> {
    inner: T,
    start: u64,
    len: u64,
    pos: u64,
}

impl<T> PartitionSlice<T> {
    pub fn new(inner: T, start: u64, len: u64) -> Self {
        Self {
            inner,
            start,
            len,
            pos: 0,
        }
    }
}

impl<T: Read + Seek> Read for PartitionSlice<T> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let remaining = self.len.saturating_sub(self.pos);
        if remaining == 0 {
            return Ok(0);
        }
        let n = (buf.len() as u64).min(remaining) as usize;
        self.inner.seek(SeekFrom::Start(self.start + self.pos))?;
        let r = self.inner.read(&mut buf[..n])?;
        self.pos += r as u64;
        Ok(r)
    }
}

impl<T: Write + Seek> Write for PartitionSlice<T> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let remaining = self.len.saturating_sub(self.pos);
        if remaining == 0 && !buf.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::WriteZero,
                "write past end of partition",
            ));
        }
        let n = (buf.len() as u64).min(remaining) as usize;
        self.inner.seek(SeekFrom::Start(self.start + self.pos))?;
        let w = self.inner.write(&buf[..n])?;
        self.pos += w as u64;
        Ok(w)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

impl<T> Seek for PartitionSlice<T> {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        let new = match pos {
            SeekFrom::Start(o) => o as i128,
            SeekFrom::End(o) => self.len as i128 + o as i128,
            SeekFrom::Current(o) => self.pos as i128 + o as i128,
        };
        if new < 0 || new > self.len as i128 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "seek outside partition",
            ));
        }
        self.pos = new as u64;
        Ok(self.pos)
    }
}

/// Sector-aligned `Read + Write + Seek` adapter for raw physical disk handles
/// (such as Windows `\\.\PhysicalDriveN`, which fails with `ERROR_INVALID_PARAMETER`
/// whenever any seek offset or read/write transfer length is not an integer multiple
/// of the physical sector size, typically 512 or 4096 bytes).
///
/// Maintains a 1 MiB aligned coalescing window so sequential 8 KiB..256 KiB writes
/// flush in large aligned 1 MiB bursts with zero intermediate reads, multi-megabyte
/// aligned writes stream directly to `inner` without extra copies, and arbitrary
/// sub-sector writes (MBR, GPT headers, FAT/ISO metadata) perform aligned
/// read-modify-write transparently.
pub struct AlignedSectorDevice<T: Read + Write + Seek> {
    inner: Option<T>,
    device_len: u64,
    sector_align: usize,
    pos: u64,
    buf: AlignedBuf4K,
    win_start: u64,
    win_len: usize,
    win_dirty: bool,
}

impl<T: Read + Write + Seek> AlignedSectorDevice<T> {
    pub fn new(inner: T, device_len: u64, sector_align: usize) -> io::Result<Self> {
        if sector_align < 512 || !sector_align.is_power_of_two() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("sector_align ({sector_align}) must be a power of two >= 512"),
            ));
        }
        if !device_len.is_multiple_of(crate::gpt::LBA) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "device_len ({device_len}) must be an integer multiple of 512-byte logical sectors"
                ),
            ));
        }
        let buf_cap = DEFAULT_ALIGNED_WINDOW_BYTES.max(sector_align);
        debug_assert_eq!(buf_cap % sector_align, 0);
        Ok(Self {
            inner: Some(inner),
            device_len,
            sector_align,
            pos: 0,
            buf: AlignedBuf4K::zeroed(buf_cap),
            win_start: 0,
            win_len: 0,
            win_dirty: false,
        })
    }

    pub fn device_len(&self) -> u64 {
        self.device_len
    }

    pub fn sector_align(&self) -> usize {
        self.sector_align
    }

    #[inline]
    fn inner_mut(&mut self) -> &mut T {
        self.inner
            .as_mut()
            .expect("AlignedSectorDevice inner handle unavailable")
    }

    /// Flush any pending dirty aligned sectors and return the inner device.
    pub fn into_inner(mut self) -> io::Result<T> {
        self.flush()?;
        Ok(self
            .inner
            .take()
            .expect("AlignedSectorDevice inner handle already moved"))
    }

    /// Physical I/O transfer size for the block starting at `block_off` (`sector_align` for all
    /// interior blocks, or the exact 512B-aligned tail remainder on 512e drives whose total 512B
    /// sector count is not an integer multiple of `sector_align / 512`).
    #[inline]
    fn block_io_len(&self, block_off: u64) -> usize {
        debug_assert_eq!(block_off % self.sector_align as u64, 0);
        let rem_dev = self.device_len.saturating_sub(block_off);
        (self.sector_align as u64).min(rem_dev) as usize
    }

    fn flush_window(&mut self) -> io::Result<()> {
        if self.win_dirty && self.win_len > 0 {
            let rem_in_blk = self.win_len % self.sector_align;
            if rem_in_blk != 0 {
                let tail_block_off = self.win_start + (self.win_len - rem_in_blk) as u64;
                let tail_blk_len = self.block_io_len(tail_block_off);
                if rem_in_blk < tail_blk_len {
                    let mut tail_buf = AlignedBuf4K::zeroed(tail_blk_len);
                    read_aligned_into(
                        self.inner.as_mut().expect("AlignedSectorDevice active"),
                        tail_block_off,
                        &mut tail_buf[..tail_blk_len],
                        crate::gpt::LBA as usize,
                        true,
                    )?;
                    let missing = tail_blk_len - rem_in_blk;
                    self.buf[self.win_len..self.win_len + missing]
                        .copy_from_slice(&tail_buf[rem_in_blk..tail_blk_len]);
                    self.win_len += missing;
                }
            }
            write_aligned_all(
                self.inner.as_mut().expect("AlignedSectorDevice active"),
                self.win_start,
                &self.buf[..self.win_len],
                crate::gpt::LBA as usize,
            )?;
            self.win_dirty = false;
        }
        Ok(())
    }
}

impl<T: Read + Write + Seek> Drop for AlignedSectorDevice<T> {
    fn drop(&mut self) {
        if self.inner.is_some() && self.win_dirty {
            let _ = self.flush_window();
        }
    }
}

fn read_aligned_into<T: Read + Seek>(
    inner: &mut T,
    offset: u64,
    dst: &mut [u8],
    sector_align: usize,
    allow_growing_eof: bool,
) -> io::Result<()> {
    debug_assert_eq!(offset % sector_align as u64, 0);
    debug_assert_eq!(dst.len() % sector_align, 0);
    inner.seek(SeekFrom::Start(offset))?;
    let mut filled = 0;
    while filled < dst.len() {
        match inner.read(&mut dst[filled..]) {
            Ok(0) => {
                if allow_growing_eof {
                    dst[filled..].fill(0);
                    break;
                }
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    format!(
                        "unexpected EOF reading aligned block at offset {offset} (got {filled}/{} bytes)",
                        dst.len()
                    ),
                ));
            }
            Ok(n) => {
                filled += n;
                if allow_growing_eof && !filled.is_multiple_of(sector_align) {
                    // Growing virtual image file hit EOF mid-sector; zero-pad remainder without
                    // ever issuing a sub-sector read to `inner`.
                    dst[filled..].fill(0);
                    break;
                }
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

fn write_aligned_all<T: Write + Seek>(
    inner: &mut T,
    offset: u64,
    src: &[u8],
    sector_align: usize,
) -> io::Result<()> {
    debug_assert_eq!(offset % sector_align as u64, 0);
    debug_assert_eq!(src.len() % sector_align, 0);
    inner.seek(SeekFrom::Start(offset))?;
    inner.write_all(src)
}

impl<T: Read + Write + Seek> Read for AlignedSectorDevice<T> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let remaining = self.device_len.saturating_sub(self.pos);
        if remaining == 0 {
            return Ok(0);
        }
        let total_want = (buf.len() as u64).min(remaining) as usize;
        let mut rem = &mut buf[..total_want];
        let align_u64 = self.sector_align as u64;

        while !rem.is_empty() {
            // Fast hit inside active cached window `[win_start .. win_start + win_len)`.
            if self.win_len > 0
                && self.pos >= self.win_start
                && self.pos < self.win_start + self.win_len as u64
            {
                let off = (self.pos - self.win_start) as usize;
                let n = rem.len().min(self.win_len - off);
                rem[..n].copy_from_slice(&self.buf[off..off + n]);
                self.pos += n as u64;
                rem = &mut rem[n..];
                continue;
            }

            // Flush any dirty window before reading outside it (in case the read overlaps).
            if self.win_dirty {
                self.flush_window()?;
            }

            let block_off = (self.pos / align_u64) * align_u64;
            let in_block = (self.pos - block_off) as usize;

            if in_block == 0
                && rem.len() >= self.sector_align
                && (rem.as_ptr() as usize).is_multiple_of(self.sector_align)
            {
                let direct = (rem.len() / self.sector_align) * self.sector_align;
                read_aligned_into(
                    self.inner.as_mut().expect("AlignedSectorDevice active"),
                    self.pos,
                    &mut rem[..direct],
                    self.sector_align,
                    false,
                )?;
                self.pos += direct as u64;
                rem = &mut rem[direct..];
                continue;
            }

            // Load aligned window (at least one block; up to full 1 MiB staging buffer when reading
            // larger spans into unaligned caller buffers) into our 4K-aligned cache window.
            let rem_dev = self.device_len.saturating_sub(block_off);
            let want_read = (in_block + rem.len()).min(self.buf.len());
            let read_len = if want_read > self.sector_align {
                let aligned_want = ((want_read.div_ceil(self.sector_align)) * self.sector_align)
                    .min(self.buf.len());
                let capped = (aligned_want as u64).min(rem_dev) as usize;
                if capped >= self.sector_align {
                    (capped / self.sector_align) * self.sector_align
                } else {
                    self.block_io_len(block_off)
                }
            } else {
                self.block_io_len(block_off)
            };
            self.win_start = block_off;
            self.win_len = 0;
            self.win_dirty = false;
            read_aligned_into(
                self.inner.as_mut().expect("AlignedSectorDevice active"),
                block_off,
                &mut self.buf[..read_len],
                crate::gpt::LBA as usize,
                false,
            )?;
            self.win_len = read_len;
            let n = rem.len().min(read_len - in_block);
            rem[..n].copy_from_slice(&self.buf[in_block..in_block + n]);
            self.pos += n as u64;
            rem = &mut rem[n..];
        }

        Ok(total_want)
    }
}

impl<T: Read + Write + Seek> Write for AlignedSectorDevice<T> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let remaining = self.device_len.saturating_sub(self.pos);
        if remaining == 0 {
            return Err(io::Error::new(
                io::ErrorKind::WriteZero,
                "write past end of device",
            ));
        }
        let total_n = (buf.len() as u64).min(remaining) as usize;
        let mut rem = &buf[..total_n];
        let align_u64 = self.sector_align as u64;

        while !rem.is_empty() {
            // Case A: `pos` falls inside the currently active window `[win_start .. win_start + win_len)`.
            if self.win_len > 0
                && self.pos >= self.win_start
                && self.pos < self.win_start + self.win_len as u64
            {
                let off = (self.pos - self.win_start) as usize;
                let n = rem.len().min(self.win_len - off);
                self.buf[off..off + n].copy_from_slice(&rem[..n]);
                self.win_dirty = true;
                self.pos += n as u64;
                rem = &rem[n..];
                if self.win_len == self.buf.len()
                    && self.pos == self.win_start + self.win_len as u64
                {
                    self.flush_window()?;
                    self.win_len = 0;
                }
                continue;
            }

            // Case B: `pos` extends the exact end of a dirty window (`pos == win_start + win_len`).
            // Defer any partial-tail read-modify-write until `flush_window()` so sequential streams
            // (even starting at unaligned offsets with small `io::copy` chunks) coalesce into full
            // 1 MiB bursts with zero intermediate disk reads.
            if self.win_dirty
                && self.win_len > 0
                && self.pos == self.win_start + self.win_len as u64
                && self.win_len < self.buf.len()
            {
                // If caller handed us a huge (>= 1 MiB) buffer at an aligned offset AND aligned
                // memory address, flush the dirty prefix and let Case C stream directly without copying.
                if self.win_len.is_multiple_of(self.sector_align)
                    && rem.len() >= self.buf.len()
                    && (rem.as_ptr() as usize).is_multiple_of(self.sector_align)
                {
                    self.flush_window()?;
                    self.win_len = 0;
                    continue;
                }

                let space = self.buf.len() - self.win_len;
                let take = rem.len().min(space);
                self.buf[self.win_len..self.win_len + take].copy_from_slice(&rem[..take]);
                self.win_len += take;
                self.pos += take as u64;
                rem = &rem[take..];
                if self.win_len == self.buf.len() {
                    self.flush_window()?;
                    self.win_len = 0;
                }
                continue;
            }

            // Case C: Starting a new write position (window empty, full, clean, or non-contiguous seek).
            if self.win_dirty {
                self.flush_window()?;
            }
            self.win_len = 0;

            let block_off = (self.pos / align_u64) * align_u64;
            let in_block = (self.pos - block_off) as usize;

            if in_block == 0
                && rem.len() >= self.buf.len()
                && (rem.as_ptr() as usize).is_multiple_of(self.sector_align)
            {
                // Fast zero-copy pass-through for large (>= 1 MiB) sector- & address-aligned chunks!
                let direct = (rem.len() / self.sector_align) * self.sector_align;
                write_aligned_all(
                    self.inner.as_mut().expect("AlignedSectorDevice active"),
                    self.pos,
                    &rem[..direct],
                    self.sector_align,
                )?;
                self.pos += direct as u64;
                rem = &rem[direct..];
                continue;
            }

            if in_block == 0 {
                // Start coalescing in our 1 MiB 4K-aligned window with zero disk reads (if flushed
                // before a full sector completes, `flush_window()` merges the single untouched tail block).
                let take = rem.len().min(self.buf.len());
                self.win_start = self.pos;
                self.buf[..take].copy_from_slice(&rem[..take]);
                self.win_len = take;
                self.win_dirty = true;
                self.pos += take as u64;
                rem = &rem[take..];
                if self.win_len == self.buf.len() {
                    self.flush_window()?;
                    self.win_len = 0;
                }
                continue;
            }

            // Partial sector (or 512B-aligned tail block) read-modify-write.
            let blk_len = self.block_io_len(block_off);
            self.win_start = block_off;
            read_aligned_into(
                self.inner.as_mut().expect("AlignedSectorDevice active"),
                block_off,
                &mut self.buf[..blk_len],
                crate::gpt::LBA as usize,
                true,
            )?;
            self.win_len = blk_len;
            let n = rem.len().min(blk_len - in_block);
            self.buf[in_block..in_block + n].copy_from_slice(&rem[..n]);
            self.win_dirty = true;
            self.pos += n as u64;
            rem = &rem[n..];
        }

        Ok(total_n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.flush_window()?;
        self.inner_mut().flush()
    }
}

impl<T: Read + Write + Seek> Seek for AlignedSectorDevice<T> {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        let new = match pos {
            SeekFrom::Start(o) => o as i128,
            SeekFrom::End(o) => self.device_len as i128 + o as i128,
            SeekFrom::Current(o) => self.pos as i128 + o as i128,
        };
        if new < 0 || new > self.device_len as i128 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "seek outside device bounds",
            ));
        }
        self.pos = new as u64;
        Ok(self.pos)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fat32::Fat32Builder;
    use crate::gpt;
    use crate::iso9660::Iso9660Builder;

    /// Mock Windows `\\.\PhysicalDriveN` handle that strictly rejects any `SeekFrom::End`,
    /// `SeekFrom::Current`, unaligned seek offset, or unaligned read/write transfer size.
    pub(crate) struct StrictAlignedStorage {
        data: Vec<u8>,
        pos: u64,
        align: usize,
        pub reads: usize,
        pub writes: usize,
    }

    impl StrictAlignedStorage {
        pub fn new(size: usize, align: usize) -> Self {
            assert_eq!(size % align, 0);
            Self {
                data: vec![0xA5u8; size],
                pos: 0,
                align,
                reads: 0,
                writes: 0,
            }
        }
    }

    impl Seek for StrictAlignedStorage {
        fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
            match pos {
                SeekFrom::Start(off) => {
                    assert_eq!(
                        off % self.align as u64,
                        0,
                        "unaligned physical seek offset {off} (align {})",
                        self.align
                    );
                    assert!(
                        off <= self.data.len() as u64,
                        "seek {off} past physical disk end {}",
                        self.data.len()
                    );
                    self.pos = off;
                    Ok(off)
                }
                other => {
                    panic!("raw Windows PhysicalDrive handles forbid non-Start seek: {other:?}")
                }
            }
        }
    }

    impl Read for StrictAlignedStorage {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            assert_eq!(
                self.pos % self.align as u64,
                0,
                "read at unaligned cursor {}",
                self.pos
            );
            assert!(
                !buf.is_empty() && buf.len().is_multiple_of(self.align),
                "unaligned read length {} (align {})",
                buf.len(),
                self.align
            );
            assert_eq!(
                buf.as_ptr() as usize % self.align,
                0,
                "unaligned read buffer pointer {:p} (align {})",
                buf.as_ptr(),
                self.align
            );
            let start = self.pos as usize;
            let end = start + buf.len();
            assert!(
                end <= self.data.len(),
                "aligned read {start}..{end} exceeds disk {}",
                self.data.len()
            );
            buf.copy_from_slice(&self.data[start..end]);
            self.pos = end as u64;
            self.reads += 1;
            Ok(buf.len())
        }
    }

    impl Write for StrictAlignedStorage {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            assert_eq!(
                self.pos % self.align as u64,
                0,
                "write at unaligned cursor {}",
                self.pos
            );
            assert!(
                !buf.is_empty() && buf.len().is_multiple_of(self.align),
                "unaligned write length {} (align {})",
                buf.len(),
                self.align
            );
            assert_eq!(
                buf.as_ptr() as usize % self.align,
                0,
                "unaligned write buffer pointer {:p} (align {})",
                buf.as_ptr(),
                self.align
            );
            let start = self.pos as usize;
            let end = start + buf.len();
            assert!(
                end <= self.data.len(),
                "aligned write {start}..{end} exceeds disk {}",
                self.data.len()
            );
            self.data[start..end].copy_from_slice(buf);
            self.pos = end as u64;
            self.writes += 1;
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn rejects_invalid_sector_alignments_and_unaligned_device_lengths() {
        let cur = io::Cursor::new(vec![0u8; 8192]);
        assert!(AlignedSectorDevice::new(cur.clone(), 8192, 0).is_err());
        assert!(AlignedSectorDevice::new(cur.clone(), 8192, 256).is_err());
        assert!(AlignedSectorDevice::new(cur.clone(), 8192, 3000).is_err());
        assert_eq!(
            AlignedSectorDevice::new(cur.clone(), 8193, 4096)
                .err()
                .unwrap()
                .kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(
            AlignedSectorDevice::new(cur, 513, 512)
                .err()
                .unwrap()
                .kind(),
            io::ErrorKind::InvalidInput
        );
    }

    #[test]
    fn dir_target_rejects_path_traversal_and_host_drive_prefixes() {
        let tmp = tempfile::tempdir().unwrap();
        let mut target = DirTarget::new(tmp.path());
        for bad in ["../escape", "/etc/passwd", "C:/evil", "a\\b", "", "gfl//x"] {
            assert!(
                matches!(target.create_dir_all(bad), Err(UsbError::UnsafePath(_))),
                "create_dir_all should reject `{bad}`"
            );
            assert!(
                matches!(
                    target.write_file(bad, &mut &b"x"[..], 1),
                    Err(UsbError::UnsafePath(_))
                ),
                "write_file should reject `{bad}`"
            );
        }
        target.create_dir_all("gfl/seed").unwrap();
        target
            .write_file("gfl/seed/user-data", &mut &b"#cloud-config\n"[..], 14)
            .unwrap();
        assert_eq!(
            std::fs::read(tmp.path().join("gfl/seed/user-data")).unwrap(),
            b"#cloud-config\n"
        );
    }

    #[test]
    fn random_unaligned_reads_writes_and_large_passthrough_match_reference() {
        let size = 4 * 1024 * 1024; // 4 MiB
        let raw = StrictAlignedStorage::new(size, 4096);
        let mut reference = vec![0xA5u8; size];
        let mut dev = AlignedSectorDevice::new(raw, size as u64, 4096).unwrap();

        // 1. Sub-sector patches across 4096-byte boundaries.
        for (off, len, byte) in [
            (0usize, 512usize, 0x11u8),
            (512, 512, 0x22),
            (4090, 19, 0x33),
            (12_345, 9_999, 0x44),
            (size - 777, 777, 0x55),
        ] {
            let pat = vec![byte; len];
            dev.seek(SeekFrom::Start(off as u64)).unwrap();
            dev.write_all(&pat).unwrap();
            reference[off..off + len].copy_from_slice(&pat);
        }

        // 2. Large (> 1 MiB) aligned write + trailing unaligned tail (exercises zero-copy fast path).
        let big_off = 1024 * 1024;
        let big_len = 2 * 1024 * 1024 + 321;
        let big: Vec<u8> = (0..big_len).map(|i| (i * 31 + 7) as u8).collect();
        dev.seek(SeekFrom::Start(big_off as u64)).unwrap();
        dev.write_all(&big).unwrap();
        reference[big_off..big_off + big_len].copy_from_slice(&big);

        // 3. Unaligned read-back before and after explicit flush (exercises dirty-window coherence).
        let mut probe = vec![0u8; 15_000];
        dev.seek(SeekFrom::Start(4000)).unwrap();
        dev.read_exact(&mut probe).unwrap();
        assert_eq!(&probe[..], &reference[4000..19_000]);

        let raw = dev.into_inner().unwrap();
        assert_eq!(raw.data, reference);
    }

    #[test]
    fn gpt_fat32_and_iso9660_succeed_over_strict_4k_storage_with_zero_unaligned_io() {
        let total_bytes = 104 * 1024 * 1024u64; // 104 MiB: 96 MiB ESP + ~6 MiB ISO9660 + 2 MiB GPT
        let raw = StrictAlignedStorage::new(total_bytes as usize, 4096);
        let mut dev = AlignedSectorDevice::new(raw, total_bytes, 4096).unwrap();

        let total_lbas = total_bytes / gpt::LBA;
        let parts = gpt::dual_partitions(
            total_lbas,
            96 * 1024 * 1024,
            gpt::BASIC_DATA,
            "GFLBOOT",
            gpt::LINUX_FILESYSTEM_DATA,
            "GOFORLINUX",
        )
        .unwrap();
        gpt::write_gpt(&mut dev, total_lbas, &parts, "test-seed").unwrap();

        // Format Partition 1 (96 MiB FAT32) through 4K AlignedSectorDevice.
        let p1_off = parts[0].first_lba * gpt::LBA;
        let p1_len = (parts[0].last_lba - parts[0].first_lba + 1) * gpt::LBA;
        {
            let mut fat = Fat32Builder::new(&mut dev, p1_off, p1_len, "GFLBOOT", "seed").unwrap();
            fat.create_dir_all("EFI/BOOT").unwrap();
            fat.write_file("EFI/BOOT/BOOTX64.EFI", &mut &b"MZ-shim"[..], 7)
                .unwrap();
            fat.write_file(
                "EFI/BOOT/grub.cfg",
                &mut &b"search --label GOFORLINUX"[..],
                25,
            )
            .unwrap();
            fat.finish().unwrap();
        }

        // Format Partition 2 (ISO 9660 Level 3 + Rock Ridge) through 4K AlignedSectorDevice.
        let p2_off = parts[1].first_lba * gpt::LBA;
        let p2_len = (parts[1].last_lba - parts[1].first_lba + 1) * gpt::LBA;
        {
            let mut iso = Iso9660Builder::new(&mut dev, p2_off, p2_len, "GOFORLINUX")
                .unwrap()
                .with_max_extent_bytes(16 * 1024)
                .unwrap();
            iso.create_dir_all("casper").unwrap();
            let squash = vec![0x5Au8; 40_000];
            iso.write_file(
                "casper/filesystem.squashfs",
                &mut squash.as_slice(),
                squash.len() as u64,
            )
            .unwrap();
            iso.finish().unwrap();
        }

        // Verify FAT32 readback directly through `AlignedSectorDevice` (before unwrapping).
        {
            let fs = fatfs::FileSystem::new(
                PartitionSlice::new(&mut dev, p1_off, p1_len),
                fatfs::FsOptions::new(),
            )
            .unwrap();
            assert_eq!(fs.volume_label(), "GFLBOOT");
            let mut s = String::new();
            fs.root_dir()
                .open_file("EFI/BOOT/grub.cfg")
                .unwrap()
                .read_to_string(&mut s)
                .unwrap();
            assert_eq!(s, "search --label GOFORLINUX");
        }

        // Verify ISO 9660 readback directly through `AlignedSectorDevice`.
        {
            let iso_img =
                hadris_iso::read::IsoImage::open(PartitionSlice::new(&mut dev, p2_off, p2_len))
                    .unwrap();
            assert!(iso_img.supports_rrip());
            let entry = iso_img
                .find_path("casper/filesystem.squashfs")
                .unwrap()
                .unwrap();
            assert!(entry.is_multi_extent());
            assert_eq!(entry.total_size(), 40_000);
            assert_eq!(iso_img.read_file(&entry).unwrap(), vec![0x5Au8; 40_000]);
        }

        let raw = dev.into_inner().unwrap();
        assert!(raw.writes > 0);
    }

    #[test]
    fn non_4k_multiple_512e_capacity_places_backup_gpt_at_true_last_lba() {
        /// Emulates a 512e USB drive (`logical_sector = 512`, `physical_align = 4096`) whose
        /// total 512-byte sector count is NOT a multiple of 8 (`total_bytes % 4096 == 3 * 512`):
        /// interior I/O remains 4096-aligned while the final partial 4K block transfers exact
        /// 512-byte sectors without ever exceeding physical end-of-disk.
        struct Strict512eOddTailStorage {
            data: Vec<u8>,
            pos: u64,
        }
        impl Seek for Strict512eOddTailStorage {
            fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
                match pos {
                    SeekFrom::Start(off) => {
                        assert_eq!(off % 4096, 0, "seek offset {off} must stay 4K-aligned");
                        assert!(off <= self.data.len() as u64);
                        self.pos = off;
                        Ok(off)
                    }
                    other => panic!("unexpected non-Start seek: {other:?}"),
                }
            }
        }
        impl Read for Strict512eOddTailStorage {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                assert_eq!(self.pos % 4096, 0);
                let start = self.pos as usize;
                let end = start + buf.len();
                assert!(
                    end <= self.data.len(),
                    "read {start}..{end} past disk end {}",
                    self.data.len()
                );
                if end < self.data.len() {
                    assert_eq!(buf.len() % 4096, 0, "interior read must be 4K-aligned");
                } else {
                    assert_eq!(buf.len() % 512, 0, "tail read must be 512B-aligned");
                }
                buf.copy_from_slice(&self.data[start..end]);
                self.pos = end as u64;
                Ok(buf.len())
            }
        }
        impl Write for Strict512eOddTailStorage {
            fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
                assert_eq!(self.pos % 4096, 0);
                let start = self.pos as usize;
                let end = start + buf.len();
                assert!(
                    end <= self.data.len(),
                    "write {start}..{end} past disk end {}",
                    self.data.len()
                );
                if end < self.data.len() {
                    assert_eq!(buf.len() % 4096, 0, "interior write must be 4K-aligned");
                } else {
                    assert_eq!(buf.len() % 512, 0, "tail write must be 512B-aligned");
                }
                self.data[start..end].copy_from_slice(buf);
                self.pos = end as u64;
                Ok(buf.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }

        let total_bytes = 8 * 1024 * 1024 + 3 * 512; // total_lbas % 8 == 3
        let raw = Strict512eOddTailStorage {
            data: vec![0xCCu8; total_bytes],
            pos: 0,
        };
        let mut dev = AlignedSectorDevice::new(raw, total_bytes as u64, 4096).unwrap();
        let total_lbas = (total_bytes as u64) / gpt::LBA;
        let part = gpt::single_partition(total_lbas, gpt::BASIC_DATA, "GOFORLINUX");
        gpt::write_gpt(&mut dev, total_lbas, &[part], "odd-tail-512e").unwrap();

        let raw = dev.into_inner().unwrap();
        let mut cur = io::Cursor::new(&raw.data);
        let verified = gpt::verify_gpt(&mut cur, total_bytes as u64)
            .expect("Backup GPT must sit at physical last 512B LBA and verify cleanly");
        assert_eq!(verified.len(), 1);
        assert_eq!(verified[0].name, "GOFORLINUX");
    }

    #[test]
    fn sequential_unaligned_small_chunks_coalesce_without_per_chunk_rmw_reads() {
        // Regression ratchet for the 4 KiB RMW storm discovered on real Windows 10 + 4K USB drives:
        // writing 8 KiB sequential chunks starting at a half-page offset (0x800) must read at most
        // the single leading and single trailing partial 4K blocks — never 1 read per 8 KiB chunk!
        let mut raw = StrictAlignedStorage::new(8 * 1024 * 1024, 4096);
        raw.data.fill(0xAA);
        let mut dev = AlignedSectorDevice::new(raw, 8 * 1024 * 1024, 4096).unwrap();

        let start = 0x10_0800u64; // 2048 bytes into a 4096-byte sector
        dev.seek(SeekFrom::Start(start)).unwrap();
        let chunk = vec![0x55u8; 8192];
        let total_chunks = 512usize; // 4 MiB total
        for _ in 0..total_chunks {
            dev.write_all(&chunk).unwrap();
        }
        // Also append an unaligned 333-byte tail to verify trailing RMW preservation on flush.
        let tail = vec![0x77u8; 333];
        dev.write_all(&tail).unwrap();
        let raw = dev.into_inner().unwrap();

        assert!(
            raw.reads <= 2,
            "expected <= 2 partial-sector RMW reads for sequential stream, got {} reads",
            raw.reads
        );
        assert!(
            raw.writes <= 6,
            "expected ~4-5 coalesced 1 MiB writes for 4 MiB stream, got {} writes",
            raw.writes
        );

        let end = start as usize + total_chunks * 8192 + tail.len();
        assert!(raw.data[..start as usize].iter().all(|&b| b == 0xAA));
        assert!(
            raw.data[start as usize..end - tail.len()]
                .iter()
                .all(|&b| b == 0x55)
        );
        assert!(raw.data[end - tail.len()..end].iter().all(|&b| b == 0x77));
        assert!(raw.data[end..].iter().all(|&b| b == 0xAA));
    }

    #[test]
    fn unaligned_caller_slice_pointers_never_reach_raw_physical_device() {
        // Regression test for P0-03: odd-address (1-byte aligned) caller slices of >= 1 MiB
        // written/read at 4K-aligned offsets (and after unaligned prefix hits) must still hand
        // strictly 4096-byte-aligned buffer pointers to the underlying raw disk handle.
        let size = 4 * 1024 * 1024;
        let raw = StrictAlignedStorage::new(size, 4096);
        let mut dev = AlignedSectorDevice::new(raw, size as u64, 4096).unwrap();

        // Force odd 1-byte pointer alignment (`+1` offset inside backing vec).
        let backing_w: Vec<u8> = (0..(2 * 1024 * 1024 + 17))
            .map(|i| (i * 13 + 5) as u8)
            .collect();
        let odd_slice = &backing_w[1..1 + 2 * 1024 * 1024];
        assert_ne!(odd_slice.as_ptr() as usize % 4096, 0);

        dev.seek(SeekFrom::Start(4096)).unwrap();
        dev.write_all(odd_slice).unwrap();
        dev.flush().unwrap();

        // Also test reading a large span starting at an unaligned offset into an odd-pointer slice,
        // which hits the cached window prefix first and then shifts `rem` to another unaligned ptr.
        let mut backing_r = vec![0u8; 2 * 1024 * 1024 + 17];
        let odd_out = &mut backing_r[1..1 + 2 * 1024 * 1024];
        assert_ne!(odd_out.as_ptr() as usize % 4096, 0);
        dev.seek(SeekFrom::Start(4096)).unwrap();
        dev.read_exact(odd_out).unwrap();
        assert_eq!(odd_out, odd_slice);

        // Verify Drop flushes dirty writes even without an explicit `flush()`.
        let mut buf_drop = io::Cursor::new(vec![0u8; 16 * 1024]);
        {
            let mut drop_dev = AlignedSectorDevice::new(&mut buf_drop, 16 * 1024, 4096).unwrap();
            drop_dev.seek(SeekFrom::Start(512)).unwrap();
            drop_dev.write_all(b"DROP-FLUSHED").unwrap();
        }
        assert_eq!(&buf_drop.into_inner()[512..524], b"DROP-FLUSHED");
    }
}
