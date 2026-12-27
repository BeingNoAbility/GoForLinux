# GoForLinux — 架构权衡与决策记录（Design Tradeoffs · v2 Clean Core）

> 本文档客观记录 **v2 Clean Core** 所做的关键工程权衡、备选方案、收益、代价以及**未来重新评估的触发条件**。
> 所有演进只受 [AGENTS.md](../AGENTS.md) 工程宪法约束。

---

## 权衡 1：单一旗舰深度托管（Ubuntu 26.04 Clean Flatpak）+ 通用 ISO 直刷 vs. 多发行版重度适配矩阵

- **当前选择**：Phase 1 聚焦 **Ubuntu 26.04 LTS (Clean Flatpak Edition)** 作为唯一 Tier-1 深度托管旗舰（覆盖 GPT-3 装机盘与 v2.1 零黄金镜像 GPT-4 便携式 Linux To Go 两种形态）；其余发行版通过 **Tier-2 `RawIsoPassThrough`** 原样直刷 + 写后校验零维护覆盖；移除 Ventoy / Fedora / Bazzite 与日语/韩语分支（净减 `63,600+` 行代码）。
- **收益**：彻底消除多发行版安装器私有钩子（Anaconda Live / Dracut / bootc / To-Go 黄金镜像构建）带来的脆弱漂移，将全部工程精力集中于安全供应链、离线求解、零明文凭据与双系统零事故体验。
- **代价与局限**：Fedora / Bazzite 用户在 Phase 1 仅获原样直刷而非自动装机编排。
- **何时重新评估**：当 Ubuntu 26.04 Clean Flatpak 在大规模真实硬件上达成稳定零回归，且有明确社区贡献者维护第二旗舰的端到端自动化验收矩阵时，可按同样 GPT 3-Partition + 声明式隔离标准新增 Tier-1 适配器。

---

## 权衡 2：GPT 三分区原样未修改 ISO vs. 解包重打包 ISO / 双分区 ISO9660

- **当前选择**：`P1 (96 MiB EF00 FAT32 CIDATA)` 承载配对 Ubuntu 26.04 APT 签名 `shim`/`grubx64.efi` 与声明式种子，`P2` 100% 逐字节原样写入官方 ISO，`P3 (exFAT GFL_VAULT)` 承载离线 `.sqfs` 仓库。
- **收益**：
  - 完整保留官方 ISO 原始字节（写后直接核对上游 OpenPGP 验签的 `SHA256SUMS`）；
  - 彻底绕开 FAT32 4 GiB 单文件限制与 ISO 重打包破坏签名/校验和的风险；
  - `P1`（EF00）与 `P2`（Linux Data）对 Windows Explorer 自动隐藏，消除“格式化磁盘”误触弹窗。
- **代价与局限**：依赖宿主机从 GPG 验签的 Ubuntu APT 仓库拉取并缓存配对的磁盘版 `shim-signed` + `grub-efi-amd64-signed`（因为官方 ISO 内自带的 `grubx64.efi` 仅内嵌 `CD001` 光盘搜索逻辑）。
- **何时重新评估**：若未来上游 Ubuntu 官方 ISO 自带的 `grubx64.efi` 原生支持从独立 GPT 分区动态加载 `CIDATA` 种子，可省略宿主机 APT EFI 提取步骤。

---

## 权衡 3：纯 Rust `GFLSEC01` (`secrets.age`) + 自毁式 PAM 解锁 vs. U 盘明文凭据

- **当前选择**：使用 Argon2id (64 MiB) + ChaCha20-Poly1305 将 Wi-Fi 与目标代理凭据封装为 `secrets.age`，首次 GDM 登录时由 `gfl-agent pam-unlock` 在 `mlock` 内存内一次性解密落盘并即刻粉碎密文与 PAM 钩子，且恒返回退出码 `0` 不阻塞登录。
- **收益**：U 盘丢失或安装器日志转储（Subiquity `/var/log/installer/*`）均零明文凭据泄露。
- **代价与局限**：自动登录（`auto_login = true`）场景下 GDM 不经过密码输入，需要登录后在桌面提示下手动执行一次解锁；若用户装机后在首启前改了登录密码，也需通过 `sudo gfl-agent unlock-secrets` 使用制盘口令手动解锁。
- **何时重新评估**：若未来 systemd / Subiquity 原生提供 TPM2 绑定的一次性加密凭证导入且跨双系统稳定兼容，可升级为硬件级密文解封。

---

## 权衡 4：无压缩数据块 GZIP SquashFS 4.0 + 纯 Rust exFAT `GFL_VAULT` vs. FAT32 散文件

- **当前选择**：离线 APT 包与 Flathub OSTree 仓库经纯 Rust `backhand`（SuperBlock `compressor = GZIP (1)` + 零压缩存储块）打包为单个 `.sqfs`，流式连续写入纯 Rust 微软 exFAT（`NoFatChain=1`）`P3` 分区。
- **收益**：
  - 突破 FAT32 4 GiB 上限，且把数千个小文件/OSTree 对象坍缩为 1–2 个连续文件，顺序写盘与 USB 读盘速度提升数倍；
  - `.deb` / OSTree 载荷本身已压缩，零二次压缩既极速打包又 100% 兼容所有主线 Linux 内核 `mount -t squashfs -o ro,loop`（无需内核编译非标无压缩模块）。
