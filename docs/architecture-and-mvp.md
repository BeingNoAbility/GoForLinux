# GoForLinux — V1 架构设计与 MVP 实施蓝图（Global-First）

> **定位**：PC 界的 Raspberry Pi Imager — 面向全球 Windows 普通用户的向导式 Linux 预制装机工具（**英文与全球市场为主力**，通过 `RegionProfile` 原生兼容中国大陆、日韩、欧洲等本地生态）  
> **状态**：V1 架构定稿（Global-First 校准版，待评审后启动编码）  
> **关联文档**：[schemas.md](./schemas.md)（核心数据契约）、[distro-adapters.md](./distro-adapters.md)（Ubuntu / Fedora 适配器与启动注入规范）

---

## 1. 产品定位与市场战略

### 1.1 主力市场与核心痛点（Global-First）
海外（欧美及全球）桌面 Linux 生态正处于高增长期（Windows 10 停服迁徙潮、旧笔记本翻新、Steam/Proton 游戏玩家、厌倦 Windows 广告与遥测的普通用户）。但普通 Windows 用户迈向 Linux 依然卡在三座大山：
1. **选择瘫痪（Distro Paralysis）**：面对几十个发行版和桌面环境无从下手。
2. **装机恐惧与不可预期耗时**：怕误删主力硬盘数据；官方安装器默认步骤繁琐，且在全球不同地区（北美/欧洲/亚太/拉美/中国）经常碰到慢速镜像或安装期更新卡顿。
3. **装完不能直接用**：没有顺手的浏览器/Discord/Spotify/Steam、缺少 NVIDIA 闭源驱动与音视频解码器；非英语地区用户还要折腾键盘布局、CJK 输入法和中日韩字体渲染。

**GoForLinux V1 的核心体验闭环**：  
在 Windows 中用大白话（默认英文 + 自动识别多语言 i18n）完成场景选择 → 自动继承本机语言/时区/**键盘布局**/Wi-Fi → 并发测速并锁定当前地区最快的镜像回退链 → 像逛应用商店一样预选软件与开箱套件（如 **Gaming Ready / 办公日常 / 创意工具**）→ 一键写入 UEFI 启动 U 盘 → 插到旧电脑/独立盘开机（默认仅在“选盘”一步人工确认防误删）→ 首次进入 Linux 桌面时就已经是**配好驱动、解码器、网络和常用软件的预制成品**。

### 1.2 全球化优先 + 地区自适应（Region Profile）
* **界面、开源社区与分发均以英文为第一语言（English-First）**，前端内置完整 i18n（首批提供 `en-US`、`zh-CN`，后续由社区 PR 扩展 `de-DE`、`fr-FR`、`es-ES`、`ja-JP` 等）。
* **绝不把某一地区的特殊需求硬编码进核心流程**，而是抽象为声明式的 **`RegionProfile`**（由 Windows 区域/时区自动识别，用户可手动切换）：
  * **`global`（默认，面向欧美及国际用户）**：使用北美/欧洲/亚太高速镜像池 + Flathub 官方 Fastly CDN；精选商店默认展示 **Chrome / Brave、Discord、Spotify、Steam、VLC、OBS、VS Code、LibreOffice、Bitwarden、Obsidian**；默认不安装多余的 CJK 输入法包；代理配置折叠在高级选项内。
  * **`cn`（中国大陆生态包，检测到 `zh-CN` 或手动切换时激活）**：自动优先测速清华 TUNA / 中科大 USTC / 阿里云 / 南京大学 / 上海交大 SJTU Flathub 镜像并生成回退链；默认勾选 Fcitx5 拼音与 Noto CJK 清晰字体渲染；商店推荐位自动展示微信/QQ/WPS；显式提供代理配置入口。
  * **`jp` / `kr` 等（数据驱动扩展，无需改客户端代码）**：仅靠 `catalog.v1.json` 即可为日文/韩文环境自动匹配本地镜像与 `fcitx5-mozc` / `fcitx5-hangul`。

