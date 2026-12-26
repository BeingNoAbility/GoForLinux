import type { Dictionary } from "./en.ts";

export const zhCN: Dictionary = {
  regionLabel: "下载镜像区域",
  regions: {
    global: "全球通用 (Global)",
    cn: "中国大陆优化 (CN)",
    jp: "日本 (JP)",
    kr: "韩国 (KR)",
  },
  nav: {
    next: "下一步",
    previewConfig: "查看配置",
  },
  workbench: {
    sections: {
      system: "系统与本地化",
      apps: "软件与离线包",
      account: "账号与网络",
      flash: "核对与制作",
    },
    subtitles: {
      tweaksSuffix: "项优化",
      passwordPending: "待设密码",
      webLocalOnly: "在客户端本地设密",
      accountReady: "账号已就绪",
      mirrorDefault: "官方源兜底",
      appsSelected: "已选",
      appsUnit: "款应用",
      appsClean: "纯净原版桌面",
      safeInstall: "安全选盘模式",
      toGoPortable: "随身固态工作站",
      webExportReady: "配方可一键带走",
      wipeArmed: "全盘清空已开启",
    },
    status: {
      readyToBuild: "核心配置已就绪",
      webWorkshopReady:
        "装机配方已就绪 — 可一键复制链接发电脑，或下载客户端直刷 U 盘",
      pendingItems: "项待补充",
      errorItems: "项需修正",
      buildingLocked: "正在制作启动介质 — 配置面板已临时设为只读保护",
      webGoToExport: "带走配方去电脑刷盘",
      prevSection: "上一项",
      nextSection: "继续下一项",
      hardwareOk: "本机 UEFI 预检通过",
      hardwareIssues: "项硬件提示",
      webWorkshopSidebarBadge: "在线配方工坊",
      resetPrefsTitle: "重置本地保存的装机偏好设置",
      collapseSidebar: "收起侧边栏 (Ctrl+\\)",
      expandSidebar: "展开侧边栏 (Ctrl+\\)",
      openNavMenu: "打开导航侧栏",
      closeNavMenu: "收起导航侧栏",
    },
  },
  accountExtras: {
    sectionTitle: "本机账号与网络连接",
    sectionSubtitle:
      "设置新系统的管理员账号，并可一键导入 Wi-Fi、选择下载镜像源或配置代理。",
    webPrivacyNotice:
      "网页端用于挑选系统、输入法、下载镜像区域与软件方案；个人用户名、登录密码与 SSH 公钥可在桌面客户端制作启动盘时填写。",
    derivedSummaryLabel: "系统标识",
    passwordHint: "新系统登录与 sudo 提权必填（至少 4 位字符）",
    regionCardTitle: "下载镜像源与网络路线",
    regionSwitchDesc:
      "仅影响下载镜像与软件源，不会改动系统语言、输入法、键盘布局或已选软件。",
    sshKeysLabel: "预置 SSH 登录公钥（可选）",
    sshKeysPlaceholder:
      "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAA... user@workstation（每行一条公钥）",
    sshKeysHint:
      "安装时写入目标用户 ~/.ssh/authorized_keys（不包含在分享配方中）。",
    sshServerToggle:
      "启用 OpenSSH Server 远程连接（填入公钥后将自动禁用密码登录防爆破）",
    sshKeyOnlyBadge: "仅公钥免密加固",
    sshKeyInvalid:
      "请输入合法的单行 OpenSSH 公钥（支持 ssh-ed25519 / ecdsa / ssh-rsa，最多 16 条，禁止附带 command= 选项）",
    nonAsciiUsernameAlertTitle:
      "你的 Linux 登录用户名已自动设为 `linuxuser`",
    nonAsciiUsernameAlertBody:
      "Linux 系统登录账号仅支持英文小写字母。开机登录界面请输入用户名 `linuxuser` 与下方设置的密码（或点击右侧按钮自定义英文用户名）。",
    nonAsciiUsernameCustomizeBtn: "自定义英文用户名",
    useMirrorsToggle:
      "启用区域镜像源加速（自动测速优选 ISO / 软件源 / Flathub 镜像）",
    useMirrorsDesc:
      "关闭后将全程直连官方原版源（Ubuntu / Fedora / Flathub / PyPI 等），不使用任何第三方镜像站。",
    useMirrorsOffSummary: "仅使用官方原版源（已关闭第三方镜像）",
    useMirrorsOffNote:
      "已关闭第三方镜像加速。镜像下载、系统更新、Flatpak 与离线预打包都将直连官方上游服务器。",
    githubMirrorTitle: "GitHub 镜像加速代理（可选 · 仅限 HTTPS）",
    githubMirrorDesc:
      "当直连 GitHub 缓慢或无法拉取 Linux To Go 镜像（.raw.zst / .part00）、目录更新与校验文件时，可配置 HTTPS 镜像前缀加速下载。",
    githubMirrorPlaceholder: "https://gh-proxy.org",
    githubMirrorDirectPreset: "直连 GitHub（默认）",
    githubMirrorInvalid:
      "请输入合法的 HTTPS 镜像前缀地址（禁止携带账号密码、? 参数或 # 锚点，例如 https://gh-proxy.org）",
    githubMirrorTrustBadge:
      "即使经过镜像代理，仍严格执行 Ed25519 Minisign 签名 + SHA-256 校验",
    keyboardLayouts: {
      us: "美式英语 (US QWERTY)",
      gb: "英式英语 (UK QWERTY)",
      de: "德语 (QWERTZ)",
      fr: "法语 (AZERTY)",
      es: "西班牙语",
      br: "巴西葡萄牙语 (ABNT2)",
      jp: "日语 (JIS)",
      kr: "韩语 (2-Set)",
    },
  },
  networkExtras: {
    sectionTitle: "预置 Wi-Fi 自动联网、多源测速与代理",
    sectionSubtitle:
      "本页均为可选项。预置 Wi-Fi 可让新系统在安装阶段与首次进桌面前自动连网装齐显卡驱动和软件。",
    mirrorPoolPreviewBadge: "区域优选源池",
  },
  bundleExtras: {
    stateAll: "已全选",
    statePartial: "已自定义",
    stateNonePrefix: "含",
    stateNoneSuffix: "款",
    gamingEnvChip: "系统游戏环境 (32位 Vulkan / GameMode / MangoHud)",
    preservedNotice: "已为你保留其他套装或手动勾选也在使用的软件：",
    libraryTitle: "统一装机软件库",
    librarySubtitle:
      "直接在上方套装内点掉不需要的单个软件，或在下方按分类/搜索增删，全局自动去重并实时同步勾选状态。",
    nativeSteamTip:
      "玩家提示：建议优先勾选标记为「官方直装包」的原生 Steam（而非 Flathub 沙箱版），可获得更完整的独显驱动、GameMode、手柄 udev 与多硬盘挂载兼容性。",
    manageQueue: "管理已选",
    collapseQueue: "收起清单",
    clearAll: "清空已选",
    sourceNative: "官方直装包",
    sourceFlatpak: "Flathub",
    categories: {
      all: "全部精选",
      browser: "浏览器",
      social_office: "社交与办公",
      media: "影音播放",
      gaming: "游戏与平台",
      dev_creator: "开发与创作",
    },
  },
  flashExtras: {
    readinessFixAction: "点击前往补充 →",
    readinessPass: "全部必填配置与目标输出介质均已就绪",
    readinessMsgs: {
      displayNamePending: "尚未填写 Linux 管理员姓名与登录密码",
      passwordPending: "尚未设置 Linux 管理员登录密码",
      passwordConfirmPending: "请再次输入以确认管理员登录密码",
      usbTargetMissing: "尚未选择目标 U 盘 / 移动固态硬盘（请插入设备或切换输出模式）",
      outputPathMissing: "尚未填写导出镜像或目录路径",
      localIsoMissing: "尚未选择本地官方 Linux ISO 镜像文件",
      localIsoLayoutInvalid: "本地 ISO 未通过 UEFI x86_64 引导结构校验",
      localIsoChecksumMismatch: "本地 ISO 的 SHA-256 哈希与官方发布版本不一致",
      usbDiskTooSmall:
        "所选 U 盘容量不足以写入当前系统镜像（请使用 16 GB 及以上的 U 盘）",
      togoDiskTooSmall:
        "Linux To Go 随身工作站要求容量 >= 32 GB 的 USB 3.2 固态 U 盘或 NVMe 移动固态硬盘",
      togoSpeedTooSlow:
        "所选 U 盘未达到 Linux To Go 5.0 MB/s 4K 随机写性能红线，已自动拦截防卡死",
      localToGoImageMissing:
        "请选择本地 Linux To Go 黄金镜像文件（支持 .raw.zst / .part00 分卷 / .img.zst / .raw）",
      localToGoImageInvalidExt:
        "请选择合法的 .raw.zst、.raw.zst.part00、.img.zst、.raw 或 .img 随身系统镜像",
    },
    vmSeedModeNote:
      "虚拟机无人值守 Seed ISO 仅生成约 1 MiB 的自动配置光盘（CIDATA / OEMDRV）。在 QEMU / VMware / VirtualBox / Proxmox 中将其作为第二光驱与官方原版 ISO 一起挂载即可。",
    armingSafeBadge: "安全守护中",
    armingSafeSummary:
      "安全预配置模式：自动配好语言、账号、网络、驱动与所选软件，安装时停在磁盘选择页由你确认目标分区。",
    armingUnlockBtn: "切换全自动清盘…",
    armingArmedBadge: "全盘清空已开启",
    armingArmedSummary:
      "启动菜单已启用 ERASES ENTIRE DISK 全自动清盘项（单内置硬盘直接清空重装，多硬盘自动退回手动选盘保护副盘），已强制关闭免密登录。",
    armingDisarmBtn: "拨回安全选盘模式",
    startFlashArmed: "制作全自动清盘介质 (ERASES DISK)",
    topologyTitle: "自适应 UEFI 分区物理拓扑蓝图",
    topologyEsp: "ESP · FAT32 (微软签名 Secure Boot + gfl/)",
    topologyIso: "ISO9660 系统载荷",
    topologySingle: "单分区 UEFI FAT32 (签名引导 + 系统 + gfl/)",
    topologyCache: "GFLCACHE · FAT32 (离线 Flatpak 与直装包仓库)",
    topologyFree: "剩余空间（日后可一键恢复完整 exFAT 容量）",
    bundleOfflineTitle:
      "预下载所选软件与 Flatpak 离线包至 U 盘（GFLCACHE 零等待秒装）",
    bundleOfflineDesc:
      "可选（推荐 32 GB 以上 U 盘开启）：制盘时提前拉取并校验 Flatpak 与官方 DEB/RPM 离线包写入 U 盘，安装时 100% 离线直装；16 GB U 盘建议保持关闭（系统安装或首次启动时自动联网安装）。",
    bundleOfflineBadge: "可选 · 推荐 32 GB+ U 盘",
    stages: {
      payload: "生成载荷",
      download: "镜像与离线包",
      verify: "SHA-256 校验",
      partition: "GPT 分区",
      write: "写入同步",
    },
    eventLogToggle: "详细进度日志",
    nvidiaAffinity: "本机 NVIDIA 独显免关 Secure Boot 开箱直驱",
    bazziteNvidiaAffinity:
      "镜像已内置 NVIDIA RTX 独显驱动与 Steam，进桌面零编译等待",
    wireframeBottomDock: "底部任务栏",
    wireframeSideDock: "原生侧边栏",
    fedoraNvidiaTitle:
      "提示：Fedora KDE 在开启 Secure Boot 时使用 NVIDIA 独显需注册一次 MOK 密钥",
    fedoraNvidiaDetail:
      "Fedora 采用本地编译 NVIDIA 内核模块 (akmod-nvidia)，开启主板 Secure Boot 时首次开机默认使用开源驱动并在桌面生成一键 MOK 密钥注册向导。如果你希望开机免编译即享 NVIDIA 独显驱动，建议一键切换至 Ubuntu 26.04 LTS 或 Bazzite NVIDIA RTX。",
    enterpriseWifiPrefix: "检测到当前连接为 802.1X 校园网 / 企业级 Wi-Fi",
    enterpriseWifiDetail:
      "校园网/企业网（如 eduroam、PEAP 学号工号认证）采用独立账号证书认证而非单一路由器密码，无法按家庭 WPA 密码直接导出。建议安装期间开启手机热点、USB 共享网络或插网线，进入 Linux 桌面后再点击右上角 Wi-Fi 登录校园网账号。",
    isoCacheHit: "本地已缓存官方原版镜像 — 免重复下载秒级直写",
    isoCachePartial: "本地已有未完成下载分片 — 将自动断点续传",
    isoCacheClear: "清理缓存",
    ventoyDetectedTitle: "已自动识别 Ventoy 启动盘",
    ventoyRescanBtn: "扫描 Ventoy 盘",
    ventoyMatchedIso: "已自动匹配盘内镜像路径：",
    ventoyNoIsoFound: "当前 Ventoy 盘内尚未发现该发行版的官方 ISO 镜像。",
    ventoyCopyIsoLabel:
      "同时将校验通过的官方原版 ISO 自动下载/拷入此 Ventoy U 盘",
    usbEraseModalTitle: "确认清空并写入所选物理 U 盘？",
    usbEraseModalBody:
      "所选 U 盘上的现有分区与文件将被清空，并写入预配置好的 UEFI 启动系统。请确认已备份该 U 盘中的重要数据。",
    usbEraseConfirmBtn: "确认清空 U 盘并开始制作",
    cancelBuildBtn: "取消任务",
    cancellingBuildBtn: "正在取消…",
    rawWriteLockHint: "正在写入底层分区扇区 — 请勿拔出 U 盘",
    openDiskMgmtBtn: "打开 Windows 磁盘管理 (diskmgmt.msc)",
    openPowerCfgBtn: "打开电源选项 (powercfg.cpl) 关快速启动",
    antiFormatTitle:
      "重要提醒：若 Windows 弹出“使用驱动器中的光盘之前需要将其格式化”，请务必点击【取消】！",
    antiFormatBody:
      "Windows 资源管理器无法直接识别 Linux 的 ISO 9660 / Btrfs 系统分区，因此可能误报“需要格式化”。一旦点击格式化将直接毁掉刚做好的系统盘，直接点取消或忽略即可！",
    shiftRestartTip:
      "免狂按热键技巧：在 Windows 开始菜单按住 Shift 键点击【重启】 -> 选择【使用设备 (Use a device)】 -> 选中 EFI USB Device 即可直达启动菜单。",
    cheatSheetTitle:
      "重启装机离线小抄卡（建议手机拍照或微信/相机扫码留存）",
    cheatSheetSubtitle:
      "重启前可用手机相机扫码或拍照留存，进 BIOS 与磁盘选择界面时随时对照。",
    cheatSheetAccountLabel: "预置管理员账号",
    cheatSheetBootKeyLabel: "本机启动菜单键",
    cheatSheetEntryLabel: "GRUB 首选菜单项",
    cheatSheetDiskTipLabel: "双系统选盘原词提示",
    webHandoffTitle: "你的专属装机配方已配齐 — 一键带到电脑制作启动盘",
    webHandoffBody:
      "选择以下任意方式，将当前配好的系统与软件方案导入桌面客户端或命令行制作启动介质：",
    webCopiedAndDownloading: "配方已复制！正在开始下载…",
    webMobileCopyLinkBtn: "一键复制装机配方链接（发到电脑打开）",
    webMobileCopiedLink: "已复制链接！请发送到电脑浏览器打开",
    ventoyCoexistHint:
      "多配方共存菜单：按用户名/主机名生成独立模板（gfl/ventoy/<发行版>--<账号>），默认追加至 Ventoy 启动菜单，同一份官方 ISO 可并存多套不同装机配方。",
    ventoyExistingCountPrefix: "当前 ISO 已登记自动安装配方数：",
    ventoyReplaceLabel: "覆盖该 ISO 已有的自动安装配方（不勾选则并存追加）",
    ventoyArchiveIsoTip:
      "勾选自动拷入官方 ISO 时，默认归档至 Ventoy U 盘标准的 /ISO/ 目录保持根目录整洁。",
    nativeSteamRecommendedBadge: "共享 NTFS 游戏盘推荐",
    webDownloadGuideNote:
      "打开 GoForLinux 桌面客户端后，直接在欢迎页底部或顶栏点击「导入配方」（或直接点上方“已装客户端？直接唤起”）即可一秒导入当前配置。",
    linuxToGo: {
      panelTitle: "Linux To Go 随身固态工作站",
      panelSubtitle:
        "将完整的持久化 Linux 桌面直接写入高速 USB 3.2 固态 U 盘或 NVMe 移动固态硬盘（PSSD），插上任意 x86_64 电脑即可从 UEFI 启动菜单开机使用，日常文件与软件随盘保存。",
      ironLaw1Title: "1. 高速固态准入与闪存寿命优化",
      ironLaw1Desc:
        "要求容量 >= 32 GB 且 4K 随机写入 >= 5.0 MB/s，避免慢速普通 U 盘运行完整桌面卡顿；默认启用 Btrfs 透明压缩与 zram 内存交换降低闪存写入量。",
      ironLaw2Title: "2. 预装系统镜像一步直刷与独立引导",
      ironLaw2Desc:
        "流式写入预装好的 .raw.zst 系统镜像并自动对齐 GPT 分区表，采用标准 /EFI/BOOT/BOOTX64.EFI 可移动设备引导路径，不影响电脑原有系统引导。",
      ironLaw3Title: "3. 首次启动自动满盘扩容与软件导入",
      ironLaw3Desc:
        "首次开机自动将系统根分区扩展至移动固态硬盘全部容量，同步导入账号、语言、Wi-Fi、SSH 公钥与离线软件包，并在完成后清理临时种子分区。",
      ironLaw4Title: "4. 跨电脑显卡自适应与磁盘隔离",
      ironLaw4Desc:
        "内置 AMD、Intel 与 NVIDIA 通用显示驱动，可在不同主机间即插即用；默认不自动挂载宿主电脑内置硬盘，并关闭休眠以避免跨主机唤醒冲突。",
      safetyBypassBadge: "随身完整系统 · 免运行安装器",
      safetyBypassTitle: "Linux To Go 模式下无需设置“内置硬盘安装策略”",
      safetyBypassDesc:
        "“安全手动选盘 vs 全自动清盘”仅适用于往电脑内置硬盘装系统的安装盘；Linux To Go 本身就是装在移动固态硬盘里的完整系统，开机直接进入桌面。",
      imageSourceTitle: "Linux To Go 预装系统镜像来源 (.raw.zst)",
      imageDownload: "自动下载官方 .raw.zst 系统镜像并流式直刷",
      imageLocal:
        "使用本地已下载的 .raw.zst / .raw.zst.part00 分卷 / .img.zst / .raw 系统镜像（选任意分卷自动直刷，免手动合并）",
      browseImage: "选择镜像...",
      inspectImage: "校验镜像",
      inspectingImage: "正在校验...",
      multipartBadge: "个分卷 · 免合并直刷",
      layoutValid: "GPT + UEFI ESP + 根分区结构有效",
      githubMirrorLabel: "GitHub 下载线路：",
      githubMirrorDirect: "直连 GitHub",
      configureGithubMirrorBtn: "配置镜像加速",
      compressedBadge: "下载体积",
      expandedBadge: "首次开机自动扩满整盘",
      capacityBlockedBadge: "< 32 GB 容量不足",
      capacityBlockedDesc:
        "随身系统至少需要 32 GB 容量（推荐使用 128 GB – 1 TB USB 3.2 固态 U 盘或 NVMe 移动固态硬盘）。",
      benchBtn: "运行 1 秒 4K 随机写 SSD 测速",
      benchRetestBtn: "重测 4K 速度",
      benchRunning: "正在实测 4K 写入速度…",
      benchPassBadge: "SSD 测速达标 (>= 5.0 MB/s)",
      benchFailBadge: "写入速度未达标 (< 5.0 MB/s)",
      benchFailExplain:
        "普通 U 盘的 4K 随机写入通常仅 0.05–0.5 MB/s，直接运行完整桌面系统容易出现明显卡顿并加速闪存损耗。请换用 USB 3.2 固态 U 盘或 NVMe 移动固态硬盘（>= 5.0 MB/s），或改选“写入 UEFI 启动 U 盘”安装模式。",
      switchToInstallerBtn: "切换为 UEFI 安装 U 盘模式",
      topologyTitle: "Linux To Go 随身固态盘 GPT 分区结构",
      topologyEfi: "ESP · BOOTX64.EFI",
      topologyRoot: "Btrfs zstd:1 系统根分区 (首启扩满整盘)",
      topologySeed: "GFLSEED (首启配置种子)",
      startToGoBtn: "开始制作 Linux To Go 随身固态盘",
      eraseModalTitle: "确认清空并制作 Linux To Go 随身固态系统？",
      eraseModalBody:
        "所选外置 USB 固态硬盘上的现有分区与文件将被清空，并写入完整的 Linux To Go 随身系统。请确认已备份该移动硬盘中的重要数据。",
    },
    webOsDownload: {
      targetOsLabel: "当前电脑系统：",
      primaryBtn: {
        windows: "复制配方并下载 Windows 客户端 (.exe)",
        macos: "复制配方并下载 macOS 客户端 (.dmg)",
        linux: "复制配方并下载 Linux 客户端 (.deb)",
      },
      topBarBtn: {
        windows: "复制并下载 Windows 版",
        macos: "复制并下载 macOS .dmg",
        linux: "复制并下载 Linux .deb",
      },
      altFormatsLabel: "其他安装包：",
      cliBinaryLabel: "命令行 CLI：",
      trustTipTitle: {
        windows: "Windows SmartScreen 首次运行提示",
        macos: "macOS Gatekeeper 首次运行提示 (Apple Silicon)",
        linux: "Linux 安装包命令行提示 (.deb / .rpm)",
      },
      trustTipBody: {
        windows:
          "若 Windows Defender SmartScreen 弹出“Windows 已保护你的电脑”，点击【更多信息】->【仍要运行】即可；客户端仅在实际写物理 U 盘扇区时按需申请管理员权限。",
        macos:
          "打开 GoForLinux-macos-arm64.dmg 拖入“应用程序”。若 macOS 提示开源未公证应用无法打开，在终端执行一次：xattr -cr /Applications/GoForLinux.app",
        linux:
          "Ubuntu / Debian 终端执行：sudo apt install ./GoForLinux-linux-amd64.deb（Fedora 执行：sudo dnf install ./GoForLinux-linux-x86_64.rpm）。",
      },
    },
    oemQr: {
      brandPickerLabel: "目标电脑品牌（点击即实时切换热键、VMD 解锁提示与二维码）：",
      biosSetupKeyLabel: "进 BIOS 设置键",
      vmdTipLabel: "认不到固态 (Intel VMD) 与 Secure Boot 指引",
    },
    ventoyManager: {
      title: "管理此 Ventoy 盘上已安装的装机配方",
      refreshBtn: "刷新",
      empty: "当前 Ventoy 启动盘的 ventoy/ventoy.json 中尚未登记任何 GoForLinux 自动安装配方。",
      isoPresentBadge: "ISO 就绪",
      isoMissingBadge: "缺对应 ISO",
      removeBtn: "移除配方",
    },
    cacheDrawer: {
      title: "本地镜像与离线软件缓存管理 (ISO / To-Go & GFLCACHE)",
      isoSection: "已缓存系统镜像",
      isoEmpty: "本地暂无已缓存的 ISO 或 Linux To Go 镜像文件。",
      offlineSection: "GFLCACHE 离线直装包与 Flatpak OSTree 仓库",
      offlineDirectUnit: "个直装包",
      offlineOstreeUnit: "个 Flatpak OSTree 对象",
      offlineEmpty: "本地暂无已缓存的离线软件包。",
      clearOfflineBtn: "清空 GFLCACHE",
      clearingBtn: "正在清理…",
    },
  },
  previewExtras: {
    unsetPasswordBanner:
      "提示：尚未填写本地管理员登录密码，下方无人值守清单预览使用 <PASSWORD_NOT_SET_YET> 占位符展示；在桌面客户端开始制作前填写密码即可。",
  },
  recipes: {
    button: "装机配方",
    galleryTitle: "一键套用精选装机方案（套用后仍可自由增删）",
    gallerySubtitle:
      "针对双系统开发、高刷 Steam 游戏、轻薄本办公与高校机房预调了最佳组合，点选即可实时预览。",
    bannerAppsSuffix: "款应用",
    bannerDismiss: "关闭提示",
    modalTitle: "装机配方 — 分享或导入一键装机方案",
    modalSubtitle:
      "装机配方包含所选发行版、区域、桌面优化与软件清单（不包含个人账号、密码与网络凭据），方便分享给朋友或团队一键复用。",
    zeroSecretsBadge: "系统与软件配置清单",
    tabExport: "分享当前配置",
    tabImport: "导入装机配方",
    nameLabel: "配方名称（可选）",
    namePlaceholder: "例如：开发与 Steam 游戏工作站",
    descLabel: "简短说明（可选）",
    descPlaceholder:
      "例如：Ubuntu 26.04 LTS + NVIDIA 驱动 + 拼音输入法 + 常用生产力软件",
    shareCodeLabel: "紧凑分享链接 / 哈希码 (#r=)",
    copyShareLink: "复制 #r= 分享链接",
    copiedShareLink: "已复制到剪贴板！",
    downloadJson: "下载 .gfl.json 配方文件",
    copyJson: "复制 JSON",
    copiedJson: "JSON 已复制！",
    uploadFileBtn: "选择本地 .gfl.json 文件...",
    pasteClipboardBtn: "从剪贴板粘贴配方",
    clipboardEmptyError:
      "剪贴板中未检测到有效的 #r= 分享链接或 .gfl.json 配方内容。",
    importInputLabel: "或在此粘贴 #r=... 分享链接、完整网址或 .gfl.json 内容",
    importPlaceholder:
      '粘贴 #r=eyJzY2hlbWFfdmVyc2lvbiI6MS... 或 { "schema_version": 1, ... }',
    applyBtn: "校验并应用配方",
    applying: "正在校验...",
    importSuccess:
      "装机配方已成功应用！已自动强制启用安全选盘模式，你可随时在侧边栏核对账号、网络与软件清单。",
    jumpToPasswordBtn: "前往设置登录密码 →",
    copyRawCode: "仅复制 #r= 码",
    copiedRawCode: "已复制 #r= 码！",
    copyDeepLink: "复制客户端唤起链接 (goforlinux://)",
    copiedDeepLink: "唤起链接已复制！",
    copyCliCmd: "复制 CLI 命令",
    copiedCliCmd: "CLI 命令已复制！",
    webHubBadge: "在线配方工坊",
    webHubSubtitle:
      "在浏览器中挑选发行版、桌面偏好与常用软件，一键导入桌面客户端制作启动盘。",
    openInDesktopBtn: "已装客户端？直接唤起",
    close: "关闭",
  },
  preflight: {
    firmwareUefi: "UEFI 固件",
    firmwareLegacy: "传统 Legacy BIOS",
    firmwareUnknown: "固件模式未知",
    secureBootOn: "Secure Boot: 已开启",
    secureBootOff: "Secure Boot: 已关闭",
    allClear: "当前电脑未检测到双系统冲突或固件阻碍项。",
    severity: {
      info: "建议",
      warning: "需注意",
      blocker: "严重阻碍",
    },
    switchToPrefix: "一键切换至",
    advisoryCopy: {
      legacy_bios_detected: {
        title: "检测到传统 Legacy BIOS 模式（非 UEFI）",
        detail:
          "UEFI 启动 U 盘需要主板开启 UEFI 引导模式。请在主板 BIOS 中切换至 UEFI 模式，或改选“导出 Ventoy 自动安装配置包”以兼容老主板。",
      },
      intel_rst_vmd_active: {
        title: "检测到 Intel RST / VMD 磁盘控制器处于开启状态",
        detail:
          "Intel RST/VMD 模式下 Linux 安装程序无法识别内置 NVMe 固态硬盘。请先在 Windows 中配置安全模式引导，再进主板 BIOS 将磁盘模式改为 AHCI（或关闭 VMD）。",
      },
      nvidia_secure_boot: {
        title: "检测到 NVIDIA 独显且已开启 UEFI Secure Boot",
        detail:
          "Ubuntu 26.04 LTS 内置微软/Canonical 签名 NVIDIA 驱动模块，无需关闭 Secure Boot 即可开箱驱动独显；Bazzite NVIDIA RTX 已内置 NVIDIA Open 驱动；Fedora KDE 在开启 Secure Boot 时需注册一次 MOK 密钥。",
      },
      fast_startup_enabled: {
        title: "Windows“快速启动”（混合休眠）当前处于开启状态",
        detail:
          "若计划与 Windows 组成双系统，请点击右侧按钮打开“电源选项 -> 选择电源按钮的功能”关闭快速启动（或按住 Shift 点击关机），以免 Windows 锁死共享 NTFS 分区及 Wi-Fi/蓝牙固件。",
      },
      bit_locker_enabled: {
        title: "检测到系统盘已启用 BitLocker 磁盘加密",
        detail:
          "在压缩 Windows 分区安装双系统或调整主板启动顺序前，请务必先将 48 位 BitLocker 恢复密钥备份至微软账号或手机备忘录。",
      },
      unsupported_wifi_chipset: {
        title: "部分无线网卡在安装阶段可能需要手机 USB 共享网络或网线",
        detail:
          "检测到部分无线网卡缺少 Linux 内核自带驱动。建议在安装及首次进桌面时连接网线或开启手机 USB 网络共享，以便自动拉取第三方网卡驱动与所选软件。",
      },
      low_unallocated_disk_space: {
        title: "本机内置硬盘当前未分配空闲空间不足 25 GiB",
        detail:
          "若打算在本机与 Windows 组成双系统，请打开 Windows“磁盘管理 (diskmgmt.msc)”右键 C 盘或 D 盘选择【压缩卷】腾出 50–80 GiB 空间。重要提示：压缩出黑色【未分配 (Unallocated)】空间后到此为止，切勿右键新建简单卷或格式化！（切勿在外部工具强行缩放 BitLocker 加密分区；若为其他电脑制盘可忽略。）",
      },
      low_system_ram: {
        title: "检测到当前电脑物理内存低于 4 GiB",
        detail:
          "现代 GNOME/KDE 桌面与图形安装程序建议至少具备 4–8 GiB 内存。Linux To Go 模式已默认启用 zram 内存压缩；在本机安装期间建议关闭占用内存较大的浏览器标签页。",
      },
      apple_silicon_target_pc_note: {
        title: "Apple Silicon Mac 制盘提示 — 产物用于 x86_64 目标电脑引导",
        detail:
          "当前正在 Apple M 系列 (ARM64) Mac 上运行制盘工具：刷出的 UEFI 安装盘与 Linux To Go 随身固态硬盘供标准 x86_64 PC 台式机/笔记本及 Intel Mac 启动使用（Apple Silicon Mac 不支持直接引导 x86_64 UEFI 外置盘）。",
      },
    },
  },
  usbRestore: {
    button: "恢复完整容量",
    restoring: "正在恢复 U 盘...",
    modalTitle: "确认将 U 盘恢复为完整容量普通移动盘？",
    labelInput: "新卷标名称（仅限字母/数字/_/-，最多 11 位）",
    confirmBtn: "确认清空并恢复完整容量",
    cancelBtn: "取消",
    successTitle: "U 盘已成功恢复为完整容量",
  },
  step1: {
    title: "挑选最适合你的 Linux 发行版与桌面习惯",
    subtitle:
      "原样保留微软签名的官方 UEFI Secure Boot 引导程序；你在这里勾选的所有优化与驱动都会自动为你配好。",
    isoSize: "官方镜像",
    arch: "架构",
    experienceTitle: "开箱即用桌面优化",
    windowsLike: "类 Windows 底部任务栏与点击最小化习惯",
    windowsLikeDesc:
      "自动调整 Ubuntu 桌面停靠栏至屏幕底部（Fedora KDE 与 Bazzite KDE 原生即采用熟悉的底部任务栏与开始菜单）。",
    autoGpu: "自动检测并安装 NVIDIA / AMD 显卡驱动",
    autoGpuDesc:
      "在目标电脑上通过 lspci 识别显卡；若 Fedora 开启了 Secure Boot 则安全跳过未签名模块并保留说明。",
    codecs: "开箱播放 MP4 / H.264 / HEVC 音视频解码器",
    codecsDesc:
      "自动安装多媒体解码支持，绕过容易卡死安装界面的微软字体交互式协议弹窗。",
    gamingReady: "PC 游戏就绪环境（32 位 Vulkan、GameMode、MangoHud）",
    gamingReadyDesc:
      "一次性配齐 Steam Proton 运行 Windows 游戏所需的图形与性能组件。",
    cjkFonts: "高清中日韩字体渲染优化（Noto Sans / Serif CJK）",
    cjkFontsDesc: "彻底告别浏览器与办公软件中的方块字、发虚与异体字错乱。",
    atomicPrebakedBadge: "Bazzite 镜像已内置",
    devToolchain:
      "开发者编译链与终端套件（Git / C/C++ / CMake / Python / ripgrep / 编程字体）",
    devToolchainDesc:
      "一次性装齐基础编译器、tmux、JetBrains Mono 等宽字体（CN 区域自动配置清华 PyPI 与 Cargo 稀疏索引镜像）。",
    atomicDevToolchainDesc:
      "Bazzite 为不可变原子系统（编译器请通过 Homebrew / Distrobox / ujust 安装）；开启此项后在 CN 区域仍会自动配置 PyPI / Cargo / Go 镜像源（启用镜像时）。",
    containerRuntimeLabel: "容器开发运行时（科研 / 实验课机房）",
    containerRuntimes: {
      none: "不预装容器引擎（保持轻量桌面）",
      podman_rootless:
        "Rootless Podman（推荐 · 免守护进程、兼容 Docker 命令与普通用户权限）",
      docker:
        "Docker Engine + Compose（自动启动服务并将当前用户加入 docker 组）",
    },
    imeLabel: "中文 / 日韩输入法预设（原生兼容 Wayland）",
    imes: {
      none: "不预装额外输入法（纯英文 / 欧洲键盘）",
      pinyin: "简体中文 — 拼音输入法（Ubuntu IBus / Fedora Fcitx 5）",
      mozc: "日语 — Mozc 输入法（IBus / Fcitx 5）",
      hangul: "韩语 — Hangul 输入法（IBus / Fcitx 5）",
    },
    dotfilesLabel:
      "克隆公开 ~/dotfiles 配置仓库（可选 · HTTPS）",
    dotfilesPlaceholder: "https://github.com/username/dotfiles",
    dotfilesHint:
      "首次启动后以当前用户权限将仓库克隆至 ~/dotfiles（不自动运行仓库内脚本）。",
    dotfilesInvalid:
      "请输入合法的公开 HTTPS Git 仓库地址（禁止携带账号密码、查询参数 ? 或锚点 #，例如 https://github.com/user/dotfiles）",
    pendingDotfilesTitle: "导入的外部配方包含一个 ~/dotfiles 仓库地址",
    pendingDotfilesDetail:
      "出于安全防护，外部配方的 dotfiles 仓库默认不启用。仅在你信任该公开仓库时手动勾选（将以禁 Hook 只读模式克隆至 ~/dotfiles）：",
    pendingDotfilesAllow: "信任并克隆该仓库至 ~/dotfiles",
  },
  step2: {
    title: "设置系统账号、语言时区与网络加速",
    subtitle:
      "设置新系统的管理员账户、默认语言与网络连接（登录密码在本地以标准 SHA-512 哈希格式写入配置）。",
    accountCard: "主管理员账号",
    displayName: "显示名称",
    username: "Linux 用户名（小写字母开头）",
    password: "登录密码（至少 4 位）",
    passwordConfirm: "确认登录密码",
    hostname: "电脑名称（Hostname）",
    autoLogin: "开机自动登录桌面（全自动清盘模式下为安全自动禁用）",
    locale: "系统界面语言",
    timezone: "时区（IANA 标准）",
    keyboard: "键盘布局（XKB）",
    keyboardVariant: "键盘变体（可选，如 intl、nodeadkeys）",
    wifiCard: "预置 Wi-Fi 自动联网（可选）",
    wifiDesc:
      "让新系统在安装阶段与首次进桌面之前自动连上 Wi-Fi，一口气装完驱动、输入法与全部软件。",
    importWifi: "读取当前 Windows Wi-Fi",
    importingWifi: "正在读取...",
    noActiveWifi: "未检测到当前电脑正在连接的 Wi-Fi 网络。",
    wifiLocationPermissionRequired:
      "Windows 11 因未开启“位置服务”阻止了读取当前 Wi-Fi。请前往「设置 -> 隐私和安全性 -> 位置 -> 允许桌面应用访问你的位置」开启后重试，或直接手动填写 Wi-Fi 名称与密码。",
    clearWifi: "清除 Wi-Fi",
    ssid: "Wi-Fi 名称（SSID）",
    wifiSecurity: "加密方式",
    wifiSecOptions: {
      wpa_psk: "WPA2 / WPA3 混合兼容",
      wpa3_sae: "WPA3-Personal (SAE / 6 GHz)",
      open: "开放网络（无密码）",
    },
    wifiPsk: "Wi-Fi 密码",
    wifiHidden: "这是隐藏网络（不广播 SSID）",
    wifiUsbNote:
      "安全提示：预置 Wi-Fi 后，密码会保存在 U 盘无人值守配置中（安装后权限为 0600）。若将 U 盘借给他人，请先恢复格式化或删除 gfl/ 目录。",
    mirrorDesc:
      "同时对 ISO 镜像、系统软件源、RPM Fusion 与 Flathub 镜像测速排序，并始终保留官方源兜底。",
    runSpeedtest: "并发测速优选镜像",
    testingMirrors: "正在测速...",
    fastestMirror: "最快优选",
    officialFallback: "官方源兜底",
    poolIso: "系统镜像 (ISO)",
    poolPkg: "系统软件源",
    poolFlathub: "Flathub 应用源",
    poolRpmfusion: "RPM Fusion 驱动源",
    proxyToggle: "使用手动 HTTP / SOCKS5 代理",
    proxyHttp: "HTTP 代理地址（例如 http://127.0.0.1:7890）",
    proxyHttps: "HTTPS 代理地址（留空则自动复用上方 HTTP 代理）",
    proxyApplyToTargetToggle: "同时将该代理写入目标 Linux 系统",
    proxyHostOnlyNotice:
      "检测到本机回环地址：仅用于当前电脑加速下载镜像与离线包，不会写入目标 Linux 系统。",
    proxyLanScopeNotice:
      "默认仅用于当前电脑下载；勾选上方开关后可同步写入目标 Linux 系统，漫游到其他网络不可达时会自动回退直连。",
    proxyDefaultScopeHint:
      "默认仅用于当前电脑下载加速，不会写入新安装的 Linux 系统。",
    proxyScopeHostOnlyShort: "仅本机下载",
    proxyScopeBothShort: "本机+目标系统",
    proxySummaryPrefix: "代理: ",
    noProxy: "不走代理的地址（英文逗号分隔）",
    noProxyHintHostOnly: "当前仅作用于本机下载。",
    noProxyHintBoth: "同时作用于本机下载与目标 Linux 系统。",
    validation: {
      displayName: "请输入 1–64 个字符，且不能包含 :、\"、\\、$ 或 `",
      usernameFormat:
        "仅允许小写字母、数字、`_` 或 `-`（必须以小写字母或 `_` 开头，最长 32 位）",
      usernameReserved: "系统保留账号名称，不可使用：",
      passwordShort: "登录密码至少需要 4 个字符",
      passwordMismatch: "两次输入的密码不一致",
      hostname: "仅允许字母、数字与 `-`（可含点号域名，首尾不能为 `-`）",
      timezone:
        "请输入有效的 IANA 时区（如 Asia/Shanghai、Europe/Berlin、UTC）",
      keyboardVariant:
        "键盘变体仅允许小写字母、数字、`_` 或 `-`（最长 32 位）",
      wifiSsid: "Wi-Fi 名称长度须为 1–32 个 UTF-8 字节且不含控制字符",
      wifiPsk: "Wi-Fi 密码须为 8–63 个 UTF-8 字节或 64 位十六进制密钥",
      proxyEmpty: "手动代理模式下请至少填写 HTTP 或 HTTPS/SOCKS5 代理地址",
      proxyInvalidUrl:
        "代理地址格式无效（需为 http/https/socks5://主机:端口）：",
      proxyApplyTargetHostOnly:
        "本机回环或链路本地代理地址无法写入目标 Linux 系统，请仅用于当前电脑下载。",
      noProxyInvalid: "仅允许英文逗号分隔的主机列表（不能含空格或引号）",
    },
  },
  step3: {
    title: "场景套装与软件装机清单 — 进桌面就能直接用",
    subtitle:
      "点击场景套装可一键勾选整组应用，也可直接在套装卡片内取消不需要的单个软件。开启 GFLCACHE 离线预打包后，所选 Flatpak 与直装包将在安装系统阶段 100% 离线秒装到位。",
    presetsTitle: "一键场景套装（支持按需取消单品）",
    searchPlaceholder:
      "搜索软件名称或关键词（如 Firefox、Telegram、OBS、Krita、Spotify）...",
    searching: "搜索中...",
    selectedTitle: "已选预装清单",
    noAppsSelected: "纯净原版桌面 — 未勾选额外第三方软件。",
    verified: "官方认证",
  },
  step4: {
    title: "磁盘安全策略与启动盘制作",
    subtitle:
      "可制作用于装机或双系统的 UEFI 安装 U 盘（默认停在磁盘确认页），或选择「Linux To Go 随身固态工作站」将完整系统写入外置移动固态硬盘即插即用。",
    safeModeTitle: "安全预配置安装（强烈推荐 · 仅需确认目标硬盘）",
    wipeModeTitle:
      "全自动零接触清盘安装（高危 · 自动清空目标电脑整块硬盘）",
    includeLive: "在启动菜单保留“试用 Live 桌面（不改动电脑硬盘）”选项",
    modes: {
      usb_uefi:
        "写入 UEFI 启动 U 盘（自适应 FAT32 / >=4 GiB 双分区，兼容 Secure Boot）",
      linux_to_go:
        "Linux To Go 随身固态工作站（免双系统 · 插上即进完整桌面）",
      virtual_usb_image: "生成虚拟 UEFI 启动盘镜像（.img，供 QEMU / dd 测试）",
      vm_seed: "导出轻量虚拟机种子镜像（CIDATA / OEMDRV，约 1 MiB）",
      ventoy_bundle: "导出 Ventoy 自动安装配置包（兼容老主板 Legacy BIOS）",
    },
    isoSourceTitle: "官方系统镜像来源",
    isoDownload: "从测速最快镜像自动断点续传下载，并强制校验官方 SHA-256",
    isoLocal: "使用本地已下载好的官方原版 ISO 文件",
    browseIso: "选择本地 ISO...",
    inspectIso: "校验 SHA-256",
    inspectingIso: "校验中...",
    layoutSingleFat32: "单分区 UEFI FAT32（全部文件 < 4 GiB）",
    layoutDualEsp:
      "自适应双分区（FAT32 引导分区 + ISO 9660 数据分区 >= 4 GiB）",
    shaVerified: "官方 SHA-256 哈希完全一致",
    shaMismatch: "SHA-256 与官方发布版本不一致！",
    skipChecksumLabel: "允许使用自定义 / 修改版 ISO（跳过官方 SHA-256 校验）",
    usbPickerTitle: "选择目标 U 盘 / 外置移动固态盘",
    refreshUsb: "刷新列表",
    fixedUsbBadge: "外置移动硬盘 / SSD",
    includeFixedUsb: "显示外置移动硬盘 / USB SSD（移动固态盒必勾，请核对型号！）",
    noUsbFound:
      "未检测到可移动 U 盘。请插入设备（若使用 NVMe 移动固态硬盘盒，请勾选下方“显示外置移动硬盘 / USB SSD”）。",
    outputPathLabel: "导出文件 / 目录路径",
    browseOutput: "浏览...",
    idleHint: "卷标：GOFORLINUX · 原样保留微软签名 Secure Boot shim/GRUB",
    startFlash: "开始制作预配置启动介质",
    building: "正在制作启动介质...",
    wipeModalTitle: "确认开启“全自动清盘”启动菜单项？",
    wipeModalBody:
      "开启后，U 盘启动菜单将出现标有 ERASES ENTIRE DISK 的全自动安装项；在单内置硬盘电脑上选中该项将直接清空整块内置硬盘（若检测到多块内置硬盘，系统将自动退回手动选盘界面以防误删副盘）。请在下方输入大写 WIPE 确认开启。",
    wipeConfirmPlaceholder: "请输入大写 WIPE 确认",
    cancel: "取消",
    confirmWipe: "确认开启全自动清盘",
    doneTitle: "GoForLinux 预配置启动介质制作完成！",
    nextBootGuide:
      "将 U 盘插入目标电脑，开机连按 UEFI 启动菜单热键（戴尔/联想 F12、微星/华擎 F11、华硕 F8/Esc、惠普 F9），选择“GoForLinux: Safe Preconfigured Install”即可。",
    nextToGoGuide:
      "将 Linux To Go 随身固态硬盘插入目标电脑的 USB 3.2 (10Gbps/20Gbps) 或雷电接口，开机按 UEFI 启动菜单热键选中该外置 SSD。首次启动会自动将系统分区扩展至整盘容量，并导入你的账号、Wi-Fi、SSH 与离线软件。",
    nextFileGuide: {
      virtual_usb_image:
        "可将该 UEFI GPT 原始磁盘镜像 (.img) 挂载至 QEMU/KVM (OVMF) 虚拟机（搭配一块空白虚拟目标硬盘）进行演练，或通过 dd 直接写入物理 U 盘。",
      vm_seed:
        "在 VMware、VirtualBox、Proxmox 或 QEMU/KVM 中，将该种子 ISO (CIDATA / OEMDRV) 作为第二光驱与官方原版安装镜像同时挂载即可自动应答。",
      ventoy_bundle:
        "将生成的目录内容（含 ventoy/ventoy.json 与 gfl/）连同官方原版 Linux ISO 一起复制到 Ventoy U 盘的数据分区根目录即可。",
    },
    phases: {
      generatingPayload: "正在生成无人值守清单与配置载荷",
      resolvingChecksum: "正在获取官方 SHA-256 校验值",
      downloadingIso: "正在从镜像站下载官方镜像：",
      downloadingOfflinePackages: "正在预下载离线安装包与 Flatpak 仓库",
      mirrorSwitched: "镜像源自动故障切换",
      verifyingChecksum: "正在流式校验镜像 SHA-256 完整性",
      checksumVerified: "官方 SHA-256 校验通过",
      formattingUsb: "正在写入 UEFI GPT 分区结构：",
      writingFiles: "正在写入",
    },
  },
  preview: {
    title: "生成的无人值守清单与 UEFI GRUB 启动菜单预览",
    subtitle:
      "密码已加盐哈希 ($6$)，所有变量经严格转义，微软签名 Secure Boot 引导文件原封不动。",
    tabManifest: "无人值守安装清单",
    tabGrub: "UEFI GRUB 菜单 (grub.cfg)",
    tabFiles: "注入文件结构",
    rendering: "正在渲染预览...",
    close: "关闭预览",
  },
  studio: {
    webSteps: {
      system: "系统与区域",
      apps: "软件方案",
      flash: "导出与交接",
    },
    webRegionLabel: "区域与镜像策略",
    webRecipeQrTitle: "扫码带走装机配方",
    webRecipeQrSubtitle:
      "不含任何密码或 Wi-Fi 密钥 — 手机扫码转发或在电脑端 GoForLinux 桌面客户端一键导入。",
    webRecipeQrTooLarge:
      "当前配方包含的应用较多，超出单张二维码容量限制。请点击「复制配方链接」或下载 .gfl.json 文件转发。",
    modeCards: {
      usb_uefi: {
        title: "UEFI 装机启动 U 盘",
        desc: "保留原版 Secure Boot 签名，支持与 Windows 共存双系统或单盘纯净安装。",
      },
      linux_to_go: {
        title: "Linux To Go 随身固态",
        desc: "写入 USB 3.2 / NVMe 移动固态硬盘，插上电脑即进持久化桌面，零触碰本机硬盘。",
      },
      ventoy_bundle: {
        title: "Ventoy 多系统追加",
        desc: "向已有 Ventoy U 盘写入自动装机配方，与其它 ISO 优雅共存。",
      },
      vm_seed: {
        title: "虚拟机种子 ISO",
        desc: "导出 CIDATA / OEMDRV 自动应答镜像，适配 QEMU、VMware、VirtualBox 与 PVE。",
      },
    },
    devDrawerTitle: "开发者与高级环境选项",
    devDrawerSubtitle:
      "可选基础开发工具链、Podman / Docker 容器运行时及沙盒隔离 HTTPS Dotfiles 仓库。",
    emptySearchTitle: "没有找到符合当前搜索条件的应用。",
    emptySearchReset: "清空搜索与分类筛选",
    badges: {
      deb: "DEB",
      rpm: "RPM",
      flatpak: "Flatpak",
      pre_baked: "系统内置",
      native: "系统原生",
    },
    resetModalTitle: "重置已保存的偏好设置？",
    resetModalBody:
      "将恢复默认发行版、区域、软件选择和本地表单配置；已下载缓存的官方 ISO 镜像不会被删除。",
    resetModalConfirm: "确认重置",
    errorBoundaryTitle: "工作台界面发生意外错误",
    errorBoundaryReload: "重置视图并恢复",
  },
  v05: {
    navAriaLabel: "配置步骤导航",
    wipeBadge: "全盘清空",
    toGoBadge: "随身固态",
    webBadge: "在线工坊",
    arch64Label: "64 位 PC",
    toolsBtn: "磁盘与缓存工具",
    clipboardBanner: {
      detected: "检测到剪贴板中有 GoForLinux 装机配方：",
    },
    preflightModal: {
      title: "本机硬件与固件预检详情",
      firmwareLabel: "固件模式",
      memoryLabel: "物理内存",
      bootMenuLabel: "启动菜单热键",
      unallocatedLabel: "内置未分配空间",
      refreshBtn: "重新检测本机",
      refreshingBtn: "正在检测…",
      closeBtn: "关闭",
    },
    modes: {
      primaryTitle: "选择你想怎么使用 Linux",
      primarySubtitle:
        "先选好目标场景，GoForLinux 会自动匹配安全保护、系统镜像格式与磁盘指引。",
      advancedTitle: "高级介质模式 (Beta)",
      advancedSummary: "Ventoy 多系统盘、虚拟机种子镜像、虚拟磁盘镜像",
      betaBadge: "Beta",
      virtualUsbTitle: "虚拟 UEFI 磁盘镜像 (.img)",
      virtualUsbDesc: "生成原始 UEFI GPT 磁盘镜像，适合 QEMU/KVM 演练或 dd 写入。",
      recipeAppliedToast: "已套用精选装机方案：",
    },
    apps: {
      showPkgFormats: "显示软件包格式标签",
      clearSearchLabel: "清空搜索",
      searchResultCountPrefix: "当前显示",
      searchResultCountSuffix: "款应用",
    },
    account: {
      displayNamePlaceholder: "例如：小明",
      usernamePlaceholder: "例如：xiaoming",
      hostnamePlaceholder: "例如：xiaoming-pc",
      timezoneLabel: "城市与时区",
      timezoneSearchPlaceholder: "搜索城市或时区（如 上海、东京、纽约、UTC）…",
      timezoneCustomOption: "自定义 IANA 时区…",
      showPassword: "显示密码",
      hidePassword: "隐藏密码",
      mirrorSummaryPrefix: "已自动优选：",
      mirrorProxyTitle: "镜像源测速详情与手动代理（可选）",
    },
    flash: {
      targetScopeTitle: "这张盘打算给哪台电脑用？",
      targetScopeThisPc: "给当前这台电脑装",
      targetScopeOtherPc: "给另一台电脑做盘",
      targetScopeOtherPcNote:
        "已隐藏当前电脑的本机检测提示，制作好的启动盘可直接插到目标电脑使用。",
      prepChecklistTitle: "在本机重启装机前的准备清单",
      prepRecheckBtn: "重新检测本机",
      prepRecheckingBtn: "正在检测…",
      vmdGuideTitle: "在 BIOS 关闭 Intel VMD / RST 改 AHCI 的安全模式步骤（防止 Windows 蓝屏）",
      vmdCopyCmdBtn: "复制命令",
      vmdCopiedCmd: "已复制！",
      vmdSteps: [
        "1. 在 Windows 中以管理员身份打开命令提示符，执行：bcdedit /set {current} safeboot minimal",
        "2. 重启进入主板 BIOS，将存储 / SATA / NVMe 模式从 Intel VMD / RST 改为 AHCI，保存并退出。",
        "3. 让 Windows 自动进入一次安全模式（系统会自动加载标准 AHCI 驱动）。",
        "4. 在安全模式中以管理员打开命令提示符，执行：bcdedit /deletevalue {current} safeboot 后正常重启即可。",
      ],
      summaryTitle: "本次制作配置总览",
      summaryDistro: "目标系统",
      summaryMode: "制作模式",
      summaryAccount: "管理员账号",
      summaryApps: "预装软件",
      ctaMissingPrefix: "请先完成：",
      showExternalSsdBtn: "显示外置移动固态硬盘",
      benchStepPrompt:
        "第 1 步：开始制作 Linux To Go 前，请先点击下方运行 1 秒 SSD 速度体检。",
      benchWriteSpeedLabel: "4K 随机写入",
      benchMethodDirectIo: "Direct I/O 4K QD4",
      benchMethodBuffered: "缓冲分批 4K",
      benchMethodHardwareProbe: "硬件总线探测",
      benchMethodRawDevice: "裸设备 4K",
      benchHardwarePass: "已识别为外置 SSD / UASP（未挂载分区）",
      benchHardwareFail: "无已挂载分区且硬件特征疑似普通 U 盘",
      benchOverrideBadge: "已手动跳过测速",
      benchOverrideToggleTitle: "高级选项：跳过测速限制继续（不推荐）",
      benchOverrideWarning:
        "仅在你确信该盘为外置固态硬盘（例如受扩展坞/转接头或无挂载分区影响）时启用。若在低速普通 U 盘上强行运行 Linux To Go，系统会出现严重卡顿。",
      benchOverrideCheckbox:
        "我确认这是外置 SSD，跳过 5.0 MB/s 测速限制继续制作",
      topologyToggleTitle: "查看分区结构详情",
      topologyLegendEsp: "启动引导分区 (ESP)",
      topologyLegendIso: "系统安装镜像",
      topologyLegendSingle: "引导 + 系统镜像 (FAT32)",
      topologyLegendCache: "离线软件包 (GFLCACHE)",
      topologyLegendFree: "剩余可用空间",
      topologyLegendTogoRoot: "Linux 系统分区（首次开机自动扩满）",
      topologyLegendTogoSeed: "首启配置种子",
      volumesPrefix: "现有盘符/卷：",
      usbEraseWarningFixed:
        "注意：所选设备是外置固定磁盘（移动固态/机械硬盘），清空前请务必再次核对上方盘符与型号！",
      usbEraseArmedExtraTitle: "同时已开启“目标电脑全盘清空”启动项",
      usbEraseArmedExtraBody:
        "除清空上方选中的 U 盘外，用该盘在单硬盘电脑上选择全盘清空菜单项时，还将自动清空目标电脑的内置硬盘。",
      progressTitle: "正在制作启动介质",
      progressTechnicalDetails: "展开技术错误详情",
      progressBackBtn: "返回修改配置",
      completionStepsTitle: "接下来只需 3 步即可开机体验 Linux",
      completionMakeAnotherBtn: "再制作一块盘",
      completionToGoBootActionLabel: "开机启动操作",
      completionToGoBootActionValue: "在 UEFI 启动菜单中选中该外置固态硬盘",
      completionEntrySafe: "安全预配置安装 (Safe Preconfigured Install)",
      completionEntryWipe: "全自动清空整盘安装 (ERASES ENTIRE DISK)",
    },
    tools: {
      title: "工具与诊断日志",
      subtitle:
        "恢复做过启动盘的 U 盘完整容量、管理本地镜像缓存，或一键导出已自动脱敏的诊断日志报告。",
      restoreTab: "恢复 U 盘容量",
      cacheTab: "本地镜像与缓存",
      diagnosticsTab: "诊断与日志",
      selectDriveLabel: "选择要恢复完整容量的 U 盘",
      noDrivesFound: "未检测到可移动 U 盘。请插入 U 盘后点击刷新。",
      restoreWarningHint:
        "所选 U 盘上的全部现有分区与文件将被清空，并重新格式化为单个完整容量的日常分区。",
      diagLogPathLabel: "滚动日志文件路径",
      diagPrivacyNote:
        "所有登录密码、Wi-Fi 密钥、代理凭据与令牌在写入日志和导出诊断包前均会自动脱敏抹除。",
      diagExportBtn: "一键导出脱敏诊断报告 (.json)",
      diagExporting: "正在导出…",
      diagExportSuccess: "诊断报告已保存至：",
      diagRefreshBtn: "刷新日志",
      diagEmptyLog: "当前暂无日志记录。",
      diagCopyPathBtn: "复制路径",
    },
    updateBanner: {
      availablePrefix: "发现 GoForLinux 新版本：",
      viewReleaseBtn: "前往下载",
      dismissLabel: "关闭更新提示",
    },
    webHandoff: {
      summaryTitle: "当前装机配方成果总览",
      summaryDistroLabel: "已选系统",
      summaryRegionLabel: "网络区域",
      summaryTweaksLabel: "桌面优化",
      summaryAppsLabel: "已选软件",
      mobileTitle: "把这份装机配方发到电脑上",
      mobileSubtitle:
        "制作启动盘需要在 Windows、macOS 或 Linux 电脑上运行。复制下方链接发给电脑，或在电脑端扫码即可原样导入你的全部选择。",
      moreOptionsTitle: "更多安装包格式、命令行 CLI 与分享链接",
      webPreviewTitle: "装机配方配置预览",
      webPreviewSubtitle:
        "纯配方 JSON 预览（不含任何登录密码、Wi-Fi 密钥或个人凭据）。",
      webPreviewTabRecipe: "配方 JSON",
    },
  },
  guided: {
    theme: {
      groupLabel: "界面主题",
      system: "跟随系统",
      light: "浅色",
      dark: "深色",
      cycleLabel: "切换浅色/深色主题",
    },
    modeSwitch: {
      toExpert: "专业模式",
      toGuided: "新手引导",
      toExpertTitle: "切换到完整专业工作台（当前所有配置都会保留）",
      toGuidedTitle: "切换回分步新手问答引导（当前所有配置都会保留）",
    },
    welcome: {
      badge: "轻松上手 Linux",
      title: "轻松开启你的 Linux 之旅",
      subtitle: "选一种你顺手的方式开始，偏好会自动记住，随时可以在右上角一键切换。",
      guidedTag: "推荐",
      guidedTitle: "新手问答引导",
      guidedDesc:
        "回答 3–4 个日常小问题，自动为你配齐最合适的 Linux 系统、显卡驱动、中文输入法与常用软件，全程防误删。",
      guidedBullets: [
        "告别晦涩术语，按日常用途轻松做选择",
        "自动识别显卡与语言，配好中文界面与输入法",
        "默认保护电脑原系统，选盘时等你亲自确认",
      ],
      guidedCta: "开始新手引导",
      expertTitle: "专业工作台",
      expertDesc:
        "直接掌控全部 5 种制作方式、发行版参数对比、SSH 公钥、Docker/Podman、镜像源测速与底层配置文件预览。",
      expertBullets: [
        "完整 5 种输出模式（启动 U 盘、移动固态、Ventoy、虚拟机等）",
        "多源镜像测速、GitHub 镜像加速与本地分卷校验",
        "完整自动安装脚本与 GRUB 源码预览",
      ],
      expertCta: "进入专业工作台",
      footerNote: "两种模式共用同一份配置，随时来回切换都不会丢失已填内容。",
      importRecipeBtn: "已在网页版配好方案？直接导入配方",
      blockerWarningTitle: "检测到当前电脑有一项重要提示",
    },
    shell: {
      desktopSteps: ["怎么用", "做什么", "装软件", "开机与制作"],
      webSteps: ["做什么", "装软件", "带走配方"],
      stepProgressLabel: "步骤",
      importedBannerPrefix: "已导入分享配方：",
      prevBtn: "上一步",
      nextBtn: "下一步",
    },
    goalStep: {
      title: "你打算怎么用这个 Linux？",
      subtitle: "按你的想法选一种就行，两种方式都不会擅自改动你电脑里的原有文件。",
      togoBadge: "不动原系统 · 零风险体验",
      togoTitle: "装在移动固态里，插哪台电脑都能用",
      togoDesc:
        "把完整的 Linux 装进外接移动固态硬盘：插上就能开机进入自己的系统，拔掉后原电脑丝毫不变，非常适合尝鲜或随身办公。",
      togoTip: "需要一块 32 GB 及以上的外接移动固态硬盘",
      usbBadge: "启动 U 盘 · 选盘时等你确认",
      usbTitle: "装到电脑里（与 Windows 共存或替换）",
      usbDesc:
        "制作一个通用 Linux 启动安装 U 盘：重启后可选择与 Windows 双系统共存，或安装到指定硬盘，每一步磁盘选择都会等你确认。",
      usbTip: "准备一个 16 GB 及以上的空闲 U 盘即可",
      betaBadge: "Beta",
      advancedToggle: "需要 Ventoy 多系统、虚拟机镜像或无人值守清盘？",
      advancedSummary: "Ventoy 多系统盘、虚拟机种子、虚拟磁盘镜像或切换专业模式",
      advancedSwitchExpert: "切换到专业工作台以使用进阶与清盘选项",
    },
    purposeStep: {
      title: "平时主要拿这台电脑做什么？",
      subtitle:
        "选一个最贴近的日常用途，我们会自动替你配好最合适的系统版本、驱动与中文体验。",
      cards: {
        everyday: {
          title: "日常办公、上网、看视频、学习",
          badge: "省心稳定",
          desc: "上网追剧、文档办公、翻新老电脑都很顺手，拥有 5 年免费安全更新与最全教程。",
        },
        gaming: {
          title: "打游戏（Steam / 3A 大作 / 手柄）",
          badge: "开箱直玩",
          desc: "出厂已内置 Steam、手柄支持与显卡驱动，开机登录账号就能直接开玩。",
        },
        dev: {
          title: "写代码、开发学习、精致桌面",
          badge: "现代流畅",
          desc: "熟悉的类 Windows 底部任务栏，搭配清爽的现代桌面与常用开发工具链。",
        },
        custom: {
          title: "我有偏好，自己挑 Linux 系统",
          badge: "自由挑选",
          desc: "展开查看全部 4 款主流系统卡片，按自己的喜好挑选并微调桌面习惯。",
        },
      },
      recommendationTitle: "已为你配好方案：",
      reasons: {
        everydayDefault: "硬件兼容性最稳妥，上手几乎零门槛，适合绝大多数日常使用。",
        gamingNvidia: "已检测到你的 NVIDIA 独显，自动匹配预装独显驱动的免折腾游戏版。",
        gamingAmdIntel: "已预置 Steam、Proton 与 AMD/Intel 驱动，开机即可直玩无需折腾驱动。",
        devDefault: "清爽的类 Windows 桌面布局，软件包新且自带常用开发工具。",
        devNvidiaSecureBoot:
          "检测到 NVIDIA 独显且开启了安全启动，为你优先匹配免关安全启动即可直驱的系统。",
        customChoice: "按你自选的 Linux 系统与桌面习惯进行配置。",
      },
      summaryTaskbarBottom: "熟悉的底部任务栏",
      summaryTaskbarSide: "系统默认侧边停靠栏",
      summaryDriversCodecs: "自动显卡驱动与影音解码",
      summaryImePrefix: "输入法：",
      tuneToggleOpen: "微调系统或桌面习惯",
      tuneToggleClose: "收起微调",
      chooseDistroLabel: "切换 Linux 系统版本",
      desktopStyleLabel: "桌面任务栏习惯",
      desktopStyleBottom: "底部任务栏（类似 Windows）",
      desktopStyleDefault: "系统原版默认布局",
      webRegionTitle: "你所在的地区",
      webRegionHint: "用于自动匹配更顺手的常用软件（如微信/QQ/WPS）与更快的本地下载源。",
      bazziteCnMirrorHint:
        "提示：Bazzite 游戏镜像体积约 8 GB（需使用 16 GB 及以上 U 盘）。中国大陆网络可在页面顶部「环境与下载」开启 HTTPS GitHub 镜像加速，同时仍强制校验 Ed25519 签名与 SHA-256。",
    },
    appsStep: {
      title: "这些常用软件要顺手装好吗？",
      subtitle:
        "已根据你的用途提前勾好常用软件，点一下就能增删，装完开机就会自动配齐。",
      selectedPrefix: "已选",
      selectedUnit: "款软件",
      noneSelected: "暂未勾选（保持纯净系统）",
      clearBtn: "清空",
      searchPlaceholder: "搜索软件（如 浏览器、微信、VS Code）…",
      includedBadge: "系统自带",
      offlineTitle: "把软件提前存进启动盘（推荐 32 GB 以上设备）",
      offlineDesc:
        "制作启动盘时顺便把勾选的软件下载存进盘里，装完开机就能直接用，不用在开机后干等网络下载。",
    },
    setupStep: {
      title: "设好账号并选择设备，准备开始",
      subtitle: "最后一步！填好开机登录信息，选好你的 U 盘或移动固态，核对无误就能制作。",
      accountTitle: "1. 开机账号",
      accountHint: "用于登录你的新 Linux 桌面，密码仅保存在本机制作过程中。",
      passwordHint: "用于开机登录与安装软件时确认身份（至少 4 位字符）",
      nonAsciiNoticePrefix: "你的开机登录用户名将是",
      nonAsciiCustomizeLink: "点此改为自定义英文名",
      autoLoginLabel: "开机自动进入桌面（个人电脑推荐开启，省去每次输密码）",
      wifiTitle: "2. 开机自动连 Wi-Fi（可选）",
      wifiSubtitle: "提前带上 Wi-Fi 配置，装好开机直接有网，不用再重新找密码。",
      wifiSyncBtn: "一键同步当前电脑的 Wi-Fi",
      wifiSyncedBadge: "已同步 Wi-Fi：",
      wifiManualToggle: "手动填写 Wi-Fi 名称和密码",
      regionSummaryTitle: "3. 地区、下载源与本地镜像",
      regionEditBtn: "修改",
      regionDoneBtn: "收起",
      regionMirrorsOn: "已自动优化下载路线",
      regionMirrorsOff: "仅使用官方源",
      regionLocalImageTag: "已选本地镜像",
      regionGithubMirrorTag: "已开启 GitHub 加速",
      driveTitle: "3. 选择目标设备",
      confirmTitle: "制作前最后核对",
      confirmRowGoal: "制作目标",
      confirmRowSystem: "系统与软件",
      confirmRowAccount: "开机登录名",
      confirmRowTarget: "即将清空的设备",
      confirmNotSet: "尚未设置",
      confirmAutoLogin: "开机自动进桌面",
      confirmPasswordLogin: "开机需输入密码",
      confirmSafeBanner:
        "安心保障：本次制作只会写入上方选中的外置设备，绝不会改动你电脑里的内置硬盘和原有 Windows / macOS 系统。",
      confirmWipeWarning:
        "当前已开启「目标电脑全盘清空」启动项。若你只是想安全试用或保留原系统，建议切回安全模式。",
      confirmDisarmBtn: "切回安全模式",
      missingCtaPrefix: "还差一步，请先完成：",
      stages: ["准备配置", "下载与验证", "写入设备", "完成检查"],
      githubQuickFixTitle: "GitHub 下载超时？点一下即可配置加速镜像并重试：",
      githubQuickFixHint: "通过镜像下载依然会严格校验数字签名与完整性，安全不降级。",
      githubQuickFixBtn: "使用",
      githubCustomBtn: "手动设置镜像地址",
      doneTitle: "制作完成！你的 Linux 启动盘已经就绪",
      doneSubtitle: "按下方 3 步重启并从这个设备开机，即可开始体验全新系统。",
      webHandoffTitle: "你的 Linux 装机配方已经准备好了！",
      webHandoffSubtitle:
        "复制链接发给电脑、手机扫码带走，或直接在电脑上打开桌面版一键制作——全程不包含任何密码等隐私信息。",
    },
  },
  envBar: {
    ariaLabel: "系统环境与下载镜像",
    localizationCardTitle: "系统语言、输入法与键盘布局",
    localizationWebHint:
      "目标系统语言、时区与键盘布局将在打开桌面客户端时按本机自动识别。",
    keyboardUsHint: "中国大陆与常见英文键盘默认均为标准美式英语 (US QWERTY)。",
    timezoneAndVariantTitle: "时区与键盘变体",
    regionShort: {
      global: "全球源",
      cn: "中国镜像",
      jp: "日本镜像",
      kr: "韩国镜像",
    },
    officialOnlyShort: "仅官方源",
    imeShort: {
      none: "无输入法",
      pinyin: "拼音",
      mozc: "日语 Mozc",
      hangul: "韩语 Hangul",
    },
    modifiedFromHostBadge: "与本机默认不同",
    resetToHostBtn: "恢复本机默认",
    adjustBtn: "调整",
    jumpLocalizationBtn: "语言与输入",
    jumpNetworkBtn: "下载源与代理",
    modalTitle: "系统环境与下载镜像设置",
    modalSubtitle:
      "系统语言、输入法、键盘布局与下载镜像区域完全独立，切换测速区域不会篡改你的语言或键盘。",
    resetAllPrefsBtn: "重置全部偏好…",
    offlineSummaryOn: "已开启离线软件预打包 (GFLCACHE)",
    offlineSummaryOff: "未开启离线预打包（首次开机自动联网安装所选软件）",
    offlineChangeInAppsBtn: "去软件页修改",
    offlineSidebarOn: "含离线包",
    guidedImageBarAuto: "自动下载官方校验镜像",
    guidedImageBarLocal: "已选用本地镜像",
    guidedImageBarToggle: "改用本地镜像 / GitHub 加速",
    summaryKeyboardLabel: "键盘布局",
    summaryRouteLabel: "下载路线",
    webRegionInlineLabel: "下载镜像",
    proxyBadge: "代理",
  },
};
