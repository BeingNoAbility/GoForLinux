# GoForLinux — Phase 3 Implementation Plan (V1.0 Production Readiness, Support Shield & Viral Growth)

## Goal Description

Execute **Phase 3** of **GoForLinux** based on the adjudicated Pre-Phase-3 Chief Architect, Technical Route, and Indie Product Review. Phase 3 closes all four launch-blocking structural risks (`Trust-Root Inversion`, `>= 4 GiB Storage Cliff & USB Write Amplification / 32 GB Shrinkage`, `Fedora + NVIDIA + Secure Boot Chroot False-Positive`, and `Unattended Wipe Multi-Disk & Log-Secret Exposure`) while shipping the two highest-ROI product differentiators for V1.0 public launch:
1. **Read-Only Windows Pre-Flight Hardware & Dual-Boot Risk Scanner** (deflecting 70%+ of support issues — Intel RST/VMD `iaStorVD`, `NVIDIA + Secure Boot` distro routing, Windows Fast Startup, BitLocker recovery-key reminders, and unsupported Wi-Fi PCIe/USB chipsets — with zero UAC prompt and zero partition-shrinking risk).
2. **Shareable `.gfl.json` Recipes & Zero-Backend `#r=<base64url>` Creator Links** (solving the single-use "Moving-Truck Problem" for YouTubers, Linux communities, classrooms, and PC refurbishers, with strict secret stripping and mandatory `interactive_storage` safety clamping on import).

## Architecture Overview

```mermaid
flowchart TB
    subgraph UI["Tauri v2 Desktop Wizard (React 19 + TS + i18n)"]
        Header["Recipe Bar (.gfl.json Import/Export & #r= Share Link)"]
        PreflightUI["Step 1 & 4 Pre-Flight Hardware Advisories<br/>(Intel VMD / NVIDIA+SB / Fast Startup / BitLocker / Wi-Fi)"]
        AutoSpeed["Step 2 Auto-Triggered Background Mirror Speedtest<br/>+ Region Scope Badges (Global / CN / JP·KR Preview)"]
        UsbTools["Step 4 Raw Streaming USB Flash + 1-Click Restore USB (exFAT/FAT32)"]
    end

    subgraph Security["Supply-Chain & Trust Root (gfl-catalog + gfl-schema)"]
        KeyRing["Compile-Time 2-Key Minisign Rotation Ring<br/>(Env Override Gated to debug_assertions)"]
        DailyCI["Daily catalog-health.yml + gfl verify-catalog --live"]
        RecipeSafe["GflRecipe Validator (Zero Secrets + Clamped interactive_storage)"]
    end

    subgraph Storage["Adaptive Dual-Mode Raw USB Engine (gfl-usb + gfl-platform-win)"]
        Single["All ISO Files < 4 GiB -> SingleFat32 (GOFORLINUX)"]
        Dual["Any ISO File >= 4 GiB -> DualEspIso9660<br/>Part 1: 96 MiB FAT32 ESP (GFLBOOT)<br/>Part 2: Streaming ISO 9660 Level 3 + Rock Ridge (GOFORLINUX)"]
        RawWin["Win32 FSCTL_LOCK_VOLUME + Dismount + 4 KiB AlignedSectorDevice<br/>Streaming NDJSON Progress Over Authenticated Named Pipe"]
    end

    subgraph Target["Target Linux Provisioning (gfl-adapter + systemd)"]
        NoLogSecrets["Ubuntu /cdrom/gfl/payload/ Copy (Zero Secrets in /var/log/installer)"]
        SafeWipe["%pre / early-commands Single-Internal-Disk Wipe Guard<br/>(Multi-Disk Hosts Fall Back Safely to Interactive Storage)"]
        GpuSb["Kernel efivars Secure Boot Detection + Chroot Deferral + Fedora MOK Helper"]
        LaptopBoot["systemd-inhibit Lid-Close Guard + Wi-Fi Regdom + Magic-Byte Captive-Portal Filter"]
    end

    UI --> Security
    UI --> Storage
    Storage --> Target
```

## Sprint Breakdown & File Ownership

### Sprint 1A — Trust-Root Hardening, Catalog Supply-Chain Security & Release CI
- **`crates/gfl-catalog/src/lib.rs` & `catalog/catalog.v1.json(.minisig)`**:
  - Embed compile-time `DEFAULT_CATALOG_URL` and 2-key Ed25519 Minisign rotation ring (`PRIMARY_CATALOG_PUBKEY`, `BACKUP_CATALOG_PUBKEY`, `TRUSTED_CATALOG_PUBKEYS`).
  - Ship a cryptographically valid `catalog/catalog.v1.json.minisig` verified in unit tests against `TRUSTED_CATALOG_PUBKEYS`.
- **`apps/desktop/src-tauri/src/state.rs` & `crates/gfl-cli/src/main.rs`**:
  - Eliminate release-build `HKCU\Environment` trust-root hijacking: ignore `GFL_CATALOG_PUBKEY` / `GFL_CATALOG_URL` unless `cfg!(debug_assertions)`.
  - Add `gfl verify-catalog --catalog <path> [--sig <path>] [--live]` to `gfl-cli` and wire `CatalogStore` into CLI workflows.
- **`crates/gfl-schema/src/catalog.rs`**:
  - Require `https://` on all `DirectDeb` and `DirectRpm` installer URLs in `RemoteCatalog::validate()`.
