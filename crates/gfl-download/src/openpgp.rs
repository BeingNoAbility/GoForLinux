//! Pure-Rust OpenPGP supply-chain verification (`pgp` / rPGP, zero C dependencies).
//!
//! Verifies upstream APT `InRelease` clearsigned indexes, Ubuntu `SHA256SUMS.gpg` detached
//! signatures, vendor APT keys (Microsoft VS Code/Edge, Google Chrome), and Flathub OSTree
//! detached GPG signatures against compile-time pinned upstream OpenPGP keyrings.

use std::io::Cursor;
use std::sync::OnceLock;

use pgp::composed::{CleartextSignedMessage, Deserializable, DetachedSignature, SignedPublicKey};
use pgp::packet::SignatureType;
use pgp::types::KeyDetails;

use crate::DownloadError;

const UBUNTU_CDIMAGE_ASC: &str = include_str!("../keys/ubuntu-cdimage.asc");
const UBUNTU_ARCHIVE_ASC: &str = include_str!("../keys/ubuntu-archive.asc");
const MICROSOFT_ASC: &str = include_str!("../keys/microsoft.asc");
const GOOGLE_ASC: &str = include_str!("../keys/google.asc");
const FLATHUB_GPG: &[u8] = include_bytes!("../keys/flathub.gpg");

/// Canonical Ubuntu CD Image Automatic Signing Key (2012) primary fingerprint.
pub const UBUNTU_CDIMAGE_FP: &str = "843938DF228D22F7B3742BC0D94AA3F0EFE21092";
/// Canonical Ubuntu Archive Automatic Signing Key (2018) primary fingerprint.
pub const UBUNTU_ARCHIVE_FP: &str = "F6ECB3762474EDA9D21B7022871920D1991BC93C";
/// Microsoft Linux Package Signing Key primary fingerprint (VS Code, Edge).
pub const MICROSOFT_APT_FP: &str = "BC528686B50D79E339D3721CEB3E94ADBE1229CF";
/// Google Linux Package Signing Key primary fingerprint (Chrome).
pub const GOOGLE_APT_FP: &str = "EB4C1BFD4F042F6DDDCCEC917721F63BD38B4796";
/// Flathub Repo Signing Key primary fingerprint.
pub const FLATHUB_OSTREE_FP: &str = "6E5C05D979C76DAF93C081354184DD4D907A7CAE";

/// Verified set of pinned OpenPGP public certificates.
#[derive(Debug, Clone)]
pub struct TrustedKeyring {
    keys: Vec<SignedPublicKey>,
}

fn fingerprint_upper_hex(key: &SignedPublicKey) -> String {
    format!("{:X}", key.fingerprint())
}

fn parse_armored_keys(asc: &str) -> Result<Vec<SignedPublicKey>, DownloadError> {
    let mut keys = Vec::new();
    let marker = "-----BEGIN PGP PUBLIC KEY BLOCK-----";
    for block in asc.split(marker).skip(1) {
        let full = format!("{marker}{block}");
        let (iter, _) = SignedPublicKey::from_armor_many(Cursor::new(full.as_bytes()))
            .map_err(|e| DownloadError::Checksum(format!("parse armored OpenPGP key: {e}")))?;
        for item in iter {
            let key = item
                .map_err(|e| DownloadError::Checksum(format!("decode OpenPGP key packet: {e}")))?;
            keys.push(key);
        }
    }
    if keys.is_empty() {
        return Err(DownloadError::Checksum(
            "OpenPGP keyring contained zero public keys".into(),
        ));
    }
    Ok(keys)
}

fn parse_binary_keys(raw: &[u8]) -> Result<Vec<SignedPublicKey>, DownloadError> {
    let iter = SignedPublicKey::from_bytes_many(Cursor::new(raw))
        .map_err(|e| DownloadError::Checksum(format!("parse binary OpenPGP key: {e}")))?;
    let mut keys = Vec::new();
    for item in iter {
        let key =
            item.map_err(|e| DownloadError::Checksum(format!("decode binary OpenPGP key: {e}")))?;
        keys.push(key);
    }
    if keys.is_empty() {
        return Err(DownloadError::Checksum(
            "binary OpenPGP keyring contained zero public keys".into(),
        ));
    }
    Ok(keys)
}

