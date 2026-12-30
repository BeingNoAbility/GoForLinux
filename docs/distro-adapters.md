# GoForLinux — 发行版 Adapter 与目标端编排规范（v2 Clean Core）

> 本文档记录 **v2 Clean Core** 在 `crates/gfl-adapter`、`crates/gfl-agent` 与 `crates/gfl-usb` 中的当前实现，覆盖旗舰 **Ubuntu 26.04 LTS (Clean Flatpak Edition)**（`ubuntu-subiquity-v1`）与 **Tier-2 `RawIsoPassThrough`**。
> 工程原则见 [AGENTS.md](../AGENTS.md)，权衡记录见 [design-tradeoffs.md](./design-tradeoffs.md)，实测上游契约见 [UPSTREAM_CONTRACTS.md](./UPSTREAM_CONTRACTS.md)。

## 1. GPT 三分区原样 ISO 与 Secure Boot 直通契约

GoForLinux v2 彻底放弃解包或重打包官方 ISO，统一采用经 Hyper-V Gen 2 + OVMF Microsoft UEFI Secure Boot 实测通过的 **GPT 3-Partition 布局**：

```text
GPT Disk (512B logical sector verified, fake-capacity probed)
├── P1  96 MiB   EF00 (EFI System)          FAT32, LABEL=CIDATA   (Windows Explorer 不可见)
│   ├── EFI/BOOT/BOOTX64.EFI                配对 Ubuntu 26.04 APT shimx64.efi.dualsigned (微软签名)
│   ├── EFI/BOOT/mmx64.efi                  配对 MokManager
│   ├── EFI/BOOT/grubx64.efi                配对 Canonical 签名磁盘版 grubx64.efi.signed
│   ├── EFI/ubuntu/grub.cfg                 动态 search --file /.disk/info 定位 P2 内核与 initrd
│   ├── user-data & meta-data               Subiquity NoCloud 声明式种子（零明文凭据）
│   └── gfl/
│       ├── flash-manifest.json             P1/P2/P3 全盘写后回读 SHA-256 核验清单
│       ├── intent.redacted.json            脱敏配置快照
│       └── payload/
│           ├── manifest.json               目标路径与精确 Unix 权限声明
│           ├── 00-plan-meta.json           0644 非敏感装机元数据
│           ├── 01-secrets.age              0600 GFLSEC01 AEAD 加密凭据（省略明文 secrets/wifi）
│           ├── 02-gfl-agent                0755 静态 musl 目标机代理
│           ├── 03-gfl-firstboot.service    Stage 1 首启离线服务单元（TimeoutStartSec=90）
│           ├── 04-gfl-online-finish.service Stage 2 登录后联网收尾单元（After=network-online.target）
│           ├── 05-goforlinux-unlock        PAM 首次登录自毁解锁配置
│           └── ...                         setup-receipt.html、desktop-check 自启项等
├── P2  ISO 大小  LINUX_FILESYSTEM_DATA      100% 逐字节未修改官方 ubuntu-26.04.1-desktop-amd64.iso
└── P3  剩余容量  BASIC_DATA (>= 64 MiB)     纯 Rust exFAT (NoFatChain=1), LABEL=GFL_VAULT
    ├── gfl-cache-manifest.json             离线仓清单
    ├── apt-local.sqfs                      无压缩数据块 GZIP SquashFS 4.0（Tier-0 + 验签厂商 .deb）
    └── flatpak-repo.sqfs                   无压缩数据块 GZIP SquashFS 4.0（验签 Flathub OSTree 静态增量）
```

- **动态定位原样 ISO**：`EFI/ubuntu/grub.cfg` 优先通过内建 `regexp` 提取引导设备 `$gfl_disk` 并检查同盘 `($gfl_disk,gpt2)/.disk/info`（防止多支 Ubuntu 启动盘同时插入时加载错盘），回退 `search --no-floppy --set=isoroot --file /.disk/info`，直接加载 `($isoroot)/casper/vmlinuz` 与 `($isoroot)/casper/initrd`，同时保留英文默认安全项（仅选盘确认）与 `Try Live Desktop` 体验项。
- **全自动清盘单盘安全门禁**：`user-data` 默认保持 `interactive-sections: [storage]`；仅当用户主动选择高危清盘启动项（内核参数含 `gfl.mode=wipe`）时，`early-commands` 才调用 `gfl-agent storage-guard` 扫描 `/sys/block/*`（排除虚拟设备、安装介质、USB、只读/可移动盘、非 `MMC` 的外置 SD 卡及 LVM/RAID 成员盘），且支持 `--expected-serial` 硬件序列号锚定——只要合格内盘不严格等于 1 块或序列号不匹配，自动退回图形化手动选盘。

