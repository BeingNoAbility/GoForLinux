import type { UiLang } from "../i18n/index.ts";
import type { FlathubAppCard } from "../types/gfl.ts";

export type UnifiedAppCategory =
  | "all"
  | "browser"
  | "social_office"
  | "media"
  | "gaming"
  | "dev_creator";

export interface LocalizedSeedText {
  en: string;
  "zh-CN": string;
  "ja-JP": string;
  "ko-KR": string;
}

export interface SeededAppMeta {
  app_id: string;
  name: string;
  shortName: LocalizedSeedText;
  summary: LocalizedSeedText;
  flathubCategory: string;
  unifiedCategory: Exclude<UnifiedAppCategory, "all">;
  developer: string;
  verified: boolean;
  monogram: string;
  cnScoped?: boolean;
}

export function resolveSeedText(
  map: LocalizedSeedText,
  lang: UiLang,
  fallback?: string,
): string {
  return map[lang] ?? fallback ?? map.en;
}

/**
 * Complete static frame-0 metadata for 30 curated Flathub apps (all preset bundle members
 * in `catalog/catalog.v1.json`, featured recipe members including Postman & ONLYOFFICE,
 * plus top community essentials across browsers, gaming, dev/containers, LAN file transfer,
 * and media). Renders crisp 4-language cards offline at frame 0 — and preserves localized
 * `shortName` & `summary` even after live Flathub `icon_url` hydration completes.
 */
