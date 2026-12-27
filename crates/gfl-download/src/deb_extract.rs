//! Pure-Rust `.deb` package extraction, APT `InRelease` / `Packages.{xz,gz,zst}` parsing,
//! and GPG-verified paired Ubuntu 26.04 UEFI Secure Boot binary fetching (`shim-signed` +
//! `grub-efi-amd64-signed`).

use std::collections::BTreeMap;
use std::io::{BufReader, Cursor, Read, Write};
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use flate2::read::GzDecoder;
use gfl_http::{join_url, read_bounded_bytes};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::DownloadError;
use crate::openpgp::{TrustedKeyring, ubuntu_archive_keyring};

const MAX_INRELEASE_BYTES: usize = 2 * 1024 * 1024;
const MAX_PACKAGES_COMPRESSED_BYTES: usize = 32 * 1024 * 1024;
const MAX_PACKAGES_DECOMPRESSED_BYTES: usize = 192 * 1024 * 1024;
const MAX_EFI_DEB_BYTES: usize = 32 * 1024 * 1024;
const MAX_DEB_TAR_BYTES: usize = 128 * 1024 * 1024;
const MAX_EXTRACTED_MEMBER_BYTES: usize = 32 * 1024 * 1024;
const CACHED_EFI_TTL_SECS: u64 = 7 * 24 * 60 * 60;

/// Streaming output cap preventing compressed `.xz` decompression bombs from exhausting RAM.
struct BoundedWriter {
    buf: Vec<u8>,
    max_bytes: usize,
}

impl BoundedWriter {
    fn new(max_bytes: usize) -> Self {
        Self {
            buf: Vec::new(),
            max_bytes,
        }
    }
}

