import type { UiLang } from "../i18n/index.ts";
import type { GflRecipe, ImePreset, RegionProfile } from "../types/gfl.ts";

export interface FeaturedRecipeTemplate {
  id: "cs_ai_dev" | "steam_gamer" | "everyday_study" | "lab_minimal";
  badge: Record<UiLang, string>;
  title: Record<UiLang, string>;
  subtitle: Record<UiLang, string>;
  build: (region: RegionProfile, lang: UiLang) => GflRecipe;
}

function imeForRegion(region: RegionProfile): ImePreset {
  switch (region) {
    case "cn":
      return "pinyin";
    case "jp":
      return "mozc";
    case "kr":
      return "hangul";
    default:
      return "none";
  }
}

export const FEATURED_RECIPE_TEMPLATES: FeaturedRecipeTemplate[] = [
  {
    id: "cs_ai_dev",
    badge: {
      en: "CS & AI Dev",
      "zh-CN": "计科 / AI 开发双系统",
    },
    title: {
      en: "Ubuntu 26.04 Dev Workstation",
      "zh-CN": "Ubuntu 26.04 开发与科研主力",
    },
    subtitle: {
      en: "Signed Secure Boot NVIDIA, Git/C++/Python/ripgrep toolchain, VS Code & everyday essentials.",
      "zh-CN": "免关 Secure Boot 直驱 NVIDIA 独显，预装编译链、VS Code、浏览器与输入法。",
    },
    build: (region, lang) => ({
      schema_version: 1,
      name:
        lang === "zh-CN"
          ? "计科 / AI 开发双系统方案"
          : "CS & AI Developer Workstation",
      description:
        lang === "zh-CN"
          ? "Ubuntu 26.04 LTS + 签名独显驱动 + 编译工具链 + VS Code"
          : "Ubuntu 26.04 LTS + Signed NVIDIA + Dev Toolchain + VS Code",
      distro_id: "ubuntu-26.04-lts-desktop",
      include_live_entry: true,
      region_profile: region,
      experience: {
        ime_preset: imeForRegion(region),
        cjk_font_tuning: region !== "global",
        auto_gpu_driver: true,
        multimedia_codecs: true,
        gaming_ready: false,
        windows_like_desktop: true,
        dev_toolchain: true,
      },
      software: {
        preset_ids: region === "cn" ? ["everyday", "cn_daily"] : ["everyday"],
        curated_ids: ["vscode"],
        flatpak_ids: ["com.getpostman.Postman"],
      },
    }),
  },
  {
    id: "steam_gamer",
    badge: {
      en: "165Hz PC Gamer",
      "zh-CN": "Steam 3A 满血玩家",
    },
    title: {
      en: "Fedora KDE 45 Gaming Rig",
      "zh-CN": "Fedora KDE 45 高刷游戏主机",
    },
    subtitle: {
      en: "Wayland VRR, 32-bit Vulkan, GameMode, MangoHud, Steam, ProtonUp-Qt, Heroic & Discord.",
      "zh-CN": "原生底部任务栏与 Wayland VRR 可变刷新率，配齐 Steam、ProtonUp-Qt、帧率监控与语音。",
    },
    build: (region, lang) => ({
      schema_version: 1,
      name:
        lang === "zh-CN"
          ? "Fedora KDE 高刷 Steam 游戏方案"
          : "Fedora KDE 45 Steam & Proton Rig",
      description:
        lang === "zh-CN"
          ? "Fedora KDE 45 + Wayland VRR + Steam + ProtonUp-Qt + 游戏运行库"
          : "Fedora KDE 45 + Wayland VRR + Steam + ProtonUp-Qt + Gaming Runtime",
      distro_id: "fedora-kde-45",
      include_live_entry: true,
      region_profile: region,
      experience: {
        ime_preset: imeForRegion(region),
        cjk_font_tuning: region !== "global",
        auto_gpu_driver: true,
        multimedia_codecs: true,
        gaming_ready: true,
        windows_like_desktop: true,
        dev_toolchain: false,
      },
      software: {
        preset_ids: ["everyday", "gaming"],
        curated_ids: ["steam"],
        flatpak_ids: ["net.davidotek.pupgui2", "com.obsproject.Studio"],
      },
    }),
  },
  {
    id: "everyday_study",
    badge: {
      en: "Everyday & Office",
      "zh-CN": "轻薄本办公与网课",
    },
    title: {
      en: "Familiar Windows-Like Desktop",
      "zh-CN": "类 Windows 零门槛日常桌面",
    },
    subtitle: {
      en: "Bottom taskbar, Chrome, office suite, MP4/HEVC codecs, crisp CJK fonts & zero clutter.",
      "zh-CN": "熟悉的底部任务栏、Chrome、办公文档、全格式影音解码与高清中文字体。",
    },
    build: (region, lang) => ({
      schema_version: 1,
      name:
        lang === "zh-CN"
          ? "轻薄本日常办公与网课方案"
          : "Everyday Study & Office Laptop",
      description:
        lang === "zh-CN"
          ? "Ubuntu 26.04 LTS + 类 Windows 任务栏 + 常用办公影音套装"
          : "Ubuntu 26.04 LTS + Windows-like Dock + Everyday Office & Media",
      distro_id: "ubuntu-26.04-lts-desktop",
      include_live_entry: true,
      region_profile: region,
      experience: {
        ime_preset: imeForRegion(region),
        cjk_font_tuning: true,
        auto_gpu_driver: true,
        multimedia_codecs: true,
        gaming_ready: false,
        windows_like_desktop: true,
        dev_toolchain: false,
      },
      software: {
        preset_ids: region === "cn" ? ["everyday", "cn_daily"] : ["everyday"],
        curated_ids: ["chrome"],
        flatpak_ids: ["org.onlyoffice.desktopeditors"],
      },
    }),
  },
  {
    id: "lab_minimal",
    badge: {
      en: "Lab & Minimal",
      "zh-CN": "纯净实验机 / 机房环境",
    },
    title: {
      en: "Clean CLI & Lab Base",
      "zh-CN": "零预装纯净开发基线",
    },
    subtitle: {
      en: "Zero third-party desktop bloat; ships compilers, Git, Python venv, tmux & JetBrains Mono.",
      "zh-CN": "不装任何多余第三方桌面软件，仅配齐底层编译链、镜像加速与终端工具，适合机房统一分发。",
    },
    build: (region, lang) => ({
      schema_version: 1,
      name:
        lang === "zh-CN"
          ? "高校机房 / 纯净实验基线方案"
          : "Clean Lab & Minimal CLI Base",
      description:
        lang === "zh-CN"
          ? "Ubuntu 26.04 LTS 纯净桌面 + 基础编译链与终端套件"
          : "Ubuntu 26.04 LTS clean desktop + core compiler & terminal toolchain",
      distro_id: "ubuntu-26.04-lts-desktop",
      include_live_entry: true,
      region_profile: region,
      experience: {
        ime_preset: imeForRegion(region),
        cjk_font_tuning: region !== "global",
        auto_gpu_driver: true,
        multimedia_codecs: false,
        gaming_ready: false,
        windows_like_desktop: true,
        dev_toolchain: true,
      },
      software: {
        preset_ids: [],
        curated_ids: [],
        flatpak_ids: [],
      },
    }),
  },
];
