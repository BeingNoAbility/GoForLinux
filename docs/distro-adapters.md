# GoForLinux — 发行版 Adapter 与注入规范

> 本文档记录**当前版本**在 `crates/gfl-adapter`、`crates/gfl-agent` 与 `crates/gfl-usb` 中的发行版适配与注入实现方式，覆盖 `ubuntu-subiquity-v1`、`fedora-anaconda-live-v1`、`fedora-atomic-v1` 以及 `Linux To Go` 流水线。
> 底层设计原则见 [AGENTS.md](../AGENTS.md)，方案取舍见 [design-tradeoffs.md](./design-tradeoffs.md)，当前实测上游契约见 [UPSTREAM_CONTRACTS.md](./UPSTREAM_CONTRACTS.md)。

## 1. 通用架构约束（所有 Adapter 强制遵守）

1. **统一 FAT32 卷标**：`GOFORLINUX`（10 字符全大写 ASCII，FAT32 / GRUB `search --label` / Linux `CDLABEL=` 全兼容；双分区大镜像模式下引导分区卷标 `GFLBOOT`）。
2. **目录隔离与 Secure Boot 直通**：
   - 官方微软签名 `EFI/BOOT/BOOTX64.EFI`（`shimx64.efi`）与 `grubx64.efi` **原字节保留**。
   - 所有 GoForLinux 生成文件统一收纳于 `/gfl/` 下；唯一重写的官方文件为纯文本 `grub.cfg`（原始菜单完整保留在 `Advanced options (original boot menu)` 子菜单内）。
3. **纯 Rust 静态 musl 运维代理 (`gfl-agent`) 与凭据分离（零 Shell 注入面）**：
   - 目标机端所有装机、存储守卫、To-Go 首启、自检与 NTFS 游戏库逻辑已全面收口为单文件静态链接的 `x86_64-unknown-linux-musl` 二进制 `/usr/local/bin/gfl-agent`（附多调用软链 `gfl-doctor`、`gfl-ntfs-steam-helper`、`gfl-setup-nvidia-mok`），由 `gfl-adapter` 编译期校验 ELF 头后直接嵌入，彻底告别数百行内联 Shell/Python 脚本。
   - 非敏感元数据写入 `0644` 的 `/usr/local/lib/goforlinux/plan-meta.json`，敏感凭据（代理认证、临时哈希等）隔离写入 `0600` 的 `/usr/local/lib/goforlinux/plan-secrets.json`；Wi-Fi 预共享密钥写入 `0600` 的 `/etc/NetworkManager/system-connections/goforlinux-wifi.nmconnection`；`/var/log/goforlinux.log` 强制 `0600` 权限并对 URL 凭据脱敏。
4. **全自动清盘模式的单内盘安全门禁（Single-Internal-Disk Wipe Guard）**：
   - 在 `safety_mode == full_wipe_unattended` 下，**严禁**盲目使用 `size: largest` 或无限制 `clearpart --all`（防止在“512 GB NVMe 系统盘 + 2 TB 机械备份盘”台式机上误抹数据盘）。
   - Ubuntu（`early-commands`）与 Fedora（`%pre`）均扫描 `/sys/block/*`，剔除虚拟块设备（`loop*`/`ram*`/`zram*`/`sr*`/`dm-*`/`md*`/`mmcblk*boot*`/`mmcblk*rpmb*`）、承载安装介质的设备（`/cdrom`、`/run/initramfs/live` 及卷标 `GOFORLINUX`/`GFLBOOT`/`CIDATA`/`OEMDRV`）、USB 总线传输设备（sysfs `/usb` 或 `ID_BUS=usb`）、只读/可移动设备（`ro=1`/`removable=1`）及 `< 8 GiB` 小容量盘：
     - **仅当合格内部磁盘数量严格为 `1` 时**，才锁定该唯一磁盘自动分区；
     - **若检测到 `0` 块或 `> 1` 块内部磁盘**，自动降级回图形化安装器的磁盘选择界面（Ubuntu `interactive-sections: [storage]` / Fedora `Installation Destination`），并将原因写入日志。
