//! GRUB menu rendering.
//!
//! The menu is rendered against the ISO's *original* `grub.cfg` at write time, so kernel
//! and initrd paths and the distro's base arguments always match the actual ISO. The
//! original menu is preserved under an "Advanced options" submenu.

use std::sync::LazyLock;

use gfl_schema::{BootEntryKind, BootMenu, VOLUME_LABEL};
use regex::Regex;

static LABEL_ARG_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(\b(?:CDLABEL|LABEL))=(?:'[^']*'|"[^"]*"|[^\s:'";})]+)"#).expect("valid regex")
});

/// Token-level label rewriter used after `tokenize_grub_line` has stripped outer shell quotes,
/// so quoted labels containing spaces (e.g. `root="live:CDLABEL=Fedora KDE 45"`) are rewritten
/// completely instead of leaving trailing words behind.
static LABEL_TOKEN_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(\b(?:CDLABEL|LABEL))=[^:]+"#).expect("valid regex"));

/// Quoted-span label rewriter for raw submenu lines where outer quotes surround the entire arg
/// (e.g. `'root=live:CDLABEL=Fedora KDE 45'` or `"root=live:CDLABEL=Ubuntu 26.04 LTS"`).
static QUOTED_LABEL_SPAN_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(['"][^'"]*\b(?:CDLABEL|LABEL))=[^:'"]+(['":])"#).expect("valid regex")
});

static SEARCH_FS_UUID_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"\bsearch\b[^;\n{}#]*--fs-uuid\b[^;\n{}#]*"#).expect("valid regex")
});

static SEARCH_SET_VAR_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?:--set=|-s\s+|-\w*s\s+)([A-Za-z_][A-Za-z0-9_]*)"#).expect("valid regex")
});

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
    ) || (a.starts_with("inst.") && !a.starts_with("inst.stage2="))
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
    pub prefix_dir: Option<String>,
}

/// Tokenize a single GRUB command line while honouring `'...'`, `"..."` and `\` escapes,
/// and stripping unquoted comments (`#...`) and trailing block braces (`}`).
fn tokenize_grub_line(line: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let mut in_token = false;
    let mut quote: Option<char> = None;
    let mut chars = line.chars().peekable();

    while let Some(c) = chars.next() {
        match quote {
            Some('\'') => {
                if c == '\'' {
                    quote = None;
                } else {
                    cur.push(c);
                }
            }
            Some('"') => match c {
                '"' => quote = None,
                '\\' => {
                    if let Some(next) = chars.next() {
                        cur.push(next);
                    }
                }
                _ => cur.push(c),
            },
            Some(_) => unreachable!(),
            None => match c {
                '#' if !in_token => break,
                '\'' | '"' => {
                    in_token = true;
                    quote = Some(c);
                }
                '\\' => {
                    in_token = true;
                    if let Some(next) = chars.next() {
                        cur.push(next);
                    }
                }
                c if c.is_whitespace() => {
                    if in_token {
                        tokens.push(std::mem::take(&mut cur));
                        in_token = false;
                    }
                }
                '{' | '}' | ';' if !in_token => {
                    tokens.push(c.to_string());
                }
                '}' if in_token && chars.peek().is_none_or(|n| n.is_whitespace()) => {
                    tokens.push(std::mem::take(&mut cur));
                    in_token = false;
                    tokens.push("}".to_string());
                }
                _ => {
                    in_token = true;
                    cur.push(c);
                }
            },
        }
    }
    if in_token {
        tokens.push(cur);
    }
    tokens
}

fn normalize_grub_root_path(p: &str) -> String {
    if let Some(rest) = p.strip_prefix("($root)/") {
        format!("/{rest}")
    } else {
        p.to_string()
    }
}

pub fn extract_prefix_dir(cfg: &str) -> Option<String> {
    for line in cfg.lines() {
        let toks = tokenize_grub_line(line.trim());
        let candidate = match toks.as_slice() {
            [cmd, expr, ..] if cmd == "set" && expr.starts_with("prefix=") => {
                Some(&expr["prefix=".len()..])
            }
            [expr, ..] if expr.starts_with("prefix=") => Some(&expr["prefix=".len()..]),
            _ => None,
        };
        if let Some(p) = candidate
            && p.starts_with("($root)/")
            && p.chars()
                .all(|c| c.is_ascii_alphanumeric() || "($)/._-".contains(c))
        {
            return Some(p.to_string());
        }
    }
    None
}

