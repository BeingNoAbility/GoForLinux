import type { UiLang } from "../i18n/index.ts";
import type { GflRecipe, ImePreset, RegionProfile } from "../types/gfl.ts";

export interface FeaturedRecipeContext {
  region: RegionProfile;
  locale: string;
  imePreset: ImePreset;
  cjkFontTuning: boolean;
  uiLang: UiLang;
}

export interface FeaturedRecipeTemplate {
  id: "cs_ai_dev" | "steam_gamer" | "everyday_study" | "lab_minimal";
  badge: Record<UiLang, string>;
  title: Record<UiLang, string>;
  subtitle: Record<UiLang, string>;
  build: (ctx: FeaturedRecipeContext) => GflRecipe;
}

function prefersCnDaily(ctx: Pick<FeaturedRecipeContext, "locale" | "region">): boolean {
  return ctx.locale.toLowerCase().startsWith("zh_cn") || ctx.region === "cn";
}

export const FEATURED_RECIPE_TEMPLATES: FeaturedRecipeTemplate[] = [
  {
    id: "cs_ai_dev",
    badge: {
      en: "CS & AI Dev",
      "zh-CN": "计科 / AI 开发双系统",
      "ja-JP": "CS・AI開発",
      "ko-KR": "CS / AI 개발 듀얼부팅",
    },
    title: {
      en: "Ubuntu 26.04 Dev Workstation",
      "zh-CN": "Ubuntu 26.04 开发与科研主力",
      "ja-JP": "Ubuntu 26.04 開発ワークステーション",
      "ko-KR": "Ubuntu 26.04 개발 워크스테이션",
    },
    subtitle: {
      en: "Signed Secure Boot NVIDIA, Git/C++/Python/ripgrep toolchain, VS Code & everyday essentials.",
      "zh-CN":
        "免关 Secure Boot 直驱 NVIDIA 独显，预装编译链、VS Code、浏览器与输入法。",
      "ja-JP":
        "Secure Boot対応NVIDIA署名ドライバ、Git/C++/Python開発環境、VS Code、定番アプリ。",
      "ko-KR":
        "Secure Boot 서명 NVIDIA 드라이버, Git/C++/Python 툴체인, VS Code 및 필수 앱.",
    },
    build: (ctx) => {
      const { region, uiLang: lang, imePreset, cjkFontTuning } = ctx;
      return {
        schema_version: 1,
        name:
          lang === "zh-CN"
            ? "计科 / AI 开发双系统方案"
            : lang === "ja-JP"
              ? "CS・AI開発ワークステーション"
              : lang === "ko-KR"
                ? "CS / AI 개발자 워크스테이션"
                : "CS & AI Developer Workstation",
        description:
          lang === "zh-CN"
            ? "Ubuntu 26.04 LTS + 签名独显驱动 + 编译工具链 + VS Code"
            : lang === "ja-JP"
              ? "Ubuntu 26.04 LTS + 署名済みNVIDIA + 開発ツールチェーン + VS Code"
              : lang === "ko-KR"
                ? "Ubuntu 26.04 LTS + 서명된 NVIDIA + 개발 툴체인 + VS Code"
                : "Ubuntu 26.04 LTS + Signed NVIDIA + Dev Toolchain + VS Code",
        distro_id: "ubuntu-26.04-lts-desktop",
        include_live_entry: true,
        region_profile: region,
        experience: {
          ime_preset: imePreset,
          cjk_font_tuning: cjkFontTuning,
          auto_gpu_driver: true,
          multimedia_codecs: true,
          gaming_ready: false,
          windows_like_desktop: true,
          dev_toolchain: true,
        },
        software: {
          preset_ids: prefersCnDaily(ctx)
            ? ["everyday", "cn_daily"]
            : ["everyday"],
          curated_ids: ["vscode"],
          flatpak_ids: ["com.getpostman.Postman"],
        },
      };
    },
  },
  {
    id: "steam_gamer",
    badge: {
      en: "165Hz PC Gamer",
      "zh-CN": "Steam 3A 满血玩家",
      "ja-JP": "165Hz PCゲーマー",
      "ko-KR": "165Hz Steam 게이머",
    },
    title: {
      en: "Bazzite KDE Gaming Rig",
      "zh-CN": "Bazzite KDE 满血游戏主机",
      "ja-JP": "Bazzite KDE ゲーミングPC",
      "ko-KR": "Bazzite KDE 고주사율 게이밍 PC",
    },
    subtitle: {
      en: "Pre-baked Steam, Proton, Wayland VRR, GameMode, MangoHud, ProtonUp-Qt, Heroic & Discord.",
      "zh-CN":
        "原生内置 Steam、Proton、Wayland VRR 可变刷新率与手柄驱动，开箱即玩 3A 大作。",
      "ja-JP":
        "Steam・Proton・Wayland VRR・GameMode・MangoHud・ProtonUp-Qt・Discordを標準搭載。",
      "ko-KR":
        "Steam, Proton, Wayland VRR, GameMode, MangoHud, ProtonUp-Qt 및 Discord 기본 탑재.",
    },
    build: (ctx) => {
      const { region, uiLang: lang, imePreset, cjkFontTuning } = ctx;
      return {
        schema_version: 1,
        name:
          lang === "zh-CN"
            ? "Bazzite KDE 高刷 Steam 游戏方案"
            : lang === "ja-JP"
              ? "Bazzite KDE Steamゲーミング構成"
              : lang === "ko-KR"
                ? "Bazzite KDE Steam & Proton 게이밍 구성"
                : "Bazzite KDE Steam & Proton Rig",
        description:
          lang === "zh-CN"
            ? "Bazzite KDE (Atomic) + 预装 Steam / Wayland VRR + ProtonUp-Qt"
            : lang === "ja-JP"
              ? "Bazzite KDE (Atomic) + Steam / Wayland VRR + ProtonUp-Qt"
              : lang === "ko-KR"
                ? "Bazzite KDE (Atomic) + Steam / Wayland VRR + ProtonUp-Qt"
                : "Bazzite KDE (Atomic) + Pre-baked Steam / Wayland VRR + ProtonUp-Qt",
        distro_id: "bazzite-kde",
        include_live_entry: true,
        region_profile: region,
        experience: {
          ime_preset: imePreset,
          cjk_font_tuning: cjkFontTuning,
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
      };
    },
  },
  {
    id: "everyday_study",
    badge: {
      en: "Everyday & Office",
      "zh-CN": "轻薄本办公与网课",
      "ja-JP": "普段使い＆オフィス",
      "ko-KR": "일상 노트북 & 오피스",
    },
    title: {
      en: "Familiar Windows-Like Desktop",
      "zh-CN": "类 Windows 零门槛日常桌面",
      "ja-JP": "Windows感覚の快適デスクトップ",
      "ko-KR": "Windows처럼 익숙한 일상 데스크톱",
    },
    subtitle: {
      en: "Bottom taskbar, Chrome, office suite, MP4/HEVC codecs, crisp CJK fonts & zero clutter.",
      "zh-CN":
        "熟悉的底部任务栏、Chrome、办公文档、全格式影音解码与高清中文字体。",
      "ja-JP":
        "下部タスクバー、Chrome、オフィススイート、動画コーデック、美しい日本語フォント。",
      "ko-KR":
        "하단 작업 표시줄, Chrome, 오피스 제품군, MP4/HEVC 코덱 및 선명한 한글 글꼴.",
    },
    build: (ctx) => {
      const { region, uiLang: lang, imePreset } = ctx;
      return {
        schema_version: 1,
        name:
          lang === "zh-CN"
            ? "轻薄本日常办公与网课方案"
            : lang === "ja-JP"
              ? "普段使い・学習・オフィスPC構成"
              : lang === "ko-KR"
                ? "일상 학습 및 오피스 노트북 구성"
                : "Everyday Study & Office Laptop",
        description:
          lang === "zh-CN"
            ? "Ubuntu 26.04 LTS + 类 Windows 任务栏 + 常用办公影音套装"
            : lang === "ja-JP"
              ? "Ubuntu 26.04 LTS + Windows風タスクバー + オフィス＆メディア定番"
              : lang === "ko-KR"
                ? "Ubuntu 26.04 LTS + Windows 스타일 독 + 일상 오피스 및 미디어"
                : "Ubuntu 26.04 LTS + Windows-like Dock + Everyday Office & Media",
        distro_id: "ubuntu-26.04-lts-desktop",
        include_live_entry: true,
        region_profile: region,
        experience: {
          ime_preset: imePreset,
          cjk_font_tuning: true,
          auto_gpu_driver: true,
          multimedia_codecs: true,
          gaming_ready: false,
          windows_like_desktop: true,
          dev_toolchain: false,
        },
        software: {
          preset_ids: prefersCnDaily(ctx)
            ? ["everyday", "cn_daily"]
            : ["everyday"],
          curated_ids: ["chrome"],
          flatpak_ids: ["org.onlyoffice.desktopeditors"],
        },
      };
    },
  },
  {
    id: "lab_minimal",
    badge: {
      en: "Lab & Minimal",
      "zh-CN": "纯净实验机 / 机房环境",
      "ja-JP": "研究室・ミニマル構成",
      "ko-KR": "실습실 / 미니멀 베이스",
    },
    title: {
      en: "Clean CLI & Lab Base",
      "zh-CN": "零预装纯净开发基线",
      "ja-JP": "クリーンCLI＆研究室ベース",
      "ko-KR": "클린 CLI 및 실습실 기본 환경",
    },
    subtitle: {
      en: "Zero third-party desktop bloat; ships compilers, Git, Python venv, tmux & JetBrains Mono.",
      "zh-CN":
        "不装任何多余第三方桌面软件，仅配齐底层编译链、镜像加速与终端工具，适合机房统一分发。",
      "ja-JP":
        "余計なアプリゼロ。コンパイラ、Git、Python venv、tmux、JetBrains Monoのみを導入。",
      "ko-KR":
        "불필요한 타사 앱 없이 컴파일러, Git, Python venv, tmux 및 JetBrains Mono만 구성.",
    },
    build: (ctx) => {
      const { region, uiLang: lang, imePreset, cjkFontTuning } = ctx;
      return {
        schema_version: 1,
        name:
          lang === "zh-CN"
            ? "高校机房 / 纯净实验基线方案"
            : lang === "ja-JP"
              ? "研究室・クリーンCLIベース構成"
              : lang === "ko-KR"
                ? "대학 실습실 / 클린 CLI 기본 구성"
                : "Clean Lab & Minimal CLI Base",
        description:
          lang === "zh-CN"
            ? "Ubuntu 26.04 LTS 纯净桌面 + 基础编译链与终端套件"
            : lang === "ja-JP"
              ? "Ubuntu 26.04 LTS クリーンデスクトップ + コンパイラ＆ターミナル環境"
              : lang === "ko-KR"
                ? "Ubuntu 26.04 LTS 클린 데스크톱 + 핵심 컴파일러 및 터미널 도구"
                : "Ubuntu 26.04 LTS clean desktop + core compiler & terminal toolchain",
        distro_id: "ubuntu-26.04-lts-desktop",
        include_live_entry: true,
        region_profile: region,
        experience: {
          ime_preset: imePreset,
          cjk_font_tuning: cjkFontTuning,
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
      };
    },
  },
];
