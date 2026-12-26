# GoForLinux — 核心数据契约（Schemas · 实现同步版）

> 本文档与 `crates/gfl-schema` 及 `apps/desktop/web/src/types/gfl.ts` 保持 1:1 严格对齐。`UserIntent` 及其子配置结构体均启用 `#[serde(deny_unknown_fields)]`，拒绝未知字段与静默拼写错误；可分享配方 `GflRecipe` 在 Rust 与 TypeScript 双端均采用前向兼容的敏感/破坏性字段黑名单（`FORBIDDEN_RECIPE_KEYS`），严禁夹带凭据或清盘开关的同时安全容忍未来版本新增的声明式字段。

## 1. 用户配置意图：`UserIntent` (`schema_version = 1`)

```json
{
  "schema_version": 1,
  "target": {
    "distro_id": "fedora-kde-45",
    "safety_mode": "interactive_storage",
    "include_live_entry": true
  },
  "identity": {
    "display_name": "Alex Morgan",
    "username": "alex",
    "password_sha512": "$6$...",
    "hostname": "alex-linux-pc",
    "auto_login": true,
    "ssh_authorized_keys": [
      "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIG4rT3vTt99Ox5kndS4HmgTrKBT8SKzhK4rhGkEVGlCI alex@laptop"
    ],
    "enable_ssh_server": false
  },
  "localization": {
    "locale": "en_US.UTF-8",
    "timezone": "America/Los_Angeles",
    "keyboard_layout": "us",
    "keyboard_variant": null,
    "region_profile": "global"
  },
  "network": {
    "wifi": {
      "ssid": "HomeNet_5G",
      "psk": "********",
      "security": "wpa_psk",
      "hidden": false,
      "inherited_from_windows": true
    },
    "proxy": {
      "mode": "none",
      "http_url": null,
      "https_url": null,
      "no_proxy": "localhost,127.0.0.1,::1",
      "apply_to_target": false
    }
  },
  "mirrors": {
    "iso": [],
    "pkg": [],
    "rpmfusion": [],
    "flathub": []
  },
  "experience": {
    "ime_preset": "none",
    "cjk_font_tuning": false,
    "auto_gpu_driver": true,
    "multimedia_codecs": true,
    "gaming_ready": true,
    "windows_like_desktop": true,
    "dev_toolchain": true,
    "container_runtime": "podman_rootless"
  },
  "software": {
    "preset_ids": ["everyday", "gaming"],
    "curated_ids": ["vscode"],
    "flatpak_ids": ["com.spotify.Client"]
  },
  "output": {
    "mode": "usb_uefi",
    "iso_source": {
      "kind": "download",
      "local_path": null
    },
    "target_disk_id": "PhysicalDrive2"
  }
}
```

### 核心字段校验不变量（`gfl_schema::validation`）

