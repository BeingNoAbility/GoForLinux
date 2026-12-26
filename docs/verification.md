# GoForLinux — 当前构建与验证实现指南

> 本文档记录**当前版本**的构建顺序、分层验证工具、本地执行命令与提交前检查清单。
> 这些脚本与流程属于当下工程实现，可在遵守 [AGENTS.md](../AGENTS.md) 基本原则的前提下随时替换为更简洁、更快速或更可靠的方案。
>
> **关联文档**：[architecture-and-mvp.md](./architecture-and-mvp.md)（当下架构）、[UPSTREAM_CONTRACTS.md](./UPSTREAM_CONTRACTS.md)（上游契约快照）、[design-tradeoffs.md](./design-tradeoffs.md)（架构权衡）

---

## 1. 嵌入二进制的构建顺序

当前实现中，`crates/gfl-adapter/build.rs` 在编译期直接嵌入静态链接的目标机端二进制：
`target/x86_64-unknown-linux-musl/release-agent/gfl-agent`。

凡改动 `crates/gfl-agent/` 或 `crates/gfl-schema/`，在运行适配器测试、CLI 产物生成或虚拟机验证之前，需按以下顺序构建，确保 `gfl-adapter` 与 `gfl` 嵌入的是最新二进制：

```bash
cargo build --locked --profile release-agent --target x86_64-unknown-linux-musl -p gfl-agent
cargo build --locked --release -p gfl-cli
```

---

## 2. 当前分层验证体系（L0–L3）

各层测试脚本均从单一事实源 [catalog/catalog.v1.json](../catalog/catalog.v1.json) 动态读取当前发行版版本、代号、文件名与镜像配置，不在脚本内硬编码发行版版本号。

| 层级 | 当前工具 / 入口 | 典型耗时 | 验证边界（能测什么 / 不能测什么） |
| :--- | :--- | :--- | :--- |
| **L0 静态契约检查** | `python3 scripts/verify-upstream-contracts.py {generated,iso,togo,oci}`<br>`gfl verify-catalog --live` | 5–30 s | **能测**：GRUB 语法（`grub-script-check`）、UEFI PE 签名（`sbverify`）、静态 musl ELF（无 `PT_INTERP`）、脱敏与凭据隔离、initrd cpio/软链结构、Dracut 钩子路径、To-Go 离线镜像分区/preset/SELinux xattr/文件完整性、上游 OCI digest、以及通过生产级 `gfl-download` OSTree 解析器验证全组合 Flathub `app/`+`runtime/` ref 与 from-scratch static delta。<br>**不能测**：内核运行时行为、PID 1 事务、真实硬件/固件交互。 |
| **L1 目标版本容器仿真** | `./tests/e2e-docker/run-agent-tests.sh [--deep-desktop] [--offline-flatpak]` | 25–120 s | **能测**：在真实目标版本容器（按 catalog 解析）下断网（`--network=none`）验证 `gfl-agent` 安装/配置子命令、离线 `GFLCACHE`（直装包校验、回环 OSTree HTTP）、代理零泄露、systemd preset、`--deep-desktop` 动态库符号解析（`ldd -r`）与多架构包版本同步，以及 `--offline-flatpak` 真实 `gfl prefetch-packages` + `gfl-agent` 断网安装 `org.fcitx.Fcitx5` 与 `ChineseAddons` 闭环。<br>**不能测**：独立内核、UEFI 固件、Secure Boot 验签、真实安装器 UI 与块设备分区。 |
| **L2 无头遥测微 KVM** | `python3 scripts/verify-fast-kvm.py {direct-initrd,togo-gate}` | 5–230 s | **能测**：`direct-initrd` 直接用 `-kernel`/`-initrd` 启动真实目标内核与多段 initrd，验证 Dracut pre-pivot 合并与 `storage-guard`；`togo-gate` 先跑 L0，再在 OVMF Microsoft Secure Boot 下完成 Boot #1 → Boot #2，采集结构化 JSON 遥测（`SecureBoot`、`getenforce`、`systemctl --failed`、`coredumpctl`、AVC、`gfl-doctor`）。<br>**不能测**：图形桌面渲染细节与完整交互式 GUI 安装流程。 |
| **L3 完整 KVM 与上游漂移雷达** | `scripts/verify-full-matrix-kvm.py`<br>`.github/workflows/upstream-drift-radar.yml` | 数分钟至数十分钟 / 定时调度 | **能测**：完整无人值守与安全模式安装、多模式介质（U 盘 / To-Go / Ventoy / 种子 ISO / 虚拟磁盘）、周期性巡检上游 ISO 校验和、Ventoy 版本、OCI digest、全组合 Flathub OSTree static delta 与 `--deep-desktop` ABI 漂移。 |

---

## 3. 常用本地验证命令

