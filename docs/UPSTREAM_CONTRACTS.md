# GoForLinux Upstream Contracts Registry (Current-Release Snapshot)

> This document is a **living empirical ledger** of upstream OS, bootloader, initramfs, installer, and package-ecosystem contracts observed against the releases currently pinned in `catalog/catalog.v1.json`.
> It records *what the current upstream artifacts actually do*—not permanent architectural mandates. When `catalog/catalog.v1.json` advances or a cleaner integration replaces an older contract, update or remove superseded rows here.
>
> **Related docs**: [AGENTS.md](../AGENTS.md) (engineering constitution), [verification.md](./verification.md) (current verification tooling), [design-tradeoffs.md](./design-tradeoffs.md) (tradeoffs), [case-studies.md](./case-studies.md) (failure-class notes).

## 1. Bootloader & Generated Payload Contracts (`G-*`)

| Contract ID | Scope | Requirement | Verified By | Owning Code |
| :--- | :--- | :--- | :--- | :--- |
| `G-01` | All distros | Rendered `grub.cfg` (both stock ISO & GoForLinux overlay) passes `grub-script-check` with zero syntax errors; nested `function ... { ... }` declarations inside stock `if` blocks (Fedora 45 Kiwi) are stripped before wrapping in `submenu` so GRUB 2.12 never hits `grub_script_yyerror`. | L0 `generated`, L0 `iso` | `crates/gfl-adapter/src/grub.rs` |
| `G-02` | All distros | Embedded `gfl-agent` is a statically linked `x86_64` ELF (`ET_EXEC`/`ET_DYN` with zero `PT_INTERP` / dynamic libs) and executes `--version`. | L0 `generated`, `scenarios.rs` | `crates/gfl-agent/`, `crates/gfl-adapter/build.rs` |
| `G-03` | All distros | `plan-meta.json` (`0644`) contains zero password hashes (`$6$`) or proxy credentials; `plan-secrets.json` is strictly `0600`; parent dirs are `0755`. | L0 `generated`, L1 | `crates/gfl-adapter/src/context.rs`, `crates/gfl-agent/src/installer.rs` |
| `G-04` | Ventoy (All) | Ventoy `injection` `.tar.gz` archives NEVER contain top-level `lib/` (usrmerge violation) and NEVER contain `usr/lib/dracut/hooks/` (clobbers Bazzite/Dracut 111+ symlink `usr/lib/dracut/hooks -> ../../../var/lib/dracut/hooks`). All Dracut hooks MUST live under `var/lib/dracut/hooks/pre-pivot/`. | L0 `generated`, `scenarios.rs` | `crates/gfl-adapter/src/fedora.rs` |

## 2. Ubuntu 26.04 LTS Contracts (`U-*`)

| Contract ID | Upstream Artifact | Requirement | Verified By | Owning Code |
| :--- | :--- | :--- | :--- | :--- |
| `U-01` | Official Ubuntu ISO | `/EFI/boot/bootx64.efi` & `/EFI/boot/grubx64.efi` carry valid UEFI PE signatures (`sbverify --list`); `/boot/grub/grub.cfg` parses cleanly with `grub-script-check` and GoForLinux `render_grub_cfg`. | L0 `iso` | `crates/gfl-adapter/src/grub.rs` |
| `U-02` | Official Ubuntu ISO `/casper/initrd` | Multi-stream initrd unpacks `init` and `scripts/casper-bottom/`; Ventoy `LiveInjection` hook appends `99-gfl-ventoy-agent` to `ORDER` so `gfl-agent` survives `switch_root`. | L0 `iso`, `scenarios.rs` | `crates/gfl-adapter/src/fedora.rs` |
| `U-03` | Subiquity / `curtin in-target` | `curtin in-target` bind-mounts host `/run` over `/target/run`; offline cache MUST mount at `/target/var/cache/gfl-offline-cache` via `gfl-agent cache-mount`, never `/target/run/...`. | L0 `generated`, L1 | `crates/gfl-adapter/src/ubuntu.rs`, `crates/gfl-agent/src/installer.rs` |
| `U-04` | Ubuntu 26.04 APT & Offline Direct | Authenticated proxy (`user:pass@host`) is written ONLY to `0600` `/etc/apt/apt.conf.d/95goforlinux-proxy` and NEVER leaks into `user-data` or logs; offline `GFLCACHE` installs `openssh-server` + direct `.deb` + Flatpak offline OSTree under `--network=none`. | L1 | `crates/gfl-adapter/src/ubuntu.rs`, `crates/gfl-agent/src/apply.rs` |
| `U-05` | Ubuntu 26.04 To-Go | Uses `dracut` (`--no-hostonly`), `00-goforlinux-togo.preset`, masked `systemd-firstboot.service`, signed removable `/EFI/BOOT/BOOTX64.EFI`, stock unpatched `/EFI/BOOT/grub.cfg`. | L0 `togo`, L2 `togo-gate` | `scripts/build-togo-image.sh`, `crates/gfl-usb/src/togo.rs` |

## 3. Fedora KDE Live 45 Contracts (`F-*`)