5. **双系统硬件时钟与 SSH 加固**：
   - `safety_mode == interactive_storage`（双系统主流场景）默认启用本地 RTC 时钟兼容（`timedatectl set-local-rtc 1` / `/etc/adjtime` `LOCAL`），消除切回 Windows 后系统时间偏差 8 小时的经典痛点。
   - 若配置了 `ssh_authorized_keys`，以目标用户真实 UID/GID 原子落盘 `~/.ssh/authorized_keys`（`0600`）并恢复 SELinux 上下文；若启用 `enable_ssh_server` 且公钥实际落盘成功，自动写入高优先级 `/etc/ssh/sshd_config.d/10-goforlinux-keyonly.conf`（优先于 `50-cloud-init.conf` / `50-redhat.conf`）强制关闭密码 SSH 登录与 root 登录。
6. **全英文 GRUB 菜单标题**（规避主板 UEFI 固件缺中文字库导致方块乱码）：
   - 默认项（5 秒倒计时）：`GoForLinux: Safe Preconfigured Install of <Distro> (Confirm Disk Only)`
   - 体验项：`Try <Distro> Live Desktop (No Changes to This PC)`
   - 可选高危项（仅 `safety_mode == full_wipe_unattended` 时生成）：`GoForLinux: Full Unattended Install of <Distro> (ERASES ENTIRE DISK)`

## 2. Adapter A：Ubuntu LTS Desktop（`ubuntu-subiquity-v1`）

### 2.1 U 盘与 CIDATA 种子注入布局（`gfl/payload/` 凭据隔离）

Subiquity 会将 `user-data` 原文及每一条 `late-commands` 完整写入目标系统的 `/var/log/installer/autoinstall-user-data` 与 `subiquity-server-debug.log`。为彻底杜绝 Wi-Fi 明文密码与带认证代理凭据落入安装器日志：
- 所有 `InstalledFile` 独立暂存于安装介质 `gfl/payload/{idx:02}-{basename}`（以及 `export-vm` 的 `CIDATA` 种子镜像 `gfl-payload/{idx:02}-{basename}`），带 `user:pass@` 的认证代理仅写入 `0600` 权限独立配置文件而不写入 `autoinstall.proxy`：

```text
/                                 (FAT32, LABEL=GOFORLINUX)
├── boot/grub/grub.cfg            # 基于原盘 grub.cfg 动态解析内核路径后生成的英文菜单
├── EFI/BOOT/BOOTX64.EFI          # 官方微软签名 shim（原封不动）
├── casper/...                    # 官方 ISO 解包文件
└── gfl/
    ├── README.txt                # 启动热键说明与 Wi-Fi 隐私提醒
    ├── intent.redacted.json      # 脱敏后的配置快照（供排障或配方复用）
    ├── payload/                  # 独立暂存载荷（避免 user-data 内联 base64 泄露凭据）
    │   ├── 00-plan-meta.json     # 0644 非敏感装机元数据
    │   ├── 01-plan-secrets.json  # 0600 隔离敏感凭据（代理认证等）
    │   ├── 02-gfl-agent          # 0755 静态 musl 目标机运维代理
    │   ├── 03-setup-receipt.html # 离线装机成绩单与同款配方二维码
    │   └── ...                   # 可选 goforlinux-wifi.nmconnection (0600) 等
    ├── seed/                     # 安全半自动模式 NoCloud 种子（零明文/base64 凭据）
    │   ├── meta-data
    │   └── user-data
    └── seed-wipe/                # （可选）全自动单盘守护模式 NoCloud 种子
        ├── meta-data
        └── user-data
```