fn retain_and_assert_pins(
    all_keys: Vec<SignedPublicKey>,
    expected_primary_fps: &[&str],
) -> Result<TrustedKeyring, DownloadError> {
    let mut matched = Vec::new();
    for &pin in expected_primary_fps {
        let want = pin.trim().to_ascii_uppercase();
        if let Some(found) = all_keys
            .iter()
            .find(|k| fingerprint_upper_hex(k) == want)
            .cloned()
        {
            matched.push(found);
        } else {
            let seen: Vec<String> = all_keys.iter().map(fingerprint_upper_hex).collect();
            return Err(DownloadError::Checksum(format!(
                "pinned OpenPGP fingerprint {want} missing from keyring (found: {})",
                seen.join(", ")
            )));
        }
    }
    Ok(TrustedKeyring { keys: matched })
}

fn verify_signature_against_cert(
    cert: &SignedPublicKey,
    sig: &pgp::packet::Signature,
    data: &[u8],
) -> bool {
    if sig.verify(&cert.primary_key, data).is_ok() {
        return true;
    }
    for sub in &cert.public_subkeys {
        // Reject revoked subkeys and require at least one cryptographically valid
        // SubkeyBinding self-signature from the pinned primary key.
        let mut has_valid_binding = false;
        let mut is_revoked = false;
        for bsig in &sub.signatures {
            match bsig.typ() {
                Some(SignatureType::SubkeyRevocation)
                    if bsig
                        .verify_subkey_binding(&cert.primary_key, &sub.key)
                        .is_ok() =>
                {
                    is_revoked = true;
                }
                Some(SignatureType::SubkeyBinding)
                    if bsig
                        .verify_subkey_binding(&cert.primary_key, &sub.key)
                        .is_ok() =>
                {
                    has_valid_binding = true;
                }
                _ => {}
            }
        }
        if has_valid_binding && !is_revoked && sig.verify(sub, data).is_ok() {
            return true;
        }
    }
    false
}

impl TrustedKeyring {
    /// Load ASCII-armored OpenPGP public keys and assert every pinned primary fingerprint exists.
    pub fn from_armored(asc: &str, expected_primary_fps: &[&str]) -> Result<Self, DownloadError> {
        let keys = parse_armored_keys(asc)?;
        retain_and_assert_pins(keys, expected_primary_fps)
    }

    /// Load raw binary OpenPGP public keys and assert every pinned primary fingerprint exists.
    pub fn from_binary(raw: &[u8], expected_primary_fps: &[&str]) -> Result<Self, DownloadError> {
        let keys = parse_binary_keys(raw)?;
        retain_and_assert_pins(keys, expected_primary_fps)
    }

    /// Primary key fingerprints in this trusted keyring (40-char uppercase hex).
    pub fn primary_fingerprints(&self) -> Vec<String> {
        self.keys.iter().map(fingerprint_upper_hex).collect()
    }

    /// Verify a clearsigned OpenPGP document (such as APT `InRelease`) and return the verified
    /// cleartext body (with `\n` line endings).
    pub fn verify_clearsigned(&self, input: &str) -> Result<String, DownloadError> {
        let (msg, _) = CleartextSignedMessage::from_string(input).map_err(|e| {
            DownloadError::Checksum(format!("invalid OpenPGP clearsigned document: {e}"))
        })?;
        let signed = msg.signed_text();
        let signed_bytes = signed.as_bytes();
        let verified = msg.signatures().iter().any(|sig| {
            self.keys
                .iter()
                .any(|cert| verify_signature_against_cert(cert, sig, signed_bytes))
        });
        if !verified {
            return Err(DownloadError::Checksum(format!(
                "OpenPGP clearsigned verification failed against pinned keys [{}]",
                self.primary_fingerprints().join(", ")
            )));
        }
        Ok(signed.replace("\r\n", "\n"))
    }

    /// Verify a detached OpenPGP signature (ASCII-armored `.asc`/`.gpg` or raw binary packet
    /// sequence such as Ubuntu `SHA256SUMS.gpg` or OSTree `ostree.gpgsigs`) over `data`.
    pub fn verify_detached(&self, data: &[u8], sig_bytes: &[u8]) -> Result<(), DownloadError> {
        let sigs = parse_detached_signatures(sig_bytes)?;
        if sigs.is_empty() {
            return Err(DownloadError::Checksum(
                "detached OpenPGP signature contained zero signature packets".into(),
            ));
        }
        let verified = sigs.iter().any(|det| {
            self.keys
                .iter()
                .any(|cert| verify_signature_against_cert(cert, &det.signature, data))
        });
        if !verified {
            return Err(DownloadError::Checksum(format!(
                "detached OpenPGP signature verification failed against pinned keys [{}]",
                self.primary_fingerprints().join(", ")
            )));
        }
        Ok(())
    }

