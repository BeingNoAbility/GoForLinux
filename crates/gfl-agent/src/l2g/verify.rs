//! Fail-closed `S0` cmdline parsing, interactive rescue confirmation, `S1` mathematical same-disk
//! + GPT Disk GUID + nonce verification, and SquashFS layer selection.

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

use gfl_schema::{TargetPlanMeta, hash_password_yescrypt, is_password_crypt_hash};

use super::{L2gBootstrapFile, L2gCmdline, L2gNonceFile, L2gStage};
use crate::pam_unlock::MlockedPassphraseBuf;

pub fn is_valid_uuid_str(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.len() != 36 {
        return false;
    }
    for (i, &b) in bytes.iter().enumerate() {
        if matches!(i, 8 | 13 | 18 | 23) {
            if b != b'-' {
                return false;
            }
        } else if !b.is_ascii_hexdigit() {
            return false;
        }
    }
    true
}

/// Parse `/proc/cmdline` for `gfl.l2g.*` parameters.
///
/// Returns:
/// - `Ok(None)` when `gfl.l2g.stage` is absent or not `bootstrap`/`rescue` (normal boots & Try Live).
/// - `Ok(Some(cmd))` when all 5 topology pins are valid UUIDs.
/// - `Err(_)` fail-closed when `stage` is active but any topology pin is missing or malformed.
pub fn parse_l2g_cmdline(cmdline: &str) -> Result<Option<L2gCmdline>, String> {
    let mut stage: Option<L2gStage> = None;
    let mut disk_guid = String::new();
    let mut p1 = String::new();
    let mut p2 = String::new();
    let mut p3 = String::new();
    let mut p4 = String::new();

    for tok in cmdline.split_whitespace() {
        if let Some(val) = tok.strip_prefix("gfl.l2g.stage=") {
            match val {
                "bootstrap" => stage = Some(L2gStage::Bootstrap),
                "rescue" => stage = Some(L2gStage::Rescue),
                _ => return Ok(None),
            }
        } else if let Some(val) = tok.strip_prefix("gfl.l2g.disk_guid=") {
            disk_guid = val.to_ascii_lowercase();
        } else if let Some(val) = tok.strip_prefix("gfl.l2g.p1=") {
            p1 = val.to_ascii_lowercase();
        } else if let Some(val) = tok.strip_prefix("gfl.l2g.p2=") {
            p2 = val.to_ascii_lowercase();
        } else if let Some(val) = tok.strip_prefix("gfl.l2g.p3=") {
            p3 = val.to_ascii_lowercase();
        } else if let Some(val) = tok.strip_prefix("gfl.l2g.p4=") {
            p4 = val.to_ascii_lowercase();
        }
    }

    let Some(stage) = stage else {
        return Ok(None);
    };
    for (name, val) in [
        ("gfl.l2g.disk_guid", &disk_guid),
        ("gfl.l2g.p1", &p1),
        ("gfl.l2g.p2", &p2),
        ("gfl.l2g.p3", &p3),
        ("gfl.l2g.p4", &p4),
    ] {
        if !is_valid_uuid_str(val) {
            return Err(format!(
                "FAIL_CLOSED: missing or invalid `{name}` UUID `{val}` on kernel cmdline"
            ));
        }
    }

    Ok(Some(L2gCmdline {
        stage,
        disk_guid,
        p1,
        p2,
        p3,
        p4,
    }))
}

/// Interactive rescue guard for `gfl.l2g.stage=rescue`: NEVER formats `P4` unattended.
/// Requires typing exact `RESET` on the console; `P3` user files and host disks are never touched.
pub fn confirm_interactive_rescue(
    input: &mut dyn BufRead,
    output: &mut dyn Write,
) -> Result<bool, String> {
    let banner = "\n\
======================================================================\n\
  GoForLinux Linux To Go — Offline Rescue / Factory Reset\n\
======================================================================\n\
  * ONLY Partition 4 (GFL_ROOT) on this portable USB SSD will be reset.\n\
  * Partition 3 (GFL_VAULT Cross-OS Share) user files will NOT be touched.\n\
  * Internal host computer disks will NOT be touched.\n\
  * Base Ubuntu 26.04 OS + desktop personalization restore offline immediately;\n\
    if Partition 3 offline app bundles (*.sqfs) were already freed after your\n\
    first boot, previously bundled apps will re-install via Stage-2 once online.\n\
\n\
  Type RESET (all caps) and press Enter to reinitialize Partition 4,\n\
  or press Enter / anything else to cancel safely:\n\
> ";
    output
        .write_all(banner.as_bytes())
        .and_then(|_| output.flush())
        .map_err(|e| format!("failed to write rescue prompt: {e}"))?;

    let mut line = String::new();
    input
        .read_line(&mut line)
        .map_err(|e| format!("failed to read rescue confirmation: {e}"))?;
    Ok(line.trim() == "RESET")
}

