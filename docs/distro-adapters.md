# GoForLinux — 双发行版 Adapter 与注入规范（Global-First · 实现同步版）

> 本文档与 `crates/gfl-adapter` 及 `crates/gfl-usb` 实际代码保持严格一致，定义 **Ubuntu 26.04 LTS Desktop** 与 **Fedora KDE Plasma Desktop 45 Live** 的无人值守配置、安装器凭据零落盘隔离、单内盘防误抹保护、UEFI GRUB 菜单渲染、多镜像源防劫持故障切换及首次进桌面前（First-Boot）预装流水线。

---

## 1. 通用架构约束（所有 Adapter 强制遵守）

1. **统一 FAT32 卷标**：`GOFORLINUX`（10 字符全大写 ASCII，FAT32 / GRUB `search --label` / Linux `CDLABEL=` 全兼容；双分区大镜像模式下引导分区卷标 `GFLBOOT`）。
2. **目录隔离与 Secure Boot 直通**：
   - 官方微软签名 `EFI/BOOT/BOOTX64.EFI`（`shimx64.efi`）与 `grubx64.efi` **原字节保留**。
   - 所有 GoForLinux 生成文件统一收纳于 `/gfl/` 下；唯一重写的官方文件为纯文本 `grub.cfg`（原始菜单完整保留在 `Advanced options (original boot menu)` 子菜单内）。
3. **静态脚本 + 单一转义环境文件（零命令注入面）**：
   - 所有逻辑位于静态脚本 `assets/{lib.sh,provision.sh,distro-ubuntu.sh,distro-fedora.sh}`，构建与测试期强制通过 `bash -n` 与 `shellcheck`（零警告）。
   - 用户输入仅写入单引号严格转义的 `/usr/local/lib/goforlinux/gfl.env`（权限 `0600`）；Wi-Fi 预共享密钥仅写入 `/etc/NetworkManager/system-connections/goforlinux-wifi.nmconnection`（权限 `0600`，兼容 Netplan UTF-8 `ssid=`、纯数字 SSID 字节数组兜底与 WPA2-PSK / WPA3-SAE `key-mgmt=sae`）。
4. **全自动清盘模式的单内盘安全门禁（Single-Internal-Disk Wipe Guard）**：
   - 在 `safety_mode == full_wipe_unattended` 下，**严禁**盲目使用 `size: largest` 或无限制 `clearpart --all`（防止在“512 GB NVMe 系统盘 + 2 TB 机械备份盘”台式机上误抹数据盘）。
   - Ubuntu（`early-commands`）与 Fedora（`%pre`）均扫描 `/sys/block/*`，剔除虚拟块设备（`loop*`/`ram*`/`zram*`/`sr*`/`dm-*`/`md*`/`mmcblk*boot*`/`mmcblk*rpmb*`）、承载安装介质的设备（`/cdrom`、`/run/initramfs/live` 及卷标 `GOFORLINUX`/`GFLBOOT`/`CIDATA`/`OEMDRV`）、USB 总线传输设备（sysfs `/usb` 或 `ID_BUS=usb`）、只读/可移动设备（`ro=1`/`removable=1`）及 `< 8 GiB` 小容量盘：
     - **仅当合格内部磁盘数量严格为 `1` 时**，才锁定该唯一磁盘自动分区；
     - **若检测到 `0` 块或 `> 1` 块内部磁盘**，自动降级回图形化安装器的磁盘选择界面（Ubuntu `interactive-sections: [storage]` / Fedora `Installation Destination`），并将原因写入日志。
5. **全英文 GRUB 菜单标题**（规避主板 UEFI 固件缺中文字库导致方块乱码）：
   - 默认项（5 秒倒计时）：`GoForLinux: Safe Preconfigured Install of <Distro> (Confirm Disk Only)`
   - 体验项：`Try <Distro> Live Desktop (No Changes to This PC)`
   - 可选高危项（仅 `safety_mode == full_wipe_unattended` 时生成）：`GoForLinux: Full Unattended Install of <Distro> (ERASES ENTIRE DISK)`