- **代价与局限**：`P3` 校验与内核挂载均需依赖 `exfatprogs` / Linux 内核 `exfat` 与 `squashfs` 驱动（Ubuntu 26.04 Linux 7.0 均原生内置）。
- **何时重新评估**：若上游 `flatpak` 推出原生单文件只读零解压安装归档且支持多应用共享运行时去重，可简化 OSTree 打包层。

---

## 权衡 5：独立极简 `gfl-helper` vs. Tauri 主程序 `--gfl-helper` 自调用

- **当前选择**：将全部特权操作抽离至独立的最小化二进制 `crates/gfl-helper`（严格 7 项受限原语 + 双工流式刷盘，零 UI/WebView/网络目录依赖），Windows 端使用无 `OW` 继承的 `D:P(A;;GA;;;SY)(A;;GA;;;BA)` 命名管道 + 对端 PID/Session/同目录镜像与单句柄 `WinVerifyTrust` 鉴权，Linux 端配套每次确认 `auth_admin` 的最小权限 Polkit `.policy`。
- **收益**：显著缩小特权二进制攻击面（Release `gfl-helper.exe` 仅依赖 13 个 Windows 收件箱系统 DLL，零外部运行库），符合最小权限与纵深防御原则。
- **代价与局限**：安装包需随主程序同目录分发并同步签名 `gfl-helper` 二进制。
- **何时重新评估**：仅当操作系统提供全平台统一且免自建 IPC 的用户态安全块设备写入托管服务（如 Windows 提供类似 Linux UDisks2 的官方带 UI 确认块设备 Broker）时，可缩减或退役对应平台 helper。

---

## 权衡 6：Windows NSIS `currentUser` (`%LOCALAPPDATA%`) 安装模式 vs. Per-Machine `Program Files`

- **当前选择**：Windows NSIS 安装包（`GoForLinux-setup-x64.exe`）默认使用 `installMode: "currentUser"`，安装至当前用户的 `%LOCALAPPDATA%\GoForLinux\`，同时为企业/机房批量部署提供 WiX MSI（`GoForLinux-x64.msi`）。
- **收益**：
  - 安装与升级主界面**零 UAC 弹窗**（普通桌面用户无需管理员权限即可安装、浏览配方、下载校验 ISO、制作虚拟盘），严格践行 Article II 最小权限原则；
  - UAC 边界仅在用户显式执行物理磁盘刷写或双系统修复原语时才单次唤起 `gfl-helper.exe`。
- **代价与局限**：`%LOCALAPPDATA%` 属于当前登录用户可写目录。在“非管理员标准账户”场景下不会引入跨用户风险，但若同一用户的低信任进程在用户目录下篡改未签名本地可执行文件，仍可能干扰同用户安装的二进制（Windows Authenticode 发布签名通过 `gfl-helper` 对等端 `WinVerifyTrust` 与同目录主程序签名者指纹强钉死已封堵跨进程提权利用链）。
- **何时重新评估**：若未来正式签署 EV/Azure Trusted Signing 证书且决定将默认桌面安装包全面切换为管理员级 `perMachine` 安装（放弃无 UAC 安装体验），或微软提供 Store/MSIX 托管打包时重新评估。

---

## 权衡 7：零黄金镜像 GPT-4 自物化 Linux To Go vs. 预构建黄金磁盘镜像 / Live Overlay 持久化

- **当前选择**：在宿主端直接写出预分区 GPT-4（`P1 512 MiB EF00` + `P2 原样官方 ISO` + `P3 exFAT 共享/离线仓` + `P4 未格式化 ext4 目标`），零预建黄金镜像、零云端大体积分发；首次上电由静态 `gfl-agent materialize-togo` 在离线状态下通过内核只读 `overlayfs` 展开 `minimal.squashfs + minimal.<lang>.squashfs` 至 `P4`，用 `64 MiB` 内存回环 FAT32 暂存 `/boot/efi` 并以单次原子重命名完成 `S5` 引导切换。
- **收益**：
  - 彻底免去自托管 6+ GiB 黄金镜像仓库、自签名内核/镜像维护与每季重制镜像的运维负担；
  - 100% 复用官方原版 Ubuntu 26.04 ISO 信任链（Secure Boot 原生开箱）、加密 `secrets.age`、Wave 6 个性化与 `GFL_VAULT` 离线仓；
  - `S0–S4` 全程对 `P1` 零写入，50% 断电重启自动重跑零砖机，且 `P2` 永久自带离线恢复出厂能力（保护 `P3` 用户文件）。
- **代价与局限**：首次启动需要约 2–4 分钟无人值守离线初始化；强依赖 `>= 64 GiB` 外置驱动器（强烈建议 USB 3.2/USB4 移动 SSD）。
- **何时重新评估**：若 Canonical 未来官方直接发布带完整桌面、签名校验和与动态扩容支持的 Ubuntu Desktop Cloud/Raw 镜像，可评估简化 `S3` SquashFS 展开步骤。
