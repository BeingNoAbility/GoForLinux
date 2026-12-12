//! Pure-Rust GVariant reader for Flathub / OSTree metadata & indexed static deltas:
//! - `summary.idx` (`(a{s(aya{sv})}a{sv})`)
//! - `summaries/<arch-sha256>.gz` (`(a(s(taya{sv}))a{sv})`, including `xa.data` `(tts)` INI)
//! - `delta-indexes/<d0>/<d1>.index` (`a{sv}` -> `ostree.static-deltas` `a{sv}`/`a{say}`)
//! - `deltas/<d0>/<d1>/superblock` (`(a{sv}tayayayaya(uayttay)a(yaytt))`)

use std::collections::BTreeMap;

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
    let mut out = Vec::with_capacity(count);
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

/// Metadata extracted for a single OSTree ref (`app/<id>/x86_64/stable` or `runtime/...`)
/// inside `summaries/<arch-sha256>.gz`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SummaryRefEntry {
    pub ref_name: String,
    pub commit_sha256: String,
    pub commit_bytes: [u8; 32],
    /// Required runtime ref from `[Application]`/`[Runtime]` `runtime=...` in `xa.data` (e.g.
    /// `org.kde.Platform/x86_64/6.8`), normalized without `runtime/` prefix.
    pub required_runtime: Option<String>,
    /// Raw INI metadata from `xa.data` (`(tts)`).
    pub flatpak_metadata_ini: Option<String>,
}

/// Parse `summaries/<arch>.gz` (uncompressed GVariant `(a(s(taya{sv}))a{sv})`).
pub fn parse_arch_summary(buf: &[u8]) -> Result<BTreeMap<String, SummaryRefEntry>, String> {
    let root = split_tuple(buf, &[FieldSpec::VAR_8, FieldSpec::VAR_8])?;
    let mut out = BTreeMap::new();

    for item in split_var_array(root[0], 8)? {
        let pair = split_tuple(item, &[FieldSpec::VAR_1, FieldSpec::VAR_8])?;
        let ref_name = decode_str(pair[0])?.to_string();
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

        if let Some(&(xa_bytes, xa_ty)) = rmeta.get("xa.data")
            && xa_ty == "(tts)"
            && let Ok(xa_fields) = split_tuple(
                xa_bytes,
                &[FieldSpec::U64, FieldSpec::U64, FieldSpec::VAR_1],
            )
            && let Ok(ini_str) = decode_str(xa_fields[2])
        {
            required_runtime = extract_ini_runtime(ini_str);
            flatpak_metadata_ini = Some(ini_str.to_string());
        }

        out.insert(
            ref_name.clone(),
            SummaryRefEntry {
                ref_name,
                commit_sha256,
                commit_bytes,
                required_runtime,
                flatpak_metadata_ini,
            },
        );
    }

    Ok(out)
}

fn extract_ini_runtime(ini: &str) -> Option<String> {
    let mut in_app_or_rt = false;
    for raw_line in ini.lines() {
        let line = raw_line.trim();
        if line.starts_with('[') && line.ends_with(']') {
            in_app_or_rt = matches!(line, "[Application]" | "[Runtime]");
            continue;
        }
        if in_app_or_rt && let Some(val) = line.strip_prefix("runtime=") {
            let clean = val.trim();
            if !clean.is_empty() {
                return Some(clean.strip_prefix("runtime/").unwrap_or(clean).to_string());
            }
        }
    }
    None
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
    pub commit_bytes: Vec<u8>,
    pub parts: Vec<DeltaPartSpec>,
    pub fallbacks: Vec<DeltaFallbackObject>,
}

/// Parse `deltas/<d0>/<d1>/superblock` (`OSTREE_STATIC_DELTA_SUPERBLOCK_FORMAT` =
/// `(a{sv}tayayayaya(uayttay)a(yaytt))`).
///
/// Integer sizes inside OSTree static delta superblocks are stored in network (big-endian) order.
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

    let commit_bytes = fields[4].to_vec();

    let mut parts = Vec::new();
    for (idx, pbuf) in split_var_array(fields[6], 8)?.into_iter().enumerate() {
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
        let csize = u64::from_be_bytes(pf[2].try_into().unwrap());
        let usize_bytes = u64::from_be_bytes(pf[3].try_into().unwrap());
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
        let csize = u64::from_be_bytes(ff[2].try_into().unwrap());
        let fb = DeltaFallbackObject {
            obj_type,
            sha256: hex::encode(ff[1]),
            compressed_bytes: csize,
        };
        let _ = fb.archive_extension()?;
        fallbacks.push(fb);
    }

    Ok(ParsedDeltaSuperblock {
        commit_bytes,
        parts,
        fallbacks,
    })
}
