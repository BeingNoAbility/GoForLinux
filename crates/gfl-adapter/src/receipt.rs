//! Offline zero-secret HTML Setup Receipt & ISO/IEC 18004 QR Code SVG generator.
//!
//! Installed to `/usr/share/goforlinux/setup-receipt.html` (paired with an app-menu launcher
//! `/usr/share/applications/goforlinux-receipt.desktop`) so users, students, and creators can
//! inspect their setup scorecard offline and scan a crisp SVG QR code to share the exact same
//! zero-secret `#r=` recipe with friends or classmates.

use crate::context::ProvisionContext;

struct QrVersionSpecL {
    version: usize,
    total_data_codewords: usize,
    ec_codewords_per_block: usize,
    group1_blocks: usize,
    group1_data_codewords: usize,
    group2_blocks: usize,
    group2_data_codewords: usize,
    alignment_centers: &'static [usize],
}

const VERSION_SPECS_L: &[QrVersionSpecL] = &[
    QrVersionSpecL {
        version: 1,
        total_data_codewords: 19,
        ec_codewords_per_block: 7,
        group1_blocks: 1,
        group1_data_codewords: 19,
        group2_blocks: 0,
        group2_data_codewords: 0,
        alignment_centers: &[],
    },
    QrVersionSpecL {
        version: 2,
        total_data_codewords: 34,
        ec_codewords_per_block: 10,
        group1_blocks: 1,
        group1_data_codewords: 34,
        group2_blocks: 0,
        group2_data_codewords: 0,
        alignment_centers: &[6, 18],
    },
    QrVersionSpecL {
        version: 3,
        total_data_codewords: 55,
        ec_codewords_per_block: 15,
        group1_blocks: 1,
        group1_data_codewords: 55,
        group2_blocks: 0,
        group2_data_codewords: 0,
        alignment_centers: &[6, 22],
    },
    QrVersionSpecL {
        version: 4,
        total_data_codewords: 80,
        ec_codewords_per_block: 20,
        group1_blocks: 1,
        group1_data_codewords: 80,
        group2_blocks: 0,
        group2_data_codewords: 0,
        alignment_centers: &[6, 26],
    },
    QrVersionSpecL {
        version: 5,
        total_data_codewords: 108,
        ec_codewords_per_block: 26,
        group1_blocks: 1,
        group1_data_codewords: 108,
        group2_blocks: 0,
        group2_data_codewords: 0,
        alignment_centers: &[6, 30],
    },
    QrVersionSpecL {
        version: 6,
        total_data_codewords: 136,
        ec_codewords_per_block: 18,
        group1_blocks: 2,
        group1_data_codewords: 68,
        group2_blocks: 0,
        group2_data_codewords: 0,
        alignment_centers: &[6, 34],
    },
    QrVersionSpecL {
        version: 7,
        total_data_codewords: 156,
        ec_codewords_per_block: 20,
        group1_blocks: 2,
        group1_data_codewords: 78,
        group2_blocks: 0,
        group2_data_codewords: 0,
        alignment_centers: &[6, 22, 38],
    },
    QrVersionSpecL {
        version: 8,
        total_data_codewords: 194,
        ec_codewords_per_block: 24,
        group1_blocks: 2,
        group1_data_codewords: 97,
        group2_blocks: 0,
        group2_data_codewords: 0,
        alignment_centers: &[6, 24, 42],
    },
    QrVersionSpecL {
        version: 9,
        total_data_codewords: 232,
        ec_codewords_per_block: 30,
        group1_blocks: 2,
        group1_data_codewords: 116,
        group2_blocks: 0,
        group2_data_codewords: 0,
        alignment_centers: &[6, 26, 46],
    },
    QrVersionSpecL {
        version: 10,
        total_data_codewords: 274,
        ec_codewords_per_block: 18,
        group1_blocks: 2,
        group1_data_codewords: 68,
        group2_blocks: 2,
        group2_data_codewords: 69,
        alignment_centers: &[6, 28, 50],
    },
    QrVersionSpecL {
        version: 11,
        total_data_codewords: 324,
        ec_codewords_per_block: 20,
        group1_blocks: 4,
        group1_data_codewords: 81,
        group2_blocks: 0,
        group2_data_codewords: 0,
        alignment_centers: &[6, 30, 54],
    },
    QrVersionSpecL {
        version: 12,
        total_data_codewords: 370,
        ec_codewords_per_block: 24,
        group1_blocks: 2,
        group1_data_codewords: 92,
        group2_blocks: 2,
        group2_data_codewords: 93,
        alignment_centers: &[6, 32, 58],
    },
    QrVersionSpecL {
        version: 13,
        total_data_codewords: 428,
        ec_codewords_per_block: 26,
        group1_blocks: 4,
        group1_data_codewords: 107,
        group2_blocks: 0,
        group2_data_codewords: 0,
        alignment_centers: &[6, 34, 62],
    },
    QrVersionSpecL {
        version: 14,
        total_data_codewords: 461,
        ec_codewords_per_block: 30,
        group1_blocks: 3,
        group1_data_codewords: 115,
        group2_blocks: 1,
        group2_data_codewords: 116,
        alignment_centers: &[6, 26, 46, 66],
    },
    QrVersionSpecL {
        version: 16,
        total_data_codewords: 589,
        ec_codewords_per_block: 24,
        group1_blocks: 5,
        group1_data_codewords: 98,
        group2_blocks: 1,
        group2_data_codewords: 99,
        alignment_centers: &[6, 26, 50, 74],
    },
    QrVersionSpecL {
        version: 20,
        total_data_codewords: 861,
        ec_codewords_per_block: 28,
        group1_blocks: 3,
        group1_data_codewords: 107,
        group2_blocks: 5,
        group2_data_codewords: 108,
        alignment_centers: &[6, 34, 62, 90],
    },
];

