# GoForLinux — 核心数据契约（Schemas，Global-First）

> 本文档定义 `gfl-schema` Crate 的核心数据模型，同时作为前端 TypeScript 类型与远端 `catalog.v1.json` 的唯一规范。所有结构以**全球默认（`global`）+ 地区自适应（`RegionProfile`）**建模，并带 `schema_version` 显式版本化。

---

## 1. 用户配置意图：`UserIntent`

向导前端收集的全部大白话选项最终序列化为单一的 `UserIntent`，交由对应 `DistroAdapter` 翻译成 `autoinstall.yaml` 或 `ks.cfg`。

```json
{
  "schema_version": 1,
  "target": {
    "distro_id": "fedora-kde-latest",
    "safety_mode": "interactive_storage",
    "include_live_entry": true
  },
  "identity": {
    "display_name": "Alex Morgan",
    "username": "alex",
    "password_sha512": "$6$rounds=4096$...",
    "hostname": "alex-linux",
    "auto_login": false
  },
  "localization": {
    "locale": "en_US.UTF-8",
    "timezone": "America/New_York",
    "keyboard_layout": "us",
    "keyboard_variant": null,
    "region_profile": "global"
  },
  "network": {
    "wifi": {
      "enabled": true,
      "ssid": "HomeNet_5G",
      "psk": "********",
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
    "iso": [
      "https://mirrors.mit.edu/fedora/linux",
      "https://download.fedoraproject.org/pub/fedora/linux"
    ],
    "pkg": [
      "https://mirrors.mit.edu/fedora/linux",
      "https://download.fedoraproject.org/pub/fedora/linux"
    ],
    "rpmfusion": [
      "https://mirrors.ocf.berkeley.edu/rpmfusion",
      "https://download1.rpmfusion.org"
    ],
    "flathub": [
      "https://dl.flathub.org/repo"
    ]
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
    "curated_ids": ["chrome", "steam", "vscode"],
    "flatpak_ids": [
      "com.discordapp.Discord",
      "com.spotify.Client",
      "org.videolan.VLC",
      "com.obsproject.Studio"
    ]
  },
  "output": {
    "mode": "usb_uefi",
    "iso_source": {
      "kind": "download",
      "local_path": null
    },
    "target_disk_id": "PHYSICALDRIVE2"
  }
}
```

### 字段安全与校验硬规则
| 字段 | 约束与安全说明 |
| :--- | :--- |
| `target.safety_mode` | 枚举：`interactive_storage`（默认，仅选盘暂停人工确认）\| `full_wipe_unattended`（需前端显式二次确认才允许写入） |
| `identity.username` | 必须匹配 `^[a-z_][a-z0-9_-]{0,31}$`，且禁止系统保留名（`root`, `ubuntu`, `fedora`, `liveuser` 等） |
| `identity.password_sha512` | 明文密码**只在内存短暂存在**，进入引擎前立即在本地加盐计算 SHA-512 crypt 哈希；日志强制脱敏 |
| `localization.region_profile` | 枚举：`global`（默认，欧美及国际）\| `cn`（中国大陆）\| `jp` \| `kr` 等；决定镜像候选池与精选应用推荐，但不锁死用户手动增删 |
| `localization.keyboard_layout` | XKB 键盘布局码（如 `us`、`gb`、`de`、`fr`、`es`、`br`、`jp`），从 Windows 当前输入键盘自动映射，解决非美式键盘用户在欧美/日韩的刚需 |
| `experience.ime_preset` | 枚举：`none`（欧美拉丁语系默认）\| `fcitx5_pinyin`（`zh-CN` 默认）\| `fcitx5_mozc`（`ja-JP`）\| `fcitx5_hangul`（`ko-KR`） |
| `experience.gaming_ready` | 开启后在目标机安装 Steam、GameMode、MangoHud 及完整 Vulkan/32-bit 游戏运行库（海外用户核心卖点） |
| `experience.auto_gpu_driver` | 仅声明策略开关，**具体显卡型号在目标 Linux 机器上通过 `lspci` 动态探测**，避免把当前 Windows 显卡型号错套到旧电脑 |
| `mirrors.*` | 由 `gfl-mirror` 在当前网络下测速排序的有序回退链，末尾**强制追加官方源**作为最终保底 |