## 2. 零明文 `secrets.age` 与首次 GDM 登录自毁式 PAM 解锁

- **写盘期**：当目标端存在 Wi-Fi 或目标代理凭据时，`generate_payload_with_options` **fail-closed 强制要求登录口令**，将 `TargetPlanSecrets` 加密为 `GFLSEC01`（Argon2id 64 MiB + ChaCha20-Poly1305）写入 `/var/lib/gfl/staging/secrets.age`（`0600`），**绝不在 `CIDATA` 写入任何明文 `plan-secrets.json` 或 `goforlinux-wifi.nmconnection`**。
- **安装期 (`late-commands`)**：
  1. 将 `gfl-agent` 拷贝至 `0700 /run/gfl-agent-bin/gfl-agent`（避免不可信 `/tmp` 执行），调用 `gfl-agent stage-payload` 在 `umask 077` 安全上下文下按 `manifest.json` 精确权限落盘（目录 `0755`、`plan-meta.json` `0644`、`secrets.age` `0600`、`gfl-agent` `0755`）；
  2. `gfl-agent stage-vault` 定位 `LABEL=GFL_VAULT` 并逐个核验 `.sqfs` 的 SHA-256 与 `plan-meta.json` 中 `vault_sha256` 严格一致后（不匹配即 fail-closed 删除并报错）才安全拷贝至 `/target/var/lib/gfl/staging`；
  3. 仅当部署了 `secrets.age` 时执行 `env DEBIAN_FRONTEND=noninteractive pam-auth-update --package --enable goforlinux-unlock`（不带 `--force`，保护已有本地 PAM 配置）挂载一次性 `pam_exec` 钩子。
- **首次登录解锁 (`gfl-agent pam-unlock`)**：
  - 仅响应 `PAM_SERVICE == "gdm-password"` 且 `PAM_USER == meta.username` 的合法桌面登录（忽略 `sudo`/`su`/`sshd`/`login`）；
  - 在 `read()` 之前即锁定固定内存缓冲（`mlock` + `Zeroizing`）并持有至 `unseal_secrets` 完成，读取 PAM 暴露的认证口令并解密 `/var/lib/gfl/staging/secrets.age`；
  - 成功后以 `0600` 落盘 `/etc/NetworkManager/system-connections/goforlinux-wifi.nmconnection`，使用 `apt_auth.conf(5)` 分离落盘 APT 代理（无凭据 `0644 /etc/apt/apt.conf.d/95goforlinux-proxy` + 凭据 `0600 _apt:root /etc/apt/auth.conf.d/95goforlinux-proxy.conf`），按是否含凭据分层落盘代理环境（含凭据写入用户私有 `0600 ~/.config/environment.d/95-goforlinux-proxy.conf`，自动将 `socks5://` 升级为 `socks5h://`；无凭据写入 `0644 /etc/environment.d/95-goforlinux-proxy.conf`）及 Docker 代理配置，随后**立即覆写粉碎 `secrets.age`**、先以 3s 有界超时运行 `pam-auth-update --package --remove goforlinux-unlock` 且确认退出码为 0 后再删除 `/usr/share/pam-configs/goforlinux-unlock`；
  - 无论解密成功或失败均**恒返回退出码 `0`**，永不锁死用户登录；支持终端 `sudo gfl-agent unlock-secrets`（关闭回显 `TermiosEchoGuard`）手动重试，自动登录场景下桌面首次会话自动提醒解锁。

## 3. 严格两阶段首次启动架构（Stage 1 100% 离线 + Stage 2 登录后联网）

