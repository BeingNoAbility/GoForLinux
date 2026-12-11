# GoForLinux — 双发行版 Adapter 与注入规范（Global-First）

> 本文档给出 V1 首发双发行版（**Ubuntu LTS Desktop** + **Fedora KDE Desktop Live**）的无人值守配置规范、启动参数注入、全球多镜像源回退机制，以及共享的“首次进桌面前（Pre-Desktop）”预装流水线。  
> 所有地区专属项（CJK 输入法/字体、地区镜像、地区应用）均由 `UserIntent.localization.region_profile` 与 `experience.*` 条件驱动，默认输出纯净、高速的全球通用配置。

---

## 1. 通用架构约束（所有 Adapter 必须遵守）

1. **U 盘统一卷标**：`GOFORLINUX`（10 字符全大写 ASCII，FAT32 / GRUB / Linux `by-label` 全兼容）。
2. **目录隔离**：所有 GoForLinux 注入的配置、脚本与回退镜像列表统一放在 U 盘根目录的 `/gfl/` 下，绝不污染官方 ISO 解包目录（唯一修改的官方文件只有纯文本 `boot/grub/grub.cfg`）。
3. **三项英文引导菜单规范（避免 UEFI 固件字库乱码）**：
   - 项 0（默认，倒计时 5 秒）：`GoForLinux: Safe Preconfigured Install (Confirm Disk Only)`
   - 项 1：`Try Live Desktop (No Changes to This PC)`
   - 项 2（仅当 `safety_mode == full_wipe_unattended` 时生成）：`GoForLinux: Full Unattended Wipe Install (ERASES ENTIRE DISK)`
4. **安全容错红线**：
   - 安装期任何第三方软件下载失败、网络超时**必须非阻塞（`|| true`）并写入 `/var/log/goforlinux-install.log`**，绝不允许因单个源抖动导致操作系统安装失败。
   - 所有联网操作统一封装在 `/usr/local/lib/goforlinux/fallback.sh` 中，具备“连接超时 10s + 低速熔断（20s 低于 30KB/s）+ 自动切换下一镜像源”能力。

---

## 2. Adapter A：Ubuntu LTS Desktop（`ubuntu-subiquity-v1`）

### 2.1 U 盘注入布局
```text
/                                 (FAT32, LABEL=GOFORLINUX)
├── boot/grub/grub.cfg            # 注入 GoForLinux 英文引导菜单
├── EFI/BOOT/BOOTX64.EFI          # 官方微软签名 shimx64.efi（原封不动，Secure Boot 直通）
├── EFI/BOOT/grubx64.efi          # 官方签名 GRUB（原封不动）
├── casper/...                    # 官方原版 ISO 解包文件
└── gfl/
    ├── seed/
    │   ├── meta-data             # NoCloud 元数据
    │   └── user-data             # Subiquity autoinstall.yaml（安全模式）
    ├── seed-wipe/                # （可选）全自动抹盘模式专用 user-data
    │   ├── meta-data
    │   └── user-data
    └── scripts/
        ├── fallback.sh           # 多镜像源自动回退库
        ├── write-wifi.sh         # 写入 NetworkManager Wi-Fi 配置（0600 权限）
        ├── install-stage1.sh     # 安装期：换源 / 驱动 / 解码器 / 游戏库 / 条件 CJK / 原生应用 / 桌面布局
        └── pre-desktop.sh        # 首次进桌面前 Flathub 预装脚本
```

### 2.2 GRUB 启动参数注入要点
利用 Ubuntu 内核原生 `ds=nocloud` 指向挂载于 `/cdrom` 的 U 盘路径：

```grub
set timeout=5
set default=0

menuentry "GoForLinux: Safe Preconfigured Install Ubuntu LTS (Confirm Disk Only)" {
    set gfxpayload=keep
    linux   /casper/vmlinuz autoinstall "ds=nocloud;s=/cdrom/gfl/seed/" quiet splash ---
    initrd  /casper/initrd
}

menuentry "Try Ubuntu LTS Live (No Changes to This PC)" {
    set gfxpayload=keep
    linux   /casper/vmlinuz quiet splash ---
    initrd  /casper/initrd
}
```
> **关键校验点**：分号 `;` 在 GRUB 中会被当成命令分隔符，必须双引号包裹 `"ds=nocloud;s=/cdrom/gfl/seed/"` 或转义 `\;`。