| 字段 | 校验规则 |
| :--- | :--- |
| `target.safety_mode` | `interactive_storage`（默认，仅选盘人工确认）\| `full_wipe_unattended`（零接触清盘，禁止与 `identity.auto_login = true` 同时启用；多内置硬盘主机在安装前自动降级为交互选盘） |
| `identity.username` | `^[a-z_][a-z0-9_-]{0,31}$`，且拒绝 `root`、`admin`、`ubuntu`、`fedora`、`gdm`、`sddm`、`plasmalogin`、`wheel`、`sudo` 等 36 个系统保留账户 |
| `identity.display_name` | 1–64 字符，禁止控制字符及 `:`、`"`、`\`、`$`、`` ` ``（保护 `/etc/passwd` GECOS 字段与 Kickstart 解析） |
| `identity.password_sha512` | 标准加盐 SHA-512 crypt（`$6$...`）；`UserIntent::redacted()` 导出时自动脱敏为 `<redacted>` |
| `identity.ssh_authorized_keys` | 可选本机专属 OpenSSH 公钥列表（上限 `MAX_SSH_AUTHORIZED_KEYS = 16` 条）；仅允许标准密钥算法头（`ssh-ed25519`、`sk-ssh-ed25519@openssh.com`、`ecdsa-sha2-nistp256/384/521`、`sk-ecdsa-sha2-nistp256@openssh.com`、`ssh-rsa`）+ 严格 Base64 载荷，**严禁携带 `command="..."`、`environment="..."` 等 `authorized_keys` 选项前缀**；`redacted()` 脱敏为 `<redacted-ssh-key>` |
| `identity.enable_ssh_server` | 可选本机专属 `openssh-server`（`sshd`）启用开关；当同时配置了 `ssh_authorized_keys` 时，目标机自动写入高优先级加固配置 `sshd_config.d/10-goforlinux-keyonly.conf` 禁用密码 SSH 登录与 root 登录 |
| `localization.timezone` | 支持 `UTC`、`GMT`、`Etc/UTC`、`Etc/GMT±N` 及 2–3 级标准 IANA 时区（如 `America/Los_Angeles`、`America/Argentina/Buenos_Aires`） |
| `network.wifi` | `Option<WifiConfig>`（`null` 表示不预置 Wi-Fi）；`security` 支持 `open`、`wpa_psk`、`wpa3_sae`；WPA/WPA3 支持 8–63 位 UTF-8 口令或 64 位十六进制裸 PSK |
| `network.proxy` | `manual` 模式下严格校验 `http://`、`https://`、`socks5://`、`socks5h://` 协议、主机名/IPv6 与端口号 `1..=65535`；仅填 `http_url` 时自动回退复用于 HTTPS 流量；`apply_to_target`（默认 `false`）显式区分宿主机下载代理与目标 Linux 代理：宿主机下载始终遵循手动代理（包括 `127.0.0.1`），而目标系统仅在 `apply_to_target = true` 且地址通过 `is_routable_target_proxy_url`（拒绝 `127.0.0.0/8`、`0.0.0.0/8`、`169.254.0.0/16`、`::1`、`::`、`fe80::/10`、IPv4-mapped/compatible 等价地址、`localhost`/`*.localhost`/`localhost.localdomain`/`ip6-localhost`/`host.docker.internal` 等本机地址）时才下发；前端 `localStorage` 持久化自动剥离含 `user:pass@` 的认证凭据并将旧缓存/异常 `apply_to_target` 安全归一为 `false` |
| `experience.ime_preset` | `none` \| `pinyin` \| `mozc` \| `hangul`（Ubuntu GNOME 自动映射 IBus，Fedora KDE 自动映射 Fcitx 5） |
| `experience.container_runtime` | `"none"`（默认，序列化省略）\| `"podman_rootless"`（预装 `podman` 并自动配置 `/etc/subuid` 与 `/etc/subgid` 无守护进程普通用户容器）\| `"docker"`（预装 Docker Engine + Compose 并自动将目标用户加入 `docker` 组）；严格三选一枚举，零远程脚本执行面，可安全随 `GflRecipe` 分享 |
| `experience.dev_toolchain` | `bool`（默认 `false`，为 `false` 时序列化省略以兼容旧客户端）：安装 `git`、C/C++ 编译工具链、`cmake`、`pkg-config`、`python3-venv`、`ripgrep`、`fd`、`jq`、`tmux`、JetBrains Mono 字体，并在 `region_profile == "cn"` 时为用户预置 PyPI 与 Cargo 国内镜像 |
| `experience.dotfiles_repo` | `Option<String>`（默认省略）：仅接受无内嵌凭据、无查询参数/锚点、非回环与非内网地址的公开 `https://` Git 仓库 URL；首启以普通用户身份在禁用 Git Hooks（`core.hooksPath=/dev/null`）与子模块递归的沙箱参数下浅克隆至 `~/dotfiles` |
| `output.mode` | `usb_uefi` \| `linux_to_go` \| `virtual_usb_image` \| `vm_seed` \| `ventoy_bundle` |
| `output.bundle_offline_packages` | `bool`（默认 `false`）：启用后在宿主机预拉取所选直装 `.deb`/`.rpm` 包与 Flatpak OSTree 静态增量，随刷盘写入独立 `GFLCACHE` 分区（或导出至 Ventoy `/gfl/cache`）以实现目标机零外网侧载 |

## 2. 可分享装机配方：`GflRecipe` (`.gfl.json` / `#r=` / `goforlinux://`)

```json
{
  "schema_version": 1,
  "name": "CS & AI Developer Workstation",
  "description": "Ubuntu 26.04 LTS + Signed NVIDIA + Dev Toolchain + VS Code",
  "distro_id": "ubuntu-26.04-lts-desktop",
  "include_live_entry": true,
  "region_profile": "cn",
  "experience": {
    "ime_preset": "pinyin",
    "cjk_font_tuning": true,
    "auto_gpu_driver": true,
    "multimedia_codecs": true,
    "gaming_ready": false,
    "windows_like_desktop": true,
    "dev_toolchain": true,
    "container_runtime": "podman_rootless"
  },
  "software": {
    "preset_ids": ["everyday", "cn_daily"],
    "curated_ids": ["vscode"],
    "flatpak_ids": ["com.getpostman.Postman"]
  }
}
```

### 多载体分享协议与配方安全不变量（`gfl_schema::recipe`）

- **三种无服务端分享编码（100% 互通解码）**：
  1. **`.gfl.json` 纯文本配方文件**：供 Git 仓库归档或离线传输；
  2. **网页锚点 / 查询参数链接**：`https://beingnoability.github.io/GoForLinux/#r=<base64url>`（同时兼容社交平台改写后的 `?r=<base64url>` 查询参数，配方载荷从不上传任何后台服务器）；
  3. **桌面客户端唤醒深链**：`goforlinux://recipe?r=<base64url>`（支持 Windows / Linux / macOS 已安装桌面客户端冷启动直达或通过 Tauri `single-instance` 插件热唤醒并自动校验导入）。