- **Stage 1（`gfl-firstboot.service`：`Before=display-manager.service systemd-timesyncd.service`，`TimeoutStartSec=90`）**：
  - **严格零外网阻塞**：仅消费本地已验签的 `GFL_VAULT` `.sqfs` 仓库（再次强验 `plan-meta.json` `vault_sha256` 后只读回环挂载；`zsh`/`fish` 与等宽编程字体仅在离线已安装就绪时落盘切换，绝不在 Stage 1 发起在线 `apt-get`），零外网完成 Tier-0 包（`flatpak`、`gnome-software`、`gnome-software-plugin-flatpak`、`ibus-libpinyin`/`ibus-rime`+`rime-data-luna-pinyin`/`mozc`/`hangul` 及可选 `zsh`/`fish`/`fonts-jetbrains-mono`/`fonts-cascadia-code`，写入 `90-gfl-no-snap-plugin` `-1` 强排、预置 Chrome/VS Code 跳过重复写源防止 APT 源冲突）、厂商 GPG 验签包（先在私有临时目录 `gpg --dearmor` 并校验证书主密钥非吊销/未过期且指纹精确匹配后再原子落盘）、硬件时钟对齐（双系统 `LOCAL` RTC 与类型化 `dualboot_default_os` GRUB 选型）、SSH 密钥加固（`10-goforlinux-keyonly.conf`）、用户私有 `~/.gitconfig`（绝不写 `/etc/skel`）、合并 `DisabledPlugins=uefi_capsule` 至 `0640 /etc/fwupd/fwupd.conf`、**全桌面通用 GNOME 50 个性化 dconf（`20-goforlinux-personalization`：浅/深色、护眼夜览、10 原生强调色 + Yaru 同步、6 组内置壁纸含彩色 `warty-final-ubuntu.png`/`ubuntu-wallpaper-d.png`、3 种原生 `ubuntu-dock` 布局与 stock `':minimize,maximize,close'` 按钮、人体工学手感与 Ptyxis 50.1 内置配色）**、**离线 IBus 输入源 dconf（`10-goforlinux-input`）+ 0 字节 `input-sources-converted` 标记（抑制 Ubuntu `gsd-keyboard` 首登重复追加 `libpinyin`）**、**Mutter 分数缩放 dconf（`25-goforlinux-mutter`）** 与 **6 重零 Snap 体验护栏**；若有在线项待补齐则自动启用 Stage 2 单元并立即放行 GDM 登录（永不卡黑屏）。
- **Stage 2（`gfl-online-finish.service`：`After=network-online.target display-manager.service` + 非特权桌面 `goforlinux-welcome.desktop`）**：
  - 在用户登录解锁 Wi-Fi/代理并连网后，后台补全残留联网项（含 `online_apt_packages` 如启用 `i386` 多架构安装 `steam-installer`、先装后切护栏保护的 `zsh`/`fish` 与等宽编程字体、非离线 Flatpak 应用、显卡驱动与开发工具链，并去除 Ubuntu 26.04 已废弃的 `docker-compose` 包名），自动加载持久化代理凭据；
  - 非特权用户态 `gfl-agent desktop-check` 在图形会话内自动迁移快捷方式至本地化 `xdg-user-dir DESKTOP` 并补标 `gio metadata::trusted`；当用户勾选了 `online_guided` 应用（QQ / WeChat / WPS Office 等无官方 GPG APT 源/官方 Flathub 包的应用）时，以单次哨兵（`$XDG_CACHE_HOME/goforlinux-guided-shortcut.created`）创建可信桌面图标 `goforlinux-guided-apps.desktop`（指向带严格静态 CSP 与首屏高亮下载卡片的 `/usr/share/goforlinux/setup-receipt.html`，用户删除后永久尊重）；在图形会话中通过单实例 `flock` 监听 Stage 2 完成并弹出诚实的完成通知（明确点名仍需点击桌面图标下载 `.deb` 的引导软件），无图形会话时立即零阻塞退出；终端 `gfl-doctor` 亦同步展示 `Guided Downloads` 列表。

## 4. Ubuntu 26.04 LTS Clean Flatpak 6 重零 Snap 体验护栏

1. **禁止 `gnome-software-plugin-snap`**：`resolvo` APT 求解器强排黑名单 + 目标端 `/etc/apt/preferences.d/90-gfl-no-snap-plugin`（`Pin-Priority: -1`）与 `--no-install-recommends gnome-software-plugin-snap-`，GNOME Software 仅展示 Flatpak 与原生 DEB 应用。
2. **默认浏览器与文件关联**：Flatpak `org.mozilla.firefox`（或用户自选浏览器）写入 `/etc/xdg/mimeapps.list` 接管 `http`/`https`/`text/html`。
3. **Dock 固定图标重写**：通过 dconf profile + `ubuntu-dock` favorites 固定 Flatpak 应用与 `org.gnome.Software.desktop`，移除 Snap Firefox 与 Snap Store 入口。
4. **隐藏 Snap 桌面入口**：在 `/usr/local/share/applications/` 生成 `NoDisplay=true` 遮罩文件屏蔽 `/var/lib/snapd/desktop/applications/` 下的 `firefox_firefox.desktop` 与 `snap-store_snap-store.desktop`。
5. **纯 Wayland + XWayland 原生分数缩放**：Mutter 启用 `['scale-monitor-framebuffer', 'xwayland-native-scaling']`，消除高分屏 XWayland 应用模糊。
6. **保留底层 `snapd` 稳定性**：不暴力 `apt purge snapd`（规避 Canonical 元包依赖链断裂与升级冲突），只提供 100% Clean Flatpak 用户体验。

