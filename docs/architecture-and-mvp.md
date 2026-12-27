# GoForLinux — 系统架构说明（v2 Clean Core）

> **文档导航**：[AGENTS.md](../AGENTS.md)（工程宪法与基本原则）、[schemas.md](./schemas.md)（核心数据契约）、[distro-adapters.md](./distro-adapters.md)（发行版适配器实现）、[verification.md](./verification.md)（构建与验证实现）、[design-tradeoffs.md](./design-tradeoffs.md)（架构权衡）、[case-studies.md](./case-studies.md)（故障模式案例）、[UPSTREAM_CONTRACTS.md](./UPSTREAM_CONTRACTS.md)（当前上游契约快照）
>
> 本文档描述 **v2 Clean Core** 的当下系统架构与模块边界；如未来演进出更简洁或更可靠的架构，应在符合工程宪法的前提下直接替换并同步更新本文档。

## 1. 设计目标与产品边界

GoForLinux 面向希望零门槛装好、开箱即用桌面 Linux 的普通电脑用户、开发者与实验室机房管理员，提供 Windows 10/11 (x64 MSVC) 与 Linux (x86_64) 原生桌面客户端（macOS Apple Silicon 保持 CI 绿线）、[在线配方工坊](https://beingnoability.github.io/GoForLinux/)与无头命令行工具 `gfl`。

核心架构遵循四项解耦原则：
- **单一旗舰双形态（装机盘 + 随身 Linux To Go）+ 通用直刷**：Phase 1 将旗舰全托管深度适配收敛至 **Ubuntu 26.04 LTS (Clean Flatpak Edition)**（`26.04.1` `resolute`、Linux 7.0、GNOME 50 纯 Wayland、底部 `ubuntu-dock`、6 重零 Snap 体验护栏、原生 IBus 中文输入法、Canonical 预签名 NVIDIA），同时原生支持 **GPT 三分区 UEFI 装机盘** 与 **GPT 四分区零黄金镜像便携式 Linux To Go（`>= 64 GiB` 外置 SSD，首次上电自动物化持久化根分区、6 层宿主机硬盘/NVRAM/BitLocker 隔离、跨系统共享 exFAT + 永久离线救援）**；其他任意 Linux ISO 通过 **Tier-2 `RawIsoPassThrough`**（纯 Rust 逐字节流式直刷 + 写后回读校验）零维护兼容。
- **核心无头化**：配置校验、镜像测速、OpenPGP 验签、纯 Rust `resolvo` APT 求解、无压缩数据块 SquashFS 打包、GPT 三分区构建、流式写盘与绕过页缓存回读校验全部位于零 C 依赖的纯 Rust 工作区（`crates/*`），桌面端与 CLI 共用同一套引擎。
- **零明文凭据与最小特权**：U 盘上不再落盘明文 Wi-Fi/代理凭据（改用 `GFLSEC01` Argon2id + ChaCha20-Poly1305 封装 `secrets.age` + 首次 GDM 登录自毁式 PAM 解锁）；桌面主进程常驻普通用户权限，独立极简 `gfl-helper` 仅暴露 5 项特权原语。
- **中英双语精简表面**：前端聚焦 `en` / `zh-CN` 双语与 4 步极简工作台（系统 → 应用 → 账户与网络 → 预检、双系统修复与制盘），所有 Rust 生产文件 `<= 1,000 LOC`、TS/TSX 文件 `<= 600 LOC`（零豁免清单）。

## 2. 总体架构图

```mermaid
flowchart TB
    subgraph Clients["User Surfaces (Bilingual en / zh-CN & Headless CLI)"]
        DesktopUI["Desktop Workbench (Tauri v2 · 4-Step Wizard + DualBootDoctor)"]
        WebHub["Online Recipe Workshop (GitHub Pages · Zero-Secret #r= & QR)"]
        CLI["Headless CLI (gfl)"]
        Helper["Standalone Minimal gfl-helper (5 Privileged Primitives)"]
    end

    subgraph Core["Pure-Rust Zero-C Core Workspace"]
        Schema["gfl-schema<br/>UserIntent / GflRecipe / RemoteCatalog / GFLSEC01 AEAD Vault / NM Renderer"]
        Catalog["gfl-catalog<br/>Minisign Ed25519 Dual-Key Verification + Flathub Client"]
        Mirror["gfl-mirror<br/>Geo-Aware Concurrent Mirror Probing + Official Fallback"]
        Download["gfl-download<br/>Embedded OpenPGP Keyrings / .deb EFI Extractor / resolvo APT Solver / SquashFS 4.0 + Flathub OSTree"]
        Agent["gfl-agent<br/>Static musl Target Agent: pam-unlock / stage-vault / Two-Stage First-Boot / L2G materialize-togo & isolate-host"]
        Adapter["gfl-adapter<br/>Ubuntu 26.04 Subiquity CIDATA + L2G Stage-0 + Embedded Static musl gfl-agent"]
        Usb["gfl-usb<br/>Pure-Rust GPT-3 Installer & GPT-4 Linux To Go (FAT32 CIDATA + Raw ISO + exFAT GFL_VAULT + P4 Root) & Fake-Capacity Probe"]
        Engine["gfl-engine<br/>Shared Build, Paired EFI Acquisition, Download & Flash Orchestration"]
    end

    subgraph Platform["Host Platform Layer (gfl-platform)"]
        Preflight["Read-Only Hardware Pre-Flight<br/>UEFI / Secure Boot / GPU / VMD / ESP Free Space / Internal Disk Anchors"]
        DiskEngine["Physical USB Engine & Dual-Boot Ops<br/>PnP Bus Verification / Restart Manager Lock Diagnostics / O_DIRECT & NO_BUFFERING / Fast Startup & UEFI Order"]
    end

    DesktopUI --> Core
    DesktopUI -. "Hardened IPC (D:P SDDL / Polkit)" .-> Helper
    Helper --> Core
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
│       ├── src-tauri/               # Tauri v2 桌面后端（含 Linux NVIDIA+Wayland WebKit 守卫与按需提权）
│       └── web/                     # React 19 + TypeScript + Tailwind v4 4 步工作台与在线配方工坊
├── catalog/
│   ├── catalog.v1.json              # Ubuntu 26.04 LTS 旗舰目录、镜像源池、4 级应用分类与精选套件（单一事实源）
│   └── catalog.v1.json.minisig      # Minisign Ed25519 目录签名
├── crates/
│   ├── gfl-schema/                  # 核心契约、GFLSEC01 AEAD 加密保险库、统一 NetworkManager 渲染器与校验
│   ├── gfl-http/                    # 共享安全 HTTP 客户端工厂与重定向/强制门户防护
│   ├── gfl-mirror/                  # 分区域并发镜像测速与安全回退策略
│   ├── gfl-catalog/                 # 双公钥环 Minisign 验签加载器与 Flathub 搜索客户端
│   ├── gfl-download/                # 嵌入式 OpenPGP 钥匙环、.deb EFI 提取、resolvo APT 求解、SquashFS 4.0 与 OSTree 离线仓
│   ├── gfl-agent/                   # 目标机端静态 musl 代理（pam-unlock / stage-vault / 两阶段首启 / 零 Snap / 守卫 / 自检）
│   ├── gfl-adapter/                 # Ubuntu 26.04 声明式 CIDATA 载荷与内嵌静态 musl gfl-agent
│   ├── gfl-usb/                     # 纯 Rust GPT 三分区、exFAT 连续文件写入、假容量尾扇区探测与 4K 对齐绕缓存回读校验
│   ├── gfl-platform/                # 跨平台硬件/ESP 预检、磁盘枚举、Restart Manager 占锁诊断与双系统修复原语
│   ├── gfl-engine/                  # 桌面端、CLI 与 gfl-helper 共用的端到端编排引擎
│   ├── gfl-helper/                  # 独立极简提权助手（严格 7 项原语 + 硬化 SDDL + 同目录/Authenticode 对端鉴权）
│   ├── gfl-cli/                     # 命令行入口 (`gfl`)
│   └── gfl-testkit/                 # 本地可编程 HTTP 测试桩服务
├── packaging/
│   └── linux/                       # Linux Polkit policy (`io.github.beingnoability.goforlinux.policy`)
├── docs/                            # 架构、契约、适配器、验证、权衡、上游快照与评审台账
├── scripts/
│   ├── check-code-hygiene.py        # Rust <= 1,000 / TS <= 600 LOC（零豁免）与零 too_many_arguments 卫生门禁
│   ├── check-windows-pe-imports.py  # Windows MSVC `+crt-static` PE 导入表门禁（覆盖 gfl/gfl-helper/desktop）
│   ├── verify-upstream-contracts.py # L0 静态契约与上游制品检查器
│   ├── verify-ui-playwright.mjs     # 真实 Chromium + Playwright + axe-core WCAG 2.1 AA 三视口审计
│   └── verify-windows-hyperv.ps1    # Windows 11 原生 MSVC + Hyper-V Gen 2 验收脚本
└── tests/
    ├── fixtures/                    # Ubuntu Global / CN 参考配置夹具
    ├── e2e-docker/                  # L1 Ubuntu 26.04 真实容器断网 E2E 套件
    └── e2e-qemu/                    # QEMU + KVM + OVMF 本地启动脚本
```

## 4. 核心子系统

### 4.1 宿主端 OpenPGP 供应链与零 C 依赖离线仓库（`gfl-download`）
- **内置固定指纹 OpenPGP 钥匙环（`openpgp.rs`）**：内嵌 Ubuntu CD Image、Ubuntu Archive、Microsoft APT、Google Linux APT 与 Flathub OSTree 官方公钥并钉死 40 位主指纹，使用纯 Rust `pgp` 强制校验 Ubuntu `SHA256SUMS.gpg`、APT `InRelease` 与 Flathub `summary.idx.sig`（`ostree.gpgsigs`）。
- **配对 Ubuntu 26.04 EFI 二进制自动获取（`deb_extract.rs`）**：绕过官方 ISO 内仅硬编码 `CD001` 的 `grubx64.efi`，从 GPG 验签的 `resolute` APT 仓库拉取 `shim-signed`（`shimx64.efi.dualsigned` + `mmx64.efi`）与 `grub-efi-amd64-signed`（`grubx64.efi.signed`），纯 Rust `ar`+`tar`+`zstd`/`xz`/`gz` 解包并本地缓存。
- **纯 Rust `resolvo` APT 求解 + 无压缩 SquashFS 4.0 打包（`apt_solver.rs`, `squashfs.rs`）**：直接用 `hadris-iso` 读取本地 Ubuntu ISO 内 `casper/minimal.manifest.full` 锁定 1,500+ 基础包零下载，仅求解缺失的 Tier-0 与厂商 `.deb` 闭包（显式拉黑 `gnome-software-plugin-snap`），并通过 `backhand`（GZIP SuperBlock ID=1 + 零压缩存储块）打包为任意主线 Linux 内核可原生 `mount -t squashfs -o ro,loop` 挂载的 `apt-local.sqfs`。

### 4.2 GPT 三分区装机盘 / GPT 四分区便携式 Linux To Go 与假容量/绕缓存校验（`gfl-usb`）
- **GPT 三分区装机盘布局（零改盘 + 原生 UEFI Secure Boot）**：
  - **`P1`（`96 MiB`，`EF00` EFI System，FAT32 卷标 `CIDATA`）**：配对微软/Canonical 签名 `shim` + `grubx64.efi`、`EFI/ubuntu/grub.cfg`、`user-data`、`meta-data`、`gfl/payload/*`（含加密 `secrets.age` 与 `gfl-agent`）与 `/gfl/flash-manifest.json`；对 Windows Explorer 自动隐藏。
  - **`P2`（`LINUX_FILESYSTEM_DATA`，1 MiB 对齐）**：100% 逐字节未修改的官方 `ubuntu-26.04.1-desktop-amd64.iso` 原始镜像，对 Windows Explorer 自动隐藏。
  - **`P3`（`BASIC_DATA`，剩余容量 `>= 64 MiB`，卷标 `GFL_VAULT`）**：纯 Rust 微软 exFAT Rev 1.00 连续无碎片文件分区（`NoFatChain=1`，突破 FAT32 4 GiB 限制），存放 `apt-local.sqfs` / `flatpak-repo.sqfs` 与 `gfl-cache-manifest.json`（已通过 `exfatprogs 1.3.2 fsck.exfat -n` 零错误验证）。
- **GPT 四分区零黄金镜像 Linux To Go 布局（`OutputMode::LinuxToGo`，`>= 64 GiB` 外置盘）**：
  - **`P1`（`512 MiB`，`EF00` FAT32 `CIDATA`）**：永久 `/boot/efi` + Stage-0 引导与离线救援载荷（对 Windows 隐藏）。
  - **`P2`（`LINUX_FILESYSTEM_DATA`，原样官方 ISO）**：首次上电离线物化来源与永久离线救援镜像（对 Windows 隐藏）。
  - **`P3`（`BASIC_DATA`，exFAT `GFL_VAULT`，默认 `8 GiB`，自动为 `P4` 保留 `>= 40 GiB`）**：Windows 唯一可见盘符；Stage-1 消费完毕后自动清理 `.sqfs` 暂存并保留 `README-SHARE.txt` 成为跨系统共享盘。
  - **`P4`（`LINUX_FILESYSTEM_DATA`，剩余容量 `GFL_ROOT`）**：刷盘期仅清零首尾 `4 MiB`，首次启动由静态 `gfl-agent materialize-togo` 在同盘 Disk GUID + PARTUUID + nonce 强验后离线物化持久化 Ubuntu 26.04 LTS，并经 `S5` 单次原子重命名切换引导；后续每次启动由 `gfl-agent isolate-host` 动态隔离宿主机内置磁盘。
- **假容量 U 盘探针与绕缓存写后校验**：写盘前通过 `probe_fake_capacity_tail_lba` 在关键 LBA 写入随机 nonce 并跨缓存回读拦截扩容假盘；写后通过 `flush_os_cache`（Linux `BLKFLSBUF` / Windows `FlushFileBuffers`）+ 4K 对齐绕页缓存句柄（`FILE_FLAG_NO_BUFFERING` / `O_DIRECT`）逐字节核验 GPT、P1 载荷、P2 整盘 ISO 与 P3 `GFL_VAULT` SHA-256。

### 4.3 零权限预检、双系统医生与独立极简提权助手（`gfl-platform` & `gfl-helper`）
- **只读 ESP 空间与内置盘锚点探测**：Windows 通过 `FindFirstVolumeW` + `GetDiskFreeSpaceExW` 在**不分配盘符、不修改任何系统状态**的前提下直读 ESP 剩余空间（`< 40 MiB` 警告、`< 30 MiB` 阻断）与内置硬盘列表（含双系统所需未分配空间公式 `max(30 GiB, 25 GiB + 2.2 × vault)`）；前端 `DualBootDoctor` 提供一键关闭 Windows 快速启动与一键修复 UEFI 启动顺序。
- **Windows 占锁进程诊断**：卷锁竞争失败时动态加载 `System32\rstrtmgr.dll`（Restart Manager）直接回报具体占锁进程名与 PID。
- **独立 `gfl-helper` 进程**：严格收口至 7 个提权原语（`probe-preflight`、`read-wifi`、`read-wifi-detailed`、`flash-and-verify`、`restore-usb`、`fix-uefi-boot-order`、`set-fast-startup`），采用无 `OW` 继承的 `D:P(A;;GA;;;SY)(A;;GA;;;BA)` 管道 ACL、对端 PID/Session/同目录镜像与 `WinVerifyTrust` 双重鉴权，Linux 端配套标准 Polkit `auth_admin` 策略。
