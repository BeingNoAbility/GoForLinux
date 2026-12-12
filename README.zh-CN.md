# GoForLinux（简体中文说明）

**[English](README.md)** | **简体中文**

**面向 PC 的“树莓派官方刷机向导”** — 一款大白话、默认防误删硬盘的跨平台 Linux 装机工作台（Windows / Linux / macOS 原生物理刷盘引擎 + 在线配方工坊 + 命令行自动化引擎），无需魔改官方 ISO 镜像、无需关闭主板 Secure Boot，即可将原版 Linux 镜像一键制作为**配好国内高速源、显卡驱动、中文输入法与常用软件**的 UEFI 安装 U 盘、虚拟机种子或 Ventoy 自动应答包。

- **在线装机配方工坊（免安装网页版）**：[https://beingnoability.github.io/GoForLinux/](https://beingnoability.github.io/GoForLinux/) — 手机刷视频或电脑网页打开即可一键套用 4 套官方精选配方、自选软件清单，并生成零密码泄露的 `#r=` 或 `goforlinux://` 同款装机链接。
- **下载 Windows 桌面客户端**：[前往 GitHub Releases 下载最新版](https://github.com/BeingNoAbility/GoForLinux/releases/latest)

## Windows 下载文件选哪一个？

| Release 文件名 | 适用人群 | 说明 |
| :--- | :--- | :--- |
| **`GoForLinux_*_x64-setup.exe`** *（强烈推荐）* | 绝大多数 Windows 10/11 个人与双系统用户 | 完整图形化装机向导，自动注册 `goforlinux://` 协议，支持从网页点一下直接唤醒客户端导入配方 |
| **`GoForLinux-portable-x64.exe`** | 免安装便携党 / 网吧临时借机 | 单文件免安装图形化客户端（双击即用，启动后会自动提示粘贴已复制的 `#r=` 配方） |
| **`GoForLinux_*_x64_en-US.msi`** | 企业 / 实验室批量软件分发 | 标准 Windows MSI 安装包 |
| **`gfl.exe`** | **仅限**运维工程师、机房助教与自动化脚本 | 纯命令行引擎（双击无图形窗口，请在 PowerShell 或 Windows 终端中运行） |

> **Windows SmartScreen 蓝框提示说明**：若首次运行社区构建版弹出“Windows 已保护你的电脑”，可在 Release 页面核对 `SHA256SUMS.txt` 校验值后，点击 **“更多信息” -> “仍要运行”**。

## Windows 双系统安全上车三步走（零误删指南）

1. **在 Windows 里安全腾出空闲空间（绝不自动改你的硬盘）**：
   - 按 `Win + X -> 磁盘管理`（或点击 GoForLinux 预检卡片上的 **“打开磁盘管理”**），右键空间充裕的 C 盘或 D 盘选择 **“压缩卷”**（建议 60 GB 以上）。
   - **关键防坑**：压缩出来的黑色 **“未分配（Unallocated）”** 空间**请直接保持黑色未分配状态，千万不要右键“新建简单卷”或格式化**！这样 Linux 安装器才能一眼认出这块空闲区。
   - 点击预检卡片上的 **“电源选项”**（`powercfg.cpl` -> 选择电源按钮的功能 -> 更改当前不可用的设置），取消勾选 **“启用快速启动”**，避免双系统下找不到 Wi-Fi 网卡或无法读写共享盘。
2. **挑选装机配方并写入 U 盘**：
   - 打开 GoForLinux 桌面客户端（你也可以先在手机或网页端[在线配方工坊](https://beingnoability.github.io/GoForLinux/)选好“计科/AI 开发”、“Steam 3A 高刷玩家”或“轻薄本日常办公”模板，点击 **“复制配方并下载 Windows 客户端”**，打开客户端即可一键粘贴导入）。
   - 填写你的 Linux 用户名与开机密码，插入一个 8 GB 以上的空白 U 盘，点击 **“开始制作预配置安装 U 盘”**（客户端会自动并发测速清华 TUNA、中科大 USTC 等国内镜像并校验官方 SHA-256）。
3. **扫码看小抄 -> 重启 -> 仅需确认一次目标硬盘**：
   - 刷盘完成后，先用手机微信或相机扫一下屏幕上的 **离线装机急救卡二维码**（离线纯文本，不含任何密码，重启黑屏时低头就能看主板热键和选盘提示）。
   - 插着 U 盘重启进入引导菜单，选择第一项 **`GoForLinux: Safe Preconfigured Install ... (Confirm Disk Only)`**：
     - **Ubuntu 26.04 LTS**：在安装类型页直接选 **`Install Ubuntu alongside Windows Boot Manager`（与 Windows Boot Manager 共存）**。
     - **Fedora KDE 45**：在安装目标位置页**只勾选那块内置 SSD**，存储配置保持 **`Automatic`（自动）**——它会自动只占用刚才留出的未分配空间，绝不动 Windows 分区。
   - 装完首次进桌面后，如果 Windows 弹窗提示 U 盘“需要格式化才能使用”（因为 Windows 不认识 Linux 分区），**务必点击“取消”**；以后想把 U 盘恢复成普通盘，回到 GoForLinux 点击 **“一键还原 U 盘完整容量”** 即可。

## 核心特性与老鸟/机房工具箱

- **只读硬件预检（零 UAC 提权、零写盘风险）**：5 毫秒内检测主板 UEFI / Legacy BIOS、Secure Boot 状态、NVIDIA / AMD / Intel 双显卡、Intel RST/VMD 隐藏硬盘警告、BitLocker 加密、Windows 快速启动以及无 Linux 驱动的网卡（如联发科 MT7902 预警）。
- **双主力发行版深度适配（保留微软签名 Secure Boot）**：
  - **Ubuntu 26.04 LTS Desktop**（`ubuntu-subiquity-v1`）：免关 Secure Boot 自动装好签名版 NVIDIA 独显驱动、Xwayland 分数缩放防糊、IBus 原生拼音输入法、类 Windows 底部任务栏，并将全部敏感配置隔离在 `/cdrom/gfl/payload/` 避免落入安装器明文日志。
  - **Fedora KDE Plasma 45**（`fedora-anaconda-live-v1`）：原生底部任务栏与 Wayland VRR 高刷支持、无 Snap 轻量纯净、Fcitx 5 原生输入法；精准识别真机 Secure Boot 状态——开启 Secure Boot 时不会强装未签名驱动导致黑屏，而是在进桌面后生成清晰的 `Setup NVIDIA Driver (Secure Boot Guide)` 向导并给出诚实提醒。
- **不卡黑屏的后台首次开机收尾（`gfl-firstboot.service`）**：
  - 绝不阻塞登录管理器（`display-manager`），开机立刻进桌面；Flatpak 应用在联网后后台自动静默安装，带笔记本合盖防休眠保护、酒店/校园网认证页（Captive Portal）识别与文件头魔数校验，并自动将桌面待办图标同步至中文 `~/桌面` 目录。
  - 自动修正双系统 Windows 时间差 8 小时问题（`timedatectl set-local-rtc 1`）。
- **Steam 玩家共享 Windows NTFS 游戏库助手（`gfl-ntfs-steam-helper`）**：
  - 预装在系统应用程序菜单中（支持图形终端交互扫描或命令行调用），自动拦截 `sudo` 防误操作，并将 NTFS 分区 `steamapps/compatdata` 与 `shadercache` 双目录安全软链接至 Linux 主目录 ext4/btrfs 文件系统，彻底解决 Proton 在 NTFS 分区上闪退无法启动游戏的问题。
- **装机体检与高校机房批量部署（`gfl-doctor` & `gfl init-intent`）**：
  - 终端运行 `gfl-doctor`（或 `gfl-doctor --json`）即可一键核验镜像源、显卡驱动/MOK 状态、输入法、双系统时钟与首启任务状态。
  - 支持在配置时注入本地 OpenSSH 公钥（严格拦截 `authorized_keys` 命令注入选项）并默认禁用 SSH 密码爆破登录；助教或运维可用一条命令从网页 `#r=` 配方生成无人值守 `intent.json`：

```bash
# 从在线配方工坊的 #r= 分享链接快速生成机房部署配置（注入管理员 SSH 公钥）
gfl init-intent \
  --recipe "https://beingnoability.github.io/GoForLinux/#r=..." \
  --user lab_student \
  --region cn \
  --ssh-key-file ~/.ssh/id_ed25519.pub \
  --enable-sshd \
  --out lab-intent.json

# 在 Windows / Linux / macOS 上直接刷写物理 UEFI U 盘，或一键还原 U 盘完整容量（纯 Rust FAT32 / exFAT）
gfl flash-usb --intent lab-intent.json --iso ./ubuntu-26.04.1-desktop-amd64.iso --disk /dev/sdb --yes
gfl restore-usb --disk /dev/sdb --label USB_DRIVE --yes

# 生成 Ventoy 免格盘自动应答包或 KVM/VirtualBox 极小体积种子 ISO
gfl export-ventoy --intent lab-intent.json --out ./ventoy-bundle
gfl export-vm --intent lab-intent.json --out ./seed.iso
```

## 本地开发与质量门禁

```bash
# 启动在线配方工坊前端预览（http://localhost:1420）
cd apps/desktop/web
npm install
npm run dev

# 执行前端全量单测、TypeScript 类型检查与构建
npm test && npm run typecheck && npm run build

# 执行 Rust 工作区格式、ShellCheck、Clippy 与全量单测（仓库根目录）
cargo fmt --all -- --check
shellcheck crates/gfl-adapter/assets/*.sh tests/e2e-qemu/run.sh
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

完整架构与协议契约请参阅：[架构与 MVP 蓝图](docs/architecture-and-mvp.md)、[核心数据契约 (`docs/schemas.md`)](docs/schemas.md) 与 [双发行版 Adapter 注入规范 (`docs/distro-adapters.md`)](docs/distro-adapters.md)。

## 开源许可

[MIT](LICENSE)

### v0.3 核心升级 — `GFLCACHE` 零联网等待安装期秒装、Bazzite (`fedora-atomic-v1`)、禁 Hook 只读 `~/dotfiles` 与四语界面
- **`GFLCACHE` 离线预打包与安装期秒装（`--bundle-packages` / `gfl prefetch-packages`）**：跨平台纯 Rust 实现 GVariant 与 Flathub OSTree `indexed-deltas` 静态增量拉取器（零 `libostree` C 依赖），在制盘阶段提前将所选 Flatpak（含 Runtime 与 GL 扩展）及官方 `.deb`/`.rpm` 直装包写入 U 盘 `GFLCACHE` FAT32 分区（或 Ventoy `gfl/cache/`），在操作系统安装落盘阶段（`curtin in-target` / Anaconda `%post`）**100% 离线一步装齐**，首次开机进桌面 `T=0s` 立即可用，彻底告别进系统后再看下载进度条。
- **Bazzite (Fedora Atomic) `fedora-atomic-v1` 适配器（`bazzite-kde` 与 `bazzite-nvidia`）**：原生支持预烘焙 Steam、Proton、GameMode、MangoHud、解码器及 AMD/Intel 或 NVIDIA Open RTX 独显驱动的原子镜像发行版，零 `dnf` 调用，完整保留上游 `ostreecontainer` OCI 部署钩子并自动适配 `/usr/local/share` 可写回执目录。
- **禁 Hook 非特权只读 `~/dotfiles` 克隆（`--dotfiles-repo`）**：仅允许公开无凭据 `https://` Git 仓库，强制禁用 Git Hooks、子模块与 LFS 过滤器（导入外部 `#r=` / `.gfl.json` 配方时默认剥离，需用户显式勾选确认后才启用）。
- **四语完整本地化（`en` / `zh-CN` / `ja-JP` / `ko-KR`）**：全面覆盖英语、简体中文、日语与韩语界面、软件卡片与离线扫码装机小抄卡。
