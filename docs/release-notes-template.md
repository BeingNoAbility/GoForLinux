# GoForLinux GitHub Release Notes Template

> Use this template when publishing or editing GitHub Releases:
> - Keep **English** and **简体中文** strictly separated (never mix both languages in the same sentence, heading, or table).
> - Describe what problem the release solves for everyday users in one plain sentence (no internal jargon); link technical details to the GitHub compare or commit URL.
> - Link every filename in the table directly to `https://github.com/BeingNoAbility/GoForLinux/releases/download/<tag>/<file>`.

---

```markdown
[English](#english) | [简体中文](#简体中文)

## English

### What's New
- <One plain-language sentence describing what this release solves for users.>
- Full technical changes: [compare <prev_tag>...<tag>](https://github.com/BeingNoAbility/GoForLinux/compare/<prev_tag>...<tag>)

### Which File Should I Download?

| Operating System | Architecture | File to Download | Notes |
| :--- | :--- | :--- | :--- |
| **Windows 10 / 11** | x64 (Intel / AMD) | [`GoForLinux-setup-x64.exe`](https://github.com/BeingNoAbility/GoForLinux/releases/download/<tag>/GoForLinux-setup-x64.exe) | **Recommended** — Standard installer |
| **Windows 10 / 11** | x64 (Intel / AMD) | [`GoForLinux-portable-x64.zip`](https://github.com/BeingNoAbility/GoForLinux/releases/download/<tag>/GoForLinux-portable-x64.zip) | Portable — Extract all files and open `GoForLinux-portable-x64.exe` |
| **Windows 10 / 11** | x64 (Intel / AMD) | [`GoForLinux-x64.msi`](https://github.com/BeingNoAbility/GoForLinux/releases/download/<tag>/GoForLinux-x64.msi) | Enterprise MSI installer |
| **macOS** | Apple Silicon (M1–M4 / arm64) | [`GoForLinux-macos-arm64.dmg`](https://github.com/BeingNoAbility/GoForLinux/releases/download/<tag>/GoForLinux-macos-arm64.dmg) | **Recommended** — Drag into Applications |
| **macOS** | Apple Silicon (M1–M4 / arm64) | [`GoForLinux-macos-arm64.app.tar.gz`](https://github.com/BeingNoAbility/GoForLinux/releases/download/<tag>/GoForLinux-macos-arm64.app.tar.gz) | Portable `.app` archive |
| **Linux (Ubuntu / Debian / Mint)** | x86_64 (amd64) | [`GoForLinux-linux-amd64.deb`](https://github.com/BeingNoAbility/GoForLinux/releases/download/<tag>/GoForLinux-linux-amd64.deb) | **Recommended** — `sudo apt install ./GoForLinux-linux-amd64.deb` |
| **Linux (Fedora / openSUSE)** | x86_64 | [`GoForLinux-linux-x86_64.rpm`](https://github.com/BeingNoAbility/GoForLinux/releases/download/<tag>/GoForLinux-linux-x86_64.rpm) | `sudo dnf install ./GoForLinux-linux-x86_64.rpm` |
| **Linux (Other distros)** | x86_64 | [`GoForLinux-portable-linux-x86_64.tar.gz`](https://github.com/BeingNoAbility/GoForLinux/releases/download/<tag>/GoForLinux-portable-linux-x86_64.tar.gz) | Portable — Extract and run `./GoForLinux-portable-linux-x86_64` |
| **Command Line (CLI)** | Windows / macOS / Linux | [`gfl.exe`](https://github.com/BeingNoAbility/GoForLinux/releases/download/<tag>/gfl.exe) / [`gfl-macos-arm64`](https://github.com/BeingNoAbility/GoForLinux/releases/download/<tag>/gfl-macos-arm64) / [`gfl-linux-x86_64`](https://github.com/BeingNoAbility/GoForLinux/releases/download/<tag>/gfl-linux-x86_64) | Terminal tool for scripts and automation |

> **First-Run Tips**
> - **Windows**: If SmartScreen prompts on an unsigned community build, verify the checksum in [`SHA256SUMS.txt`](https://github.com/BeingNoAbility/GoForLinux/releases/download/<tag>/SHA256SUMS.txt) and click **More info -> Run anyway**.
> - **macOS**: If Gatekeeper prompts on first launch, run `xattr -cr /Applications/GoForLinux.app` in Terminal or allow it in **System Settings -> Privacy & Security**.
> - **Web Studio**: Preview desktop styles and build shareable links online at [beingnoability.github.io/GoForLinux](https://beingnoability.github.io/GoForLinux/).

---

## 简体中文

### 本版更新
- <面向普通用户的一句话说明本版本解决了什么问题，不写技术细节。>
- 技术细节与完整改动见：[对比 <prev_tag>...<tag> 提交记录](https://github.com/BeingNoAbility/GoForLinux/compare/<prev_tag>...<tag>)

### 下载哪一个文件？

| 操作系统 | 芯片架构 | 下载文件 | 说明 |
| :--- | :--- | :--- | :--- |
| **Windows 10 / 11** | x64（常见 Intel / AMD 电脑） | [`GoForLinux-setup-x64.exe`](https://github.com/BeingNoAbility/GoForLinux/releases/download/<tag>/GoForLinux-setup-x64.exe) | **推荐** — 标准安装版，双击安装即可 |
| **Windows 10 / 11** | x64（常见 Intel / AMD 电脑） | [`GoForLinux-portable-x64.zip`](https://github.com/BeingNoAbility/GoForLinux/releases/download/<tag>/GoForLinux-portable-x64.zip) | 免安装便携版，请完整解压后双击 `GoForLinux-portable-x64.exe` |
| **Windows 10 / 11** | x64（常见 Intel / AMD 电脑） | [`GoForLinux-x64.msi`](https://github.com/BeingNoAbility/GoForLinux/releases/download/<tag>/GoForLinux-x64.msi) | 企业与机房部署 MSI 安装包 |
| **macOS** | Apple Silicon（M1–M4 芯片） | [`GoForLinux-macos-arm64.dmg`](https://github.com/BeingNoAbility/GoForLinux/releases/download/<tag>/GoForLinux-macos-arm64.dmg) | **推荐** — 打开后拖入「应用程序」即可 |
| **macOS** | Apple Silicon（M1–M4 芯片） | [`GoForLinux-macos-arm64.app.tar.gz`](https://github.com/BeingNoAbility/GoForLinux/releases/download/<tag>/GoForLinux-macos-arm64.app.tar.gz) | 便携应用压缩包 |
| **Linux（Ubuntu / Debian / Mint）** | x86_64（amd64） | [`GoForLinux-linux-amd64.deb`](https://github.com/BeingNoAbility/GoForLinux/releases/download/<tag>/GoForLinux-linux-amd64.deb) | **推荐** — 执行 `sudo apt install ./GoForLinux-linux-amd64.deb` |
| **Linux（Fedora / openSUSE）** | x86_64 | [`GoForLinux-linux-x86_64.rpm`](https://github.com/BeingNoAbility/GoForLinux/releases/download/<tag>/GoForLinux-linux-x86_64.rpm) | 执行 `sudo dnf install ./GoForLinux-linux-x86_64.rpm` |
| **Linux（其他发行版）** | x86_64 | [`GoForLinux-portable-linux-x86_64.tar.gz`](https://github.com/BeingNoAbility/GoForLinux/releases/download/<tag>/GoForLinux-portable-linux-x86_64.tar.gz) | 免安装便携版，解压后运行 `./GoForLinux-portable-linux-x86_64` |
| **命令行工具（CLI）** | Windows / macOS / Linux | [`gfl.exe`](https://github.com/BeingNoAbility/GoForLinux/releases/download/<tag>/gfl.exe) / [`gfl-macos-arm64`](https://github.com/BeingNoAbility/GoForLinux/releases/download/<tag>/gfl-macos-arm64) / [`gfl-linux-x86_64`](https://github.com/BeingNoAbility/GoForLinux/releases/download/<tag>/gfl-linux-x86_64) | 终端命令行版本，适合脚本与自动化部署 |

> **首次打开提示**
> - **Windows**：社区未签名构建首次运行若弹出 SmartScreen 提示，可先核对 [`SHA256SUMS.txt`](https://github.com/BeingNoAbility/GoForLinux/releases/download/<tag>/SHA256SUMS.txt)，再点击 **更多信息 -> 仍要运行**。
> - **macOS**：首次打开如遇安全提示，请在终端执行一次 `xattr -cr /Applications/GoForLinux.app`，或在 **系统设置 -> 隐私与安全性** 中点击 **仍要打开**。
> - **在线配方工坊**：无需安装即可在浏览器预览桌面风格并生成分享链接：[beingnoability.github.io/GoForLinux](https://beingnoability.github.io/GoForLinux/)。
```