- `gfl/payload/manifest.json`（及种子镜像内 `gfl-payload/manifest.json`）声明所有待落盘文件的相对路径、目标路径与权限位；`early-commands` 与 `late-commands` 通过极简引导指令调用 `gfl-agent storage-guard`、`gfl-agent stage-payload`、`gfl-agent cache-mount`（挂载至 `/target/var/cache/gfl-offline-cache`）与 `gfl-agent cache-umount`，避免路径穿越与 `umask 077` 目录权限污染。
- 针对 **Ventoy** 同镜像多配方共存菜单：模板按用户名与主机名生成确定性无冲突路径 `gfl/ventoy/<distro-id>--<slug>-safe.yaml`（Fedora 为 `.ks` + 共享 `live-bridge.tar.gz`），`gfl-usb` 在合并 `ventoy/ventoy.json` 时默认按同一 `image` 追加并去重 `"template"` 数组，允许同一份 `/ISO/<filename>.iso` 并存多套不同装机配方（同时支持网页端纯前端 WebCrypto `$6$` SHA-512 离线生成 `GoForLinux-Ventoy-Bundle.zip`）。

### 2.2 Subiquity 防卡死、HiDPI 与桌面调优要点

- 强制关闭安装器自更新与在线驱动探测：`refresh-installer.update: false`、`apt.geoip: false`、`drivers.install: false`、`oem.install: false`、`codecs.install: false`、`source.search_drivers: false`。
- `apt.fallback: offline-install` + 安装期临时 `disable_suites: [security]`；进入 `gfl-agent apply --stage install` 后，无论联网或离线均写入含 `${suite}-security` 的完整 DEB822 `/etc/apt/sources.list.d/ubuntu.sources`（代理配置 `/etc/apt/apt.conf.d/95goforlinux-proxy` 仅在显式 `apply_to_target = true` 且代理可达时以 `0600` 写入，自动将 `socks5://` 归一为 `socks5h://`；漫游代理不可达时通过 `ProxyPolicy::DirectOnly` 注入 `-o Acquire::http::Proxy=DIRECT -o Acquire::https::Proxy=DIRECT` 并剥离环境变量回退直连）。
- Wayland 原生输入法与高分屏缩放：Ubuntu GNOME 使用原生 `ibus`（`ibus-libpinyin` / `ibus-mozc` / `ibus-hangul`），并在 Mutter `experimental-features` 中同时开启 `['scale-monitor-framebuffer', 'xwayland-native-scaling']`，解决 2K/2.5K 笔记本分数缩放下 XWayland 应用（Steam / VS Code / 微信）字体模糊问题。

## 3. Adapter B：Fedora KDE Plasma Live（`fedora-anaconda-live-v1`）

### 3.1 Fedora Live 多 Initrd 引导、`gfl-live-boot.service` 与单盘守护

- `gfl-usb` 在写入前执行 `preflight_iso` 扫描全部候选 `grub_cfg_paths`，自动穿透 Kiwi 的 `EFI/BOOT/grub.cfg` 桩文件提取真实内核与 initrd（保留 `set prefix=($root)/boot/grub2`），并在生成 `submenu` 时剥离上游 `if` 块内嵌的 `function` 声明以兼容 GRUB 2.12 语法。
- `gfl-adapter` 纯 Rust 生成 gzip 封装的 SVR4 `newc` (`070701`) cpio 叠加层 `gfl/live-overlay-safe.img`（及可选 `gfl/live-overlay-wipe.img`），通过 GRUB 原生多 Initrd（`initrd <iso_initrd> /gfl/live-overlay-*.img`）加载；由上游 Dracut `90dmsquash-live` 的 `20-apply-live-updates.sh` 合并 `/updates/*` 至 `$NEWROOT`，注入：
  - `updates/usr/local/bin/gfl-agent`（`0755`）
  - `updates/usr/share/anaconda/interactive-defaults.ks`（`0600`）
  - `updates/etc/systemd/system/gfl-live-boot.service`（`Before=display-manager.service`，含 `ExecStartPre=-/usr/sbin/restorecon`）及 `multi-user.target.wants` 软链
  - `updates/etc/systemd/system-preset/00-gfl-live-boot.preset`（`enable gfl-live-boot.service`，确保空 `machine-id` 下 `preset-all` 保留启用态）
