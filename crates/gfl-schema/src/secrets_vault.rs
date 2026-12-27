//! Authenticated zero-plaintext secret vault (`secrets.age` / `GFLSEC01` envelope)
//! using pure-Rust **Argon2id (`64 MiB`, `t=3`, `p=1`)** + **ChaCha20-Poly1305**.
//!
//! Ensures Wi-Fi PSKs and authenticated proxy credentials NEVER sit in plaintext on
//! world-readable FAT32 `P1 (CIDATA)` partitions. Derived keys and decrypted plaintext
//! buffers are zeroized immediately on drop.

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};
use thiserror::Error;
use zeroize::Zeroizing;

use crate::TargetPlanSecrets;

const MAGIC: &[u8; 8] = b"GFLSEC01";
const HEADER_LEN: usize = 8 + 4 + 4 + 4 + 16 + 12; // 48 bytes
const MAX_VAULT_BYTES: usize = 256 * 1024;

/// Production Argon2id KDF parameters: 64 MiB memory, 3 iterations, 1 lane.
pub const DEFAULT_ARGON2_M_COST_KIB: u32 = 65_536;
pub const DEFAULT_ARGON2_T_COST: u32 = 3;
pub const DEFAULT_ARGON2_P_COST: u32 = 1;

/// Hard floor enforced when unsealing production vaults (prevents downgrade attacks).
const MIN_M_COST_KIB: u32 = 16_384;
const MAX_M_COST_KIB: u32 = 262_144; // 256 MiB DoS cap
const MIN_T_COST: u32 = 2;
const MAX_T_COST: u32 = 10;
const MAX_P_COST: u32 = 4;

