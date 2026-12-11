use std::path::Path;

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if (crc & 1) != 0 {
                0xedb8_8320 ^ (crc >> 1)
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn adler32(bytes: &[u8]) -> u32 {
    let mut a = 1u32;
    let mut b = 0u32;
    for &byte in bytes {
        a = (a + u32::from(byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    (b << 16) | a
}

fn png_chunk(out: &mut Vec<u8>, tag: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(tag);
    out.extend_from_slice(data);
    let c = crc32(&out[start..]);
    out.extend_from_slice(&c.to_be_bytes());
}

fn zlib_stored(raw: &[u8]) -> Vec<u8> {
    let mut z = Vec::with_capacity(raw.len() + (raw.len() / 65_535 + 1) * 5 + 6);
    z.extend_from_slice(&[0x78, 0x01]);
    let chunks: Vec<&[u8]> = if raw.is_empty() {
        vec![&[]]
    } else {
        raw.chunks(65_535).collect()
    };
    for (idx, chunk) in chunks.iter().enumerate() {
        let is_last = idx + 1 == chunks.len();
        z.push(u8::from(is_last));
        let len = chunk.len() as u16;
        z.extend_from_slice(&len.to_le_bytes());
        z.extend_from_slice(&(!len).to_le_bytes());
        z.extend_from_slice(chunk);
    }
    z.extend_from_slice(&adler32(raw).to_be_bytes());
    z
}

fn dist_sq_seg(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let vx = bx - ax;
    let vy = by - ay;
    let wx = px - ax;
    let wy = py - ay;
    let len_sq = vx * vx + vy * vy;
    let t = if len_sq > 0.0 {
        ((wx * vx + wy * vy) / len_sq).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let dx = px - (ax + t * vx);
    let dy = py - (ay + t * vy);
    dx * dx + dy * dy
}

fn render_rgba_png(size: u32) -> Vec<u8> {
    let s = size as usize;
    let mut raw = vec![0u8; s * (1 + s * 4)];
    let sf = size as f32;
    let pad = sf * 0.055;
    let radius = sf * 0.22;
    let stroke_norm_sq = 0.043f32 * 0.043f32;

    for y in 0..s {
        let row = y * (1 + s * 4);
        raw[row] = 0;
        for x in 0..s {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            let qx = ((px - sf * 0.5).abs() - (sf * 0.5 - pad - radius)).max(0.0);
            let qy = ((py - sf * 0.5).abs() - (sf * 0.5 - pad - radius)).max(0.0);
            let dist_edge = (qx * qx + qy * qy).sqrt() - radius;
            let off = row + 1 + x * 4;
            if dist_edge > 0.5 {
                continue;
            }
            let alpha = if dist_edge > -0.5 {
                ((0.5 - dist_edge) * 255.0).round() as u8
            } else {
                255
            };
            let t = (px + py) / (2.0 * sf);
            let mut r = (15.0 + t * 18.0).round() as u8;
            let mut g = (23.0 + t * 22.0).round() as u8;
            let mut b = (42.0 + t * 28.0).round() as u8;

            let nx = px / sf;
            let ny = py / sf;
            let d1 = dist_sq_seg(nx, ny, 0.30, 0.36, 0.48, 0.50);
            let d2 = dist_sq_seg(nx, ny, 0.48, 0.50, 0.30, 0.64);
            let d3 = dist_sq_seg(nx, ny, 0.53, 0.64, 0.72, 0.64);
            if d1.min(d2).min(d3) <= stroke_norm_sq {
                r = 56;
                g = 189;
                b = 248;
            }
            raw[off] = r;
            raw[off + 1] = g;
            raw[off + 2] = b;
            raw[off + 3] = alpha;
        }
    }

    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&size.to_be_bytes());
    ihdr[4..8].copy_from_slice(&size.to_be_bytes());
    ihdr[8] = 8;
    ihdr[9] = 6;

    let mut out = Vec::new();
    out.extend_from_slice(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]);
    png_chunk(&mut out, b"IHDR", &ihdr);
    png_chunk(&mut out, b"IDAT", &zlib_stored(&raw));
    png_chunk(&mut out, b"IEND", &[]);
    out
}

fn build_ico(entries: &[(u32, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());

    let mut offset = 6 + (entries.len() * 16) as u32;
    for &(size, png) in entries {
        let dim = if size >= 256 { 0u8 } else { size as u8 };
        out.push(dim);
        out.push(dim);
        out.push(0);
        out.push(0);
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&(png.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += png.len() as u32;
    }
    for &(_, png) in entries {
        out.extend_from_slice(png);
    }
    out
}

fn ensure_bundle_icons() {
    let Ok(manifest_dir) = std::env::var("CARGO_MANIFEST_DIR") else {
        return;
    };
    let icons_dir = Path::new(&manifest_dir).join("icons");
    let required = [
        "32x32.png",
        "128x128.png",
        "128x128@2x.png",
        "icon.png",
        "icon.ico",
    ];
    if required.iter().all(|name| icons_dir.join(name).is_file()) {
        return;
    }
    let _ = std::fs::create_dir_all(&icons_dir);
    let png32 = render_rgba_png(32);
    let png48 = render_rgba_png(48);
    let png128 = render_rgba_png(128);
    let png256 = render_rgba_png(256);
    let ico = build_ico(&[(32, &png32), (48, &png48), (256, &png256)]);

    for (name, bytes) in [
        ("32x32.png", png32.as_slice()),
        ("128x128.png", png128.as_slice()),
        ("128x128@2x.png", png256.as_slice()),
        ("icon.png", png256.as_slice()),
        ("icon.ico", ico.as_slice()),
    ] {
        let path = icons_dir.join(name);
        if !path.is_file() {
            let _ = std::fs::write(path, bytes);
        }
    }
}

fn main() {
    // Cargo 1.100+ uses `build/<pkg>/<hash>/out` instead of `build/<pkg>-<hash>/out`,
    // whereas `tauri-build` 2.6.x walks 3 parents up from `OUT_DIR` when scanning for
    // `WebView2Loader.dll` on `windows-gnu` cross-builds. Ensure that directory exists.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu")
        && let Ok(out_dir) = std::env::var("OUT_DIR")
        && let Some(legacy_target) = std::path::Path::new(&out_dir)
            .parent()
            .and_then(|p| p.parent())
            .and_then(|p| p.parent())
    {
        let _ = std::fs::create_dir_all(legacy_target.join("build"));
    }
    ensure_bundle_icons();
    tauri_build::build();
}
