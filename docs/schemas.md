# GoForLinux — 核心数据契约（Schemas · 实现同步版）

> 本文档与 `crates/gfl-schema` 及 `apps/desktop/web/src/types/gfl.ts` 保持 1:1 严格对齐。所有输入结构体均启用 `#[serde(deny_unknown_fields)]`，拒绝未知字段与静默拼写错误。

---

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
    "auto_login": true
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
      "no_proxy": "localhost,127.0.0.1,::1"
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
    "windows_like_desktop": true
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
| `localization.timezone` | 支持 `UTC`、`GMT`、`Etc/UTC`、`Etc/GMT±N` 及 2–3 级标准 IANA 时区（如 `America/Los_Angeles`、`America/Argentina/Buenos_Aires`） |
| `network.wifi` | `Option<WifiConfig>`（`null` 表示不预置 Wi-Fi）；`security` 支持 `open`、`wpa_psk`、`wpa3_sae`；WPA/WPA3 支持 8–63 位 UTF-8 口令或 64 位十六进制裸 PSK |
| `network.proxy` | `manual` 模式下严格校验 `http://`、`https://`、`socks5://`、`socks5h://` 协议、主机名/IPv6 与端口号 `1..=65535`；仅填 `http_url` 时自动回退复用于 HTTPS 流量 |
| `experience.ime_preset` | `none` \| `pinyin` \| `mozc` \| `hangul`（Ubuntu GNOME 自动映射 IBus，Fedora KDE 自动映射 Fcitx 5） |
| `output.mode` | `usb_uefi` \| `virtual_usb_image` \| `vm_seed` \| `ventoy_bundle` |

---

## 2. 零机密可分享装机配方：`GflRecipe` (`.gfl.json` / `#r=<base64url>`)

```json
{
  "schema_version": 1,
  "name": "Win10 Gaming Switcher Pack",
  "description": "Pre-signed NVIDIA drivers, Steam Proton, Discord & Heroic.",
  "distro_id": "ubuntu-26.04-lts-desktop",
  "include_live_entry": true,
  "region_profile": "global",
  "experience": {
    "ime_preset": "none",
    "cjk_font_tuning": false,
    "auto_gpu_driver": true,
    "multimedia_codecs": true,
    "gaming_ready": true,
    "windows_like_desktop": true
  },
  "software": {
    "preset_ids": ["everyday", "gaming"],
    "curated_ids": [],
    "flatpak_ids": ["com.obsproject.Studio"]
  }
}
```

### 配方安全不变量（`gfl_schema::recipe`）
- **结构级零机密**：`GflRecipe` 不包含任何 `identity`（用户名/密码哈希）、`network`（Wi-Fi 口令/代理地址）、`output`（磁盘编号）或 `safety_mode` 字段；直接反序列化启用 `#[serde(deny_unknown_fields)]`，而 `parse_json_or_redacted_intent` 支持兼容导入 `gfl/intent.redacted.json` 并自动剥离全部敏感/本机字段。
- **强制钳制安全磁盘模式**：`GflRecipe::apply_to_intent` 在导入配方或 `#r=<base64url>` 分享链接时**无条件重置 `target.safety_mode = interactive_storage`**，从根源阻断恶意分享链接诱导用户全盘擦除。
- **体积与会员校验**：`#r=<base64url>` 解码前执行 16 KiB 硬上限检查防止内存耗尽攻击，并针对当前 `RemoteCatalog` 校验 `distro_id`、`preset_ids`、`curated_ids` 及反向域名 `flatpak_ids`。

---

## 3. 签名软件与镜像目录：`RemoteCatalog` (`catalog/catalog.v1.json`)

- **编译期双公钥轮换环与防回滚**：客户端内置 `TRUSTED_CATALOG_PUBKEYS = [PRIMARY_CATALOG_PUBKEY, BACKUP_CATALOG_PUBKEY]` 只读 Ed25519 公钥环（Release 构建禁止通过环境变量覆盖信任根），强制要求 `catalog.v1.json.minisig` 有效签名、4 MiB 下载体积上限及 `generated_at` 时间戳单调递增校验。
- **直链 HTTPS 强制约束**：所有 `checksum_url`、`direct_deb` 与 `direct_rpm` URL 均强制校验 `https://`，并在目标机下载阶段校验 `.deb`（`!<arch>\n`）与 `.rpm`（`0xedabeedb`）文件头魔数以防御强制门户（Captive Portal）劫持。
- **镜像池（`mirror_pools`）**：按 `iso`、`apt`、`dnf`、`rpmfusion`、`flathub` 分类；并发测速器（`gfl-mirror`）按地区标签排序后，**末尾始终追加 `official: true` 官方源兜底**。

---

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
