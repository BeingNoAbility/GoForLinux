//! Pure-Rust GVariant reader for Flathub / OSTree metadata & indexed static deltas:
//! - `summary.idx` (`(a{s(aya{sv})}a{sv})`)
//! - `summaries/<arch-sha256>.gz` (`(a(s(taya{sv}))a{sv})`, including `xa.data` `(tts)` INI)
//! - `delta-indexes/<d0>/<d1>.index` (`a{sv}` -> `ostree.static-deltas` `a{sv}`/`a{say}`)
//! - `deltas/<d0>/<d1>/superblock` (`(a{sv}tayayayaya(uayttay)a(yaytt))`)

use std::collections::BTreeMap;

/// Maximum element count permitted in a single GVariant variable-sized array so a crafted
/// payload cannot force massive `Vec` allocation.
const MAX_VAR_ARRAY_ELEMENTS: usize = 500_000;

/// Strict 4-segment OSTree ref validator (`app/<id>/<arch>/<branch>` or
/// `runtime/<id>/<arch>/<branch>`):
/// - `1..=255` ASCII bytes total
/// - Zero `..`, `/\`, `:`, or leading `.` on any segment
/// - Non-empty segments composed exclusively of `[A-Za-z0-9_.-]`
pub fn is_safe_ostree_ref(r: &str) -> bool {
    if r.is_empty() || r.len() > 255 || r.contains("..") || r.contains('\\') || r.contains(':') {
        return false;
    }
    let mut segs = r.split('/');
    let (Some(kind), Some(id), Some(arch), Some(branch), None) = (
        segs.next(),
        segs.next(),
        segs.next(),
        segs.next(),
        segs.next(),
    ) else {
        return false;
    };
    if !matches!(kind, "app" | "runtime") {
        return false;
    }
    [kind, id, arch, branch].into_iter().all(|seg| {
        !seg.is_empty()
            && !seg.starts_with('.')
            && seg
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
    })
}

/// Detect path traversal, control characters, or obviously hostile ref names so a MITM
/// summary carrying traversal payloads fails closed immediately.
fn is_hostile_ref_name(r: &str) -> bool {
    if r.is_empty()
        || r.len() > 255
        || r.contains("..")
        || r.contains('\\')
        || r.contains(':')
        || r.starts_with('/')
        || r.ends_with('/')
        || r.bytes()
            .any(|b| b.is_ascii_control() || b.is_ascii_whitespace())
    {
        return true;
    }
    r.split('/').any(|seg| {
        seg.is_empty()
            || seg.starts_with('.')
            || !seg
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
    })
}

/// Static field layout descriptor for a GVariant tuple/struct.
#[derive(Debug, Clone, Copy)]
pub struct FieldSpec {
    pub align: usize,
    pub fixed_size: Option<usize>,
}

impl FieldSpec {
    pub const BYTE: Self = Self {
        align: 1,
        fixed_size: Some(1),
    };
    pub const U32: Self = Self {
        align: 4,
        fixed_size: Some(4),
    };
    pub const U64: Self = Self {
        align: 8,
        fixed_size: Some(8),
    };
    pub const VAR_1: Self = Self {
        align: 1,
        fixed_size: None,
    };
    pub const VAR_8: Self = Self {
        align: 8,
        fixed_size: None,
    };
}

#[inline]
fn align_up(pos: usize, align: usize) -> Option<usize> {
    if align <= 1 {
        Some(pos)
    } else {
        let mask = align - 1;
        pos.checked_add(mask).map(|v| v & !mask)
    }
}

#[inline]
fn offset_width(container_len: usize) -> usize {
    if container_len == 0 {
        0
    } else if container_len <= 0xFF {
        1
    } else if container_len <= 0xFFFF {
        2
    } else if container_len <= 0xFFFF_FFFF {
        4
    } else {
        8
    }
}

fn read_offset(buf: &[u8], pos: usize, width: usize) -> Option<usize> {
    let s = buf.get(pos..pos.checked_add(width)?)?;
    match width {
        1 => Some(usize::from(s[0])),
        2 => Some(usize::from(u16::from_le_bytes([s[0], s[1]]))),
        4 => usize::try_from(u32::from_le_bytes([s[0], s[1], s[2], s[3]])).ok(),
        8 => usize::try_from(u64::from_le_bytes([
            s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
        ]))
        .ok(),
        _ => None,
    }
}

/// Split a GVariant variable-sized element array `aT` where `T` has alignment `elem_align`.
pub fn split_var_array(buf: &[u8], elem_align: usize) -> Result<Vec<&[u8]>, String> {
    if buf.is_empty() {
        return Ok(Vec::new());
    }
    let w = offset_width(buf.len());
    let table_start = read_offset(buf, buf.len() - w, w)
        .ok_or_else(|| "corrupt GVariant array trailing offset".to_string())?;
    if table_start > buf.len() || !(buf.len() - table_start).is_multiple_of(w) {
        return Err("invalid GVariant array framing table bounds".into());
    }
    let count = (buf.len() - table_start) / w;
    if count > MAX_VAR_ARRAY_ELEMENTS {
        return Err(format!(
            "GVariant array element count {count} exceeds safety cap ({MAX_VAR_ARRAY_ELEMENTS})"
        ));
    }
    let mut out = Vec::with_capacity(count.min(4096));
    let mut prev_end = 0usize;
    for i in 0..count {
        let start = align_up(prev_end, elem_align)
            .ok_or_else(|| "GVariant array alignment overflow".to_string())?;
        let end = read_offset(buf, table_start + i * w, w)
            .ok_or_else(|| "GVariant array offset read error".to_string())?;
        if start > end || end > table_start {
            return Err("GVariant array element bounds out of order".into());
        }
        out.push(&buf[start..end]);
        prev_end = end;
    }
    Ok(out)
}

