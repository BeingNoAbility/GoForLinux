<p align="center">
  <img src="docs/images/logo.svg" width="108" height="108" alt="GoForLinux Logo" />
</p>

<h1 align="center">GoForLinux</h1>

<p align="center">
  <strong>English</strong> | <a href="README.zh-CN.md"><strong>简体中文</strong></a>
</p>

Want to switch to Linux without spending hours setting up graphics drivers, input methods, app stores, mirrors, and desktop tweaks after installation?  
**GoForLinux** lets you choose your desktop look, apps, drivers, account, and Wi-Fi *before* creating your bootable drive — so your Ubuntu desktop is ready to use on first boot.

- 🌐 **Try Online (No Install)**: [https://beingnoability.github.io/GoForLinux/](https://beingnoability.github.io/GoForLinux/) — customize your look and apps in the browser, then share a link or open it directly in the Desktop App.
- ⬇️ **Download Desktop App**: [GitHub Releases](https://github.com/BeingNoAbility/GoForLinux/releases) (Windows, macOS & Linux)

![GoForLinux Step 1: Mode selection and live GNOME 50 desktop preview](docs/images/en-step1-system.png)

---

## What You Can Build

### 1. Ready-to-Use Ubuntu 26.04 LTS Installer USB
- **Live Desktop Preview**: Pick a Windows-like taskbar, macOS-like floating dock, or classic Ubuntu layout, customize light/dark mode, accent colors, built-in wallpapers, and terminal palettes — and see changes live before flashing.
- **Drivers, Input Methods & Apps Ready**: Pre-select GPU drivers (NVIDIA / AMD / Intel with Secure Boot support), CJK input methods (Pinyin, Shuangpin, Rime, Mozc, Hangul), nearby download mirrors, and everyday apps (Firefox, Chrome, VS Code, Steam, VLC, Obsidian, Flathub). Turn on **Offline Bundle** to install everything without internet.
- **Dual-Boot Friendly**: Keeps your existing Windows partitions safe by default (pausing at disk selection for your confirmation) and checks Fast Startup, boot partition space, BitLocker, and Intel VMD before you begin.

### 2. Portable Ubuntu on an External SSD (Linux To Go)
- Turn any **64 GB+ external USB SSD** (128 GB+ recommended) into a persistent Ubuntu 26.04 LTS system you can carry in your pocket.
- Plug into any UEFI x86_64 PC to boot your own desktop and apps **without changing the host PC's Windows installation or data**.
- Includes a cross-OS **Shared Files** partition so you can easily transfer files on Windows, macOS, and Linux.

### 3. Flash Any Linux Distro (Raw ISO)
- Already downloaded Fedora, Arch, Debian, or another Linux ISO? Write it directly to a USB drive with automatic integrity verification.
- Includes built-in **Verify USB Drive** and **1-Click Restore USB Capacity** tools so you can turn installer sticks back into everyday storage drives anytime.

---

## Screenshots

| Dark Mode & GNOME 50 Personalization | Starter App Packs & Flathub Search |
| :---: | :---: |
| ![Dark mode and desktop personalization](docs/images/en-step1-dark.png) | ![Starter app packs and curated software](docs/images/en-step2-apps.png) |

<p align="center">
  <img src="docs/images/en-step4-l2g.png" alt="Linux To Go live external SSD space allocation preview" />
</p>

---

## How It Works (4 Simple Steps)

1. **Choose Mode & Look**: Pick Installer USB, Portable Linux To Go, or Raw ISO, and customize your desktop style with instant visual preview.
2. **Select Features & Apps**: Choose drivers, input methods, gaming/dev tools, and apps — optionally bundle everything for offline installation.
3. **Set Account & Wi-Fi**: Pre-fill your login account and Wi-Fi (with 1-click import on Windows); credentials are encrypted locally onto your drive.
4. **Preflight Check & Create**: Review host compatibility and target drive details, click create, and optionally scan the boot hotkey cheat-sheet on your phone.

---

## Downloads & Installation

| Platform | Recommended Asset | Notes |
| :--- | :--- | :--- |
| **Windows 10 / 11 (x64)** | `GoForLinux-setup-x64.exe` *(Recommended)* | Standard desktop installer; supports opening `goforlinux://` links from the Web Studio |
| **Windows 10 / 11 (x64)** | `GoForLinux-portable-x64.zip` / `GoForLinux-x64.msi` | Portable archive (extract all and run `GoForLinux-portable-x64.exe`) / Enterprise MSI |
| **macOS (Apple Silicon)** | `GoForLinux-macos-arm64.dmg` | Native ARM64 app for creating bootable drives for x86_64 PCs |
| **Linux (x86_64)** | `GoForLinux-linux-amd64.deb` / `GoForLinux-linux-x86_64.rpm` / `GoForLinux-portable-linux-x86_64.tar.gz` | Native packages for Debian / Ubuntu / Fedora, or portable tarball for other distros |
| **Command-Line (`gfl`)** | `gfl.exe` / `gfl-macos-arm64` / `gfl-linux-x86_64` | Single-binary headless CLI for scripting and lab automation |

**First-Run Notes**:
- **Windows**: If Windows Defender SmartScreen prompts on first launch, click **More info -> Run anyway**. The app runs with standard user permissions and only prompts for administrator elevation when writing to a physical drive or modifying boot settings.
- **macOS**: Drag `GoForLinux` into **Applications**. On ad-hoc signed community builds, run `xattr -cr /Applications/GoForLinux.app` once in Terminal.

---

## Technical Details & Developer Guide (Collapsed)

<details>
<summary><strong>🔧 Architecture & Security Design Details (Click to expand)</strong></summary>

### 1. Ubuntu 26.04 LTS (Clean Flatpak Edition) GPT 3-Partition Layout
- **Partition 1 (`96 MiB` `EF00` FAT32, `LABEL=CIDATA`)**: Paired Ubuntu 26.04 APT `shimx64.efi` + `mmx64.efi` + `grubx64.efi` (Microsoft UEFI CA signed, Secure Boot verified), dynamic `grub.cfg`, declarative Subiquity `user-data`, encrypted `secrets.age` (`GFLSEC01`), and static musl `gfl-agent`.
- **Partition 2 (Exact ISO Size)**: Untouched byte-for-byte official `ubuntu-26.04.1-desktop-amd64.iso`, preserving upstream signatures and layout intact.
- **Partition 3 (`exFAT`, `LABEL=GFL_VAULT`)**: Optional offline SquashFS 4.0 vaults (`apt-local.sqfs` + `flatpak-repo.sqfs`) built from OpenPGP-verified Ubuntu / Microsoft / Google / Flathub packages, SHA-256 pinned in `plan-meta.json`.
- **Clean Flatpak Desktop**: Pins Flatpak Firefox + GNOME Software (`gnome-software-plugin-flatpak` with `gnome-software-plugin-snap` APT-pinned to `-1`), configures MIME/default browser routing, and enables Wayland + XWayland fractional scaling without breaking core `snapd` metadata.

### 2. Linux To Go Zero-Golden-Image GPT-4 Portable Architecture
- **Pre-Partitioned Layout (`>= 64 GiB` external SSD)**: `P1` (`512 MiB` `EF00` FAT32 `CIDATA`, permanent `/boot/efi`) + `P2` (untouched official ISO, permanent Offline Rescue) + `P3` (cross-OS `exFAT` `GFL_VAULT`, sole drive letter visible on Windows) + `P4` (`GFL_ROOT` persistent ext4 root, materialized offline on first boot in ~2–4 minutes via `gfl-agent materialize-togo` using RAM-backed EFI staging and a single atomic `grub.cfg` pivot).
- **Host Isolation & Roaming**: Boot-time `gfl-agent isolate-host` hides internal host disks (including BitLocker / LVM / RAID) and disables USB autosuspend for the portable drive; `dpkg-divert` `grub-multi-install` enforces `--no-nvram`, atomically syncs `EFI/BOOT/grubx64.efi`, and strips `fbx64.efi` / `BOOTX64.CSV` across future `apt upgrade` runs; universal `dracut` (`hostonly="no"`), ZRAM (`zstd`), optional Canonical pre-signed `nvidia-driver-595-open` (RTX 20+), and interactive GRUB Offline Rescue (`Type RESET`, preserving `P3` user files).

### 3. Privilege Isolation, Credential Sealing & Supply-Chain Integrity
- **Least Privilege**: The GUI runs unprivileged (`asInvoker` on Windows) and delegates only 9 explicit privileged primitives to `gfl-helper` via UAC / Polkit / macOS elevation.
- **Encrypted `secrets.age` + Self-Destructing PAM Unlock**: Login passwords use Ubuntu 26.04 native `yescrypt`; Wi-Fi PSKs and target proxy credentials are sealed via `GFLSEC01` (Argon2id 64 MiB + ChaCha20-Poly1305) using the user's login passphrase. On first GDM login, `gfl-agent pam-unlock` decrypts in `mlock`ed memory, writes `0600` NetworkManager and `apt_auth.conf(5)` split proxy files (upgrading `socks5://` to `socks5h://`), shreds `secrets.age`, and removes the PAM hook.
- **Supply Chain & Media Verification**: Ed25519 Minisign dual-key rotation catalog signing with `expires_at` anti-freeze verification; pinned OpenPGP fingerprints with RFC 4880/9580 `0x19` signing-subkey binding; release `SHA256SUMS.txt` and GitHub SLSA Build Provenance (`gh attestation verify <file> --repo BeingNoAbility/GoForLinux`); fake-capacity USB wrap-around probe, 4K-aligned cache-bypassed SHA-256 read-back verification, and Windows Restart Manager lock diagnostics.

Technical docs: [Architecture](docs/architecture-and-mvp.md) · [Schemas](docs/schemas.md) · [Distro Adapters](docs/distro-adapters.md) · [Verification](docs/verification.md)

</details>

<details>
<summary><strong>💻 Command-Line (<code>gfl</code>) &amp; Building from Source (Click to expand)</strong></summary>

### Command-Line (`gfl`) Examples

```bash
# Inspect catalog editions, starter packs, and curated apps
gfl catalog --region cn

# Initialize an intent JSON from a shared #r= recipe link
gfl init-intent --recipe "https://beingnoability.github.io/GoForLinux/#r=..." --user alex --out intent.json

# Generate CIDATA payload (pass --secrets-passphrase-file when Wi-Fi or target proxy is configured)
gfl generate --intent intent.json --out ./payload-out --secrets-passphrase-file ./passphrase.txt

# Build a GPT 3-Partition virtual UEFI USB image (.img) or VM cloud-init seed ISO
gfl build-virtual-usb --intent intent.json --iso ./ubuntu-26.04.1-desktop-amd64.iso --out ./ubuntu-usb.img --secrets-passphrase-file ./passphrase.txt
gfl export-vm --intent intent.json --out ./seed.iso --secrets-passphrase-file ./passphrase.txt

# Flash a pre-configured UEFI USB, verify integrity, or restore full exFAT/FAT32 capacity
gfl flash-usb --intent intent.json --iso ./ubuntu-26.04.1-desktop-amd64.iso --disk /dev/sdb --secrets-passphrase-file ./passphrase.txt --yes
gfl verify-usb --disk /dev/sdb
gfl restore-usb --disk /dev/sdb --label USB_DRIVE --yes
```

### Building from Source

Prerequisites: Rust stable toolchain (with `x86_64-unknown-linux-musl` target) and Node.js 24+ (Linux GUI builds also require `libwebkit2gtk-4.1-dev` and `libayatana-appindicator3-dev`).

```bash
# 1. Build static musl gfl-agent FIRST (embedded by gfl-adapter)
rustup target add x86_64-unknown-linux-musl
cargo build --locked -p gfl-agent --profile release-agent --target x86_64-unknown-linux-musl

# 2. Run frontend tests, typecheck, Desktop & Web builds, and Playwright + axe-core WCAG 2.1 AA audit
cd apps/desktop/web && npm ci && npm run typecheck && npm test && npm run build:desktop && npm run build:web
cd ../../.. && node scripts/verify-ui-playwright.mjs

# 3. Materialize Tauri icons, check code hygiene, formatting, Clippy, and Rust + Tauri test suites
node apps/desktop/scripts/ensure-icons.mjs
python3 scripts/check-code-hygiene.py
cargo fmt --all -- --check
cargo fmt --manifest-path apps/desktop/src-tauri/Cargo.toml --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo clippy --locked --manifest-path apps/desktop/src-tauri/Cargo.toml --all-targets -- -D warnings
CI=true cargo test --locked --workspace
cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml

# 4. Run L0 static contracts, L1 Ubuntu 26.04 container E2E, QEMU OVMF Secure Boot, or Windows Hyper-V gate
cargo build --locked -p gfl-cli
python3 scripts/verify-upstream-contracts.py generated --gfl target/debug/gfl
./tests/e2e-docker/run-agent-tests.sh
cargo test --locked -p gfl-usb --test qemu_secure_boot -- --ignored --nocapture
# On Windows 10/11 (PowerShell):
# .\scripts\verify-windows-hyperv.ps1 -RunLiveCatalog -RunLinuxHyperV
```

</details>

---

## Support the Project

GoForLinux is free and open-source software. If it saved you time or helped you switch to Linux smoothly, consider supporting ongoing development and testing:

- **Ko-fi**: [https://ko-fi.com/beingnoability](https://ko-fi.com/beingnoability)
- **Afdian (爱发电)**: [https://afdian.com/a/BeingNoAbility](https://afdian.com/a/BeingNoAbility)

## License

[MIT](LICENSE)