    /// Verify at least one signature blob from an OSTree `ostree.gpgsigs` (`aay`) array.
    pub fn verify_any_detached_blob(
        &self,
        data: &[u8],
        sig_blobs: &[Vec<u8>],
    ) -> Result<(), DownloadError> {
        if sig_blobs.is_empty() {
            return Err(DownloadError::Checksum(
                "OSTree metadata contains zero OpenPGP signatures".into(),
            ));
        }
        for blob in sig_blobs {
            if self.verify_detached(data, blob).is_ok() {
                return Ok(());
            }
        }
        Err(DownloadError::Checksum(format!(
            "none of {} OSTree OpenPGP signature(s) verified against pinned keys [{}]",
            sig_blobs.len(),
            self.primary_fingerprints().join(", ")
        )))
    }
}

fn parse_detached_signatures(sig_bytes: &[u8]) -> Result<Vec<DetachedSignature>, DownloadError> {
    let trimmed = sig_bytes
        .iter()
        .position(|b| !b.is_ascii_whitespace())
        .map(|i| &sig_bytes[i..])
        .unwrap_or(sig_bytes);
    if trimmed.starts_with(b"-----BEGIN PGP SIGNATURE-----") {
        let (iter, _) = DetachedSignature::from_armor_many(Cursor::new(trimmed))
            .map_err(|e| DownloadError::Checksum(format!("parse armored PGP signature: {e}")))?;
        let mut out = Vec::new();
        for item in iter {
            out.push(item.map_err(|e| {
                DownloadError::Checksum(format!("decode armored PGP signature packet: {e}"))
            })?);
        }
        Ok(out)
    } else {
        let iter = DetachedSignature::from_bytes_many(Cursor::new(sig_bytes))
            .map_err(|e| DownloadError::Checksum(format!("parse binary PGP signature: {e}")))?;
        let mut out = Vec::new();
        for item in iter {
            out.push(item.map_err(|e| {
                DownloadError::Checksum(format!("decode binary PGP signature packet: {e}"))
            })?);
        }
        Ok(out)
    }
}

pub fn ubuntu_cdimage_keyring() -> &'static TrustedKeyring {
    static KEYRING: OnceLock<TrustedKeyring> = OnceLock::new();
    KEYRING.get_or_init(|| {
        TrustedKeyring::from_armored(UBUNTU_CDIMAGE_ASC, &[UBUNTU_CDIMAGE_FP])
            .expect("embedded ubuntu-cdimage.asc must match pinned fingerprint")
    })
}

pub fn ubuntu_archive_keyring() -> &'static TrustedKeyring {
    static KEYRING: OnceLock<TrustedKeyring> = OnceLock::new();
    KEYRING.get_or_init(|| {
        TrustedKeyring::from_armored(UBUNTU_ARCHIVE_ASC, &[UBUNTU_ARCHIVE_FP])
            .expect("embedded ubuntu-archive.asc must match pinned fingerprint")
    })
}

pub fn microsoft_apt_keyring() -> &'static TrustedKeyring {
    static KEYRING: OnceLock<TrustedKeyring> = OnceLock::new();
    KEYRING.get_or_init(|| {
        TrustedKeyring::from_armored(MICROSOFT_ASC, &[MICROSOFT_APT_FP])
            .expect("embedded microsoft.asc must match pinned fingerprint")
    })
}

pub fn google_apt_keyring() -> &'static TrustedKeyring {
    static KEYRING: OnceLock<TrustedKeyring> = OnceLock::new();
    KEYRING.get_or_init(|| {
        TrustedKeyring::from_armored(GOOGLE_ASC, &[GOOGLE_APT_FP])
            .expect("embedded google.asc must match pinned fingerprint")
    })
}

pub fn flathub_ostree_keyring() -> &'static TrustedKeyring {
    static KEYRING: OnceLock<TrustedKeyring> = OnceLock::new();
    KEYRING.get_or_init(|| {
        TrustedKeyring::from_binary(FLATHUB_GPG, &[FLATHUB_OSTREE_FP])
            .expect("embedded flathub.gpg must match pinned fingerprint")
    })
}

/// Look up a built-in vendor APT keyring by vendor repo ID (`vscode`, `edge`, `chrome`).
pub fn vendor_apt_keyring(vendor_id: &str) -> Option<&'static TrustedKeyring> {
    match vendor_id {
        "vscode" | "edge" | "microsoft" => Some(microsoft_apt_keyring()),
        "chrome" | "google" => Some(google_apt_keyring()),
        _ => None,
    }
}