impl Write for BoundedWriter {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        if self.buf.len().saturating_add(data.len()) > self.max_bytes {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("decompressed payload exceeds {}-byte cap", self.max_bytes),
            ));
        }
        self.buf.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Paired same-repo Canonical UEFI Secure Boot binaries fetched from GPG-verified Ubuntu APT.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairedEfiBinaries {
    pub shim_x64: Vec<u8>,
    pub mm_x64: Vec<u8>,
    pub grub_x64: Vec<u8>,
    pub shim_version: String,
    pub grub_version: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct CachedEfiManifest {
    schema_version: u32,
    codename: String,
    #[serde(default)]
    fetched_at_unix: u64,
    shim_version: String,
    grub_version: String,
    shim_sha256: String,
    mm_sha256: String,
    grub_sha256: String,
}

/// Decompress an APT index (`Packages.xz`, `Packages.gz`, `Packages.zst`, or raw `Packages`)
/// with a strict streaming decompressed size cap.
pub fn decompress_apt_index(raw: &[u8], path_hint: &str) -> Result<String, DownloadError> {
    let lower = path_hint.to_ascii_lowercase();
    let out = if lower.ends_with(".xz") {
        let mut cursor = BufReader::new(Cursor::new(raw));
        let mut writer = BoundedWriter::new(MAX_PACKAGES_DECOMPRESSED_BYTES);
        lzma_rs::xz_decompress(&mut cursor, &mut writer).map_err(|e| {
            DownloadError::Checksum(format!("XZ decompression failed for `{path_hint}`: {e}"))
        })?;
        writer.buf
    } else if lower.ends_with(".gz") {
        let mut dec = GzDecoder::new(Cursor::new(raw));
        let mut buf = Vec::new();
        dec.by_ref()
            .take((MAX_PACKAGES_DECOMPRESSED_BYTES as u64) + 1)
            .read_to_end(&mut buf)?;
        if buf.len() > MAX_PACKAGES_DECOMPRESSED_BYTES {
            return Err(DownloadError::Checksum(format!(
                "decompressed `{path_hint}` exceeds {} MiB cap",
                MAX_PACKAGES_DECOMPRESSED_BYTES / (1024 * 1024)
            )));
        }
        buf
    } else if lower.ends_with(".zst") {
        let mut dec = ruzstd::decoding::StreamingDecoder::new(Cursor::new(raw)).map_err(|e| {
            DownloadError::Checksum(format!("Zstd init failed for `{path_hint}`: {e}"))
        })?;
        let mut buf = Vec::new();
        dec.by_ref()
            .take((MAX_PACKAGES_DECOMPRESSED_BYTES as u64) + 1)
            .read_to_end(&mut buf)?;
        if buf.len() > MAX_PACKAGES_DECOMPRESSED_BYTES {
            return Err(DownloadError::Checksum(format!(
                "decompressed `{path_hint}` exceeds {} MiB cap",
                MAX_PACKAGES_DECOMPRESSED_BYTES / (1024 * 1024)
            )));
        }
        buf
    } else {
        if raw.len() > MAX_PACKAGES_DECOMPRESSED_BYTES {
            return Err(DownloadError::Checksum(format!(
                "`{path_hint}` exceeds {} MiB cap",
                MAX_PACKAGES_DECOMPRESSED_BYTES / (1024 * 1024)
            )));
        }
        raw.to_vec()
    };
    String::from_utf8(out)
        .map_err(|e| DownloadError::Checksum(format!("APT index `{path_hint}` is not UTF-8: {e}")))
}

/// Extract requested files from a Debian `.deb` archive purely in Rust (`ar` + `tar` +
/// `zstd`/`xz`/`gzip`). Matches entry paths ending with any suffix in `wanted_suffixes`.
pub fn extract_deb_files(
    deb_bytes: &[u8],
    wanted_suffixes: &[&str],
) -> Result<BTreeMap<String, Vec<u8>>, DownloadError> {
    let mut archive = ar::Archive::new(Cursor::new(deb_bytes));
    let mut data_member: Option<(String, Vec<u8>)> = None;
    while let Some(entry_res) = archive.next_entry() {
        let mut entry = entry_res
            .map_err(|e| DownloadError::Checksum(format!("corrupt .deb ar header: {e}")))?;
        let name = String::from_utf8_lossy(entry.header().identifier())
            .trim_end_matches('/')
            .to_string();
        if name.starts_with("data.tar") {
            let mut raw = Vec::new();
            entry
                .by_ref()
                .take((MAX_EFI_DEB_BYTES as u64) + 1)
                .read_to_end(&mut raw)?;
            if raw.len() > MAX_EFI_DEB_BYTES {
                return Err(DownloadError::Checksum(
                    ".deb data.tar member exceeds safety cap".into(),
                ));
            }
            data_member = Some((name, raw));
            break;
        }
    }
    let (member_name, raw_tar) = data_member
        .ok_or_else(|| DownloadError::Checksum(".deb archive missing data.tar.* member".into()))?;

    let tar_bytes = if member_name.ends_with(".zst") {
        let mut dec = ruzstd::decoding::StreamingDecoder::new(Cursor::new(&raw_tar))
            .map_err(|e| DownloadError::Checksum(format!("zstd decode {member_name}: {e}")))?;
        let mut out = Vec::new();
        dec.by_ref()
            .take((MAX_DEB_TAR_BYTES as u64) + 1)
            .read_to_end(&mut out)?;
        if out.len() > MAX_DEB_TAR_BYTES {
            return Err(DownloadError::Checksum(format!(
                "decompressed `{member_name}` exceeds {} MiB cap",
                MAX_DEB_TAR_BYTES / (1024 * 1024)
            )));
        }
        out
    } else if member_name.ends_with(".xz") {
        let mut cursor = BufReader::new(Cursor::new(&raw_tar));
        let mut writer = BoundedWriter::new(MAX_DEB_TAR_BYTES);
        lzma_rs::xz_decompress(&mut cursor, &mut writer)
            .map_err(|e| DownloadError::Checksum(format!("xz decode {member_name}: {e}")))?;
        writer.buf
    } else if member_name.ends_with(".gz") {
        let mut dec = GzDecoder::new(Cursor::new(&raw_tar));
        let mut out = Vec::new();
        dec.by_ref()
            .take((MAX_DEB_TAR_BYTES as u64) + 1)
            .read_to_end(&mut out)?;
        if out.len() > MAX_DEB_TAR_BYTES {
            return Err(DownloadError::Checksum(format!(
                "decompressed `{member_name}` exceeds {} MiB cap",
                MAX_DEB_TAR_BYTES / (1024 * 1024)
            )));
        }
        out
    } else if member_name == "data.tar" {
        if raw_tar.len() > MAX_DEB_TAR_BYTES {
            return Err(DownloadError::Checksum(format!(
                "`{member_name}` exceeds {} MiB cap",
                MAX_DEB_TAR_BYTES / (1024 * 1024)
            )));
        }
        raw_tar
    } else {
        return Err(DownloadError::Checksum(format!(
            "unsupported .deb compression format `{member_name}`"
        )));
    };

    let mut tar = tar::Archive::new(Cursor::new(tar_bytes));
    let mut found = BTreeMap::new();
    for entry_res in tar.entries()? {
        let mut entry = entry_res?;
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let path_str = entry
            .path()?
            .to_string_lossy()
            .trim_start_matches("./")
            .to_string();
        for &suffix in wanted_suffixes {
            let norm = suffix.trim_start_matches('/');
            if path_str == norm || path_str.ends_with(&format!("/{norm}")) {
                let mut content = Vec::new();
                entry
                    .by_ref()
                    .take((MAX_EXTRACTED_MEMBER_BYTES as u64) + 1)
                    .read_to_end(&mut content)?;
                if content.len() > MAX_EXTRACTED_MEMBER_BYTES {
                    return Err(DownloadError::Checksum(format!(
                        "extracted `{path_str}` exceeds safety cap"
                    )));
                }
                found.insert(norm.to_string(), content);
            }
        }
    }
    Ok(found)
}

/// Parse the `SHA256:` hash section of an APT `InRelease` / `Release` document into
/// `relative_path -> (lowercase_sha256_hex, size_bytes)`.
pub fn parse_inrelease_sha256(release_text: &str) -> BTreeMap<String, (String, u64)> {
    let mut map = BTreeMap::new();
    let mut in_sha256 = false;
    for line in release_text.lines() {
        if line.starts_with("SHA256:") {
            in_sha256 = true;
            continue;
        }
        if in_sha256 {
            if !line.starts_with([' ', '\t']) {
                in_sha256 = false;
                continue;
            }
            let mut parts = line.split_whitespace();
            if let (Some(hash), Some(size_s), Some(rel)) =
                (parts.next(), parts.next(), parts.next())
                && hash.len() == 64
                && hash.bytes().all(|b| b.is_ascii_hexdigit())
                && let Ok(sz) = size_s.parse::<u64>()
            {
                map.insert(rel.to_string(), (hash.to_ascii_lowercase(), sz));
            }
        }
    }
    map
}

/// Minimal APT package entry extracted from a `Packages` index.
#[derive(Debug, Clone)]
pub struct SimpleAptDebRef {
    pub package: String,
    pub version: String,
    pub architecture: String,
    pub filename: String,
    pub sha256: String,
    pub size: u64,
}

/// Find the latest entry for `package_name` (`amd64` or `all`) inside a Debian `Packages` text.
pub fn find_deb_in_packages_index(
    packages_text: &str,
    package_name: &str,
) -> Option<SimpleAptDebRef> {
    let mut best: Option<SimpleAptDebRef> = None;
    for stanza in packages_text.split("\n\n") {
        let mut pkg = "";
        let mut ver = "";
        let mut arch = "";
        let mut filename = "";
        let mut sha256 = "";
        let mut size: u64 = 0;
        for line in stanza.lines() {
            if let Some((k, v)) = line.split_once(':') {
                let val = v.trim();
                match k {
                    "Package" => pkg = val,
                    "Version" => ver = val,
                    "Architecture" => arch = val,
                    "Filename" => filename = val,
                    "SHA256" => sha256 = val,
                    "Size" => size = val.parse().unwrap_or(0),
                    _ => {}
                }
            }
        }
        if pkg == package_name
            && matches!(arch, "amd64" | "all")
            && !filename.is_empty()
            && sha256.len() == 64
        {
            let cand = SimpleAptDebRef {
                package: pkg.to_string(),
                version: ver.to_string(),
                architecture: arch.to_string(),
                filename: filename.to_string(),
                sha256: sha256.to_ascii_lowercase(),
                size,
            };
            let take = match &best {
                None => true,
                Some(prev) => {
                    crate::apt_solver::compare_deb_versions(&cand.version, &prev.version).is_gt()
                }
            };
            if take {
                best = Some(cand);
            }
        }
    }
    best
}

fn sha256_hex(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}

async fn fetch_bytes_verified(
    client: &reqwest::Client,
    url: &str,
    max_bytes: usize,
    expected_sha256: Option<&str>,
) -> Result<Vec<u8>, DownloadError> {
    let resp = client
        .get(url)
        .timeout(Duration::from_secs(60))
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| DownloadError::Checksum(format!("GET {url}: {e}")))?;
    let bytes = read_bounded_bytes(resp, max_bytes, false, None, None)
        .await
        .map_err(|e| DownloadError::Checksum(format!("read {url}: {e}")))?;
    if let Some(exp) = expected_sha256 {
        let actual = sha256_hex(&bytes);
        if !actual.eq_ignore_ascii_case(exp) {
            return Err(DownloadError::ChecksumMismatch {
                expected: exp.to_ascii_lowercase(),
                actual,
            });
        }
    }
    Ok(bytes)
}