- `Try Live` 菜单项不附加额外 initrd；未修改官方 ISO 的虚拟机种子盘模式（`vm_seed`）继续使用标准 `updates.img` 经 1 行 `livesys-session-late-extra` 转发至 `gfl-agent live-boot`；Ventoy 注入归档使用 `var/lib/dracut/hooks/pre-pivot/99-gfl-ventoy-live.sh` 并同步写入 `00-gfl-live-boot.preset`。
- Kickstart 保持薄声明式：%pre 调用 1 行 `gfl-agent ks-pre --mode live [--wipe]` 生成 `/tmp/gfl-upstream-defaults.ks` 与 `/tmp/gfl-storage.ks`，%post `--nochroot` 调用 1 行 `gfl-agent cache-mount --copy-agent` / `cache-umount`。
- **Chroot 感知的 NVIDIA + Secure Boot 三态决策与诚实桌面提醒（`gfl-agent::apply::hardware`）**：
  - `detect_secure_boot` 直接读取内核 `/sys/firmware/efi/efivars/SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c` 第 5 字节，精确返回 `Disabled`、`Enabled` 或 `Unknown`。
  - 在 Anaconda `%post` chroot 内 `efivars` 未挂载时返回 `Unknown`，延后至首次启动真实内核下的 `gfl-firstboot.service` 复检：
    - `Disabled` 时通过 RPM Fusion 安装 `akmod-nvidia xorg-x11-drv-nvidia-cuda` 并主动触发 `akmods --force` 立即为当前运行内核构建模块；
    - `Enabled` 时跳过未签名内核模块安装，写入 `/var/lib/goforlinux/nvidia-mok-pending` 状态标记并生成桌面向导 `Setup NVIDIA Driver (Secure Boot Guide)`（Ubuntu/Fedora 按 `meta.family` 分发）；首次登录图形桌面时由 `desktop-check` 提示用户通过 MOK 签名向导启用 NVIDIA 独显。
- `setup_gaming` 在安装 `steam-devices` 手柄规则包前强制先确保 `setup_rpmfusion` 就绪；代理凭据隔离（`/etc/dnf/libdnf5.conf.d/95-goforlinux-proxy.conf` `0600`；`ProxyPolicy::DirectOnly` 下自动前置 `--setopt=proxy= --setopt=*.proxy=`、清理陈旧代理配置并剥离环境变量以覆盖本地配置）、SDDM + `plasmalogin` 双兼容自动登录、Wayland 原生 `fcitx5` 与 KWin VRR（可变刷新率）配置均幂等落盘。

## 4. 非阻塞首次开机收尾、游戏沙箱连通与预装辅助工具

1. **后台异步运行与休眠防中断**：
   - `gfl-firstboot.service` 仅声明 `After=NetworkManager.service network-online.target ...`，**严禁声明 `Before=display-manager.service`**，确保用户首次开机秒进图形登录界面与桌面，后台异步完成 Flatpak 下载与收尾。
   - `gfl-agent apply --stage firstboot` 自动通过 `systemd-inhibit --what=sleep:handle-lid-switch:idle` 保护安装过程不被笔记本合盖休眠打断；硬超时 `TimeoutStartSec=900` + `ExecStopPost` 收尾确保永不死循环，超时未完成项自动生成 `Finish GoForLinux Setup` 一键补装快捷方式。