/// Interactive password prompt for Offline Rescue when Day-0 `l2g-bootstrap.json` was already
/// self-destructed after the initial S5 boot pivot. Uses RAM-locked `MlockedPassphraseBuf`
/// (zeroized on drop) and hashes directly into `$y$` yescrypt in RAM.
pub fn prompt_interactive_rescue_password(
    input: &mut dyn BufRead,
    output: &mut dyn Write,
    username: &str,
) -> Result<String, String> {
    for attempt in 1..=3 {
        let header = format!(
            "\nSet a new Ubuntu login password for `{username}` (min 4 characters, attempt {attempt}/3):\n> "
        );
        output
            .write_all(header.as_bytes())
            .and_then(|_| output.flush())
            .map_err(|e| format!("write rescue password prompt: {e}"))?;
        let mut p1 = MlockedPassphraseBuf::new();
        p1.read_line_from(&mut *input);

        let confirm_prompt = "\nConfirm password:\n> ";
        output
            .write_all(confirm_prompt.as_bytes())
            .and_then(|_| output.flush())
            .map_err(|e| format!("write rescue confirm prompt: {e}"))?;
        let mut p2 = MlockedPassphraseBuf::new();
        p2.read_line_from(&mut *input);

        let s1 = p1
            .as_str()
            .map_err(|_| "password must be valid UTF-8".to_string())?;
        let s2 = p2
            .as_str()
            .map_err(|_| "confirmation password must be valid UTF-8".to_string())?;
        if s1.len() < 4 {
            let _ = output.write_all(b"\nPassword must be at least 4 characters.\n");
            let _ = output.flush();
            continue;
        }
        if s1 != s2 {
            let _ = output.write_all(b"\nPasswords did not match. Try again.\n");
            let _ = output.flush();
            continue;
        }
        return hash_password_yescrypt(s1)
            .map_err(|e| format!("failed to hash rescue password: {e}"));
    }
    Err("FAIL_CLOSED: interactive rescue password setup failed after 3 attempts".into())
}

/// Defense-in-depth re-validation of `plan-meta.json` identity/locale fields & `P1` FAT32 UUID
/// before S4 chroot interpolates them into `/etc/fstab`, `/etc/default/{locale,keyboard}`,
/// `/etc/localtime`, and `chpasswd -e`.
pub fn validate_s1_meta_fields(meta: &TargetPlanMeta, p1_vfat_uuid: &str) -> Result<(), String> {
    let valid_token = |s: &str, extra: &[u8]| {
        !s.is_empty()
            && s.len() <= 128
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || extra.contains(&b))
    };
    if !valid_token(&meta.username, b"_-")
        || !meta
            .username
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_lowercase() || b == b'_')
    {
        return Err(format!("FAIL_CLOSED: invalid username `{}`", meta.username));
    }
    if !valid_token(&meta.hostname, b"-") {
        return Err(format!("FAIL_CLOSED: invalid hostname `{}`", meta.hostname));
    }
    if !valid_token(&meta.locale, b"_.-@") {
        return Err(format!("FAIL_CLOSED: invalid locale `{}`", meta.locale));
    }
    if !valid_token(&meta.timezone, b"/_+-")
        || meta.timezone.starts_with('/')
        || meta.timezone.contains("..")
    {
        return Err(format!("FAIL_CLOSED: invalid timezone `{}`", meta.timezone));
    }
    if !valid_token(&meta.keyboard_layout, b"_-") {
        return Err(format!(
            "FAIL_CLOSED: invalid keyboard_layout `{}`",
            meta.keyboard_layout
        ));
    }
    if let Some(ref kv) = meta.keyboard_variant
        && !kv.is_empty()
        && !valid_token(kv, b"_-")
    {
        return Err(format!("FAIL_CLOSED: invalid keyboard_variant `{kv}`"));
    }
    if p1_vfat_uuid.is_empty()
        || p1_vfat_uuid.len() > 36
        || !p1_vfat_uuid
            .bytes()
            .all(|b| b.is_ascii_hexdigit() || b == b'-')
    {
        return Err(format!(
            "FAIL_CLOSED: invalid P1 VFAT UUID `{p1_vfat_uuid}`"
        ));
    }
    Ok(())
}

