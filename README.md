# GoForLinux

**English** | **[简体中文](README.zh-CN.md)**

GoForLinux is a cross-platform Linux boot media and portable system workbench available on Windows, macOS, Linux, the [Online Recipe Workshop](https://beingnoability.github.io/GoForLinux/), and the `gfl` CLI. Pick your Linux edition, language, input method, graphics drivers, Wi-Fi, fast regional mirrors, and desktop apps in plain language — then create either a **Pre-Configured UEFI Installer USB** or a plug-and-boot **`Linux To Go` Portable SSD**.

- **Online Recipe Studio**: [https://beingnoability.github.io/GoForLinux/](https://beingnoability.github.io/GoForLinux/) — customize a Linux setup in your browser (zero secrets collected), share a `#r=` recipe link or QR code, and open it in the Desktop App with one click.
- **Download Desktop App & CLI**: [Latest GitHub Release](https://github.com/BeingNoAbility/GoForLinux/releases/latest) (Windows x64, macOS Apple Silicon, and Linux x86_64)

## Support Tiers & Media Modes

### Tier 1 — Core Recommended Workflows
1. **Pre-Configured UEFI Installer USB (PC Install & Dual-Boot)**
   Turns an official Linux ISO into a UEFI Secure Boot-compatible installer USB for **Ubuntu 26.04 LTS**, **Fedora KDE Plasma 45**, and **Bazzite (KDE / NVIDIA RTX)**. Language, account, Wi-Fi, fast regional mirrors, GPU drivers, codecs, input methods, and selected apps are configured automatically; during installation, the installer pauses at disk selection so you choose the target drive or free partition.
2. **`Linux To Go` Portable SSD (Run Full Linux from an External USB SSD)**
   Streams a complete, persistent Linux desktop directly onto a 32 GB+ USB 3.2 SSD or NVMe Portable SSD. Boot on any x86_64 PC from the UEFI Boot Menu with your files, apps, and workspace stored on the external drive — without repartitioning the computer.

### Tier 2 — Advanced & Beta Modes
3. **Ventoy Multi-Recipe Drives, Virtual Machine Seeds & Full-Wipe Unattended *(Beta)***
   Add one or more named auto-install setups onto an existing Ventoy USB drive without reformatting (multiple profiles can share a single official ISO), export a lightweight ~1 MiB `CIDATA` / `OEMDRV` VM seed ISO or virtual `.img` disk, or arm the single-internal-disk Full-Wipe boot entry for lab imaging.

## Supported Linux Editions

| Edition | Desktop Environment | Graphics & Secure Boot | Best For |
| :--- | :--- | :--- | :--- |
| **Ubuntu 26.04 LTS Desktop** | GNOME (optional Windows-style bottom taskbar) | Canonical-signed NVIDIA drivers work out of the box with Secure Boot on | Everyday laptops, full-stack/AI development, reviving older PCs, hassle-free dual-boot |
| **Fedora KDE Plasma 45** | KDE Plasma 6 (bottom taskbar + Wayland VRR) | Modern Mesa graphics stack; guided desktop MOK enrollment for NVIDIA under Secure Boot | Users who prefer a familiar taskbar workflow, modern laptops, and high-refresh monitors |
| **Bazzite Desktop (KDE)** | KDE Plasma 6 (immutable Fedora Atomic) | Pre-integrated AMD / Intel gaming drivers, Steam, Proton, GameMode, and codecs | AMD / Intel gaming rigs, living-room mini-PCs, and low-maintenance atomic updates |
| **Bazzite Desktop (NVIDIA RTX)** | KDE Plasma 6 (immutable Fedora Atomic) | Pre-built NVIDIA Open drivers, Steam, Proton, and Wayland VRR ready on first login | RTX 20/30/40/50 & GTX 16xx gaming PCs with drivers pre-compiled in the image |

## Downloads & Installation

| Platform | Release Asset | Notes |
| :--- | :--- | :--- |
| **Windows 10 / 11 (x64)** | `GoForLinux-setup-x64.exe` *(Recommended)* | Desktop installer; registers `goforlinux://` one-click recipe links |
| **Windows 10 / 11 (x64)** | `GoForLinux-portable-x64.exe` / `GoForLinux-x64.msi` | Standalone portable executable / Enterprise & classroom MSI installer |
| **macOS (Apple Silicon)** | `GoForLinux-macos-arm64.dmg` | Native ARM64 app for creating x86_64 PC UEFI installers and Linux To Go SSDs |
| **Linux (x86_64)** | `GoForLinux-linux-amd64.deb` / `GoForLinux-linux-x86_64.rpm` | Native desktop packages for Ubuntu/Debian (`.deb`) and Fedora (`.rpm`) |
| **Command-Line (`gfl`)** | `gfl.exe` / `gfl-macos-arm64` / `gfl-linux-x86_64` | Single-binary headless CLI for lab automation, sysadmins, and CI scripts |

First-run notes:
- **Windows**: If Windows Defender SmartScreen prompts on first launch, click **More info -> Run anyway**. The app runs as a standard user and requests Administrator permission only when writing to a physical USB drive.
- **macOS**: Drag `GoForLinux` into `Applications`. If Gatekeeper blocks the unsigned open-source build, run `xattr -cr /Applications/GoForLinux.app` once in Terminal.
- **Checksum Verification**: Releases include `SHA256SUMS.txt` and GitHub build provenance attestations (`gh attestation verify <file> --repo BeingNoAbility/GoForLinux`).

## Quick Start

### Option A: Create a `Linux To Go` Portable SSD

1. **Connect a Fast USB SSD**: Plug in a **32 GB+** (128 GB – 1 TB recommended) USB 3.2 SSD flash drive or NVMe Portable SSD enclosure. In Step 4, click **Show External Portable SSDs** if your NVMe enclosure reports as a fixed drive.
2. **Choose Mode, Apps & Account**: In Step 1 (**System & Mode**), choose **`Linux To Go (Portable SSD)`** and pick Ubuntu, Fedora KDE, or Bazzite; pick apps in Step 2 (**Apps**), configure your account/Wi-Fi in Step 3 (**Account & Network**), and run the 1-second `4K` speed check (`>= 5.0 MB/s`) in Step 4 (**Review & Create**).
3. **Flash & Boot Anywhere**: Click **Create Portable Linux SSD**. When finished, plug the drive into a USB 3.2 or Thunderbolt port on any 64-bit PC and select it from the UEFI Boot Menu. On first boot, the system automatically expands to fill your full SSD capacity and applies your account, Wi-Fi, and bundled apps.

### Option B: Dual-Boot Alongside Windows

1. **Follow the Built-In Prep Checklist in Step 4**:
   - Choose **For THIS PC** in Step 4 to see interactive host readiness checks (Windows Fast Startup, BitLocker, Intel VMD Safe Mode guide with 1-click `bcdedit` copy, and disk space). Choose **For ANOTHER PC** to hide local host warnings.
   - Open Windows **Disk Management** (`diskmgmt.msc`) to shrink a partition (60 GB+ recommended, leaving **Unallocated** space) and disable **Fast Startup** in **Power Options** (`powercfg.cpl`).
2. **Configure & Flash USB**: Launch GoForLinux (or open a `goforlinux://` link / paste a `#r=` link from the [Online Recipe Studio](https://beingnoability.github.io/GoForLinux/) via **Recipes & Share -> Paste from Clipboard**), pick your edition and apps, set and confirm your Linux username and password, insert an 8 GB+ USB stick (16 GB+ if you enable optional offline app pre-bundling), and click **Create Pre-Configured Boot Media**. Partition headers and boot files are verified automatically before finishing.
3. **Scan the Boot-Key Card & Reboot**: On the dedicated Completion Screen, select your PC brand (ASUS, Lenovo, ThinkPad, Dell, HP, Acer, MSI, Gigabyte) and scan the `168×168` offline QR cheat-sheet with your phone for boot-menu hotkeys and target-language disk instructions. Reboot from USB into **`GoForLinux: Safe Preconfigured Install`** and select your free space.

## Key Capabilities

- **Regional Mirror Speedtest & Optional Offline App Pre-Bundling (`GFLCACHE`)**: Probes ISO, system package, RPM Fusion, and Flathub mirrors concurrently for your region (Global, Mainland China, Japan, Korea). Offline pre-bundling (`GFLCACHE`) is **opt-in** so standard 8 GB USB sticks stay fast and slim (apps install online automatically); enable it on 16 GB+ drives to pre-bundle Flatpaks and verified `.deb`/`.rpm` packages onto the USB for zero-network installation.
- **Desktop Comfort, Graphics & PC Gaming**: Configures NVIDIA/AMD drivers, MP4/H.264/HEVC codecs, Wayland fractional scaling, Variable Refresh Rate (VRR), 32-bit Vulkan, GameMode, and MangoHud. Includes `gfl-ntfs-steam-helper` for linking existing Windows NTFS `SteamLibrary` folders cleanly under Steam Proton.
- **Input Methods & Developer Tooling**: Optional Pinyin, Japanese Mozc, and Korean Hangul input methods with crisp CJK font rendering; optional compiler toolchain (Git, C/C++, CMake, Python, `ripgrep`, JetBrains Mono), Rootless Podman or Docker Engine, SSH authorized keys, and `~/dotfiles` repository cloning.
- **Web Recipe Studio & Top-500 Static Flathub Index**: Search 500 popular Flathub apps with real icons right in the browser (mobile-optimized handoff with QR & `#r=` copy link), and import into the Desktop App via `goforlinux://` deep links or **Recipes & Share -> Paste from Clipboard**.
- **Disk & Cache Tools + 1-Click USB Capacity Restore**: Manage cached ISOs / `GFLCACHE` bundles and restore any multi-partition boot stick back to a full-capacity `FAT32` or `exFAT` drive inside the dedicated **Disk & Cache Tools** drawer.
- **Supply-Chain Hardening**: Signed catalogs verified via Ed25519 Minisign key rotation ring; first-party Linux To Go releases publish immutable dated snapshots (`togo-YYYY-MM-DD`) alongside `SHA256SUMS.minisig` enforcement (when `GFL_TOGO_MINISIGN_KEY` is configured).

## Command-Line (`gfl`) Examples

```bash
# Browse available editions, scenario bundles, and curated apps
gfl catalog --region global

# Initialize an intent file from a shared recipe URL
gfl init-intent --recipe "https://beingnoability.github.io/GoForLinux/#r=..." --user alex --out intent.json

# Benchmark an external USB SSD and stream a Linux To Go portable workstation
gfl benchmark-disk --disk /dev/sdb --allow-fixed-usb
gfl flash-togo --intent intent.json --disk /dev/sdb --allow-fixed-usb --bundle-packages --yes

# Flash a standard UEFI installer USB, verify integrity, or restore full exFAT/FAT32 capacity
gfl flash-usb --intent intent.json --iso ./ubuntu-26.04.1-desktop-amd64.iso --disk /dev/sdb --yes
gfl verify-usb --disk /dev/sdb
gfl restore-usb --disk /dev/sdb --label USB_DRIVE --yes

# List or remove auto-install profiles on an existing Ventoy drive
gfl ventoy-list --dir /Volumes/Ventoy
gfl ventoy-remove --dir /Volumes/Ventoy --template /gfl/ventoy/ubuntu-26.04-lts-desktop--alex-safe.yaml
```

## Building from Source

Prerequisites: Rust stable toolchain (with `x86_64-unknown-linux-musl` target for the static in-guest `gfl-agent`) and Node.js 22+ (building the Linux desktop GUI also requires `libwebkit2gtk-4.1-dev` and `libayatana-appindicator3-dev`).

```bash
# 1. Build the static musl in-guest provisioning agent embedded by gfl-adapter
rustup target add x86_64-unknown-linux-musl
cargo build --locked -p gfl-agent --profile release-agent --target x86_64-unknown-linux-musl

# 2. Run frontend tests, typecheck, and both Desktop & Web Recipe Studio builds
cd apps/desktop/web && npm ci && npm test && npm run typecheck && npm run build:desktop && npm run build:web

# 3. Run Rust formatting check (both workspaces), Clippy lints, and test suite
cargo fmt --all -- --check
cargo fmt --manifest-path apps/desktop/src-tauri/Cargo.toml --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo clippy --locked --manifest-path apps/desktop/src-tauri/Cargo.toml --all-targets -- -D warnings
CI=true cargo test --locked --workspace
cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml

# 4. Run catalog-derived container E2E (Ubuntu 26.04 + Fedora 45), QEMU Secure Boot & Windows MSVC/Hyper-V gates
./tests/e2e-docker/run-agent-tests.sh
cargo test --locked -p gfl-usb --test qemu_secure_boot -- --ignored --nocapture
./scripts/verify-heavy-kvm.sh --distro ubuntu-26.04-lts-desktop
# On Windows 10/11 (PowerShell):
# .\scripts\verify-windows-hyperv.ps1 -RunLiveCatalog -RunLinuxHyperV
```

For technical architecture and schema references, see [docs/architecture-and-mvp.md](docs/architecture-and-mvp.md), [docs/schemas.md](docs/schemas.md), and [docs/distro-adapters.md](docs/distro-adapters.md).

## Support the Project

GoForLinux is free and open-source software. If it saved you time or helped you switch to Linux smoothly, consider supporting ongoing development and testing:

- **Ko-fi**: [https://ko-fi.com/beingnoability](https://ko-fi.com/beingnoability)
- **Afdian (爱发电)**: [https://afdian.com/a/BeingNoAbility](https://afdian.com/a/BeingNoAbility)

## License

[MIT](LICENSE)
