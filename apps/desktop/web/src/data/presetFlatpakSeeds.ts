import type { FlathubAppCard } from "../types/gfl";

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
 * Complete static frame-0 metadata for all 12 Flatpak IDs referenced in `catalog/catalog.v1.json`
 * (`curated_presets`), preventing raw reverse-DNS IDs (`net.davidotek.pupgui2`, etc.) from ever
 * showing when offline or before Flathub search results arrive, without touching signed `catalog.v1.json`.
 */
export const PRESET_FLATPAK_SEEDS: Record<string, SeededAppMeta> = {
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