### 1.3 明确的非目标（V1 坚决不做）
- **不做 Windows 主力机 C 盘在线缩容与免 U 盘双系统重启安装**（规避 BitLocker、快速启动、Intel RST、UEFI BCD 回滚导致数据丢失的高危雷区，留作 V2 演进）。
- **不在 Windows 本地离线烘焙重打包 4~6GB ISO**（不依赖 WSL2/Docker，不破坏官方签名与 Secure Boot）。
- **不做 15 年前的纯 Legacy BIOS 兼容**（V1 专注 2013 年后的 UEFI 64-bit 主板，避免写 MBR 引导扇区引发杀软误报；超老机器通过导出的 Ventoy 配置包兜底）。
- **V1 暂不开放外部“配方市场 / 自定义脚本分享”**（内部按声明式 Schema 建模，待格式稳定后在 V2 开放）。

---

## 2. 总体系统架构

采用 **Tauri v2（Rust 无头核心引擎 + 轻量 Web 向导前端）** 架构，严格做到 **“核心无头化、发行版插件化、地区策略数据化、平台能力隔离”**。

```mermaid
flowchart TB
    subgraph WinApp["Windows Desktop App (Tauri v2, English-First + i18n)"]
        UI["Plain-English Wizard UI<br/>Use-Case Picker / Speedtest / Flathub App Store / Flash Progress"]
        IPC["Tauri Commands / Event Stream"]
    end

    subgraph Core["Rust Headless Core Engine (Cross-Platform, Linux CI Ready)"]
        Catalog["Catalog Manager<br/>Signed catalog.v1.json Hot-Update + Bundled Fallback + Flathub API"]
        Speedtest["Geo-Aware Mirror Speedtest<br/>Concurrent Probe (ISO / APT / DNF / Flathub) + Fallback Chain"]
        Intent["UserIntent & RegionProfile Validator<br/>Locale / Keyboard / Timezone / Gaming & Regional Presets"]
        Adapters["Distro Adapter Plugins<br/>UbuntuAdapter (Subiquity)<br/>FedoraAdapter (Anaconda)"]
        Downloader["ISO Downloader & Verifier<br/>Resume + Official SHA256 Mandatory Verification"]
        Payload["Boot & Payload Builder<br/>ISO Extract / English GRUB Injection / Stage1+2 Scripts"]
        Exporter["VM / Ventoy Exporter<br/>Lightweight Seed ISO & Ventoy Bundle"]
    end

    subgraph Platform["Platform Isolation Layer"]
        WinPlat["platform-win<br/>Win32 Removable USB Enum / Format / Mount<br/>Opt-in Read: Locale, Keyboard Layout, Timezone, Wi-Fi"]
        LinuxTest["platform-linux (Dev / CI)<br/>QEMU + OVMF Automated UEFI Install Tests"]
    end

    subgraph TargetPC["Target PC (UEFI 64-bit)"]
        GRUB["Official Signed Shim + GRUB (Clean English Menu)<br/>1. Safe Preconfigured Install (Confirm Disk Only)<br/>2. Try Live Desktop (No Changes)<br/>3. Full Unattended Wipe (Opt-in Only)"]
        Installer["Stage 1: OS Install Phase<br/>Subiquity / Anaconda<br/>Offline Core + Fallback Mirrors for Drivers/Codecs/Native Apps"]
        PreDesktop["Stage 2: Pre-Desktop Phase<br/>Before=display-manager.service<br/>Plymouth Progress + Multi-Mirror Flathub Install"]
        Desktop["Ready-to-Use Linux Desktop<br/>Apps, Drivers, IME & Layout Ready; Zero Leftover Daemons"]
    end

    UI <--> IPC <--> Core
    Core --> WinPlat
    Core --> LinuxTest
    Payload --> WinPlat --> GRUB
    GRUB --> Installer --> PreDesktop --> Desktop
```

---

## 3. Rust Workspace 与目录规划