/// Parse an APT RFC 2822 UTC timestamp (e.g. `Mon, 28 Dec 2026 12:00:00 UTC` or `+0000`)
/// into Unix epoch seconds using Howard Hinnant's civil-to-days formula.
pub(crate) fn parse_rfc2822_utc_unix(raw: &str) -> Option<u64> {
    let s = raw.trim();
    let body = s.split_once(',').map(|(_, r)| r.trim()).unwrap_or(s);
    let parts: Vec<&str> = body.split_whitespace().collect();
    if parts.len() < 5 {
        return None;
    }
    let day: i64 = parts[0].parse().ok()?;
    let month: i64 = match parts[1].to_ascii_lowercase().as_str() {
        "jan" => 1,
        "feb" => 2,
        "mar" => 3,
        "apr" => 4,
        "may" => 5,
        "jun" => 6,
        "jul" => 7,
        "aug" => 8,
        "sep" => 9,
        "oct" => 10,
        "nov" => 11,
        "dec" => 12,
        _ => return None,
    };
    let year: i64 = parts[2].parse().ok()?;
    let time_parts: Vec<&str> = parts[3].split(':').collect();
    if time_parts.len() != 3 {
        return None;
    }
    let hh: i64 = time_parts[0].parse().ok()?;
    let mm: i64 = time_parts[1].parse().ok()?;
    let ss: i64 = time_parts[2].parse().ok()?;
    if !(1..=31).contains(&day)
        || !(0..24).contains(&hh)
        || !(0..60).contains(&mm)
        || !(0..=60).contains(&ss)
    {
        return None;
    }
    let tz_offset_secs: i64 = match parts[4].to_ascii_uppercase().as_str() {
        "UTC" | "GMT" | "Z" | "+0000" | "-0000" => 0,
        other if other.len() == 5 && (other.starts_with('+') || other.starts_with('-')) => {
            let sign = if other.starts_with('-') { -1i64 } else { 1i64 };
            let th: i64 = other[1..3].parse().ok()?;
            let tm: i64 = other[3..5].parse().ok()?;
            sign * (th * 3600 + tm * 60)
        }
        _ => return None,
    };
    let y = year - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days_since_epoch = era * 146_097 + doe - 719_468;
    let secs = days_since_epoch * 86_400 + hh * 3600 + mm * 60 + ss - tz_offset_secs;
    u64::try_from(secs).ok()
}

