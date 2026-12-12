import type { FlathubAppCard } from "../types/gfl.ts";

export type UnifiedAppCategory =
  | "all"
  | "browser"
  | "social_office"
  | "media"
  | "gaming"
  | "dev_creator";

export interface SeededAppMeta {
  app_id: string;
  name: string;
  shortName: { en: string; "zh-CN": string };
  summary: { en: string; "zh-CN": string };
  flathubCategory: string;
  unifiedCategory: Exclude<UnifiedAppCategory, "all">;
  developer: string;
  verified: boolean;
  monogram: string;
  cnScoped?: boolean;
}

/**
 * Complete static frame-0 metadata for 26 curated Flathub apps (all 12 preset bundle members
 * in `catalog/catalog.v1.json` plus 14 top community essentials across browsers, gaming,
 * dev/containers, LAN file transfer, and media). Renders crisp bilingual cards offline at frame 0
 * while keeping signed `catalog.v1.json` untouched.
 */
export const PRESET_FLATPAK_SEEDS: Record<string, SeededAppMeta> = {
  "org.mozilla.firefox": {
    app_id: "org.mozilla.firefox",
    name: "Mozilla Firefox",
    shortName: { en: "Firefox", "zh-CN": "Firefox 火狐浏览器" },
    summary: {
      en: "Fast, privacy-first open-source browser with native Wayland hardware acceleration.",
      "zh-CN": "注重隐私的开源主力浏览器，原生支持 Wayland 高刷与硬件视频解码。",
    },
    flathubCategory: "Network",
    unifiedCategory: "browser",
    developer: "Mozilla",
    verified: true,
    monogram: "FF",
  },
  "com.brave.Browser": {
    app_id: "com.brave.Browser",
    name: "Brave Browser",
    shortName: { en: "Brave", "zh-CN": "Brave 浏览器" },
    summary: {
      en: "Chromium-compatible browser with built-in ad, tracker, and fingerprint blocking.",
      "zh-CN": "兼容 Chrome 扩展生态，内置广告与追踪器拦截的高速隐私浏览器。",
    },
    flathubCategory: "Network",
    unifiedCategory: "browser",
    developer: "Brave Software",
    verified: true,
    monogram: "BR",
  },
  "app.zen_browser.zen": {
    app_id: "app.zen_browser.zen",
    name: "Zen Browser",
    shortName: { en: "Zen Browser", "zh-CN": "Zen 垂直标签浏览器" },
    summary: {
      en: "Modern vertical-tab workspace browser built on the Firefox engine.",
      "zh-CN": "基于 Firefox 内核的现代垂直标签与多工作区效率浏览器。",
    },
    flathubCategory: "Network",
    unifiedCategory: "browser",
    developer: "Zen Team",
    verified: true,
    monogram: "ZN",
  },
  "org.videolan.VLC": {
    app_id: "org.videolan.VLC",
    name: "VLC",
    shortName: { en: "VLC Player", "zh-CN": "VLC 播放器" },
    summary: {
      en: "Universal media player for almost any video or audio format.",
      "zh-CN": "全能开源音视频播放器，几乎通吃所有本地与流媒体格式。",
    },
    flathubCategory: "AudioVideo",
    unifiedCategory: "media",
    developer: "VideoLAN",
    verified: true,
    monogram: "VL",
  },
  "com.spotify.Client": {
    app_id: "com.spotify.Client",
    name: "Spotify",
    shortName: { en: "Spotify", "zh-CN": "Spotify 音乐" },
    summary: {
      en: "Music and podcast streaming desktop player with media-key integration.",
      "zh-CN": "全球正版流媒体音乐与播客桌面客户端，支持系统媒体快捷键控制。",
    },
    flathubCategory: "AudioVideo",
    unifiedCategory: "media",
    developer: "Spotify",
    verified: false,
    monogram: "SP",
  },
  "org.libreoffice.LibreOffice": {
    app_id: "org.libreoffice.LibreOffice",
    name: "LibreOffice",
    shortName: { en: "LibreOffice", "zh-CN": "LibreOffice 办公" },
    summary: {
      en: "Full office suite compatible with Word, Excel, and PowerPoint documents.",
      "zh-CN": "完整开源办公套件，原生兼容 Word、Excel 与 PPT 文档。",
    },
    flathubCategory: "Office",
    unifiedCategory: "social_office",
    developer: "The Document Foundation",
    verified: true,
    monogram: "LO",
  },
  "com.bitwarden.desktop": {
    app_id: "com.bitwarden.desktop",
    name: "Bitwarden",
    shortName: { en: "Bitwarden", "zh-CN": "Bitwarden 密码库" },
    summary: {
      en: "Open-source cross-platform password and passkey vault.",
      "zh-CN": "开源跨平台密码与通行密钥管理器。",
    },
    flathubCategory: "Utility",
    unifiedCategory: "social_office",
    developer: "Bitwarden",
    verified: true,
    monogram: "BW",
  },
  "org.localsend.localsend_app": {
    app_id: "org.localsend.localsend_app",
    name: "LocalSend",
    shortName: { en: "LocalSend", "zh-CN": "LocalSend 局域网快传" },
    summary: {
      en: "Open-source AirDrop alternative for instant LAN file sharing across Windows, Linux, iOS, and Android.",
      "zh-CN": "免外网局域网互传神器，在 Windows、Linux、iPhone 与安卓间秒传大文件。",
    },
    flathubCategory: "Network",
    unifiedCategory: "social_office",
    developer: "LocalSend",
    verified: true,
    monogram: "LS",
  },
  "org.telegram.desktop": {
    app_id: "org.telegram.desktop",
    name: "Telegram Desktop",
    shortName: { en: "Telegram", "zh-CN": "Telegram 桌面版" },
    summary: {
      en: "Fast, cloud-synced instant messaging desktop client.",
      "zh-CN": "轻量流畅的跨平台即时通讯与频道订阅桌面客户端。",
    },
    flathubCategory: "Network",
    unifiedCategory: "social_office",
    developer: "Telegram FZ-LLC",
    verified: true,
    monogram: "TG",
  },
  "com.discordapp.Discord": {
    app_id: "com.discordapp.Discord",
    name: "Discord",
    shortName: { en: "Discord", "zh-CN": "Discord 语音" },
    summary: {
      en: "Voice, video, and text chat for gaming communities and teams.",
      "zh-CN": "游戏开黑与开发者社区最常用的语音及文字通讯工具。",
    },
    flathubCategory: "Network",
    unifiedCategory: "gaming",
    developer: "Discord",
    verified: true,
    monogram: "DC",
  },
  "com.heroicgameslauncher.hgl": {
    app_id: "com.heroicgameslauncher.hgl",
    name: "Heroic Games Launcher",
    shortName: { en: "Heroic (Epic/GOG)", "zh-CN": "Heroic (Epic/GOG)" },
    summary: {
      en: "Open-source launcher for Epic Games, GOG, and Amazon Prime Games with Wine/Proton.",
      "zh-CN": "一键登录畅玩 Epic、GOG 与亚马逊游戏库的开源启动器（内置 Proton 支持）。",
    },
    flathubCategory: "Game",
    unifiedCategory: "gaming",
    developer: "Heroic Games",
    verified: true,
    monogram: "HG",
  },
  "dev.lizardbyte.app.Sunshine": {
    app_id: "dev.lizardbyte.app.Sunshine",
    name: "Sunshine",
    shortName: { en: "Sunshine Host", "zh-CN": "Sunshine 低延迟串流" },
    summary: {
      en: "Self-hosted low-latency Moonlight game streaming host with VAAPI/NVENC hardware encoding.",
      "zh-CN": "配合手机/掌机 Moonlight 实现超低延迟局域网/远程 PC 游戏串流服务端。",
    },
    flathubCategory: "Game",
    unifiedCategory: "gaming",
    developer: "LizardByte",
    verified: true,
    monogram: "SS",
  },
  "io.github.ilya_zlobintsev.LACT": {
    app_id: "io.github.ilya_zlobintsev.LACT",
    name: "LACT",
    shortName: { en: "LACT GPU Control", "zh-CN": "LACT 显卡风扇与功耗" },
    summary: {
      en: "Linux GPU control center for AMD, NVIDIA, and Intel fan curves, power limits, and telemetry.",
      "zh-CN": "Linux 显卡控制中心：直观调节 AMD / NVIDIA / Intel 风扇曲线、功耗墙与频率监控。",
    },
    flathubCategory: "System",
    unifiedCategory: "gaming",
    developer: "Ilya Zlobintsev",
    verified: true,
    monogram: "LC",
  },
  "net.davidotek.pupgui2": {
    app_id: "net.davidotek.pupgui2",
    name: "ProtonUp-Qt",
    shortName: { en: "ProtonUp-Qt", "zh-CN": "ProtonUp-Qt" },
    summary: {
      en: "Install and manage GE-Proton and Wine-GE compatibility tools for Steam & Heroic.",
      "zh-CN": "可视化安装与管理 Steam / Heroic 的 GE-Proton 社区兼容层。",
    },
    flathubCategory: "Game",
    unifiedCategory: "gaming",
    developer: "DavidoTek",
    verified: true,
    monogram: "PU",
  },
  "net.lutris.Lutris": {
    app_id: "net.lutris.Lutris",
    name: "Lutris",
    shortName: { en: "Lutris", "zh-CN": "Lutris 全能游戏库" },
    summary: {
      en: "Unified PC gaming manager for Battle.net, EA App, Ubisoft, emulators, and Wine/Proton runners.",
      "zh-CN": "通吃战网、EA、育碧、复古模拟器与独立 Windows 游戏的开源游戏管家。",
    },
    flathubCategory: "Game",
    unifiedCategory: "gaming",
    developer: "Lutris Team",
    verified: true,
    monogram: "LT",
  },
  "com.usebottles.bottles": {
    app_id: "com.usebottles.bottles",
    name: "Bottles",
    shortName: { en: "Bottles", "zh-CN": "Bottles (Windows 容器)" },
    summary: {
      en: "Clean sandboxed environments to run Windows apps and games effortlessly on Linux.",
      "zh-CN": "用清爽隔离容器在 Linux 上流畅运行各类 Windows 专属软件与游戏。",
    },
    flathubCategory: "Game",
    unifiedCategory: "gaming",
    developer: "Bottles Developers",
    verified: true,
    monogram: "BT",
  },
  "org.prismlauncher.PrismLauncher": {
    app_id: "org.prismlauncher.PrismLauncher",
    name: "Prism Launcher",
    shortName: { en: "Prism Launcher", "zh-CN": "Prism Launcher (MC)" },
    summary: {
      en: "Open-source Minecraft Java Edition launcher with 1-click Modrinth & CurseForge modpacks.",
      "zh-CN": "口碑极佳的开源 Minecraft 启动器，支持一键下载整合包与多版本 Java 管理。",
    },
    flathubCategory: "Game",
    unifiedCategory: "gaming",
    developer: "Prism Launcher",
    verified: true,
    monogram: "PL",
  },
  "com.moonlight_stream.Moonlight": {
    app_id: "com.moonlight_stream.Moonlight",
    name: "Moonlight",
    shortName: { en: "Moonlight", "zh-CN": "Moonlight 串流" },
    summary: {
      en: "Ultra-low-latency 4K/120Hz game streaming client for Sunshine and NVIDIA GameStream hosts.",
      "zh-CN": "超低延迟 4K/120Hz 远程游戏串流客户端，完美搭配 Sunshine 主机。",
    },
    flathubCategory: "Game",
    unifiedCategory: "gaming",
    developer: "Moonlight Game Streaming",
    verified: true,
    monogram: "ML",
  },
  "com.obsproject.Studio": {
    app_id: "com.obsproject.Studio",
    name: "OBS Studio",
    shortName: { en: "OBS Studio", "zh-CN": "OBS 录屏直播" },
    summary: {
      en: "Hardware-accelerated screen recording and live streaming studio.",
      "zh-CN": "专业开源高清录屏与直播推流工作站（支持 PipeWire / Wayland）。",
    },
    flathubCategory: "AudioVideo",
    unifiedCategory: "dev_creator",
    developer: "OBS Project",
    verified: true,
    monogram: "OB",
  },
  "org.gimp.GIMP": {
    app_id: "org.gimp.GIMP",
    name: "GIMP",
    shortName: { en: "GIMP", "zh-CN": "GIMP 图像编辑" },
    summary: {
      en: "Versatile raster image editor and photo retouching studio.",
      "zh-CN": "功能强大的开源图像合成与照片精修工具。",
    },
    flathubCategory: "Graphics",
    unifiedCategory: "dev_creator",
    developer: "GIMP Team",
    verified: true,
    monogram: "GM",
  },
  "org.kde.krita": {
    app_id: "org.kde.krita",
    name: "Krita",
    shortName: { en: "Krita", "zh-CN": "Krita 数字绘画" },
    summary: {
      en: "Professional digital painting, concept art, and 2D animation studio.",
      "zh-CN": "专业级开源数位板插画、概念设计与 2D 逐帧动画创作软件。",
    },
    flathubCategory: "Graphics",
    unifiedCategory: "dev_creator",
    developer: "KDE",
    verified: true,
    monogram: "KR",
  },
  "org.blender.Blender": {
    app_id: "org.blender.Blender",
    name: "Blender",
    shortName: { en: "Blender", "zh-CN": "Blender 3D" },
    summary: {
      en: "3D modeling, animation, rendering, and VFX creation suite.",
      "zh-CN": "开源三维建模、动画渲染与视觉特效创作套件。",
    },
    flathubCategory: "Graphics",
    unifiedCategory: "dev_creator",
    developer: "Blender Foundation",
    verified: true,
    monogram: "BL",
  },
  "md.obsidian.Obsidian": {
    app_id: "md.obsidian.Obsidian",
    name: "Obsidian",
    shortName: { en: "Obsidian", "zh-CN": "Obsidian 笔记" },
    summary: {
      en: "Private Markdown knowledge base stored in local plain-text folders.",
      "zh-CN": "基于本地纯文本目录的双链 Markdown 知识库与第二大脑。",
    },
    flathubCategory: "Office",
    unifiedCategory: "dev_creator",
    developer: "Obsidian",
    verified: true,
    monogram: "OD",
  },
  "com.usebruno.Bruno": {
    app_id: "com.usebruno.Bruno",
    name: "Bruno",
    shortName: { en: "Bruno API", "zh-CN": "Bruno 接口调试" },
    summary: {
      en: "Fast, offline-first, Git-friendly open-source API client for REST & GraphQL.",
      "zh-CN": "纯本地离线、原生支持 Git 版本控制的开源 API 接口调试工具（替代 Postman）。",
    },
    flathubCategory: "Development",
    unifiedCategory: "dev_creator",
    developer: "Bruno",
    verified: true,
    monogram: "BN",
  },
  "io.podman_desktop.PodmanDesktop": {
    app_id: "io.podman_desktop.PodmanDesktop",
    name: "Podman Desktop",
    shortName: { en: "Podman Desktop", "zh-CN": "Podman 容器桌面" },
    summary: {
      en: "Graphical dashboard for rootless containers, Compose, and local Kubernetes clusters.",
      "zh-CN": "开源无守护进程容器与本地 Kubernetes 可视化管理工作台（兼容 Docker 命令）。",
    },
    flathubCategory: "Development",
    unifiedCategory: "dev_creator",
    developer: "Red Hat",
    verified: true,
    monogram: "PD",
  },
  "com.github.tchx84.Flatseal": {
    app_id: "com.github.tchx84.Flatseal",
    name: "Flatseal",
    shortName: { en: "Flatseal", "zh-CN": "Flatseal 权限管家" },
    summary: {
      en: "Review and customize Flatpak sandbox permissions (folders, GPUs, devices, network) visually.",
      "zh-CN": "可视化查看与管理所有 Flatpak 应用的磁盘目录、显卡与外设沙盒权限。",
    },
    flathubCategory: "Utility",
    unifiedCategory: "dev_creator",
    developer: "Martín Abente Lahaye",
    verified: true,
    monogram: "FS",
  },
  "com.qq.QQ": {
    app_id: "com.qq.QQ",
    name: "Tencent QQ",
    shortName: { en: "QQ", "zh-CN": "腾讯 QQ" },
    summary: {
      en: "Tencent QQ instant messaging desktop client for Linux.",
      "zh-CN": "基于全新架构的腾讯 QQ 官方 Linux 桌面版。",
    },
    flathubCategory: "Network",
    unifiedCategory: "social_office",
    developer: "Tencent",
    verified: false,
    monogram: "QQ",
    cnScoped: true,
  },
  "com.wps.Office": {
    app_id: "com.wps.Office",
    name: "WPS Office",
    shortName: { en: "WPS Office", "zh-CN": "WPS Office" },
    summary: {
      en: "Office suite tailored for Chinese document formatting and templates.",
      "zh-CN": "高度契合国内公文排版习惯的文字、表格、演示与 PDF 办公套件。",
    },
    flathubCategory: "Office",
    unifiedCategory: "social_office",
    developer: "Kingsoft",
    verified: false,
    monogram: "WP",
    cnScoped: true,
  },
};

