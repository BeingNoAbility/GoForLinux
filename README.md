# GoForLinux

**English** | **[简体中文](README.zh-CN.md)**

GoForLinux is a cross-platform Linux boot media and portable system workbench available on Windows, macOS, Linux, the [Online Recipe Workshop](https://beingnoability.github.io/GoForLinux/), and the `gfl` CLI. Pick your Linux edition, language, input method, graphics drivers, Wi-Fi, fast regional mirrors, and desktop apps in plain language — then create either a **Pre-Configured UEFI Installer USB** or a plug-and-boot **`Linux To Go` Portable SSD**.

- **Online Recipe Studio**: [https://beingnoability.github.io/GoForLinux/](https://beingnoability.github.io/GoForLinux/) — customize a Linux setup in your browser (zero secrets collected), share a `#r=` recipe link or QR code, and open it in the Desktop App with one click.
- **Download Desktop App & CLI**: [Latest GitHub Release](https://github.com/BeingNoAbility/GoForLinux/releases/latest) (Windows x64, macOS Apple Silicon, and Linux x86_64)

## Three Ways to Use GoForLinux

1. **Pre-Configured UEFI Installer USB (PC Install & Dual-Boot)**
   Turns an official Linux ISO into a UEFI Secure Boot-compatible installer USB. Language, account, Wi-Fi, fast regional mirrors, GPU drivers, codecs, input methods, and selected apps are configured automatically; during installation, the installer pauses at disk selection so you choose the target drive or free partition.
2. **`Linux To Go` Portable SSD (Run Full Linux from an External USB SSD)**
   Streams a complete, persistent Linux desktop directly onto a 32 GB+ USB 3.2 SSD or NVMe Portable SSD. Boot on any x86_64 PC from the UEFI Boot Menu with your files, apps, and workspace stored on the external drive — without repartitioning the computer.
3. **Ventoy Multi-Recipe Drives & Virtual Machine Seeds**
   Add one or more named auto-install setups onto an existing Ventoy USB drive without reformatting (multiple profiles can share a single official ISO), or export a lightweight ~1 MiB `CIDATA` / `OEMDRV` VM seed ISO or virtual `.img` disk.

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

1. **Connect a Fast USB SSD**: Plug in a **32 GB+** (128 GB – 1 TB recommended) USB 3.2 SSD flash drive or NVMe Portable SSD enclosure. For external SSD enclosures, enable **Show external USB SSDs / HDDs** below the drive list.
2. **Customize & Check Drive Speed**: Choose your Linux edition, set your username and password, and pick your apps. In **Media & Flash**, select **`Linux To Go (Portable SSD Workstation)`** and run the 1-second `4K` random-write check (`>= 5.0 MB/s` ensures responsive desktop performance).
3. **Flash & Boot Anywhere**: Click **Stream Linux To Go Portable SSD**. When finished, plug the drive into a USB 3.2 or Thunderbolt port on any x86_64 PC and select it from the UEFI Boot Menu. On first boot, the system automatically expands to fill your full SSD capacity and applies your account, Wi-Fi, and bundled apps.

### Option B: Dual-Boot Alongside Windows

1. **Free Up Space in Windows**:
   - Open Windows **Disk Management** (`diskmgmt.msc`), right-click a partition with spare room, and choose **Shrink Volume** (60 GB+ recommended). Leave the freed region as black **Unallocated** space without creating a new volume or formatting it.
   - Open **Power Options** (`powercfg.cpl` -> *Choose what the power buttons do*) and uncheck **Turn on fast startup**.
2. **Configure & Flash USB**: Launch GoForLinux (or import a `#r=` link from the [Online Recipe Workshop](https://beingnoability.github.io/GoForLinux/)), set your Linux username and password, insert an 8 GB+ USB stick, and click **Create Pre-Configured Boot Media**. Partition headers and boot files are verified automatically before finishing.
3. **Scan the Boot-Key Card & Reboot**: Select your PC brand on the completion screen (ASUS, Lenovo, ThinkPad, Dell, HP, Acer, MSI, Gigabyte) and scan the QR cheat-sheet with your phone for boot-menu hotkeys and BIOS storage tips. Reboot from USB into **`GoForLinux: Safe Preconfigured Install`** and select your free space.

## Key Capabilities

- **Regional Mirror Speedtest & Offline App Pre-Bundling (`GFLCACHE`)**: Probes ISO, system package, RPM Fusion, and Flathub mirrors concurrently for your region (Global, Mainland China, Japan, Korea). Enabling **Offline App Pre-Bundling (`GFLCACHE`)** downloads your selected Flatpaks and native `.deb`/`.rpm` packages onto the USB drive ahead of time so installation completes offline.
- **Desktop Comfort, Graphics & PC Gaming**: Configures NVIDIA/AMD drivers, MP4/H.264/HEVC codecs, Wayland fractional scaling, Variable Refresh Rate (VRR), 32-bit Vulkan, GameMode, and MangoHud. Includes `gfl-ntfs-steam-helper` for linking existing Windows NTFS `SteamLibrary` folders cleanly under Steam Proton.
- **Input Methods & Developer Tooling**: Optional Pinyin, Japanese Mozc, and Korean Hangul input methods with crisp CJK font rendering; optional compiler toolchain (Git, C/C++, CMake, Python, `ripgrep`, JetBrains Mono), Rootless Podman or Docker Engine, SSH authorized keys, and `~/dotfiles` repository cloning.
- **Shareable Setup Recipes & 1-Click USB Capacity Restore**: Export your distro and app selection as a compact `#r=` URL, `goforlinux://` app link, or `.gfl.json` file for friends, students, or teammates. Whenever you want your USB stick back for everyday storage, click **Restore Full Capacity** to reformat it as a single `FAT32` or `exFAT` drive.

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
cargo build -p gfl-agent --profile release-agent --target x86_64-unknown-linux-musl

# 2. Run frontend tests, typecheck, and both Desktop & Web Recipe Studio builds
cd apps/desktop/web && npm install && npm test && npm run typecheck && npm run build:desktop && npm run build:web

# 3. Run Rust formatting check, Clippy lints, and workspace test suite
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

For technical architecture and schema references, see [docs/architecture-and-mvp.md](docs/architecture-and-mvp.md), [docs/schemas.md](docs/schemas.md), and [docs/distro-adapters.md](docs/distro-adapters.md).

## License

[MIT](LICENSE)
