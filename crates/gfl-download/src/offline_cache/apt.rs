//! Debian / Ubuntu `.deb` archive magic verification (Wave 2 hosts the pure-Rust `resolvo`
//! live APT solver + GPG-verified `InRelease` downloader here).

/// Debian `ar` archive lead magic (`!<arch>\n`).
pub(super) const DEB_ARCHIVE_MAGIC: &[u8] = b"!<arch>\n";

/// Verify that the leading bytes of a downloaded `.deb` package start with the standard
/// Debian `ar` archive signature (`!<arch>\n`).
pub(super) fn verify_deb_magic(prefix: &[u8]) -> Result<(), String> {
    if prefix.starts_with(DEB_ARCHIVE_MAGIC) {
        Ok(())
    } else {
        Err("downloaded `.deb` lacks Debian `!<arch>` archive magic header".into())
    }
}