---

## 2. 远端热更新目录：`RemoteCatalog`（`catalog.v1.json`）

托管在 Cloudflare Pages / GitHub Pages（全球低延迟），附带 `catalog.v1.json.minisig` 签名文件。客户端内置发布时的兜底快照。

```json
{
  "schema_version": 1,
  "generated_at": "2026-12-10T11:00:00Z",
  "distros": [
    {
      "id": "ubuntu-24.04-lts-desktop",
      "family": "ubuntu",
      "adapter": "ubuntu-subiquity-v1",
      "name": "Ubuntu 24.04 LTS",
      "scene_badge_i18n": {
        "en": "Most Compatible · Rock-Solid Everyday Linux",
        "zh-CN": "稳妥通用 · 硬件兼容性之王"
      },
      "summary_i18n": {
        "en": "Best all-rounder for everyday work, coding, and reviving older PCs with huge community support.",
        "zh-CN": "适合绝大多数办公、开发和老电脑翻新，驱动和社区教程最全。"
      },
      "version": "24.04.3",
      "arch": "amd64",
      "iso": {
        "filename": "ubuntu-24.04.3-desktop-amd64.iso",
        "size_bytes": 6200000000,
        "sha256": "0000000000000000000000000000000000000000000000000000000000000000",
        "official_checksum_url": "https://releases.ubuntu.com/24.04/SHA256SUMS",
        "relative_path": "ubuntu-releases/24.04/ubuntu-24.04.3-desktop-amd64.iso"
      },
      "mirror_pool_id": "ubuntu_global"
    },
    {
      "id": "fedora-kde-latest",
      "family": "fedora",
      "adapter": "fedora-anaconda-live-v1",
      "name": "Fedora KDE Desktop",
      "scene_badge_i18n": {
        "en": "Windows-Like · Modern & Great for Gaming",
        "zh-CN": "类 Windows 体验 · 现代清爽且适合游戏"
      },
      "summary_i18n": {
        "en": "Familiar taskbar right out of the box, up-to-date graphics drivers for gaming, and no Snap friction.",
        "zh-CN": "开机就是熟悉的底部任务栏，图形驱动新适合游戏，无 Snap 争议。"
      },
      "version": "43",
      "arch": "x86_64",
      "iso": {
        "filename": "Fedora-KDE-Desktop-Live-43-1.6.x86_64.iso",
        "size_bytes": 2800000000,
        "sha256": "0000000000000000000000000000000000000000000000000000000000000000",
        "official_checksum_url": "https://fedoraproject.org/static/checksums/...",
        "relative_path": "fedora/releases/43/KDE/x86_64/iso/Fedora-KDE-Desktop-Live-43-1.6.x86_64.iso"
      },
      "mirror_pool_id": "fedora_global"
    }
  ],
  "mirror_pools": {
    "ubuntu_global": {
      "iso_mirrors": [
        { "id": "official", "name": "Ubuntu Official CDN", "regions": ["global", "na", "eu", "apac"], "base_url": "https://releases.ubuntu.com", "probe_path": "24.04/SHA256SUMS" },
        { "id": "mit", "name": "MIT (US East)", "regions": ["na", "global"], "base_url": "https://mirrors.mit.edu", "probe_path": "ubuntu-releases/24.04/SHA256SUMS" },
        { "id": "fau", "name": "FAU (Germany / EU)", "regions": ["eu", "global"], "base_url": "https://ftp.fau.de", "probe_path": "ubuntu-releases/24.04/SHA256SUMS" },
        { "id": "riken", "name": "RIKEN (Japan / APAC)", "regions": ["apac", "jp"], "base_url": "https://ftp.riken.jp/Linux", "probe_path": "ubuntu-releases/24.04/SHA256SUMS" },
        { "id": "tuna", "name": "Tsinghua TUNA (CN)", "regions": ["cn"], "base_url": "https://mirrors.tuna.tsinghua.edu.cn", "probe_path": "ubuntu-releases/24.04/SHA256SUMS" },
        { "id": "ustc", "name": "USTC (CN)", "regions": ["cn"], "base_url": "https://mirrors.ustc.edu.cn", "probe_path": "ubuntu-releases/24.04/SHA256SUMS" }
      ],
      "pkg_mirrors": [
        { "id": "official", "name": "Ubuntu Official", "regions": ["global", "na", "eu"], "base_url": "https://archive.ubuntu.com/ubuntu", "probe_path": "dists/noble/InRelease" },
        { "id": "mit", "name": "MIT (US)", "regions": ["na", "global"], "base_url": "https://mirrors.mit.edu/ubuntu", "probe_path": "dists/noble/InRelease" },
        { "id": "fau", "name": "FAU (EU)", "regions": ["eu", "global"], "base_url": "https://ftp.fau.de/ubuntu", "probe_path": "dists/noble/InRelease" },
        { "id": "riken", "name": "RIKEN (APAC)", "regions": ["apac", "jp"], "base_url": "https://ftp.riken.jp/Linux/ubuntu", "probe_path": "dists/noble/InRelease" },
        { "id": "tuna", "name": "Tsinghua TUNA (CN)", "regions": ["cn"], "base_url": "https://mirrors.tuna.tsinghua.edu.cn/ubuntu", "probe_path": "dists/noble/InRelease" },
        { "id": "ustc", "name": "USTC (CN)", "regions": ["cn"], "base_url": "https://mirrors.ustc.edu.cn/ubuntu", "probe_path": "dists/noble/InRelease" }
      ]
    },
    "flathub_global": {
      "pkg_mirrors": [
        { "id": "official", "name": "Flathub Official (Fastly CDN)", "regions": ["global", "na", "eu", "apac", "jp", "kr"], "base_url": "https://dl.flathub.org/repo", "probe_path": "summary.idx" },
        { "id": "sjtu", "name": "SJTU Mirror (CN)", "regions": ["cn"], "base_url": "https://mirror.sjtu.edu.cn/flathub", "probe_path": "summary.idx" },
        { "id": "ustc", "name": "USTC Mirror (CN)", "regions": ["cn"], "base_url": "https://mirrors.ustc.edu.cn/flathub", "probe_path": "summary.idx" }
      ]
    }
  },
  "curated_presets": [
    {
      "id": "everyday",
      "name_i18n": { "en": "Everyday Essentials", "zh-CN": "日常办公影音" },
      "regions": ["*"],
      "curated_ids": ["chrome"],
      "flatpak_ids": ["org.videolan.VLC", "org.libreoffice.LibreOffice", "com.bitwarden.desktop"]
    },
    {
      "id": "gaming",
      "name_i18n": { "en": "PC Gaming Ready", "zh-CN": "PC 游戏开箱套装" },
      "regions": ["*"],
      "enables_gaming_ready": true,
      "curated_ids": ["steam"],
      "flatpak_ids": ["com.discordapp.Discord", "com.heroicgameslauncher.hgl", "com.obsproject.Studio"]
    },
    {
      "id": "cn_daily",
      "name_i18n": { "en": "China Daily Pack", "zh-CN": "国内日常刚需" },
      "regions": ["cn"],
      "curated_ids": ["wechat", "qq", "wps-office"],
      "flatpak_ids": []
    }
  ],
  "curated_apps": [
    {
      "id": "chrome",
      "name": "Google Chrome",
      "category": "browser",
      "regions": ["*"],
      "description_i18n": { "en": "Popular web browser by Google", "zh-CN": "Google 官方网页浏览器" },
      "installers": {
        "ubuntu": { "kind": "direct_deb", "url": "https://dl.google.com/linux/direct/google-chrome-stable_current_amd64.deb", "sha256": null },
        "fedora": { "kind": "direct_rpm", "url": "https://dl.google.com/linux/direct/google-chrome-stable_current_x86_64.rpm", "sha256": null }
      }
    },
    {
      "id": "steam",
      "name": "Steam",
      "category": "gaming",
      "regions": ["*"],
      "description_i18n": { "en": "PC gaming platform with Proton support", "zh-CN": "支持 Proton 的 PC 游戏平台" },
      "installers": {
        "ubuntu": { "kind": "apt_pkg", "packages": ["steam-installer"] },
        "fedora": { "kind": "dnf_rpmfusion_nonfree", "packages": ["steam"] }
      }
    },
    {
      "id": "vscode",
      "name": "Visual Studio Code",
      "category": "developer",
      "regions": ["*"],
      "description_i18n": { "en": "Lightweight code editor by Microsoft", "zh-CN": "微软开源代码编辑器" },
      "installers": {
        "ubuntu": { "kind": "direct_deb", "url": "https://code.visualstudio.com/sha/download?build=stable&os=linux-deb-x64", "sha256": null },
        "fedora": { "kind": "direct_rpm", "url": "https://code.visualstudio.com/sha/download?build=stable&os=linux-rpm-x64", "sha256": null }
      }
    },
    {
      "id": "wechat",
      "name": "WeChat (Linux Native)",
      "category": "communication",
      "regions": ["cn"],
      "description_i18n": { "en": "Official native Linux client for WeChat", "zh-CN": "腾讯官方原生 Linux 桌面客户端" },
      "installers": {
        "ubuntu": { "kind": "direct_deb", "url": "https://dldir1v6.qq.com/weixin/Universal/Linux/WeChatLinux_x86_64.deb", "sha256": null },
        "fedora": { "kind": "direct_rpm", "url": "https://dldir1v6.qq.com/weixin/Universal/Linux/WeChatLinux_x86_64.rpm", "sha256": null }
      }
    }
  ]
}
```