/// Split a GVariant tuple `(T0, T1, ..., Tn-1)` (or dict entry `{KV}`) according to `specs`.
pub fn split_tuple<'a>(buf: &'a [u8], specs: &[FieldSpec]) -> Result<Vec<&'a [u8]>, String> {
    if specs.is_empty() {
        return Ok(Vec::new());
    }
    let w = offset_width(buf.len());
    let non_last_vars = specs[..specs.len() - 1]
        .iter()
        .filter(|s| s.fixed_size.is_none())
        .count();
    let table_bytes = non_last_vars
        .checked_mul(w)
        .ok_or_else(|| "GVariant tuple framing size overflow".to_string())?;
    if table_bytes > buf.len() {
        return Err("truncated GVariant tuple framing table".into());
    }
    let table_start = buf.len() - table_bytes;

    let mut out = Vec::with_capacity(specs.len());
    let mut pos = 0usize;
    let mut var_idx = 0usize;

    for (idx, spec) in specs.iter().enumerate() {
        let start = align_up(pos, spec.align)
            .ok_or_else(|| "GVariant tuple alignment overflow".to_string())?;
        let end = if let Some(sz) = spec.fixed_size {
            start
                .checked_add(sz)
                .ok_or_else(|| "GVariant fixed field overflow".to_string())?
        } else if idx + 1 == specs.len() {
            table_start
        } else {
            let off_pos = buf.len() - (var_idx + 1) * w;
            var_idx += 1;
            read_offset(buf, off_pos, w)
                .ok_or_else(|| "corrupt GVariant tuple offset".to_string())?
        };
        if start > end || end > table_start {
            return Err("GVariant tuple field bounds out of range".into());
        }
        out.push(&buf[start..end]);
        pos = end;
    }
    Ok(out)
}

pub fn decode_str(buf: &[u8]) -> Result<&str, String> {
    let Some((&0, body)) = buf.split_last() else {
        return Err("GVariant string missing NUL terminator".into());
    };
    if body.contains(&0) {
        return Err("GVariant string contains interior NUL".into());
    }
    std::str::from_utf8(body).map_err(|_| "GVariant string is not valid UTF-8".into())
}

/// Unwrap a GVariant `v` box into `(value_bytes, type_signature)`.
pub fn unwrap_variant(buf: &[u8]) -> Result<(&[u8], &str), String> {
    let sep = buf
        .iter()
        .rposition(|&b| b == 0)
        .ok_or_else(|| "GVariant `v` missing NUL type separator".to_string())?;
    let ty = std::str::from_utf8(&buf[sep + 1..])
        .map_err(|_| "GVariant `v` type signature is not ASCII/UTF-8".to_string())?;
    if ty.is_empty() {
        return Err("GVariant `v` has empty type signature".into());
    }
    Ok((&buf[..sep], ty))
}

/// Parse `a{sv}` into a map of `(key -> (raw_value_bytes, type_signature))`.
pub fn parse_asv(buf: &[u8]) -> Result<BTreeMap<String, (&[u8], &str)>, String> {
    let mut map = BTreeMap::new();
    for entry in split_var_array(buf, 8)? {
        let fields = split_tuple(entry, &[FieldSpec::VAR_1, FieldSpec::VAR_8])?;
        let key = decode_str(fields[0])?.to_string();
        let val = unwrap_variant(fields[1])?;
        map.insert(key, val);
    }
    Ok(map)
}

/// Parse `summary.idx` (`(a{s(aya{sv})}a{sv})`), returning `arch -> sha256_hex` of `summaries/<sha256>.gz`.
pub fn parse_summary_idx(buf: &[u8]) -> Result<BTreeMap<String, String>, String> {
    let root = split_tuple(buf, &[FieldSpec::VAR_8, FieldSpec::VAR_8])?;
    let mut out = BTreeMap::new();
    for entry in split_var_array(root[0], 8)? {
        let kv = split_tuple(entry, &[FieldSpec::VAR_1, FieldSpec::VAR_8])?;
        let arch = decode_str(kv[0])?.to_string();
        let inner = split_tuple(kv[1], &[FieldSpec::VAR_1, FieldSpec::VAR_8])?;
        if inner[0].len() == 32 {
            out.insert(arch, hex::encode(inner[0]));
        }
    }
    Ok(out)
}

/// Encode a GVariant tuple `(T0, T1, ..., Tn-1)` according to `specs`.
pub(crate) fn encode_tuple(fields: &[(&[u8], FieldSpec)]) -> Vec<u8> {
    let non_last_vars = if fields.is_empty() {
        0
    } else {
        fields[..fields.len() - 1]
            .iter()
            .filter(|(_, s)| s.fixed_size.is_none())
            .count()
    };
    let mut body = Vec::new();
    let mut ends = Vec::new();
    for (idx, (bytes, spec)) in fields.iter().enumerate() {
        let aligned = align_up(body.len(), spec.align).expect("tuple alignment overflow");
        body.resize(aligned, 0);
        body.extend_from_slice(bytes);
        if spec.fixed_size.is_none() && idx + 1 < fields.len() {
            ends.push(body.len());
        }
    }
    if non_last_vars == 0 {
        return body;
    }
    let mut w = 1usize;
    loop {
        let total = body.len() + non_last_vars * w;
        let needed = offset_width(total);
        if needed <= w {
            break;
        }
        w = needed;
    }
    let mut out = body;
    for &end in ends.iter().rev() {
        write_offset_le(&mut out, end, w);
    }
    out
}

