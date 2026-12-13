# GoForLinux（简体中文说明）

**[English](README.md)** | **简体中文**

**面向 PC 的“树莓派官方刷机向导” + 满速持久化 `Linux To Go` 随身固态工作站引擎** — 一款大白话、默认防误删硬盘的跨平台 Linux 装机工作台（Windows / macOS / Linux 原生物理刷盘引擎 + 在线配方工坊 + 命令行自动化引擎）。无需魔改官方 ISO、无需关闭主板 Secure Boot，即可一键制作**带盘后 SHA-256 自校验的预配置 UEFI 安装 U 盘**，或者**将预装好的 `.raw.zst` 黄金系统镜像一步流式直刷进 USB 3.2 固态 U 盘 / NVMe 移动固态硬盘（PSSD），零本机硬盘分区、零双系统风险、插上任何电脑即进完整 Linux 桌面**。

- **在线装机配方工坊（免安装网页版）**：[https://beingnoability.github.io/GoForLinux/](https://beingnoability.github.io/GoForLinux/) — 手机或电脑网页打开即可一键套用官方精选配方、自选软件清单，并生成零密码泄露的 `#r=` 或 `goforlinux://` 同款装机链接。
- **下载三端桌面客户端（Windows · macOS Apple Silicon · Linux `.deb`/`.rpm`）**：[前往 GitHub Releases 下载最新版](https://github.com/BeingNoAbility/GoForLinux/releases/latest)

## 三大平台安装包选哪一个？

| 操作系统 | Release 文件名 | 适用人群与说明 |
| :--- | :--- | :--- |
| **Windows 10/11 (x64)** | **`GoForLinux-setup-x64.exe`** *（强烈推荐）* | 完整图形化装机向导，自动注册 `goforlinux://` 协议，支持从网页一键唤醒导入配方 |
| **Windows 10/11 (x64)** | **`GoForLinux-portable-x64.exe`** / **`GoForLinux-x64.msi`** | 单文件免安装便携版图形客户端 / 企业机房批量部署 MSI 包 |
| **macOS (Apple Silicon)** | **`GoForLinux-macos-arm64.dmg`** | 原生 M 系列 Mac 图形客户端，可为 x86_64 PC 刷写 UEFI 安装盘与 Linux To Go 移动固态盘（首次打开若遇未公证提示执行 `xattr -cr /Applications/GoForLinux.app`） |
| **Linux (x86_64)** | **`GoForLinux-linux-amd64.deb`** / **`GoForLinux-linux-x86_64.rpm`** | Ubuntu/Debian (`.deb`) 与 Fedora (`.rpm`) 原生桌面客户端，支持 `UDisks2` Polkit 按需授权直刷 |
| **无头命令行 CLI** | **`gfl.exe`** / **`gfl-macos-arm64`** / **`gfl-linux-x86_64`** | 专供运维工程师、高校机房助教与 CI 自动化流水线的纯命令行引擎 |

> **完整性与供应链溯源说明**：每次正式版发布均提供 `SHA256SUMS.txt` 与 GitHub Actions **SLSA 构建溯源签名证明**（可执行 `gh attestation verify <文件名> --repo BeingNoAbility/GoForLinux` 验真）。Windows 首次运行若弹出 SmartScreen 蓝框提示，核对哈希后点击 **“更多信息” -> “仍要运行”** 即可。

## `Linux To Go` 随身固态工作站（`v0.4.0` 旗舰特性 · 四大工程铁律）

不想压缩 Windows C 盘、不想折腾 BitLocker 恢复密钥、更不想在主力电脑上冒任何双系统引导丢失风险？插入一块 **USB 3.2 固态 U 盘或 NVMe 移动固态硬盘盒（PSSD）**，在输出模式中选择 **「Linux To Go 随身固态工作站」**。GoForLinux 在底层严格执行**四大工程铁律**：

1. **铁律 1 — 硬件 `>= 5.0 MB/s` 4K 随机写测速与 `>= 32 GB` 容量红线（红牌拦截劣质普通 U 盘）**：
   - 刷盘前对目标外置盘执行约 1 秒的无损、绕过系统页缓存物理 4 KiB 随机写入基准测试（Windows `FILE_FLAG_NO_BUFFERING | FILE_FLAG_WRITE_THROUGH`、Linux `O_DIRECT` + `fdatasync`、macOS `/dev/rdiskN` + `F_NOCACHE` + `F_FULLFSYNC`，64 个离散位点先读后写再原样恢复）。
   - 硬核红牌拦截 4K 随机写仅 `0.05–0.5 MB/s` 的廉价普通 U 盘（跑完整桌面必假死且极快写穿闪存）；系统内部默认启用 `btrfs compress=zstd:1,noatime,ssd` 透明压缩降写放大、纯内存 `zram`（零磁盘 Swap 分区）与 `journald` `64M` 日志上限护航闪存寿命。
2. **铁律 2 — `.raw.zst` 一步流式直刷 + 纯 Rust GPT 备用头重定位（免安装器、零污染宿主 Windows EFI）**：
   - 彻底抛弃传统“拿 A 盘装 B 盘”的漫长 ISO 安装器流程：由开源透明的 `.github/workflows/build-togo-images.yml` + `scripts/build-togo-image.sh` 从 Ubuntu 26.04 LTS、Fedora KDE 45 与 Bazzite 官方上游可复现构建 `.raw.zst` 黄金镜像，客户端通过纯 Rust `ruzstd` 边流式解压边直刷扇区。
   - 纯 Rust 动态将 GPT 备用分区表重定位至 `64 GB` / `256 GB` / `1 TB` 任意容量移动固态盘物理末尾，在尾部划出一次性 `GFLSEED`（`32 MiB`）与可选 `GFLCACHE` 离线包分区，并将第 2 分区 `GFLROOT` 一步拉满整块固态盘中间全部空间；独立 ESP 分区严格走 UEFI 可移动介质标准路径 `/EFI/BOOT/BOOTX64.EFI`（微软签名 shim），**100% 不碰宿主电脑内置硬盘与主板 BIOS NVRAM**，拔盘即走无痕。
3. **铁律 3 — 首次启动 `< 3 秒` 无感满盘在线扩容与本地 USB 3.2 高速秒装**：
   - 首次开机在登录界面启动前由 `gfl-togo-early.service` 自动在线将 `GFLROOT` 扩满整盘容量（`btrfs filesystem resize max` / `resize2fs`），瞬间导入 `GFLSEED` 中的个人账号、`$6$` 密码哈希、区域语言、Wi-Fi 与 SSH 公钥，以 USB 3.2 `300+ MB/s` 本地速度离线侧载 `GFLCACHE` 中的 Flatpak 与直装包，随后立即擦除销毁 `GFLSEED` 敏感凭证，第一次开机直接进配齐软件的成品桌面。
4. **铁律 4 — 跨电脑显卡漫游自适应与宿主内置盘物理隔离**：
   - 预置全量通用 `initramfs`（`dracut hostonly="no"` / `MODULES=most` + 完整 `linux-firmware`）与零静态 `xorg.conf` 的纯动态 Wayland KMS 图形栈，在 AMD、Intel 与 NVIDIA 不同主机间即插即用漫游；通过 `udev` 规则 `ENV{UDISKS_AUTO}="0"` 默认禁止自动挂载宿主电脑内置 Windows/BitLocker 硬盘，并强制锁定 `AllowHibernation=no` 防止跨电脑休眠唤醒串盘损坏数据。

## Windows 双系统安全上车三步走（传统内置硬盘安装模式）

1. **在 Windows 里安全腾出空闲空间（绝不自动改你的硬盘）**：
   - 打开 Windows 磁盘管理（`diskmgmt.msc`），右键空间充裕的 C 盘或 D 盘选择 **“压缩卷”**（建议 60 GB 以上），**压缩出的黑色“未分配（Unallocated）”空间请直接保持未分配状态，千万不要新建简单卷或格式化**。
   - 打开 `powercfg.cpl` 关闭 **“启用快速启动”**，避免双系统锁死共享 NTFS 分区与无线网卡固件。
2. **挑选装机配方并写入 U 盘（含刷盘后自动 SHA-256 回读校验）**：
   - 打开 GoForLinux 桌面客户端（或从[在线配方工坊](https://beingnoability.github.io/GoForLinux/)一键复制 `#r=` 配方导入），设置 Linux 用户名与开机密码，插入 8 GB+ U 盘点击开始制作；写盘结束释放句柄前，底层引擎会自动回读校验主备 GPT CRC-32 与 `/gfl/flash-manifest.json` 关键引导载荷 SHA-256。
3. **按品牌扫码看 BIOS/VMD 小抄 -> 重启选盘**：
   - 在完成页切换目标电脑品牌（支持华硕、联想、戴尔、惠普、宏碁、微星、技嘉、华擎、Framework 9 大品牌热键与 Intel VMD 关闭指引），用手机扫码保存离线装机小抄卡，重启进入 **`GoForLinux: Safe Preconfigured Install ... (Confirm Disk Only)`** 确认目标空闲空间即可。

## 命令行引擎 (`gfl`) 常用命令速查

```bash
# 1. 对目标外置 USB SSD 执行 1 秒无损 4K 随机写入测速（验证 Linux To Go 硬件准入红线）
gfl benchmark-disk --disk /dev/sdb --allow-fixed-usb

# 2. 一键流式刷入 Linux To Go 随身固态工作站（自动校验 >= 32 GB 与 >= 5.0 MB/s 4K 红线 + GFLCACHE 离线包）
gfl flash-togo \
  --intent lab-intent.json \
  --disk /dev/sdb \
  --allow-fixed-usb \
  --bundle-packages \
  --yes

# 3. 免 root 构建 64 GiB 虚拟 Linux To Go 移动固态镜像 (.img)，供 QEMU/OVMF 直接引导验证
gfl build-virtual-togo \
  --intent tests/fixtures/ubuntu-global.json \
  --image ./gfl-togo-ubuntu-26.04-amd64.raw.zst \
  --out ./portable-ssd.img \
  --size-gib 64

# 4. 刷写常规 UEFI 安装 U 盘、回读校验刷盘完整性（GPT CRC32 + SHA-256 清单）或一键恢复 exFAT 完整容量
gfl flash-usb --intent lab-intent.json --iso ./ubuntu-26.04.1-desktop-amd64.iso --disk /dev/sdb --yes
gfl verify-usb --disk /dev/sdb
gfl restore-usb --disk /dev/sdb --label USB_DRIVE --yes

# 5. 查看或移除 Ventoy 多系统盘上已登记的 GoForLinux 自动安装配方
gfl ventoy-list --dir /Volumes/Ventoy
gfl ventoy-remove --dir /Volumes/Ventoy --template /gfl/ventoy/ubuntu-26.04-lts-desktop--alex.yaml
```

## 本地开发与质量门禁

```bash
cargo fmt --all -- --check
cargo fmt --manifest-path apps/desktop/src-tauri/Cargo.toml --all -- --check
shellcheck crates/gfl-adapter/assets/*.sh tests/e2e-qemu/run.sh scripts/build-togo-image.sh
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cd apps/desktop/web && npm test && npm run typecheck && npm run build
```

完整架构与协议契约请参阅：[架构与 MVP 蓝图](docs/architecture-and-mvp.md)、[核心数据契约 (`docs/schemas.md`)](docs/schemas.md) 与 [发行版 Adapter 与 Linux To Go 规范 (`docs/distro-adapters.md`)](docs/distro-adapters.md)。

## 开源许可

[MIT](LICENSE)