fn gf_tables() -> ([u8; 512], [u8; 256]) {
    let mut exp = [0u8; 512];
    let mut log = [0u8; 256];
    let mut x: u16 = 1;
    for (i, slot) in exp.iter_mut().enumerate().take(255) {
        *slot = x as u8;
        log[x as usize] = i as u8;
        x <<= 1;
        if x & 0x100 != 0 {
            x ^= 0x11d;
        }
    }
    for i in 255..512 {
        exp[i] = exp[i - 255];
    }
    (exp, log)
}

fn gf_mul(a: u8, b: u8, exp: &[u8; 512], log: &[u8; 256]) -> u8 {
    if a == 0 || b == 0 {
        0
    } else {
        exp[usize::from(log[usize::from(a)]) + usize::from(log[usize::from(b)])]
    }
}

fn rs_remainder(data: &[u8], ec_len: usize, exp: &[u8; 512], log: &[u8; 256]) -> Vec<u8> {
    let mut poly = vec![1u8];
    for &root in exp.iter().take(ec_len) {
        let mut next = vec![0u8; poly.len() + 1];
        for (j, &p) in poly.iter().enumerate() {
            next[j] ^= p;
            next[j + 1] ^= gf_mul(p, root, exp, log);
        }
        poly = next;
    }
    let mut rem = vec![0u8; ec_len];
    for &b in data {
        let factor = b ^ rem[0];
        rem.copy_within(1.., 0);
        rem[ec_len - 1] = 0;
        if factor != 0 {
            for j in 0..ec_len {
                rem[j] ^= gf_mul(poly[j + 1], factor, exp, log);
            }
        }
    }
    rem
}

fn compute_format_bits_l(mask: usize) -> u32 {
    let data = ((0b01 << 3) | (mask & 0b111)) as u32;
    let mut rem = data << 10;
    for i in (10..=14).rev() {
        if (rem >> i) & 1 != 0 {
            rem ^= 0x537 << (i - 10);
        }
    }
    ((data << 10) | rem) ^ 0x5412
}

fn compute_version_bits(version: usize) -> u32 {
    let v = version as u32;
    let mut rem = v << 12;
    for i in (12..=17).rev() {
        if (rem >> i) & 1 != 0 {
            rem ^= 0x1f25 << (i - 12);
        }
    }
    (v << 12) | rem
}

fn push_bits(buf: &mut Vec<u8>, val: usize, len: usize) {
    for i in (0..len).rev() {
        buf.push(((val >> i) & 1) as u8);
    }
}