/// Inputs to [`verify_s1_pins`].
pub struct S1VerifyInputs<'a> {
    pub cmdline: &'a L2gCmdline,
    pub parent_disks: [&'a str; 4],
    pub actual_disk_guid: &'a str,
    pub p1_vfat_uuid: &'a str,
    pub meta: &'a TargetPlanMeta,
    pub nonce_file: &'a L2gNonceFile,
    pub bootstrap_file: Option<&'a L2gBootstrapFile>,
    pub rescue_password_hash: Option<&'a str>,
}

/// Pure S1 mathematical topology + Disk GUID + anti-spoof nonce verifier.
///
/// Returns `(root_fs_uuid, effective_password_hash)`.
/// - `L2gStage::Bootstrap`: requires `bootstrap_file` fail-closed.
/// - `L2gStage::Rescue`: uses `bootstrap_file` if still present (interrupted pre-S5 retry), or
///   requires `rescue_password_hash` collected interactively on `/dev/tty1` after post-S5 shred.
pub fn verify_s1_pins(inp: &S1VerifyInputs<'_>) -> Result<(String, String), String> {
    let cmdline = inp.cmdline;
    let parent_disks = inp.parent_disks;
    let actual_disk_guid = inp.actual_disk_guid;
    let p1_vfat_uuid = inp.p1_vfat_uuid;
    let meta = inp.meta;
    let nonce_file = inp.nonce_file;
    let bootstrap_file = inp.bootstrap_file;
    let rescue_password_hash = inp.rescue_password_hash;
    let pk0 = parent_disks[0].trim();
    if pk0.is_empty() || parent_disks.iter().any(|pk| pk.trim() != pk0) {
        return Err(format!(
            "FAIL_CLOSED: P1..P4 do not share one parent block device ({parent_disks:?})"
        ));
    }
    if !actual_disk_guid
        .trim()
        .eq_ignore_ascii_case(&cmdline.disk_guid)
    {
        return Err(format!(
            "FAIL_CLOSED: GPT Disk GUID mismatch (actual={actual_disk_guid}, expected={})",
            cmdline.disk_guid
        ));
    }
    if !meta.linux_to_go {
        return Err("FAIL_CLOSED: plan-meta.json does not have linux_to_go=true".into());
    }
    validate_s1_meta_fields(meta, p1_vfat_uuid)?;
    let check_opt = |label: &str, opt: Option<&str>, expected: &str| -> Result<(), String> {
        let Some(v) = opt else {
            return Err(format!("FAIL_CLOSED: plan-meta.json missing `{label}`"));
        };
        if !v.eq_ignore_ascii_case(expected) {
            return Err(format!(
                "FAIL_CLOSED: plan-meta.json `{label}` ({v}) != cmdline ({expected})"
            ));
        }
        Ok(())
    };
    check_opt(
        "togo_disk_guid",
        meta.togo_disk_guid.as_deref(),
        &cmdline.disk_guid,
    )?;
    check_opt(
        "togo_p1_partuuid",
        meta.togo_p1_partuuid.as_deref(),
        &cmdline.p1,
    )?;
    check_opt(
        "togo_p2_partuuid",
        meta.togo_p2_partuuid.as_deref(),
        &cmdline.p2,
    )?;
    check_opt(
        "togo_p3_partuuid",
        meta.togo_p3_partuuid.as_deref(),
        &cmdline.p3,
    )?;
    check_opt(
        "togo_p4_partuuid",
        meta.togo_p4_partuuid.as_deref(),
        &cmdline.p4,
    )?;

    let Some(meta_nonce) = meta
        .togo_nonce
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return Err("FAIL_CLOSED: plan-meta.json missing togo_nonce".into());
    };
    if nonce_file.nonce.trim() != meta_nonce {
        return Err("FAIL_CLOSED: anti-spoof nonce mismatch across P1 metadata files".into());
    }
    if !nonce_file
        .disk_guid
        .eq_ignore_ascii_case(&cmdline.disk_guid)
    {
        return Err("FAIL_CLOSED: P1 nonce disk_guid mismatch".into());
    }

    let password_hash = match (cmdline.stage, bootstrap_file, rescue_password_hash) {
        (_, Some(bf), _) => {
            if bf.nonce.trim() != meta_nonce {
                return Err("FAIL_CLOSED: anti-spoof nonce mismatch in l2g-bootstrap.json".into());
            }
            if !bf.disk_guid.eq_ignore_ascii_case(&cmdline.disk_guid) {
                return Err("FAIL_CLOSED: P1 bootstrap disk_guid mismatch".into());
            }
            if !is_password_crypt_hash(&bf.password_hash) {
                return Err(
                    "FAIL_CLOSED: invalid password crypt hash in l2g-bootstrap.json".into(),
                );
            }
            bf.password_hash.clone()
        }
        (L2gStage::Bootstrap, None, _) => {
            return Err("FAIL_CLOSED: missing P1 gfl/l2g-bootstrap.json during bootstrap".into());
        }
        (L2gStage::Rescue, None, Some(hash)) => {
            if !is_password_crypt_hash(hash) {
                return Err("FAIL_CLOSED: invalid interactive rescue password crypt hash".into());
            }
            hash.to_string()
        }
        (L2gStage::Rescue, None, None) => {
            return Err(
                "FAIL_CLOSED: rescue requires interactive password after Day-0 bootstrap shred"
                    .into(),
            );
        }
    };

    let root_uuid = meta
        .togo_root_fs_uuid
        .as_deref()
        .map(str::trim)
        .filter(|s| is_valid_uuid_str(s))
        .ok_or_else(|| "FAIL_CLOSED: plan-meta.json missing valid togo_root_fs_uuid".to_string())?;
    Ok((root_uuid.to_ascii_lowercase(), password_hash))
}