---

## 2. Adapter A：Ubuntu LTS Desktop（`ubuntu-subiquity-v1`）

### 2.1 U 盘与 CIDATA 种子注入布局（`gfl/payload/` 凭据隔离）
Subiquity 会将 `user-data` 原文及每一条 `late-commands` 完整写入目标系统的 `/var/log/installer/autoinstall-user-data` 与 `subiquity-server-debug.log`。为彻底杜绝 Wi-Fi 明文密码与带认证代理凭据落入安装器日志：
- 所有 `InstalledFile` 独立暂存于安装介质 `gfl/payload/{idx:02}-{basename}`（以及 `export-vm` 的 `CIDATA` 种子镜像 `gfl-payload/{idx:02}-{basename}`），且带 `user:pass@` 的代理地址绝不写入 `autoinstall.proxy`：
```text
/                                 (FAT32, LABEL=GOFORLINUX)
├── boot/grub/grub.cfg            # 基于原盘 grub.cfg 动态解析内核路径后生成的英文菜单
├── EFI/BOOT/BOOTX64.EFI          # 官方微软签名 shim（原封不动）
├── casper/...                    # 官方 ISO 解包文件
└── gfl/
    ├── README.txt                # 启动热键说明与 Wi-Fi 隐私提醒
    ├── intent.redacted.json      # 脱敏后的配置快照（供排障）
    ├── payload/                  # 独立暂存载荷（避免 user-data 内联 base64 泄露凭据）
    │   ├── 00-gfl.env
    │   ├── 01-lib.sh
    │   ├── 02-provision.sh
    │   ├── 03-distro-ubuntu.sh
    │   ├── 04-gfl-firstboot.service
    │   ├── 05-flathub.flatpakrepo
    │   └── 06-goforlinux-wifi.nmconnection
    ├── seed/                     # 安全半自动模式 NoCloud 种子（零明文/base64 凭据）
    │   ├── meta-data
    │   └── user-data
    └── seed-wipe/                # （可选）全自动单盘守护模式 NoCloud 种子
        ├── meta-data
        └── user-data
```
- `late-commands` 自动从 `/cdrom/gfl/payload`（或只读临时挂载 `CIDATA` / `GOFORLINUX` / `GFLBOOT` 至 `/run/gfl-cidata`）通过 `install -D -m {mode}` 复制文件至 `/target/...`。
- 仅针对 **Ventoy** 单文件自动安装模板（`gfl/ventoy/<distro-id>-*.yaml`，启动后 `/cdrom` 挂载原版 ISO 而非 Ventoy 分区），采用 `DeliveryMode::EmbeddedForVentoy`（外包 `sh -c 'set +x; ...'` 抑制调试回显）保持单 YAML 文件自包含。

### 2.2 GRUB 参数顺序与引号保护
Ubuntu `casper` 要求 `autoinstall` 与 `ds=nocloud;...` 位于 `---` 分隔符**之前**，且先执行 `search --set=root --label GOFORLINUX` 再加载图形模块，含分号参数必须加双引号防止被 GRUB 当作命令分隔符：
```grub
search --no-floppy --set=root --label GOFORLINUX
insmod all_video
set default=0
set timeout=5
set timeout_style=menu

menuentry "GoForLinux: Safe Preconfigured Install of Ubuntu 26.04 LTS (Confirm Disk Only)" --id gfl-safe-install-0 {
    set gfxpayload=keep
    linux /casper/vmlinuz autoinstall "ds=nocloud;s=/cdrom/gfl/seed/" --- quiet splash
    initrd /casper/initrd
}
```

