use std::env;
use std::fs;
use std::path::{Path, PathBuf};

fn find_agent_binary(manifest_dir: &Path) -> Option<PathBuf> {
    if let Ok(explicit) = env::var("GFL_AGENT_BIN") {
        let p = PathBuf::from(explicit);
        if p.is_file() {
            return Some(p);
        }
        panic!(
            "GFL_AGENT_BIN={} does not exist or is not a file",
            p.display()
        );
    }

    let workspace_root = manifest_dir.parent().and_then(Path::parent)?;
    for rel in [
        "target/x86_64-unknown-linux-musl/release-agent/gfl-agent",
        "target/x86_64-unknown-linux-musl/release/gfl-agent",
        "target/x86_64-unknown-linux-musl/debug/gfl-agent",
    ] {
        let cand = workspace_root.join(rel);
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

fn main() {
    println!("cargo:rerun-if-env-changed=GFL_AGENT_BIN");
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let out_bin = out_dir.join("gfl-agent.bin");

    if let Some(workspace_root) = manifest_dir.parent().and_then(Path::parent) {
        for rel in [
            "target/x86_64-unknown-linux-musl/release-agent/gfl-agent",
            "target/x86_64-unknown-linux-musl/release/gfl-agent",
            "target/x86_64-unknown-linux-musl/debug/gfl-agent",
            "crates/gfl-agent/Cargo.toml",
            "crates/gfl-agent/src",
        ] {
            println!(
                "cargo:rerun-if-changed={}",
                workspace_root.join(rel).display()
            );
        }
    }

    if let Some(src) = find_agent_binary(&manifest_dir) {
        println!("cargo:rerun-if-changed={}", src.display());
        let bytes = fs::read(&src).unwrap_or_else(|e| {
            panic!("failed to read static gfl-agent at {}: {e}", src.display())
        });
        assert!(
            bytes.len() >= 20
                && bytes.starts_with(b"\x7fELF")
                && bytes[4] == 2
                && bytes[5] == 1
                && u16::from_le_bytes([bytes[18], bytes[19]]) == 0x003E,
            "gfl-agent binary at {} is not a valid 64-bit little-endian x86_64 Linux ELF executable",
            src.display()
        );
        fs::write(&out_bin, &bytes).expect("write OUT_DIR/gfl-agent.bin");
        println!("cargo:rustc-env=GFL_AGENT_EMBEDDED=1");
        return;
    }

    let profile = env::var("PROFILE").unwrap_or_default();
    if profile != "debug" {
        panic!(
            "Non-debug build (PROFILE={profile}) of gfl-adapter requires the static x86_64-unknown-linux-musl gfl-agent binary.\n\
             Build it first with:\n\
               cargo build -p gfl-agent --profile release-agent --target x86_64-unknown-linux-musl\n\
             or set GFL_AGENT_BIN=/path/to/gfl-agent."
        );
    }

    // Non-release local dev fallback when musl binary has not been prebuilt yet.
    println!(
        "cargo:warning=static musl gfl-agent not found; embedding dev placeholder (run `cargo build -p gfl-agent --profile release-agent --target x86_64-unknown-linux-musl`)"
    );
    fs::write(
        &out_bin,
        b"#!/bin/sh\necho 'gfl-agent dev placeholder' >&2\nexit 1\n",
    )
    .expect("write placeholder gfl-agent.bin");
    println!("cargo:rustc-env=GFL_AGENT_EMBEDDED=0");
}
