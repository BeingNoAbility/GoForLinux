use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

fn resolve_target_dir(workspace_root: &Path) -> PathBuf {
    if let Some(raw) = env::var_os("CARGO_TARGET_DIR").filter(|v| !v.is_empty()) {
        let p = PathBuf::from(raw);
        if p.is_absolute() {
            return p;
        }
        return workspace_root.join(p);
    }
    workspace_root.join("target")
}

/// Recursively emit `cargo:rerun-if-changed` for every file under `path` and return the
/// newest file modification timestamp observed.
fn watch_tree_and_max_mtime(path: &Path) -> Option<SystemTime> {
    println!("cargo:rerun-if-changed={}", path.display());
    let meta = fs::metadata(path).ok()?;
    if meta.is_file() {
        return meta.modified().ok();
    }
    if !meta.is_dir() {
        return None;
    }
    let mut newest: Option<SystemTime> = None;
    let Ok(entries) = fs::read_dir(path) else {
        return None;
    };
    let mut child_paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    child_paths.sort();
    for child in child_paths {
        if let Some(t) = watch_tree_and_max_mtime(&child)
            && newest.is_none_or(|cur| t > cur)
        {
            newest = Some(t);
        }
    }
    newest
}

fn find_agent_binary(workspace_root: &Path, profile: &str) -> Option<(PathBuf, bool)> {
    if let Ok(explicit) = env::var("GFL_AGENT_BIN") {
        let p = PathBuf::from(explicit);
        if p.is_file() {
            return Some((p, true));
        }
        panic!(
            "GFL_AGENT_BIN={} does not exist or is not a file",
            p.display()
        );
    }

    let target_dir = resolve_target_dir(workspace_root);
    let rels: &[&str] = if profile == "debug" {
        &[
            "x86_64-unknown-linux-musl/release-agent/gfl-agent",
            "x86_64-unknown-linux-musl/release/gfl-agent",
            "x86_64-unknown-linux-musl/debug/gfl-agent",
        ]
    } else {
        &[
            "x86_64-unknown-linux-musl/release-agent/gfl-agent",
            "x86_64-unknown-linux-musl/release/gfl-agent",
        ]
    };

    let mut best: Option<(PathBuf, SystemTime)> = None;
    for rel in rels {
        let cand = target_dir.join(rel);
        println!("cargo:rerun-if-changed={}", cand.display());
        if let Ok(meta) = fs::metadata(&cand)
            && meta.is_file()
        {
            let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            if best.as_ref().is_none_or(|(_, cur)| mtime > *cur) {
                best = Some((cand, mtime));
            }
        }
    }
    best.map(|(p, _)| (p, false))
}

fn validate_static_x86_64_elf(bytes: &[u8], src: &Path) {
    assert!(
        bytes.len() >= 64
            && bytes.starts_with(b"\x7fELF")
            && bytes[4] == 2
            && bytes[5] == 1
            && u16::from_le_bytes([bytes[18], bytes[19]]) == 0x003E,
        "gfl-agent binary at {} is not a valid 64-bit little-endian x86_64 Linux ELF executable",
        src.display()
    );
    let e_type = u16::from_le_bytes([bytes[16], bytes[17]]);
    assert!(
        e_type == 2 || e_type == 3,
        "gfl-agent binary at {} has unsupported ELF e_type={e_type} (expected ET_EXEC=2 or ET_DYN=3)",
        src.display()
    );

    let e_phoff = u64::from_le_bytes(bytes[32..40].try_into().unwrap()) as usize;
    let e_phentsize = u16::from_le_bytes([bytes[54], bytes[55]]) as usize;
    let e_phnum = u16::from_le_bytes([bytes[56], bytes[57]]) as usize;
    assert!(
        e_phentsize >= 56 && e_phnum > 0,
        "gfl-agent binary at {} is missing valid ELF64 program headers (phentsize={e_phentsize}, phnum={e_phnum})",
        src.display()
    );
    let ph_end = e_phoff
        .checked_add(e_phnum.saturating_mul(e_phentsize))
        .expect("ELF program header table overflow");
    assert!(
        ph_end <= bytes.len(),
        "gfl-agent binary at {} has truncated ELF64 program header table",
        src.display()
    );

    let mut load_segments = 0usize;
    for i in 0..e_phnum {
        let off = e_phoff + i * e_phentsize;
        let p_type = u32::from_le_bytes(bytes[off..off + 4].try_into().unwrap());
        assert!(
            p_type != 3,
            "gfl-agent binary at {} contains PT_INTERP (dynamically linked); rebuild statically with `--target x86_64-unknown-linux-musl`",
            src.display()
        );
        if p_type == 1 {
            load_segments += 1;
        }
    }
    assert!(
        load_segments > 0,
        "gfl-agent binary at {} has zero PT_LOAD segments",
        src.display()
    );
}

