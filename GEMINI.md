# GoForLinux — Project Agent Operating Manual (`GEMINI.md`)

> Supplements [AGENTS.md](./AGENTS.md) (timeless engineering constitution). Follow `AGENTS.md` first for core principles, and use this file for active platform priorities, local build invariants, Windows/Hyper-V verification discipline, and ledger workflow.

## 1. Active Platform Priorities
- **Primary targets (full real-machine & Hyper-V verification)**: **Windows 10/11 (x64 MSVC)** and **Linux (x86_64 — Phase 1 flagship Ubuntu 26.04 LTS Clean Flatpak Edition + Tier-2 Raw ISO Pass-Through)**.
- **Secondary target (best-effort, GitHub Actions CI green)**: **macOS (Apple Silicon)** — keep cross-platform correctness, security invariants, and CI/release workflows clean without blocking Windows/Linux velocity.

## 2. Hard Build & Freshness Invariants
1. **Always build static musl `gfl-agent` BEFORE host `gfl-cli` / `goforlinux-desktop` / adapter tests** whenever `crates/gfl-agent/`, `crates/gfl-schema/`, or `crates/gfl-adapter/assets/` changes:
   ```powershell
   cargo build --locked --profile release-agent --target x86_64-unknown-linux-musl -p gfl-agent
   ```
   (Configured via `.cargo/config.toml` with `rust-lld` + `link-self-contained=yes` + `+crt-static`; works natively on Windows MSVC without a C cross-compiler.)
2. **Generate gitignored Tauri icons before Windows `src-tauri` builds/tests**:
   ```powershell
   node apps/desktop/scripts/ensure-icons.mjs
   ```
   (`icons/icon.ico` is gitignored and required by `tauri-build` on Windows.)
3. **Format & lint BOTH workspaces**: the root `Cargo.toml` excludes `apps/desktop/src-tauri`, so always check both root and `apps/desktop/src-tauri/Cargo.toml` with `cargo fmt` and `cargo clippy -- -D warnings`.
4. **Verify shipped Windows artifacts**: on Windows, test the real `x86_64-pc-windows-msvc` binaries (`+crt-static`, verified by `scripts/check-windows-pe-imports.py`) rather than relying only on `x86_64-pc-windows-gnu` cross-builds. Always build `goforlinux-desktop.exe` via `npx --no-install tauri build --no-bundle -- --locked` inside `apps/desktop/` (never raw `cargo build --release` on `src-tauri`, which omits Tauri v2's `custom-protocol` asset embedding and points WebView2 at `http://localhost:1420`).
5. **Never leak secrets**: keep credentials, tokens, Wi-Fi PSKs, and authenticated proxy URLs out of repo files, logs, `plan-meta.json`, recipes, and installer traces.

## 3. Windows 11 Host + Hyper-V Verification Discipline
- **Host protection red line**: NEVER touch, start, modify, or delete the user's pre-existing `TrueNAS-27-Lab` VM or host physical internal disks.
- **Prefix all project VMs clearly**: name test VMs `GFL-*` (e.g., `GFL-Win11-Lab`, `GFL-Ubuntu-Dev`, `GFL-UEFI-Gate`) and keep their VHDX files under a dedicated project folder or Hyper-V's virtual disk store so cleanup is unambiguous.
- **Use Hyper-V Checkpoints aggressively**: capture a clean baseline checkpoint right after OS provisioning; always `Restore-VMSnapshot` between test runs so tests are deterministic and fast.
- **Dogfood GoForLinux on Linux**: prefer booting GoForLinux-produced Ubuntu 26.04 LTS GPT 3-Partition Raw ISO disks directly in Hyper-V Gen 2 (UEFI + `MicrosoftUEFICertificateAuthority` Secure Boot + vTPM, and AMD-V nested virtualization `Set-VMProcessor -ExposeVirtualizationExtensions $true` on the Linux dev/KVM VM) to simultaneously validate GoForLinux outputs and run L0/L1/Docker/KVM gates at high fidelity.
- **Prefer short video clips over screenshot spam for visual inspection**: when visual verification of boot sequences, UAC prompts, installer UI, or desktop login is needed, capture a concise `.mp4` (e.g., via `ffmpeg`) and inspect it directly using `read_file` (`VideoOptions`), rather than taking dozens of static screenshots.
- **Reboot awareness**: never silently reboot the host; if an installer or Windows feature change requires a restart (`exit 3010` or pending reboot), finish safe steps and explicitly notify the user.

## 4. Defect Ledger & Regression Ratchet
- Track all audit findings and v1.0 GA remediation state in [docs/review-ledger.md](./docs/review-ledger.md) (`OPEN` → `IN_PROGRESS` → `VERIFIED` → `CLOSED`).
- Every fixed P0/P1/P2 defect must leave behind a deterministic regression test at the lowest layer capable of catching it (unit test, L0 static contract, L1 container, or Hyper-V E2E) and update affected docs in the same change.
