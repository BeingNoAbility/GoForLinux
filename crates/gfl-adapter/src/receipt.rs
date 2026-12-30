//! Offline zero-secret HTML Setup Receipt & ISO/IEC 18004 QR Code SVG generator.
//!
//! Powered by the `qrcode` crate with full ISO/IEC 18004 8-mask penalty evaluation and a
//! spec-compliant **4-module quiet zone** so smartphone cameras decode dense `#r=` URLs reliably.

use qrcode::{Color, EcLevel, QrCode};

use crate::context::ProvisionContext;

/// ISO/IEC 18004 standard quiet zone width in modules.
const QR_QUIET_MODULES: usize = 4;

/// Render a standalone inline `<svg>` QR code for `text` using `qrcode` (full 8-mask scoring +
/// 4-module quiet zone). Falls back to the workshop root URL only if `text` exceeds Version 40.
pub fn render_qr_svg(text: &str) -> String {
    let code = QrCode::with_error_correction_level(text.as_bytes(), EcLevel::L)
        .or_else(|_| {
            QrCode::with_error_correction_level(
                b"https://beingnoability.github.io/GoForLinux/",
                EcLevel::L,
            )
        })
        .expect("static fallback URL fits QR code");

    let n = code.width();
    let view = n + QR_QUIET_MODULES * 2;
    let mut path = String::with_capacity(n * n * 6);
    for r in 0..n {
        for c in 0..n {
            if code[(c, r)] == Color::Dark {
                path.push_str(&format!(
                    "M{} {}h1v1h-1z",
                    c + QR_QUIET_MODULES,
                    r + QR_QUIET_MODULES
                ));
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
    if i.output.mode == gfl_schema::OutputMode::LinuxToGo {
        badges.push("Portable Linux To Go (GPT-4) / 便携式随身 Linux SSD");
        if x.togo_nvidia_open {
            badges.push("Pre-signed NVIDIA Open (RTX 20+) / 官方预签名 NVIDIA 开源驱动");
        }
    } else if x.auto_gpu_driver {
        badges.push("Auto GPU Driver / 显卡驱动");
    }
    if x.multimedia_codecs {
        badges.push("Multimedia Codecs / 影音解码");
    }
    if ctx.gaming() {
        badges.push("Gaming & Proton Stack / 游戏运行栈");
    }
    match x.desktop_layout {
        gfl_schema::DesktopLayout::Windows => badges.push("Windows-Like Taskbar / 类 Win 任务栏"),
        gfl_schema::DesktopLayout::Macos => badges.push("macOS-Like Floating Dock / 类 Mac 悬浮坞"),
        gfl_schema::DesktopLayout::Ubuntu => badges.push("Ubuntu Dock / Ubuntu 经典侧边栏"),
    }
    if x.color_scheme.is_dark() {
        badges.push("Dark Theme / 深色主题");
    }
    if x.night_light {
        badges.push("Night Light / 护眼夜览");
    }
    match x.user_shell {
        gfl_schema::UserShell::Zsh => badges.push("Zsh Shell"),
        gfl_schema::UserShell::Fish => badges.push("Fish Shell (Ptyxis)"),
        gfl_schema::UserShell::Bash => {}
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

    let mut apps: Vec<String> = ctx.software.apt_packages.clone();
    apps.extend(
        ctx.software
            .online_apt_packages
            .iter()
            .map(|p| format!("{p} (Stage 2 online 32-bit APT)")),
    );
    apps.extend(ctx.software.vendor_apt_repos.iter().map(|r| r.name.clone()));
    apps.extend(ctx.software.flatpak_ids.iter().cloned());
    let app_list = if apps.is_empty() && ctx.software.online_guided.is_empty() {
        "<span class=\"muted\">Clean base system (no extra third-party desktop apps) / 纯净基线（未额外勾选第三方桌面软件）</span>"
            .to_string()
    } else if apps.is_empty() {
        "<span class=\"muted\">Offline-bundled apps: none (see guided online downloads above) / 无离线预装应用（见上方官方引导下载）</span>"
            .to_string()
    } else {
        apps.iter()
            .map(|a| format!(r#"<span class="app">{}</span>"#, html_escape(a)))
            .collect::<Vec<_>>()
            .join("")
    };

    let guided_section = if ctx.software.online_guided.is_empty() {
        String::new()
    } else {
        let links = ctx
            .software
            .online_guided
            .iter()
            .map(|g| {
                if g.official_url.starts_with("https://") && gfl_schema::is_safe_url(&g.official_url)
                {
                    format!(
                        r#"<a class="guided-btn" href="{}" target="_blank" rel="noopener noreferrer"><span>{}</span><span aria-hidden="true">↗</span></a>"#,
                        html_escape(&g.official_url),
                        html_escape(&g.name)
                    )
                } else {
                    format!(r#"<span class="guided-btn">{}</span>"#, html_escape(&g.name))
                }
            })
            .collect::<Vec<_>>()
            .join("");
        format!(
            r#"<section class="guided-hero" aria-label="Official Guided Downloads">
      <div class="guided-title">Official Guided Downloads · 联网后官方软件下载引导</div>
      <p class="guided-desc">
        These selected apps do not provide official GPG-signed Ubuntu APT repos or official Flathub builds. Click below to download each official Linux <code>.deb</code> installer, then double-click it or run <code>sudo apt install ./package.deb</code>.<br>
        以下已选软件暂无官方 GPG 签名软件源或官方 Flathub 包。请点击直达官网下载官方 Linux（<code>.deb</code>）安装包，双击或执行 <code>sudo apt install ./安装包.deb</code> 即可完成安装。
      </p>
      <div class="guided-actions">{links}</div>
    </section>"#
        )
    };

    format!(
        r##"<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; img-src 'self' data:; form-action 'none'; base-uri 'none';">
  <title>GoForLinux Setup Receipt — {distro}</title>
  <style>
    :root {{ color-scheme: dark; }}
    body {{ margin: 0; font-family: system-ui, -apple-system, "Segoe UI", sans-serif; background: #090d16; color: #e2e8f0; padding: 24px 16px; }}
    .card {{ max-width: 760px; margin: 0 auto; background: #111827; border: 1px solid #1e293b; border-radius: 18px; padding: 24px; box-shadow: 0 20px 45px rgba(0,0,0,.45); }}
    .eyebrow {{ display: inline-block; font-size: 12px; font-weight: 700; letter-spacing: .06em; text-transform: uppercase; color: #34d399; background: rgba(16,185,129,.12); border: 1px solid rgba(16,185,129,.3); border-radius: 999px; padding: 4px 10px; }}
    h1 {{ margin: 12px 0 6px; font-size: 24px; color: #f8fafc; }}
    .sub {{ margin: 0 0 18px; font-size: 14px; color: #94a3b8; line-height: 1.5; }}
    .guided-hero {{ margin: 0 0 20px; background: linear-gradient(135deg, rgba(14,165,233,.14), rgba(16,185,129,.10)); border: 1px solid rgba(56,189,248,.4); border-radius: 14px; padding: 16px; }}
    .guided-title {{ font-size: 14px; font-weight: 700; color: #7dd3fc; margin-bottom: 6px; }}
    .guided-desc {{ margin: 0 0 12px; font-size: 13px; color: #cbd5e1; line-height: 1.55; }}
    .guided-actions {{ display: flex; flex-wrap: wrap; gap: 10px; }}
    .guided-btn {{ display: inline-flex; align-items: center; gap: 8px; padding: 9px 14px; border-radius: 10px; background: #0284c7; color: #f8fafc; font-size: 13px; font-weight: 600; border: 1px solid rgba(125,211,252,.45); text-decoration: none; }}
    .guided-btn:hover {{ background: #0369a1; text-decoration: none; }}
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
      Configured with GoForLinux. Scan the QR code or share the <code>#r=</code> recipe link below to open or share this distro, driver, and software setup in the Online Recipe Workshop.<br>
      通过 GoForLinux 预配置生成。扫码或复制下方 <code>#r=</code> 配方链接，即可在在线配方工坊打开或分享同款系统与软件配置。
    </p>
    {guided_section}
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
        guided_section = guided_section,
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
     Comment=View your configured drivers/apps and share a #r= setup recipe QR code\n\
     Comment[zh_CN]=查看本机预配置软件清单并扫码分享同款 #r= 装机配方\n\
     Exec=xdg-open /usr/share/goforlinux/setup-receipt.html\n\
     Icon=emblem-default\n\
     Terminal=false\n\
     Categories=System;Utility;\n"
}

/// Render `goforlinux-receipt.desktop` pointing `Exec=xdg-open` at `receipt_html_path`.
pub fn render_setup_receipt_desktop_for_path(receipt_html_path: &str) -> String {
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=GoForLinux Setup Receipt & Recipe QR\n\
         Name[zh_CN]=GoForLinux 装机成绩单与同款配方码\n\
         Comment=View your configured drivers/apps and share a #r= setup recipe QR code\n\
         Comment[zh_CN]=查看本机预配置软件清单并扫码分享同款 #r= 装机配方\n\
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
    fn qr_svg_uses_4_module_quiet_zone_and_valid_finder_geometry() {
        let url = "https://beingnoability.github.io/GoForLinux/#r=eyJ2IjoxLCJkIjoidWJ1bnR1In0";
        let svg = render_qr_svg(url);
        let code = QrCode::with_error_correction_level(url.as_bytes(), EcLevel::L).unwrap();
        let expected_view = code.width() + 8; // 4-module quiet zone on each side
        assert!(
            svg.contains(&format!(r#"viewBox="0 0 {expected_view} {expected_view}""#)),
            "SVG must have 4-module ISO/IEC 18004 quiet zone"
        );
        // Top-left finder corner module (0, 0) must land at (4, 4), never inside the quiet zone.
        assert!(svg.contains("M4 4h1v1h-1z"));
        assert!(!svg.contains("M0 0h1v1h-1z"));
        assert!(!svg.contains("M3 3h1v1h-1z"));
    }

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

    #[test]
    fn setup_receipt_html_includes_static_csp_and_above_the_fold_guided_downloads() {
        let cat: gfl_schema::RemoteCatalog =
            serde_json::from_str(include_str!("../../../catalog/catalog.v1.json")).unwrap();
        let distro = cat.distro("ubuntu-26.04-lts-desktop").unwrap();
        let mut intent = gfl_schema::UserIntent {
            schema_version: gfl_schema::SCHEMA_VERSION,
            target: gfl_schema::TargetConfig {
                distro_id: distro.id.clone(),
                safety_mode: gfl_schema::SafetyMode::InteractiveStorage,
                include_live_entry: true,
                target_disk_serial: None,
            },
            identity: gfl_schema::IdentityConfig {
                display_name: "Alex".into(),
                username: "alex".into(),
                password_sha512: gfl_schema::hash_password_yescrypt("Pass1234!").unwrap(),
                hostname: "alex-pc".into(),
                auto_login: false,
                ssh_authorized_keys: vec![],
                enable_ssh_server: false,
                git_name: None,
                git_email: None,
            },
            localization: gfl_schema::LocalizationConfig {
                locale: "zh_CN.UTF-8".into(),
                timezone: "Asia/Shanghai".into(),
                keyboard_layout: "us".into(),
                keyboard_variant: None,
                region_profile: gfl_schema::RegionProfile::Cn,
            },
            network: Default::default(),
            mirrors: Default::default(),
            experience: Default::default(),
            software: gfl_schema::SoftwareSelection {
                preset_ids: vec![],
                curated_ids: vec!["qq".into(), "wechat".into(), "wps".into()],
                flatpak_ids: vec![],
            },
            output: Default::default(),
        };
        let ctx = ProvisionContext::build(&intent, distro, &cat).unwrap();
        let html = render_setup_receipt_html(&ctx);
        assert!(html.contains(r#"http-equiv="Content-Security-Policy""#));
        assert!(html.contains("default-src 'none'"));
        let guided_pos = html
            .find("guided-hero")
            .expect("guided hero card must be rendered");
        let grid_pos = html
            .find(r#"<div class="grid">"#)
            .expect("main receipt grid present");
        assert!(
            guided_pos < grid_pos,
            "guided downloads hero must appear above the fold before the main receipt grid"
        );
        assert!(html.contains("https://im.qq.com/linuxqq/"));
        assert!(html.contains("https://linux.weixin.qq.com/"));
        assert!(html.contains("https://linux.wps.cn/"));

        // When no online_guided apps are selected, hero card is omitted cleanly.
        intent.software.curated_ids.clear();
        let ctx2 = ProvisionContext::build(&intent, distro, &cat).unwrap();
        let html2 = render_setup_receipt_html(&ctx2);
        assert!(!html2.contains("class=\"guided-hero\""));
    }
}