### 目录更新与安全规则
- **按区域筛选探测**：测速器优先并发探测匹配当前大区（`na` / `eu` / `apac` / `cn`）的镜像 + `global` 官方源，避免海外用户白白探测中国镜像、也避免中国用户卡在海外慢节点。
- **官方哈希强绑定**：ISO 下载走测速最快的任意镜像站，但 SHA256 必须来自签名过的 `catalog.v1.json` 或官方 `SHA256SUMS`。
- **每日巡检 CI**：GitHub Actions 定时校验 `curated_apps` 直链与各区域镜像活性，异常自动告警。

---

## 3. 测速报告：`MirrorSpeedReport`

```json
{
  "pool_id": "ubuntu_global",
  "detected_region": "na",
  "tested_at": "2026-12-10T11:05:12Z",
  "results": [
    {
      "mirror_id": "mit",
      "base_url": "https://mirrors.mit.edu/ubuntu",
      "reachable": true,
      "ttfb_ms": 28,
      "throughput_kbps": 32400,
      "score": 98.1
    },
    {
      "mirror_id": "official",
      "base_url": "https://archive.ubuntu.com/ubuntu",
      "reachable": true,
      "ttfb_ms": 84,
      "throughput_kbps": 16800,
      "score": 87.5
    }
  ],
  "ordered_fallback_urls": [
    "https://mirrors.mit.edu/ubuntu",
    "https://archive.ubuntu.com/ubuntu"
  ]
}
```

---

## 4. 适配器输出契约：`GeneratedPayload`

`DistroAdapter::generate(&UserIntent, &DistroSpec)` 的统一输出模型，将发行版差异完全隔离在 `gfl-adapter` 内部：

```rust
pub struct GeneratedPayload {
    /// U 盘卷标（默认 "GOFORLINUX"，<= 11 字符全大写 ASCII）
    pub volume_label: String,
    /// 要写入 U 盘 / 配置区的相对路径文件（如 /gfl/seed/user-data, /gfl/ks-safe.cfg, /gfl/scripts/...）
    pub overlay_files: Vec<OverlayFile>,
    /// 覆盖或注入的 GRUB 菜单配置（强制简洁英文文案，避免 UEFI 字库乱码）
    pub grub_cfg_path: String,
    pub grub_cfg_content: String,
    /// 虚拟机轻量测试种子 ISO（CIDATA / OEMDRV）文件集
    pub vm_seed_label: String,
    pub vm_seed_files: Vec<OverlayFile>,
    /// Ventoy 自动注入插件映射路径
    pub ventoy_auto_install_path: String,
}
```
