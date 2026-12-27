# GoForLinux — 核心数据契约（Schemas · v2 Clean Core）

> 本文档与 `crates/gfl-schema` 及 `apps/desktop/web/src/types/gfl.ts` 保持 1:1 严格对齐。`UserIntent` 及其子结构体启用 `#[serde(deny_unknown_fields)]`；可分享配方 `GflRecipe` 在 Rust 与 TypeScript 双端均采用敏感/破坏性字段黑名单（`FORBIDDEN_RECIPE_KEYS`），严禁夹带凭据或清盘开关并前向兼容新增字段。

## 1. 用户配置意图：`UserIntent` (`schema_version = 1`)

```json
{
  "schema_version": 1,
  "target": {
    "distro_id": "ubuntu-26.04-lts-desktop",
    "safety_mode": "interactive_storage",
    "include_live_entry": true
  },
  "identity": {
    "display_name": "Alex Morgan",
    "username": "alex",
    "password_sha512": "$y$j9T$...",
    "hostname": "alex-linux-pc",
    "auto_login": false,
    "ssh_authorized_keys": [
      "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIG4rT3vTt99Ox5kndS4HmgTrKBT8SKzhK4rhGkEVGlCI alex@laptop"
    ],
    "enable_ssh_server": false,
    "git_name": "Alex Morgan",
    "git_email": "alex@example.com"
  },
  "localization": {
    "locale": "zh_CN.UTF-8",
    "timezone": "Asia/Shanghai",
    "keyboard_layout": "us",
    "keyboard_variant": null,
    "region_profile": "cn"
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
    "flathub": []
  },
  "experience": {
    "ime_preset": "pinyin",
    "shuangpin_schema": "xiaohe",
    "cjk_font_tuning": true,
    "auto_gpu_driver": true,
    "multimedia_codecs": true,
    "gaming_ready": false,
    "desktop_layout": "windows",
    "color_scheme": "dark",
    "accent_color": "blue",
    "wallpaper_preset": "simple_raccoon",
    "night_light": false,
    "default_browser": "auto",
    "show_battery_percentage": true,
    "clock_format": "h24",
    "touchpad_tap_to_click": true,
    "touchpad_natural_scroll": true,
    "caps_lock_remap": "ctrl",
    "text_scale": "standard",
    "user_shell": "zsh",
    "terminal_font": "jetbrains_mono",
    "terminal_palette": "tokyo_night",
    "dualboot_default_os": "ubuntu",
    "zero_snap_experience": true,
    "dev_toolchain": true,
    "container_runtime": "podman_rootless"
  },
  "software": {
    "preset_ids": ["everyday", "cn_daily"],
    "curated_ids": ["vscode"],
    "flatpak_ids": ["org.mozilla.firefox"]
  },
  "output": {
    "mode": "usb_uefi",
    "iso_source": {
      "kind": "download",
      "local_path": null
    },
    "target_disk_id": "PhysicalDrive2",
    "bundle_offline_packages": false
  }
}
```

### 核心校验不变量（`gfl_schema::validation`）

