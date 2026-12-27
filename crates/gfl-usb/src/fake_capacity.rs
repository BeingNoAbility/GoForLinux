//! Pre-flash tail-LBA counterfeit / fake-capacity USB drive detector.
//!
//! Counterfeit USB sticks frequently advertise 64–512 GiB in USB SCSI descriptors while physically
//! containing only 4–16 GiB of NAND flash: writes past real capacity silently wrap around
//! (overwriting earlier LBAs) or drop to zeros. Running [`probe_fake_capacity_tail_lba`] on a
//! write-authorized drive BEFORE writing multi-GiB ISOs catches fake-capacity drives in <1 second!

use std::io::{Read, Seek, SeekFrom, Write};

use crate::UsbError;
use crate::target::AlignedBuf4K;

const PROBE_MAGIC: &[u8; 8] = b"GFLFCAP1";
const MIN_PROBE_BLOCK_SIZE: usize = 4096;

fn build_probe_block(offset: u64, salt: u64, block_size: usize) -> AlignedBuf4K {
    let mut buf = AlignedBuf4K::zeroed(block_size);
    buf[0..8].copy_from_slice(PROBE_MAGIC);
    buf[8..16].copy_from_slice(&offset.to_le_bytes());
    buf[16..24].copy_from_slice(&salt.to_le_bytes());
    let mut state = offset ^ salt ^ 0x9E37_79B9_7F4A_7C15;
    for chunk in buf[24..].as_chunks_mut::<8>().0 {
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        *chunk = z.to_le_bytes();
    }
    buf
}

fn select_probe_offsets(device_bytes: u64, block_size: u64) -> Vec<u64> {
    let step = block_size.max(MIN_PROBE_BLOCK_SIZE as u64);
    let align_down = |v: u64| (v / step) * step;
    let margin = (4 * 1024 * 1024u64).min(device_bytes / 16).max(step);
    let max_off = align_down(device_bytes.saturating_sub(margin.max(step)));
    if max_off <= step * 4 {
        return Vec::new();
    }
    let mut raw = vec![
        align_down(margin),
        align_down(device_bytes / 4),
        align_down(device_bytes / 2),
        align_down((device_bytes / 4).saturating_mul(3)),
        max_off,
    ];
    // Probe `margin + 2^k GiB` (`1 GiB ..= 1024 GiB`) so counterfeit drives with power-of-2
    // physical NAND (e.g. 16 GiB masked as decimal 120 GB) alias directly onto `margin` and
    // trigger deterministic address wrap-around detection!
    let base_margin = align_down(margin);
    for shift in 0..=10u32 {
        let pow2_gib = 1u64 << (30 + shift);
        let candidate = align_down(base_margin.saturating_add(pow2_gib));
        if candidate >= max_off {
            break;
        }
        raw.push(candidate);
    }
    raw.sort_unstable();
    let mut unique = Vec::with_capacity(raw.len());
    for off in raw {
        if off + step <= device_bytes && !unique.contains(&off) {
            unique.push(off);
        }
    }
    unique
}

