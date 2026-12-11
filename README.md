# GoForLinux

**The Raspberry Pi Imager for PCs** — a Global-First, plain-English wizard that turns an official Linux ISO into a preconfigured, ready-to-use desktop installation USB stick (or VM / Ventoy bundle).

## Why GoForLinux?

Trying Linux from Windows usually fails at three points:
1. **Distro paralysis** — too many choices, no clear guidance.
2. **Disk & mirror anxiety** — fear of wiping the wrong drive, or watching an installer stall for 30 minutes on a slow package/Snap/Flathub mirror.
3. **Post-install friction** — missing NVIDIA/Vulkan drivers, multimedia codecs, Steam/Discord/browser, keyboard layouts, or CJK input methods.

GoForLinux solves all three without repacking official ISOs or breaking Secure Boot:
- **Curated dual-distro V1** via a clean `DistroAdapter` plugin architecture:
  - **Ubuntu 26.04 LTS** (Subiquity `autoinstall.yaml`) — rock-solid hardware compatibility and optional Windows-like bottom dock.
  - **Fedora KDE Plasma Desktop 45** (Anaconda Kickstart) — familiar taskbar out of the box, modern Mesa/gaming stack, no Snap.
- **Safe by default**: every option is automated *except* disk selection (`interactive_storage`), with a Live Desktop entry always kept and full-wipe unattended mode strictly opt-in.
- **Same-network mirror speedtest + multi-mirror fallback**: probes regional ISO, APT/DNF, RPM Fusion and Flathub mirrors concurrently from Windows and embeds an ordered fallback chain with low-speed aborts into the target system.
- **Pre-baked desktop experience**: native packages, drivers, codecs, gaming stack (`gamemode`, `mangohud`, 32-bit Vulkan, Steam), and region-adaptive IME/fonts install during OS setup; Flathub apps finish cleanly before the first login screen (`Before=display-manager.service`) with Plymouth progress text and automatic self-cleanup.
- **Official Secure Boot preserved**: extracts the untouched official ISO onto a GPT + FAT32 UEFI volume (`GOFORLINUX`), keeping Microsoft-signed `shimx64.efi`/`grubx64.efi` intact and regenerating only the plain-text English `grub.cfg`.

## Workspace Structure

```text
├── catalog/catalog.v1.json    # Signed, hot-updatable distro/mirror/app metadata
├── crates/
│   ├── gfl-schema/            # UserIntent, RemoteCatalog, validation & SHA-512 crypt
│   ├── gfl-mirror/            # Geo-aware concurrent mirror speedtest & fallback chains
│   ├── gfl-catalog/           # Minisign-verified catalog loader & Flathub v2 API client
│   ├── gfl-download/          # Resumable multi-mirror ISO downloader + official SHA-256 check
│   ├── gfl-adapter/           # Ubuntu Subiquity & Fedora Anaconda adapters + provisioning scripts
│   ├── gfl-usb/               # Pure-Rust ISO 9660 reader, GPT+FAT32 UEFI image builder & exporters
│   ├── gfl-platform-win/      # Windows USB safety enumeration/formatting & host locale/HKL/Wi-Fi
│   ├── gfl-cli/               # Headless CLI (`gfl`) driving the full core engine
│   └── gfl-testkit/           # Local programmable HTTP mock server for deterministic tests
├── docs/                      # Architecture blueprint, schemas and adapter specifications
└── tests/
    ├── fixtures/              # Reference intents (Ubuntu/Fedora × global/cn × safe/wipe)
    └── e2e-qemu/run.sh        # QEMU + KVM + OVMF (Microsoft Secure Boot) E2E runner
```

## Quick Start (Headless Core CLI)

```bash
# Inspect distros, presets and curated apps (global default, or --region cn|jp|kr)
cargo run -p gfl-cli -- catalog --region global

# Probe fastest regional mirrors (ISO, APT/DNF, RPM Fusion, Flathub)
cargo run -p gfl-cli -- speedtest --distro fedora-kde-45 --region global --timezone America/New_York

# Search Flathub's public catalog
cargo run -p gfl-cli -- flathub-search discord --limit 5

# Generate unattended manifests + provisioning scripts + preview grub.cfg
cargo run -p gfl-cli -- generate --intent tests/fixtures/ubuntu-global.json --out /tmp/gfl-out

# Export a 1-2 MiB VM seed ISO (CIDATA / OEMDRV) or Ventoy auto-install bundle
cargo run -p gfl-cli -- export-vm --intent tests/fixtures/fedora-global.json --out /tmp/oemdrv.iso
cargo run -p gfl-cli -- export-ventoy --intent tests/fixtures/ubuntu-cn-wipe.json --out /tmp/ventoy-bundle

# Build a rootless GPT + FAT32 UEFI bootable disk image from an official ISO
cargo run -p gfl-cli -- build-virtual-usb \
  --intent tests/fixtures/fedora-global.json \
  --iso /path/to/Fedora-KDE-Desktop-Live-45-1.4.x86_64.iso \
  --out /tmp/goforlinux-usb.img
```

## Verification & Development

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo check --workspace --target x86_64-pc-windows-gnu
```

See [docs/architecture-and-mvp.md](docs/architecture-and-mvp.md), [docs/schemas.md](docs/schemas.md), and [docs/distro-adapters.md](docs/distro-adapters.md) for the full design.

## License

[MIT](LICENSE)
