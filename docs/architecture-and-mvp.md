# GoForLinux — 系统架构说明

> **文档导航**：[AGENTS.md](../AGENTS.md)（工程宪法与基本原则）、[schemas.md](./schemas.md)（核心数据契约）、[distro-adapters.md](./distro-adapters.md)（发行版适配器实现）、[verification.md](./verification.md)（构建与验证实现）、[design-tradeoffs.md](./design-tradeoffs.md)（架构权衡）、[case-studies.md](./case-studies.md)（故障模式案例）、[UPSTREAM_CONTRACTS.md](./UPSTREAM_CONTRACTS.md)（当前上游契约快照）
>
> 本文档描述**当下系统架构与模块边界**；如未来演进出更简洁或更可靠的架构，应在符合工程宪法的前提下直接替换并同步更新本文档。

## 1. 设计目标与产品边界

GoForLinux 面向希望快速上手桌面 Linux 的普通电脑用户、开发者与实验室机房管理员，提供 Windows、macOS、Linux 原生桌面客户端、[在线配方工坊](https://beingnoability.github.io/GoForLinux/)与无头命令行工具 `gfl`。

核心架构遵循四项解耦原则：
- **核心无头化**：配置校验、镜像测速、下载校验、分区构建、流式写盘与回读校验全部位于跨平台纯 Rust 核心工作区（`crates/*`），桌面端与 CLI 共用同一套引擎。
- **发行版插件化**：通过统一的 `DistroAdapter` 接口适配 **Ubuntu 26.04 LTS Desktop**（`ubuntu-subiquity-v1`）、**Fedora KDE Plasma 45**（`fedora-anaconda-live-v1`）以及 **Bazzite KDE / NVIDIA RTX**（`fedora-atomic-v1`）。
- **区域策略数据化**：通过声明式 `RegionProfile`（`global`、`cn`、`jp`、`kr`）路由镜像源池、默认系统语言、输入法预设与区域常用应用。
- **平台能力隔离**：操作系统相关的只读硬件预检、可移动 USB 枚举、4K 随机写测速与按需提权全部收敛于 `gfl-platform`、`gfl-engine` 与 Tauri `--gfl-helper` 边界内。

## 2. 总体架构图

```mermaid
flowchart TB
    subgraph Clients["User Surfaces (4-Language UI & Headless CLI)"]
        DesktopUI["Desktop Workbench (Tauri v2 · Windows / macOS / Linux)"]
        WebHub["Online Recipe Workshop (GitHub Pages · Zero-Secret #r= & QR)"]
        CLI["Headless CLI (gfl)"]
    end

    subgraph Core["Rust Core Workspace"]
        Schema["gfl-schema<br/>UserIntent / GflRecipe / RemoteCatalog / Validation"]
        Catalog["gfl-catalog<br/>Minisign Ed25519 Verification + Flathub Client"]
        Mirror["gfl-mirror<br/>Geo-Aware Concurrent Mirror Probing + Fallback"]
        Download["gfl-download<br/>Resumable Image Fetcher + GFLCACHE Offline Prefetcher"]
        Agent["gfl-agent<br/>Static musl Target-Side Provisioning, To-Go Init & Storage Guard"]
        Adapter["gfl-adapter<br/>Ubuntu / Fedora / Bazzite Payloads + Embedded gfl-agent"]
        Usb["gfl-usb<br/>Pure-Rust GPT / FAT32 / ISO9660 / exFAT / zstd Streamer & Verifier"]
        Engine["gfl-engine<br/>Shared Build, Download & Flash Orchestration"]
    end

    subgraph Platform["Host Platform Layer (gfl-platform)"]
        Preflight["Read-Only Hardware Pre-Flight<br/>UEFI / Secure Boot / GPU / VMD / RAM / Free Space"]
        DiskEngine["Physical USB & SSD Engine<br/>Bus Verification / 4K Random-Write Benchmark / Raw Sector I/O"]
    end

    DesktopUI --> Core
    CLI --> Core
    WebHub -. "#r= / goforlinux:// / .gfl.json" .-> DesktopUI
    WebHub -. "#r= / .gfl.json" .-> CLI
    Core --> Platform
```

## 3. 代码仓库结构

```text
├── AGENTS.md                        # 工程宪法（基本原则与文档导航）
├── apps/
│   └── desktop/
│       ├── src-tauri/               # Tauri v2 桌面后端与按需提权 helper
│       └── web/                     # React 19 + TypeScript + Tailwind v4 工作台与在线配方工坊
├── catalog/
│   ├── catalog.v1.json              # 发行版、镜像源池、场景套装与精选应用目录（单一事实源）
│   └── catalog.v1.json.minisig      # Minisign Ed25519 目录签名
├── crates/
│   ├── gfl-schema/                  # 核心数据结构、配方编解码与输入校验
│   ├── gfl-http/                    # 共享安全 HTTP 客户端工厂与重定向防护
│   ├── gfl-mirror/                  # 分区域并发镜像测速与安全重定向策略
│   ├── gfl-catalog/                 # 双公钥环验签加载器、内置扩展项与 Flathub 搜索
│   ├── gfl-download/                # 多源断点续传下载器与 GFLCACHE 离线仓库预拉取
│   ├── gfl-agent/                   # 目标机端静态 musl 运维代理（装机编排/To-Go/守卫/自检）
│   ├── gfl-adapter/                 # 薄声明式发行版配置生成与内嵌 gfl-agent 打包
│   ├── gfl-usb/                     # 纯 Rust GPT/FAT32/ISO9660/exFAT 写盘、zstd 流式直刷与回读校验
│   ├── gfl-platform/                # Windows / Linux / macOS 硬件预检、外置盘枚举与 4K 随机写测速
│   ├── gfl-engine/                  # 桌面端与 CLI 共用的端到端编排与下载刷盘引擎
│   ├── gfl-cli/                     # 命令行入口 (`gfl`)
│   └── gfl-testkit/                 # 本地可编程 HTTP 测试桩服务
├── docs/                            # 架构、实现规范、权衡、验证指南、上游契约与案例文档
├── scripts/
│   ├── build-togo-image.sh          # Linux To Go `.raw.zst` 系统底包构建脚本（含构建期 L0 门禁）
│   ├── check-code-hygiene.py        # Rust/TS LOC 与零 too_many_arguments 静态卫生门禁
│   ├── check-windows-pe-imports.py  # Windows MSVC PE 标准+延迟加载导入表静态门禁
│   ├── sync-flathub-index.mjs       # Top-500 Flathub 静态索引同步脚本（动态读取目录与预设种子）
│   ├── verify-upstream-contracts.py # L0 静态契约与上游制品检查器
│   ├── verify-fast-kvm.py           # L2 无头遥测微 KVM 验证工具
│   ├── verify-heavy-kvm.sh          # 真实发布 To-Go 镜像 KVM + Secure Boot 验收脚本
│   ├── verify-full-matrix-kvm.py    # 完整 KVM + OVMF Secure Boot 矩阵回归工具
│   ├── verify-ui-playwright.mjs     # Chromium + Playwright + axe-core WCAG 2.1 AA UI 审计脚本
│   ├── verify-windows-hyperv.ps1    # Windows 11 原生 MSVC + Hyper-V Gen 2 双端综合验收门禁
│   ├── verify-windows-kvm.py        # Windows KVM E2E 自动化验证脚本
│   └── win_gui_uac_e2e.py           # Windows GUI + UAC 交互自动化验证驱动
└── tests/
    ├── fixtures/                    # 多发行版（Ubuntu/Fedora/Bazzite/To-Go）与多区域参考配置样例
    ├── e2e-docker/                  # L1 目标版本容器断网仿真与桌面 ABI / 离线 Flatpak 检查
    └── e2e-qemu/                    # QEMU + KVM + OVMF 本地启动脚本
```

## 4. 核心子系统

### 4.1 区域镜像并发测速与离线包预打包（`gfl-mirror` & `gfl-download`）
- **多源池独立测速**：按所选 `RegionProfile` 对 `iso`、系统包源（`apt` / `dnf`）、`rpmfusion` 与 `flathub` 并发发起连通性与 `256 KiB Range` 吞吐测试，输出有序镜像列表并在末尾保留官方源作为回退。
- **`GFLCACHE` 离线软件随盘打包**：启用离线预打包后，宿主端在制盘前预先下载并校验所选 Flathub 静态增量对象（OSTree GVariant Static Deltas）与 `.deb`/`.rpm` 安装包，写入独立的 `GFLCACHE` FAT32 分区，使目标电脑在安装或首次启动阶段直接从本地 USB 总线完成离线安装。

### 4.2 自适应 UEFI 安装盘引擎与写后回读校验（`gfl-usb`）
- **自适应单/双分区布局**：
  - 当官方 ISO 内所有单文件均 `< 4 GiB` 时，生成 `GPT` + 单一 `FAT32` 分区（卷标 `GOFORLINUX`）；
  - 当包含 `>= 4 GiB` 大文件（如现代 Live 镜像或原子系统镜像）时，自动切换为 `GPT` + `96 MiB` `FAT32` 引导分区（`GFLBOOT`）+ `ISO 9660 Level 3` 数据分区（`GOFORLINUX`），并按需在尾部附加 `GFLCACHE` 分区。
- **UEFI Secure Boot 兼容**：原样保留上游微软签名 `EFI/BOOT/BOOTX64.EFI`（`shimx64.efi`）与 `grubx64.efi`，仅生成清晰的英文 `grub.cfg` 引导菜单并保留原始启动菜单子项。
- **写后完整性校验（`verify_usb_image`）**：写盘时同步记录 `/gfl/flash-manifest.json`，在释放物理设备句柄前自动回读核验主备 GPT 头 CRC-32 以及核心引导文件和无人值守清单的 SHA-256 摘要。
- **一键容量恢复**：支持将多分区启动盘重新格式化为单一满容量 `FAT32`（`<= 32,000 MiB`）或纯 Rust 构建的 `exFAT`（`> 32,000 MiB`）日常存储盘。

### 4.3 `Linux To Go` 随身固态工作站引擎（`OutputMode::LinuxToGo`）
- **外置盘准入与闪存调优**：要求外置盘物理容量 `>= 32 GB`，并提供约 1 秒、绕过系统页缓存的无损 QD4 `4 KiB` 随机写入测速（Windows `FILE_FLAG_NO_BUFFERING` + 末尾单次 `FlushFileBuffers`、Linux `O_DIRECT` + `fsync`、macOS `F_NOCACHE` + `F_FULLFSYNC`），以 `>= 5.0 MB/s` 区分高速 USB SSD 与普通慢速闪存盘。系统内部配置 `btrfs compress=zstd:1,noatime,ssd`、纯内存 `zram` 与 `journald` `64M` 日志上限。
- **`.raw.zst` 流式写盘与分区重定位**：由 `.github/workflows/build-togo-images.yml` 与 `scripts/build-togo-image.sh` 基于上游官方源构建 `.raw.zst` 预装底包；客户端通过原生多线程 `zstd` 边解压边写入目标 SSD，将备用 GPT 分区表重定位至磁盘物理末尾，在尾部划出 `GFLSEED`（`32 MiB` FAT32）与可选 `GFLCACHE` 分区，并将第 2 分区 `GFLROOT` 扩展至中间全部可用空间，使用标准可移动介质路径 `/EFI/BOOT/BOOTX64.EFI` 独立引导。
- **首次启动配置注入与跨机漫游**：首次开机在显示管理器启动前由 `gfl-togo-early.service` 在线扩展 `GFLROOT` 文件系统容量，应用用户账户、密码哈希、语言时区、Wi-Fi、SSH 公钥及 `GFLCACHE` 离线软件包，随后清理 `GFLSEED` 分区；系统预置通用 `initramfs` 与动态 Wayland KMS 图形栈，默认不自动挂载宿主电脑内置硬盘并关闭系统休眠。

### 4.4 跨平台硬件预检与按需提权（`gfl-platform` & `src-tauri`）
- **零权限宿主预检**：在 Windows、Linux 与 macOS 上以普通用户权限检测 UEFI / Legacy 固件模式、Secure Boot 状态、显卡厂商、Intel RST/VMD 状态、Windows 快速启动与 BitLocker 状态、物理内存与本地缓存可用空间。
- **最小权限写盘模型**：桌面主进程始终以普通用户权限运行；仅在执行物理 USB 读写、容量恢复或测速时按需拉起受令牌与对端身份校验保护的 `--gfl-helper` 子进程（Windows UAC、Linux `UDisks2` D-Bus / Polkit `pkexec`、macOS `osascript`）。

## 5. 自动化质量门禁与多平台分发

- **分层验证与持续集成**：从静态契约检查（L0）、目标版本容器仿真（L1）、无头微 KVM 门禁（L2）到完整 KVM 回归与上游漂移巡检（L3）的当前实现与命令见 [verification.md](./verification.md)。
- **三端发布流水线（`.github/workflows/release-windows.yml`）**：并行构建 Windows（`.exe` 安装包、便携版、`.msi`）、macOS Apple Silicon（`.dmg`）与 Linux x86_64（`.deb`、`.rpm`）桌面客户端及三端 `gfl` CLI，汇总生成 `SHA256SUMS.txt` 与 GitHub SLSA 构建溯源证明。