| 字段 | 校验规则 |
| :--- | :--- |
| `target.safety_mode` | `interactive_storage`（默认，仅选盘人工确认）\| `full_wipe_unattended`（全自动单盘守护清盘，禁止与 `auto_login = true` 同用；多内盘主机自动降级回交互选盘） |
| `identity.username` | `^[a-z_][a-z0-9_-]{0,31}$`，拒绝 36 个系统保留账户名 |
| `identity.password_sha512` | 纯 Rust Ubuntu 26.04 原生 `yescrypt`（`$y$j9T$...`，`N=4096, r=32, p=1`，零 C 依赖，跨 MSVC `+crt-static` 与 Ubuntu 26.04 `libxcrypt` 实测兼容；同时兼容既有 `$6$` 哈希）；导出 `intent.redacted.json` 时脱敏为 `<redacted>` |
| `identity.ssh_authorized_keys` | 最多 16 条标准 OpenSSH 公钥（严格算法头 + Base64，禁止 `command=`/`environment=` 选项前缀） |
| `identity.git_name` / `git_email` | 可选本机 Git 署名，严禁控制字符与 INI 注入符号（`[`、`]`、`=`）；**严格隔离于本机，绝不导出至 `#r=` 配方（列入 `FORBIDDEN_RECIPE_KEYS`）**，目标端仅写入用户私有 `~/.gitconfig`（绝不写 `/etc/skel/.gitconfig`） |
| `network.wifi` | `open` \| `wpa_psk` \| `wpa3_sae`；存在 Wi-Fi 或目标代理时**强制 fail-closed 要求登录口令**封装为 `secrets.age`（无口令时拒绝生成明文回退）；统一由 `gfl_schema::nm::render_wifi_nmconnection` 渲染 |
| `network.proxy` | 仅接受 `http://`/`https://`/`socks5://`/`socks5h://`；`apply_to_target = true` 时强检目标可路由性（拒绝 `127.0.0.0/8`、`::1`、`169.254.0.0/16`、`localhost`、`host.docker.internal`）；目标端解锁自动将 `socks5://` 升级为 `socks5h://` 防 DNS 泄露，APT 采用 `apt_auth.conf(5)` 分离（`0644 apt.conf.d` + `0600 _apt:root auth.conf.d`），含凭据环境仅写入用户私有 `0600 ~/.config/environment.d/`；`no_proxy` 限 `<= 1024B` 字符白名单 |
| `mirrors.*` | `flathub` 强制 `https://`；全部镜像地址拒绝回环/链路本地/元数据 IP |
| `experience.zero_snap_experience` | `bool`（默认 `true`）：开启 Ubuntu 26.04 LTS Clean Flatpak 6 重零 Snap 体验护栏 |
| `experience.desktop_layout` | `"ubuntu"` \| `"windows"` \| `"macos"`（原生 `ubuntu-dock` + 窗口按钮位置，零第三方扩展） |
| `experience.color_scheme` / `accent_color` / `wallpaper_preset` | GNOME 50 原生 `light`/`dark` + 10 原生强调色（1:1 同步预装 `Yaru-*` 主题）+ 6 组 Ubuntu 26.04 内置浅/深双色壁纸（USB 零额外体积、Stage-1 离线即刻生效、100% `#r=` 可分享） |
| `experience.ime_preset` / `shuangpin_schema` | `none` \| `pinyin`（支持全拼与 6 种原生 `ibus-libpinyin` 双拼方案）\| `rime`（官方 `ibus-rime` + `rime-data-luna-pinyin`）\| `mozc` \| `hangul` |
| `experience.user_shell` / `terminal_font` / `terminal_palette` | `bash`/`zsh`/`fish`（先验包后切换；`fish` 仅设 Ptyxis 自定义命令保留 `/bin/bash` 登录 Shell防破坏 GDM）、`system`/`jetbrains_mono`/`cascadia_code`（装包后才写 dconf）、8 组 Ptyxis 50.1 内置配色方案 |
| `experience.dualboot_default_os` | `"ubuntu"` \| `"windows"` \| `"saved"`（类型化枚举，`windows` 仅在真实探测到 `osprober-efi-*` 条目后通过 `grub-set-default` 设置） |
| `experience.container_runtime` | `"none"` \| `"podman_rootless"` \| `"docker"` |
| `experience.togo_nvidia_open` | `bool`（默认 `false`，仅 `linux_to_go` 模式生效）：可选预装 Canonical 预签名 `linux-modules-nvidia-595-open-generic` + `nvidia-driver-595-open`（RTX 20+ / GTX 16+，零 DKMS/MOK，原生兼容 Secure Boot；开启后老款 GTX 10/900 回落基础显示模式） |
| `output.mode` | `usb_uefi`（GPT 3-Partition 装机盘）\| `linux_to_go`（GPT 4-Partition 零黄金镜像便携式随身 Ubuntu SSD，`>= 64 GiB`）\| `raw_iso_pass_through`（Tier-2 任意 ISO 直刷）\| `virtual_usb_image`（虚拟盘）\| `vm_seed`（`CIDATA` 种子 ISO） |
| `output.togo_shared_exfat_gib` | `u16`（默认 `8`，范围 `1..=512`）：`linux_to_go` 模式下 `P3 (GFL_VAULT)` 跨系统 exFAT 共享分区目标容量（GiB），写盘规划器自动钳制确保 `P4` 至少保留 `40 GiB` |

## 2. 零明文凭据保险库：`GFLSEC01`（`gfl_schema::secrets_vault`）

只要目标端存在敏感凭据（Wi-Fi 或 `apply_to_target = true` 的代理），生成流程**强制要求**提供用户登录口令（桌面端通过 `BuildRequest.secrets_passphrase`，CLI 通过 `--secrets-passphrase-file` 或 `GFL_SECRETS_PASSPHRASE`），使用纯 Rust AEAD 封装写入 `P1` 载荷 `/var/lib/gfl/staging/secrets.age`（`0600`），同时**从 `CIDATA` 彻底省略明文 `plan-secrets.json` 与 `goforlinux-wifi.nmconnection`**（缺失口令时 fail-closed 报错拒绝回退明文）：
- **二进制格式（48 字节固定头部作 AAD + 密文 + 16 字节 Poly1305 Tag）**：
  - `0..8`: Magic `b"GFLSEC01"`
  - `8..12`: Argon2id `m_cost`（`65536` = 64 MiB；解析器强制上下界防 DoS）
  - `12..16`: Argon2id `t_cost`（`3`）
  - `16..20`: Argon2id `p_cost`（`1`）
  - `20..36`: 16 字节 CSPRNG Salt
  - `36..48`: 12 字节 ChaCha20-Poly1305 Nonce
  - `48..`: 密文 + 16 字节认证标签
- **内存零化**：密钥、口令与 `TargetPlanSecrets`/`LocalSecrets`/`BuildRequest` 全部实现 `Zeroize` / `Zeroizing<T>`，Linux 目标端 `pam-unlock` 在 `read()` 前即 `mlock` 固定缓冲并持有至 `unseal_secrets` 完成，落盘后即刻覆写粉碎 `secrets.age` 并卸载 PAM 钩子。