/// Extract the first usable `linux`/`initrd` pair from an original GRUB config.
/// Entries containing `rd.live.check` or `nomodeset` (media check / safe graphics) are skipped.
pub fn parse_original(cfg: &str, uses_triple_dash: bool) -> Option<ParsedBoot> {
    let has_loadfont = cfg.lines().any(|l| l.trim_start().starts_with("loadfont"));
    let prefix_dir = extract_prefix_dir(cfg);
    let lines: Vec<&str> = cfg.lines().map(str::trim).collect();
    for (idx, line) in lines.iter().enumerate() {
        let toks = tokenize_grub_line(line);
        let Some(cmd) = toks.first().map(String::as_str) else {
            continue;
        };
        if !(cmd == "linux" || cmd == "linuxefi" || cmd == "linux16") {
            continue;
        }
        if toks
            .iter()
            .any(|t| t == "rd.live.check" || t == "nomodeset")
        {
            continue;
        }
        let Some(kernel) = toks.get(1).map(|s| normalize_grub_root_path(s)) else {
            continue;
        };
        let mut pre = Vec::new();
        let mut post = Vec::new();
        let mut after = false;
        for raw_tok in &toks[2..] {
            if raw_tok == "}" || raw_tok == ";" {
                break;
            }
            if uses_triple_dash && raw_tok == "---" {
                after = true;
                continue;
            }
            if is_dropped_arg(raw_tok) {
                continue;
            }
            let t = LABEL_TOKEN_RE
                .replace_all(raw_tok, format!("${{1}}={VOLUME_LABEL}"))
                .to_string();
            if after { post.push(t) } else { pre.push(t) }
        }
        // The matching initrd must live inside the *same* menuentry block.
        let mut initrd_pair: Option<(String, Vec<String>)> = None;
        for next_line in &lines[idx + 1..] {
            let itoks = tokenize_grub_line(next_line);
            let Some(first) = itoks.first().map(String::as_str) else {
                continue;
            };
            if matches!(first, "}" | "menuentry" | "submenu") {
                break;
            }
            if matches!(first, "initrd" | "initrdefi" | "initrd16") {
                let paths: Vec<String> = itoks[1..]
                    .iter()
                    .take_while(|t| t.as_str() != "}" && t.as_str() != ";")
                    .map(|s| normalize_grub_root_path(s))
                    .collect();
                initrd_pair = Some((first.to_string(), paths));
                break;
            }
        }
        let Some((initrd_cmd, initrds)) = initrd_pair else {
            continue;
        };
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
            prefix_dir: prefix_dir.clone(),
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

/// Rewrite volume-label and `--fs-uuid` search references inside the preserved original `grub.cfg`
/// without mutating kernel/initrd paths or GRUB keywords, and strip `function ... { ... }`
/// definitions nested inside `if` blocks (e.g. Fedora 45 Kiwi `/boot/grub2/grub.cfg`), which
/// GRUB 2.12's parser rejects with `grub_script_yyerror` when wrapped inside `submenu`.
fn rewrite_submenu_labels(orig: &str, original_label: Option<&str>) -> String {
    let mut lines = Vec::new();
    let trimmed_label = original_label.map(str::trim).filter(|l| !l.is_empty());
    let mut if_depth: usize = 0;
    let mut skip_fn_depth: usize = 0;
    let mut stripped_fns: Vec<String> = Vec::new();

    for raw_line in orig.lines() {
        let trimmed = raw_line.trim();
        if skip_fn_depth > 0 {
            let opens = trimmed.matches('{').count();
            let closes = trimmed.matches('}').count();
            skip_fn_depth = skip_fn_depth.saturating_add(opens).saturating_sub(closes);
            continue;
        }
        if trimmed.starts_with("if ") || trimmed.starts_with("if\t") {
            if_depth += 1;
        } else if trimmed == "fi" || trimmed.starts_with("fi ") || trimmed.starts_with("fi;") {
            if_depth = if_depth.saturating_sub(1);
        }
        if if_depth > 0 && trimmed.starts_with("function ") && trimmed.contains('{') {
            if let Some(fn_name) = trimmed.split_whitespace().nth(1) {
                stripped_fns.push(fn_name.trim_end_matches('{').to_string());
            }
            let opens = trimmed.matches('{').count();
            let closes = trimmed.matches('}').count();
            skip_fn_depth = opens.saturating_sub(closes);
            continue;
        }
        if stripped_fns.iter().any(|f| trimmed == f) {
            continue;
        }
        // Rewrite `search ... --fs-uuid <old-iso-uuid>` in-place while preserving surrounding
        // `if ...; then` clauses and any custom `--set=<var>` target variable name.
        if SEARCH_FS_UUID_RE.is_match(raw_line) {
            let rewritten = SEARCH_FS_UUID_RE
                .replace_all(raw_line, |caps: &regex::Captures<'_>| {
                    let matched = &caps[0];
                    let target_var = SEARCH_SET_VAR_RE
                        .captures(matched)
                        .and_then(|c| c.get(1))
                        .map(|m| m.as_str())
                        .unwrap_or("root");
                    format!("search --no-floppy --set={target_var} --label {VOLUME_LABEL}")
                })
                .to_string();
            lines.push(rewritten);
            continue;
        }

        let mut line = raw_line.to_string();
        if let Some(label) = trimmed_label {
            // Only replace explicit label forms (`'label'`, `"label"`, `--label label`, `-l label`,
            // `CDLABEL=label`, `LABEL=label`) — NEVER raw `replace(label, ...)` which could mutate
            // kernel/initrd paths or display strings containing the distro name.
            for (pat, rep) in [
                (
                    format!("--label '{label}'"),
                    format!("--label '{VOLUME_LABEL}'"),
                ),
                (
                    format!("--label \"{label}\""),
                    format!("--label \"{VOLUME_LABEL}\""),
                ),
                (
                    format!("--label {label}"),
                    format!("--label {VOLUME_LABEL}"),
                ),
                (format!("-l '{label}'"), format!("-l '{VOLUME_LABEL}'")),
                (format!("-l \"{label}\""), format!("-l \"{VOLUME_LABEL}\"")),
                (format!("-l {label}"), format!("-l {VOLUME_LABEL}")),
                (
                    format!("CDLABEL='{label}'"),
                    format!("CDLABEL={VOLUME_LABEL}"),
                ),
                (
                    format!("CDLABEL=\"{label}\""),
                    format!("CDLABEL={VOLUME_LABEL}"),
                ),
                (
                    format!("CDLABEL={label}"),
                    format!("CDLABEL={VOLUME_LABEL}"),
                ),
                (format!("LABEL='{label}'"), format!("LABEL={VOLUME_LABEL}")),
                (
                    format!("LABEL=\"{label}\""),
                    format!("LABEL={VOLUME_LABEL}"),
                ),
                (format!("LABEL={label}"), format!("LABEL={VOLUME_LABEL}")),
            ] {
                line = line.replace(&pat, &rep);
            }
        }
        line = QUOTED_LABEL_SPAN_RE
            .replace_all(&line, format!("${{1}}={VOLUME_LABEL}${{2}}"))
            .to_string();
        line = LABEL_ARG_RE
            .replace_all(&line, format!("${{1}}={VOLUME_LABEL}"))
            .to_string();
        lines.push(line);
    }
    let mut out = lines.join("\n");
    if orig.ends_with('\n') {
        out.push('\n');
    }
    out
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
    let prefix_dir = parsed
        .as_ref()
        .and_then(|p| p.prefix_dir.clone())
        .or_else(|| original.and_then(extract_prefix_dir));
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
    s.push_str("# Generated by GoForLinux (https://github.com/BeingNoAbility/GoForLinux).\n");
    s.push_str("# The ISO's original boot menu is kept under \"Advanced options\".\n");
    s.push_str(&format!(
        "search --no-floppy --set=root --label {VOLUME_LABEL}\n"
    ));
    if let Some(p) = prefix_dir {
        s.push_str(&format!("set prefix={p}\n"));
    }
    s.push_str("insmod all_video\n");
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
        let entry_kernel = e.kernel_override.as_deref().unwrap_or(&kernel);
        let entry_pre = e.base_args_override.as_deref().unwrap_or(&pre);
        let mut args: Vec<String> = entry_pre.iter().map(|a| grub_quote(a)).collect();
        args.extend(e.extra_args.iter().map(|a| grub_quote(a)));
        if menu.uses_triple_dash {
            args.push("---".into());
            args.extend(post.iter().map(|a| grub_quote(a)));
        }
        let mut linux_line = vec![linux_cmd.clone(), grub_quote(entry_kernel)];
        linux_line.extend(args);
        let mut quoted_initrds: Vec<String> = match &e.initrd_override {
            Some(ov) => vec![grub_quote(ov)],
            None => initrds.iter().map(|p| grub_quote(p)).collect(),
        };
        quoted_initrds.extend(e.extra_initrds.iter().map(|p| grub_quote(p)));
        s.push_str(&format!(
            "menuentry \"{}\" --id {id}-{i} {{\n",
            grub_title(&e.title)
        ));
        s.push_str("    set gfxpayload=keep\n");
        s.push_str(&format!("    {}\n", linux_line.join(" ")));
        s.push_str(&format!("    {initrd_cmd} {}\n", quoted_initrds.join(" ")));
        s.push_str("}\n\n");
    }

    if let Some(orig) = original {
        let body = rewrite_submenu_labels(orig, original_label);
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
menuentry 'Start Fedora-KDE-Live 45' --class fedora {\n\tlinux /images/pxeboot/vmlinuz 'root=live:CDLABEL=Fedora-KDE-Live-45' rd.live.image quiet rhgb\n\tinitrd /images/pxeboot/initrd.img\n}\n\
menuentry 'Test this media & start Fedora-KDE-Live 45' --class fedora {\n\tlinux /images/pxeboot/vmlinuz root=live:CDLABEL=Fedora-KDE-Live-45 rd.live.image rd.live.check quiet\n\tinitrd /images/pxeboot/initrd.img\n}\n";

    const MULTI_KERNEL_LIVE_CFG: &str = "loadfont $prefix/fonts/unicode.pf2\n\
menuentry \"Custom Linux Live (kernel 6.12.27-amd64)\" {\n\
\tlinux /live/vmlinuz-6.12.27-amd64 boot=live components quiet splash\n\
\tinitrd /live/initrd.img-6.12.27-amd64\n\
}\n\
menuentry \"Dedicated Installer Kernel\" {\n\
\tlinux /installer/vmlinuz append video=vesa:ywrap,mtrr vga=788 quiet\n\
\tinitrd /installer/initrd.gz\n\
}\n";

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
    fn quote_aware_tokenizer_and_block_scoped_initrd() {
        let cfg = "\
set prefix=($root)/boot/grub2
menuentry 'Broken Without Initrd' {
    linux /broken/vmlinuz quiet
}
menuentry 'Real Entry' {
    linux ($root)/boot/x86_64/loader/linux key=\"val with spaces\" 'arg;two'
    initrd ($root)/boot/x86_64/loader/initrd
}
";
        let p = parse_original(cfg, false).unwrap();
        assert_eq!(p.kernel, "/boot/x86_64/loader/linux");
        assert_eq!(p.pre_args, ["key=val with spaces", "arg;two"]);
        assert_eq!(p.initrds, ["/boot/x86_64/loader/initrd"]);
        assert_eq!(p.prefix_dir.as_deref(), Some("($root)/boot/grub2"));

        let m = menu(false, vec![]);
        let rendered = render_grub_cfg(&m, Some(cfg), None);
        let search_pos = rendered.find("search --no-floppy").unwrap();
        let prefix_pos = rendered.find("set prefix=($root)/boot/grub2").unwrap();
        let insmod_pos = rendered.find("insmod all_video").unwrap();
        assert!(search_pos < prefix_pos && prefix_pos < insmod_pos);
    }

    #[test]
    fn renders_ubuntu_entry_with_quoted_seed_arg() {
        let m = menu(
            true,
            vec![BootEntry {
                kind: BootEntryKind::SafeInstall,
                title: "GoForLinux: Safe".into(),
                extra_args: vec!["autoinstall".into(), "ds=nocloud;s=/cdrom/gfl/seed/".into()],
                kernel_override: None,
                initrd_override: None,
                extra_initrds: vec![],
                base_args_override: None,
            }],
        );
        let cfg = render_grub_cfg(&m, Some(UBUNTU_CFG), None);
        assert!(
            cfg.contains("linux /casper/vmlinuz autoinstall \"ds=nocloud;s=/cdrom/gfl/seed/\" --- quiet splash"),
            "{cfg}"
        );
        assert!(cfg.contains("insmod all_video"));
        assert!(cfg.contains("search --no-floppy --set=root --label GOFORLINUX"));
        assert!(cfg.contains("submenu \"Advanced options (original boot menu)\""));
        assert!(cfg.contains("loadfont unicode"));
        let opens = cfg.matches('{').count();
        let closes = cfg.matches('}').count();
        assert_eq!(opens, closes, "balanced braces:\n{cfg}");
    }

    #[test]
    fn renders_fedora_and_preserves_quotes_around_rewritten_labels() {
        let m = menu(
            false,
            vec![
                BootEntry::with_extra_initrds(
                    BootEntryKind::SafeInstall,
                    "GoForLinux",
                    vec![],
                    vec!["/gfl/live-overlay-safe.img".into()],
                ),
                BootEntry::standard(BootEntryKind::TryLive, "Try Live", vec![]),
            ],
        );
        let cfg = render_grub_cfg(&m, Some(FEDORA_CFG), Some("Fedora-KDE-Live-45"));
        assert!(
            cfg.contains(
                "linux /images/pxeboot/vmlinuz root=live:CDLABEL=GOFORLINUX rd.live.image quiet rhgb\n    initrd /images/pxeboot/initrd.img /gfl/live-overlay-safe.img"
            ),
            "{cfg}"
        );
        assert!(
            cfg.contains(
                "menuentry \"Try Live\" --id gfl-try-live-1 {\n    set gfxpayload=keep\n    linux /images/pxeboot/vmlinuz root=live:CDLABEL=GOFORLINUX rd.live.image quiet rhgb\n    initrd /images/pxeboot/initrd.img\n}"
            ),
            "TryLive must NOT append extra_initrds:\n{cfg}"
        );
        assert!(
            !cfg.contains("CDLABEL=Fedora-KDE-Live-45") && !cfg.contains("-l 'Fedora-KDE-Live-45'"),
            "old label must be rewritten:\n{cfg}"
        );
        assert!(
            cfg.contains("'root=live:CDLABEL=GOFORLINUX'"),
            "closing single quote in submenu must not be eaten:\n{cfg}"
        );
        assert!(cfg.contains("-l 'GOFORLINUX'"));
    }

    #[test]
    fn live_entry0_coexists_with_per_entry_installer_kernel_overrides() {
        let m = BootMenu {
            grub_cfg_paths: vec!["boot/grub/grub.cfg".into(), "EFI/boot/grub.cfg".into()],
            timeout_secs: 15,
            default_kernel: "/live/vmlinuz".into(),
            default_initrd: "/live/initrd.img".into(),
            default_base_args: vec![
                "boot=live".into(),
                "components".into(),
                "quiet".into(),
                "splash".into(),
            ],
            default_post_args: vec![],
            uses_triple_dash: false,
            entries: vec![
                BootEntry {
                    kind: BootEntryKind::SafeInstall,
                    title: "GoForLinux: Safe Preconfigured Install (Confirm Disk Only)".into(),
                    extra_args: vec!["auto=true".into(), "gfl.profile=safe".into()],
                    kernel_override: Some("/installer/vmlinuz".into()),
                    initrd_override: Some("/installer/initrd.gz".into()),
                    extra_initrds: vec![],
                    base_args_override: Some(vec!["vga=788".into(), "quiet".into()]),
                },
                BootEntry::standard(
                    BootEntryKind::TryLive,
                    "Try Live Desktop (No Changes to This PC)",
                    vec![],
                ),
                BootEntry {
                    kind: BootEntryKind::FullWipe,
                    title: "GoForLinux: Full Unattended Install (ERASES ENTIRE DISK)".into(),
                    extra_args: vec!["auto=true".into(), "gfl.profile=wipe".into()],
                    kernel_override: Some("/installer/vmlinuz".into()),
                    initrd_override: Some("/installer/initrd.gz".into()),
                    extra_initrds: vec![],
                    base_args_override: Some(vec!["vga=788".into(), "quiet".into()]),
                },
            ],
        };

        let cfg = render_grub_cfg(
            &m,
            Some(MULTI_KERNEL_LIVE_CFG),
            Some("custom-live 1.0 amd64"),
        );
        assert!(
            cfg.contains(
                "linux /installer/vmlinuz vga=788 quiet auto=true gfl.profile=safe\n    initrd /installer/initrd.gz"
            ),
            "SafeInstall must use /installer overrides without live args:\n{cfg}"
        );
        assert!(
            cfg.contains(
                "linux /live/vmlinuz-6.12.27-amd64 boot=live components quiet splash\n    initrd /live/initrd.img-6.12.27-amd64"
            ),
            "TryLive must inherit parsed entry-0 /live/vmlinuz-6.12.27-amd64:\n{cfg}"
        );
        assert!(
            cfg.contains(
                "linux /installer/vmlinuz vga=788 quiet auto=true gfl.profile=wipe\n    initrd /installer/initrd.gz"
            ),
            "FullWipe must use /installer overrides:\n{cfg}"
        );
        assert!(
            !cfg.contains("/installer/vmlinuz boot=live"),
            "boot=live must never leak into overridden installer entries:\n{cfg}"
        );

        // Fallback without original grub.cfg also respects overrides and defaults cleanly.
        let fallback_cfg = render_grub_cfg(&m, None, None);
        assert!(
            fallback_cfg.contains("linux /installer/vmlinuz vga=788 quiet auto=true"),
            "{fallback_cfg}"
        );
        assert!(
            fallback_cfg.contains(
                "linux /live/vmlinuz boot=live components quiet splash\n    initrd /live/initrd.img"
            ),
            "{fallback_cfg}"
        );
    }

    #[test]
    fn short_original_label_does_not_corrupt_grub_keywords() {
        let orig = "search --set=root -l 'live'\nmenuentry 'Boot' { linux /vmlinuz root=live:CDLABEL=live }\n";
        let m = menu(false, vec![]);
        let cfg = render_grub_cfg(&m, Some(orig), Some("live"));
        assert!(cfg.contains("-l 'GOFORLINUX'"), "{cfg}");
        assert!(
            cfg.contains("root=live:CDLABEL=GOFORLINUX }"),
            "root=live: scheme and closing brace must stay intact:\n{cfg}"
        );
    }

    #[test]
    fn falls_back_to_defaults_without_original() {
        let m = menu(
            true,
            vec![BootEntry {
                kind: BootEntryKind::TryLive,
                title: "Try".into(),
                extra_args: vec![],
                kernel_override: None,
                initrd_override: None,
                extra_initrds: vec![],
                base_args_override: None,
            }],
        );
        let cfg = render_grub_cfg(&m, None, None);
        assert!(cfg.contains("linux /k --- quiet"), "{cfg}");
        assert!(cfg.contains("initrd /i"));
        assert!(!cfg.contains("submenu"));
    }

    #[test]
    fn submenu_preserves_kernel_paths_rewrites_fs_uuid_and_spaced_labels() {
        let orig = "search --no-floppy --fs-uuid --set=root 2026-04-15-00-00-00-00\n\
                    menuentry 'Install Fedora-KDE' {\n\
                        linux /Fedora-KDE/vmlinuz root=live:CDLABEL='Ubuntu 26.04 LTS' quiet\n\
                        initrd /Fedora-KDE/initrd\n\
                    }\n";
        let m = menu(false, vec![]);
        let cfg = render_grub_cfg(&m, Some(orig), Some("Fedora-KDE"));
        assert!(
            cfg.contains("    search --no-floppy --set=root --label GOFORLINUX\n"),
            "--fs-uuid search must be rewritten:\n{cfg}"
        );
        assert!(
            cfg.contains("linux /Fedora-KDE/vmlinuz"),
            "kernel path must NOT be mangled when volume label matches path segment:\n{cfg}"
        );
        assert!(
            cfg.contains("CDLABEL=GOFORLINUX"),
            "quoted label with spaces must be rewritten:\n{cfg}"
        );
    }

    #[test]
    fn preserves_conditional_search_set_var_and_quoted_spaced_labels() {
        let orig = "if search --no-floppy --fs-uuid --set=isoloop 2026-04-15-00-00; then\n\
                      echo found\n\
                    fi\n\
                    menuentry 'Boot' {\n\
                      linux /vmlinuz \"root=live:CDLABEL=Fedora KDE 45\" quiet\n\
                      initrd /initrd\n\
                    }\n";
        let m = menu(
            false,
            vec![BootEntry::standard(
                BootEntryKind::SafeInstall,
                "GoForLinux",
                vec![],
            )],
        );
        let cfg = render_grub_cfg(&m, Some(orig), None);
        assert!(
            cfg.contains("if search --no-floppy --set=isoloop --label GOFORLINUX; then"),
            "conditional search & --set=isoloop must be preserved:\n{cfg}"
        );
        assert!(
            cfg.contains("linux /vmlinuz root=live:CDLABEL=GOFORLINUX quiet"),
            "parsed quoted label with spaces must leave zero dangling tokens:\n{cfg}"
        );
        assert!(
            cfg.contains("\"root=live:CDLABEL=GOFORLINUX\""),
            "submenu quoted label with spaces must rewrite cleanly:\n{cfg}"
        );
        assert!(
            !cfg.contains("KDE 45"),
            "no trailing label words may remain:\n{cfg}"
        );
    }

    #[test]
    fn strips_nested_function_inside_if_from_fedora_kiwi_submenu() {
        let kiwi_orig = "\
if [ \"$grub_platform\" == \"efi\" ]; then
\tfunction load_video {
\t\tinsmod efi_gop
\t\tinsmod all_video
\t}
\tset basicgfx=\"nomodeset\"
else
\tfunction load_video {
\t\tinsmod all_video
\t}
\tset basicgfx=\"nomodeset vga=791\"
fi
load_video
menuentry \"Start Fedora-KDE-Desktop-Live\" {
\tlinux ($root)/boot/x86_64/loader/linux quiet rhgb root=live:CDLABEL=Fedora-KDE-Live-45 rd.live.image
\tinitrd ($root)/boot/x86_64/loader/initrd
}
";
        let m = menu(
            false,
            vec![BootEntry::with_extra_initrds(
                BootEntryKind::SafeInstall,
                "GoForLinux Safe",
                vec![],
                vec!["/gfl/live-overlay-safe.img".into()],
            )],
        );
        let cfg = render_grub_cfg(&m, Some(kiwi_orig), Some("Fedora-KDE-Live-45"));
        assert!(!cfg.contains("function load_video"), "{cfg}");
        assert!(cfg.contains("set basicgfx=\"nomodeset\""), "{cfg}");
        assert!(
            cfg.contains("submenu \"Advanced options (original boot menu)\""),
            "{cfg}"
        );
        assert_eq!(cfg.matches('{').count(), cfg.matches('}').count(), "{cfg}");
    }

    #[test]
    fn quoting() {
        assert_eq!(grub_quote("quiet"), "quiet");
        assert_eq!(grub_quote("ds=nocloud;s=/x/"), "\"ds=nocloud;s=/x/\"");
        assert_eq!(grub_quote("a$b"), "\"a\\$b\"");
    }
}