fn validate_apt_release_metadata(
    release_text: &str,
    requested_suite: &str,
    now_unix: u64,
) -> Result<(), DownloadError> {
    let mut suite: Option<&str> = None;
    let mut codename: Option<&str> = None;
    let mut valid_until: Option<&str> = None;

    for line in release_text.lines() {
        if line.starts_with([' ', '\t']) {
            continue;
        }
        if let Some((k, v)) = line.split_once(':') {
            let val = v.trim();
            match k.trim() {
                "Suite" => suite = Some(val),
                "Codename" => codename = Some(val),
                "Valid-Until" => valid_until = Some(val),
                "SHA256" | "MD5Sum" | "SHA512" => break,
                _ => {}
            }
        }
    }

    let matches_suite = suite == Some(requested_suite) || codename == Some(requested_suite);
    if !matches_suite {
        return Err(DownloadError::Checksum(format!(
            "APT Release Suite/Codename mismatch: requested `{requested_suite}`, got Suite={suite:?} Codename={codename:?}"
        )));
    }
    if let Some(vu) = valid_until {
        let exp_unix = parse_rfc2822_utc_unix(vu).ok_or_else(|| {
            DownloadError::Checksum(format!("unparseable APT Valid-Until header `{vu}`"))
        })?;
        if now_unix > exp_unix {
            return Err(DownloadError::Checksum(format!(
                "APT Release metadata expired (Valid-Until: `{vu}`)"
            )));
        }
    }
    Ok(())
}