export const CURATED_NATIVE_META: Record<
  string,
  {
    shortName: { en: string; "zh-CN": string };
    unifiedCategory: Exclude<UnifiedAppCategory, "all">;
    monogram: string;
  }
> = {
  chrome: {
    shortName: { en: "Google Chrome", "zh-CN": "Google Chrome" },
    unifiedCategory: "browser",
    monogram: "GC",
  },
  vscode: {
    shortName: { en: "VS Code", "zh-CN": "VS Code" },
    unifiedCategory: "dev_creator",
    monogram: "VS",
  },
  steam: {
    shortName: { en: "Steam (Proton)", "zh-CN": "Steam (Proton)" },
    unifiedCategory: "gaming",
    monogram: "ST",
  },
  wechat: {
    shortName: { en: "WeChat", "zh-CN": "微信 (官方原生)" },
    unifiedCategory: "social_office",
    monogram: "WC",
  },
};

export function buildInitialSeededFlatpaks(
  lang: "en" | "zh-CN" = "en",
): Record<string, FlathubAppCard> {
  const out: Record<string, FlathubAppCard> = {};
  for (const seed of Object.values(PRESET_FLATPAK_SEEDS)) {
    out[seed.app_id] = {
      app_id: seed.app_id,
      name: lang === "zh-CN" ? seed.shortName["zh-CN"] : seed.name,
      summary: seed.summary[lang] ?? seed.summary.en,
      icon_url: null,
      category: seed.flathubCategory,
      developer: seed.developer,
      verified: seed.verified,
    };
  }
  return out;
}

