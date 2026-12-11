import type { Dictionary } from "./en";

export const zhCN: Dictionary = {
  brandSub: "大白话预配置 Linux 启动盘与虚拟机工作台",
  demoBadge: "浏览器预览",
  regionLabel: "网络与软件区域",
  regions: {
    global: "全球通用 (Global)",
    cn: "中国大陆优化 (CN)",
    jp: "日本 (预览 · 英文界面)",
    kr: "韩国 (预览 · 英文界面)",
  },
  steps: {
    system: "1. 选择系统",
    setup: "2. 账号与网络",
    apps: "3. 常用软件装机",
    flash: "4. 制作启动介质",
  },
  nav: {
    back: "上一步",
    next: "下一步",
    previewConfig: "预览源码",
  },
  workbench: {
    sections: {
      system: "系统与桌面",
      account: "账号与区域",
      network: "网络与镜像",
      apps: "软件与套装",
      flash: "介质与刷写",
    },
    subtitles: {
      tweaksSuffix: "项优化",
      passwordPending: "待设密码",
      accountReady: "账号已就绪",
      mirrorReady: "镜像已优选",
      mirrorDefault: "官方源兜底",
      wifiConfigured: "Wi-Fi 已配",
      appsSelected: "已选",
      appsUnit: "款应用",
      appsClean: "纯净原版桌面",
      safeInstall: "安全选盘模式",
      wipeArmed: "高危清盘已上膛",
    },
    status: {
      readyToBuild: "核心配置已就绪",
      pendingItems: "项待补充",
      errorItems: "项需修正",
      buildingLocked: "正在制作启动介质 — 配置面板已临时设为只读保护",
      goToBuild: "前往制作启动盘",
      prevSection: "上一项",
      nextSection: "继续下一项",
      hardwareOk: "本机 UEFI 预检通过",
      hardwareIssues: "项硬件提示",
    },
  },
  accountExtras: {
    sectionTitle: "管理员账号、软件区域与语言时区",
    sectionSubtitle:
      "登录密码在本地即时转换为加盐 SHA-512 ($6$) 哈希，绝不存储或传输明文密码。",
    derivedSummaryLabel: "系统标识与键盘",
    editAdvanced: "修改高级项",
    collapseAdvanced: "收起高级项",
    passwordHint: "新系统登录与 sudo 提权必填（至少 4 位字符）",
    regionCardTitle: "网络与软件区域、系统语言及时区",
    regionSwitchDesc:
      "切换区域将同步优选对应镜像源池、默认系统语言与中日韩输入法预设。",
    regionPrunedNotice: "已随区域切换自动移除仅限原区域提供的软件：",
  },
  networkExtras: {
    sectionTitle: "预置 Wi-Fi 自动联网、多源测速与代理",
    sectionSubtitle:
      "本页均为可选项。预置 Wi-Fi 可让新系统在安装阶段与首次进桌面前自动连网装齐显卡驱动和软件。",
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
    readinessTitle: "刷写前就绪状态检查",
    readinessFixAction: "点击前往补充 →",
    readinessPass: "全部必填配置与目标输出介质均已就绪",
    readinessMsgs: {
      passwordPending: "尚未设置 Linux 管理员登录密码",
      usbTargetMissing: "尚未选择目标 U 盘（请插入 U 盘或切换文件导出模式）",
      outputPathMissing: "尚未填写导出镜像或目录路径",
      localIsoMissing: "尚未选择本地官方 Linux ISO 镜像文件",
      localIsoLayoutInvalid: "本地 ISO 未通过 UEFI x86_64 引导结构校验",
      localIsoChecksumMismatch: "本地 ISO 的 SHA-256 哈希与官方发布版本不一致",
    },
    armingSafeBadge: "安全守护中",
    armingSafeSummary:
      "安全预配置模式：自动配好语言、账号、网络、驱动与全部软件，仅停在磁盘确认页由你亲手选盘，绝不误删 Windows 双系统数据。",
    armingUnlockBtn: "切换全自动清盘…",
    armingArmedBadge: "高危清盘已上膛",
    armingArmedSummary:
      "启动菜单已启用 ERASES ENTIRE DISK 全自动清盘项（单内置硬盘直接清空重装，多硬盘自动退回手动选盘保护副盘），已强制关闭免密登录。",
    armingDisarmBtn: "拨回安全选盘模式",
    startFlashArmed: "制作全自动清盘介质 (ERASES DISK)",
    topologyTitle: "自适应 UEFI 分区物理拓扑蓝图",
    topologyEsp: "ESP · FAT32 (微软签名 Secure Boot + gfl/)",
    topologyIso: "ISO9660 系统载荷",
    topologySingle: "单分区 UEFI FAT32 (签名引导 + 系统 + gfl/)",
    topologyFree: "剩余空间（日后可一键恢复完整 exFAT 容量）",
    stages: {
      payload: "生成载荷",
      download: "获取镜像",
      verify: "SHA-256 校验",
      partition: "GPT 分区",
      write: "写入同步",
    },
    eventLogToggle: "底层遥测日志",
    nvidiaAffinity: "本机 NVIDIA 独显免关 Secure Boot 开箱直驱",
    wireframeBottomDock: "底部任务栏",
    wireframeSideDock: "原生侧边栏",
  },
  previewExtras: {
    unsetPasswordBanner:
      "提示：你尚未在「账号与区域」设置登录密码，下方配置预览临时使用 <PASSWORD_NOT_SET_YET> 占位符展示；开始制作前系统会引导你填写密码。",
  },
  recipes: {
    button: "装机配方",
    bannerPrefix: "当前配方：",
    bannerMeta: "已强制启用安全选盘 · 账号密码与 Wi-Fi 仅留本地",
    bannerAppsSuffix: "款应用",
    bannerDismiss: "关闭提示",
    modalTitle: "装机配方 — 分享或导入一键装机方案",
    modalSubtitle:
      "装机配方仅包含发行版、区域、桌面优化与软件清单；个人账号、密码哈希、Wi-Fi 密钥、代理与清盘策略均已自动剥离，零隐私泄露。",
    zeroSecretsBadge: "零隐私密钥 · 强制安全模式",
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
    importInputLabel: "或在此粘贴 #r=... 分享链接、完整网址或 .gfl.json 内容",
    importPlaceholder:
      '粘贴 #r=eyJzY2hlbWFfdmVyc2lvbiI6MS... 或 { "schema_version": 1, ... }',
    applyBtn: "校验并应用配方",
    applying: "正在校验...",
    importSuccess:
      "装机配方已成功应用！已自动强制启用安全选盘模式，你可随时在侧边栏核对账号、网络与软件清单。",
    close: "关闭",
  },
  preflight: {
    step1Title: "本机硬件兼容性预检",
    step4Title: "本机固件与双系统安全提示",
    step4Subtitle:
      "基于当前电脑硬件检测结果——如果你打算在本机安装 Linux 或与 Windows 组成双系统，请留意以下提示：",
    firmwareUefi: "UEFI 固件",
    firmwareLegacy: "传统 Legacy BIOS",
    firmwareUnknown: "固件模式未知",
    secureBootOn: "Secure Boot: 已开启",
    secureBootOff: "Secure Boot: 已关闭",
    wifiReady: "无线网卡驱动就绪",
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
          "Ubuntu 26.04 LTS 内置微软/Canonical 签名 NVIDIA 驱动模块，无需关闭 Secure Boot 即可开箱驱动独显；Fedora KDE 在开启 Secure Boot 时会自动跳过未签名显卡驱动（除非手动注册 MOK 密钥）。",
      },
      fast_startup_enabled: {
        title: "Windows“快速启动”（混合休眠）当前处于开启状态",
        detail:
          "若计划与 Windows 组成双系统，请先在“控制面板 -> 电源选项”中关闭快速启动（或按住 Shift 点击关机），以免 Windows 锁死共享磁盘分区及 Wi-Fi/蓝牙固件。",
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
    },
  },
  usbRestore: {
    button: "恢复完整容量",
    restoring: "正在恢复 U 盘...",
    modalTitle: "确认将 U 盘恢复为完整容量普通移动盘？",
    modalBody:
      "所选 U 盘上的全部 Linux 引导分区与双分区镜像将被清空，并重新格式化为单一完整容量分区（>32 GiB 自动采用 exFAT，<=32 GiB 采用 FAT32），恢复为日常可用的普通 U 盘。",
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
      "自动调整 Ubuntu 桌面停靠栏至屏幕底部（Fedora KDE 原生即采用熟悉的底部任务栏与开始菜单）。",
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
    imeLabel: "中文 / 日韩输入法预设（原生兼容 Wayland）",
    imes: {
      none: "不预装额外输入法（纯英文 / 欧洲键盘）",
      pinyin: "简体中文 — 拼音输入法（Ubuntu IBus / Fedora Fcitx 5）",
      mozc: "日语 — Mozc 输入法（IBus / Fcitx 5）",
      hangul: "韩语 — Hangul 输入法（IBus / Fcitx 5）",
    },
  },
  step2: {
    title: "设置系统账号、语言时区与网络加速",
    subtitle:
      "登录密码在本地即时转换为加盐 SHA-512 ($6$) 哈希，绝不存储或传输明文密码。",
    accountCard: "主管理员账号",
    displayName: "显示名称",
    username: "Linux 用户名（小写字母开头）",
    password: "登录密码（至少 4 位）",
    hostname: "电脑名称（Hostname）",
    autoLogin: "开机自动登录桌面（全自动清盘模式下为安全自动禁用）",
    localeCard: "系统语言、时区与键盘布局",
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
    mirrorCard: "多源并发测速与代理设置",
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
    proxyToggle: "使用手动 HTTP / SOCKS5 代理（局域网共享代理）",
    proxyHttp: "HTTP 代理地址（例如 http://192.168.1.2:7890）",
    proxyHttps: "HTTPS 代理地址（留空则自动复用上方 HTTP 代理）",
    noProxy: "不走代理的地址（英文逗号分隔）",
    validation: {
      displayName: "请输入 1–64 个字符，且不能包含 :、\"、\\、$ 或 `",
      usernameFormat:
        "仅允许小写字母、数字、`_` 或 `-`（必须以小写字母或 `_` 开头，最长 32 位）",
      usernameReserved: "系统保留账号名称，不可使用：",
      passwordShort: "登录密码至少需要 4 个字符",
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
      noProxyInvalid: "仅允许英文逗号分隔的主机列表（不能含空格或引号）",
    },
  },
  step3: {
    title: "场景套装与软件装机清单 — 进桌面就能直接用",
    subtitle:
      "点击场景套装可一键勾选整组应用，也可直接在套装卡片内取消不需要的单个软件。原生包在系统安装阶段写入，Flathub 应用在首次登录前自动装齐。",
    presetsTitle: "一键场景套装（支持按需取消单品）",
    curatedTitle: "精选原生官方包",
    flathubTitle: "搜索 Flathub 海量应用（2500+ 款桌面软件）",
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
      "默认采用“安全半自动选盘”：除最后一步由你亲手确认装到哪块硬盘外其余全自动，绝不误删 Windows 双系统数据。",
    safetyTitle: "目标电脑硬盘安全模式",
    safeModeTitle: "安全预配置安装（强烈推荐 · 仅需确认目标硬盘）",
    safeModeDesc:
      "语言、账号、Wi-Fi、国内/全球最快镜像、显卡驱动、输入法与软件全部自动配好，仅停在磁盘选择页由你确认。",
    wipeModeTitle:
      "全自动零接触清盘安装（高危 · 自动清空目标电脑整块硬盘）",
    wipeModeDesc:
      "额外增加醒目的 ERASES ENTIRE DISK 选项，专供单硬盘旧电脑或虚拟机全自动重装（检测到多块内置硬盘时自动退回手动选盘保护数据），自动禁用免密登录。",
    includeLive: "在启动菜单保留“试用 Live 桌面（不改动电脑硬盘）”选项",
    outputTitle: "输出目标介质",
    modes: {
      usb_uefi:
        "写入 UEFI 启动 U 盘（自适应 FAT32 / >=4 GiB 双分区，兼容 Secure Boot）",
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
    layoutReady: "通过（UEFI x64 · 自适应单分区 FAT32 / 双分区）",
    layoutSingleFat32: "单分区 UEFI FAT32（全部文件 < 4 GiB）",
    layoutDualEsp:
      "自适应双分区（FAT32 引导分区 + ISO 9660 数据分区 >= 4 GiB）",
    shaVerified: "官方 SHA-256 哈希完全一致",
    shaMismatch: "SHA-256 与官方发布版本不一致！",
    skipChecksumLabel: "允许使用自定义 / 修改版 ISO（跳过官方 SHA-256 校验）",
    usbPickerTitle: "目标 U 盘（已自动屏蔽系统盘与内置 NVMe/SATA 硬盘）",
    refreshUsb: "刷新列表",
    fixedUsbBadge: "外置移动硬盘 / SSD",
    includeFixedUsb: "显示外置移动硬盘 / USB SSD（请务必谨慎确认！）",
    noUsbFound:
      "未检测到可移动 U 盘。请插入 >= 8 GB 的 U 盘（或在上方切换为“虚拟 UEFI 镜像 / VM 种子 ISO”进行测试）。",
    outputPathLabel: "导出文件 / 目录路径",
    browseOutput: "浏览...",
    idleHint: "卷标：GOFORLINUX · 原样保留微软签名 Secure Boot shim/GRUB",
    startFlash: "开始制作预配置启动介质",
    building: "正在制作启动介质...",
    wipeModalTitle: "确认上膛“全自动清盘”启动菜单项？",
    wipeModalBody:
      "开启后，U 盘启动菜单将出现标有 ERASES ENTIRE DISK 的全自动安装项；在单内置硬盘电脑上选中该项将直接清空整块内置硬盘（若检测到多块内置硬盘，系统将自动退回手动选盘界面以防误删副盘）。请在下方输入大写 WIPE 确认上膛。",
    wipeConfirmPlaceholder: "请输入大写 WIPE 确认",
    cancel: "取消",
    confirmWipe: "确认上膛全自动清盘",
    doneTitle: "GoForLinux 预配置启动介质制作完成！",
    nextBootGuide:
      "将 U 盘插入目标电脑，开机连按 UEFI 启动菜单热键（戴尔/联想 F12、微星/华擎 F11、华硕 F8/Esc、惠普 F9），选择“GoForLinux: Safe Preconfigured Install”即可。",
    nextFileGuide: {
      virtual_usb_image:
        "可将该 UEFI GPT 原始磁盘镜像 (.img) 挂载至 QEMU/KVM (OVMF) 虚拟机（搭配一块空白虚拟目标硬盘）进行演练，或通过 dd 直接写入物理 U 盘。",
      vm_seed:
        "在 VMware、VirtualBox、Proxmox 或 QEMU/KVM 中，将该种子 ISO (CIDATA / OEMDRV) 作为第二光驱与官方原版安装镜像同时挂载即可自动应答。",
      ventoy_bundle:
        "将生成的目录内容（含 ventoy/ventoy.json 与 gfl/）连同官方原版 Linux ISO 一起复制到 Ventoy U 盘的数据分区根目录即可。",
    },
    phases: {
      generatingPayload: "正在生成无人值守安装清单",
      resolvingChecksum: "正在获取官方 SHA-256 校验值",
      downloadingIso: "正在从镜像站下载官方 ISO：",
      mirrorSwitched: "镜像源自动故障切换",
      verifyingChecksum: "正在流式校验 ISO SHA-256 完整性",
      checksumVerified: "官方 SHA-256 校验通过",
      formattingUsb: "正在格式化 UEFI GPT (GOFORLINUX)：",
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
};