export const PRESET_FLATPAK_SEEDS: Record<string, SeededAppMeta> = {
  "org.mozilla.firefox": {
    app_id: "org.mozilla.firefox",
    name: "Mozilla Firefox",
    shortName: {
      en: "Firefox",
      "zh-CN": "Firefox 火狐浏览器",
      "ja-JP": "Firefox ブラウザ",
      "ko-KR": "Firefox 브라우저",
    },
    summary: {
      en: "Fast, privacy-first open-source browser with native Wayland hardware acceleration.",
      "zh-CN": "注重隐私的开源主力浏览器，原生支持 Wayland 高刷与硬件视频解码。",
      "ja-JP":
        "プライバシー重視の高速オープンソースブラウザ。Waylandハードウェア支援にネイティブ対応。",
      "ko-KR":
        "프라이버시 중심의 오픈소스 브라우저로 네이티브 Wayland 하드웨어 가속을 지원합니다.",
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
    shortName: {
      en: "Brave",
      "zh-CN": "Brave 浏览器",
      "ja-JP": "Brave ブラウザ",
      "ko-KR": "Brave 브라우저",
    },
    summary: {
      en: "Chromium-compatible browser with built-in ad, tracker, and fingerprint blocking.",
      "zh-CN": "兼容 Chrome 扩展生态，内置广告与追踪器拦截的高速隐私浏览器。",
      "ja-JP":
        "Chrome拡張に対応し、広告・トラッカーブロックを標準搭載した高速ブラウザ。",
      "ko-KR":
        "Chrome 확장 프로그램과 호환되며 광고·추적기 차단 기능을 내장한 고속 브라우저.",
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
    shortName: {
      en: "Zen Browser",
      "zh-CN": "Zen 垂直标签浏览器",
      "ja-JP": "Zen 垂直タブブラウザ",
      "ko-KR": "Zen 브라우저",
    },
    summary: {
      en: "Modern vertical-tab workspace browser built on the Firefox engine.",
      "zh-CN": "基于 Firefox 内核的现代垂直标签与多工作区效率浏览器。",
      "ja-JP": "Firefoxエンジンを採用したモダンな垂直タブ＆ワークスペースブラウザ。",
      "ko-KR": "Firefox 엔진 기반의 모던 수직 탭 및 워크스페이스 브라우저.",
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
    shortName: {
      en: "VLC Player",
      "zh-CN": "VLC 播放器",
      "ja-JP": "VLC メディアプレイヤー",
      "ko-KR": "VLC 미디어 플레이어",
    },
    summary: {
      en: "Universal media player for almost any video or audio format.",
      "zh-CN": "全能开源音视频播放器，几乎通吃所有本地与流媒体格式。",
      "ja-JP": "あらゆる動画・音声フォーマットを再生できる定番メディアプレイヤー。",
      "ko-KR": "거의 모든 동영상 및 오디오 형식을 재생하는 만능 오픈소스 미디어 플레이어.",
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
    shortName: {
      en: "Spotify",
      "zh-CN": "Spotify 音乐",
      "ja-JP": "Spotify 音楽",
      "ko-KR": "Spotify 뮤직",
    },
    summary: {
      en: "Music and podcast streaming desktop player with media-key integration.",
      "zh-CN": "全球正版流媒体音乐与播客桌面客户端，支持系统媒体快捷键控制。",
      "ja-JP": "メディアキー連携に対応した音楽＆ポッドキャスト配信プレイヤー。",
      "ko-KR": "미디어 키 연동을 지원하는 음악 및 팟캐스트 스트리밍 데스크톱 클라이언트.",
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
    shortName: {
      en: "LibreOffice",
      "zh-CN": "LibreOffice 办公",
      "ja-JP": "LibreOffice オフィス",
      "ko-KR": "LibreOffice 오피스",
    },
    summary: {
      en: "Full office suite compatible with Word, Excel, and PowerPoint documents.",
      "zh-CN": "完整开源办公套件，原生兼容 Word、Excel 与 PPT 文档。",
      "ja-JP":
        "Word、Excel、PowerPoint 文書と高い互換性を持つオープンソース統合オフィス。",
      "ko-KR":
        "Word, Excel 및 PowerPoint 문서와 호환되는 오픈소스 오피스 제품군.",
    },
    flathubCategory: "Office",
    unifiedCategory: "social_office",
    developer: "The Document Foundation",
    verified: true,
    monogram: "LO",
  },
  "org.onlyoffice.desktopeditors": {
    app_id: "org.onlyoffice.desktopeditors",
    name: "ONLYOFFICE Desktop Editors",
    shortName: {
      en: "ONLYOFFICE",
      "zh-CN": "ONLYOFFICE 办公套件",
      "ja-JP": "ONLYOFFICE オフィス",
      "ko-KR": "ONLYOFFICE 오피스",
    },
    summary: {
      en: "Clean tabbed office suite with high Microsoft Word (.docx), Excel (.xlsx), and PowerPoint (.pptx) layout fidelity.",
      "zh-CN":
        "界面现代的多标签开源办公套件，原生基于 OOXML 格式，对微软 Word/Excel/PPT 排版还原度极高。",
      "ja-JP":
        "Microsoft Word・Excel・PowerPoint 形式 (.docx/.xlsx/.pptx) のレイアウト再現性に優れた統合オフィス。",
      "ko-KR":
        "Microsoft Word, Excel, PowerPoint(.docx/.xlsx/.pptx) 레이아웃 호환성이 뛰어난 탭 기반 오피스 제품군.",
    },
    flathubCategory: "Office",
    unifiedCategory: "social_office",
    developer: "Ascensio System SIA",
    verified: true,
    monogram: "OO",
  },
  "com.bitwarden.desktop": {
    app_id: "com.bitwarden.desktop",
    name: "Bitwarden",
    shortName: {
      en: "Bitwarden",
      "zh-CN": "Bitwarden 密码库",
      "ja-JP": "Bitwarden パスワード管理",
      "ko-KR": "Bitwarden 비밀번호 관리",
    },
    summary: {
      en: "Open-source cross-platform password and passkey vault.",
      "zh-CN": "开源跨平台密码与通行密钥管理器。",
      "ja-JP": "オープンソースのクロスプラットフォーム対応パスワード＆パスキー管理。",
      "ko-KR": "오픈소스 크로스 플랫폼 비밀번호 및 패스키 보관함.",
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
    shortName: {
      en: "LocalSend",
      "zh-CN": "LocalSend 局域网快传",
      "ja-JP": "LocalSend (LAN転送)",
      "ko-KR": "LocalSend 로컬 전송",
    },
    summary: {
      en: "Open-source AirDrop alternative for instant LAN file sharing across Windows, Linux, iOS, and Android.",
      "zh-CN": "免外网局域网互传神器，在 Windows、Linux、iPhone 与安卓间秒传大文件。",
      "ja-JP":
        "インターネット不要でWindows・Linux・iOS・Android間で高速ファイル共有できるAirDrop代替ツール。",
      "ko-KR":
        "인터넷 없이 Windows, Linux, iOS, Android 간 대용량 파일을 즉시 전송하는 오픈소스 AirDrop 대안.",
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
    shortName: {
      en: "Telegram",
      "zh-CN": "Telegram 桌面版",
      "ja-JP": "Telegram デスクトップ",
      "ko-KR": "Telegram 데스크톱",
    },
    summary: {
      en: "Fast, cloud-synced instant messaging desktop client.",
      "zh-CN": "轻量流畅的跨平台即时通讯与频道订阅桌面客户端。",
      "ja-JP": "高速・クラウド同期対応のインスタントメッセージングクライアント。",
      "ko-KR": "빠르고 가벼운 클라우드 동기화 메신저 데스크톱 클라이언트.",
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
    shortName: {
      en: "Discord",
      "zh-CN": "Discord 语音",
      "ja-JP": "Discord ボイスチャット",
      "ko-KR": "Discord 음성 채팅",
    },
    summary: {
      en: "Voice, video, and text chat for gaming communities and teams.",
      "zh-CN": "游戏开黑与开发者社区最常用的语音及文字通讯工具。",
      "ja-JP": "ゲームや開発コミュニティ定番のボイス・ビデオ・テキストチャット。",
      "ko-KR": "게이밍 및 개발자 커뮤니티를 위한 음성·영상·텍스트 채팅 앱.",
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
    shortName: {
      en: "Heroic (Epic/GOG)",
      "zh-CN": "Heroic (Epic/GOG)",
      "ja-JP": "Heroic (Epic/GOG)",
      "ko-KR": "Heroic (Epic/GOG)",
    },
    summary: {
      en: "Open-source launcher for Epic Games, GOG, and Amazon Prime Games with Wine/Proton.",
      "zh-CN":
        "一键登录畅玩 Epic、GOG 与亚马逊游戏库的开源启动器（内置 Proton 支持）。",
      "ja-JP":
        "Epic Games、GOG、Amazon Prime Games を Wine/Proton で遊べるオープンソースランチャー。",
      "ko-KR":
        "Proton을 지원하여 Epic Games, GOG, Amazon Prime 게임을 실행하는 오픈소스 런처.",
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
    shortName: {
      en: "Sunshine Host",
      "zh-CN": "Sunshine 低延迟串流",
      "ja-JP": "Sunshine 配信ホスト",
      "ko-KR": "Sunshine 스트리밍 호스트",
    },
    summary: {
      en: "Self-hosted low-latency Moonlight game streaming host with VAAPI/NVENC hardware encoding.",
      "zh-CN": "配合手机/掌机 Moonlight 实现超低延迟局域网/远程 PC 游戏串流服务端。",
      "ja-JP":
        "VAAPI/NVENCハードウェアエンコード対応の低遅延 Moonlight ゲーム配信ホスト。",
      "ko-KR":
        "VAAPI/NVENC 하드웨어 인코딩을 지원하는 초저지연 Moonlight 게임 스트리밍 호스트.",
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
    shortName: {
      en: "LACT GPU Control",
      "zh-CN": "LACT 显卡风扇与功耗",
      "ja-JP": "LACT GPU制御",
      "ko-KR": "LACT GPU 제어",
    },
    summary: {
      en: "Linux GPU control center for AMD, NVIDIA, and Intel fan curves, power limits, and telemetry.",
      "zh-CN":
        "Linux 显卡控制中心：直观调节 AMD / NVIDIA / Intel 风扇曲线、功耗墙与频率监控。",
      "ja-JP":
        "AMD / NVIDIA / Intel GPU のファンカーブ、電力制限、モニタリングを管理する制御ツール。",
      "ko-KR":
        "AMD, NVIDIA, Intel GPU의 팬 곡선, 전력 제한 및 모니터링을 제어하는 그래픽 관리 센터.",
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
    shortName: {
      en: "ProtonUp-Qt",
      "zh-CN": "ProtonUp-Qt",
      "ja-JP": "ProtonUp-Qt",
      "ko-KR": "ProtonUp-Qt",
    },
    summary: {
      en: "Install and manage GE-Proton and Wine-GE compatibility tools for Steam & Heroic.",
      "zh-CN": "可视化安装与管理 Steam / Heroic 的 GE-Proton 社区兼容层。",
      "ja-JP": "Steam や Heroic 向けの GE-Proton / Wine-GE 互換レイヤーを簡単導入・管理。",
      "ko-KR": "Steam 및 Heroic용 GE-Proton / Wine-GE 호환성 도구를 간편하게 설치·관리합니다.",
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
    shortName: {
      en: "Lutris",
      "zh-CN": "Lutris 全能游戏库",
      "ja-JP": "Lutris ゲーム管理",
      "ko-KR": "Lutris 게임 매니저",
    },
    summary: {
      en: "Unified PC gaming manager for Battle.net, EA App, Ubisoft, emulators, and Wine/Proton runners.",
      "zh-CN": "通吃战网、EA、育碧、复古模拟器与独立 Windows 游戏的开源游戏管家。",
      "ja-JP": "Battle.net、EA、Ubisoft、エミュレータ、Wine/Protonを一元管理するゲームランチャー。",
      "ko-KR": "Battle.net, EA, Ubisoft, 에뮬레이터 및 Wine/Proton 게임을 통합 관리하는 런처.",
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
    shortName: {
      en: "Bottles",
      "zh-CN": "Bottles (Windows 容器)",
      "ja-JP": "Bottles (Windows互換)",
      "ko-KR": "Bottles (Windows 컨테이너)",
    },
    summary: {
      en: "Clean sandboxed environments to run Windows apps and games effortlessly on Linux.",
      "zh-CN": "用清爽隔离容器在 Linux 上流畅运行各类 Windows 专属软件与游戏。",
      "ja-JP": "独立したクリーンなコンテナ環境で Windows アプリやゲームを手軽に実行。",
      "ko-KR": "깔끔하게 격리된 샌드박스 환경에서 Windows 전용 앱과 게임을 손쉽게 실행합니다.",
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
    shortName: {
      en: "Prism Launcher",
      "zh-CN": "Prism Launcher (MC)",
      "ja-JP": "Prism Launcher (MC)",
      "ko-KR": "Prism Launcher (MC)",
    },
    summary: {
      en: "Open-source Minecraft Java Edition launcher with 1-click Modrinth & CurseForge modpacks.",
      "zh-CN": "口碑极佳的开源 Minecraft 启动器，支持一键下载整合包与多版本 Java 管理。",
      "ja-JP": "Modrinth / CurseForge MODパック導入に対応した定番 Minecraft ランチャー。",
      "ko-KR": "Modrinth 및 CurseForge 모드팩 원클릭 설치를 지원하는 오픈소스 마인크래프트 런처.",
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
    shortName: {
      en: "Moonlight",
      "zh-CN": "Moonlight 串流",
      "ja-JP": "Moonlight ストリーム",
      "ko-KR": "Moonlight 클라이언트",
    },
    summary: {
      en: "Ultra-low-latency 4K/120Hz game streaming client for Sunshine and NVIDIA GameStream hosts.",
      "zh-CN": "超低延迟 4K/120Hz 远程游戏串流客户端，完美搭配 Sunshine 主机。",
      "ja-JP": "Sunshine ホストに対応した超低遅延 4K/120Hz リモートゲームクライアント。",
      "ko-KR": "Sunshine 호스트와 연동되는 초저지연 4K/120Hz 원격 게임 스트리밍 클라이언트.",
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
    shortName: {
      en: "OBS Studio",
      "zh-CN": "OBS 录屏直播",
      "ja-JP": "OBS Studio 録画配信",
      "ko-KR": "OBS Studio 녹화·방송",
    },
    summary: {
      en: "Hardware-accelerated screen recording and live streaming studio.",
      "zh-CN": "专业开源高清录屏与直播推流工作站（支持 PipeWire / Wayland）。",
      "ja-JP": "PipeWire / Wayland ハードウェア支援に対応した画面録画＆ライブ配信スタジオ。",
      "ko-KR": "PipeWire / Wayland 하드웨어 가속을 지원하는 화면 녹화 및 라이브 스트리밍 스튜디오.",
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
    shortName: {
      en: "GIMP",
      "zh-CN": "GIMP 图像编辑",
      "ja-JP": "GIMP 画像編集",
      "ko-KR": "GIMP 이미지 편집",
    },
    summary: {
      en: "Versatile raster image editor and photo retouching studio.",
      "zh-CN": "功能强大的开源图像合成与照片精修工具。",
      "ja-JP": "高機能なオープンソース画像編集・フォトレタッチツール。",
      "ko-KR": "강력한 오픈소스 이미지 합성 및 사진 보정 도구.",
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
    shortName: {
      en: "Krita",
      "zh-CN": "Krita 数字绘画",
      "ja-JP": "Krita ペイント",
      "ko-KR": "Krita 디지털 페인팅",
    },
    summary: {
      en: "Professional digital painting, concept art, and 2D animation studio.",
      "zh-CN": "专业级开源数位板插画、概念设计与 2D 逐帧动画创作软件。",
      "ja-JP": "イラスト制作、コンセプトアート、2Dアニメーション向け本格ペイントソフト。",
      "ko-KR": "전문가급 디지털 일러스트레이션, 컨셉 아트 및 2D 애니메이션 제작 도구.",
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
    shortName: {
      en: "Blender",
      "zh-CN": "Blender 3D",
      "ja-JP": "Blender 3DCG",
      "ko-KR": "Blender 3D 제작",
    },
    summary: {
      en: "3D modeling, animation, rendering, and VFX creation suite.",
      "zh-CN": "开源三维建模、动画渲染与视觉特效创作套件。",
      "ja-JP": "3DCGモデリング、アニメーション、レンダリング、VFX統合制作スイート。",
      "ko-KR": "3D 모델링, 애니메이션, 렌더링 및 VFX 통합 제작 스위트.",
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
    shortName: {
      en: "Obsidian",
      "zh-CN": "Obsidian 笔记",
      "ja-JP": "Obsidian ノート",
      "ko-KR": "Obsidian 노트",
    },
    summary: {
      en: "Private Markdown knowledge base stored in local plain-text folders.",
      "zh-CN": "基于本地纯文本目录的双链 Markdown 知识库与第二大脑。",
      "ja-JP": "ローカルのMarkdownフォルダで動作する高速ナレッジベース＆ノートアプリ。",
      "ko-KR": "로컬 일반 텍스트 폴더 기반으로 작동하는 프라이빗 마크다운 지식 베이스.",
    },
    flathubCategory: "Office",
    unifiedCategory: "dev_creator",
    developer: "Obsidian",
    verified: true,
    monogram: "OD",
  },
  "com.getpostman.Postman": {
    app_id: "com.getpostman.Postman",
    name: "Postman",
    shortName: {
      en: "Postman",
      "zh-CN": "Postman 接口平台",
      "ja-JP": "Postman API開発",
      "ko-KR": "Postman API 플랫폼",
    },
    summary: {
      en: "Full-featured API development, testing, and HTTP collection workspace for REST, GraphQL, and WebSockets.",
      "zh-CN":
        "业界常用的全功能 API 开发与接口联调工作台，支持 REST、GraphQL 与自动化测试集合。",
      "ja-JP":
        "REST、GraphQL、WebSocket の設計・テスト・コレクション共有に対応した定番 API 開発プラットフォーム。",
      "ko-KR":
        "REST, GraphQL 및 WebSocket 설계·테스트·컬렉션 협업을 지원하는 API 개발 워크스페이스.",
    },
    flathubCategory: "Development",
    unifiedCategory: "dev_creator",
    developer: "Postman",
    verified: false,
    monogram: "PM",
  },
  "com.usebruno.Bruno": {
    app_id: "com.usebruno.Bruno",
    name: "Bruno",
    shortName: {
      en: "Bruno API",
      "zh-CN": "Bruno 接口调试",
      "ja-JP": "Bruno APIクライアント",
      "ko-KR": "Bruno API 클라이언트",
    },
    summary: {
      en: "Fast, offline-first, Git-friendly open-source API client for REST & GraphQL.",
      "zh-CN":
        "纯本地离线、原生支持 Git 版本控制的开源 API 接口调试工具（替代 Postman）。",
      "ja-JP":
        "オフライン動作・Git管理に最適化された軽量オープンソース REST / GraphQL クライアント。",
      "ko-KR":
        "오프라인 우선 및 Git 친화적인 오픈소스 REST / GraphQL API 클라이언트.",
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
    shortName: {
      en: "Podman Desktop",
      "zh-CN": "Podman 容器桌面",
      "ja-JP": "Podman コンテナ管理",
      "ko-KR": "Podman 컨테이너 데스크톱",
    },
    summary: {
      en: "Graphical dashboard for rootless containers, Compose, and local Kubernetes clusters.",
      "zh-CN":
        "开源无守护进程容器与本地 Kubernetes 可视化管理工作台（兼容 Docker 命令）。",
      "ja-JP":
        "Rootlessコンテナ、Compose、ローカルKubernetesを視覚的に管理するGUIダッシュボード。",
      "ko-KR":
        "루트리스 컨테이너, Compose 및 로컬 Kubernetes를 시각적으로 관리하는 대시보드.",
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
    shortName: {
      en: "Flatseal",
      "zh-CN": "Flatseal 权限管家",
      "ja-JP": "Flatseal 権限管理",
      "ko-KR": "Flatseal 권한 관리",
    },
    summary: {
      en: "Review and customize Flatpak sandbox permissions (folders, GPUs, devices, network) visually.",
      "zh-CN": "可视化查看与管理所有 Flatpak 应用的磁盘目录、显卡与外设沙盒权限。",
      "ja-JP":
        "Flatpakアプリのサンドボックス権限（フォルダ、GPU、デバイス、通信）をGUIで管理。",
      "ko-KR":
        "Flatpak 앱의 샌드박스 권한(폴더, GPU, 장치, 네트워크)을 시각적으로 관리합니다.",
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
    shortName: {
      en: "QQ",
      "zh-CN": "腾讯 QQ",
      "ja-JP": "Tencent QQ",
      "ko-KR": "Tencent QQ",
    },
    summary: {
      en: "Tencent QQ instant messaging desktop client for Linux.",
      "zh-CN": "基于全新架构的腾讯 QQ 官方 Linux 桌面版。",
      "ja-JP": "Tencent QQ 公式 Linux デスクトップクライアント。",
      "ko-KR": "Tencent QQ 공식 Linux 데스크톱 메신저 클라이언트.",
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
    shortName: {
      en: "WPS Office",
      "zh-CN": "WPS Office",
      "ja-JP": "WPS Office",
      "ko-KR": "WPS Office",
    },
    summary: {
      en: "Office suite tailored for Chinese document formatting and templates.",
      "zh-CN": "高度契合国内公文排版习惯的文字、表格、演示与 PDF 办公套件。",
      "ja-JP": "文書・表計算・プレゼンテーション統合オフィススイート。",
      "ko-KR": "문서, 스프레드시트, 프레젠테이션 통합 오피스 제품군.",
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
    shortName: LocalizedSeedText;
    unifiedCategory: Exclude<UnifiedAppCategory, "all">;
    monogram: string;
    delegatedFlatpakId?: string;
  }
> = {
  chrome: {
    shortName: {
      en: "Google Chrome",
      "zh-CN": "Google Chrome",
      "ja-JP": "Google Chrome",
      "ko-KR": "Google Chrome",
    },
    unifiedCategory: "browser",
    monogram: "GC",
  },
  firefox: {
    shortName: {
      en: "Mozilla Firefox (No-Snap)",
      "zh-CN": "Firefox 火狐 (纯净无 Snap)",
      "ja-JP": "Mozilla Firefox (Snapなし)",
      "ko-KR": "Mozilla Firefox (Snap 없음)",
    },
    unifiedCategory: "browser",
    monogram: "FF",
    delegatedFlatpakId: "org.mozilla.firefox",
  },
  vscode: {
    shortName: {
      en: "VS Code",
      "zh-CN": "VS Code",
      "ja-JP": "VS Code",
      "ko-KR": "VS Code",
    },
    unifiedCategory: "dev_creator",
    monogram: "VS",
  },
  steam: {
    shortName: {
      en: "Steam (Proton)",
      "zh-CN": "Steam (Proton)",
      "ja-JP": "Steam (Proton)",
      "ko-KR": "Steam (Proton)",
    },
    unifiedCategory: "gaming",
    monogram: "ST",
  },
  lutris: {
    shortName: {
      en: "Lutris",
      "zh-CN": "Lutris 全能游戏库",
      "ja-JP": "Lutris ゲーム管理",
      "ko-KR": "Lutris 게임 매니저",
    },
    unifiedCategory: "gaming",
    monogram: "LT",
    delegatedFlatpakId: "net.lutris.Lutris",
  },
  bottles: {
    shortName: {
      en: "Bottles",
      "zh-CN": "Bottles (Windows 容器)",
      "ja-JP": "Bottles (Windows互換)",
      "ko-KR": "Bottles (Windows 컨테이너)",
    },
    unifiedCategory: "gaming",
    monogram: "BT",
    delegatedFlatpakId: "com.usebottles.bottles",
  },
  wechat: {
    shortName: {
      en: "WeChat",
      "zh-CN": "微信 (官方原生)",
      "ja-JP": "WeChat (公式ネイティブ)",
      "ko-KR": "WeChat (공식 네이티브)",
    },
    unifiedCategory: "social_office",
    monogram: "WC",
  },
};

/**
 * Resolve localized display `name` and `summary` for a Flatpak card across all 4 UI languages.
 *
 * When `lang !== "en"` and `card.app_id` exists in `PRESET_FLATPAK_SEEDS`, ALWAYS prefers
 * the localized `shortName` and `summary` from `PRESET_FLATPAK_SEEDS` — even after live
 * Flathub `icon_url` hydration completes — so `zh-CN`, `ja-JP`, and `ko-KR` never revert
 * back to English Flathub metadata once icons load.
 */
export function localizeFlatpakCard(
  card: FlathubAppCard,
  lang: UiLang,
): FlathubAppCard {
  const seed = PRESET_FLATPAK_SEEDS[card.app_id];
  if (!seed) return card;
  if (lang === "en") {
    return {
      ...card,
      name: card.name || seed.name,
      summary: card.summary || seed.summary.en,
    };
  }
  return {
    ...card,
    name: resolveSeedText(seed.shortName, lang, card.name || seed.name),
    summary: resolveSeedText(
      seed.summary,
      lang,
      card.summary || seed.summary.en,
    ),
  };
}

export function buildInitialSeededFlatpaks(
  lang: UiLang = "en",
): Record<string, FlathubAppCard> {
  const out: Record<string, FlathubAppCard> = {};
  for (const seed of Object.values(PRESET_FLATPAK_SEEDS)) {
    out[seed.app_id] = {
      app_id: seed.app_id,
      name:
        lang === "en"
          ? seed.name
          : resolveSeedText(seed.shortName, lang, seed.name),
      summary: resolveSeedText(seed.summary, lang, seed.summary.en),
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
  const words = cleaned
    .replace(/[^A-Za-z0-9 ]+/g, " ")
    .trim()
    .split(/\s+/)
    .filter(Boolean);
  if (words.length >= 2) {
    return `${words[0][0]}${words[1][0]}`.toUpperCase();
  }
  if (words.length === 1 && words[0].length >= 2) {
    return words[0].slice(0, 2).toUpperCase();
  }
  return cleaned.slice(0, 2).toUpperCase();
}
