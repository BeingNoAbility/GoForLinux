# GoForLinux

**English** | **[简体中文](README.zh-CN.md)**

**The Raspberry Pi Imager for PCs** — a Global-First, plain-language desktop workbench (Windows, Linux & macOS native physical USB engine + Online Recipe Workshop + headless CLI) that turns an untouched official Linux ISO into a preconfigured, ready-to-use UEFI desktop installation USB stick, VM seed ISO, or Ventoy bundle.

- **Online Recipe Workshop (No Install Needed)**: [https://beingnoability.github.io/GoForLinux/](https://beingnoability.github.io/GoForLinux/) — browse Official Starter Recipes, customize your software stack on phone or desktop, and share zero-secret `#r=` or `goforlinux://` setup links.
- **Download Windows Desktop App**: [Latest GitHub Release](https://github.com/BeingNoAbility/GoForLinux/releases/latest)

## Which Windows File Should I Download?

| Release Asset | Audience | What It Does |
| :--- | :--- | :--- |
| **`GoForLinux_*_x64-setup.exe`** *(Recommended)* | Everyday Windows 10/11 users & dual-boot newcomers | Full graphical desktop wizard + registers `goforlinux://` 1-click recipe deep-links from browsers |
| **`GoForLinux-portable-x64.exe`** | Portable / zero-install desktop users | Single-file graphical desktop wizard (no installer required; paste `#r=` recipe links directly) |
| **`GoForLinux_*_x64_en-US.msi`** | Enterprise / lab deployment | Standard Windows Installer MSI package for managed workstations |
| **`gfl.exe`** | Sysadmins, lab TAs & CI scripts **only** | Headless command-line engine (no graphical window — run from PowerShell or Windows Terminal) |

> **Windows SmartScreen Note**: If Windows Defender SmartScreen shows *"Windows protected your PC"* on unsigned community builds, verify the SHA-256 hash against `SHA256SUMS.txt` on the Release page, then click **More info -> Run anyway**.

## 3-Step Safe Windows Dual-Boot Quickstart

1. **Prepare Free Space Safely in Windows**:
   - Open Windows Disk Management (`Win + X -> Disk Management` or click **Open Disk Management** inside GoForLinux), right-click your C:/D: partition, choose **Shrink Volume** (60 GB+ recommended), and **leave the freed space as black "Unallocated" space — do NOT create a New Simple Volume or format it**.
   - Disable **Windows Fast Startup** (`powercfg.cpl -> Choose what the power buttons do -> uncheck Turn on fast startup`) so Linux can cleanly access Wi-Fi cards and shared disks.
2. **Pick or Customize Your Recipe & Flash USB**:
   - Launch GoForLinux (or customize a recipe in the [Online Recipe Workshop](https://beingnoability.github.io/GoForLinux/) and click **Copy Recipe & Download Windows App** — the desktop app detects your copied `#r=` recipe on startup).
   - Set your Linux username & password, review the read-only Hardware Pre-Flight card, insert an 8 GB+ USB stick, and click **Flash Preconfigured USB**.
3. **Reboot & Confirm Only the Target Disk**:
   - Scan the on-screen **Offline Boot Cheat-Sheet QR Code** with your phone before rebooting.
   - Boot from USB and select **`GoForLinux: Safe Preconfigured Install ... (Confirm Disk Only)`**:
     - **Ubuntu 26.04 LTS**: select **`Install Ubuntu alongside Windows Boot Manager`**.
     - **Fedora KDE 45**: check **only** your internal SSD and leave Storage Configuration set to **`Automatic`** (automatically claims only your unallocated space without touching Windows).

## Why GoForLinux?

Trying Linux from Windows usually fails at three points:
1. **Distro paralysis** — too many choices, no clear guidance for dual-boot students, developers, or gamers.
2. **Hardware, disk & mirror anxiety** — Intel RST/VMD RAID hiding SSDs, NVIDIA + Secure Boot surprises, dual-boot UTC clock drift, fear of wiping the wrong drive, or watching an installer stall for 30 minutes on a slow mirror.
3. **Post-install friction** — missing NVIDIA/Vulkan drivers, multimedia codecs, Steam/Proton/MangoHud, VS Code & compiler toolchains, HiDPI scaling, or CJK input methods.

GoForLinux solves all three without repacking official ISOs or breaking Secure Boot:
- **Curated dual-distro core** via a clean `DistroAdapter` plugin architecture:
  - **Ubuntu 26.04 LTS Desktop** (`ubuntu-subiquity-v1`, cloud-init NoCloud `autoinstall` with staged `/cdrom/gfl/payload/` secret isolation) — broad hardware compatibility, Microsoft-compatible Secure Boot NVIDIA drivers, fractional Xwayland scaling, and optional Windows-like bottom taskbar.
  - **Fedora KDE Plasma Desktop 45** (`fedora-anaconda-live-v1`, Anaconda Kickstart delivered offline via gzipped SVR4 `newc` cpio `inst.updates=file:///run/initramfs/live/gfl/updates-*.img`) — familiar bottom taskbar & Wayland VRR out of the box, modern Mesa/gaming stack, no Snap, plus chroot-safe kernel `efivars` Secure Boot detection and guided MOK enrollment.
- **Read-only Windows Pre-Flight Hardware & Dual-Boot Scanner**: detects UEFI vs. Legacy BIOS, Secure Boot, NVIDIA/AMD/Intel GPUs, Intel RST/VMD RAID (`iaStorVD`), Windows Fast Startup, BitLocker protection, OEM boot menu hotkeys, and unsupported Linux Wi-Fi chipsets (e.g. MediaTek MT7902) in `< 5 ms` with zero UAC elevation and zero writes to host Windows partitions.
- **Safe by default**: every step is automated *except* disk selection (`interactive_storage`), with a Live Desktop entry preserved; opt-in `full_wipe_unattended` mode enforces a hardware single-internal-disk guard (automatically falling back to interactive disk confirmation if multiple internal drives are present) and automatically corrects Windows dual-boot RTC clock drift (`timedatectl set-local-rtc 1`).
- **Adaptive `< 4 GiB` / `>= 4 GiB` raw streaming USB engine + 1-click USB restore**:
  - Automatically streams GPT + single FAT32 (`GOFORLINUX`) when all ISO files are `< 4 GiB`, or GPT + `96 MiB` FAT32 ESP (`GFLBOOT`) + pure-Rust streaming ISO 9660 Level 3 multi-extent + Rock Ridge (`GOFORLINUX`) when any file is `>= 4 GiB` — keeping Microsoft-signed `shimx64.efi`/`grubx64.efi` byte-for-byte intact.
  - Native cross-platform physical USB flashing & 1-click **Restore USB to Full Capacity (`FAT32` `<= 32,000 MiB` / pure-Rust `exFAT` `> 32,000 MiB`)** across **Windows** (`\\.\PhysicalDriveN` aligned raw streaming), **Linux** (Fail-Closed `/proc/self/mountinfo` + `/sys/class/block/*/slaves` LVM/LUKS/Live-USB root guard + `UDisks2` Polkit `OwnedFd` / `BLKRRPART`), and **macOS** (`diskutil -plist` + `APFSPhysicalStores` Fail-Closed boot guard + `/dev/rdiskN`).
- **Non-blocking First-Boot & Built-in Post-Install Helpers**:
  - `gfl-firstboot.service` installs Flatpak apps in the background *after* network bring-up without blocking `display-manager.service`, syncs localized desktop shortcuts (including `~/桌面`), and warns cleanly if Secure Boot MOK enrollment is pending.
  - Pre-installs **`gfl-doctor`** (`gfl-doctor --json` health verification) and **`gfl-ntfs-steam-helper`** (safe non-root ext4/btrfs `compatdata` + `shadercache` symlinking so Linux Steam can run Windows NTFS `SteamLibrary` games without Proton corruption).
- **Zero-Secret Recipes (`.gfl.json` / `#r=` / `goforlinux://`) & Minisign Catalog**:
  - Shareable recipes strip all passwords, Wi-Fi PSKs, proxy credentials, and SSH keys, and unconditionally clamp disk safety back to `interactive_storage`.
  - Remote catalog updates verify against a compile-time 2-key Ed25519 Minisign rotation ring (`catalog.v1.json.minisig`) with monotonic RFC 3339 rollback protection.

## Repository Layout

```text
├── apps/
│   └── desktop/
│       ├── src-tauri/               # Tauri v2 Rust backend, single-instance deep-link & Named Pipe UAC helper
│       └── web/                     # React 19 + TypeScript + Tailwind v4 5-module workbench & Web Recipe Workshop
├── catalog/
│   ├── catalog.v1.json              # Signed, hot-updatable distro/mirror/app metadata
│   └── catalog.v1.json.minisig      # Minisign Ed25519 signature verified by compile-time key ring
├── crates/
│   ├── gfl-schema/                  # UserIntent, RemoteCatalog, GflRecipe, validation & SHA-512 crypt
│   ├── gfl-mirror/                  # Geo-aware concurrent mirror speedtest & fallback chains
│   ├── gfl-catalog/                 # 2-key Minisign catalog loader & Flathub v2 API client
│   ├── gfl-download/                # Resumable multi-mirror ISO downloader + official SHA-256 check
│   ├── gfl-adapter/                 # Ubuntu Subiquity & Fedora Anaconda Live adapters + provisioning scripts
│   ├── gfl-usb/                     # Pure-Rust ISO 9660 reader/Level-3 writer, FAT32 & aligned raw USB
│   ├── gfl-platform-win/            # Windows/Linux/macOS physical USB engine & host pre-flight scanner
│   ├── gfl-cli/                     # Headless CLI (`gfl`) driving the full core engine
│   └── gfl-testkit/                 # Local programmable HTTP mock server for deterministic tests
├── docs/                            # Architecture blueprint, schemas & distro adapter specs
├── .github/workflows/               # Cross-platform CI, Pages deployment, daily catalog & Windows release
└── tests/
    ├── fixtures/                    # Reference intents (Ubuntu/Fedora × global/cn × safe/wipe)
    └── e2e-qemu/run.sh              # QEMU + KVM + OVMF (Microsoft Secure Boot) E2E runner
```

## Developer & CLI Quick Start

### 1. Web Recipe Workshop & Desktop Workbench (`apps/desktop`)

```bash
cd apps/desktop/web
npm install
npm run dev          # Interactive Online Recipe Workshop on http://localhost:1420

# Run frontend unit tests, TypeScript check & production build:
npm test && npm run typecheck && npm run build

# Build native Windows desktop installer (on Windows with Rust + Node 22):
cd .. && npx @tauri-apps/cli build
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

# Materialize a deployable UserIntent from a shared #r= / goforlinux:// / .gfl.json recipe (great for labs!)
cargo run -p gfl-cli -- init-intent \
  --recipe "https://beingnoability.github.io/GoForLinux/#r=..." \
  --user student01 \
  --ssh-key-file ~/.ssh/id_ed25519.pub \
  --enable-sshd \
  --out /tmp/lab-intent.json

# Export a secret-free shareable setup recipe (.gfl.json or #r=<base64url>)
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
cd apps/desktop/web && npm test && npm run typecheck && npm run build
```

See [docs/architecture-and-mvp.md](docs/architecture-and-mvp.md), [docs/schemas.md](docs/schemas.md), and [docs/distro-adapters.md](docs/distro-adapters.md) for full technical specifications.

## License

[MIT](LICENSE)

### v0.3 Highlights — Zero-Wait Offline `GFLCACHE`, Bazzite (`fedora-atomic-v1`), Sandboxed `~/dotfiles` & 4-Language UI
- **Zero-Wait `GFLCACHE` Offline App & Flatpak Sideloading (`--bundle-packages` / `gfl prefetch-packages`)**: Pure-Rust GVariant + OSTree `indexed-deltas` static-delta fetcher pre-downloads Flathub apps, runtimes, GL drivers, and direct `.deb`/`.rpm` vendor installers onto a dedicated `GFLCACHE` FAT32 GPT partition (or `<ventoy_root>/gfl/cache/`). Everything installs **100% offline during OS setup** (`curtin in-target` / Anaconda `%post`), so your desktop is completely ready at `T=0s` on first login with zero download progress bars.
- **Bazzite (Fedora Atomic) `fedora-atomic-v1` Adapter (`bazzite-kde` & `bazzite-nvidia`)**: Official immutable `bootc`/OSTree gaming desktops with Steam, Proton, MangoHud, GameMode, codecs, and AMD/Intel or NVIDIA Open RTX drivers pre-baked in the OCI image, zero `dnf` calls, preserved Titanoboa `%pre`/`ostreecontainer` hooks, and writable `/usr/local/share/...` receipts.
- **Sandboxed Zero-Hook Read-Only `~/dotfiles` (`--dotfiles-repo`)**: Optional public `https://` Git repository cloned unprivileged to `~/dotfiles` with `core.hooksPath=/dev/null`, `--no-recurse-submodules`, `protocol.https.allow=always`, and `GIT_LFS_SKIP_SMUDGE=1` (stripped by default when importing external `#r=` / `.gfl.json` recipes unless explicitly opted in).
- **4-Language UI (`en`, `zh-CN`, `ja-JP`, `ko-KR`)**: Full English, Simplified Chinese, Japanese, and Korean localization across the Desktop Workbench, Online Recipe Workshop, and offline QR boot cards.