## 5. 便携式零黄金镜像 Linux To Go（`OutputMode::LinuxToGo` / GPT-4）

当用户选择 **Linux To Go（便携式随身 Ubuntu 移动硬盘）** 时，复用同一套签名目录、未篡改官方 ISO、加密 `secrets.age`、Wave 6 个性化与 `gfl-agent`，零独立镜像构建链路实现高可靠随身系统：

```text
GPT-4 Portable SSD (>= 64 GiB hard floor; ZERO post-flash GPT mutation)
├── P1  512 MiB  EF00 (EFI System)          FAT32, LABEL=CIDATA (永久 /boot/efi，Windows 隐藏)
│   ├── EFI/BOOT/* & EFI/ubuntu/grub.cfg    Stage-0 引导 P2 ISO（S5 原子切换为 P4 根引导）
│   ├── user-data                           纯 NoCloud runcmd（零 autoinstall:），复制 gfl-agent 至 0700 `mktemp -d /tmp/gfl-bin.XXXXXX`
│   └── gfl/{l2g-nonce.json,l2g-bootstrap.json,payload/*}（`l2g-bootstrap.json` 与 `*-secrets.age` 在 `S5` 落盘后立即粉碎）
├── P2  ISO 大小 LINUX_FILESYSTEM_DATA      100% 原样官方 Ubuntu 26.04.1 ISO（永久离线救援，Windows 隐藏）
├── P3  可调容量 BASIC_DATA (exFAT)          LABEL=GFL_VAULT（Windows 唯一可见盘符；Stage-1 消费后清理 .sqfs 留 README-SHARE.txt）
└── P4  剩余容量 LINUX_FILESYSTEM_DATA      LABEL=GFL_ROOT（>= 40 GiB，刷盘期仅清零首尾 4 MiB，Windows 隐藏）
```

- **Stage-0 离线自物化流水线（`gfl-agent materialize-togo`，`S0 → S5`）**：
  - **`S0`（Cmdline 守卫）**：仅 `gfl.l2g.stage=bootstrap` 无人值守执行（Stage-0 引导行注入 `systemd.mask=snapd.service systemd.mask=snapd.socket systemd.mask=snapd.seeded.service systemd.mask=casper-md5check.service` 消除 Live 会话 Snap 挂环与 I/O 争抢）；`gfl.l2g.stage=rescue`（GRUB 永久离线救援/恢复出厂入口）强制在 `/dev/tty1` 要求人工输入 `RESET` 确认且绝不触碰 `P3` 用户文件（并诚实说明已释放的离线应用将在联网后由 Stage-2 补装；若 Day-0 `l2g-bootstrap.json` 已于首启 `S5` 粉碎，则在 `/dev/tty1` 闭回显提示设置新密码并通过 `MlockedPassphraseBuf` + yescrypt 在内存哈希）；普通 Live 启动保持未屏蔽并直接退出 `0`。
  - **`S1`（拓扑与防伪核验）**：强制校验 `P1..P4` 属于同一父块设备、`PTUUID == gfl.l2g.disk_guid`、`l2g-nonce.json == plan-meta.json.togo_nonce` 及身份/时区/VFAT UUID 白名单，将载荷拷贝至内存后立即 `umount P1`（`S2–S4` 全程对真实 `P1` 零写入）。
  - **`S2–S3`（格式化 `P4` 与内核 OverlayFS 解包）**：仅格式化钉死的 `P4`（`mkfs.ext4 -F -q -E nodiscard -m 1 -L GFL_ROOT -U <root_uuid>` 并以 `noatime,noinit_itable` 挂载），从 `P2` 挂载 `minimal.squashfs` + 匹配语言层 `minimal.<lang>.squashfs`（严格排除 `.standard` 与 `.live`）以内核只读 `overlayfs`（`ro,xino=off`）+ `rsync -aHAX --numeric-ids` 保留全部 POSIX Capabilities，同时通过非阻塞 `/dev/tty1` 与每 15 秒 `statvfs` 进度心跳实时反馈拷贝进度。
  - **`S4`（64 MiB 内存回环 FAT32 离线 Chroot 终态化）**：在 `/run/gfl-efi-stage.img` 挂为 `/mnt/togo-root/boot/efi`，执行 `stage-payload`、`stage-vault`（不删 `P3`，且对共享 `P3` 上的无关用户 `.sqfs` 免疫、仅对官方仓文件 fail-closed）、清除 `cdrom.sources`、写入 `/etc/locale.conf`（保留 Ubuntu 26.04 `/etc/default/locale -> ../locale.conf` 软链）+ `0600` `/var/lib/AccountsService/users/<user>` + 动态解析 `/etc/os-release` `VERSION_ID` 写入 `gnome-initial-setup-done` 与 `gnome-initial-setup/upgrade-<VER>-done` 免二次欢迎向导、写入 6 层宿主机隔离与 ZRAM/Dracut/GRUB 配置、预填 4 项可移动 GRUB debconf、安装 `/usr/lib/grub/grub-multi-install` `dpkg-divert` 包装器（注入 `--no-nvram` + 原子锁步同步 `shimx64.efi`/`mmx64.efi`/`grubx64.efi` 至 `EFI/BOOT/` + 清除 `fbx64.efi`/`BOOTX64.CSV`）、从 ISO `/pool/main` 离线安装 6 个 EFI `.deb`、运行 `dracut --force --no-hostonly --regenerate-all`、`grub-multi-install`、`update-grub` 与 `e2fsck -fn <P4>`。
  - **`S5`（单次原子引导切换 + 事后粉碎）**：挂载真实 `P1`，原子同步 EFI 二进制，执行单次 `EFI/ubuntu/grub.cfg.tmp → EFI/ubuntu/grub.cfg` 原子重命名并 `sync` 落盘；**严格在 `grub.cfg` 持久落盘之后**，零覆盖粉碎并删除 `P1/gfl/l2g-bootstrap.json` 与 `P1/gfl/payload/*-secrets.age` / `*-goforlinux-unlock`，原子重写 `P1/gfl/payload/manifest.json`，最后卸载并强制重启。