/// Returns `true` when `checksum_url` points to an official Ubuntu release/cdimage host
/// whose `SHA256SUMS` must be accompanied by a valid `SHA256SUMS.gpg` detached signature.
pub fn is_official_ubuntu_checksum_url(checksum_url: &str) -> bool {
    let lower = checksum_url.to_ascii_lowercase();
    (lower.starts_with("https://releases.ubuntu.com/")
        || lower.starts_with("https://cdimage.ubuntu.com/"))
        && lower.ends_with("/sha256sums")
}

#[cfg(test)]
mod tests {
    use pgp::composed::{ArmorOptions, KeyType, SecretKeyParamsBuilder};
    use pgp::crypto::hash::HashAlgorithm;
    use pgp::ser::Serialize;
    use pgp::types::Password;

    use super::*;

    #[test]
    fn embedded_upstream_keyrings_load_with_exact_pinned_fingerprints() {
        assert_eq!(
            ubuntu_cdimage_keyring().primary_fingerprints(),
            vec![UBUNTU_CDIMAGE_FP]
        );
        assert_eq!(
            ubuntu_archive_keyring().primary_fingerprints(),
            vec![UBUNTU_ARCHIVE_FP]
        );
        assert_eq!(
            microsoft_apt_keyring().primary_fingerprints(),
            vec![MICROSOFT_APT_FP]
        );
        assert_eq!(
            google_apt_keyring().primary_fingerprints(),
            vec![GOOGLE_APT_FP]
        );
        assert_eq!(
            flathub_ostree_keyring().primary_fingerprints(),
            vec![FLATHUB_OSTREE_FP]
        );
    }

    #[test]
    fn clearsigned_and_detached_verification_accept_valid_and_reject_tampered() {
        let mut rng = rand::thread_rng();
        let key_params = SecretKeyParamsBuilder::default()
            .key_type(KeyType::Ed25519Legacy)
            .can_certify(true)
            .can_sign(true)
            .primary_user_id("GoForLinux Test Signer <test@example.invalid>".into())
            .build()
            .unwrap();
        let signed_secret = key_params.generate(&mut rng).unwrap();
        let pub_key = SignedPublicKey::new(
            signed_secret.primary_key.public_key().clone(),
            signed_secret.details.clone(),
            Vec::new(),
        );
        let fp = format!("{:X}", pub_key.fingerprint());
        let asc = pub_key.to_armored_string(ArmorOptions::default()).unwrap();
        let keyring = TrustedKeyring::from_armored(&asc, &[&fp]).unwrap();

        // 1. Clearsigned InRelease verification
        let body = "Origin: Ubuntu\nSuite: resolute\nSHA256:\n 0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef 123 main/binary-amd64/Packages.xz\n";
        let clear = CleartextSignedMessage::sign(
            &mut rng,
            body,
            &signed_secret.primary_key,
            &Password::empty(),
        )
        .unwrap();
        let clear_str = clear.to_armored_string(ArmorOptions::default()).unwrap();
        let verified = keyring.verify_clearsigned(&clear_str).unwrap();
        assert!(verified.contains("Suite: resolute"));

        let tampered_clear = clear_str.replace("Suite: resolute", "Suite: evil-suite");
        assert!(keyring.verify_clearsigned(&tampered_clear).is_err());

        // 2. Detached armored + raw binary signature verification
        let payload = b"601e30fbf5d97759367c632e2c33630665039b7e2158fd068403da3ccf1bda1f *ubuntu-26.04.1-desktop-amd64.iso\n";
        let det = DetachedSignature::sign_binary_data(
            &mut rng,
            &signed_secret.primary_key,
            &Password::empty(),
            HashAlgorithm::Sha256,
            Cursor::new(payload),
        )
        .unwrap();
        let det_armored = det.to_armored_bytes(ArmorOptions::default()).unwrap();
        let mut det_binary = Vec::new();
        det.to_writer(&mut det_binary).unwrap();

        keyring.verify_detached(payload, &det_armored).unwrap();
        keyring.verify_detached(payload, &det_binary).unwrap();
        assert!(
            keyring
                .verify_detached(b"forged payload", &det_armored)
                .is_err()
        );
        assert!(
            keyring
                .verify_detached(b"forged payload", &det_binary)
                .is_err()
        );
        assert!(
            ubuntu_cdimage_keyring()
                .verify_detached(payload, &det_binary)
                .is_err()
        );
    }
}