2. **本地化桌面目录自动同步**：
   - 安装期与 root 首次开机时尚未运行 `xdg-user-dirs-update`，中文等语言用户首次登录图形会话后才会生成 `~/桌面`。`/etc/xdg/autostart/goforlinux-desktop-check.desktop` 在用户登录后运行 `gfl-agent apply --stage desktop-check`，自动解析 `xdg-user-dir DESKTOP` 并将 `~/Desktop/goforlinux-*.desktop` 待办向导无缝迁移至真实本地化桌面目录（如 `~/桌面`），在 KDE / GNOME 下自动标记可执行与 `metadata::trusted`。
3. **游戏栈多分支自适应与 `gamemode` 后置加组**：
   - **动态 Flatpak MangoHud 分支匹配**：`flatpak_online_stage` 安装完游戏应用后，动态查询已安装的 `org.freedesktop.Platform` 运行时分支（如 `24.08`、`25.08` 等，默认兜底 `24.08`），按实际分支逐一安装 `org.freedesktop.Platform.VulkanLayer.MangoHud//<branch>`，并为 Flatpak Steam / Heroic / Lutris 注入 `--filesystem=xdg-config/MangoHud:ro`，为 ProtonUp-Qt（`net.davidotek.pupgui2`）打通 Steam（原生 + Flatpak）、Heroic 与 Lutris 的 `compatibilitytools.d` 沙箱目录权限。
   - **`gamemode` 组时序保障**：在 `native_stage` 安装完 `gamemode` 软件包后再次无锁执行 `sync_gamemode_group`，确保安装前尚不存在 `gamemode` 系统组时也能把目标用户可靠加入 `gamemode` 组。
4. **预装系统自检与双系统游戏库助手**：
   - **`/usr/share/goforlinux/setup-receipt.html`（离线装机成绩单与同款 `#r=` 二维码）**：构建期离线生成内嵌 ISO/IEC 18004 SVG 二维码的装机配置摘要页与应用菜单快捷方式（`goforlinux-receipt.desktop`），扫码即可在在线配方工坊打开同款软件与驱动配置。
   - **`/usr/local/bin/gfl-doctor`**：支持终端可读输出与 `--json` 自动化验收输出（涵盖 `firstboot_done`、`nvidia_mok_pending`、`gamemode_group_member`、`dev_toolchain`、`container_runtime`、`container_ready`、`ssh_server_enabled`、`receipt_present` 与 `recipe_share_url`）。
   - **`/usr/local/bin/gfl-ntfs-steam-helper`**（含应用程序菜单快捷方式 `goforlinux-ntfs-steam.desktop`）：拒绝 `sudo` / `root` 直接执行以防污染 `/root`，支持 `--interactive` 自动扫描已挂载 NTFS 分区上的 `SteamLibrary`，将 `steamapps/compatdata` 与 `steamapps/shadercache` 双目录安全软链接至 `~/.local/share/Steam/ntfs-*`，并支持 `--print-fstab` / `--setup-fstab` 幂等生成带 `nofail,windows_names` 防卡开机保护的 `/etc/fstab` (`ntfs3`) 持久化自动挂载规则。

## `fedora-atomic-v1` — Bazzite (Fedora Atomic / `bootc` / OSTree)

- **Variants**: `bazzite-kde` (`bazzite-stable-amd64.iso`) and `bazzite-nvidia` (`bazzite-nvidia-open-stable-amd64.iso`).
- **Boot & Kickstart Architecture**: Preserves `inst.stage2=hd:LABEL=GOFORLINUX` on netinst/OCI ISOs (and `root=live:CDLABEL=GOFORLINUX rd.live.image` on Titanoboa Live ISOs), retains upstream `%pre` (BitLocker check), `%pre-install` (`bazzite_xboot`), `%onerror`, `ostreecontainer`, and `%include /usr/share/anaconda/post-scripts/*.ks`, and auto-discovers `/run/install/repo/*/oci-layout` when needed.
- **Immutable Filesystem Contract**: Zero `dnf` or `rpm-ostree install` package layering. Pre-baked Steam/Proton/drivers are used directly; Chrome, VS Code, and WeChat map automatically to verified Flathub IDs (`com.google.Chrome`, `com.visualstudio.code`, `com.tencent.WeChat`) and sideload offline from `LABEL=GFLCACHE` during `%post` / firstboot (while `flatpak_online_stage` partitions installed vs pending Flatpaks first so already-installed apps are never overwritten as `FAILED`). `setup-receipt.html` and desktop launchers are written under `/usr/local/share/...` (`/var/usrlocal/share/...`). For Flatpak Fcitx5 (`org.fcitx.Fcitx5` + language addon), `apply_atomic_ime_offline` configures `/etc/xdg/kwinrc`, `fcitx5/profile`, and writes the Bazzite announcement seen marker (`~/.local/share/bazzite/announcements_seen/<sha256>`) before `display-manager.service` in To-Go mode. `/etc/environment.d/95-goforlinux-proxy.conf` (`0644`) is written ONLY under `ProxyPolicy::Explicit` when both HTTP and HTTPS URLs are routable and credential-free.