- **声明式字段边界**：
  - `GflRecipe` 仅包含发行版、区域、桌面体验开关与软件 ID 列表，不包含 `identity`（用户名、密码哈希、`ssh_authorized_keys`、`enable_ssh_server`）、`network`（Wi-Fi 口令、代理地址）、`output`（磁盘编号）或自定义脚本字段。
  - 配方解析（Rust `GflRecipe::parse_json` 与 TypeScript `validateRecipe`）严格递归拦截敏感/破坏性字段黑名单（`FORBIDDEN_RECIPE_KEYS`：如 `identity`、`password`、`ssh_authorized_keys`、`network`、`wifi`、`proxy`、`safety_mode`、`output` 等）及原型污染键，同时安全忽略未来版本新增的非敏感增量字段以保证旧客户端前向兼容；`parse_json_or_redacted_intent` 另支持兼容导入 U 盘上的 `gfl/intent.redacted.json` 并自动剥离全部本机与身份字段。
- **强制钳制安全磁盘模式**：`GflRecipe::apply_to_intent` 在导入任何配方、网页 `#r=` 链接或 `goforlinux://` 深链时，**无条件重置 `target.safety_mode = interactive_storage`**，从根源阻断外部链接诱导用户全盘擦除。
- **体积上限与白名单校验**：Base64URL 解码前执行 16 KiB 硬上限检查防止内存耗尽攻击，并针对当前已验签的 `RemoteCatalog` 校验 `distro_id`、`preset_ids`、`curated_ids` 及合法三段式反向域名 `flatpak_ids`。

## 3. 签名软件与镜像目录：`RemoteCatalog` (`catalog/catalog.v1.json`)

- **编译期双公钥轮换环与防回滚**：客户端内置 `TRUSTED_CATALOG_PUBKEYS = [PRIMARY_CATALOG_PUBKEY, BACKUP_CATALOG_PUBKEY]` 只读 Ed25519 公钥环（Release 构建禁止通过环境变量覆盖信任根），强制要求 `catalog.v1.json.minisig` 有效签名、4 MiB 下载体积上限及 `generated_at` 时间戳单调递增校验。
- **直链 HTTPS 强制约束**：所有 `checksum_url`、`direct_deb` 与 `direct_rpm` URL 均强制校验 `https://`，并在目标机下载阶段校验 `.deb`（`!<arch>\n`）与 `.rpm`（`0xedabeedb`）文件头魔数以防御强制门户（Captive Portal）劫持。
- **镜像池（`mirror_pools`）**：按 `iso`、`apt`、`dnf`、`rpmfusion`、`flathub` 分类；并发测速器（`gfl-mirror`）按地区标签排序后，**末尾始终追加 `official: true` 官方源兜底**。

## 4. 适配器统一输出：`GeneratedPayload`

```rust
pub struct GeneratedPayload {
    pub adapter_id: String,
    pub distro_id: String,
    pub volume_label: String,               // "GOFORLINUX"
    pub overlay_files: Vec<OverlayFile>,    // 文本与二进制注入文件（如 gfl/seed/*, gfl/payload/*, gfl/updates-safe.img）
    pub boot_menu: BootMenu,                // 英文引导菜单抽象，写入时结合原盘 grub.cfg 动态渲染
    pub vm_seed_label: String,              // "CIDATA" | "OEMDRV"
    pub vm_seed_files: Vec<OverlayFile>,
    pub vm_seed_kernel_args: Vec<String>,
    pub ventoy_json: String,                // 导出时与已有 ventoy.json 非破坏合并
    pub ventoy_files: Vec<OverlayFile>,
}
```

## 5. 随身系统与刷盘校验数据契约：`OutputMode::LinuxToGo`、`ToGoImageSpec` 与 `FlashDigestManifest`

1. **`OutputMode::LinuxToGo`（`"linux_to_go"`）**：
   - `UserIntent.output.mode` 新增 `linux_to_go` 变体，指示引擎跳过传统 ISO 安装器制作，改为流式解压 `.raw.zst` 随身固态黄金镜像并通过 `GFLSEED` 分区交付用户配置。
2. **`DistroSpec.togo: Option<ToGoImageSpec>`**：
   - 为支持随身固态工作站的发行版声明可复现 `.raw.zst` 黄金镜像元数据（`filename`、`compressed_bytes`、`uncompressed_bytes`、`sha256`、`checksum_url`、`relative_path`、`pool`、`root_fs`），全部字段同样受 HTTPS、`is_safe_relative_repo_path` 与 `mirror_pools` 引用完整性校验约束。
3. **盘后回读校验清单 `FlashDigestManifest`（`/gfl/flash-manifest.json`）**：
   - 在 `SingleFat32` 与 `DualEspIso9660` 写盘阶段自动生成并嵌入，记录 `distro_id`、`adapter_id`、`layout`、`has_offline_cache` 以及全部分区核心 EFI/GRUB/无人值守载荷的预期 SHA-256，供 `gfl_usb::verify_usb_image` 在释放物理句柄前逐字节回读核验。
