# GoForLinux — 构建与分层验证实现指南（v2 Clean Core）

> 本文档记录 **v2 Clean Core** 的构建顺序、分层验证体系、本地验收命令与 CI 质量门禁。
> 核心原则见 [AGENTS.md](../AGENTS.md)，系统架构见 [architecture-and-mvp.md](./architecture-and-mvp.md)，上游实测契约见 [UPSTREAM_CONTRACTS.md](./UPSTREAM_CONTRACTS.md)。

---

## 1. 硬性构建与新鲜度顺序

1. **先编静态 musl `gfl-agent`**（凡改动 `crates/gfl-agent/`、`crates/gfl-schema/` 或 `crates/gfl-adapter/assets/` 必先执行，Windows MSVC 本机通过 `rust-lld` + `link-self-contained=yes` 原生直编，零 C 交叉编译器依赖）：
   ```powershell
   cargo build --locked --profile release-agent --target x86_64-unknown-linux-musl -p gfl-agent
   ```
   `crates/gfl-adapter/build.rs` 强检 ELF64 静态无 `PT_INTERP` 与源码新鲜度（Release 模式下陈旧即阻断构建）。
2. **生成 gitignored Tauri 图标**（Windows `src-tauri` 构建/测试前必跑）：
   ```powershell
   node apps/desktop/scripts/ensure-icons.mjs
   ```
3. **双工作区格式化与零警告 Clippy**：根目录 `Cargo.toml` 排除了 `apps/desktop/src-tauri`，务必双工作区同步检查。

---

## 2. 分层验证矩阵（L0 – L3）

所有验证脚本动态读取单一事实源 [catalog/catalog.v1.json](../catalog/catalog.v1.json)。

| 层级 | 工具 / 入口 | 典型耗时 | 验证边界 |
| :--- | :--- | :--- | :--- |
| **静态卫生与供应链门禁** | `python3 scripts/check-code-hygiene.py`<br>`python3 scripts/check-windows-pe-imports.py` | 2–5 s | **零豁免代码规模锁**：全部 Rust 生产文件 `<= 1,000 LOC`、TS/TSX `<= 600 LOC`、`0` 个 `clippy::too_many_arguments`；Windows MSVC Release 产物（`gfl.exe`、`gfl-helper.exe`、`goforlinux-desktop.exe`）零 `VCRUNTIME140`/`MSVCP140`/`WebView2Loader` 动态导入。 |
| **前端真实浏览器 WCAG 审计** | `node scripts/verify-ui-playwright.mjs` | ~18 s | 真实无头 Chromium/Edge + `playwright-core` + `axe-core`，覆盖 Web Studio（`1080×740` / `920×640` / `375×812`）与 Desktop 4 步工作台（含 `DualBootDoctor` ESP 诊断、`ToolsModal`、`EraseConfirmModal`），硬断言 `0` 水平溢出与 `0` WCAG 2.1 A+AA 违规。 |
| **L0 静态契约与文件系统核验** | `python3 scripts/verify-upstream-contracts.py {generated,iso}`<br>`cargo test -p gfl-engine --test linux_kernel_e2e` | 5–20 s | `grub-script-check`、UEFI PE `sbverify`、静态 musl ELF、安全默认 `user-data` 与凭据隔离、`export-vm` ISO9660、代理回环拒绝；Linux 上自动对纯 Rust 生成的 `GFL_VAULT` exFAT 镜像执行真实 `exfatprogs fsck.exfat -n` 核验，Windows 上同步执行独立 7-Zip SquashFS 4.0 & exFAT 解析校验。 |
| **L1 目标版本容器仿真** | `./tests/e2e-docker/run-agent-tests.sh` | ~15 s | 在真实 `ubuntu:26.04` 容器（`--network=none`）内验证静态 musl `gfl-agent`：`stage-payload`（`umask 077`）、`gfl-doctor` 权限隔离、symlink 防提权、Zero-Snap 6 重护栏、离线 Flatpak 回环静态增量侧载、单盘与 `--expected-serial` 序列号 `storage-guard`。 |
| **L2 真固件 UEFI Secure Boot** | `cargo test -p gfl-usb --test qemu_secure_boot -- --ignored --nocapture`<br>`cargo test -p gfl-engine --test linux_kernel_e2e real_l2g_gpt4_device_write_and_verify -- --ignored --nocapture`<br>Hyper-V Gen 2 (`MicrosoftUEFICertificateAuthority` + vTPM) | 30–240 s | 在真实 OVMF 与真实 Windows 11 Hyper-V Gen 2 Microsoft UEFI Secure Boot + vTPM 下分别验证：(1) GPT-3 原样 Ubuntu 26.04.1 ISO 装机盘（`shimx64 → grubx64 → P2 /.disk/info → Linux 7.0`）；(2) GPT-4 便携式 Linux To Go 64 GiB 虚拟盘全链路（Rust `gfl-usb` 写盘 + `gfl-agent materialize-togo` `S0→S5` 离线自物化 + 宿主机 Decoy 整盘 SHA-256 零字节变更 + `gfl-agent isolate-host` + Wave 6 dconf + `secrets.age` PAM + Win11 仅挂载 `P3`）。 |