#[derive(Debug, Error)]
pub enum VaultError {
    #[error("passphrase must not be empty")]
    EmptyPassphrase,
    #[error("vault payload is malformed or truncated")]
    Malformed,
    #[error("vault KDF parameters out of safe bounds")]
    UnsafeKdfParams,
    #[error("cryptographic KDF error: {0}")]
    Kdf(String),
    #[error("authentication failed (wrong passphrase or tampered vault)")]
    AuthFailed,
    #[error("secret payload serialization error: {0}")]
    Json(#[from] serde_json::Error),
}

fn derive_key(
    passphrase: &[u8],
    salt: &[u8; 16],
    m_cost: u32,
    t_cost: u32,
    p_cost: u32,
) -> Result<Zeroizing<[u8; 32]>, VaultError> {
    if passphrase.is_empty() {
        return Err(VaultError::EmptyPassphrase);
    }
    if !(8..=MAX_M_COST_KIB).contains(&m_cost)
        || !(1..=MAX_T_COST).contains(&t_cost)
        || !(1..=MAX_P_COST).contains(&p_cost)
    {
        return Err(VaultError::UnsafeKdfParams);
    }
    let params = Params::new(m_cost, t_cost, p_cost, Some(32))
        .map_err(|e| VaultError::Kdf(e.to_string()))?;
    let a2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut key = Zeroizing::new([0u8; 32]);
    a2.hash_password_into(passphrase, salt, key.as_mut())
        .map_err(|e| VaultError::Kdf(e.to_string()))?;
    Ok(key)
}

/// Seal `TargetPlanSecrets` with Argon2id (64 MiB, t=3, p=1) + ChaCha20-Poly1305.
pub fn seal_secrets(secrets: &TargetPlanSecrets, passphrase: &str) -> Result<Vec<u8>, VaultError> {
    seal_secrets_with_params(
        secrets,
        passphrase,
        DEFAULT_ARGON2_M_COST_KIB,
        DEFAULT_ARGON2_T_COST,
        DEFAULT_ARGON2_P_COST,
    )
}

pub fn seal_secrets_with_params(
    secrets: &TargetPlanSecrets,
    passphrase: &str,
    m_cost: u32,
    t_cost: u32,
    p_cost: u32,
) -> Result<Vec<u8>, VaultError> {
    if passphrase.is_empty() {
        return Err(VaultError::EmptyPassphrase);
    }
    if !(8..=MAX_M_COST_KIB).contains(&m_cost)
        || !(1..=MAX_T_COST).contains(&t_cost)
        || !(1..=MAX_P_COST).contains(&p_cost)
    {
        return Err(VaultError::UnsafeKdfParams);
    }
    let mut salt = [0u8; 16];
    let mut nonce_bytes = [0u8; 12];
    getrandom::fill(&mut salt).map_err(|e| VaultError::Kdf(e.to_string()))?;
    getrandom::fill(&mut nonce_bytes).map_err(|e| VaultError::Kdf(e.to_string()))?;

    let key = derive_key(passphrase.as_bytes(), &salt, m_cost, t_cost, p_cost)?;
    let plaintext = Zeroizing::new(serde_json::to_vec(secrets)?);

    let mut header = Vec::with_capacity(HEADER_LEN);
    header.extend_from_slice(MAGIC);
    header.extend_from_slice(&m_cost.to_le_bytes());
    header.extend_from_slice(&t_cost.to_le_bytes());
    header.extend_from_slice(&p_cost.to_le_bytes());
    header.extend_from_slice(&salt);
    header.extend_from_slice(&nonce_bytes);
    debug_assert_eq!(header.len(), HEADER_LEN);

    let cipher = ChaCha20Poly1305::new(key.as_ref().into());
    let ciphertext = cipher
        .encrypt(
            Nonce::from_slice(&nonce_bytes),
            Payload {
                msg: plaintext.as_ref(),
                aad: &header,
            },
        )
        .map_err(|_| VaultError::AuthFailed)?;

    let mut out = Vec::with_capacity(HEADER_LEN + ciphertext.len());
    out.extend_from_slice(&header);
    out.extend_from_slice(&ciphertext);
    Ok(out)
}

/// Authenticate & unseal a `GFLSEC01` vault back into `TargetPlanSecrets`.
pub fn unseal_secrets(
    vault_bytes: &[u8],
    passphrase: &str,
) -> Result<TargetPlanSecrets, VaultError> {
    unseal_secrets_inner(vault_bytes, passphrase, true)
}

fn unseal_secrets_inner(
    vault_bytes: &[u8],
    passphrase: &str,
    enforce_prod_bounds: bool,
) -> Result<TargetPlanSecrets, VaultError> {
    if vault_bytes.len() < HEADER_LEN + 16 || vault_bytes.len() > MAX_VAULT_BYTES {
        return Err(VaultError::Malformed);
    }
    if &vault_bytes[..8] != MAGIC {
        return Err(VaultError::Malformed);
    }
    let m_cost = u32::from_le_bytes(vault_bytes[8..12].try_into().unwrap());
    let t_cost = u32::from_le_bytes(vault_bytes[12..16].try_into().unwrap());
    let p_cost = u32::from_le_bytes(vault_bytes[16..20].try_into().unwrap());
    if (enforce_prod_bounds && !(MIN_M_COST_KIB..=MAX_M_COST_KIB).contains(&m_cost))
        || !(MIN_T_COST..=MAX_T_COST).contains(&t_cost)
        || !(1..=MAX_P_COST).contains(&p_cost)
    {
        return Err(VaultError::UnsafeKdfParams);
    }
    let salt: [u8; 16] = vault_bytes[20..36].try_into().unwrap();
    let nonce_bytes: [u8; 12] = vault_bytes[36..48].try_into().unwrap();
    let header = &vault_bytes[..HEADER_LEN];
    let ciphertext = &vault_bytes[HEADER_LEN..];

    let key = derive_key(passphrase.as_bytes(), &salt, m_cost, t_cost, p_cost)?;
    let cipher = ChaCha20Poly1305::new(key.as_ref().into());
    let plaintext = Zeroizing::new(
        cipher
            .decrypt(
                Nonce::from_slice(&nonce_bytes),
                Payload {
                    msg: ciphertext,
                    aad: header,
                },
            )
            .map_err(|_| VaultError::AuthFailed)?,
    );
    Ok(serde_json::from_slice(&plaintext)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{WifiConfig, WifiSecurity};

    fn sample_secrets() -> TargetPlanSecrets {
        TargetPlanSecrets {
            wifi: Some(WifiConfig {
                ssid: "MyHomeWiFi-5G".into(),
                psk: Some("SuperSecretWifiPass2026!".into()),
                security: Some(WifiSecurity::WpaPsk),
                hidden: false,
                inherited_from_windows: true,
            }),
            proxy_http: Some("http://alice:TopSecretProxy99!@10.0.0.2:7890".into()),
            proxy_https: Some("http://alice:TopSecretProxy99!@10.0.0.2:7890".into()),
            no_proxy: "localhost,127.0.0.1".into(),
        }
    }

    #[test]
    fn seal_and_unseal_roundtrip_hides_all_plaintext_and_rejects_tampering() {
        let sec = sample_secrets();
        // Verify production Argon2id (64 MiB, t=3, p=1) end-to-end!
        let sealed = seal_secrets(&sec, "LoginPassphrase2026!").expect("seal");
        assert!(sealed.starts_with(MAGIC));

        let raw_lossy = String::from_utf8_lossy(&sealed);
        for needle in [
            "MyHomeWiFi-5G",
            "SuperSecretWifiPass2026!",
            "TopSecretProxy99!",
            "10.0.0.2",
        ] {
            assert!(
                !raw_lossy.contains(needle),
                "plaintext `{needle}` leaked in sealed secrets.age!"
            );
        }

        let unsealed = unseal_secrets(&sealed, "LoginPassphrase2026!").expect("unseal");
        assert_eq!(unsealed, sec);

        // Wrong passphrase must fail authentication
        assert!(matches!(
            unseal_secrets(&sealed, "WrongPassphrase"),
            Err(VaultError::AuthFailed)
        ));

        // Tampered ciphertext byte must fail authentication
        let mut tampered_ct = sealed.clone();
        let last = tampered_ct.len() - 1;
        tampered_ct[last] ^= 0x01;
        assert!(matches!(
            unseal_secrets(&tampered_ct, "LoginPassphrase2026!"),
            Err(VaultError::AuthFailed)
        ));

        // Tampered header AAD byte (e.g. flipped nonce) must fail authentication
        let mut tampered_hdr = sealed.clone();
        tampered_hdr[40] ^= 0x80;
        assert!(matches!(
            unseal_secrets(&tampered_hdr, "LoginPassphrase2026!"),
            Err(VaultError::AuthFailed)
        ));
    }
}