fn write_offset_le(out: &mut Vec<u8>, val: usize, width: usize) {
    match width {
        1 => out.push(val as u8),
        2 => out.extend_from_slice(&(val as u16).to_le_bytes()),
        4 => out.extend_from_slice(&(val as u32).to_le_bytes()),
        8 => out.extend_from_slice(&(val as u64).to_le_bytes()),
        _ => unreachable!(),
    }
}

/// Metadata extracted for a single OSTree ref (`app/<id>/x86_64/stable` or `runtime/...`)
/// inside `summaries/<arch-sha256>.gz`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SummaryRefEntry {
    pub ref_name: String,
    pub commit_sha256: String,
    pub commit_bytes: [u8; 32],
    /// Required runtime ref from `[Application]`/`[Runtime]` `runtime=...` in `xa.data`/`xa.cache`
    /// (e.g. `org.kde.Platform/x86_64/6.8`), normalized without `runtime/` prefix.
    pub required_runtime: Option<String>,
    /// Host ref from `[ExtensionOf] ref=...` (e.g. `app/org.fcitx.Fcitx5/x86_64/stable`),
    /// validated as a 4-segment OSTree ref.
    pub extension_of_ref: Option<String>,
    /// Host runtime ref from `[ExtensionOf] runtime=...` (e.g. `org.kde.Platform/x86_64/6.11`),
    /// normalized without `runtime/` prefix (matching `required_runtime`).
    pub extension_of_runtime: Option<String>,
    /// Raw INI metadata from `xa.data` / `xa.cache` (`(tts)`).
    pub flatpak_metadata_ini: Option<String>,
    /// True when the Flatpak requires online vendor payload download (`[Extra Data]` / `eds`)
    /// at install time and therefore cannot complete fully offline.
    pub has_extra_data: bool,
}

fn parse_xa_cache_map(buf: &[u8]) -> Result<BTreeMap<String, String>, String> {
    let mut out = BTreeMap::new();
    for entry in split_var_array(buf, 8)? {
        let kv = split_tuple(entry, &[FieldSpec::VAR_1, FieldSpec::VAR_8])?;
        let key = decode_str(kv[0])?;
        if let Ok(fields) = split_tuple(kv[1], &[FieldSpec::U64, FieldSpec::U64, FieldSpec::VAR_1])
            && let Ok(ini) = decode_str(fields[2])
        {
            out.insert(key.to_string(), ini.to_string());
        }
    }
    Ok(out)
}

fn ini_has_extra_data(ini: &str) -> bool {
    ini.lines().any(|raw| {
        let line = raw.trim();
        line.eq_ignore_ascii_case("[Extra Data]") || line.starts_with("[Extra Data ")
    })
}

/// Parse `summaries/<arch>.gz` (uncompressed GVariant `(a(s(taya{sv}))a{sv})`).
pub fn parse_arch_summary(buf: &[u8]) -> Result<BTreeMap<String, SummaryRefEntry>, String> {
    let root = split_tuple(buf, &[FieldSpec::VAR_8, FieldSpec::VAR_8])?;

    // Optional top-level `xa.cache` (`a{s(tts)}`) used by non-indexed/older Flatpak summaries.
    let mut xa_cache: BTreeMap<String, String> = BTreeMap::new();
    if !root[1].is_empty()
        && let Ok(top_meta) = parse_asv(root[1])
        && let Some(&(cache_bytes, cache_ty)) = top_meta.get("xa.cache")
        && cache_ty == "a{s(tts)}"
    {
        xa_cache = parse_xa_cache_map(cache_bytes)?;
    }

    let mut out = BTreeMap::new();

    for item in split_var_array(root[0], 8)? {
        let pair = split_tuple(item, &[FieldSpec::VAR_1, FieldSpec::VAR_8])?;
        let ref_name = decode_str(pair[0])?.to_string();
        if is_hostile_ref_name(&ref_name) {
            return Err(format!(
                "unsafe or malformed OSTree ref `{ref_name}` in summary"
            ));
        }
        if !is_safe_ostree_ref(&ref_name) {
            // Safely skip non-4-segment Flathub auxiliary/legacy refs such as `appstream/x86_64`,
            // `appstream2/x86_64`, `ostree-metadata`, or legacy `org.freedesktop.Platform.GL.default/x86_64/20.08`.
            continue;
        }

        let info = split_tuple(
            pair[1],
            &[FieldSpec::U64, FieldSpec::VAR_1, FieldSpec::VAR_8],
        )?;
        if info[1].len() != 32 {
            continue;
        }
        let mut commit_bytes = [0u8; 32];
        commit_bytes.copy_from_slice(info[1]);
        let commit_sha256 = hex::encode(commit_bytes);

        let rmeta = parse_asv(info[2])?;
        let mut flatpak_metadata_ini = None;
        let mut required_runtime = None;
        let mut extension_of_ref = None;
        let mut extension_of_runtime = None;
        let mut has_extra_data = rmeta.contains_key("eds");

        if let Some(&(xa_bytes, xa_ty)) = rmeta.get("xa.data")
            && xa_ty == "(tts)"
            && let Ok(xa_fields) = split_tuple(
                xa_bytes,
                &[FieldSpec::U64, FieldSpec::U64, FieldSpec::VAR_1],
            )
            && let Ok(ini_str) = decode_str(xa_fields[2])
        {
            required_runtime = extract_ini_runtime(ini_str)?;
            (extension_of_ref, extension_of_runtime) = extract_ini_extension_of(ini_str)?;
            has_extra_data |= ini_has_extra_data(ini_str);
            flatpak_metadata_ini = Some(ini_str.to_string());
        } else if let Some(ini_str) = xa_cache.get(&ref_name) {
            required_runtime = extract_ini_runtime(ini_str)?;
            (extension_of_ref, extension_of_runtime) = extract_ini_extension_of(ini_str)?;
            has_extra_data |= ini_has_extra_data(ini_str);
            flatpak_metadata_ini = Some(ini_str.clone());
        }

        out.insert(
            ref_name.clone(),
            SummaryRefEntry {
                ref_name,
                commit_sha256,
                commit_bytes,
                required_runtime,
                extension_of_ref,
                extension_of_runtime,
                flatpak_metadata_ini,
                has_extra_data,
            },
        );
    }

    Ok(out)
}