- **6 层宿主机保护与随身漫游**：
  1. Stage-0 GRUB 钉死 `live-media=/dev/disk/by-partuuid/<P2> fsck.mode=skip` 阻止 `casper` 探测宿主机磁盘；
  2. `systemd.gpt_auto=0 rd.systemd.gpt_auto=0 rd.lvm=0 rd.md=0 rd.dm=0 nohibernate` + 禁用休眠目标；
  3. `/etc/lvm/lvm.conf`（`global_filter=["r|.*|"]`）、`/etc/mdadm/mdadm.conf`（`AUTO -all`）、`/etc/fwupd/fwupd.conf`（禁用 `uefi_capsule;uefi_dbx;uefi_db;uefi_kek;uefi_pk;uefi_recovery;bios`）、`/etc/udev/rules.d/59-gfl-no-foreign-btrfs.rules`（`< 64-btrfs.rules`，`ENV{SYSTEMD_READY}="0"`）、`omit_dracutmodules+=" resume lvm mdraid btrfs "` 与 `/etc/cloud/cloud-init.disabled`；
  4. `gfl-l2g-isolate-host.service`（`Before=udisks2.service gdm.service gfl-firstboot.service`）运行 `gfl-agent isolate-host` 动态生成 `/run/udev/rules.d/99-gfl-l2g-isolate-host.rules` 隐藏全部非 USB 宿主机盘（按 `ID_PART_TABLE_UUID != <OUR_GUID>` 兼容 USB4/雷电 NVMe）及自身 `P1`/`P2`，沿 `/sys/block/<pk>/device` 祖先节点直接向物理 `usb_device` 的 `power/control` 写入 `on` 并生成对应 `idVendor`/`idProduct` udev 规则，最后同步执行 `udevadm trigger --subsystem-match=block --settle`；
  5. 通用 `dracut`（`hostonly="no"` + USB/NVMe/Thunderbolt/AHCI/Hyper-V 驱动）、`noatime,commit=15`、屏蔽 `fstrim.timer`（避免外置 USB UAS 桥接芯片周期性 `UNMAP` 假死）与 `systemd-zram-generator`（`zstd`，`min(ram/2, 8192 MiB)`）；
  6. 永久 `/etc/grub.d/40_custom`（动态解析最新 `/boot/vmlinuz-*` 的 Safe USB Storage 模式 `rd.driver.blacklist=uas modprobe.blacklist=uas` + `insmod regexp` 严格同盘无跨盘搜索回退的交互式 Offline Rescue）与 Boot #2 Stage-1 延迟清理 `P3` `.sqfs` 暂存文件（校验同父盘 + `PTUUID` 且以 `nosuid,nodev,noexec` 挂载，拒跟符号链接）。