### 2.3 Subiquity 防卡死与安全要点
- 强制关闭安装器自更新与在线驱动探测：`refresh-installer.update: false`、`apt.geoip: false`、`drivers.install: false`、`oem.install: false`、`codecs.install: false`、`source.search_drivers: false`。
- 全自动清盘模式在 `early-commands` 中运行 Python 3 + sysfs 单内盘守护脚本：仅 1 块合格内盘时重写 `/autoinstall.yaml` 精确绑定 `match: { path: /dev/<DISK> }`；多盘或无合格盘时移除 `storage` 并切换为 `interactive-sections: [storage]`，日志落盘于 `/var/log/goforlinux-storage-guard.log`。
- `apt.fallback: offline-install` + 安装期临时 `disable_suites: [security]`；进入 `provision.sh install` 后，无论联网或离线均写入含 `${suite}-security` 的完整 DEB822 `/etc/apt/sources.list.d/ubuntu.sources`（代理配置 `/etc/apt/apt.conf.d/95goforlinux-proxy` 严格设为 `0600`，并自动将 `socks5://` 归一为 `socks5h://` 供 APT 解析）。
- Wayland 原生输入法：Ubuntu GNOME 使用原生 `ibus`（`ibus-libpinyin` / `ibus-mozc` / `ibus-hangul`）并写入 `/etc/dconf/db/local.d/10-goforlinux-input`。

---

## 3. Adapter B：Fedora KDE Plasma Live（`fedora-anaconda-live-v1`）

### 3.1 Fedora 42–45 Live 安装器机制、`%pre` 上游配置保留与单盘守护
上游 Anaconda 在 Live 镜像环境中有三项关键机制：
1. `/usr/bin/liveinst` 会主动拦截内核命令行中的 `inst.ks=` 并弹窗报错拒绝启动；
2. `pyanaconda/startup_utils.py` 在 `--liveinst` 模式下忽略 `options.ksfile`，固定只读取 `/usr/share/anaconda/interactive-defaults.ks`（同时 `dracut` `dmsquash-live` 将未修改的只读 squashfs 根挂载于 `/run/rootfsbase`）；
3. Fedora 42–45 Live ISO 由 Kiwi 构建，`EFI/BOOT/grub.cfg` 仅是设置 `set prefix=($root)/boot/grub2` 并跳转至 `boot/grub2/grub.cfg` 的 `configfile` 桩文件，真实内核位于 `/boot/x86_64/loader/linux`。

**GoForLinux 解决方案**：
- `gfl-usb` 在写入前执行 `preflight_iso` 扫描全部候选 `grub_cfg_paths`，自动穿透 Kiwi 的 `EFI/BOOT/grub.cfg` 桩文件提取真实内核与 initrd（保留 `set prefix=($root)/boot/grub2`），并校验目标盘容量。
- `gfl-adapter` 纯 Rust 生成标准 RFC 1952 gzip 封装的 SVR4 `newc` (`070701`) cpio 归档 `gfl/updates-safe.img`（及可选 `gfl/updates-wipe.img`），内含 `usr/share/anaconda/interactive-defaults.ks`。
- Kickstart 内置 `%pre --log=/tmp/goforlinux-ks-pre.log` 并在正文头部引入 `%include /tmp/gfl-upstream-defaults.ks` 与 `%include /tmp/gfl-storage.ks`：
  1. **上游默认项无损保留**：若存在 `/run/rootfsbase/usr/share/anaconda/interactive-defaults.ks`，自动提取其中未被 GoForLinux 接管的底层指令（如 `liveimg` / `selinux` 等，过滤 `graphical`/`lang`/`keyboard`/`timezone`/`user`/`clearpart`/`autopart` 等受控指令并在任何 `%` 段头前停止）；
  2. **存储安全分流**：安全模式下 `/tmp/gfl-storage.ks` 为空注释（Anaconda 仅停在磁盘确认界面）；全自动模式下扫描 `/sys/block/*`，仅当存在唯一合格内部磁盘 `$DISK` 时写入 `zerombr` + `ignoredisk --only-use=$DISK` + `clearpart --drives=$DISK --all --initlabel --disklabel=gpt` + `autopart --type=btrfs`，检测到 `0` 或 `> 1` 块内部磁盘时自动留空退回图形化磁盘选择页。