/// Download and OpenPGP-verify `dists/{suite}/InRelease` (falling back to `Release` +
/// `Release.gpg` for third-party vendor APT repositories such as Google Chrome or Microsoft),
/// enforcing `Suite`/`Codename` match and `Valid-Until` freshness against replay/freeze attacks.
pub async fn fetch_verified_apt_release(
    client: &reqwest::Client,
    repo_base: &str,
    suite: &str,
    keyring: &TrustedKeyring,
) -> Result<String, DownloadError> {
    let now_unix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let inrelease_url = join_url(repo_base, &format!("dists/{suite}/InRelease"));
    if let Ok(raw) = fetch_bytes_verified(client, &inrelease_url, MAX_INRELEASE_BYTES, None).await {
        let text = String::from_utf8(raw).map_err(|e| {
            DownloadError::Checksum(format!("InRelease at `{inrelease_url}` is not UTF-8: {e}"))
        })?;
        let verified = keyring.verify_clearsigned(&text)?;
        validate_apt_release_metadata(&verified, suite, now_unix)?;
        return Ok(verified);
    }
    let release_url = join_url(repo_base, &format!("dists/{suite}/Release"));
    let sig_url = join_url(repo_base, &format!("dists/{suite}/Release.gpg"));
    let rel_bytes = fetch_bytes_verified(client, &release_url, MAX_INRELEASE_BYTES, None).await?;
    let sig_bytes = fetch_bytes_verified(client, &sig_url, 256 * 1024, None).await?;
    keyring.verify_detached(&rel_bytes, &sig_bytes)?;
    let verified = String::from_utf8(rel_bytes).map_err(|e| {
        DownloadError::Checksum(format!("Release at `{release_url}` is not UTF-8: {e}"))
    })?;
    validate_apt_release_metadata(&verified, suite, now_unix)?;
    Ok(verified)
}