/// Render a standalone inline `<svg>` QR code for `text` (up to 858 UTF-8 bytes).
pub fn render_qr_svg(text: &str) -> String {
    let raw = text.as_bytes();
    let Some(spec) = VERSION_SPECS_L.iter().find(|s| {
        let count_bits = if s.version <= 9 { 8 } else { 16 };
        let max_bytes = (s.total_data_codewords * 8).saturating_sub(4 + count_bits) / 8;
        raw.len() <= max_bytes
    }) else {
        return render_qr_svg("https://beingnoability.github.io/GoForLinux/");
    };

    let (exp, log) = gf_tables();
    let count_bits = if spec.version <= 9 { 8 } else { 16 };
    let mut bits = Vec::with_capacity(spec.total_data_codewords * 8);
    push_bits(&mut bits, 0b0100, 4);
    push_bits(&mut bits, raw.len(), count_bits);
    for &b in raw {
        push_bits(&mut bits, usize::from(b), 8);
    }
    let cap_bits = spec.total_data_codewords * 8;
    let term = 4.min(cap_bits.saturating_sub(bits.len()));
    push_bits(&mut bits, 0, term);
    while bits.len() % 8 != 0 {
        bits.push(0);
    }

    let mut data_cw = vec![0u8; spec.total_data_codewords];
    for (i, chunk) in bits.as_chunks::<8>().0.iter().enumerate() {
        let mut byte = 0u8;
        for &bit in chunk {
            byte = (byte << 1) | bit;
        }
        data_cw[i] = byte;
    }
    let pad = [0xec_u8, 0x11_u8];
    for (p, slot) in data_cw.iter_mut().skip(bits.len() / 8).enumerate() {
        *slot = pad[p & 1];
    }

    let mut data_blocks = Vec::new();
    let mut ec_blocks = Vec::new();
    let mut off = 0usize;
    for _ in 0..spec.group1_blocks {
        let blk = data_cw[off..off + spec.group1_data_codewords].to_vec();
        off += spec.group1_data_codewords;
        ec_blocks.push(rs_remainder(&blk, spec.ec_codewords_per_block, &exp, &log));
        data_blocks.push(blk);
    }
    for _ in 0..spec.group2_blocks {
        let blk = data_cw[off..off + spec.group2_data_codewords].to_vec();
        off += spec.group2_data_codewords;
        ec_blocks.push(rs_remainder(&blk, spec.ec_codewords_per_block, &exp, &log));
        data_blocks.push(blk);
    }

    let max_data_len = spec.group1_data_codewords.max(spec.group2_data_codewords);
    let mut stream = Vec::with_capacity(
        spec.total_data_codewords + data_blocks.len() * spec.ec_codewords_per_block,
    );
    for col in 0..max_data_len {
        for blk in &data_blocks {
            if let Some(&b) = blk.get(col) {
                stream.push(b);
            }
        }
    }
    for col in 0..spec.ec_codewords_per_block {
        for blk in &ec_blocks {
            stream.push(blk[col]);
        }
    }

    let n = spec.version * 4 + 17;
    let mut modules = vec![vec![false; n]; n];
    let mut is_func = vec![vec![false; n]; n];

    let mut place_finder = |top: isize, left: isize| {
        for dr in -1..=7_isize {
            for dc in -1..=7_isize {
                let r = top + dr;
                let c = left + dc;
                if r < 0 || c < 0 || r >= n as isize || c >= n as isize {
                    continue;
                }
                let (ru, cu) = (r as usize, c as usize);
                is_func[ru][cu] = true;
                let in_outer = (0..=6).contains(&dr)
                    && (0..=6).contains(&dc)
                    && (dr == 0 || dr == 6 || dc == 0 || dc == 6);
                let in_inner = (2..=4).contains(&dr) && (2..=4).contains(&dc);
                modules[ru][cu] = in_outer || in_inner;
            }
        }
    };
    place_finder(0, 0);
    place_finder(0, n as isize - 7);
    place_finder(n as isize - 7, 0);

    for i in 8..(n - 8) {
        is_func[6][i] = true;
        modules[6][i] = i % 2 == 0;
        is_func[i][6] = true;
        modules[i][6] = i % 2 == 0;
    }

    let centers = spec.alignment_centers;
    for (ri, &cr) in centers.iter().enumerate() {
        for (ci, &cc) in centers.iter().enumerate() {
            let overlaps = (ri == 0 && ci == 0)
                || (ri == 0 && ci == centers.len() - 1)
                || (ri == centers.len() - 1 && ci == 0);
            if overlaps {
                continue;
            }
            for dr in -2..=2_isize {
                for dc in -2..=2_isize {
                    let ru = (cr as isize + dr) as usize;
                    let cu = (cc as isize + dc) as usize;
                    is_func[ru][cu] = true;
                    modules[ru][cu] = dr.abs().max(dc.abs()) != 1;
                }
            }
        }
    }

    for i in 0..9 {
        if i != 6 {
            is_func[8][i] = true;
            is_func[i][8] = true;
        }
    }
    for i in 0..8 {
        is_func[8][n - 1 - i] = true;
        is_func[n - 1 - i][8] = true;
    }
    is_func[n - 8][8] = true;
    modules[n - 8][8] = true;

    if spec.version >= 7 {
        let vbits = compute_version_bits(spec.version);
        for i in 0..18 {
            let bit = ((vbits >> i) & 1) == 1;
            let a = n - 11 + (i % 3);
            let b = i / 3;
            is_func[b][a] = true;
            modules[b][a] = bit;
            is_func[a][b] = true;
            modules[a][b] = bit;
        }
    }

    let mut bit_idx = 0usize;
    let total_stream_bits = stream.len() * 8;
    let mut col = n as isize - 1;
    let mut upward = true;
    while col >= 1 {
        if col == 6 {
            col -= 1;
        }
        for step in 0..n {
            let r = if upward { n - 1 - step } else { step };
            for dc in 0..2 {
                let c = (col - dc) as usize;
                if is_func[r][c] {
                    continue;
                }
                let mut dark = if bit_idx < total_stream_bits {
                    ((stream[bit_idx / 8] >> (7 - (bit_idx % 8))) & 1) == 1
                } else {
                    false
                };
                bit_idx += 1;
                if (r + c).is_multiple_of(2) {
                    dark = !dark; // Mask 0
                }
                modules[r][c] = dark;
            }
        }
        upward = !upward;
        col -= 2;
    }

    let fmt = compute_format_bits_l(0);
    let mut write_fmt = |r: usize, c: usize, idx: usize| {
        modules[r][c] = ((fmt >> idx) & 1) == 1;
    };
    for i in 0..=5 {
        write_fmt(8, i, 14 - i);
    }
    write_fmt(8, 7, 8);
    write_fmt(8, 8, 7);
    write_fmt(7, 8, 6);
    for i in 0..6 {
        write_fmt(5 - i, 8, 5 - i);
    }
    for i in 0..8 {
        write_fmt(n - 1 - i, 8, 14 - i);
    }
    for i in 0..7 {
        write_fmt(8, n - 7 + i, 6 - i);
    }

    let quiet = 2usize;
    let view = n + quiet * 2;
    let mut path = String::with_capacity(n * n * 8);
    for (r, row) in modules.iter().enumerate() {
        for (c, &dark) in row.iter().enumerate() {
            if dark {
                path.push_str(&format!("M{} {}h1v1h-1z", c + quiet, r + quiet));
            }
        }
    }
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {view} {view}" width="184" height="184" shape-rendering="crispEdges" role="img" aria-label="GoForLinux Recipe QR"><rect width="{view}" height="{view}" fill="#ffffff" rx="2"/><path d="{path}" fill="#0f172a"/></svg>"##
    )
}