export function mapCuratedCategoryToUnified(
  appId: string,
  rawCategory: string,
): Exclude<UnifiedAppCategory, "all"> {
  if (CURATED_NATIVE_META[appId]) {
    return CURATED_NATIVE_META[appId].unifiedCategory;
  }
  switch (rawCategory.toLowerCase()) {
    case "browser":
      return "browser";
    case "communication":
    case "office":
      return "social_office";
    case "gaming":
      return "gaming";
    case "developer":
    case "graphics":
      return "dev_creator";
    default:
      return "media";
  }
}

export function mapFlathubCategoryToUnified(
  appId: string,
  rawCategory?: string | null,
): Exclude<UnifiedAppCategory, "all"> {
  if (PRESET_FLATPAK_SEEDS[appId]) {
    return PRESET_FLATPAK_SEEDS[appId].unifiedCategory;
  }
  const lowerId = appId.toLowerCase();
  if (
    lowerId.includes("firefox") ||
    lowerId.includes("chromium") ||
    lowerId.includes("brave") ||
    lowerId.includes("zen_browser") ||
    lowerId.includes("librewolf")
  ) {
    return "browser";
  }
  const cat = (rawCategory ?? "").toLowerCase();
  if (cat.includes("game")) return "gaming";
  if (
    cat.includes("development") ||
    cat.includes("graphics") ||
    lowerId.includes("krita") ||
    lowerId.includes("obsproject") ||
    lowerId.includes("obsidian")
  ) {
    return "dev_creator";
  }
  if (cat.includes("audiovideo") || cat.includes("music") || cat.includes("video")) {
    return "media";
  }
  if (cat.includes("office") || cat.includes("network") || cat.includes("utility")) {
    return "social_office";
  }
  return "social_office";
}

export function deriveMonogram(name: string, fallbackId?: string): string {
  const cleaned = name.trim();
  if (!cleaned) {
    return (fallbackId ?? "AP").slice(0, 2).toUpperCase();
  }
  if (/[\u4e00-\u9fff]/.test(cleaned)) {
    const cjk = cleaned.match(/[\u4e00-\u9fff]/g);
    if (cjk && cjk.length >= 2) return `${cjk[0]}${cjk[1]}`;
    if (cjk && cjk.length === 1) return cjk[0];
  }
  const words = cleaned.split(/[\s.-]+/).filter(Boolean);
  if (words.length >= 2) {
    return `${words[0][0]}${words[1][0]}`.toUpperCase();
  }
  return cleaned.slice(0, 2).toUpperCase();
}