## 5. `Linux To Go` 随身固态工作站种子与首启引擎（`gfl_adapter::togo` + `gfl-togo-early.service`）

- **`GFLSEED` 交付载荷（`generate_togo_seed_files`）**：
  - 生成一次性 `32 MiB` FAT32 分区（卷标 `GFLSEED`）所需的 `plan-meta.json`（标记 `is_togo: true` 并注入宿主锁定的 64 位直装包 SHA-256）、`plan-secrets.json`（含一次性 `password_sha512`，导入后立即剥离）、静态 musl `gfl-agent`、预置 Wi-Fi `.nmconnection`（`0600`）与离线装机成绩单 `setup-receipt.html`。
- **首启 `< 3 秒` 早启动流水线（`gfl-togo-early.service` -> `gfl-agent togo-init --action grow-and-seed`）**：
  1. 在 `display-manager.service` 启动前在线将 `GFLROOT` 扩容至整块移动固态盘物理上限（Btrfs 执行 `btrfs filesystem resize max /`，ext4 执行 `resize2fs`），并确保重新生成唯一 `/etc/machine-id` 与 OpenSSH 主机密钥。
  2. 创建/配置目标管理员账户、`$6$` SHA-512 密码哈希、免密 `authorized_keys`（强制关闭密码 SSH 登录防爆破）、主机名、Locale、时区、键盘布局、预置 Wi-Fi、桌面显示管理器自动登录，以及 Fedora Atomic / Bazzite 离线输入法配置（`kwinrc`、`fcitx5/profile` 与 Bazzite `announcements_seen/<sha>` 已读标记），同时对 `plan-secrets.json` 执行 `strip_host_only_proxies()` 纵深剥离。
  3. 写入闪存延寿与宿主隔离策略：`btrfs compress=zstd:1,noatime,ssd`、纯内存 `zram`（零磁盘 Swap）、`journald` `SystemMaxUse=64M`、`ENV{UDISKS_AUTO}="0"`（禁止自动挂载宿主电脑内置非 USB 硬盘）与 `AllowHibernation=no`。
  4. 账号、Locale、时区、键盘、预置 Wi-Fi 与宿主隔离规则落盘后，立即注册后台 `gfl-firstboot.service`，对 `GFLSEED` 分区内的敏感文件与分区超级块执行覆写销毁（`wipefs` + 零填充擦除）并写入 `/var/lib/goforlinux/togo-seeded.done` 幂等哨兵，确保 `< 3 秒` 放行图形登录界面且后续跨电脑启动零额外开销。
  5. 进入图形桌面的同时，后台 `gfl-firstboot.service`（`TimeoutStartSec=900`）自动以 `ro,nosuid,nodev,noexec` 只读安全挂载尾部 `LABEL=GFLCACHE` 分区，在本地 USB 3.2 总线下异步完成 Flatpak OSTree 静态增量与验签 `.deb`/`.rpm` 直装包离线侧载，并完成输入法与可选服务收尾。
