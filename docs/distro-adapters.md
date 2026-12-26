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
│           ├── 03-gfl-firstboot.service    Stage 1 首启服务单元
│           ├── 04-goforlinux-unlock        PAM 首次登录自毁解锁配置
│           └── ...                         setup-receipt.html、desktop-check 自启项等
├── P2  ISO 大小  LINUX_FILESYSTEM_DATA      100% 逐字节未修改官方 ubuntu-26.04.1-desktop-amd64.iso
└── P3  剩余容量  BASIC_DATA (>= 64 MiB)     纯 Rust exFAT (NoFatChain=1), LABEL=GFL_VAULT
    ├── gfl-cache-manifest.json             离线仓清单
    ├── apt-local.sqfs                      无压缩数据块 GZIP SquashFS 4.0（Tier-0 + 验签厂商 .deb）
    └── flatpak-repo.sqfs                   无压缩数据块 GZIP SquashFS 4.0（验签 Flathub OSTree 静态增量）
```

- **动态定位原样 ISO**：`EFI/ubuntu/grub.cfg` 不写死设备号，而是执行 `search --no-floppy --set=isoroot --file /.disk/info`，直接加载 `($isoroot)/casper/vmlinuz` 与 `($isoroot)/casper/initrd`，同时保留英文默认安全项（仅选盘确认）与 `Try Live Desktop` 体验项。
- **全自动清盘单盘安全门禁**：`user-data` 默认保持 `interactive-sections: [storage]`；仅当用户主动选择高危清盘启动项（内核参数含 `gfl.mode=wipe`）时，`early-commands` 才调用 `gfl-agent storage-guard` 扫描 `/sys/block/*`（排除虚拟设备、安装介质、USB、只读/可移动盘、非 `MMC` 的外置 SD 卡及 LVM/RAID 成员盘），且支持 `--expected-serial` 硬件序列号锚定——只要合格内盘不严格等于 1 块或序列号不匹配，自动退回图形化手动选盘。

## 2. 零明文 `secrets.age` 与首次 GDM 登录自毁式 PAM 解锁

- **写盘期**：当桌面端建盘提供登录密码时，`generate_payload_with_passphrase` 将 `TargetPlanSecrets` 加密为 `GFLSEC01`（Argon2id 64 MiB + ChaCha20-Poly1305）`secrets.age`，**不再**在 `CIDATA` 写入任何明文 `plan-secrets.json` 或 `goforlinux-wifi.nmconnection`。
- **安装期 (`late-commands`)**：
  1. `gfl-agent stage-payload` 在 `umask 077` 安全上下文下按 `manifest.json` 精确权限落盘（目录 `0755`、`plan-meta.json` `0644`、`secrets.age` `0600`、`gfl-agent` `0755`）；
  2. `gfl-agent stage-vault --target /target/var/lib/gfl/staging` 定位 `LABEL=GFL_VAULT` 并将 `.sqfs` / 离线仓安全拷贝至目标盘（避免拔掉 U 盘后首启缺失离线包）；
  3. 仅当部署了 `secrets.age` 时执行 `pam-auth-update --enable goforlinux-unlock --force` 挂载一次性 `pam_exec` 钩子。
- **首次登录解锁 (`gfl-agent pam-unlock`)**：
  - 仅响应 `PAM_SERVICE == "gdm-password"` 且 `PAM_USER == meta.username` 的合法桌面登录（忽略 `sudo`/`su`/`sshd`/`login`）；
  - 锁定内存（`mlock` + `Zeroizing`）从 stdin 读取 PAM 暴露的认证口令并解密 `secrets.age`；
  - 成功后以 `0600` 落盘 `/etc/NetworkManager/system-connections/goforlinux-wifi.nmconnection` 与（仅 `apply_to_target` 可路由时的）APT 代理配置，随后**立即覆写粉碎 `secrets.age`**、删除 `/usr/share/pam-configs/goforlinux-unlock` 并重跑 `pam-auth-update --remove`；
  - 无论解密成功或失败均**恒返回退出码 `0`**，永不锁死用户登录；支持终端 `sudo gfl-agent unlock-secrets` 手动重试，自动登录场景下桌面首次会话自动提醒解锁。

## 3. 两阶段首次启动架构（Stage 1 离线 + Stage 2 联网）

- **Stage 1（`gfl-firstboot.service`：`Before=display-manager.service systemd-timesyncd.service`，`TimeoutStartSec=300`）**：
  - 通过只读回环挂载（`SquashfsLoopMount` RAII 守卫）直接消费 `/var/lib/gfl/staging/apt-local.sqfs` 与 `flatpak-repo.sqfs`（兼容目录式离线仓与本地回环 HTTP OSTree 静态增量服务），零外网完成 Tier-0 包（`flatpak`、`gnome-software`、`gnome-software-plugin-flatpak`、`ibus-libpinyin`）、厂商 GPG 验签包、硬件时钟对齐（双系统 `LOCAL` RTC）、SSH 密钥加固（`10-goforlinux-keyonly.conf`）、`fwupd` 固件胶囊防误刷 drop-in（`/etc/fwupd/fwupd.conf.d/99-gfl-no-capsule.conf`）与 **6 重零 Snap 体验护栏**。
- **Stage 2（用户登录桌面后 `goforlinux-desktop-check.desktop`）**：
  - 自动迁移桌面快捷方式至本地化 `xdg-user-dir DESKTOP`（如 `~/桌面`）、校验 `secrets.age` 是否尚待解锁、按 `meta.family` 给出 Canonical 预签名 NVIDIA / MOK 诚实指引，并展示离线装机成绩单（`/usr/share/goforlinux/setup-receipt.html`）与 `ONLINE_GUIDED` 商业应用官方入口。

## 4. Ubuntu 26.04 LTS Clean Flatpak 6 重零 Snap 体验护栏

1. **禁止 `gnome-software-plugin-snap`**：`resolvo` APT 求解器与离线包安装层均将其列入强排黑名单，GNOME Software 仅展示 Flatpak 与原生 DEB 应用。
2. **默认浏览器与文件关联**：Flatpak `org.mozilla.firefox`（或用户自选浏览器）写入 `/etc/xdg/mimeapps.list` 接管 `http`/`https`/`text/html`。
3. **Dock 固定图标重写**：通过 dconf profile + `ubuntu-dock` favorites 固定 Flatpak 应用与 `org.gnome.Software.desktop`，移除 Snap Firefox 与 Snap Store 入口。
4. **隐藏 Snap 桌面入口**：在 `/usr/local/share/applications/` 生成 `NoDisplay=true` 遮罩文件屏蔽 `/var/lib/snapd/desktop/applications/` 下的 `firefox_firefox.desktop` 与 `snap-store_snap-store.desktop`。
5. **纯 Wayland + XWayland 原生分数缩放**：Mutter 启用 `['scale-monitor-framebuffer', 'xwayland-native-scaling']`，消除高分屏 XWayland 应用模糊。
6. **保留底层 `snapd` 稳定性**：不暴力 `apt purge snapd`（规避 Canonical 元包依赖链断裂与升级冲突），只提供 100% Clean Flatpak 用户体验。