- **`.github/workflows/catalog-health.yml` & `.github/workflows/release-windows.yml` & `tauri.conf.json`**:
  - Daily scheduled CI job verifying `catalog.v1.json` schema, Minisign signature, mirror pools, ISO checksum endpoints, and direct app URLs.
  - Upgrade Windows installer WebView2 mode to `embedBootstrapper`, package standalone portable `GoForLinux-portable-x64.exe`, and add conditional SignPath / Azure Trusted Signing hooks.

### Sprint 1B — Adaptive `>= 4 GiB` Dual-Partition Engine, Raw Win32 Streaming Writer & 1-Click USB Restore
- **`crates/gfl-usb/src/iso9660.rs`, `gpt.rs`, `target.rs`, `lib.rs`**:
  - Implement pure-Rust single-pass streaming `Iso9660Builder` supporting ISO 9660 Level 3 multi-extent files (`>= 4 GiB`) + Rock Ridge POSIX filenames (`RRIP_1991A`).
  - Automatically select `UsbLayout::SingleFat32` when `oversized_files.is_empty()` and `UsbLayout::DualEspIso9660` (`Part 1: 96 MiB FAT32 BASIC_DATA "GFLBOOT"` with EFI/GRUB boot tree + `Part 2: ISO 9660 Level 3 LINUX_FILESYSTEM_DATA "GOFORLINUX"` with full tree & overlay) when any file is `>= 4 GiB`.
  - Implement 4 KiB `AlignedSectorDevice` and `write_usb_device` shared between rootless virtual disk images and physical Windows `\\.\PhysicalDriveN` streaming.
- **`crates/gfl-platform-win/src/win_disks.rs` & `apps/desktop/src-tauri/src/elevate.rs`**:
  - Lock and dismount existing volumes (`FSCTL_LOCK_VOLUME` + `FSCTL_DISMOUNT_VOLUME`), clear stale partition guards, stream raw aligned sectors directly to `\\.\PhysicalDriveN` (bypassing `WdFilter.sys` per-file amplification), notify Windows Mount Manager via `IOCTL_DISK_UPDATE_PROPERTIES`, and stream authenticated NDJSON progress frames over the `--gfl-helper` Named Pipe.
  - Add 1-click `restore_usb_full_capacity` (`exFAT` for drives `> 32 GiB`, `FAT32` for `<= 32 GiB`) to reclaim full capacity on 64 GB / 128 GB / 256 GB sticks.

### Sprint 1C — Target-Machine Provisioning, NVIDIA/Secure Boot & Wipe Safety
- **`crates/gfl-adapter/src/ubuntu.rs` & `fedora.rs`**:
  - Stage installed provisioning files under `gfl/payload/` on the boot medium (and `gfl-payload/` on `CIDATA` VM seeds) and copy via `install -D -m ...` so Wi-Fi PSKs and proxy credentials never appear in Subiquity `late-commands` logs.
  - Guard `FullWipeUnattended` with an `early-commands` / `%pre` hardware disk filter that excludes USB/removable/live media, scopes wipe directives strictly to the single internal disk when unambiguous, and falls back safely to interactive disk selection when `> 1` internal disks are present.
  - Preserve non-conflicting upstream `/run/rootfsbase/usr/share/anaconda/interactive-defaults.ks` directives on Fedora Live.
- **`crates/gfl-adapter/assets/{lib.sh,provision.sh,distro-fedora.sh,distro-ubuntu.sh,gfl-firstboot.service}`**:
  - Read kernel `/sys/firmware/efi/efivars/SecureBoot-*` directly (`disabled` / `enabled` / `unknown`); defer `step-gpu` to first boot when `unknown` inside Stage 1 chroot so Fedora + NVIDIA never false-latches `step-gpu.done`; provide a guided MOK enrollment desktop launcher when Secure Boot is genuinely enabled on Fedora.
  - Harden `gfl-firstboot.service` with `network-online.target` ordering and `systemd-inhibit` laptop lid-close sleep inhibition, apply Wi-Fi country regulatory domain hints, reject HTML captive portals in `gfl_probe`, and verify `.deb` (`!<arch>`) / `.rpm` (`0xedabeedb`) magic headers in `gfl_download`.

### Sprint 2 — Read-Only Windows Pre-Flight Hardware & Dual-Boot Scanner
- **`crates/gfl-platform-win/src/{lib.rs,mapping.rs,win_host.rs,non_windows.rs}` & UI**:
  - Fast (< 5 ms), unprivileged read-only Win32 Registry & volume inspection detecting UEFI vs Legacy BIOS, Secure Boot state, NVIDIA/AMD/Intel GPUs, Intel RST/VMD (`iaStorVD`), Windows Fast Startup (`HiberbootEnabled`), BitLocker protection on the system volume, and known unsupported Linux Wi-Fi chipsets (e.g. MediaTek `MT7902`).
  - Surface clear, non-blocking advisory banners in Step 1 (`NVIDIA + Secure Boot` -> Ubuntu pre-signed driver recommendation; `Intel RST/VMD` -> AHCI BIOS note) and Step 4 (`Fast Startup` / `BitLocker` / `Wi-Fi` dual-boot checklist).

### Sprint 3 — Shareable `.gfl.json` Recipes, `#r=` Creator Links & UX Polish
- **`crates/gfl-schema/src/recipe.rs` & `apps/desktop/web/src/**`**:
  - Zero-secret `GflRecipe` contract supporting `.gfl.json` file export/import and URL hash `#r=<base64url>` creator links, strictly clamping imported `safety_mode` to `interactive_storage` and validating all distro/preset/app/Flatpak IDs.
  - Auto-triggered background mirror speedtest after initial host/catalog bootstrap, 1-Click "Restore USB to Full Capacity" button in Step 4, and honest `Preview (English UI)` badges on `JP` / `KR` region profiles.