fn load_cached_efi_binaries(cache_dir: &Path, codename: &str) -> Option<PairedEfiBinaries> {
    let dir = cache_dir.join("efi-boot").join(codename);
    let raw = std::fs::read_to_string(dir.join("efi-manifest.json")).ok()?;
    let m: CachedEfiManifest = serde_json::from_str(&raw).ok()?;
    let now_unix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    if m.schema_version != 2
        || m.codename != codename
        || m.fetched_at_unix == 0
        || now_unix.saturating_sub(m.fetched_at_unix) > CACHED_EFI_TTL_SECS
    {
        return None;
    }
    let shim = std::fs::read(dir.join("shimx64.efi.dualsigned")).ok()?;
    let mm = std::fs::read(dir.join("mmx64.efi")).ok()?;
    let grub = std::fs::read(dir.join("grubx64.efi.signed")).ok()?;
    if !shim.starts_with(b"MZ") || !mm.starts_with(b"MZ") || !grub.starts_with(b"MZ") {
        return None;
    }
    if !sha256_hex(&shim).eq_ignore_ascii_case(&m.shim_sha256)
        || !sha256_hex(&mm).eq_ignore_ascii_case(&m.mm_sha256)
        || !sha256_hex(&grub).eq_ignore_ascii_case(&m.grub_sha256)
    {
        return None;
    }
    Some(PairedEfiBinaries {
        shim_x64: shim,
        mm_x64: mm,
        grub_x64: grub,
        shim_version: m.shim_version,
        grub_version: m.grub_version,
    })
}

fn save_cached_efi_binaries(
    cache_dir: &Path,
    codename: &str,
    bins: &PairedEfiBinaries,
) -> std::io::Result<()> {
    let dir = cache_dir.join("efi-boot").join(codename);
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join("shimx64.efi.dualsigned"), &bins.shim_x64)?;
    std::fs::write(dir.join("mmx64.efi"), &bins.mm_x64)?;
    std::fs::write(dir.join("grubx64.efi.signed"), &bins.grub_x64)?;
    let now_unix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let manifest = CachedEfiManifest {
        schema_version: 2,
        codename: codename.to_string(),
        fetched_at_unix: now_unix,
        shim_version: bins.shim_version.clone(),
        grub_version: bins.grub_version.clone(),
        shim_sha256: sha256_hex(&bins.shim_x64),
        mm_sha256: sha256_hex(&bins.mm_x64),
        grub_sha256: sha256_hex(&bins.grub_x64),
    };
    let json = serde_json::to_vec_pretty(&manifest).map_err(std::io::Error::other)?;
    std::fs::write(dir.join("efi-manifest.json"), json)?;
    Ok(())
}

/// Fetch (or load from verified local cache) paired same-repo Canonical UEFI Secure Boot
/// binaries (`shimx64.efi.dualsigned`, `mmx64.efi`, `grubx64.efi.signed`) from GPG-verified
/// Ubuntu APT `InRelease` -> `main/binary-amd64/Packages.xz` -> `shim-signed` &
/// `grub-efi-amd64-signed` `.deb`s.
pub async fn fetch_paired_ubuntu_efi_binaries(
    client: &reqwest::Client,
    mirror_bases: &[String],
    codename: &str,
    cache_dir: Option<&Path>,
) -> Result<PairedEfiBinaries, DownloadError> {
    if let Some(dir) = cache_dir
        && let Some(cached) = load_cached_efi_binaries(dir, codename)
    {
        return Ok(cached);
    }

    let keyring = ubuntu_archive_keyring();
    let mut errors = Vec::new();
    for mirror in mirror_bases {
        match fetch_paired_efi_from_mirror(client, mirror, codename, keyring).await {
            Ok(bins) => {
                if let Some(dir) = cache_dir {
                    let _ = save_cached_efi_binaries(dir, codename, &bins);
                }
                return Ok(bins);
            }
            Err(e) => errors.push(format!("{mirror}: {e}")),
        }
    }
    Err(DownloadError::AllMirrorsFailed(errors.join("; ")))
}