```bash
# L0：验证生成产物、Ventoy 归档与种子 ISO
python3 scripts/verify-upstream-contracts.py generated

# L0：验证本地缓存的官方 ISO（显式传入缓存目录）
python3 scripts/verify-upstream-contracts.py iso --cache-dir ~/.cache/goforlinux-e2e/iso

# L0：离线审计单个 To-Go 镜像（.raw 或 .raw.zst）
python3 scripts/verify-upstream-contracts.py togo --image <path> --distro <distro-id>

# L0：在线检查上游 OCI 镜像契约（覆盖 bazzite & bazzite-nvidia-open）
python3 scripts/verify-upstream-contracts.py oci

# L0：在线验证已签名目录、镜像池、全部发行版 checksum_url、签名 To-Go 清单、直链安装包及全组合 Flathub OSTree Static-Delta 解析
cargo run --locked -p gfl-cli -- verify-catalog --catalog catalog/catalog.v1.json --sig catalog/catalog.v1.json.minisig --live

# Windows 11 实机：原生 MSVC Release PE 导入表（标准+延迟加载）+ Manifest + 4 路 Clippy + 全量测试 + 可选 Hyper-V Gen 2 Linux 双端验证
.\scripts\verify-windows-hyperv.ps1 -RunLiveCatalog -RunLinuxHyperV

# L1：在目标版本容器内断网测试 gfl-agent（附加 --deep-desktop 检查桌面库 ABI，--offline-flatpak 实测真实离线 Flatpak 闭环）
./tests/e2e-docker/run-agent-tests.sh --deep-desktop --offline-flatpak

# L2：真实内核多 Initrd 快速验证（约 5–10 秒）
python3 scripts/verify-fast-kvm.py direct-initrd

# L2：To-Go 镜像完整门禁（L0 离线审计 + OVMF Secure Boot Boot #1 -> Boot #2 遥测）
python3 scripts/verify-fast-kvm.py togo-gate --image <path> --distro <distro-id>
```

> **KVM 宿主环境说明**：在嵌套 KVM 环境下，当前 QEMU `q35,smm=on` 与 OVMF Secure Boot 组合在 `-m 2048 -smp 1` 下表现稳定；重度无人值守安装阶段可单独使用 `-m 4096 -smp 4`（关闭 `smm`），安装结束后再切回 OVMF Secure Boot 启动验证。对于虚拟化 CPU 缺少物理 MCE 硬件导致的 `mcelog.service`（以及原子不可变系统只读 `/sysroot` 下的 `systemd-remount-fs.service`），遥测脚本会完整保留原始 `failed_units` 并在判定项中单独剔除这两类已知虚拟化环境项。

---

## 4. 提交前常规质量检查

在提交或推送变更前，当前仓库通过以下检查保证跨平台编译与脚本质量：

1. **格式检查**：
   ```bash
   cargo fmt --all -- --check
   cargo fmt --manifest-path apps/desktop/src-tauri/Cargo.toml -- --check
   ```
2. **Rust 测试**：
   ```bash
   cargo test --locked --workspace
   ```
3. **多目标 Clippy（零警告）**：
   ```bash
   cargo clippy --locked --workspace --all-targets -- -D warnings
   cargo clippy --locked -p gfl-cli --features maintainer-tools --all-targets -- -D warnings
   cargo clippy --locked --target x86_64-unknown-linux-musl -p gfl-agent -- -D warnings
   cargo clippy --locked --target x86_64-pc-windows-gnu -p gfl-cli -- -D warnings
   cargo clippy --locked --manifest-path apps/desktop/src-tauri/Cargo.toml --all-targets -- -D warnings
   ```
4. **L0 产物门禁、代码卫生与脚本静态检查**：
   ```bash
   python3 scripts/verify-upstream-contracts.py generated
   python3 scripts/check-code-hygiene.py
   shellcheck scripts/build-togo-image.sh scripts/verify-heavy-kvm.sh tests/e2e-docker/run-agent-tests.sh tests/e2e-qemu/run.sh
   python3 -m py_compile scripts/*.py
   ```
5. **桌面前端（涉及 `apps/desktop/web/` 变更时）**：
   ```bash
   cd apps/desktop/web && npx tsc --noEmit && npm test
   ```

---

## 5. CI 流水线映射

- [ci.yml](../.github/workflows/ci.yml)：PR 与主分支门禁，运行三端编译/测试、`gfl-agent` musl Clippy、代码卫生门禁、L0 `generated`、L1 目标容器测试、QEMU Secure Boot 启动测试与 Windows PE 导入门禁（`main` 分支加测 Release MSVC）。
- [build-togo-images.yml](../.github/workflows/build-togo-images.yml)：构建 To-Go 镜像时在 [build-togo-image.sh](../scripts/build-togo-image.sh) 压缩前执行强制 L0 检查；定时与发版流程强制执行 L2 `togo-gate`，并在隔离的发布作业中执行 Minisign 签名与 SLSA 证明。
- [nightly-real-kvm.yml](../.github/workflows/nightly-real-kvm.yml)：定时深度集成回归，覆盖 QEMU OVMF Microsoft Secure Boot 双分区启动与真实 L1 `--offline-flatpak` 断网 Flatpak 侧载闭环。
- [upstream-drift-radar.yml](../.github/workflows/upstream-drift-radar.yml)：周期性检查上游 ISO 校验和、签名的 To-Go 清单、Ventoy 版本、OCI 镜像（含 `bazzite-nvidia`）、全组合 Flathub OSTree Static Delta、`--deep-desktop` ABI 与 `--offline-flatpak` 漂移。