---

## 3. 常用本地验收命令

```powershell
# 1. 静态 musl gfl-agent + 双工作区格式/Clippy/单测 + 1,000/600 LOC 零豁免门禁
cargo build --locked --profile release-agent --target x86_64-unknown-linux-musl -p gfl-agent
node apps/desktop/scripts/ensure-icons.mjs
cargo fmt --all -- --check
cargo fmt --manifest-path apps/desktop/src-tauri/Cargo.toml --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo clippy --locked --manifest-path apps/desktop/src-tauri/Cargo.toml --all-targets -- -D warnings
cargo test --locked --workspace
cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml
python scripts/check-code-hygiene.py

# 2. Windows 11 Release MSVC + 零外部 DLL PE 导入表门禁 + gfl-helper 只读实机探针
cargo build --locked --release -p gfl-cli -p gfl-helper
cargo build --locked --release --manifest-path apps/desktop/src-tauri/Cargo.toml --features tauri/custom-protocol --bin goforlinux-desktop
python scripts/check-windows-pe-imports.py target/release/gfl.exe target/release/gfl-helper.exe apps/desktop/src-tauri/target/release/goforlinux-desktop.exe
cargo run -p gfl-helper -- probe-preflight

# 3. 前端类型检查、Vitest、桌面/网页双产物与真实 Chromium WCAG 2.1 AA 审计
npm --prefix apps/desktop/web run typecheck
npm --prefix apps/desktop/web test
node scripts/verify-ui-playwright.mjs

# 4. Linux 宿主机 / GFL-Ubuntu-Dev (Ubuntu 26.04 LTS · Linux 7.0) L0 / L1 / QEMU Secure Boot
python3 scripts/verify-upstream-contracts.py generated
./tests/e2e-docker/run-agent-tests.sh
cargo test --locked -p gfl-usb --test qemu_secure_boot -- --ignored --nocapture
```

---

## 4. CI 流水线映射

- [ci.yml](../.github/workflows/ci.yml)：覆盖静态 musl `gfl-agent` 构建、Linux/Windows/macOS 三端零警告 Clippy 与全量单测、`1,000/600 LOC` 零豁免代码卫生门禁、L0 `generated`、L1 `ubuntu:26.04` 容器 E2E、QEMU OVMF Microsoft Secure Boot 启动测试、前端 Chromium Playwright + axe-core WCAG 2.1 AA 审计与 Windows MSVC PE 静态导入表门禁（含 `gfl-helper.exe`）。
- [nightly-real-kvm.yml](../.github/workflows/nightly-real-kvm.yml) 与 [upstream-drift-radar.yml](../.github/workflows/upstream-drift-radar.yml)：定时深度集成回归与 Ubuntu 26.04 LTS / Flathub 上游漂移巡检。