fn html_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Render `/usr/share/goforlinux/setup-receipt.html` (100% offline, zero secrets).
pub fn render_setup_receipt_html(ctx: &ProvisionContext) -> String {
    let share_url = ctx.recipe_share_url();
    let qr_svg = render_qr_svg(&share_url);
    let i = &ctx.intent;
    let x = &i.experience;

    let mut badges = Vec::new();
    if x.auto_gpu_driver {
        badges.push("Auto GPU Driver / 显卡驱动");
    }
    if x.multimedia_codecs {
        badges.push("Multimedia Codecs / 影音解码");
    }
    if ctx.gaming() {
        badges.push("Gaming & Proton Stack / 游戏运行栈");
    }
    if x.windows_like_desktop {
        badges.push("Windows-Like Taskbar / 类 Win 任务栏");
    }
    if x.dev_toolchain {
        badges.push("Dev Toolchain / 开发编译链");
    }
    if !x.container_runtime.is_none() {
        badges.push(match x.container_runtime {
            gfl_schema::ContainerRuntime::PodmanRootless => "Rootless Podman / 免 Root 容器",
            gfl_schema::ContainerRuntime::Docker => "Docker Engine / Docker 容器",
            gfl_schema::ContainerRuntime::None => "",
        });
    }

    let badge_pills = badges
        .into_iter()
        .filter(|b| !b.is_empty())
        .map(|b| format!(r#"<span class="pill">{}</span>"#, html_escape(b)))
        .collect::<Vec<_>>()
        .join("");

    let mut apps: Vec<String> = ctx.software.native.iter().map(|a| a.name.clone()).collect();
    apps.extend(ctx.software.flatpak_ids.iter().cloned());
    let app_list = if apps.is_empty() {
        "<span class=\"muted\">Clean base system (no extra third-party desktop apps) / 纯净基线（未额外勾选第三方桌面软件）</span>"
            .to_string()
    } else {
        apps.iter()
            .map(|a| format!(r#"<span class="app">{}</span>"#, html_escape(a)))
            .collect::<Vec<_>>()
            .join("")
    };

    format!(
        r##"<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>GoForLinux Setup Receipt — {distro}</title>
  <style>
    :root {{ color-scheme: dark; }}
    body {{ margin: 0; font-family: system-ui, -apple-system, "Segoe UI", sans-serif; background: #090d16; color: #e2e8f0; padding: 24px 16px; }}
    .card {{ max-width: 760px; margin: 0 auto; background: #111827; border: 1px solid #1e293b; border-radius: 18px; padding: 24px; box-shadow: 0 20px 45px rgba(0,0,0,.45); }}
    .eyebrow {{ display: inline-block; font-size: 12px; font-weight: 700; letter-spacing: .06em; text-transform: uppercase; color: #34d399; background: rgba(16,185,129,.12); border: 1px solid rgba(16,185,129,.3); border-radius: 999px; padding: 4px 10px; }}
    h1 {{ margin: 12px 0 6px; font-size: 24px; color: #f8fafc; }}
    .sub {{ margin: 0 0 20px; font-size: 14px; color: #94a3b8; line-height: 1.5; }}
    .grid {{ display: grid; grid-template-columns: 1fr auto; gap: 20px; align-items: start; }}
    @media (max-width: 640px) {{ .grid {{ grid-template-columns: 1fr; }} }}
    .kv {{ display: grid; grid-template-columns: repeat(2, minmax(0,1fr)); gap: 10px; margin-bottom: 16px; }}
    .box {{ background: #0b1120; border: 1px solid #1e293b; border-radius: 12px; padding: 10px 12px; }}
    .k {{ font-size: 11px; color: #64748b; text-transform: uppercase; letter-spacing: .04em; }}
    .v {{ font-size: 14px; font-weight: 600; color: #f1f5f9; margin-top: 2px; word-break: break-all; }}
    .pills, .apps {{ display: flex; flex-wrap: wrap; gap: 6px; margin-top: 8px; }}
    .pill {{ font-size: 12px; background: rgba(56,189,248,.12); color: #7dd3fc; border: 1px solid rgba(56,189,248,.28); border-radius: 8px; padding: 4px 8px; }}
    .app {{ font-size: 12px; background: #0f172a; color: #cbd5e1; border: 1px solid #334155; border-radius: 8px; padding: 3px 8px; font-family: ui-monospace, monospace; }}
    .qr-panel {{ background: #0b1120; border: 1px solid #1e293b; border-radius: 14px; padding: 14px; text-align: center; max-width: 220px; }}
    .qr-cap {{ font-size: 12px; color: #94a3b8; margin-top: 8px; line-height: 1.4; }}
    .cmd {{ margin-top: 18px; background: #020617; border: 1px solid #1e293b; border-radius: 12px; padding: 12px 14px; font-family: ui-monospace, monospace; font-size: 12px; color: #a7f3d0; overflow-x: auto; }}
    .url {{ margin-top: 10px; word-break: break-all; font-family: ui-monospace, monospace; font-size: 11px; color: #93c5fd; }}
    .muted {{ font-size: 13px; color: #64748b; }}
    a {{ color: #38bdf8; text-decoration: none; }}
    a:hover {{ text-decoration: underline; }}
  </style>
</head>
<body>
  <main class="card">
    <span class="eyebrow">GoForLinux Setup Receipt · 装机成绩单</span>
    <h1>{distro}</h1>
    <p class="sub">
      Preconfigured by GoForLinux. Scan the QR code or share the zero-secret <code>#r=</code> recipe link below so friends or classmates can clone this exact software &amp; driver setup (zero passwords, Wi-Fi keys, or SSH keys are ever included).<br>
      由 GoForLinux 预配置生成。扫码或复制下方零机密 <code>#r=</code> 配方链接，即可让同学或朋友一键复刻同款系统与软件清单（绝不包含任何密码、Wi-Fi 密钥或 SSH 公钥）。
    </p>
    <div class="grid">
      <div>
        <div class="kv">
          <div class="box"><div class="k">Host &amp; Account / 主机与账号</div><div class="v">{user}@{host}</div></div>
          <div class="box"><div class="k">Region &amp; Locale / 区域与语言</div><div class="v">{region} · {locale}</div></div>
          <div class="box"><div class="k">Input Method / 输入法</div><div class="v">{ime}</div></div>
          <div class="box"><div class="k">Container Engine / 容器运行时</div><div class="v">{container}</div></div>
        </div>
        <div class="box">
          <div class="k">Enabled Capabilities / 已启用系统能力</div>
          <div class="pills">{badge_pills}</div>
        </div>
        <div class="box" style="margin-top:10px">
          <div class="k">Provisioned Apps / 预置应用清单</div>
          <div class="apps">{app_list}</div>
        </div>
      </div>
      <aside class="qr-panel">
        {qr_svg}
        <div class="qr-cap">Scan to open this recipe in the Online Recipe Workshop<br>扫码打开同款在线装机配方</div>
      </aside>
    </div>
    <div class="cmd">
      # Run live health &amp; driver check anytime / 随时在终端运行装机体检：<br>
      gfl-doctor
    </div>
    <div class="url">
      Shareable Recipe Link / 同款配方分享链接：<br>
      <a href="{share_url}">{share_url}</a>
    </div>
  </main>
</body>
</html>
"##,
        distro = html_escape(&ctx.distro.name),
        user = html_escape(&i.identity.username),
        host = html_escape(&i.identity.hostname),
        region = html_escape(i.localization.region_profile.as_str()),
        locale = html_escape(&i.localization.locale),
        ime = html_escape(x.ime_preset.as_str()),
        container = html_escape(x.container_runtime.as_str()),
        badge_pills = badge_pills,
        app_list = app_list,
        qr_svg = qr_svg,
        share_url = html_escape(&share_url),
    )
}

/// Render `/usr/share/applications/goforlinux-receipt.desktop`.
pub fn render_setup_receipt_desktop() -> &'static str {
    "[Desktop Entry]\n\
     Type=Application\n\
     Name=GoForLinux Setup Receipt & Recipe QR\n\
     Name[zh_CN]=GoForLinux 装机成绩单与同款配方码\n\
     Comment=View your provisioned drivers/apps and share a zero-secret #r= clone QR code\n\
     Comment[zh_CN]=离线查看本机预配置清单，并扫码分享零密码泄露的同款 #r= 装机配方\n\
     Exec=xdg-open /usr/share/goforlinux/setup-receipt.html\n\
     Icon=emblem-default\n\
     Terminal=false\n\
     Categories=System;Utility;\n"
}

/// Render `goforlinux-receipt.desktop` pointing `Exec=xdg-open` at `receipt_html_path`
/// (e.g. `/usr/local/share/goforlinux/setup-receipt.html` on immutable OSTree/`bootc` systems).
pub fn render_setup_receipt_desktop_for_path(receipt_html_path: &str) -> String {
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=GoForLinux Setup Receipt & Recipe QR\n\
         Name[zh_CN]=GoForLinux 装机成绩单与同款配方码\n\
         Comment=View your provisioned drivers/apps and share a zero-secret #r= clone QR code\n\
         Comment[zh_CN]=离线查看本机预配置清单，并扫码分享零密码泄露的同款 #r= 装机配方\n\
         Exec=xdg-open {receipt_html_path}\n\
         Icon=emblem-default\n\
         Terminal=false\n\
         Categories=System;Utility;\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_entry_for_path_has_no_leading_whitespace_on_any_line() {
        let local_desktop =
            render_setup_receipt_desktop_for_path("/usr/local/share/goforlinux/setup-receipt.html");
        for line in local_desktop.lines() {
            assert!(
                !line.starts_with(char::is_whitespace),
                "desktop entry line must not have leading spaces: {line:?}"
            );
        }
        assert!(
            local_desktop
                .contains("\nExec=xdg-open /usr/local/share/goforlinux/setup-receipt.html\n")
        );
        assert_eq!(
            render_setup_receipt_desktop_for_path("/usr/share/goforlinux/setup-receipt.html"),
            render_setup_receipt_desktop()
        );
    }
}
