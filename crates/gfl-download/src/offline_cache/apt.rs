//! Debian / Ubuntu `.deb` offline direct-package verification & staging helpers.

use gfl_schema::{AppInstaller, ResolvedNativeApp};

use super::direct::DirectPackageJob;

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

/// Extract all `DirectDeb` vendor package staging jobs from resolved native apps.
pub(super) fn collect_direct_deb_jobs(native_apps: &[ResolvedNativeApp]) -> Vec<DirectPackageJob> {
    native_apps
        .iter()
        .filter_map(|app| match &app.installer {
            AppInstaller::DirectDeb { url, sha256 } => Some(DirectPackageJob {
                app_id: app.id.clone(),
                url: url.clone(),
                ext: "deb",
                sha256: sha256.clone(),
            }),
            _ => None,
        })
        .collect()
}