| Contract ID | Upstream Artifact | Requirement | Verified By | Owning Code |
| :--- | :--- | :--- | :--- | :--- |
| `F-01` | Official Fedora KDE Live ISO | `/EFI/BOOT/BOOTX64.EFI` & `/EFI/BOOT/grubx64.efi` carry Microsoft/Fedora Secure Boot signatures (`sbverify --list`); `/boot/grub2/grub.cfg` passes `grub-script-check`. | L0 `iso` | `crates/gfl-adapter/src/grub.rs` |
| `F-02` | Fedora Live `/boot/x86_64/loader/initrd` | Multi-stream initrd contains `var/lib/dracut/hooks/pre-pivot/20-apply-live-updates.sh` that copies `/updates/*` into `$NEWROOT` before `switch_root` while preserving `/lib -> usr/lib`. | L0 `iso`, L2 `direct-initrd` | `crates/gfl-adapter/src/fedora.rs` |
| `F-03` | Fedora Live Boot (Modes 1, 3, 5) | GRUB multi-initrd (`initrd <iso_initrd> /gfl/live-overlay-{safe,wipe}.img`) injects `updates/usr/local/bin/gfl-agent`, `updates/usr/share/anaconda/interactive-defaults.ks`, `updates/etc/systemd/system/gfl-live-boot.service` (`Before=display-manager.service`, `ExecStartPre=-/usr/sbin/restorecon`), its `multi-user.target.wants` symlink, AND `updates/etc/systemd/system-preset/00-gfl-live-boot.preset` (`enable gfl-live-boot.service` — mandatory because Fedora Live boots with empty `/etc/machine-id` so PID 1 runs `preset-all` against `99-default-disable.preset` and otherwise deletes the `.wants` symlink). Ventoy `99-gfl-ventoy-live.sh` writes the same preset. Zero `livesys-late` or `liveinst` kernel-arg coupling; `TryLive` carries zero `extra_initrds`. | L0 `generated`, L2 `direct-initrd`, KVM | `crates/gfl-adapter/src/fedora.rs`, `crates/gfl-agent/src/installer.rs` |
| `F-04` | Fedora 45 RPM 6.0 & Offline `GFLCACHE` | RPM 6.0 rejects unsigned/SHA-1 packages; direct RPMs must have valid SHA-256 + GPG verification (`rpmkeys --checksig` with bundled RPM Fusion keys). | L1 | `crates/gfl-agent/src/apply.rs` |
| `F-05` | Fedora 45 Desktop ABI & Multilib | `kcm-fcitx5` + `kf6-*` libraries resolve with zero undefined symbols (`ldd -r`); `vulkan-loader` `.x86_64`/`.i686` stay version-synced during multilib gaming setup. | L1 `--deep-desktop`, L3 | `crates/gfl-agent/src/apply.rs` |
| `F-06` | Fedora 45 Systemd Presets & Plasma Login | Fedora 45 ships `99-default-disable.preset`; To-Go MUST install `/etc/systemd/system-preset/00-goforlinux-togo.preset` (`enable gfl-togo-early.service`, `disable systemd-firstboot.service`), mask `systemd-firstboot.service` & `plasma-setup.service`, include `/usr/lib64/security/pam_systemd.so`, and stamp SELinux `init_exec_t` on `/usr/lib/systemd/systemd` at image build time. | L0 `togo`, L1, L2 `togo-gate` | `scripts/build-togo-image.sh`, `crates/gfl-agent/src/apply.rs` |

## 4. Bazzite / Fedora Atomic (`fedora-atomic-v1`) Contracts (`B-*`)

| Contract ID | Upstream Artifact | Requirement | Verified By | Owning Code |
| :--- | :--- | :--- | :--- | :--- |
| `B-01` | Official Bazzite ISO | `/EFI/BOOT/BOOTX64.EFI` signed; `/boot/grub2/grub.cfg` valid; `/images/pxeboot/initrd.img` uses `var/lib/dracut/hooks` (`usr/lib/dracut/hooks` is a symlink); `/sb_pubkey.der` present for ublue MOK enrollment; `oci-layout` present under repo dir. | L0 `iso` | `crates/gfl-adapter/src/fedora_atomic.rs`, `crates/gfl-agent/src/installer.rs` |
| `B-02` | `ghcr.io/ublue-os/bazzite:stable` OCI + Flathub | OCI image lacks native `fcitx5` RPM (or uses Flatpak `org.fcitx.Fcitx5` + `ChineseAddons`/`Mozc`/`Hangul` on Flathub API); ships `akmods-ublue.der`; uses `nss-altfiles` (`/usr/lib/group`) requiring group materialization to `/etc/group` before `usermod`; uses Podman-Docker socket shim. | L0 `oci`, L1 | `crates/gfl-agent/src/apply.rs`, `crates/gfl-agent/src/sys.rs` |
| `B-03` | Bazzite `bootc` To-Go Image | `build-togo-image.sh` installs `gfl-agent` under `/usr/bin/`, passes `bootc container lint --fatal-warnings`, installs `00-goforlinux-togo.preset` + masked `systemd-firstboot.service`, copies `bootuuid.cfg` and `ublue-secureboot.der` into `/EFI/BOOT/`, and boots cleanly under OVMF Secure Boot + MOK without any GRUB patching. | L0 `togo`, L2 `togo-gate` | `scripts/build-togo-image.sh`, `crates/gfl-agent/src/togo.rs` |
