# GoForLinux

**[English](README.md)** | **简体中文**

GoForLinux 是一款跨平台 Linux 启动盘与随身系统制作工具，提供 Windows、macOS、Linux 桌面客户端、[在线配方工坊](https://beingnoability.github.io/GoForLinux/)与 `gfl` 命令行工具。你可以在界面中预先选好发行版、系统语言、输入法、显卡驱动、Wi-Fi、高速镜像源与常用桌面软件，一步生成**预配置 UEFI 安装 U 盘**或**即插即用的 `Linux To Go` 移动固态系统盘**。

- **在线配方工坊（免安装网页版）**：[https://beingnoability.github.io/GoForLinux/](https://beingnoability.github.io/GoForLinux/) — 在浏览器中挑选发行版与软件组合（零敏感凭据），一键生成 `#r=` 分享链接或二维码并直接唤醒桌面客户端。
- **下载桌面客户端与 CLI**：[GitHub Releases 最新版](https://github.com/BeingNoAbility/GoForLinux/releases/latest)（支持 Windows x64、macOS Apple Silicon 与 Linux x86_64）

## 支持分层与使用方式

### Tier 1 — 核心主力场景（推荐）
1. **预配置 UEFI 安装 U 盘（装机与双系统）**
   基于官方原版 ISO 制作兼容 UEFI Secure Boot 的安装启动盘（支持 **Ubuntu 26.04 LTS**、**Fedora KDE Plasma 45**、**Bazzite KDE / NVIDIA RTX**）。语言、账户、Wi-Fi、软件源、显卡驱动、输入法与所选应用均在安装过程中自动配置，安装界面停在磁盘确认页，由你选择目标硬盘或双系统空闲分区。
2. **`Linux To Go` 随身固态系统（外置 USB SSD 即插即用）**
   将完整的持久化 Linux 桌面直接写入 32 GB 以上的 USB 3.2 固态 U 盘或 NVMe 移动固态硬盘（PSSD）。无需改动电脑内置硬盘分区，插上任意 x86_64 电脑即可通过开机启动菜单进入个人工作站，日常文件与安装的软件随盘保存。

### Tier 2 — 进阶与 Beta 场景
3. **Ventoy 多配方共存、虚拟机种子与全自动清盘（Beta）**
   已做好 Ventoy 多系统盘的用户无需重新格式化，可直接向盘内追加一套或多套自动安装配方（同一份官方 ISO 可并存多套不同配置）；虚拟化用户可导出约 1 MiB 的 `CIDATA` / `OEMDRV` 应答种子镜像或完整 `.img` 虚拟启动盘；机房/重装用户可按需启用单内置盘守护的全自动清盘启动项。

## 支持的发行版

| 发行版 | 桌面环境 | 显卡与安全启动支持 | 适用场景 |
| :--- | :--- | :--- | :--- |
| **Ubuntu 26.04 LTS Desktop** | GNOME（可选类 Windows 底部任务栏） | 内置官方签名 NVIDIA 驱动，开箱支持 Secure Boot | 日常办公、全栈/AI 开发、老电脑翻新、高兼容性双系统 |
| **Fedora KDE Plasma 45** | KDE Plasma 6（原生底部任务栏 + Wayland VRR） | 现代开源 Mesa 图形栈；NVIDIA 独显在 Secure Boot 下提供桌面 MOK 注册指引 | 熟悉 Windows 操作习惯的用户、现代硬件笔记本与高刷显示器 |
| **Bazzite Desktop (KDE)** | KDE Plasma 6（Fedora Atomic 不可变桌面） | 预集成 AMD / Intel 游戏图形栈、Steam、Proton、GameMode 与解码器 | A 卡 / 核显游戏主机、客厅迷你主机、追求稳定原子更新的日常桌面 |
| **Bazzite Desktop (NVIDIA RTX)** | KDE Plasma 6（Fedora Atomic 不可变桌面） | 预集成 NVIDIA Open 独显驱动、Steam、Proton 与 Wayland 高刷支持 | RTX 20/30/40/50 及 GTX 16 系独显游戏玩家，开机即用免等待驱动编译 |

## 下载与安装

| 运行平台 | 安装包文件 | 说明 |
| :--- | :--- | :--- |
| **Windows 10 / 11 (x64)** | `GoForLinux-setup-x64.exe`（推荐） | 图形化桌面安装包，自动关联 `goforlinux://` 配方唤醒链接 |
| **Windows 10 / 11 (x64)** | `GoForLinux-portable-x64.exe` / `GoForLinux-x64.msi` | 单文件免安装便携版 / 机房批量部署 MSI 安装包 |
| **macOS (Apple Silicon)** | `GoForLinux-macos-arm64.dmg` | M 系列 Mac 原生桌面客户端，可制作供 x86_64 PC 引导的安装盘与随身固态盘 |
| **Linux (x86_64)** | `GoForLinux-linux-amd64.deb` / `GoForLinux-linux-x86_64.rpm` | Ubuntu/Debian (`.deb`) 与 Fedora (`.rpm`) 桌面安装包 |
| **命令行工具 (`gfl`)** | `gfl.exe` / `gfl-macos-arm64` / `gfl-linux-x86_64` | 单文件无头命令行程序，适合实验室批量分发、服务器运维与自动化脚本 |

首次运行提示：
- **Windows**：若弹出 Windows Defender SmartScreen 提示，点击 **更多信息 -> 仍要运行**；程序平时以普通权限运行，仅在写入物理磁盘时请求管理员授权。
- **macOS**：将应用拖入“应用程序”后，如遇 Gatekeeper 提示未公证，可在终端执行一次 `xattr -cr /Applications/GoForLinux.app`。
- **校验文件完整性**：每个版本均附带 `SHA256SUMS.txt` 与 GitHub 构建证明（可通过 `gh attestation verify <文件名> --repo BeingNoAbility/GoForLinux` 验证）。

## 快速上手

### 方式一：制作 `Linux To Go` 随身固态工作站

1. **连接高速外置盘**：插入容量 **32 GB 以上**（推荐 128 GB – 1 TB）的 USB 3.2 固态 U 盘或 NVMe 移动固态硬盘盒；若硬盘盒被识别为外置固定盘，在步骤 4 设备列表下方点击 **“显示外置移动固态硬盘”**。
2. **四步定制与 1 秒测速**：在步骤 1（**系统与场景**）选择 **`Linux To Go 随身固态系统`** 及发行版，步骤 2 挑选常用软件，步骤 3 设置账号与联网，在步骤 4（**核对与制作**）点击运行 1 秒 `4K` 随机写入测速（达标线 `>= 5.0 MB/s`，避免慢速普通 U 盘卡顿）。
3. **刷写并开机启动**：点击开始制作，多线程 `zstd` 流式写入完成后将移动固态硬盘插在电脑 USB 3.2 / 雷电接口上，开机按主板启动菜单热键选中该外置 SSD。首次启动会自动将系统分区扩展至整块固态盘容量，并导入账号、Wi-Fi 与离线软件。

### 方式二：制作 Windows + Linux 双系统安装 U 盘

1. **在步骤 4 按装机清单检查本机**：
   - 在步骤 4 顶部选择 **“给当前这台电脑装”** 即可使用交互式 3 步装机准备清单（含 Windows 快速启动、BitLocker、Intel VMD 安全模式切换指引与 `bcdedit` 一键复制、以及重新检测本机按钮）；若给另一台电脑做盘，切至 **“给另一台电脑做盘”** 即可隐藏本机告警。
   - 打开 Windows **磁盘管理**（`diskmgmt.msc`）压缩出 60 GB+ 的黑色 **“未分配（Unallocated）”** 空间，并在 **电源选项**（`powercfg.cpl`）关闭 **“快速启动”**。
2. **定制并写入 U 盘**：打开 GoForLinux 客户端（支持从[在线配方工坊](https://beingnoability.github.io/GoForLinux/)通过 `goforlinux://` 链接一键唤醒，或在 **配方与分享 -> 从剪贴板粘贴** 导入 `#r=` 链接），填写用户名并两次确认开机密码，按盘符与卷标选中 8 GB+ U 盘（若需开启可选离线软件随盘打包，建议 16 GB+），点击 **开始制作**。写入完成后会自动回读校验分区表与引导文件完整性。
3. **扫码备忘并重启安装**：在独立完工引导页选择目标电脑品牌（支持华硕、联想、ThinkPad、戴尔、惠普、宏碁、微星、技嘉等），用手机扫描 `168×168` 离线小抄二维码保存启动热键与目标语言选盘指引；重启进入 **`GoForLinux: Safe Preconfigured Install`** 并选择留出的空闲空间即可。

## 核心功能

- **区域镜像并发测速与可选 `GFLCACHE` 离线软件随盘打包**：根据所选区域（全球、中国大陆、日本、韩国）并发探测最快的系统镜像、APT/DNF 软件源与 Flathub 源；**离线预打包（`GFLCACHE`）默认关闭**以适配常规 8 GB U 盘（系统安装/首次启动时自动联网装齐软件），在 16 GB+ U 盘上可按需开启以实现装机现场 100% 离线秒装。
- **开箱即用的桌面、显卡与游戏环境**：自动配置 NVIDIA / AMD 显卡驱动、MP4/H.264/HEVC 音视频解码器、高分屏缩放与可变刷新率（VRR）、32 位 Vulkan / GameMode / MangoHud 游戏环境；内置 `gfl-ntfs-steam-helper` 助手，方便双系统玩家直接复用 Windows NTFS 硬盘上的 `SteamLibrary` 游戏库。
- **多语言输入法与开发者工具链**：一键配齐拼音、日语 Mozc、韩语 Hangul 输入法与高清中日韩字体渲染；可选预装 Git / C/C++ / CMake / Python / `ripgrep` / JetBrains Mono 编译套件、Rootless Podman 或 Docker Engine、SSH 登录公钥以及 `~/dotfiles` 公开配置仓库克隆。
- **在线配方工坊（Top-500 静态 Flathub 索引）与零隐私静默导入**：网页版内置 500 款热门 Flathub 静态索引与真实图标（按需通过 `scripts/sync-flathub-index.mjs` 同步刷新；移动端自动隐藏桌面包并突出大热区复制/二维码），桌面端支持 `goforlinux://` 协议直达与手动粘贴导入（绝不后台静默读取剪贴板）。
- **独立「磁盘与缓存工具」与供应链加固**：在独立工具抽屉中管理本地镜像 / `GFLCACHE` 缓存并一键将启动盘恢复为完整容量 `FAT32` / `exFAT` U 盘；目录更新采用 Ed25519 Minisign 公钥环验签，自有 Linux To Go 产线支持不可变日期快照（`togo-YYYY-MM-DD`）与 `SHA256SUMS.minisig` 强制验签。

## 命令行 (`gfl`) 常用示例

```bash
# 查看当前区域的发行版、场景套装与精选软件目录
gfl catalog --region cn

# 从在线配方链接快速生成本地配置模板
gfl init-intent --recipe "https://beingnoability.github.io/GoForLinux/#r=..." --user alex --out intent.json

# 检测外置移动固态盘的 4K 随机写入速度，并刷写 Linux To Go 随身系统（含离线软件包）
gfl benchmark-disk --disk /dev/sdb --allow-fixed-usb
gfl flash-togo --intent intent.json --disk /dev/sdb --allow-fixed-usb --bundle-packages --yes

# 刷写标准 UEFI 安装 U 盘、校验 U 盘引导完整性，或恢复为完整容量普通 U 盘
gfl flash-usb --intent intent.json --iso ./ubuntu-26.04.1-desktop-amd64.iso --disk /dev/sdb --yes
gfl verify-usb --disk /dev/sdb
gfl restore-usb --disk /dev/sdb --label USB_DRIVE --yes

# 查看或移除 Ventoy 启动盘上已登记的自动安装配方
gfl ventoy-list --dir /Volumes/Ventoy
gfl ventoy-remove --dir /Volumes/Ventoy --template /gfl/ventoy/ubuntu-26.04-lts-desktop--alex-safe.yaml
```

## 从源码构建与本地测试

环境要求：Rust stable 工具链（含 `x86_64-unknown-linux-musl` 目标，用于编译内嵌进目标系统的静态 `gfl-agent`）、Node.js 22+（Linux 构建 Tauri 桌面端需安装 `libwebkit2gtk-4.1-dev`、`libayatana-appindicator3-dev` 等系统依赖）。

```bash
# 1. 编译静态 musl 目标机运维代理 gfl-agent（供 gfl-adapter 嵌入）
rustup target add x86_64-unknown-linux-musl
cargo build --locked -p gfl-agent --profile release-agent --target x86_64-unknown-linux-musl

# 2. 运行前端单元测试、类型检查与 Desktop / Web Recipe Studio 双模式构建
cd apps/desktop/web && npm ci && npm test && npm run typecheck && npm run build:desktop && npm run build:web

# 3. 运行 Rust 双工作区格式检查、Clippy 静态检查与测试套件
cargo fmt --all -- --check
cargo fmt --manifest-path apps/desktop/src-tauri/Cargo.toml --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo clippy --locked --manifest-path apps/desktop/src-tauri/Cargo.toml --all-targets -- -D warnings
CI=true cargo test --locked --workspace
cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml

# 4. 运行基于目录动态派生的容器 E2E（Ubuntu 26.04 + Fedora 45）、KVM + OVMF Secure Boot 与 Windows MSVC/Hyper-V 验收
./tests/e2e-docker/run-agent-tests.sh
cargo test --locked -p gfl-usb --test qemu_secure_boot -- --ignored --nocapture
./scripts/verify-heavy-kvm.sh --distro ubuntu-26.04-lts-desktop
# Windows 10/11 实机 (PowerShell):
# .\scripts\verify-windows-hyperv.ps1 -RunLiveCatalog -RunLinuxHyperV
```

深入技术细节可参阅：[系统架构说明](docs/architecture-and-mvp.md)、[数据契约 (`docs/schemas.md`)](docs/schemas.md) 与 [发行版适配器规范 (`docs/distro-adapters.md`)](docs/distro-adapters.md)。

## 赞助支持

GoForLinux 是一款免费开源项目。如果这个工具为你节省了折腾时间或帮你顺利迁移到 Linux，欢迎通过以下渠道支持后续开发与测试维护：

- **爱发电（Afdian）**：[https://afdian.com/a/BeingNoAbility](https://afdian.com/a/BeingNoAbility)
- **Ko-fi**：[https://ko-fi.com/beingnoability](https://ko-fi.com/beingnoability)

## 开源许可

[MIT](LICENSE)
