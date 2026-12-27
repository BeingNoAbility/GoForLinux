# GoForLinux

**English** | **[简体中文](README.zh-CN.md)**

GoForLinux is a cross-platform Linux boot media studio available on Windows, macOS, Linux, the [Online Recipe Studio](https://beingnoability.github.io/GoForLinux/), and the `gfl` CLI. Pick your desktop experience, language, input method, graphics drivers, Wi-Fi, fast regional mirrors, and Flatpak/DEB apps in 4 clear steps — then build a **Pre-Configured Ubuntu 26.04 LTS UEFI Installer USB**, a **Zero-Golden-Image Portable Linux To Go SSD** (zero touches to host Windows disks, BIOS NVRAM, or BitLocker), or flash any local Linux ISO directly.

- **Online Recipe Studio**: [https://beingnoability.github.io/GoForLinux/](https://beingnoability.github.io/GoForLinux/) — customize a Linux setup in your browser (zero secrets collected), share a `#r=` recipe link, and open it in the Desktop App with one click.
- **Download Desktop App & CLI**: [Latest GitHub Release](https://github.com/BeingNoAbility/GoForLinux/releases/latest) (Windows x64, macOS Apple Silicon, and Linux x86_64)

## Architecture & Media Modes (v2 Clean Core)

### Tier 1 — Flagship Experience: Ubuntu 26.04 LTS (Clean Flatpak Edition)
- **GPT 3-Partition Raw ISO Layout (Secure Boot Verified)**:
  - **Partition 1 (`96 MiB` `EF00` FAT32, `LABEL=CIDATA`)**: Paired Ubuntu 26.04 APT `shimx64.efi` + `mmx64.efi` + `grubx64.efi` (Microsoft UEFI CA signed), dynamic `grub.cfg`, declarative Subiquity `user-data`, zero-plaintext encrypted `secrets.age` (`GFLSEC01`), and static musl `gfl-agent`.
  - **Partition 2 (Exact ISO Size)**: 100% untouched byte-for-byte official `ubuntu-26.04.1-desktop-amd64.iso` (zero repacking or signature breakage).
  - **Partition 3 (`exFAT`, `LABEL=GFL_VAULT`)**: Optional offline SquashFS 4.0 vaults (`apt-local.sqfs` + `flatpak-repo.sqfs`) built from OpenPGP-verified Ubuntu/vendor APT packages and Flathub OSTree static deltas, SHA-256 pinned in `plan-meta.json`.
- **Zero-Snap Clean Flatpak UX**: Ships Flatpak Firefox + GNOME Software (`gnome-software-plugin-flatpak` with `gnome-software-plugin-snap` APT-pinned to `-1`), routes default browser/MIME associations cleanly, hides Snap store icons, and enables Wayland + native XWayland fractional scaling without breaking core `snapd` metadata.
- **Native GNOME 50 Personalization & Live Visual Preview**: Pre-configure Light/Dark mode, Night Light, all 10 native GNOME 50 / `Yaru-*` accents, 6 curated built-in Ubuntu 26.04 wallpapers (0 B extra on USB), 3 native `ubuntu-dock` layouts (Windows / macOS / Classic Ubuntu), explicit default browser, touchpad/clock/CapsLock ergonomics, IBus Pinyin/Shuangpin/Rime, Bash/Zsh/Fish, monospace fonts, and 8 Ptyxis 50.1 built-in palettes with a secret-free live visual preview card & 1-click `#r=` shareable persona presets.
- **Safe-by-Default Dual-Boot**: Keeps Windows intact by default (`interactive-sections: [storage]`). Includes **Dual-Boot & Hardware Preflight Doctor** (Windows Fast Startup 1-click toggle, ESP free space `< 30 MiB` blocker / `< 40 MiB` warning, UEFI boot order repair, Intel RST/VMD & BitLocker checks, and per-disk unallocated space scan).
- **Linux To Go (Zero-Golden-Image Portable Ubuntu 26.04 LTS SSD)**:
  - **Pre-Partitioned GPT-4 Layout (`>= 64 GiB` external SSD)**: `P1` (`512 MiB` `EF00` FAT32 `CIDATA`, permanent `/boot/efi`) + `P2` (untouched official ISO, permanent Offline Rescue) + `P3` (Windows/macOS/Linux shared `exFAT` `GFL_VAULT`, sole drive letter visible on Windows) + `P4` (`GFL_ROOT` ext4 persistent OS, materialized unattended offline in ~2–4 min on first boot via `gfl-agent materialize-togo` with 64 MiB RAM-backed EFI staging and a single atomic `grub.cfg` pivot).
  - **6-Layer Host Isolation & Roaming**: Dynamic boot-time `gfl-agent isolate-host` hides all internal host disks (including NVMe/BitLocker/LVM/RAID) and disables USB autosuspend; `dpkg-divert` `grub-multi-install` enforces `--no-nvram`, lockstep-syncs `EFI/BOOT/grubx64.efi`, and strips `fbx64.efi`/`BOOTX64.CSV` across every future `apt upgrade`; universal `dracut` (`hostonly="no"`), ZRAM (`zstd`), optional pre-signed `nvidia-driver-595-open` (RTX 20+, zero DKMS/MOK), and interactive GRUB Offline Rescue (`Type RESET`, never touches `P3` user files).

### Tier 2 — Raw ISO Pass-Through & Virtualization Outputs
- **Raw ISO Pass-Through (Any Linux Distro)**: Write any local Linux ISO byte-for-byte onto a verified USB drive with fake-capacity detection and 100% 4K-aligned read-back SHA-256 verification.
- **Virtual UEFI Disk Image (`.img`) & VM Seed ISO (`.iso`)**: Export a complete GPT 3-Partition virtual USB disk or lightweight `CIDATA` cloud-init seed ISO for Hyper-V, QEMU/KVM, or VirtualBox testing.

## Downloads & Installation

| Platform | Release Asset | Notes |
| :--- | :--- | :--- |
| **Windows 10 / 11 (x64)** | `GoForLinux-setup-x64.exe` *(Recommended)* | Desktop installer (bundles isolated `gfl-helper.exe`); registers `goforlinux://` one-click recipe links |
| **Windows 10 / 11 (x64)** | `GoForLinux-portable-x64.exe` + `gfl-helper.exe` / `GoForLinux-x64.msi` | Portable GUI (keep `gfl-helper.exe` beside it) / Enterprise MSI installer |
| **macOS (Apple Silicon)** | `GoForLinux-macos-arm64.dmg` | Native ARM64 app (bundles `gfl-helper` inside `GoForLinux.app`) for creating x86_64 PC UEFI installers |
| **Linux (x86_64)** | `GoForLinux-linux-amd64.deb` / `GoForLinux-linux-x86_64.rpm` | Native desktop packages installing `/usr/libexec/gfl-helper` + Polkit authorization policy |
| **Command-Line (`gfl`)** | `gfl.exe` / `gfl-macos-arm64` / `gfl-linux-x86_64` | Single-binary headless CLI for lab automation, sysadmins, and CI scripts |

First-run notes:
- **Windows**: If Windows Defender SmartScreen prompts on first launch, click **More info -> Run anyway**. The GUI runs unprivileged (`asInvoker`) and launches the isolated 7-primitive `gfl-helper.exe` via UAC only when writing to a physical USB drive or toggling Fast Startup / UEFI boot order.
- **macOS**: Drag `GoForLinux` into `Applications`. On ad-hoc signed community builds, run `xattr -cr /Applications/GoForLinux.app` once in Terminal.
- **Checksum Verification**: Releases include `SHA256SUMS.txt` and GitHub SLSA Build Provenance attestations (`gh attestation verify <file> --repo BeingNoAbility/GoForLinux`).

## Key Security & Engineering Guarantees

- **Zero-Plaintext `secrets.age` + Self-Destructing PAM Unlock**: Passwords use Ubuntu 26.04 native `yescrypt` (`$y$j9T$...`), and Wi-Fi PSKs / target proxy credentials are sealed with `GFLSEC01` (Argon2id 64 MiB + ChaCha20-Poly1305) using the user's login passphrase — fail-closed, never stored in plaintext on the USB stick. On first GDM login, `gfl-agent pam-unlock` decrypts in `mlock`ed memory, writes `0600` NetworkManager, `apt_auth.conf(5)` split APT proxy (`0644` + `0600 _apt:root`), and user-scoped proxy configs (`socks5h://` to prevent DNS leaks), shreds `secrets.age`, and removes the PAM hook.
- **Cryptographic Supply Chain**: Signed catalog (`Ed25519` Minisign key rotation ring with `expires_at` anti-freeze check), pinned OpenPGP fingerprints (with RFC 4880/9580 `0x19` signing-subkey binding verification) for Ubuntu Archive (`-security`/`-updates`/base), Microsoft, Google, and Flathub, paired EFI `.deb` extraction, and SHA-256 pinned `GFL_VAULT` SquashFS mounting.
- **Honest Software Availability Badges**: Every app shows whether it installs offline (`APT`, `Signed Repo`, `Flatpak`), installs online after first boot (`Online After First Boot · 32-bit APT` for Steam `i386`), or opens an official online guide (`Online Guided Link`) — zero unsigned downloads or hidden fallbacks.
- **Fake-Capacity USB Probe & Windows Lock Diagnostics**: Probes removable USB drives against decimal & power-of-2 GiB fake-capacity wrap-around before writing, runs 4K-aligned cache-bypassed read-back verification, and identifies locking processes via Windows Restart Manager on access errors.
- **Zero-Secret Offline QR Boot Cheat-Sheet & 1-Click USB Capacity Restore**: Generates an offline QR card with OEM boot hotkeys (ASUS, Lenovo, Dell, HP, Acer, MSI) and restores any bootable USB stick back to a full-capacity `FAT32`/`exFAT` drive inside **Disk & Cache Tools**.

## Command-Line (`gfl`) Examples

```bash
# Inspect catalog editions, starter bundles, and curated apps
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

## Building from Source

Prerequisites: Rust stable toolchain (with `x86_64-unknown-linux-musl` target for static in-guest `gfl-agent`) and Node.js 24+ (building the Linux desktop GUI also requires `libwebkit2gtk-4.1-dev` and `libayatana-appindicator3-dev`).

```bash
# 1. Build static musl gfl-agent FIRST (embedded by gfl-adapter)
rustup target add x86_64-unknown-linux-musl
cargo build --locked -p gfl-agent --profile release-agent --target x86_64-unknown-linux-musl

# 2. Run frontend tests, typecheck, Desktop & Web Recipe Studio builds, and Playwright + axe-core WCAG 2.1 AA audit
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

# 4. Run L0 static contracts, L1 Ubuntu 26.04 container E2E, QEMU OVMF Secure Boot, or Windows MSVC + Hyper-V gate
cargo build --locked -p gfl-cli
python3 scripts/verify-upstream-contracts.py generated --gfl target/debug/gfl
./tests/e2e-docker/run-agent-tests.sh
cargo test --locked -p gfl-usb --test qemu_secure_boot -- --ignored --nocapture
# On Windows 10/11 (PowerShell):
# .\scripts\verify-windows-hyperv.ps1 -RunLiveCatalog -RunLinuxHyperV
```

For technical architecture and schema references, see [docs/architecture-and-mvp.md](docs/architecture-and-mvp.md), [docs/schemas.md](docs/schemas.md), [docs/distro-adapters.md](docs/distro-adapters.md), and [docs/verification.md](docs/verification.md).

## Support the Project

GoForLinux is free and open-source software. If it saved you time or helped you switch to Linux smoothly, consider supporting ongoing development and testing:

- **Ko-fi**: [https://ko-fi.com/beingnoability](https://ko-fi.com/beingnoability)
- **Afdian (爱发电)**: [https://afdian.com/a/BeingNoAbility](https://afdian.com/a/BeingNoAbility)

## License

[MIT](LICENSE)