fn main() {
    println!("cargo:rerun-if-env-changed=GFL_AGENT_BIN");
    println!("cargo:rerun-if-env-changed=CARGO_TARGET_DIR");

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let out_bin = out_dir.join("gfl-agent.bin");
    let profile = env::var("PROFILE").unwrap_or_default();

    let workspace_root = manifest_dir.parent().and_then(Path::parent);
    let mut max_agent_src_mtime: Option<SystemTime> = None;
    if let Some(root) = workspace_root {
        for rel in [
            "crates/gfl-agent/Cargo.toml",
            "crates/gfl-agent/src",
            "crates/gfl-schema/Cargo.toml",
            "crates/gfl-schema/src",
        ] {
            if let Some(t) = watch_tree_and_max_mtime(&root.join(rel))
                && max_agent_src_mtime.is_none_or(|cur| t > cur)
            {
                max_agent_src_mtime = Some(t);
            }
        }
        let _ = watch_tree_and_max_mtime(&root.join("crates/gfl-adapter/assets"));
    }

    if let Some((src, is_explicit)) =
        workspace_root.and_then(|root| find_agent_binary(root, &profile))
    {
        println!("cargo:rerun-if-changed={}", src.display());
        if let Some(src_mtime) = max_agent_src_mtime
            && let Ok(bin_mtime) = fs::metadata(&src).and_then(|m| m.modified())
            && bin_mtime < src_mtime
        {
            let msg = format!(
                "embedded gfl-agent binary at {} is older than crates/gfl-agent or crates/gfl-schema sources; rebuild it first with:\n  cargo build --locked --profile release-agent --target x86_64-unknown-linux-musl -p gfl-agent",
                src.display()
            );
            if profile != "debug" && !is_explicit {
                panic!("{msg}");
            }
            println!("cargo:warning={msg}");
        }

        let bytes = fs::read(&src).unwrap_or_else(|e| {
            panic!("failed to read static gfl-agent at {}: {e}", src.display())
        });
        validate_static_x86_64_elf(&bytes, &src);
        fs::write(&out_bin, &bytes).expect("write OUT_DIR/gfl-agent.bin");
        println!("cargo:rustc-env=GFL_AGENT_EMBEDDED=1");
        return;
    }

    if profile != "debug" {
        panic!(
            "Non-debug build (PROFILE={profile}) of gfl-adapter requires the static x86_64-unknown-linux-musl gfl-agent binary.\n\
             Build it first with:\n\
               cargo build --locked -p gfl-agent --profile release-agent --target x86_64-unknown-linux-musl\n\
             or set GFL_AGENT_BIN=/path/to/gfl-agent."
        );
    }

    // Non-release local dev fallback when musl binary has not been prebuilt yet.
    println!(
        "cargo:warning=static musl gfl-agent not found; embedding dev placeholder (run `cargo build --locked -p gfl-agent --profile release-agent --target x86_64-unknown-linux-musl`)"
    );
    fs::write(
        &out_bin,
        b"#!/bin/sh\necho 'gfl-agent dev placeholder' >&2\nexit 1\n",
    )
    .expect("write placeholder gfl-agent.bin");
    println!("cargo:rustc-env=GFL_AGENT_EMBEDDED=0");
}