```text
goforlinux/
├── Cargo.toml                      # Rust Workspace 根配置
├── README.md                       # 英文优先主文档（面向全球 GitHub 社区）
├── docs/                           # 架构与规范文档
│   ├── architecture-and-mvp.md
│   ├── schemas.md
│   └── distro-adapters.md
├── catalog/                        # 静态元数据仓库（同步发布至全球 CDN / GitHub Pages）
│   ├── catalog.v1.json             # 发行版 ISO、官方 SHA256、全球分区域镜像池、精选软件与地区包
│   └── catalog.v1.json.minisig     # Minisign 签名，防止远端元数据被篡改
├── crates/
│   ├── gfl-schema/                 # UserIntent / Catalog / MirrorRanking 纯数据结构（Serde + ts-rs）
│   ├── gfl-mirror/                 # 全球分区域并发镜像测速器与回退排序算法
│   ├── gfl-catalog/                # 远端 catalog.json 拉取、Minisign 验签、缓存兜底 + Flathub API 客户端
│   ├── gfl-download/               # 多源断点续传下载器 + 官方 SHA256 强制校验
│   ├── gfl-adapter/                # DistroAdapter Trait + Ubuntu LTS Adapter + Fedora KDE Adapter
│   ├── gfl-usb/                    # ISO 9660/UDF 流式解包、FAT32/自适应双分区、GRUB 注入、VM/Ventoy 导出
│   ├── gfl-platform-win/           # Windows 专属：USB 防呆枚举与格式化、可选读取本机语言/键盘布局/时区/Wi-Fi、UAC 提权
│   └── gfl-cli/                    # 无头 CLI（开发调试、导出测试包、驱动 QEMU E2E 测试）
├── apps/
│   └── desktop/                    # Tauri v2 桌面客户端
│       ├── src-tauri/              # Tauri 入口、IPC 命令绑定
│       └── web/                    # 前端向导 UI（TypeScript + Vite + Tailwind + i18n）
└── tests/
    └── e2e-qemu/                   # QEMU + OVMF 无头 UEFI 端到端安装测试（覆盖 global 与 cn 两种 profile）
```

### 关键架构决策说明
1. **类型单一真相源**：`gfl-schema` 自动导出 TypeScript 类型，前后端零漂移。
2. **远端元数据验签**：`catalog.v1.json` 托管于 Cloudflare Pages / GitHub Pages（全球任何地区均高速可达），客户端内置只读 **Minisign 公钥**；验签失败直接拒绝并回退到本地内置快照。
3. **写盘最小权限原则**：主向导以普通权限运行，仅在“写入 U 盘”或“用户主动勾选读取本机 Wi-Fi 密码”时按需提权。

---

## 4. 核心子系统设计

### 4.1 全球分区域镜像测速与多源自动回退引擎
**目标**：利用用户在 Windows 下所处的真实本地网络，3 秒内测出所在大区（北美 / 欧洲 / 亚太 / 拉美 / 中国）最快且可用的镜像链，彻底消除全球各地裸装 Linux 时碰上龟速镜像或死源的痛点。

1. **分区域镜像池（按 `region` 标签路由）**：
   - 启动时根据 Windows 区域/时区自动选出候选池（如 `na`、`eu`、`apac`、`cn`），始终叠加 `global` 官方源兜底。
   - 四大源池独立测速：`iso`、`apt`（Ubuntu）、`dnf`（Fedora + RPM Fusion）、`flathub`（国际优先官方 Fastly CDN，中国等特殊区域优先高校镜像 + 官方兜底）。
2. **测速策略（3 秒内出结果）**：
   - 并发 `HEAD` 探测连通性 + `256KB Range` 实测 TTFB 与吞吐，单源超时 `2500ms`，产出 Top 3~4 有序回退链写入 `MirrorRanking`。
3. **目标机端自动回退与防卡死**：
   - 统一由 `gfl_run_with_fallback` 包装执行：连接超时 `10s`、低速熔断（连续 20 秒低于 `30KB/s` 立即切下一个源）。
   - Ubuntu 侧显式配置 `refresh-installer: update: false` 与 `apt.geoip: false`，杜绝安装器在联网自更新或 Snap 刷新阶段卡死。

### 4.2 应用商店与“两阶段预制”交付管线
用户体感：**在 Windows 像逛应用商店一样勾选 → 装完进 Linux 桌面直接就是成品**。

1. **Windows 端应用目录聚合（Global-First）**：
   - **一键场景套装（Presets）**：
     - **Everyday Essentials**：Chrome / Brave、VLC、LibreOffice、Bitwarden
     - **PC Gaming Ready（海外极高需求）**：Steam、Heroic / Lutris、GameMode、MangoHud + 自动 NVIDIA/Vulkan 驱动与解码器
     - **Creator & Dev**：VS Code、OBS Studio、GIMP、Obsidian、Git
     - **Regional Essentials（按 `RegionProfile` 自动呈现）**：如中国区自动展示 Fcitx5 拼音、中文字体优化、微信/QQ/WPS；日韩区自动启用对应输入法与字体。
   - **完整应用商店浏览（直连 Flathub 公开 API）**：按分类浏览、搜索、展示官方图标与评分/简介；我们不托管、不手搓软件包。