### 2.3 `autoinstall.yaml` 核心规范与防卡死设计

```yaml
#cloud-config
autoinstall:
  version: 1

  # 【防卡死 1】禁止安装器联网自更新，确保全球网络下安装流程可预测、不卡死
  refresh-installer:
    update: false

  # 【防卡死 2】禁用安装期默认全量更新与缓慢的 GeoIP 探测，改由 Windows 测速后的最快区域源接管
  updates: none
  apt:
    geoip: false
    preserve_sources_list: false
    fallback: offline-install
    primary:
      - arches: [amd64, i386]
        uri: "{{MIRROR_APT_PRIMARY}}"
    security:
      - arches: [amd64, i386]
        uri: "{{MIRROR_APT_PRIMARY}}"

  # 【安全护栏】默认模式仅在选盘界面停下来让人确认；全自动模式则省略此段并写入 storage.layout
  interactive-sections:
    - storage

  locale: "{{LOCALE}}"
  timezone: "{{TIMEZONE}}"
  keyboard:
    layout: "{{KEYBOARD_LAYOUT}}"
    variant: "{{KEYBOARD_VARIANT}}"

  identity:
    hostname: "{{HOSTNAME}}"
    username: "{{USERNAME}}"
    realname: "{{DISPLAY_NAME}}"
    password: "{{PASSWORD_SHA512}}"

  # 驱动安装统一交由 stage1 脚本走已测速镜像源 + lspci 动态探测
  drivers:
    install: false

  late-commands:
    - mkdir -p /target/usr/local/lib/goforlinux
    - cp -r /cdrom/gfl/scripts/* /target/usr/local/lib/goforlinux/
    - chmod +x /target/usr/local/lib/goforlinux/*.sh
    - /target/usr/local/lib/goforlinux/write-wifi.sh /target
    - curtin in-target --target=/target -- /usr/local/lib/goforlinux/install-stage1.sh || true
    - curtin in-target --target=/target -- /usr/local/lib/goforlinux/register-pre-desktop.sh || true
```

### 2.4 Ubuntu 阶段一（`install-stage1.sh`）关键动作
1. **多源回退激活 APT**：遍历 `MIRROR_APT_CHAIN`，通过 `apt-get update` 锁定首个高速可用源，写入 `/etc/apt/sources.list.d/ubuntu.sources`（DEB822 格式）。
2. **显卡驱动与多媒体解码器（目标机动态探测）**：
   - `auto_gpu_driver == true` 且 `lspci -nn | grep -iE 'VGA|3D' | grep -i nvidia` 命中时，调用 `ubuntu-drivers install` 自动安装适配的闭源驱动。
   - `multimedia_codecs == true` 时，预先用 `debconf-set-selections` 接受 EULA 后安装 `ubuntu-restricted-extras`，避免弹窗卡死。
3. **Gaming Ready 套装（`gaming_ready == true`，海外核心需求）**：
   - 启用 `i386` 多架构（`dpkg --add-architecture i386`），安装 `gamemode`、`mangohud`、`vulkan-tools` 及对应 32 位 Vulkan 运行库（Steam 本体按 `curated_ids` 触发 `steam-installer`）。
4. **条件化区域与 CJK 语言支持（仅当对应开关启用时执行）**：
   - `ime_preset == fcitx5_pinyin`：安装 `language-pack-zh-hans`、`fcitx5`、`fcitx5-pinyin` 与 GTK/Qt 前端，并配置 `im-config -n fcitx5`。
   - `ime_preset == fcitx5_mozc` / `fcitx5_hangul`：按需安装日文/韩文输入法包。
   - `cjk_font_tuning == true`：安装 `fonts-noto-cjk` 并写入 `/etc/fonts/local.conf` 优化清晰度。
5. **原生软件直装**：
   - 遍历 `curated_ids`：对 `direct_deb` 下载至 `/tmp` 后用 `apt-get install -y /tmp/xxx.deb` 解决依赖安装；对 `apt_pkg` 直接安装。
6. **类 Windows 桌面布局预设（`windows_like_desktop == true`）**：
   - 写入 `/etc/dconf/db/local.d/01-goforlinux` 并执行 `dconf update`，将 Dock 置于屏幕底部并启用点击最小化。
7. **Flatpak 基础环境预置**：
   - 预先安装 `flatpak` 与 `gnome-software-plugin-flatpak` 本体，为阶段二铺平道路。

---

