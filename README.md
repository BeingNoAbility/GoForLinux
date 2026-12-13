# GoForLinux

**English** | **[简体中文](README.zh-CN.md)**

**The Raspberry Pi Imager for PCs — plus a Full-Speed `Linux To Go` Portable SSD Workstation Engine** — a Global-First, plain-language desktop workbench (Windows, macOS & Linux native physical USB/SSD engine + Online Recipe Workshop + headless CLI) that turns an untouched official Linux ISO into a preconfigured UEFI installation USB stick (with post-flash GPT & SHA-256 verification), **or streams a pre-installed `.raw.zst` Golden Portable Linux Workstation directly onto a USB 3.2 SSD / NVMe Portable SSD with zero dual-boot partitioning and zero host Windows EFI modifications**.

- **Online Recipe Workshop (No Install Needed)**: [https://beingnoability.github.io/GoForLinux/](https://beingnoability.github.io/GoForLinux/) — browse Official Starter Recipes, customize your software stack on phone or desktop, and share zero-secret `#r=` or `goforlinux://` setup links.
- **Download Desktop App (Windows · macOS Apple Silicon · Linux `.deb`/`.rpm`)**: [Latest GitHub Release](https://github.com/BeingNoAbility/GoForLinux/releases/latest)

## Which Release Asset Should I Download?

| OS | Release Asset | Audience & Notes |
| :--- | :--- | :--- |
| **Windows 10/11 (x64)** | **`GoForLinux-setup-x64.exe`** *(Recommended)* | Full graphical desktop wizard + registers `goforlinux://` 1-click recipe deep-links |
| **Windows 10/11 (x64)** | **`GoForLinux-portable-x64.exe`** / **`GoForLinux-x64.msi`** | Zero-install single-file portable GUI / Enterprise MSI package |
| **macOS (Apple Silicon)** | **`GoForLinux-macos-arm64.dmg`** | Native ARM64 desktop wizard for building x86_64 PC UEFI USBs & Linux To Go Portable SSDs (`xattr -cr /Applications/GoForLinux.app` on first run) |
| **Linux (x86_64)** | **`GoForLinux-linux-amd64.deb`** / **`GoForLinux-linux-x86_64.rpm`** | Native Ubuntu/Debian (`.deb`) and Fedora (`.rpm`) desktop packages with `UDisks2` Polkit flashing |
| **Headless CLI** | **`gfl.exe`** / **`gfl-macos-arm64`** / **`gfl-linux-x86_64`** | Headless command-line engine for sysadmins, university labs & CI pipelines |

> **First-Run Trust Note**: Every release publishes `SHA256SUMS.txt` and GitHub Actions **SLSA Build Provenance Attestations** (`gh attestation verify <file> --repo BeingNoAbility/GoForLinux`). On Windows SmartScreen, click **More info -> Run anyway** after verifying the checksum.

## `Linux To Go` Portable SSD Workstation (`v0.4.0` Flagship)

Don't want to shrink your Windows `C:` drive, disable BitLocker, or risk dual-boot EFI conflicts? Plug in a **USB 3.2 SSD Flash Drive or NVMe Portable SSD (PSSD)** and choose **Linux To Go (Portable SSD Workstation)**. GoForLinux enforces **4 Engineering Iron Laws**:

1. **Iron Law 1 — Hardware `>= 5.0 MB/s` 4K Random-Write & `>= 32 GB` Redline (Blocks Slow Thumb Drives)**:
   - Runs a ~1-second non-destructive, page-cache-bypassed 4 KiB random-write benchmark (`FILE_FLAG_NO_BUFFERING` on Windows, `O_DIRECT` + `fdatasync` on Linux, `/dev/rdiskN` + `F_NOCACHE` + `F_FULLFSYNC` on macOS) across 64 spread-out save-and-restore NAND slots.
   - Automatically blocks ordinary DRAM-less USB thumb drives (`0.05–0.5 MB/s` 4K write) that freeze under live desktop I/O, and configures `btrfs compress=zstd:1,noatime,ssd`, pure-RAM `zram` (zero disk swap), and `journald` `SystemMaxUse=64M` flash-wear protection.
2. **Iron Law 2 — 1-Step `.raw.zst` Streaming Direct-Flash & Pure-Rust GPT Relocation (Zero Host EFI Pollution)**:
   - Abandons slow ISO installers for external drives: streams reproducible `.raw.zst` Golden Images (built transparently via `.github/workflows/build-togo-images.yml` + `scripts/build-togo-image.sh` for Ubuntu 26.04 LTS, Fedora KDE 45, and Bazzite) directly onto the SSD using pure-Rust `ruzstd`.
   - Relocates the Backup GPT header to the physical end of any `64 GB` / `256 GB` / `1 TB` SSD, expands `GFLROOT`, appends `GFLSEED` + optional `GFLCACHE`, and boots strictly via the removable UEFI fallback path `/EFI/BOOT/BOOTX64.EFI` (Microsoft-signed shim — **zero host motherboard NVRAM or Windows ESP edits**).
3. **Iron Law 3 — `< 3s` First-Boot Auto-Expand & Local USB 3.2 Sideload**:
   - Before `display-manager.service` starts, `gfl-togo-early.service` grows `GFLROOT` online to 100% of your SSD capacity (`btrfs filesystem resize max` / `resize2fs`), applies your account, `$6$` SHA-512 password hash, locale, Wi-Fi, and SSH keys from `GFLSEED`, sideloads `GFLCACHE` Flatpaks & packages at `300+ MB/s`, and cryptographically wipes `GFLSEED`.
4. **Iron Law 4 — Cross-PC GPU Roaming & Host Internal Disk Isolation**:
   - Universal initramfs (`dracut` `hostonly="no"` / `MODULES=most` + full `linux-firmware`) and dynamic Wayland KMS (zero static `xorg.conf`) roam seamlessly across AMD, Intel, and NVIDIA PCs, while `ENV{UDISKS_AUTO}="0"` blocks host internal Windows/BitLocker disks from auto-mounting and `AllowHibernation=no` prevents cross-PC resume corruption.

## 3-Step Safe Windows Dual-Boot Quickstart (Standard UEFI Installer Mode)

1. **Prepare Free Space Safely in Windows**:
   - Open Windows Disk Management (`Win + X -> Disk Management` or click **Open Disk Management** inside GoForLinux), right-click your C:/D: partition, choose **Shrink Volume** (60 GB+ recommended), and **leave the freed space as black "Unallocated" space — do NOT create a New Simple Volume or format it**.
   - Disable **Windows Fast Startup** (`powercfg.cpl -> Choose what the power buttons do -> uncheck Turn on fast startup`) so Linux can cleanly access Wi-Fi cards and shared disks.
2. **Pick or Customize Your Recipe & Flash USB**:
   - Launch GoForLinux (or customize a recipe in the [Online Recipe Workshop](https://beingnoability.github.io/GoForLinux/) and click **Copy Recipe & Download** — the desktop app detects your copied `#r=` recipe on startup).
   - Set your Linux username & password, review the read-only Hardware Pre-Flight card, insert an 8 GB+ USB stick, and click **Create Pre-Configured Boot Media**.
3. **Reboot & Confirm Only the Target Disk**:
   - Scan the on-screen **Offline Boot Cheat-Sheet QR Code** (with 1-click **9-Brand OEM BIOS/VMD switcher** for ASUS, Lenovo, Dell, HP, Acer, MSI, Gigabyte, ASRock, and Framework) with your phone before rebooting.
   - Boot from USB and select **`GoForLinux: Safe Preconfigured Install ... (Confirm Disk Only)`**:
     - **Ubuntu 26.04 LTS**: select **`Install Ubuntu alongside Windows Boot Manager`**.
     - **Fedora KDE 45 / Bazzite**: check **only** your internal SSD and leave Storage Configuration set to **`Automatic`**.

## Core Architecture Highlights

- **Curated 4-Distro Core** via `DistroAdapter`:
  - **Ubuntu 26.04 LTS Desktop** (`ubuntu-subiquity-v1`) — broad hardware compatibility, Canonical-signed Secure Boot NVIDIA drivers, fractional Xwayland scaling, and optional Windows-like bottom taskbar.
  - **Fedora KDE Plasma Desktop 45** (`fedora-anaconda-live-v1`) — familiar bottom taskbar & Wayland VRR out of the box, modern Mesa/gaming stack, no Snap, plus chroot-safe `efivars` Secure Boot detection and guided MOK enrollment.
  - **Bazzite Desktop KDE & Bazzite NVIDIA RTX** (`fedora-atomic-v1`) — immutable `bootc`/OSTree gaming desktops with Steam, Proton, MangoHud, GameMode, codecs, and AMD/Intel or NVIDIA Open RTX drivers pre-baked.
- **Cross-Platform Read-Only Hardware Pre-Flight Scanner**: detects UEFI vs. Legacy BIOS, Secure Boot, NVIDIA/AMD/Intel GPUs, Intel RST/VMD RAID, Windows Fast Startup, BitLocker, RAM/cache disk budgets, Apple Silicon target-PC notes, and unsupported Linux Wi-Fi chipsets across Windows, Linux, and macOS with zero root privileges.
- **Adaptive `< 4 GiB` / `>= 4 GiB` Raw Streaming USB Engine + Post-Flash Cryptographic Verification (`verify_usb_image`) + 1-Click Restore**:
  - Streams GPT + single FAT32 (`GOFORLINUX`) or GPT + `96 MiB` FAT32 ESP (`GFLBOOT`) + ISO 9660 Level 3 (`GOFORLINUX`) + optional `GFLCACHE`, embeds `/gfl/flash-manifest.json`, and **re-reads and verifies Primary & Backup GPT CRC-32s plus every critical boot/manifest SHA-256 hash on disk before releasing the USB handle**.
  - 1-click **Restore USB to Full Capacity** (`FAT32` `<= 32,000 MiB` / pure-Rust `exFAT` `> 32,000 MiB`).
- **Zero-Wait `GFLCACHE` Offline App & Flatpak Sideloading (`--bundle-packages`)**: pure-Rust GVariant + OSTree `indexed-deltas` fetcher pre-bundles Flathub apps and host-SHA-256-pinned `.deb`/`.rpm` packages onto `GFLCACHE` (mounted `ro,nosuid,nodev,noexec`).

## Repository Layout

```text
├── apps/
│   └── desktop/
│       ├── src-tauri/               # Tauri v2 Rust backend, elevated USB/To-Go helper & post-flash verifier
│       └── web/                     # React 19 + TypeScript + Tailwind v4 5-module workbench & Web Recipe Workshop
├── catalog/
│   ├── catalog.v1.json              # Signed, hot-updatable distro/mirror/app metadata
│   └── catalog.v1.json.minisig      # Minisign Ed25519 signature verified by compile-time key ring
├── crates/
│   ├── gfl-schema/                  # UserIntent, OutputMode::LinuxToGo, ToGoImageSpec, GflRecipe & validation
│   ├── gfl-mirror/                  # Geo-aware concurrent mirror speedtest & downgrade-safe HTTP policy
│   ├── gfl-catalog/                 # 2-key Minisign catalog loader, v0.4 To-Go builtins & Flathub v2 client
│   ├── gfl-download/                # Resumable multi-mirror ISO/To-Go downloader + GFLCACHE OSTree prefetcher
│   ├── gfl-adapter/                 # Ubuntu, Fedora & Bazzite adapters + Linux To Go GFLSEED & init engine
│   ├── gfl-usb/                     # Pure-Rust .raw.zst To-Go streamer, GPT relocator, ISO9660/FAT32/exFAT & verifier
│   ├── gfl-platform-win/            # Windows/Linux/macOS raw USB engine, 4K random-write SSD benchmark & preflight
│   ├── gfl-cli/                     # Headless CLI (`gfl`) driving the full core engine
│   └── gfl-testkit/                 # Local programmable HTTP mock server for deterministic tests
├── scripts/
│   └── build-togo-image.sh          # Reproducible .raw.zst Golden Portable SSD image builder
├── docs/                            # Architecture blueprint, schemas & distro adapter specs
├── .github/workflows/               # Cross-platform CI, Pages, 3-OS SLSA release & To-Go image builder
└── tests/
    ├── fixtures/                    # Reference intents (Ubuntu/Fedora × global/cn × safe/wipe)
    └── e2e-qemu/run.sh              # QEMU + KVM + OVMF (Microsoft Secure Boot) E2E runner
```

## Headless Core CLI (`gfl`) Quick Start

```bash
# Inspect distros (including [To-Go] golden images), presets & curated apps
cargo run -p gfl-cli -- catalog --region global

# Run non-destructive 1s 4K random-write SSD qualification benchmark for Linux To Go
cargo run -p gfl-cli -- benchmark-disk --disk /dev/sdb --allow-fixed-usb

# Stream a Linux To Go Portable SSD Workstation (enforces >= 32 GB & >= 5.0 MB/s 4K write gate)
cargo run -p gfl-cli -- flash-togo \
  --intent /path/to/intent.json \
  --disk /dev/sdb \
  --allow-fixed-usb \
  --bundle-packages \
  --yes

# Build a rootless 64 GiB virtual Linux To Go SSD image (.img) for QEMU/OVMF testing
cargo run -p gfl-cli -- build-virtual-togo \
  --intent tests/fixtures/ubuntu-global.json \
  --image /path/to/gfl-togo-ubuntu-26.04-amd64.raw.zst \
  --out /path/to/portable-ssd.img \
  --size-gib 64

# Verify a flashed GoForLinux UEFI USB stick or virtual .img (GPT CRC-32 + /gfl/flash-manifest.json)
cargo run -p gfl-cli -- verify-usb --disk /path/to/goforlinux-usb.img

# Inspect or remove registered auto-install recipes on an existing Ventoy USB drive
cargo run -p gfl-cli -- ventoy-list --dir /Volumes/Ventoy
cargo run -p gfl-cli -- ventoy-remove --dir /Volumes/Ventoy --template /gfl/ventoy/ubuntu-26.04-lts-desktop--alex.yaml
```

## Verification & Quality Gates

```bash
cargo fmt --all -- --check
cargo fmt --manifest-path apps/desktop/src-tauri/Cargo.toml --all -- --check
shellcheck crates/gfl-adapter/assets/*.sh tests/e2e-qemu/run.sh scripts/build-togo-image.sh
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cd apps/desktop/web && npm test && npm run typecheck && npm run build
```

See [docs/architecture-and-mvp.md](docs/architecture-and-mvp.md), [docs/schemas.md](docs/schemas.md), and [docs/distro-adapters.md](docs/distro-adapters.md) for full technical specifications.

## License

[MIT](LICENSE)