2. **目标机两阶段执行（均在用户看到桌面之前完成）**：
   - **阶段一（安装期 `late-commands` / `%post`）**：
     - 写入预设 Wi-Fi（及可选代理）→ 激活测速排第一的 APT/DNF 源（带回退）→ 按 `RegionProfile` 安装对应语言包/输入法/字体 → 通过目标机 `lspci` 动态探测并按需安装 NVIDIA 驱动与多媒体解码器 → 安装所选原生 `.deb`/`.rpm` 软件（如 Chrome、VS Code、Steam、地区原生包）→ 应用可选“类 Windows 桌面布局”。
   - **阶段二（首次进桌面前 `Before=display-manager.service`）**：
     - 绕开 Flatpak 无法在安装器 chroot 内运行的底层限制。
     - 首次启动进入图形登录前触发一次性 `gfl-pre-desktop.service`，通过 `plymouth display-message` 在开机画面展示简洁英文/本地化进度提示（如 `GoForLinux: Preparing your apps (2/5) — Installing Discord...`），按测速回退链装完所有 Flathub 应用。
     - **严格防卡死红线**：单应用超时熔断 + 全局总时长上限（默认 15 分钟）+ 单项失败不阻塞进桌面；完成后无条件 `systemctl disable` 并自删服务；仅当存在失败项时在桌面生成极简《Retry Failed Apps》快捷方式，全部成功时**桌面零残留**。

### 4.3 U 盘无损写入引擎与防呆安全护栏
1. **默认分区布局（UEFI 64-bit 原生，免 MOK 蓝屏）**：
   - **GPT + 单一 FAT32 分区**，卷标统一为 `GOFORLINUX`（10 字符全大写 ASCII）。
   - 流式解包官方原版 ISO，原封不动保留微软签名的 `EFI/BOOT/BOOTX64.EFI`（`shimx64.efi`）与 `grubx64.efi`，确保全球绝大多数品牌笔记本在 **Secure Boot 开启状态下原生启动无 MOK 蓝屏**。
   - **4GB 单文件自适应兜底**：解包前扫描 ISO 文件大小；若存在单文件 $\ge 4\text{ GiB}$，自动切换至双分区方案（512MB FAT32 放 EFI/GRUB/配置 + exFAT/NTFS 数据分区）。
2. **GRUB 菜单规范（强制使用简洁英文，避免固件字库乱码）**：
   - GRUB 默认字库在不同 UEFI 主板上渲染 CJK 字符极易变豆腐块，因此启动菜单**统一使用清晰易懂的英文文案**：
     1. `GoForLinux: Safe Preconfigured Install (Confirm Disk Only) [Recommended]`
     2. `Try Live Desktop (No Changes to This PC)`
     3. `GoForLinux: Full Unattended Wipe Install (ERASES ENTIRE DISK)`（仅在向导显式二次确认开启时生成）
3. **Windows 写盘防呆与本机信息继承**：
   - 仅允许写入 `BusType == USB` 且 `Removable` 的设备（内置硬盘硬隔离，外接 SSD/HDD 需二次解锁确认）。
   - 支持一键继承 Windows 当前的 **Language / Timezone / Keyboard Layout（对欧洲、日韩等非美式键盘用户极其重要） / Wi-Fi（需用户主动授权）**。
4. **轻量辅助导出（VM / Ventoy 模式）**：
   - 同步支持导出 1~2MB 的虚拟机 `CIDATA`/`OEMDRV` 测试种子 ISO，以及 `ventoy.json` 兼容配置包（兜底老旧 Legacy BIOS 或多系统玩家）。

---

## 5. 端到端自动化测试策略

在 Linux 开发机与 GitHub Actions CI 建立三级验证，并且 **L3 必测 `global`（en-US + US/EU 镜像 + Gaming/Flathub 套装）与 `cn`（zh-CN + 国内镜像 + Fcitx5/本土包）两套配置**：
1. **L1 单元测试（秒级）**：Schema 校验、SHA-512 密码哈希、多区域镜像测速排序与回退、Ubuntu/Fedora 模板快照测试、`grub.cfg` 校验。
2. **L2 静态语法校验（秒级）**：`cloud-init schema`、`ksvalidator`、`shellcheck`。
3. **L3 真机级 QEMU + OVMF (UEFI) 闭环测试（分钟级）**：
   - `gfl-cli` 生成虚拟 UEFI 启动盘 → 挂载 30GB 空白 qcow2 → OVMF UEFI（含 Secure Boot 变体）自动安装并重启 → 校验 `gfl-pre-desktop.service` 正常退出清理、用户可登录、对应区域的源/键盘/输入法/软件全部就位。

