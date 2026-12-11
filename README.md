# GoForLinux

**The Raspberry Pi Imager for PCs** — a Global-First, plain-English wizard (Windows Desktop GUI + headless CLI) that turns an untouched official Linux ISO into a preconfigured, ready-to-use UEFI desktop installation USB stick (or VM / Ventoy bundle).

## Why GoForLinux?

Trying Linux from Windows usually fails at three points:
1. **Distro paralysis** — too many choices, no clear guidance.
2. **Hardware, disk & mirror anxiety** — Intel RST/VMD RAID hiding SSDs, NVIDIA + Secure Boot surprises, fear of wiping the wrong drive, or watching an installer stall for 30 minutes on a slow package/Snap/Flathub mirror.
3. **Post-install friction** — missing NVIDIA/Vulkan drivers, multimedia codecs, Steam/Discord/browser, keyboard layouts, or CJK input methods.

GoForLinux solves all three without repacking official ISOs or breaking Secure Boot:
- **Curated dual-distro V1** via a clean `DistroAdapter` plugin architecture:
  - **Ubuntu 26.04 LTS** (`ubuntu-subiquity-v1`, cloud-init NoCloud `autoinstall` with staged `/cdrom/gfl/payload/` secret isolation) — rock-solid hardware compatibility, pre-signed NVIDIA Secure Boot drivers, and optional Windows-like bottom dock.
  - **Fedora KDE Plasma Desktop 45** (`fedora-anaconda-live-v1`, Anaconda Kickstart delivered offline via gzipped SVR4 `newc` cpio `inst.updates=file:///run/initramfs/live/gfl/updates-*.img`) — familiar taskbar out of the box, modern Mesa/gaming stack, no Snap, plus chroot-safe kernel `efivars` Secure Boot detection.
- **Read-only Windows Pre-Flight Hardware & Dual-Boot Scanner**: detects UEFI vs. Legacy BIOS, Secure Boot, NVIDIA/AMD/Intel GPUs, Intel RST/VMD RAID (`iaStorVD`), Windows Fast Startup, BitLocker protection, and unsupported Linux Wi-Fi chipsets (e.g. MediaTek MT7902) in `< 5 ms` with zero UAC elevation.
- **Safe by default**: every option is automated *except* disk selection (`interactive_storage`), with a Live Desktop entry always kept; opt-in `full_wipe_unattended` mode enforces a hardware single-internal-disk guard (automatically falling back to interactive disk confirmation if multiple internal drives are present).
- **Adaptive `< 4 GiB` / `>= 4 GiB` raw streaming USB engine + 1-click USB restore**:
  - Automatically streams GPT + single FAT32 (`GOFORLINUX`) when all ISO files are `< 4 GiB`, or GPT + `96 MiB` FAT32 ESP (`GFLBOOT`) + pure-Rust streaming ISO 9660 Level 3 multi-extent + Rock Ridge (`GOFORLINUX`) when any file is `>= 4 GiB` — keeping Microsoft-signed `shimx64.efi`/`grubx64.efi` byte-for-byte intact.
  - Direct 4 KiB-aligned raw Win32 `\\.\PhysicalDriveN` streaming bypasses per-file `WdFilter.sys` scan amplification, paired with a 1-click **Restore USB to Full Capacity (`exFAT` / `FAT32`)** utility.
- **Shareable `.gfl.json` Recipes & `#r=` Creator Links**: export and import zero-secret setup recipes as `.gfl.json` files or serverless `#r=<base64url>` links; imported recipes strip all credentials and unconditionally clamp disk safety to `interactive_storage`.
- **Compile-time 2-key Minisign catalog trust root**: remote catalog updates verify against an embedded 2-key Ed25519 rotation ring (`catalog.v1.json.minisig`) with monotonic RFC 3339 rollback protection and daily CI health checks.

## Repository Layout

