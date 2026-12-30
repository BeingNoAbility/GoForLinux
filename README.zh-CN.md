<p align="center">
  <img src="docs/images/logo.svg" width="108" height="108" alt="GoForLinux Logo" />
</p>

<h1 align="center">GoForLinux</h1>

<p align="center">
  <a href="README.md"><strong>English</strong></a> | <strong>简体中文</strong>
</p>

想把电脑装上 Linux，又不想装完系统花半天折腾显卡驱动、中文输入法、软件源和桌面美化？  
**GoForLinux** 帮你把这些事全部挪到「制作启动盘」这一步：打开软件勾选好桌面风格、常用软件和账号 Wi-Fi，一键做好启动盘，装完开机就能直接用。

- 🌐 **免安装网页体验版**：[https://beingnoability.github.io/GoForLinux/](https://beingnoability.github.io/GoForLinux/) — 先在浏览器里预览桌面风格、配好常用软件，生成一个链接发给电脑即可一键载入。
- ⬇️ **下载桌面客户端**：[GitHub Releases 下载页](https://github.com/BeingNoAbility/GoForLinux/releases)（支持 Windows、macOS 与 Linux）

![GoForLinux 主界面：模式选择与桌面实时预览](docs/images/zh-step1-system.png)

---

## 你能用它做什么？

### 1. 制作「开机即用」的 Ubuntu 26.04 LTS 安装 U 盘
- **装机前所见即所得**：直接挑好类 Windows 底部任务栏、类 macOS 悬浮坞或经典 Ubuntu 布局，选好深浅主题、系统强调色、内置壁纸和终端配色，右侧实时看到桌面效果。
- **开箱配齐常用环境**：提前选好中文拼音 / 双拼 / Rime 输入法、官方显卡驱动（支持安全启动直通）、国内高速镜像源，以及 Firefox、Chrome、VS Code、Steam、VLC、Obsidian 等常用软件；开启「离线打包」后，目标电脑没网也能一步装齐。
- **保护原有 Windows**：默认采用安全双系统策略，安装到选盘界面会自动暂停由你亲自确认；制作前还会自动检查电脑的快速启动、引导分区空间、BitLocker 等常见双系统坑点。

### 2. 把完整 Ubuntu 装进随身移动固态硬盘（Linux To Go）
- 只要一块 **64 GB 以上的外置移动固态硬盘**（推荐 128 GB 及以上），就能把带持久化数据的完整 Ubuntu 系统装进移动硬盘里。
- 插到任意 UEFI 电脑开机即可进入你自己的桌面与软件，**不会改动宿主机原有的 Windows 系统或数据**。
- 硬盘内还会专门划出一块「共享文件区」，插回 Windows 或 macOS 就能像普通 U 盘一样互相传文件。

### 3. 给任意 Linux 发行版做启动盘（Raw ISO 直刷）
- 已经下载好了 Fedora、Arch、Debian 或其他 Linux 镜像？直接选本地 ISO 写入 U 盘，写完自动核对完整性。
- 软件内还自带 **「一键恢复 U 盘满容量」** 和 **「检查启动盘完整性」** 工具，用完的启动盘随时还原成普通 U 盘。

---

## 界面预览

| 深色模式与 GNOME 50 桌面个性化 | 场景软件套装与 Flathub 商店 |
| :---: | :---: |
| ![深色模式与桌面个性化](docs/images/zh-step1-dark.png) | ![场景软件套装与精选软件](docs/images/zh-step2-apps.png) |

<p align="center">
  <img src="docs/images/zh-step4-l2g.png" alt="Linux To Go 移动硬盘空间实时分配预览" />
</p>

---

## 4 步搞定装机盘

1. **选模式与桌面外观**：选择制作「Ubuntu 安装 U 盘」「随身 Linux To Go 盘」或「直刷其他镜像」，顺手挑一个顺眼的桌面风格。
2. **挑功能与常用软件**：勾选显卡驱动、中文输入法、影音解码、游戏/开发工具和常用软件，需要断网安装就打开「离线打包」。
3. **填账号与 Wi-Fi**：设置开机用户名、密码与 Wi-Fi（支持一键读取当前 Windows Wi-Fi），隐私信息仅在本地加密写入你的启动盘。
4. **体检并开始制作**：核对一次主机兼容提示和目标 U 盘型号，点击开始，完成后可扫码保存本机启动热键小抄。

---

## 下载与安装

| 你的电脑系统 | 推荐下载文件 | 说明 |
| :--- | :--- | :--- |
| **Windows 10 / 11 (x64)** | `GoForLinux-setup-x64.exe`（推荐） | 标准安装包，安装后可一键打开网页版分享的配方链接 |
| **Windows 10 / 11 (x64)** | `GoForLinux-portable-x64.zip` / `GoForLinux-x64.msi` | 免安装便携压缩包（完整解压后运行 `GoForLinux-portable-x64.exe`）/ 企业 MSI 安装包 |
| **macOS (Apple Silicon)** | `GoForLinux-macos-arm64.dmg` | M 系列 Mac 原生应用，可为 x86_64 PC 制作 Linux 启动盘 |
| **Linux (x86_64)** | `GoForLinux-linux-amd64.deb` / `GoForLinux-linux-x86_64.rpm` / `GoForLinux-portable-linux-x86_64.tar.gz` | Debian / Ubuntu / Fedora 原生安装包，或通用免安装便携压缩包 |
| **命令行版本 (`gfl`)** | `gfl.exe` / `gfl-macos-arm64` / `gfl-linux-x86_64` | 适合运维与自动化脚本的单文件 CLI |

**首次打开小提示**：
- **Windows**：如果系统弹出 SmartScreen 提示，点击 **更多信息 -> 仍要运行** 即可。软件平时以普通权限运行，仅在写入 U 盘或修改启动项时才会弹出管理员确认框。
- **macOS**：将 `GoForLinux` 拖入「应用程序」即可；社区签名版本首次打开如遇提示，可在终端运行一次 `xattr -cr /Applications/GoForLinux.app`。

---

## 技术细节与开发者指南（默认折叠）

<details>
<summary><strong>🔧 技术架构与安全设计细节（点击展开）</strong></summary>

### 1. Ubuntu 26.04 LTS（纯净 Flatpak 版）GPT 三分区架构
- **分区 1（`96 MiB` `EF00` FAT32，`LABEL=CIDATA`）**：配对提取的 Ubuntu 26.04 官方微软签名 `shimx64.efi` + `mmx64.efi` + `grubx64.efi`（实测通过 UEFI Secure Boot）、动态发现原版 ISO 的 `grub.cfg`、声明式 Subiquity `user-data`、加密凭据文件 `secrets.age`（`GFLSEC01`）与静态 musl `gfl-agent`。
- **分区 2（精确 ISO 大小）**：逐字节原样写入官方 `ubuntu-26.04.1-desktop-amd64.iso`，完整保留原版镜像签名与结构。
- **分区 3（`exFAT`，`LABEL=GFL_VAULT`）**：可选离线 SquashFS 4.0 软件包仓库（`apt-local.sqfs` + `flatpak-repo.sqfs`），经 Ubuntu / Microsoft / Google / Flathub 固定 OpenPGP 指纹验签，并在 `plan-meta.json` 中记录 SHA-256 哈希。
- **清爽 Flatpak 桌面策略**：默认安装 Flatpak 版 Firefox 与 GNOME Software（`gnome-software-plugin-flatpak`，APT pin `-1` 阻止拉入 `gnome-software-plugin-snap`），接管默认浏览器与商店入口并启用 Wayland + XWayland 分数缩放，同时保留底层 `snapd` 不破坏系统升级链。

### 2. Linux To Go 零黄金镜像 GPT 四分区架构
- **预分区布局（`>= 64 GiB` 外置移动固态硬盘）**：`P1`（`512 MiB` `EF00` FAT32 `CIDATA`，永久 `/boot/efi`）+ `P2`（原样官方 ISO，永久离线救援）+ `P3`（跨系统共享 `exFAT` `GFL_VAULT`，Windows 唯一可见盘符）+ `P4`（`GFL_ROOT` ext4 持久系统根分区，首次启动由 `gfl-agent materialize-togo` 离线自动物化约 2–4 分钟，经 RAM 回环暂存 EFI 后单次原子切换引导）。
- **宿主机隔离与跨机漫游**：启动期 `gfl-agent isolate-host` 动态隐藏宿主机内置硬盘（含 BitLocker / LVM / RAID）并关闭本盘 USB autosuspend；`dpkg-divert` `grub-multi-install` 在未来每次 `apt upgrade` 中强制 `--no-nvram`、原子同步 `EFI/BOOT/grubx64.efi` 并移除 `fbx64.efi` / `BOOTX64.CSV`；内置通用 `dracut`（`hostonly="no"`）、ZRAM（`zstd`）、可选官方预签名 `nvidia-driver-595-open`（RTX 20+）及 GRUB 离线恢复出厂入口（输入 `RESET` 确认且保留 `P3` 共享文件）。

### 3. 安全边界、凭据加密与供应链校验
- **权限最小化**：GUI 主进程始终以非特权运行（Windows `asInvoker`），仅在物理磁盘写入或系统引导修复时通过 UAC / Polkit / macOS 授权唤起仅含 9 个原语的 `gfl-helper`。
- **凭据加密与首次登录自毁**：登录密码生成 Ubuntu 26.04 原生 `yescrypt` 哈希；Wi-Fi 与目标代理凭据使用开机口令经 `GFLSEC01`（Argon2id 64 MiB + ChaCha20-Poly1305）加密密封为 `secrets.age`。首次 GDM 登录时，`gfl-agent pam-unlock` 在 `mlock` 锁定内存中解密写入 `0600` NetworkManager 与 `apt_auth.conf(5)`（并将 `socks5://` 升级为 `socks5h://` 防 DNS 泄露），随后即刻粉碎 `secrets.age` 并卸载 PAM 钩子。
- **密码学供应链与磁盘防护**：Ed25519 Minisign 双公钥轮换目录签名与 `expires_at` 校验；OpenPGP 主密钥指纹与 RFC 4880/9580 `0x19` 子密钥绑定校验；发布制品提供 `SHA256SUMS.txt` 与 GitHub SLSA 构建证明（`gh attestation verify <文件名> --repo BeingNoAbility/GoForLinux`）；写盘前执行假容量回绕探针，写后执行 4K 对齐绕页缓存 SHA-256 回读校验，Windows 遇占锁时经 Restart Manager 报告占用进程。

更多文档：[系统架构说明](docs/architecture-and-mvp.md) · [数据契约](docs/schemas.md) · [发行版适配器](docs/distro-adapters.md) · [验证体系](docs/verification.md)

</details>

<details>
<summary><strong>💻 命令行工具（gfl CLI）与从源码构建（点击展开）</strong></summary>

### 命令行 (`gfl`) 示例

```bash
# 查看发行版目录、场景套装与精选软件
gfl catalog --region cn

# 从在线配方链接生成本地配置
gfl init-intent --recipe "https://beingnoability.github.io/GoForLinux/#r=..." --user alex --out intent.json

# 生成 CIDATA 载荷（配置了 Wi-Fi 或目标代理时传入 --secrets-passphrase-file）
gfl generate --intent intent.json --out ./payload-out --secrets-passphrase-file ./passphrase.txt

# 导出虚拟 UEFI 磁盘镜像 (.img) 或虚拟机种子 ISO
gfl build-virtual-usb --intent intent.json --iso ./ubuntu-26.04.1-desktop-amd64.iso --out ./ubuntu-usb.img --secrets-passphrase-file ./passphrase.txt
gfl export-vm --intent intent.json --out ./seed.iso --secrets-passphrase-file ./passphrase.txt

# 刷写启动盘、只读校验完整性，或恢复 U 盘满容量
gfl flash-usb --intent intent.json --iso ./ubuntu-26.04.1-desktop-amd64.iso --disk /dev/sdb --secrets-passphrase-file ./passphrase.txt --yes
gfl verify-usb --disk /dev/sdb
gfl restore-usb --disk /dev/sdb --label USB_DRIVE --yes
```

### 从源码构建与本地验证

环境要求：Rust stable（含 `x86_64-unknown-linux-musl`）与 Node.js 24+（Linux 桌面端另需 `libwebkit2gtk-4.1-dev`、`libayatana-appindicator3-dev`）。

```bash
# 1. 先编译静态 musl 目标机代理 gfl-agent（供 gfl-adapter 嵌入）
rustup target add x86_64-unknown-linux-musl
cargo build --locked -p gfl-agent --profile release-agent --target x86_64-unknown-linux-musl

# 2. 前端类型检查、单元测试、Desktop/Web 构建与 Playwright + axe-core WCAG 2.1 AA 门禁
cd apps/desktop/web && npm ci && npm run typecheck && npm test && npm run build:desktop && npm run build:web
cd ../../.. && node scripts/verify-ui-playwright.mjs

# 3. 生成 Tauri 图标并运行代码卫生、格式、Clippy 与全量 Rust / Tauri 测试
node apps/desktop/scripts/ensure-icons.mjs
python3 scripts/check-code-hygiene.py
cargo fmt --all -- --check
cargo fmt --manifest-path apps/desktop/src-tauri/Cargo.toml --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo clippy --locked --manifest-path apps/desktop/src-tauri/Cargo.toml --all-targets -- -D warnings
CI=true cargo test --locked --workspace
cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml

# 4. L0 静态契约、L1 Ubuntu 26.04 容器 E2E、QEMU OVMF Secure Boot 或 Windows Hyper-V 门禁
cargo build --locked -p gfl-cli
python3 scripts/verify-upstream-contracts.py generated --gfl target/debug/gfl
./tests/e2e-docker/run-agent-tests.sh
cargo test --locked -p gfl-usb --test qemu_secure_boot -- --ignored --nocapture
# Windows 10/11 (PowerShell):
# .\scripts\verify-windows-hyperv.ps1 -RunLiveCatalog -RunLinuxHyperV
```

</details>

---

## 赞助支持

GoForLinux 是一款免费开源项目。如果它为你省去了不少装机折腾时间，欢迎通过以下渠道支持后续开发与维护：

- **爱发电（Afdian）**：[https://afdian.com/a/BeingNoAbility](https://afdian.com/a/BeingNoAbility)
- **Ko-fi**：[https://ko-fi.com/beingnoability](https://ko-fi.com/beingnoability)

## 开源许可

[MIT](LICENSE)