## 3. 可分享装机配方：`GflRecipe`（`.gfl.json` / `#r=` / `goforlinux://`）

- 严格无服务端、零凭据：仅携带 `distro_id`、`region_profile`、`experience` 与 `software`；Rust `GflRecipe::parse_json` 与 TypeScript `validateRecipe` 共同递归拦截全树 `FORBIDDEN_RECIPE_KEYS`（身份、密码、口令、Wi-Fi、代理、清盘模式、目标盘及 `togo_nonce`/`togo_disk_guid`/`gpt_seed`/`l2g_seed`）并钳制 `safety_mode = interactive_storage`，Base64URL 解码上限 `16 KiB`。
- 同步支持 `gfl/intent.redacted.json` 导入并剥离本机身份与网络字段。

## 4. 签名目录：`RemoteCatalog`（`catalog/catalog.v1.json`）

- 内置 `TRUSTED_CATALOG_PUBKEYS` 双 Ed25519 公钥轮换环（Release 禁止环境变量覆盖）+ `4 MiB` 体积上限 + `generated_at` 防回滚单调检查 + `expires_at` 防冻结过期检查。
- 发行版元数据包含 `efi_apt`（`component`、`shim_package`、`grub_package`、`archive_gpg_fingerprint`），驱动纯 Rust APT 签名链路动态提取配对 `shimx64.efi`/`mmx64.efi`/`grubx64.efi`；`TargetPlanMeta` 包含 `vault_sha256: BTreeMap<String, String>` 钉死全部离线 `.sqfs` 仓库哈希。
- **五级诚实软件交付契约**：
  1. `OFFLINE_UBUNTU_APT`（Tier-0 `amd64`/`all`：`flatpak`、`gnome-software`、`gnome-software-plugin-flatpak`、`ibus-libpinyin`/`mozc`/`hangul` 等，显式排除 `gnome-software-plugin-snap`）
  2. `OFFLINE_FLATHUB_OSTREE`（经 Flathub OpenPGP 验签的 Flatpak 静态增量对象）
  3. `OFFLINE_GPG_VENDOR_APT`（经官方 Microsoft / Google OpenPGP 公钥验签的第三方 APT 仓：VS Code、Chrome、Edge）
  4. `ONLINE_STAGE2_APT`（需启用 32 位 `i386` 多架构的官方包，如 `steam-installer`，明确标注并在首次登录后由 Stage 2 `gfl-online-finish.service` 联网安装）
  5. `ONLINE_GUIDED`（诚实联网引导安装：微信、QQ、WPS、Discord 等不具备稳定上游 GPG 仓库的商业软件，在首启桌面完成卡片提供可点击官方 `https://` 链接，永不降级跳过验签）

## 5. 宿主硬件预检与刷盘清单契约

- **`HostPreflightReport`（`gfl_platform`）**：包含 `firmware`、`secure_boot`、`gpus`、`intel_rst_vmd_active`、`fast_startup_enabled`、`bitlocker_active`、`wifi_adapters`、`max_internal_unallocated_bytes`、`esp_free_bytes`、`esp_total_bytes`、`internal_disks: Vec<InternalDiskAnchor>`、`host_arch`、`total_ram_bytes`、`cache_free_bytes` 与分级 `advisories`（新增 `LowEspFreeSpace`：`< 40 MiB` 警告 / `< 30 MiB` 阻断；双系统未分配空间门槛 `max(30 GiB, 25 GiB + ceil(2.2 × vault_bytes))`）。
- **`FlashDigestManifest`（`/gfl/flash-manifest.json`）**：记录 `distro_id`、`adapter_id`、`layout`（`gpt3_partition` \| `gpt4_linux_to_go`）、可选 `l2g_disk_guid`、`iso_size_bytes`、`iso_sha256`、`has_offline_cache` 与 P1 / P3 `GFL_VAULT`（FAT32 或 exFAT `.sqfs` 根文件）逐文件预期 SHA-256，供写后 4K 对齐绕页缓存回读校验核对。
- **Linux To Go 确定性单一事实源（`gfl_schema::l2g::L2gGptIds`）**：由每次制盘生成的 128-bit CSPRNG `gpt_seed` 统一派生 `disk_guid`、`p1..p4` PARTUUID 与 `root_fs_uuid`，由 `gfl-adapter`（Stage-0 `grub.cfg` / `plan-meta.json` / `l2g-nonce.json` / `l2g-bootstrap.json`）与 `gfl-usb`（`gpt::write_gpt`）共同消费，确保盘上 GPT 头与内核命令行钉死值 100% 一致且多块便携盘互不冲突；`plan-meta.json`（`0644`）绝不存放用户密码哈希（`$y$` 仅保留于 `P1:/gfl/l2g-bootstrap.json` 并随 `umask=0077` 挂载于 `/boot/efi`）。