async fn fetch_paired_efi_from_mirror(
    client: &reqwest::Client,
    mirror: &str,
    codename: &str,
    keyring: &TrustedKeyring,
) -> Result<PairedEfiBinaries, DownloadError> {
    let verified_release = fetch_verified_apt_release(client, mirror, codename, keyring).await?;
    let hashes = parse_inrelease_sha256(&verified_release);

    let (idx_rel, (idx_sha, _)) = [
        "main/binary-amd64/Packages.xz",
        "main/binary-amd64/Packages.gz",
        "main/binary-amd64/Packages",
    ]
    .into_iter()
    .find_map(|rel| hashes.get(rel).map(|entry| (rel, entry.clone())))
    .ok_or_else(|| {
        DownloadError::Checksum(format!(
            "InRelease for `{codename}` missing main/binary-amd64/Packages.{{xz,gz}}"
        ))
    })?;

    let idx_url = join_url(mirror, &format!("dists/{codename}/{idx_rel}"));
    let idx_raw = fetch_bytes_verified(
        client,
        &idx_url,
        MAX_PACKAGES_COMPRESSED_BYTES,
        Some(&idx_sha),
    )
    .await?;
    let packages_txt = decompress_apt_index(&idx_raw, idx_rel)?;

    let shim_ref = find_deb_in_packages_index(&packages_txt, "shim-signed").ok_or_else(|| {
        DownloadError::Checksum("shim-signed not found in Ubuntu Packages".into())
    })?;
    let grub_ref =
        find_deb_in_packages_index(&packages_txt, "grub-efi-amd64-signed").ok_or_else(|| {
            DownloadError::Checksum("grub-efi-amd64-signed not found in Ubuntu Packages".into())
        })?;

    let shim_deb = fetch_bytes_verified(
        client,
        &join_url(mirror, &shim_ref.filename),
        MAX_EFI_DEB_BYTES,
        Some(&shim_ref.sha256),
    )
    .await?;
    let grub_deb = fetch_bytes_verified(
        client,
        &join_url(mirror, &grub_ref.filename),
        MAX_EFI_DEB_BYTES,
        Some(&grub_ref.sha256),
    )
    .await?;

    let shim_files = extract_deb_files(
        &shim_deb,
        &[
            "usr/lib/shim/shimx64.efi.dualsigned",
            "usr/lib/shim/shimx64.efi.signed",
            "usr/lib/shim/mmx64.efi",
        ],
    )?;
    let grub_files = extract_deb_files(
        &grub_deb,
        &["usr/lib/grub/x86_64-efi-signed/grubx64.efi.signed"],
    )?;

    let shim_x64 = shim_files
        .get("usr/lib/shim/shimx64.efi.dualsigned")
        .or_else(|| shim_files.get("usr/lib/shim/shimx64.efi.signed"))
        .cloned()
        .ok_or_else(|| {
            DownloadError::Checksum("shim-signed .deb missing shimx64.efi.dualsigned".into())
        })?;
    let mm_x64 = shim_files
        .get("usr/lib/shim/mmx64.efi")
        .cloned()
        .ok_or_else(|| DownloadError::Checksum("shim-signed .deb missing mmx64.efi".into()))?;
    let grub_x64 = grub_files
        .get("usr/lib/grub/x86_64-efi-signed/grubx64.efi.signed")
        .cloned()
        .ok_or_else(|| {
            DownloadError::Checksum("grub-efi-amd64-signed .deb missing grubx64.efi.signed".into())
        })?;

    if !shim_x64.starts_with(b"MZ") || !mm_x64.starts_with(b"MZ") || !grub_x64.starts_with(b"MZ") {
        return Err(DownloadError::Checksum(
            "extracted UEFI Secure Boot binary lacks PE/COFF MZ header".into(),
        ));
    }

    Ok(PairedEfiBinaries {
        shim_x64,
        mm_x64,
        grub_x64,
        shim_version: shim_ref.version,
        grub_version: grub_ref.version,
    })
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use flate2::Compression;
    use flate2::write::GzEncoder;

    use super::*;

    fn build_synthetic_deb_gz(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut tar_buf = Vec::new();
        {
            let mut tar_builder = tar::Builder::new(&mut tar_buf);
            for (path, data) in entries {
                let mut hdr = tar::Header::new_gnu();
                hdr.set_size(data.len() as u64);
                hdr.set_mode(0o644);
                hdr.set_cksum();
                tar_builder.append_data(&mut hdr, path, *data).unwrap();
            }
            tar_builder.finish().unwrap();
        }
        let mut gz = GzEncoder::new(Vec::new(), Compression::fast());
        gz.write_all(&tar_buf).unwrap();
        let data_gz = gz.finish().unwrap();

        let mut deb = Vec::new();
        {
            let mut ar_builder = ar::Builder::new(&mut deb);
            let mut h1 = ar::Header::new(b"debian-binary".to_vec(), 4);
            h1.set_mode(0o644);
            ar_builder.append(&h1, Cursor::new(b"2.0\n")).unwrap();
            let mut h2 = ar::Header::new(b"data.tar.gz".to_vec(), data_gz.len() as u64);
            h2.set_mode(0o644);
            ar_builder.append(&h2, Cursor::new(&data_gz)).unwrap();
        }
        deb
    }

    #[test]
    fn extracts_files_from_deb_and_parses_inrelease_and_packages() {
        let deb = build_synthetic_deb_gz(&[
            ("./usr/lib/shim/shimx64.efi.dualsigned", b"MZ_SHIM_TEST"),
            ("./usr/lib/shim/mmx64.efi", b"MZ_MM_TEST"),
        ]);
        let files = extract_deb_files(
            &deb,
            &[
                "usr/lib/shim/shimx64.efi.dualsigned",
                "usr/lib/shim/mmx64.efi",
            ],
        )
        .unwrap();
        assert_eq!(
            files.get("usr/lib/shim/shimx64.efi.dualsigned").unwrap(),
            b"MZ_SHIM_TEST"
        );
        assert_eq!(files.get("usr/lib/shim/mmx64.efi").unwrap(), b"MZ_MM_TEST");

        let inrel = "\
Origin: Ubuntu
Suite: resolute
SHA256:
 0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef 420 main/binary-amd64/Packages.xz
";
        let map = parse_inrelease_sha256(inrel);
        assert_eq!(
            map.get("main/binary-amd64/Packages.xz"),
            Some(&(
                "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef".to_string(),
                420
            ))
        );

        let pkgs = "\
Package: shim-signed
Architecture: amd64
Version: 1.58+15.8-0ubuntu1
Filename: pool/main/s/shim-signed/shim-signed_1.58_amd64.deb
Size: 100
SHA256: aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa

Package: shim-signed
Architecture: amd64
Version: 1.59+15.8-0ubuntu1
Filename: pool/main/s/shim-signed/shim-signed_1.59_amd64.deb
Size: 101
SHA256: bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb
";
        let picked = find_deb_in_packages_index(pkgs, "shim-signed").unwrap();
        assert_eq!(picked.version, "1.59+15.8-0ubuntu1");
        assert_eq!(
            picked.sha256,
            "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
        );
    }

    #[test]
    fn release_metadata_enforces_suite_codename_and_valid_until_expiry() {
        let now = parse_rfc2822_utc_unix("Mon, 28 Dec 2026 12:00:00 UTC").unwrap();
        let ok_rel = "Origin: Ubuntu\nSuite: resolute-updates\nCodename: resolute\nValid-Until: Tue, 05 Jan 2027 12:00:00 UTC\nSHA256:\n";
        validate_apt_release_metadata(ok_rel, "resolute-updates", now).unwrap();
        assert!(
            validate_apt_release_metadata(ok_rel, "noble", now).is_err(),
            "cross-suite replay must be rejected"
        );
        let expired_rel = "Origin: Ubuntu\nSuite: resolute\nCodename: resolute\nValid-Until: Sun, 27 Dec 2026 12:00:00 UTC\nSHA256:\n";
        assert!(
            validate_apt_release_metadata(expired_rel, "resolute", now).is_err(),
            "expired Valid-Until must be rejected"
        );
    }
}
