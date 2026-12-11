//! GRUB menu rendering.
//!
//! The menu is rendered against the ISO's *original* `grub.cfg` at write time, so kernel
//! and initrd paths and the distro's base arguments always match the actual ISO. The
//! original menu is preserved under an "Advanced options" submenu.

use std::sync::LazyLock;

use gfl_schema::{BootEntryKind, BootMenu, VOLUME_LABEL};
use regex::Regex;

static LABEL_ARG_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b(CDLABEL|LABEL)=[^\s:]+").expect("valid regex"));

/// Kernel arguments from the ISO's own menu that must not leak into our entries.
fn is_dropped_arg(a: &str) -> bool {
    matches!(
        a,
        "rd.live.check"
            | "nomodeset"
            | "autoinstall"
            | "liveinst"
            | "maybe-ubiquity"
            | "only-ubiquity"
    ) || a.starts_with("inst.")
        || a.starts_with("ds=")
        || a.starts_with("\"ds=")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedBoot {
    pub linux_cmd: String,
    pub kernel: String,
    pub pre_args: Vec<String>,
    pub post_args: Vec<String>,
    pub initrd_cmd: String,
    pub initrds: Vec<String>,
    pub has_loadfont: bool,
}

fn unquote(t: &str) -> String {
    t.trim_matches(|c| c == '\'' || c == '"').to_string()
}

/// Extract the first usable `linux`/`initrd` pair from an original GRUB config.
/// Entries containing `rd.live.check` or `nomodeset` (media check / safe graphics) are skipped.
pub fn parse_original(cfg: &str, uses_triple_dash: bool) -> Option<ParsedBoot> {
    let has_loadfont = cfg.lines().any(|l| l.trim_start().starts_with("loadfont"));
    let lines: Vec<&str> = cfg.lines().map(str::trim).collect();
    for (idx, line) in lines.iter().enumerate() {
        let mut toks = line.split_whitespace();
        let Some(cmd) = toks.next() else { continue };
        if !(cmd == "linux" || cmd == "linuxefi" || cmd == "linux16") {
            continue;
        }
        if line.contains("rd.live.check") || line.contains("nomodeset") {
            continue;
        }
        let Some(kernel) = toks.next().map(str::to_string) else {
            continue;
        };
        let mut pre = Vec::new();
        let mut post = Vec::new();
        let mut after = false;
        for t in toks {
            if uses_triple_dash && t == "---" {
                after = true;
                continue;
            }
            let t = unquote(t);
            if is_dropped_arg(&t) {
                continue;
            }
            let t = LABEL_ARG_RE
                .replace_all(&t, format!("${{1}}={VOLUME_LABEL}"))
                .to_string();
            if after { post.push(t) } else { pre.push(t) }
        }
        // The matching initrd is the next initrd line after this linux line.
        let (initrd_cmd, initrds) = lines[idx + 1..]
            .iter()
            .find_map(|l| {
                let mut it = l.split_whitespace();
                let c = it.next()?;
                (c == "initrd" || c == "initrdefi" || c == "initrd16")
                    .then(|| (c.to_string(), it.map(str::to_string).collect::<Vec<_>>()))
            })
            .unwrap_or_default();
        if initrds.is_empty() {
            continue;
        }
        return Some(ParsedBoot {
            linux_cmd: cmd.to_string(),
            kernel,
            pre_args: pre,
            post_args: post,
            initrd_cmd,
            initrds,
            has_loadfont,
        });
    }
    None
}

/// Quote a kernel argument for GRUB's shell-like parser when needed.
pub fn grub_quote(arg: &str) -> String {
    if arg.chars().any(|c| " \t;\"'$\\{}|&<>#".contains(c)) {
        let escaped = arg
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('$', "\\$");
        format!("\"{escaped}\"")
    } else {
        arg.to_string()
    }
}

fn grub_title(t: &str) -> String {
    t.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('$', "\\$")
}

/// Render the final `grub.cfg`.
///
/// * `original` — the ISO's own config (preserved in a submenu, labels rewritten).
/// * `original_label` — the ISO's volume label, replaced by [`VOLUME_LABEL`] everywhere.
pub fn render_grub_cfg(
    menu: &BootMenu,
    original: Option<&str>,
    original_label: Option<&str>,
) -> String {
    let parsed = original.and_then(|o| parse_original(o, menu.uses_triple_dash));
    let (linux_cmd, kernel, pre, post, initrd_cmd, initrds, loadfont) = match &parsed {
        Some(p) => (
            p.linux_cmd.clone(),
            p.kernel.clone(),
            p.pre_args.clone(),
            p.post_args.clone(),
            p.initrd_cmd.clone(),
            p.initrds.clone(),
            p.has_loadfont,
        ),
        None => (
            "linux".to_string(),
            menu.default_kernel.clone(),
            menu.default_base_args.clone(),
            menu.default_post_args.clone(),
            "initrd".to_string(),
            vec![menu.default_initrd.clone()],
            false,
        ),
    };

    let mut s = String::new();
    s.push_str("# Generated by GoForLinux (https://github.com/goforlinux/goforlinux).\n");
    s.push_str("# The ISO's original boot menu is kept under \"Advanced options\".\n");
    s.push_str(&format!(
        "search --no-floppy --set=root --label {VOLUME_LABEL}\n"
    ));
    s.push_str("set default=0\n");
    s.push_str(&format!("set timeout={}\n", menu.timeout_secs));
    s.push_str("set timeout_style=menu\n");
    if loadfont {
        s.push_str("loadfont unicode\n");
    }
    s.push('\n');

    for (i, e) in menu.entries.iter().enumerate() {
        let id = match e.kind {
            BootEntryKind::SafeInstall => "gfl-safe-install",
            BootEntryKind::TryLive => "gfl-try-live",
            BootEntryKind::FullWipe => "gfl-full-wipe",
        };
        let mut args: Vec<String> = pre.iter().map(|a| grub_quote(a)).collect();
        args.extend(e.extra_args.iter().map(|a| grub_quote(a)));
        if menu.uses_triple_dash {
            args.push("---".into());
            args.extend(post.iter().map(|a| grub_quote(a)));
        }
        let mut linux_line = vec![linux_cmd.clone(), kernel.clone()];
        linux_line.extend(args);
        s.push_str(&format!(
            "menuentry \"{}\" --id {id}-{i} {{\n",
            grub_title(&e.title)
        ));
        s.push_str("    set gfxpayload=keep\n");
        s.push_str(&format!("    {}\n", linux_line.join(" ")));
        s.push_str(&format!("    {initrd_cmd} {}\n", initrds.join(" ")));
        s.push_str("}\n\n");
    }

    if let Some(orig) = original {
        let mut body = orig.to_string();
        if let Some(label) = original_label.filter(|l| !l.is_empty()) {
            body = body.replace(label, VOLUME_LABEL);
        }
        body = LABEL_ARG_RE
            .replace_all(&body, format!("${{1}}={VOLUME_LABEL}"))
            .to_string();
        s.push_str("submenu \"Advanced options (original boot menu)\" --id gfl-original {\n");
        for l in body.lines() {
            s.push_str("    ");
            s.push_str(l);
            s.push('\n');
        }
        s.push_str("}\n");
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use gfl_schema::BootEntry;

    const UBUNTU_CFG: &str = "set timeout=30\n\nloadfont unicode\n\nset menu_color_normal=white/black\n\
menuentry \"Try or Install Ubuntu\" {\n\tset gfxpayload=keep\n\tlinux\t/casper/vmlinuz  --- quiet splash\n\tinitrd\t/casper/initrd\n}\n\
menuentry \"Ubuntu (safe graphics)\" {\n\tset gfxpayload=keep\n\tlinux\t/casper/vmlinuz  nomodeset --- quiet splash\n\tinitrd\t/casper/initrd\n}\n";

    const FEDORA_CFG: &str = "set default=\"0\"\nfunction load_video {\n  insmod all_video\n}\n\
search --no-floppy --set=root -l 'Fedora-KDE-Live-45'\n\
menuentry 'Start Fedora-KDE-Live 45' --class fedora {\n\tlinux /images/pxeboot/vmlinuz root=live:CDLABEL=Fedora-KDE-Live-45 rd.live.image quiet rhgb\n\tinitrd /images/pxeboot/initrd.img\n}\n\
menuentry 'Test this media & start Fedora-KDE-Live 45' --class fedora {\n\tlinux /images/pxeboot/vmlinuz root=live:CDLABEL=Fedora-KDE-Live-45 rd.live.image rd.live.check quiet\n\tinitrd /images/pxeboot/initrd.img\n}\n";

    fn menu(triple: bool, entries: Vec<BootEntry>) -> BootMenu {
        BootMenu {
            grub_cfg_paths: vec!["boot/grub/grub.cfg".into()],
            timeout_secs: 5,
            default_kernel: "/k".into(),
            default_initrd: "/i".into(),
            default_base_args: vec![],
            default_post_args: vec!["quiet".into()],
            uses_triple_dash: triple,
            entries,
        }
    }

    #[test]
    fn parses_ubuntu_and_skips_safe_graphics() {
        let p = parse_original(UBUNTU_CFG, true).unwrap();
        assert_eq!(p.kernel, "/casper/vmlinuz");
        assert!(p.pre_args.is_empty());
        assert_eq!(p.post_args, ["quiet", "splash"]);
        assert_eq!(p.initrds, ["/casper/initrd"]);
        assert!(p.has_loadfont);
    }

    #[test]
    fn parses_fedora_rewrites_label_and_skips_media_check() {
        let p = parse_original(FEDORA_CFG, false).unwrap();
        assert_eq!(p.kernel, "/images/pxeboot/vmlinuz");
        assert_eq!(
            p.pre_args,
            [
                "root=live:CDLABEL=GOFORLINUX",
                "rd.live.image",
                "quiet",
                "rhgb"
            ]
        );
    }

    #[test]
    fn renders_ubuntu_entry_with_quoted_seed_arg() {
        let m = menu(
            true,
            vec![BootEntry {
                kind: BootEntryKind::SafeInstall,
                title: "GoForLinux: Safe".into(),
                extra_args: vec!["autoinstall".into(), "ds=nocloud;s=/cdrom/gfl/seed/".into()],
            }],
        );
        let cfg = render_grub_cfg(&m, Some(UBUNTU_CFG), None);
        assert!(
            cfg.contains("linux /casper/vmlinuz autoinstall \"ds=nocloud;s=/cdrom/gfl/seed/\" --- quiet splash"),
            "{cfg}"
        );
        assert!(cfg.contains("search --no-floppy --set=root --label GOFORLINUX"));
        assert!(cfg.contains("submenu \"Advanced options (original boot menu)\""));
        assert!(cfg.contains("loadfont unicode"));
        let opens = cfg.matches('{').count();
        let closes = cfg.matches('}').count();
        assert_eq!(opens, closes, "balanced braces:\n{cfg}");
    }

    #[test]
    fn renders_fedora_and_rewrites_original_label() {
        let m = menu(
            false,
            vec![BootEntry {
                kind: BootEntryKind::SafeInstall,
                title: "GoForLinux".into(),
                extra_args: vec!["inst.ks=hd:LABEL=GOFORLINUX:/gfl/ks-safe.cfg".into()],
            }],
        );
        let cfg = render_grub_cfg(&m, Some(FEDORA_CFG), Some("Fedora-KDE-Live-45"));
        assert!(cfg.contains(
            "linux /images/pxeboot/vmlinuz root=live:CDLABEL=GOFORLINUX rd.live.image quiet rhgb inst.ks=hd:LABEL=GOFORLINUX:/gfl/ks-safe.cfg"
        ), "{cfg}");
        assert!(
            !cfg.contains("Fedora-KDE-Live-45'"),
            "old label must be rewritten:\n{cfg}"
        );
        assert!(cfg.contains("-l 'GOFORLINUX'"));
    }

    #[test]
    fn falls_back_to_defaults_without_original() {
        let m = menu(
            true,
            vec![BootEntry {
                kind: BootEntryKind::TryLive,
                title: "Try".into(),
                extra_args: vec![],
            }],
        );
        let cfg = render_grub_cfg(&m, None, None);
        assert!(cfg.contains("linux /k --- quiet"), "{cfg}");
        assert!(cfg.contains("initrd /i"));
        assert!(!cfg.contains("submenu"));
    }

    #[test]
    fn quoting() {
        assert_eq!(grub_quote("quiet"), "quiet");
        assert_eq!(grub_quote("ds=nocloud;s=/x/"), "\"ds=nocloud;s=/x/\"");
        assert_eq!(grub_quote("a$b"), "\"a\\$b\"");
    }
}
