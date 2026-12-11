//! Write targets: a mounted directory (real USB on Windows) or an in-image FAT32 volume.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crate::UsbError;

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
        std::fs::create_dir_all(self.resolve(path))?;
        Ok(())
    }

    fn write_file(&mut self, path: &str, data: &mut dyn Read, len: u64) -> Result<(), UsbError> {
        let p = self.resolve(path);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut f = io::BufWriter::with_capacity(1 << 20, File::create(&p)?);
        copy_exact(data, &mut f, len, path)?;
        f.flush()?;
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