## 3. Adapter B：Fedora KDE Desktop Live（`fedora-anaconda-live-v1`）

### 3.1 Fedora Live ISO 的关键架构约束
- Fedora KDE Live ISO 采用 `LiveOS/squashfs.img` 整包拷贝部署，**Anaconda 会忽略 Kickstart 中的 `%packages` 段**。
- 所有镜像替换、RPM Fusion、解码器、NVIDIA 驱动、Gaming 运行库、条件化 CJK 输入法与原生 `.rpm` 软件**统一在 `%post` 中执行**。
- 关键脚本通过 heredoc 直接内联写入 `/usr/local/lib/goforlinux/`，避免 `%post` 挂载 U 盘路径因设备名漂移而失效。

### 3.2 GRUB 启动参数注入要点
```grub
set timeout=5
set default=0

menuentry "GoForLinux: Safe Preconfigured Install Fedora KDE (Confirm Disk Only)" {
    linuxefi /images/pxeboot/vmlinuz root=live:CDLABEL=GOFORLINUX rd.live.image inst.ks=hd:LABEL=GOFORLINUX:/gfl/ks-safe.cfg quiet
    initrdefi /images/pxeboot/initrd.img
}

menuentry "Try Fedora KDE Live (No Changes to This PC)" {
    linuxefi /images/pxeboot/vmlinuz root=live:CDLABEL=GOFORLINUX rd.live.image quiet
    initrdefi /images/pxeboot/initrd.img
}
```
> **关键校验点**：将 U 盘卷标统一设为 `GOFORLINUX` 后，`root=live:CDLABEL=GOFORLINUX` 与 `inst.ks=hd:LABEL=GOFORLINUX:` 保持完全一致。

### 3.3 `ks-safe.cfg` 核心规范

```kickstart
# GoForLinux Generated Kickstart (Safe Interactive Storage Mode)
graphical
lang {{LOCALE}}
keyboard --xlayouts='{{KEYBOARD_XKB}}'
timezone {{TIMEZONE}} --utc

rootpw --lock
user --name={{USERNAME}} --gecos="{{DISPLAY_NAME}}" --groups=wheel --iscrypted --password={{PASSWORD_SHA512}}
network --hostname={{HOSTNAME}}

# 【安全护栏】安全模式下刻意省略 clearpart / autopart / part，
# 强制 Anaconda WebUI 仅停留在“Installation Destination（选盘）”等待人工确认；
# 若用户显式勾选全自动抹盘，则生成 ks-wipe.cfg，附加 zerombr + clearpart --all + autopart --type=btrfs。

reboot

%post --erroronfail=false --log=/var/log/goforlinux-install.log
mkdir -p /usr/local/lib/goforlinux
# ...（内联写入 Wi-Fi 配置、fallback.sh、install-stage1.sh、pre-desktop.sh）...
/usr/local/lib/goforlinux/install-stage1.sh || true
/usr/local/lib/goforlinux/register-pre-desktop.sh || true
%end
```

### 3.4 Fedora 阶段一（`install-stage1.sh`）关键动作
1. **区域适配的 DNF 加速策略**：
   - 在 `region_profile == global`（欧美等网络畅通地区）：写入 `max_parallel_downloads=8`、`fastestmirror=True`，保留测速最快的区域直连源并在失败时回退至 Fedora 官方 Metalink。
   - 在 `region_profile == cn` 等弱国际出口区域：优先使用测速排第一的国内高校/云镜像 `baseurl` 替换 `metalink`，并按回退链表切换。
2. **RPM Fusion + 多媒体解码器 + Gaming Ready**：
   - 按测速后的 RPM Fusion 源安装 `rpmfusion-free-release` 与 `rpmfusion-nonfree-release`。
   - `multimedia_codecs == true`：用 `ffmpeg` 替换 `ffmpeg-free`（`--allowerasing`），并补齐 H.264/HEVC 硬件加速解码器。
   - `gaming_ready == true`：安装 `gamemode`、`mangohud`、`vulkan-loader.i686`（Steam 经由 RPM Fusion Nonfree 安装）。
3. **NVIDIA 独显动态探测与 Secure Boot 安全策略**：
   - 仅当 `lspci` 检测到 NVIDIA 显卡时安装 `akmod-nvidia`、`xorg-x11-drv-nvidia-cuda`。
   - **关键防黑屏处理**：若检测到目标机处于 UEFI Secure Boot 开启状态（`mokutil --sb-state`），在构建内核模块后记录清晰的开机引导提示（或按 Fedora 官方 `kmodgenca` 流程引导一次性注册本机 MOK 密钥），避免未知原因的黑屏。