/// Select the Ubuntu 26.04 SquashFS layers (`minimal.squashfs` + optional matching
/// `minimal.<lang>.squashfs`), strictly excluding `.standard` and `.live` layers.
pub fn select_squashfs_layers(casper_dir: &Path, locale: &str) -> Result<Vec<PathBuf>, String> {
    let base = casper_dir.join("minimal.squashfs");
    if !base.is_file() {
        return Err(format!(
            "FAIL_CLOSED: missing base SquashFS layer `{}`",
            base.display()
        ));
    }
    let mut layers = vec![base];
    let lang = locale
        .split(['_', '.', '@'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if lang.len() == 2 && lang.bytes().all(|b| b.is_ascii_lowercase()) {
        let lang_sqfs = casper_dir.join(format!("minimal.{lang}.squashfs"));
        if lang_sqfs.is_file() {
            layers.push(lang_sqfs);
        }
    }
    for layer in &layers {
        let name = layer
            .file_name()
            .map(|n| n.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        if name.contains(".standard") || name.contains(".live") {
            return Err(format!(
                "FAIL_CLOSED: disallowed SquashFS layer `{name}` selected"
            ));
        }
    }
    Ok(layers)
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;
    use crate::apply::tests::sample_meta;

    const G: &str = "11111111-2222-4333-8444-555555555555";
    const P1: &str = "11111111-2222-4333-8444-000000000001";
    const P2: &str = "11111111-2222-4333-8444-000000000002";
    const P3: &str = "11111111-2222-4333-8444-000000000003";
    const P4: &str = "11111111-2222-4333-8444-000000000004";
    const ROOT: &str = "11111111-2222-4333-8444-000000000099";

    fn sample_l2g_cmdline() -> L2gCmdline {
        L2gCmdline {
            stage: L2gStage::Bootstrap,
            disk_guid: G.into(),
            p1: P1.into(),
            p2: P2.into(),
            p3: P3.into(),
            p4: P4.into(),
        }
    }

    fn sample_l2g_meta() -> TargetPlanMeta {
        let mut m = sample_meta();
        m.linux_to_go = true;
        m.dualboot_safe = false;
        m.auto_gpu_driver = false;
        m.togo_disk_guid = Some(G.into());
        m.togo_p1_partuuid = Some(P1.into());
        m.togo_p2_partuuid = Some(P2.into());
        m.togo_p3_partuuid = Some(P3.into());
        m.togo_p4_partuuid = Some(P4.into());
        m.togo_root_fs_uuid = Some(ROOT.into());
        m.togo_nonce = Some("0123456789abcdef0123456789abcdef".into());
        m
    }

    #[test]
    fn cmdline_parser_ignores_normal_boots_and_fails_closed_on_incomplete_pins() {
        assert_eq!(parse_l2g_cmdline("quiet splash ---").unwrap(), None);
        assert_eq!(parse_l2g_cmdline("gfl.l2g.stage=unknown").unwrap(), None);
        assert!(parse_l2g_cmdline("gfl.l2g.stage=bootstrap gfl.l2g.p1=not-a-uuid").is_err());

        let ok = parse_l2g_cmdline(&format!(
            "ds=nocloud gfl.l2g.stage=bootstrap gfl.l2g.disk_guid={G} gfl.l2g.p1={P1} gfl.l2g.p2={P2} gfl.l2g.p3={P3} gfl.l2g.p4={P4}"
        ))
        .unwrap()
        .unwrap();
        assert_eq!(ok.stage, L2gStage::Bootstrap);
        assert_eq!(ok.p4, P4);
    }

    #[test]
    fn rescue_confirmation_requires_exact_reset_token() {
        let mut out = Vec::new();
        assert!(!confirm_interactive_rescue(&mut Cursor::new(b"reset\n"), &mut out).unwrap());
        assert!(!confirm_interactive_rescue(&mut Cursor::new(b"\n"), &mut out).unwrap());
        assert!(confirm_interactive_rescue(&mut Cursor::new(b"RESET\n"), &mut out).unwrap());
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("will NOT be touched"));
        assert!(text.contains("*.sqfs"));
        assert!(text.contains("Stage-2"));
    }

    #[test]
    fn interactive_rescue_password_prompt_validates_match_and_hashes_yescrypt() {
        let mut out = Vec::new();
        let hash = prompt_interactive_rescue_password(
            &mut Cursor::new(b"abc\nabc\nNewPass2026!\nWrongMatch\nNewPass2026!\nNewPass2026!\n"),
            &mut out,
            "alex",
        )
        .expect("3rd attempt matches");
        assert!(hash.starts_with("$y$"), "{hash}");
    }

    #[test]
    fn s1_pin_verifier_rejects_parent_guid_nonce_and_supports_post_shred_rescue() {
        let cmd = sample_l2g_cmdline();
        let meta = sample_l2g_meta();
        let pw_hash = gfl_schema::hash_password_yescrypt("correct-horse").unwrap();
        let nonce = L2gNonceFile {
            schema_version: 1,
            nonce: "0123456789abcdef0123456789abcdef".into(),
            disk_guid: G.into(),
        };
        let boot = L2gBootstrapFile {
            schema_version: 1,
            nonce: "0123456789abcdef0123456789abcdef".into(),
            disk_guid: G.into(),
            password_hash: pw_hash.clone(),
        };

        let (root_out, hash_out) = verify_s1_pins(&S1VerifyInputs {
            cmdline: &cmd,
            parent_disks: ["sdb", "sdb", "sdb", "sdb"],
            actual_disk_guid: G,
            p1_vfat_uuid: "3D57-B5B5",
            meta: &meta,
            nonce_file: &nonce,
            bootstrap_file: Some(&boot),
            rescue_password_hash: None,
        })
        .unwrap();
        assert_eq!(root_out, ROOT);
        assert_eq!(hash_out, pw_hash);

        // Bootstrap without l2g-bootstrap.json MUST fail closed!
        assert!(
            verify_s1_pins(&S1VerifyInputs {
                cmdline: &cmd,
                parent_disks: ["sdb", "sdb", "sdb", "sdb"],
                actual_disk_guid: G,
                p1_vfat_uuid: "3D57-B5B5",
                meta: &meta,
                nonce_file: &nonce,
                bootstrap_file: None,
                rescue_password_hash: Some(&pw_hash),
            })
            .is_err()
        );

        // Rescue after post-S5 shred accepts interactive yescrypt hash cleanly!
        let mut rescue_cmd = cmd.clone();
        rescue_cmd.stage = L2gStage::Rescue;
        let (r_root, r_hash) = verify_s1_pins(&S1VerifyInputs {
            cmdline: &rescue_cmd,
            parent_disks: ["sdb", "sdb", "sdb", "sdb"],
            actual_disk_guid: G,
            p1_vfat_uuid: "3D57-B5B5",
            meta: &meta,
            nonce_file: &nonce,
            bootstrap_file: None,
            rescue_password_hash: Some(&pw_hash),
        })
        .expect("post-S5 rescue with interactive password must succeed");
        assert_eq!(r_root, ROOT);
        assert_eq!(r_hash, pw_hash);

        // Invalid timezone traversal or malformed P1 VFAT UUID MUST fail closed!
        let mut bad_meta = meta.clone();
        bad_meta.timezone = "../../etc/shadow".into();
        assert!(
            verify_s1_pins(&S1VerifyInputs {
                cmdline: &cmd,
                parent_disks: ["sdb", "sdb", "sdb", "sdb"],
                actual_disk_guid: G,
                p1_vfat_uuid: "3D57-B5B5",
                meta: &bad_meta,
                nonce_file: &nonce,
                bootstrap_file: Some(&boot),
                rescue_password_hash: None,
            })
            .is_err()
        );
        assert!(
            verify_s1_pins(&S1VerifyInputs {
                cmdline: &cmd,
                parent_disks: ["sdb", "sdb", "sdb", "sdb"],
                actual_disk_guid: G,
                p1_vfat_uuid: "3D57\nBAD",
                meta: &meta,
                nonce_file: &nonce,
                bootstrap_file: Some(&boot),
                rescue_password_hash: None,
            })
            .is_err()
        );

        // Different parent disk for P4 (e.g. spoofed internal nvme0n1!) MUST fail closed.
        assert!(
            verify_s1_pins(&S1VerifyInputs {
                cmdline: &cmd,
                parent_disks: ["sdb", "sdb", "sdb", "nvme0n1"],
                actual_disk_guid: G,
                p1_vfat_uuid: "3D57-B5B5",
                meta: &meta,
                nonce_file: &nonce,
                bootstrap_file: Some(&boot),
                rescue_password_hash: None,
            })
            .is_err()
        );
        // Mismatched Disk GUID MUST fail closed.
        assert!(
            verify_s1_pins(&S1VerifyInputs {
                cmdline: &cmd,
                parent_disks: ["sdb", "sdb", "sdb", "sdb"],
                actual_disk_guid: "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee",
                p1_vfat_uuid: "3D57-B5B5",
                meta: &meta,
                nonce_file: &nonce,
                bootstrap_file: Some(&boot),
                rescue_password_hash: None,
            })
            .is_err()
        );
        // Tampered nonce MUST fail closed.
        let mut bad_nonce = nonce.clone();
        bad_nonce.nonce = "deadbeef".into();
        assert!(
            verify_s1_pins(&S1VerifyInputs {
                cmdline: &cmd,
                parent_disks: ["sdb", "sdb", "sdb", "sdb"],
                actual_disk_guid: G,
                p1_vfat_uuid: "3D57-B5B5",
                meta: &meta,
                nonce_file: &bad_nonce,
                bootstrap_file: Some(&boot),
                rescue_password_hash: None,
            })
            .is_err()
        );
    }

    #[test]
    fn squashfs_layer_selector_picks_minimal_plus_lang_only() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("minimal.squashfs"), b"base").unwrap();
        std::fs::write(tmp.path().join("minimal.zh.squashfs"), b"zh").unwrap();
        std::fs::write(tmp.path().join("minimal.standard.squashfs"), b"std").unwrap();
        std::fs::write(tmp.path().join("minimal.standard.live.squashfs"), b"live").unwrap();

        let zh = select_squashfs_layers(tmp.path(), "zh_CN.UTF-8").unwrap();
        assert_eq!(zh.len(), 2);
        assert!(zh[0].ends_with("minimal.squashfs"));
        assert!(zh[1].ends_with("minimal.zh.squashfs"));

        let fr = select_squashfs_layers(tmp.path(), "fr_FR.UTF-8").unwrap();
        assert_eq!(fr.len(), 1);
        assert!(fr[0].ends_with("minimal.squashfs"));
    }
}