fn extract_ini_runtime(ini: &str) -> Result<Option<String>, String> {
    let mut in_app_or_rt = false;
    for raw_line in ini.lines() {
        let line = raw_line.trim();
        if line.starts_with('[') && line.ends_with(']') {
            in_app_or_rt = matches!(line, "[Application]" | "[Runtime]");
            continue;
        }
        if in_app_or_rt
            && let Some((key, val)) = line.split_once('=')
            && key.trim() == "runtime"
        {
            let clean = val.trim();
            if !clean.is_empty() {
                let short = clean.strip_prefix("runtime/").unwrap_or(clean);
                if is_hostile_ref_name(clean) || is_hostile_ref_name(short) {
                    return Err(format!(
                        "unsafe OSTree runtime ref `{clean}` in xa.data metadata"
                    ));
                }
                let full_ref = format!("runtime/{short}");
                if is_safe_ostree_ref(&full_ref) {
                    return Ok(Some(short.to_string()));
                }
                // Match `extract_ini_extension_of` blast-radius isolation: ignore benign
                // non-4-segment upstream quirk values instead of failing all ~19k refs.
                return Ok(None);
            }
        }
    }
    Ok(None)
}

/// Extract `[ExtensionOf] ref=...` and `[ExtensionOf] runtime=...` from `xa.data`/`xa.cache` INI.
///
/// Flathub `[ExtensionOf]` uses asymmetric prefixes in the wild:
/// - `ref = app/org.fcitx.Fcitx5/x86_64/stable` (4-segment ref with `app/` or `runtime/` prefix)
/// - `runtime = org.kde.Platform/x86_64/6.11` (3-segment ref without `runtime/` prefix)
///
/// Blast-radius control across the full ~19k-ref summary: fail closed immediately on hostile
/// traversal/control-char payloads (`is_hostile_ref_name`), while safely ignoring benign
/// non-4-segment third-party values so an unrelated upstream package cannot break every build.
fn extract_ini_extension_of(ini: &str) -> Result<(Option<String>, Option<String>), String> {
    let mut in_ext_of = false;
    let mut ext_ref: Option<String> = None;
    let mut ext_runtime: Option<String> = None;
    for raw_line in ini.lines() {
        let line = raw_line.trim();
        if line.starts_with('[') && line.ends_with(']') {
            in_ext_of = line == "[ExtensionOf]";
            continue;
        }
        if !in_ext_of {
            continue;
        }
        let Some((key, val)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let clean = val.trim();
        if clean.is_empty() {
            continue;
        }
        match key {
            "ref" => {
                if is_hostile_ref_name(clean) {
                    return Err(format!(
                        "unsafe OSTree ExtensionOf ref `{clean}` in xa.data metadata"
                    ));
                }
                if is_safe_ostree_ref(clean) {
                    ext_ref = Some(clean.to_string());
                }
            }
            "runtime" => {
                let short = clean.strip_prefix("runtime/").unwrap_or(clean);
                if is_hostile_ref_name(clean) || is_hostile_ref_name(short) {
                    return Err(format!(
                        "unsafe OSTree ExtensionOf runtime `{clean}` in xa.data metadata"
                    ));
                }
                let full_ref = format!("runtime/{short}");
                if is_safe_ostree_ref(&full_ref) {
                    ext_runtime = Some(short.to_string());
                }
            }
            _ => {}
        }
    }
    Ok((ext_ref, ext_runtime))
}

/// Encode a 32-byte OSTree SHA-256 digest into OSTree's modified Base64 delta directory key
/// (`/` replaced by `_`, trailing `=` stripped -> `(first_2_chars, remaining_41_chars)`).
pub fn ostree_delta_key(csum: &[u8; 32]) -> (String, String) {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+_";
    let mut s = String::with_capacity(44);
    let mut i = 0usize;
    while i + 3 <= 32 {
        let n = (u32::from(csum[i]) << 16) | (u32::from(csum[i + 1]) << 8) | u32::from(csum[i + 2]);
        s.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
        s.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
        s.push(TABLE[((n >> 6) & 0x3F) as usize] as char);
        s.push(TABLE[(n & 0x3F) as usize] as char);
        i += 3;
    }
    // 32 % 3 == 2 remaining bytes (csum[30], csum[31]) -> 3 base64 chars, no '=' padding
    let n = (u32::from(csum[30]) << 16) | (u32::from(csum[31]) << 8);
    s.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
    s.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
    s.push(TABLE[((n >> 6) & 0x3F) as usize] as char);
    (s[..2].to_string(), s[2..].to_string())
}

/// Extract raw OpenPGP detached signature blobs from an OSTree `summary.idx.sig` or `.commitmeta`
/// GVariant `a{sv}` dictionary (`ostree.gpgsigs` -> `aay`).
pub fn extract_ostree_gpgsigs(buf: &[u8]) -> Result<Vec<Vec<u8>>, String> {
    let map = parse_asv(buf)?;
    let Some(&(val_bytes, val_ty)) = map.get("ostree.gpgsigs") else {
        return Err("OSTree signature metadata missing `ostree.gpgsigs` entry".into());
    };
    if val_ty != "aay" {
        return Err(format!("unexpected ostree.gpgsigs type `{val_ty}`"));
    }
    let sigs = split_var_array(val_bytes, 1)?;
    let out: Vec<Vec<u8>> = sigs
        .into_iter()
        .filter(|s| !s.is_empty())
        .map(|s| s.to_vec())
        .collect();
    if out.is_empty() {
        return Err("OSTree `ostree.gpgsigs` contains zero non-empty signatures".into());
    }
    Ok(out)
}

/// Validate an OSTree `.commitmeta` detached metadata file (`a{sv}` GVariant).
///
/// Rejects empty, truncated, HTML, or malformed payloads before committing into the permanent
/// content-addressed cache so a corrupt mirror triggers fallback to healthy mirrors instead of
/// permanently poisoning the local OSTree cache.
pub fn validate_ostree_commitmeta(buf: &[u8]) -> Result<(), String> {
    if buf.is_empty() {
        return Err("empty OSTree .commitmeta payload".into());
    }
    let map = parse_asv(buf)?;
    if map.is_empty() {
        return Err("OSTree .commitmeta dictionary is empty".into());
    }
    let mut has_non_empty_entry = false;
    for (key, (val_bytes, val_ty)) in &map {
        if key == "ostree.gpgsigs" {
            if *val_ty != "aay" {
                return Err(format!(
                    "unexpected ostree.gpgsigs type `{val_ty}` in .commitmeta"
                ));
            }
            let sigs = split_var_array(val_bytes, 1)?;
            if sigs.is_empty() || sigs.iter().any(|s| s.is_empty()) {
                return Err("OSTree .commitmeta contains empty ostree.gpgsigs entry".into());
            }
            has_non_empty_entry = true;
        } else if !val_bytes.is_empty() {
            has_non_empty_entry = true;
        }
    }
    if !has_non_empty_entry {
        return Err("OSTree .commitmeta contains no non-empty signature or metadata values".into());
    }
    Ok(())
}

/// Parse `delta-indexes/<d0>/<d1>.index` (`a{sv}`), returning the expected SHA-256 hex digest of
/// the from-scratch `deltas/<d0>/<d1>/superblock` for `target_commit_hex`.
pub fn parse_delta_index_from_scratch(
    buf: &[u8],
    target_commit_hex: &str,
) -> Result<Option<String>, String> {
    let top = parse_asv(buf)?;
    let Some(&(deltas_bytes, deltas_ty)) = top.get("ostree.static-deltas") else {
        return Ok(None);
    };
    match deltas_ty {
        "a{sv}" => {
            let map = parse_asv(deltas_bytes)?;
            if let Some(&(val_bytes, val_ty)) = map.get(target_commit_hex)
                && val_ty == "ay"
                && val_bytes.len() == 32
            {
                return Ok(Some(hex::encode(val_bytes)));
            }
            Ok(None)
        }
        "a{say}" => {
            for entry in split_var_array(deltas_bytes, 1)? {
                let kv = split_tuple(entry, &[FieldSpec::VAR_1, FieldSpec::VAR_1])?;
                if decode_str(kv[0])? == target_commit_hex && kv[1].len() == 32 {
                    return Ok(Some(hex::encode(kv[1])));
                }
            }
            Ok(None)
        }
        _ => Err(format!(
            "unsupported ostree.static-deltas type `{deltas_ty}`"
        )),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeltaPartSpec {
    pub index: usize,
    pub sha256: String,
    pub compressed_bytes: u64,
    pub uncompressed_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeltaFallbackObject {
    pub obj_type: u8,
    pub sha256: String,
    pub compressed_bytes: u64,
}

impl DeltaFallbackObject {
    /// Map OSTree numeric object type (`OstreeObjectType`) to its `archive-z2` file extension.
    pub fn archive_extension(&self) -> Result<&'static str, String> {
        match self.obj_type {
            1 => Ok("filez"),
            2 => Ok("dirtree"),
            3 => Ok("dirmeta"),
            4 => Ok("commit"),
            other => Err(format!("unsupported OSTree fallback object type {other}")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedDeltaSuperblock {
    pub from_csum: Vec<u8>,
    pub to_csum: [u8; 32],
    pub commit_bytes: Vec<u8>,
    pub parts: Vec<DeltaPartSpec>,
    pub fallbacks: Vec<DeltaFallbackObject>,
}

/// Determine byte order of integer size fields inside a static-delta superblock, matching
/// upstream `libostree` (`ostree_static_delta_superblock_get_endianness()`):
/// 1. Check `ostree.endianness` (`y`) in `fields[0]` metadata (`b'l'` = LE, `b'B'` = BE).
/// 2. Fall back to inspecting `parts[0]`'s `u32` version field (always small, e.g. `0..=255`).
/// 3. Default to little-endian (matching x86_64/arm64 Flathub builders).
fn detect_superblock_big_endian(meta_bytes: &[u8], parts_raw: &[&[u8]]) -> Result<bool, String> {
    if !meta_bytes.is_empty() {
        let meta = parse_asv(meta_bytes)?;
        if let Some(&(val, ty)) = meta.get("ostree.endianness")
            && ty == "y"
            && val.len() == 1
        {
            return match val[0] {
                b'B' => Ok(true),
                b'l' => Ok(false),
                other => Err(format!(
                    "unsupported ostree.endianness byte `{other:#x}` in delta superblock"
                )),
            };
        }
    }
    if let Some(first_part) = parts_raw.first() {
        let pf = split_tuple(
            first_part,
            &[
                FieldSpec::U32,
                FieldSpec::VAR_1,
                FieldSpec::U64,
                FieldSpec::U64,
                FieldSpec::VAR_1,
            ],
        )?;
        let raw_ver: [u8; 4] = pf[0].try_into().unwrap();
        let le_ver = u32::from_le_bytes(raw_ver);
        let be_ver = u32::from_be_bytes(raw_ver);
        if be_ver > 0 && be_ver <= 255 && le_ver > 255 {
            return Ok(true);
        }
    }
    Ok(false)
}

#[inline]
fn decode_u64_endian(bytes: &[u8], big_endian: bool) -> u64 {
    let arr: [u8; 8] = bytes.try_into().unwrap();
    if big_endian {
        u64::from_be_bytes(arr)
    } else {
        u64::from_le_bytes(arr)
    }
}

/// Parse `deltas/<d0>/<d1>/superblock` (`OSTREE_STATIC_DELTA_SUPERBLOCK_FORMAT` =
/// `(a{sv}tayayayaya(uayttay)a(yaytt))`).
///
/// Per upstream `libostree`, only the top-level `timestamp` (`fields[1]`) is fixed big-endian;
/// size integers inside `parts` (`a(uayttay)`) and `fallbacks` (`a(yaytt)`) follow the
/// `ostree.endianness` byte (`'l'` little-endian on x86_64 Flathub, `'B'` big-endian).
pub fn parse_delta_superblock(buf: &[u8]) -> Result<ParsedDeltaSuperblock, String> {
    let fields = split_tuple(
        buf,
        &[
            FieldSpec::VAR_8, // 0: a{sv} metadata
            FieldSpec::U64,   // 1: t timestamp (BE)
            FieldSpec::VAR_1, // 2: ay from_csum
            FieldSpec::VAR_1, // 3: ay to_csum
            FieldSpec::VAR_1, // 4: ay commit object bytes
            FieldSpec::VAR_1, // 5: ay recurse dependencies
            FieldSpec::VAR_8, // 6: a(uayttay) delta parts
            FieldSpec::VAR_8, // 7: a(yaytt) fallback objects
        ],
    )?;

    if !(fields[2].is_empty() || fields[2].len() == 32) {
        return Err(format!(
            "delta superblock from_csum has invalid length {}",
            fields[2].len()
        ));
    }
    let to_csum: [u8; 32] = fields[3].try_into().map_err(|_| {
        format!(
            "delta superblock to_csum must be 32 bytes (got {})",
            fields[3].len()
        )
    })?;
    let from_csum = fields[2].to_vec();
    let commit_bytes = fields[4].to_vec();

    let parts_raw = split_var_array(fields[6], 8)?;
    let big_endian = detect_superblock_big_endian(fields[0], &parts_raw)?;

    let mut parts = Vec::with_capacity(parts_raw.len());
    for (idx, pbuf) in parts_raw.into_iter().enumerate() {
        let pf = split_tuple(
            pbuf,
            &[
                FieldSpec::U32,
                FieldSpec::VAR_1,
                FieldSpec::U64,
                FieldSpec::U64,
                FieldSpec::VAR_1,
            ],
        )?;
        if pf[1].len() != 32 {
            return Err(format!("delta part {idx} checksum is not 32 bytes"));
        }
        let csize = decode_u64_endian(pf[2], big_endian);
        let usize_bytes = decode_u64_endian(pf[3], big_endian);
        parts.push(DeltaPartSpec {
            index: idx,
            sha256: hex::encode(pf[1]),
            compressed_bytes: csize,
            uncompressed_bytes: usize_bytes,
        });
    }

    let mut fallbacks = Vec::new();
    for (idx, fbuf) in split_var_array(fields[7], 8)?.into_iter().enumerate() {
        let ff = split_tuple(
            fbuf,
            &[
                FieldSpec::BYTE,
                FieldSpec::VAR_1,
                FieldSpec::U64,
                FieldSpec::U64,
            ],
        )?;
        if ff[1].len() != 32 {
            return Err(format!("delta fallback {idx} checksum is not 32 bytes"));
        }
        let obj_type = ff[0][0];
        let csize = decode_u64_endian(ff[2], big_endian);
        let fb = DeltaFallbackObject {
            obj_type,
            sha256: hex::encode(ff[1]),
            compressed_bytes: csize,
        };
        let _ = fb.archive_extension()?;
        fallbacks.push(fb);
    }

    Ok(ParsedDeltaSuperblock {
        from_csum,
        to_csum,
        commit_bytes,
        parts,
        fallbacks,
    })
}

#[cfg(test)]
pub(crate) mod test_helpers {
    use super::*;

    fn write_offset(out: &mut Vec<u8>, val: usize, width: usize) {
        match width {
            1 => out.push(val as u8),
            2 => out.extend_from_slice(&(val as u16).to_le_bytes()),
            4 => out.extend_from_slice(&(val as u32).to_le_bytes()),
            8 => out.extend_from_slice(&(val as u64).to_le_bytes()),
            _ => unreachable!(),
        }
    }

    pub fn gv_str(s: &str) -> Vec<u8> {
        let mut b = s.as_bytes().to_vec();
        b.push(0);
        b
    }

    pub fn gv_variant(val: &[u8], sig: &str) -> Vec<u8> {
        let mut b = val.to_vec();
        b.push(0);
        b.extend_from_slice(sig.as_bytes());
        b
    }

    pub fn gv_tuple(fields: &[(&[u8], FieldSpec)]) -> Vec<u8> {
        encode_tuple(fields)
    }

    pub fn gv_var_array(items: &[Vec<u8>], elem_align: usize) -> Vec<u8> {
        if items.is_empty() {
            return Vec::new();
        }
        let mut body = Vec::new();
        let mut ends = Vec::with_capacity(items.len());
        for item in items {
            let aligned = align_up(body.len(), elem_align).unwrap();
            body.resize(aligned, 0);
            body.extend_from_slice(item);
            ends.push(body.len());
        }
        let mut w = 1usize;
        loop {
            let total = body.len() + items.len() * w;
            let needed = offset_width(total);
            if needed <= w {
                break;
            }
            w = needed;
        }
        let mut out = body;
        for end in ends {
            write_offset(&mut out, end, w);
        }
        out
    }

    /// Encode a synthetic uncompressed GVariant arch summary `(a(s(taya{sv}))a{sv})`.
    pub fn build_synthetic_arch_summary(entries: &[(&str, [u8; 32], Option<&str>)]) -> Vec<u8> {
        let mut encoded_entries = Vec::new();
        for (ref_name, csum, ini_opt) in entries {
            let asv = if let Some(ini) = ini_opt {
                let ini_s = gv_str(ini);
                let xa_tuple = gv_tuple(&[
                    (&0u64.to_le_bytes(), FieldSpec::U64),
                    (&0u64.to_le_bytes(), FieldSpec::U64),
                    (&ini_s, FieldSpec::VAR_1),
                ]);
                let xa_v = gv_variant(&xa_tuple, "(tts)");
                let key_s = gv_str("xa.data");
                let kv = gv_tuple(&[(&key_s, FieldSpec::VAR_1), (&xa_v, FieldSpec::VAR_8)]);
                gv_var_array(&[kv], 8)
            } else {
                Vec::new()
            };
            let info = gv_tuple(&[
                (&1024u64.to_le_bytes(), FieldSpec::U64),
                (csum.as_slice(), FieldSpec::VAR_1),
                (&asv, FieldSpec::VAR_8),
            ]);
            let ref_s = gv_str(ref_name);
            let pair = gv_tuple(&[(&ref_s, FieldSpec::VAR_1), (&info, FieldSpec::VAR_8)]);
            encoded_entries.push(pair);
        }
        let arr = gv_var_array(&encoded_entries, 8);
        gv_tuple(&[(&arr, FieldSpec::VAR_8), (&[], FieldSpec::VAR_8)])
    }
}

#[cfg(test)]
mod tests {
    use super::test_helpers::build_synthetic_arch_summary;
    use super::*;

    #[test]
    fn validates_safe_ostree_refs_and_blocks_traversal() {
        for good in [
            "app/org.videolan.VLC/x86_64/stable",
            "runtime/org.freedesktop.Platform/x86_64/24.08",
            "runtime/org.freedesktop.Platform.GL.default/x86_64/24.08-extra",
            "app/io.github.foo_bar-1/aarch64/beta",
        ] {
            assert!(is_safe_ostree_ref(good), "expected valid ref: {good}");
        }

        for bad in [
            "",
            "app/org.evil.App/x86_64/../../../../tmp/pwn",
            "app/org.evil.App/x86_64/..",
            "app/.hidden/x86_64/stable",
            "app/org..evil/x86_64/stable",
            "app/org.evil\\App/x86_64/stable",
            "app/C:evil/x86_64/stable",
            "/app/org.videolan.VLC/x86_64/stable",
            "app/org.videolan.VLC/x86_64/stable/",
            "app/org.videolan.VLC/x86_64",
            "other/org.videolan.VLC/x86_64/stable",
            &format!("app/{}/x86_64/stable", "a".repeat(250)),
        ] {
            assert!(!is_safe_ostree_ref(bad), "expected rejected ref: {bad}");
        }
    }

    #[test]
    fn parse_arch_summary_rejects_path_traversal_in_ref_name_and_xa_runtime() {
        let evil_ref_buf = build_synthetic_arch_summary(&[(
            "app/org.evil.App/x86_64/../../../../tmp/pwn",
            [0x11; 32],
            None,
        )]);
        let err = parse_arch_summary(&evil_ref_buf).unwrap_err();
        assert!(err.contains("unsafe"), "{err}");

        let evil_rt_buf = build_synthetic_arch_summary(&[(
            "app/org.videolan.VLC/x86_64/stable",
            [0x22; 32],
            Some("[Application]\nruntime=org.evil.Platform/x86_64/../../../../tmp/pwn\n"),
        )]);
        let err_rt = parse_arch_summary(&evil_rt_buf).unwrap_err();
        assert!(err_rt.contains("unsafe"), "{err_rt}");

        // Benign Flathub auxiliary & legacy 3-segment refs are skipped while valid app ref parses.
        let valid_with_aux = build_synthetic_arch_summary(&[
            ("appstream2/x86_64", [0x33; 32], None),
            (
                "org.freedesktop.Platform.GL.default/x86_64/20.08",
                [0x34; 32],
                None,
            ),
            (
                "app/org.videolan.VLC/x86_64/stable",
                [0x44; 32],
                Some("[Application]\nruntime = org.freedesktop.Platform/x86_64/24.08\n"),
            ),
            (
                "app/com.google.Chrome/x86_64/stable",
                [0x55; 32],
                Some(
                    "[Application]\nruntime=org.freedesktop.Platform/x86_64/24.08\n[Extra Data]\nname=chrome.deb\n",
                ),
            ),
        ]);
        let parsed = parse_arch_summary(&valid_with_aux).unwrap();
        assert_eq!(parsed.len(), 2);
        let vlc = &parsed["app/org.videolan.VLC/x86_64/stable"];
        assert_eq!(
            vlc.required_runtime.as_deref(),
            Some("org.freedesktop.Platform/x86_64/24.08")
        );
        assert!(!vlc.has_extra_data);
        let chrome = &parsed["app/com.google.Chrome/x86_64/stable"];
        assert!(chrome.has_extra_data);
    }

    #[test]
    fn parse_arch_summary_extracts_asymmetric_extension_of_and_isolates_blast_radius() {
        let buf = build_synthetic_arch_summary(&[
            (
                "runtime/org.fcitx.Fcitx5.Addon.ChineseAddons/x86_64/stable",
                [0x61; 32],
                Some(
                    "[Runtime]\nname=org.fcitx.Fcitx5.Addon.ChineseAddons\n\
                     [ExtensionOf]\nref = app/org.fcitx.Fcitx5/x86_64/stable\n\
                     runtime = org.kde.Platform/x86_64/6.11\n",
                ),
            ),
            (
                "runtime/org.example.LegacyAddon/x86_64/stable",
                [0x62; 32],
                Some("[ExtensionOf]\nref=legacy-non-4-seg\nruntime=also-short\n"),
            ),
        ]);
        let parsed = parse_arch_summary(&buf).unwrap();
        let addon = &parsed["runtime/org.fcitx.Fcitx5.Addon.ChineseAddons/x86_64/stable"];
        assert_eq!(
            addon.extension_of_ref.as_deref(),
            Some("app/org.fcitx.Fcitx5/x86_64/stable")
        );
        assert_eq!(
            addon.extension_of_runtime.as_deref(),
            Some("org.kde.Platform/x86_64/6.11")
        );
        let legacy = &parsed["runtime/org.example.LegacyAddon/x86_64/stable"];
        assert_eq!(legacy.extension_of_ref, None);
        assert_eq!(legacy.extension_of_runtime, None);

        let hostile_buf = build_synthetic_arch_summary(&[(
            "runtime/org.evil.Addon/x86_64/stable",
            [0x63; 32],
            Some("[ExtensionOf]\nref=app/org.evil/x86_64/../../../etc/passwd\n"),
        )]);
        let err = parse_arch_summary(&hostile_buf).unwrap_err();
        assert!(err.contains("unsafe"), "{err}");
    }

    #[test]
    fn parse_delta_superblock_respects_ostree_endianness_little_and_big() {
        use super::test_helpers::{gv_str, gv_tuple, gv_var_array, gv_variant};

        let make_sb = |endian_opt: Option<u8>, big_endian: bool, part_csize: u64, fb_csize: u64| {
            let meta = if let Some(eb) = endian_opt {
                let k = gv_str("ostree.endianness");
                let v = gv_variant(&[eb], "y");
                let kv = gv_tuple(&[(&k, FieldSpec::VAR_1), (&v, FieldSpec::VAR_8)]);
                gv_var_array(&[kv], 8)
            } else {
                Vec::new()
            };
            let ver = if big_endian {
                0u32.to_be_bytes()
            } else {
                0u32.to_le_bytes()
            };
            let enc_u64 = |v: u64| {
                if big_endian {
                    v.to_be_bytes()
                } else {
                    v.to_le_bytes()
                }
            };
            let p_c = enc_u64(part_csize);
            let p_u = enc_u64(part_csize * 3);
            let p0 = gv_tuple(&[
                (&ver, FieldSpec::U32),
                (&[0xAAu8; 32], FieldSpec::VAR_1),
                (&p_c, FieldSpec::U64),
                (&p_u, FieldSpec::U64),
                (b"ops", FieldSpec::VAR_1),
            ]);
            let parts = gv_var_array(&[p0], 8);
            let fb_c = enc_u64(fb_csize);
            let fb_u = enc_u64(fb_csize * 2);
            let fb0 = gv_tuple(&[
                (&[1u8], FieldSpec::BYTE),
                (&[0xBBu8; 32], FieldSpec::VAR_1),
                (&fb_c, FieldSpec::U64),
                (&fb_u, FieldSpec::U64),
            ]);
            let fbs = gv_var_array(&[fb0], 8);
            gv_tuple(&[
                (&meta, FieldSpec::VAR_8),
                (&0x6553_f100u64.to_be_bytes(), FieldSpec::U64),
                (&[], FieldSpec::VAR_1),
                (&[0xCCu8; 32], FieldSpec::VAR_1),
                (b"COMMIT", FieldSpec::VAR_1),
                (&[], FieldSpec::VAR_1),
                (&parts, FieldSpec::VAR_8),
                (&fbs, FieldSpec::VAR_8),
            ])
        };

        // Real Flathub x86_64 VLC part[0] size (8,147,805 bytes) stored little-endian (`'l'`).
        // Previously `from_be_bytes` decoded this as 6,724,855,008,036,126,720 (~6.26 billion GiB).
        let sb_le = make_sb(Some(b'l'), false, 8_147_805, 1_234_567);
        let parsed_le = parse_delta_superblock(&sb_le).unwrap();
        assert_eq!(parsed_le.parts[0].compressed_bytes, 8_147_805);
        assert_eq!(parsed_le.parts[0].uncompressed_bytes, 8_147_805 * 3);
        assert_eq!(parsed_le.fallbacks[0].compressed_bytes, 1_234_567);

        // Explicit big-endian (`'B'`) superblock.
        let sb_be = make_sb(Some(b'B'), true, 4_096_000, 512_000);
        let parsed_be = parse_delta_superblock(&sb_be).unwrap();
        assert_eq!(parsed_be.parts[0].compressed_bytes, 4_096_000);
        assert_eq!(parsed_be.fallbacks[0].compressed_bytes, 512_000);

        // Missing `ostree.endianness` with version 0 defaults to little-endian.
        let sb_default_le = make_sb(None, false, 8_147_805, 65_536);
        let parsed_def = parse_delta_superblock(&sb_default_le).unwrap();
        assert_eq!(parsed_def.parts[0].compressed_bytes, 8_147_805);
        assert_eq!(parsed_def.fallbacks[0].compressed_bytes, 65_536);
    }
}