---

## 6. 开源、海外传播与分发策略

1. **开源与社区运营（Global-First）**：
   - **MIT / Apache-2.0** 全开源，GitHub 仓库、README、Issue 模板、贡献指南全部**英文优先**。
   - 精准切入海外高热度渠道：`r/linux`、`r/Ubuntu`、`r/Fedora`、`r/linux_gaming`、Hacker News、Linux YouTube 博主评测（“Windows 10 EOL? Turn any old PC into a pre-configured Linux desktop in 4 clicks”）。
2. **分发与代码签名（解决 Windows SmartScreen 拦截）**：
   - **GitHub Releases + SignPath.io**（免费给合规开源项目提供代码签名）。
   - **Microsoft Store（英文主架 + 多语言本地化）**：打包 MSIX 上架（免费版或自愿支持版），天然获得微软官方商店签名与自动更新，极大降低海外普通 Windows 用户的下载信任门槛。
3. **零服务器成本热更新**：
   - `catalog.v1.json` 与签名文件托管在 Cloudflare Pages / GitHub Pages，每日 CI 自动巡检全球镜像与官方直链活性。

---

## 7. 分阶段 MVP 实施里程碑

### Phase 0：仓库初始化与高风险闭环 POC（1~2 周）
- 初始化 Rust Workspace（`gfl-schema`, `gfl-adapter`, `gfl-usb`, `gfl-cli`）。
- 跑通双发行版（Ubuntu 24.04 LTS + Fedora KDE）在 **`global`（默认）与 `cn`** 两种 Profile 下的配置生成。
- **硬验收标准**：Linux 本地 **QEMU + OVMF** 分别完整跑通 1 次 Ubuntu 与 1 次 Fedora KDE 的 UEFI 安装 → 进桌面前自动安装 Flathub 应用 → 进入成品桌面验证。

### Phase 1：无头核心引擎完备（2 周）
- 完成 `gfl-mirror`（全球分区域并发测速与多源回退链）。
- 完成 `gfl-catalog`（Minisign 验签热更新 + Flathub API 搜索与分类聚合）。
- 完成 `gfl-download`（断点续传 + 官方 SHA256 校验 + 本地 ISO 拖拽）。
- 完成 `gfl-usb`（UEFI FAT32 解包写入 + 4GB 自适应双分区 + 英文 GRUB 注入 + VM/Ventoy 包导出）。

### Phase 2：Windows 平台适配与 Tauri v2 全球化向导（2~3 周）
- 实现 `gfl-platform-win`（USB 防呆枚举格式化、可选读取 Windows 语言/键盘布局/时区/Wi-Fi、UAC 提权）。
- 实现英文优先 + i18n（首批 `en-US` / `zh-CN`）的四步极简向导 UI：
  1. Choose Your Vibe / Distro（Ubuntu LTS 通用稳妥 vs Fedora KDE 类 Windows/游戏友好）+ 安全模式
  2. Account, Keyboard & Network（一键继承 Windows 设置 + 全球镜像自动测速结果展示）
  3. Pre-install App Store（一键场景包 Gaming/Everyday/Creator + Flathub 全量商店 + 地区专属包）
  4. Flash USB / Export VM Bundle（写入进度 + 按品牌整理的“重启按 F12/F2/Esc 进 U 盘启动”傻瓜图文指引）
- 实机验证 3~5 台不同品牌电脑（含 NVIDIA 独显、Secure Boot 开启、非美式键盘布局）。

### Phase 3：V1.0 全球开源公测与微软商店上架（1~2 周）
- 上线 `catalog` 每日全球镜像/直链巡检工作流。
- 打通 GitHub Actions Windows 自动打包、SignPath 签名与 Microsoft Store MSIX 上架。
- 在海外社区发布 V1.0 公测并收集反馈。