```text
├── apps/
│   └── desktop/
│       ├── src-tauri/               # Tauri v2 Rust backend, duplex Named Pipe UAC helper
│       └── web/                     # React 19 + TypeScript + Tailwind v4 4-step wizard (EN + zh-CN)
├── catalog/
│   ├── catalog.v1.json              # Signed, hot-updatable distro/mirror/app metadata
│   └── catalog.v1.json.minisig      # Minisign Ed25519 signature verified by compile-time key ring
├── crates/
│   ├── gfl-schema/                  # UserIntent, RemoteCatalog, GflRecipe, validation & SHA-512 crypt
│   ├── gfl-mirror/                  # Geo-aware concurrent mirror speedtest & fallback chains
│   ├── gfl-catalog/                 # 2-key Minisign catalog loader & Flathub v2 API client
│   ├── gfl-download/                # Resumable multi-mirror ISO downloader + official SHA-256 check
│   ├── gfl-adapter/                 # Ubuntu Subiquity & Fedora Anaconda Live adapters + scripts
│   ├── gfl-usb/                     # Pure-Rust ISO 9660 reader/Level-3 writer, FAT32 & aligned raw USB
│   ├── gfl-platform-win/            # Windows pre-flight hardware scanner, raw USB & host info
│   ├── gfl-cli/                     # Headless CLI (`gfl`) driving the full core engine
│   └── gfl-testkit/                 # Local programmable HTTP mock server for deterministic tests
├── docs/                            # Architecture blueprint, Phase 3 plan, schemas & adapter specs
├── .github/workflows/               # Cross-platform CI, daily catalog health & Windows release pipelines
└── tests/
    ├── fixtures/                    # Reference intents (Ubuntu/Fedora × global/cn × safe/wipe)
    └── e2e-qemu/run.sh              # QEMU + KVM + OVMF (Microsoft Secure Boot) E2E runner
```

## Quick Start

### 1. Desktop Wizard (`apps/desktop`)

```bash
cd apps/desktop/web
npm install
npm run dev          # Interactive browser preview on http://localhost:1420

# Build native Windows desktop app (on Windows with Rust + Node 22):
npx @tauri-apps/cli build --config ../src-tauri/tauri.conf.json
```

### 2. Headless Core CLI (`gfl`)

```bash
# Inspect distros, presets and curated apps (global default, or --region cn|jp|kr)
cargo run -p gfl-cli -- catalog --region global

# Verify catalog schema, Minisign signature, and optional --live upstream mirror/URL health
cargo run -p gfl-cli -- verify-catalog --catalog catalog/catalog.v1.json --sig catalog/catalog.v1.json.minisig

# Detect host locale/timezone/keyboard and run read-only hardware pre-flight scan
cargo run -p gfl-cli -- host-info --preflight

# Probe fastest regional mirrors (ISO, APT/DNF, RPM Fusion, Flathub)
cargo run -p gfl-cli -- speedtest --distro fedora-kde-45 --region global --timezone America/New_York

# Export or import a secret-free shareable setup recipe (.gfl.json or #r=<base64url>)
cargo run -p gfl-cli -- recipe-export --intent tests/fixtures/ubuntu-global.json --name "Everyday Linux" --share-code

# Generate unattended manifests + provisioning scripts + preview grub.cfg
cargo run -p gfl-cli -- generate --intent tests/fixtures/ubuntu-global.json --out /tmp/gfl-out

# Export a tiny VM seed ISO (CIDATA / OEMDRV) or non-destructive Ventoy auto-install bundle
cargo run -p gfl-cli -- export-vm --intent tests/fixtures/fedora-global.json --out /tmp/oemdrv.iso
cargo run -p gfl-cli -- export-ventoy --intent tests/fixtures/ubuntu-cn-wipe.json --out /tmp/ventoy-bundle

# Build a rootless UEFI bootable disk image (auto-selects SingleFat32 or DualEspIso9660 >= 4 GiB)
cargo run -p gfl-cli -- build-virtual-usb \
  --intent tests/fixtures/fedora-global.json \
  --iso /path/to/Fedora-KDE-Desktop-Live-45-1.4.x86_64.iso \
  --out /tmp/goforlinux-usb.img
```

## Verification & Quality Gates

```bash
cargo fmt --all -- --check
shellcheck crates/gfl-adapter/assets/*.sh tests/e2e-qemu/run.sh
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy --workspace --target x86_64-pc-windows-gnu -- -D warnings
cargo test --workspace
cargo clippy --manifest-path apps/desktop/src-tauri/Cargo.toml --target x86_64-pc-windows-gnu -- -D warnings
cd apps/desktop/web && npm run typecheck && npm run build
```

See [docs/architecture-and-mvp.md](docs/architecture-and-mvp.md), [docs/implementation_plan_phase3.md](docs/implementation_plan_phase3.md), [docs/schemas.md](docs/schemas.md), and [docs/distro-adapters.md](docs/distro-adapters.md) for the full design.

## License

[MIT](LICENSE)
