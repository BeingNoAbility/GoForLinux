//! Fedora / RHEL `.rpm` offline direct-package verification & staging helpers.

use gfl_schema::{AppInstaller, ResolvedNativeApp};

use super::direct::DirectPackageJob;

/// Standard RPM binary package lead magic (`0xEDABEEDB`).
pub(super) const RPM_LEAD_MAGIC: &[u8] = &[0xED, 0xAB, 0xEE, 0xDB];

/// Verify that the leading bytes of a downloaded `.rpm` package start with the standard
/// RPM lead magic bytes (`0xEDABEEDB`).
pub(super) fn verify_rpm_magic(prefix: &[u8]) -> Result<(), String> {
    if prefix.starts_with(RPM_LEAD_MAGIC) {
        Ok(())
    } else {
        Err("downloaded `.rpm` lacks RPM `0xEDABEEDB` lead magic header".into())
    }
}

/// Extract all `DirectRpm` vendor package staging jobs from resolved native apps.
pub(super) fn collect_direct_rpm_jobs(native_apps: &[ResolvedNativeApp]) -> Vec<DirectPackageJob> {
    native_apps
        .iter()
        .filter_map(|app| match &app.installer {
            AppInstaller::DirectRpm { url, sha256 } => Some(DirectPackageJob {
                app_id: app.id.clone(),
                url: url.clone(),
                ext: "rpm",
                sha256: sha256.clone(),
            }),
            _ => None,
        })
        .collect()
}