- **Chroot 感知的 NVIDIA + Secure Boot 三态决策（`gfl_secure_boot_state`）**：
  - 优先直接读取内核 `/sys/firmware/efi/efivars/SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c` 第 5 字节（兜底 `mokutil --sb-state` 及非 chroot Legacy BIOS 判定），精确返回 `disabled`、`enabled` 或 `unknown`。
  - 在 Anaconda `%post` chroot 内 `efivars` 未挂载时返回 `unknown`，`gfl_gpu_drivers` 记录日志并返回 `1`（不锁死 `step-gpu.done`），自动交由首次启动真实内核下的 `gfl-firstboot.service` 复检：`disabled` 时通过 RPM Fusion 安装 `akmod-nvidia xorg-x11-drv-nvidia-cuda`；`enabled` 时生成 `/usr/share/goforlinux/NVIDIA-SECURE-BOOT.txt` 与应用菜单/桌面向导 `Setup NVIDIA Driver (Secure Boot Guide)`（避免未签名模块被 UEFI 拦截导致黑屏）。
- 代理凭据隔离（`/etc/dnf/libdnf5.conf.d/95-goforlinux-proxy.conf` `0600`）、SDDM + `plasmalogin` 双兼容自动登录、Wayland 原生 `fcitx5` 输入法配置均幂等落盘。

---

## 4. 共享首次开机收尾服务与网络抗干扰加固（`gfl-firstboot.service`）

1. **按需注册与休眠防中断**：
   - 若安装期 `native` 阶段（含显卡驱动复检）已全部完成且无 Flatpak 应用待装，则不注册 `gfl-firstboot.service`。
   - `After=NetworkManager.service network-online.target NetworkManager-wait-online.service systemd-resolved.service ...` 且 `Wants=NetworkManager.service network-online.target NetworkManager-wait-online.service`。
   - `provision.sh firstboot` 自动通过 `systemd-inhibit --what=sleep:handle-lid-switch:shutdown:idle` 自我重入保护（若极简环境无 `systemd-inhibit`/logind 则平滑降级），防止笔记本用户在首次开机装软件期间合盖休眠打断 `dpkg`/`rpm`/`flatpak`。
2. **Wi-Fi 监管域提示与酒店/校园网 Captive Portal 防护**：
   - 首次开机等待网络前调用 `gfl_apply_wifi_regdom`，从 `GFL_REGION`（`CN`/`JP`/`KR`）或 `GFL_LOCALE`（如 `en_US.UTF-8` -> `US`、`de_DE.UTF-8` -> `DE`）提取 ISO-3166-1 国家码并执行 `iw reg set`，保障 5 GHz / 12–13 信道 / 6 GHz 路由器顺利关联。
   - `gfl_probe` 拉取前 256 字节并拦截以 `<!DOCTYPE html` 或 `<html` 开头的 `200 OK` 强制门户登录页；`gfl_download` 除 SHA-256 校验外，强制核验 `.deb`（`!<arch>\n`）与 `.rpm`（`ed ab ee db`）文件魔数，拒绝将门户 HTML 页面喂给 `apt-get` 或 `dnf`。
3. **永不死循环卡开机（`ExecStopPost=finalize-firstboot` 兜底）**：
   - 软时间预算 `GFL_FIRSTBOOT_BUDGET=900s`，systemd 硬超时 `TimeoutStartSec=1200`。
   - 无论正常结束还是被超时终止，未完成项均会登记并在桌面生成 `Finish GoForLinux Setup` 一键补装快捷方式，随后写入 `firstboot.done` 并卸载服务。