4. **条件化区域与 CJK 支持**：
   - 仅当 `ime_preset != none` 时安装对应语言包与 `fcitx5`（如 `fcitx5-chinese-addons` / `fcitx5-mozc` / `fcitx5-hangul`、`kcm-fcitx5`），并在 `/etc/xdg/kwinrc` 中启用 KDE Wayland 虚拟键盘集成。
   - 欧美默认配置下保持纯净零多余包。
5. **原生 `.rpm` 软件直装**：
   - 按 `curated_ids` 拉取官方 `.rpm` 并用 `dnf install -y` 补全依赖。

---

## 4. 共享阶段二：首次进桌面前预装流水线（Pre-Desktop Provisioner）

解决 **Flatpak 无法在安装期 chroot 中运行**的限制，让用户在首次看到桌面时即拿到完整预制成品（海外生态中 Discord / Spotify / OBS / Heroic / Bitwarden / VLC / Obsidian 等主力软件均经由 Flathub 交付）。

### 4.1 Systemd Unit 规范（`/etc/systemd/system/gfl-pre-desktop.service`）

```ini
[Unit]
Description=GoForLinux Pre-Desktop App Provisioning
After=network-online.target NetworkManager-wait-online.service dbus.service
Wants=network-online.target
Before=display-manager.service

[Service]
Type=oneshot
TimeoutStartSec=900
ExecStart=/usr/local/lib/goforlinux/pre-desktop.sh
StandardOutput=append:/var/log/goforlinux-pre-desktop.log
StandardError=append:/var/log/goforlinux-pre-desktop.log

[Install]
WantedBy=multi-user.target
```

### 4.2 `pre-desktop.sh` 行为与防卡死契约
1. **无 Flatpak 任务时秒过**：若 `flatpak_ids` 为空，根本不注册此服务，首次开机零耗时。
2. **网络等待上限**：最多等待 `25 秒` 让预设 Wi-Fi 完成连接；超时仍无网则立即放行进入桌面，并在桌面留下极简的 `Retry-App-Setup.desktop`。
3. **Plymouth 实时进度文案**：
   - 按用户语言在启动画面显示简洁进度，如 `GoForLinux: Preparing your apps (2/5) — Installing Discord...`，消除“卡黑屏”焦虑。
4. **Flathub 多源自动回退**：
   - 按 `UserIntent.mirrors.flathub` 顺序探测 `summary.idx`：国际用户直接命中最快的 `dl.flathub.org`（Fastly CDN）；中国区用户自动命中 SJTU / USTC 镜像并在异常时回退官方源。
   - 单应用安装超时 `240 秒`，失败记录日志并继续下一个，**永不阻塞开机进入桌面**。
5. **彻底自清理（零常驻残留）**：
   - 执行结束无条件 `systemctl disable gfl-pre-desktop.service && rm -f /etc/systemd/system/gfl-pre-desktop.service`，第二次开机起零额外开销。

---

## 5. Phase 0 POC 高危验证清单

在进入前端 UI 开发前，QEMU + OVMF 必须逐项验证以下两套核心场景（`global` 英文主力场景 + `cn` 中文区域场景）：
- [ ] **Global 场景（Ubuntu + Fedora KDE）**：`en_US.UTF-8` + 非美式键盘（如 `de`）+ `gaming_ready` + Flathub 应用（VLC / Discord）在 UEFI 下完整安装并进入桌面。
- [ ] **CN 场景（Ubuntu + Fedora KDE）**：国内测速镜像链 + `refresh-installer: update: false` 防卡死 + Fcitx5 拼音 + Noto CJK 字体 + SJTU Flathub 镜像回退完整跑通。
- [ ] **半无人安全护栏**：Ubuntu `interactive-sections: [storage]` 与 Fedora Partial Kickstart 均确实跳过所有前置页，唯独停在选盘确认界面。
- [ ] **全英文 GRUB 菜单 & Secure Boot**：UEFI Secure Boot 开启下引导直通无 MOK 蓝屏，菜单文字零乱码。
- [ ] **Wi-Fi 预置与 Pre-Desktop 自清理**：安装期写入的 NetworkManager 配置在首次开机生效，`gfl-pre-desktop.service` 完成后自动清除且不拖慢二次开机。