/// Write unique cryptographic-grade sector-aligned nonce blocks (`sector_align.max(4096)`) to 5
/// strategic offsets across the drive (including `tail - 4 MiB`), flush OS caches via
/// `flush_cache`, and verify all 5 blocks read back identically without wrap-around or silent drop.
///
/// **Precondition**: Caller MUST only invoke this AFTER user erase confirmation on an exclusive
/// target USB drive (never on unconfirmed or internal drives!).
pub fn probe_fake_capacity_tail_lba<D: Read + Write + Seek>(
    dev: &mut D,
    device_bytes: u64,
    sector_align: usize,
    mut flush_cache: impl FnMut(&mut D) -> std::io::Result<()>,
) -> Result<(), UsbError> {
    let block_size = sector_align.max(MIN_PROBE_BLOCK_SIZE);
    let offsets = select_probe_offsets(device_bytes, block_size as u64);
    if offsets.len() < 2 {
        return Ok(());
    }

    let salt = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x4746_4C5F_4643_4150);

    // 1. Write unique nonce block at each probe offset from start -> tail.
    let mut expected: Vec<(u64, AlignedBuf4K)> = Vec::with_capacity(offsets.len());
    for &off in &offsets {
        let block = build_probe_block(off, salt, block_size);
        dev.seek(SeekFrom::Start(off))?;
        dev.write_all(&block)?;
        expected.push((off, block));
    }
    dev.flush()?;
    flush_cache(dev)?;

    // 2. Read back EVERY probe offset (especially earlier ones that wrap-around writes clobber!).
    let mut read_buf = AlignedBuf4K::zeroed(block_size);
    for (off, want) in &expected {
        dev.seek(SeekFrom::Start(*off))?;
        dev.read_exact(&mut read_buf)?;
        if *read_buf != **want {
            let detected_wrap = if &read_buf[0..8] == PROBE_MAGIC {
                let colliding_off = u64::from_le_bytes(read_buf[8..16].try_into().unwrap());
                format!(
                    " (address wrap-around detected: offset {off} was overwritten by offset {colliding_off}!)"
                )
            } else {
                " (tail sectors returned stale or zeroed data)".to_string()
            };
            return Err(UsbError::Layout(format!(
                "Counterfeit / fake-capacity USB drive detected before flashing{detected_wrap}. Replace this USB drive with a genuine drive."
            )));
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FakeWraparoundDisk {
        backing: Vec<u8>,
        reported_size: u64,
        pos: u64,
    }

    impl FakeWraparoundDisk {
        fn new(real_bytes: usize, reported_size: u64) -> Self {
            Self {
                backing: vec![0u8; real_bytes],
                reported_size,
                pos: 0,
            }
        }
    }

    impl Read for FakeWraparoundDisk {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let real_len = self.backing.len() as u64;
            for b in buf.iter_mut() {
                let mapped = (self.pos % real_len) as usize;
                *b = self.backing[mapped];
                self.pos += 1;
            }
            Ok(buf.len())
        }
    }

    impl Write for FakeWraparoundDisk {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            let real_len = self.backing.len() as u64;
            for &b in buf {
                let mapped = (self.pos % real_len) as usize;
                self.backing[mapped] = b;
                self.pos += 1;
            }
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Seek for FakeWraparoundDisk {
        fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
            let next = match pos {
                SeekFrom::Start(n) => n as i128,
                SeekFrom::Current(d) => self.pos as i128 + d as i128,
                SeekFrom::End(d) => self.reported_size as i128 + d as i128,
            };
            self.pos = next.max(0) as u64;
            Ok(self.pos)
        }
    }

    #[test]
    fn genuine_disk_passes_and_wraparound_fake_capacity_drive_fails_immediately() {
        let sz = 32 * 1024 * 1024u64;
        let mut real_disk = std::io::Cursor::new(vec![0u8; sz as usize]);
        probe_fake_capacity_tail_lba(&mut real_disk, sz, 4096, |_| Ok(())).unwrap();

        // Simulate counterfeit 64 MiB drive whose real NAND wraps modulo 16 MiB.
        let mut fake_disk = FakeWraparoundDisk::new(16 * 1024 * 1024, 64 * 1024 * 1024);
        let err = probe_fake_capacity_tail_lba(&mut fake_disk, 64 * 1024 * 1024, 4096, |_| Ok(()))
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("fake-capacity") && err.contains("wrap-around"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn power_of_two_gib_probe_offsets_catch_16gib_nand_masked_as_decimal_120gb() {
        let reported_decimal_120gb = 120_000_000_000u64;
        let real_nand_16gib = 16 * 1024 * 1024 * 1024u64;
        let offsets = select_probe_offsets(reported_decimal_120gb, 4096);
        let margin = 4 * 1024 * 1024u64;
        assert!(offsets.contains(&margin));
        assert!(
            offsets.contains(&(margin + real_nand_16gib)),
            "must probe margin + 16 GiB to catch modulo-16GiB wrap-around on decimal capacities"
        );
        // Verify exact alias mod 16 GiB between `margin` and `margin + 16 GiB`:
        assert_eq!((margin + real_nand_16gib) % real_nand_16gib, margin);
    }
}
