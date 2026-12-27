# GoForLinux

**[English](README.md)** | **简体中文**

GoForLinux 是一款跨平台 Linux 启动盘制作工作台，提供 Windows、macOS、Linux 桌面客户端、[在线配方工坊](https://beingnoability.github.io/GoForLinux/)与 `gfl` 命令行工具。通过 4 步极简向导预先配好桌面体验、语言、输入法、显卡驱动、Wi-Fi、区域高速镜像源与 Flatpak/DEB 应用，一键制作**零改原版 ISO、原生态支持 UEFI Secure Boot 的 Ubuntu 26.04 LTS（纯净 Flatpak 版）装机启动盘**、**即插即用的零黄金镜像便携式 Linux To Go 移动硬盘**（绝不触碰宿主机 Windows 硬盘、BIOS NVRAM 与 BitLocker），或对任意本地 Linux ISO 进行逐字节校验直刷。

- **在线配方工坊（免安装网页版）**：[https://beingnoability.github.io/GoForLinux/](https://beingnoability.github.io/GoForLinux/) — 在浏览器中定制系统与软件组合（零敏感凭据），生成 `#r=` 分享链接并一键唤醒桌面客户端。
- **下载桌面客户端与 CLI**：[GitHub Releases 最新版](https://github.com/BeingNoAbility/GoForLinux/releases/latest)（支持 Windows x64、macOS Apple Silicon 与 Linux x86_64）

## 架构与媒体模式（v2 Clean Core）

### Tier 1 — 核心旗舰：Ubuntu 26.04 LTS（纯净 Flatpak 版）
- **GPT 三分区原样 ISO 布局（UEFI Secure Boot 实测通过）**：
  - **分区 1（`96 MiB` `EF00` FAT32，`LABEL=CIDATA`）**：配对提取的 Ubuntu 26.04 官方微软签名 `shimx64.efi` + `mmx64.efi` + `grubx64.efi`、动态发现原版 ISO 的 `grub.cfg`、声明式 Subiquity `user-data`、零明文加密凭据保险库 `secrets.age`（`GFLSEC01`）与静态 musl `gfl-agent`。
  - **分区 2（精确 ISO 大小）**：100% 逐字节未修改的官方原版 `ubuntu-26.04.1-desktop-amd64.iso`（绝不解包破坏官方签名）。
  - **分区 3（`exFAT`，`LABEL=GFL_VAULT`）**：可选离线 SquashFS 4.0 软件包仓库（`apt-local.sqfs` + `flatpak-repo.sqfs`），全程经 Ubuntu/微软/Google/Flathub 固定 OpenPGP 指纹验签，并在 `plan-meta.json` 中钉死 SHA-256 哈希。
- **6 重零 Snap 纯净 Flatpak 体验**：预装 Flatpak Firefox 与 GNOME Software（`gnome-software-plugin-flatpak`，并用 APT 优先级 `-1` 禁止拉入 `gnome-software-plugin-snap`），自动接管默认浏览器与商店入口、隐藏 Snap 商店图标并启用 Wayland + XWayland 原生分数缩放，同时保留底层 `snapd` 不破坏系统升级链。
- **GNOME 50 原生桌面个性化与实时可视化预览**：开箱预配浅/深色主题、护眼夜览、10 组原生强调色（1:1 同步 `Yaru-*`）、6 组 Ubuntu 26.04 内置壁纸（零额外空间）、3 种原生 `ubuntu-dock` 布局（类 Windows / 类 macOS / 经典 Ubuntu）、显式默认浏览器、触控板/时间/CapsLock 手感、原生 IBus 全拼/6 种双拼/Rime、Bash/Zsh/Fish、编程字体与 8 组 Ptyxis 50.1 内置终端配色，配合零凭据实时预览卡与一键 `#r=` 场景风格预设。
- **安全默认双系统 + 双系统体检医生（Dual-Boot Doctor）**：默认 `interactive-sections: [storage]` 绝不静默清空 Windows；内置 ESP 剩余空间检测（`< 30 MiB` 阻断 / `< 40 MiB` 警告）、Windows 快速启动一键开关、UEFI 引导顺序修复、Intel RST/VMD 与 BitLocker 检查，以及按盘未分配空间扫描。
- **便携式随身 Linux To Go（零黄金镜像 GPT 四分区 Ubuntu 26.04 LTS）**：
  - **预分区 GPT-4 布局（需 `>= 64 GiB` 外置移动固态硬盘）**：`P1`（`512 MiB` `EF00` FAT32 `CIDATA`，永久 `/boot/efi`）+ `P2`（原样官方 ISO，永久离线救援）+ `P3`（Windows/macOS/Linux 跨系统共享 `exFAT` `GFL_VAULT`，Windows 唯一可见盘符）+ `P4`（`GFL_ROOT` 持久化 ext4 根分区，首次启动由 `gfl-agent materialize-togo` 离线自动物化约 2–4 分钟，全程内存回环暂存 EFI 并单次原子切换引导）。
  - **6 层宿主机隔离与跨机漫游**：启动期 `gfl-agent isolate-host` 动态隐藏宿主机内置硬盘（含 BitLocker/LVM/RAID）并关闭本盘 USB autosuspend；`dpkg-divert` `grub-multi-install` 包装器在未来每次 `apt upgrade` 中强加 `--no-nvram`、原子锁步同步 `EFI/BOOT/grubx64.efi` 并清除 `fbx64.efi`/`BOOTX64.CSV`；通用 `dracut`（`hostonly="no"`）、ZRAM（`zstd`）、可选 Canonical 预签名 `nvidia-driver-595-open`（RTX 20+，零 DKMS/MOK），以及 GRUB 永久离线救援/恢复出厂入口（人工输入 `RESET` 确认且绝不触碰 `P3` 用户文件）。

### Tier 2 — 任意 Linux ISO 校验直刷与虚拟化导出
- **Raw ISO Pass-Through（任意 Linux 发行版直刷）**：将任意本地 Linux ISO 逐字节刷入 U 盘，支持扩容假 U 盘检测与 100% 4K 对齐绕页缓存 SHA-256 回读校验。
- **虚拟 UEFI 启动盘（`.img`）与虚拟机种子 ISO（`.iso`）**：导出完整 GPT 三分区虚拟盘或轻量 `CIDATA` 种子镜像，便于 Hyper-V / QEMU / KVM / VirtualBox 测试。

## 下载与安装

| 运行平台 | 安装包文件 | 说明 |
| :--- | :--- | :--- |
| **Windows 10 / 11 (x64)** | `GoForLinux-setup-x64.exe`（推荐） | 图形化桌面安装包（内含独立权限隔离 `gfl-helper.exe`），自动关联 `goforlinux://` 配方链接 |
| **Windows 10 / 11 (x64)** | `GoForLinux-portable-x64.exe` + `gfl-helper.exe` / `GoForLinux-x64.msi` | 免安装便携版（请与 `gfl-helper.exe` 放同目录）/ 企业 MSI 安装包 |
| **macOS (Apple Silicon)** | `GoForLinux-macos-arm64.dmg` | M 系列 Mac 原生客户端（`GoForLinux.app` 内置 `gfl-helper`），制作供 x86_64 PC 引导的安装盘 |
| **Linux (x86_64)** | `GoForLinux-linux-amd64.deb` / `GoForLinux-linux-x86_64.rpm` | 原生桌面安装包，自动安装 `/usr/libexec/gfl-helper` 与 Polkit 授权策略 |
| **命令行工具 (`gfl`)** | `gfl.exe` / `gfl-macos-arm64` / `gfl-linux-x86_64` | 单文件无头 CLI，适合批量装机、运维与 CI 脚本 |

首次运行提示：
- **Windows**：如弹出 Windows Defender SmartScreen，点击 **更多信息 -> 仍要运行**。主界面始终以普通权限（`asInvoker`）运行，仅在写入物理磁盘或切换快速启动/UEFI 引导项时通过 UAC 唤起独立极简 7 原语 `gfl-helper.exe`。
- **macOS**：将 `GoForLinux` 拖入“应用程序”；社区自签名构建首次运行可在终端执行一次 `xattr -cr /Applications/GoForLinux.app`。
- **完整性校验**：每个版本均附带 `SHA256SUMS.txt` 与 GitHub SLSA 构建证明（`gh attestation verify <文件名> --repo BeingNoAbility/GoForLinux`）。

## 核心安全与工程保障

- **零明文 `secrets.age` + 首次登录自毁 PAM 解锁**：登录密码原生生成 Ubuntu 26.04 `yescrypt`（`$y$j9T$...`），Wi-Fi 密码与目标代理凭据使用用户开机口令经 `GFLSEC01`（Argon2id 64 MiB + ChaCha20-Poly1305）加密封装（无口令时 fail-closed 拒绝明文回退，U 盘零明文）。首次 GDM 桌面登录时，`gfl-agent pam-unlock` 在 `mlock` 锁定内存中解密、写入 `0600` NetworkManager、`apt_auth.conf(5)` 分离式 APT 代理（`0644` + `0600 _apt:root`）与用户私有代理配置（自动将 `socks5://` 升级为 `socks5h://` 防 DNS 泄露），随后即刻覆写粉碎 `secrets.age` 并移除 PAM 钩子。
- **端到端密码学供应链**：内置 `Ed25519` Minisign 双公钥轮换环与 `expires_at` 防冻结校验；固定 Ubuntu Archive（覆盖 `-security`/`-updates`/主源） / Microsoft / Google / Flathub OpenPGP 主密钥指纹（强验 RFC 4880/9580 `0x19` 签名子密钥交叉绑定）；`GFL_VAULT` SquashFS 挂载前强验 SHA-256。
- **诚实软件可用性徽章**：每款应用均标明离线可用级别（`APT` / `签名源` / `Flatpak`）、首启后联网安装（Steam 32 位 `i386`）或官方联网引导（`联网后引导安装`），绝不跳过签名静默降级。
- **假容量 U 盘探针与占锁诊断**：刷盘前自动探测十进制与 2 的幂 GiB 假容量回绕盘，写后执行 4K 对齐绕页缓存回读校验；Windows 遇到占用拒绝访问时自动通过 Restart Manager 指出占锁进程。
- **零凭据离线小抄二维码与 U 盘一键复原**：刷盘完成后自动生成含主板启动热键（华硕、联想、戴尔、惠普、宏碁、微星）的离线二维码；在「磁盘与缓存工具」中提供带盘符二次确认的 U 盘一键容量复原（`FAT32`/`exFAT`）。

## 命令行 (`gfl`) 常用示例

```bash
# 查看目录发行版、场景套装与精选软件
gfl catalog --region cn

# 从在线配方链接生成配置模板
gfl init-intent --recipe "https://beingnoability.github.io/GoForLinux/#r=..." --user alex --out intent.json

# 生成 CIDATA 载荷（配置了 Wi-Fi 或目标代理时必须提供 --secrets-passphrase-file）
gfl generate --intent intent.json --out ./payload-out --secrets-passphrase-file ./passphrase.txt

# 构建 GPT 三分区虚拟 UEFI 启动盘 (.img) 或虚拟机种子 ISO
gfl build-virtual-usb --intent intent.json --iso ./ubuntu-26.04.1-desktop-amd64.iso --out ./ubuntu-usb.img --secrets-passphrase-file ./passphrase.txt
gfl export-vm --intent intent.json --out ./seed.iso --secrets-passphrase-file ./passphrase.txt

# 刷写预配置 UEFI 启动盘、校验完整性，或复原完整容量 U 盘
gfl flash-usb --intent intent.json --iso ./ubuntu-26.04.1-desktop-amd64.iso --disk /dev/sdb --secrets-passphrase-file ./passphrase.txt --yes
gfl verify-usb --disk /dev/sdb
gfl restore-usb --disk /dev/sdb --label USB_DRIVE --yes
```

## 从源码构建与本地验证

环境要求：Rust stable 工具链（含 `x86_64-unknown-linux-musl` 目标）与 Node.js 24+（Linux 构建桌面端另需 `libwebkit2gtk-4.1-dev`、`libayatana-appindicator3-dev`）。

```bash
# 1. 先编译静态 musl 目标机代理 gfl-agent（供 gfl-adapter 嵌入）
rustup target add x86_64-unknown-linux-musl
cargo build --locked -p gfl-agent --profile release-agent --target x86_64-unknown-linux-musl

# 2. 运行前端类型检查、单元测试、Desktop/Web 构建与 Playwright + axe-core WCAG 2.1 AA 审计
cd apps/desktop/web && npm ci && npm run typecheck && npm test && npm run build:desktop && npm run build:web
cd ../../.. && node scripts/verify-ui-playwright.mjs

# 3. 生成 Tauri 图标，检查代码卫生、格式、Clippy 与 Rust + Tauri 测试套件
node apps/desktop/scripts/ensure-icons.mjs
python3 scripts/check-code-hygiene.py
cargo fmt --all -- --check
cargo fmt --manifest-path apps/desktop/src-tauri/Cargo.toml --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo clippy --locked --manifest-path apps/desktop/src-tauri/Cargo.toml --all-targets -- -D warnings
CI=true cargo test --locked --workspace
cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml

# 4. 运行 L0 静态契约、L1 Ubuntu 26.04 容器 E2E、QEMU OVMF Secure Boot 或 Windows MSVC + Hyper-V 门禁
cargo build --locked -p gfl-cli
python3 scripts/verify-upstream-contracts.py generated --gfl target/debug/gfl
./tests/e2e-docker/run-agent-tests.sh
cargo test --locked -p gfl-usb --test qemu_secure_boot -- --ignored --nocapture
# Windows 10/11 实机 (PowerShell):
# .\scripts\verify-windows-hyperv.ps1 -RunLiveCatalog -RunLinuxHyperV
```

更多技术文档见：[系统架构说明](docs/architecture-and-mvp.md)、[数据契约 (`docs/schemas.md`)](docs/schemas.md)、[发行版适配器规范 (`docs/distro-adapters.md`)](docs/distro-adapters.md) 与 [验证体系 (`docs/verification.md`)](docs/verification.md)。

## 赞助支持

GoForLinux 是一款免费开源项目。如果这个工具为你节省了折腾时间或帮你顺利迁移到 Linux，欢迎通过以下渠道支持后续开发与测试维护：

- **爱发电（Afdian）**：[https://afdian.com/a/BeingNoAbility](https://afdian.com/a/BeingNoAbility)
- **Ko-fi**：[https://ko-fi.com/beingnoability](https://ko-fi.com/beingnoability)

## 开源许可

[MIT](LICENSE)