### V2 Roadmap（明确延后项）
- **对外开放“装机配方（Recipe）”导入/导出与社区分享**（如 “Win10 Refugee Pack” / “Living Room Gaming PC” / “长辈看剧版”）。
- **Windows 免 U 盘安全双系统向导**（含 BitLocker 检测、快速启动关闭、一键安全回退）。
- **扩展第 3 个场景发行版**（优先考虑海外呼声极高的 **Bazzite** 游戏掌机/桌面不可变发行版，或轻量级老机发行版）。

## 8. Phase 6 (`v0.4.0`)：`Linux To Go` 随身固态工作站引擎与全平台供应链闭环

1. **`Linux To Go`（`OutputMode::LinuxToGo`）四大底层工程铁律**：
   - **铁律 1（硬件 4K 随机写准入与闪存延寿）**：在 `gfl-platform-win` 中实现跨平台（Windows `FILE_FLAG_NO_BUFFERING`、Linux `O_DIRECT` + `fdatasync`、macOS `/dev/rdiskN` + `F_NOCACHE` + `F_FULLFSYNC`）64 位点无损先读后写原样恢复的 4 KiB 随机写入测速器；硬性要求外置盘容量 `>= 32 GB` 且物理 4K 随机写入 `>= 5.0 MB/s`，红牌拦截普通慢速 U 盘；系统内启用 `btrfs compress=zstd:1,noatime,ssd`、纯内存 `zram` 与 `journald` `64M` 限额。
   - **铁律 2（`.raw.zst` 流式直刷 + 纯 Rust GPT 重定位 + 零宿主 EFI 污染）**：通过 `.github/workflows/build-togo-images.yml` + `scripts/build-togo-image.sh` 可复现构建 Ubuntu 26.04 LTS、Fedora KDE 45 与 Bazzite `.raw.zst` 黄金镜像；`gfl-usb::togo` 使用纯 Rust `ruzstd` 流式直刷扇区，将备用 GPT 头重定位至任意容量 SSD 物理末尾，在尾部追加 `GFLSEED`（`32 MiB` FAT32）与可选 `GFLCACHE` 分区，将第 2 分区 `GFLROOT` 一步拉满中间全部空间，并严格使用可移动介质标准引导路径 `/EFI/BOOT/BOOTX64.EFI`（微软签名 shim），零修改宿主内置盘与主板 NVRAM。
   - **铁律 3（首次启动 `< 3 秒` 在线满盘扩容与本地高速侧载）**：`gfl-togo-early.service` 在 `display-manager.service` 之前运行 `gfl-togo-init.sh`，在线扩容 `GFLROOT`（`btrfs filesystem resize max` / `resize2fs`）、应用账号/`$6$` 密码哈希/语言时区/Wi-Fi/SSH 公钥、以 USB 3.2 速度侧载 `GFLCACHE` 离线包，并擦除销毁 `GFLSEED`。
   - **铁律 4（跨主机漫游与宿主内置盘安全隔离）**：全驱动通用 `initramfs` + 纯动态 Wayland KMS（零静态 `xorg.conf`），配合 `99-gfl-togo-host-disk-guard.rules`（`ENV{UDISKS_AUTO}="0"` 禁止自动挂载宿主内置 Windows/BitLocker 磁盘）与 `99-gfl-togo-no-hibernate.conf`（`AllowHibernation=no`）。
2. **供应链加固、盘后自校验与三端原生分发**：
   - `SC-01/02/03` & `IPC-01/02`：`GFLCACHE` 离线直装包强制绑定宿主端 SHA-256（`GFL_DIRECT_SHA256`）并以 `ro,nosuid,nodev,noexec` 挂载；OSTree ref 严格过滤防路径穿越；`O_NOFOLLOW` 阻断符号链接置换；Unix 提权套接字增加内核 `SO_PEERCRED` / `getpeereid` UID 强校验，Windows 提权固定 `System32` 工作目录。
   - `REL-01`（`verify_usb_image`）：常规 UEFI 安装盘写入完成后嵌入 `/gfl/flash-manifest.json`，并在释放设备前自动回读校验主备 GPT CRC-32 与全部分区关键载荷 SHA-256。
   - 三端 Fan-In 发布流水线：GitHub Actions 原生构建 Windows（`.exe`/`.msi`/便携版）、macOS Apple Silicon（`.dmg`/`.app.tar.gz`）与 Linux（`.deb`/`.rpm`）桌面端及三端 `gfl` CLI，统一签发 `SHA256SUMS.txt` 与 SLSA Build Provenance 证明。
