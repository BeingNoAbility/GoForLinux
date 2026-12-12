/**
 * Pure non-mutating v0.3 catalog overlay mirroring `crates/gfl-catalog/src/builtins.rs` 1-to-1.
 *
 * Keeps `catalog/catalog.v1.json` + `catalog/catalog.v1.json.minisig` byte-for-byte untouched
 * on disk so cold-key Minisign verification always passes while making Bazzite (`fedora-atomic-v1`)
 * and `ja-JP` / `ko-KR` catalog localizations available offline at frame 0 in both Desktop and Web modes.
 */

import type { DistroSpec, MirrorPool, RemoteCatalog } from "../types/gfl.ts";

const BAZZITE_RELEASES_POOL: MirrorPool = {
  kind: "iso",
  probe_path: "bazzite-stable-amd64.iso-CHECKSUM",
  mirrors: [
    {
      id: "official",
      name: "Bazzite Official (Cloudflare Global CDN)",
      regions: ["global", "na", "sa", "eu", "apac", "cn", "jp", "kr", "oc", "af"],
      base_url: "https://download.bazzite.gg",
      official: true,
    },
  ],
};

const BAZZITE_KDE_DISTRO: DistroSpec = {
  id: "bazzite-kde",
  family: "fedora",
  adapter: "fedora-atomic-v1",
  name: "Bazzite Desktop (KDE · AMD / Intel)",
  version: "45",
  codename: null,
  arch: "x86_64",
  scene_badge_i18n: {
    en: "Instant Gaming · Steam & Drivers Pre-Baked",
    "zh-CN": "开箱即玩 · 预烘焙 Steam 与核显/A卡驱动",
    "ja-JP": "即戦力ゲーミング · Steamとドライバ内蔵",
    "ko-KR": "즉시 플레이 게이밍 · Steam 및 드라이버 내장",
  },
  summary_i18n: {
    en: "Immutable Fedora Atomic gaming desktop with Steam, Proton, Lutris, MangoHud, GameMode, codecs, and AMD/Intel Mesa drivers pre-baked on the ISO — zero post-boot compilation wait.",
    "zh-CN":
      "基于 Fedora Atomic 原子镜像的游戏与日常桌面：出厂已预装 Steam、Proton、MangoHud、GameMode、解码器与 AMD/Intel 驱动，配合离线包缓存开机零等待。",
    "ja-JP":
      "Fedora Atomicベースの不変ゲーミングOS。Steam、Proton、MangoHud、GameMode、コーデック、AMD/IntelドライバがISOに統合済みで初回起動の待ち時間を解消します。",
    "ko-KR":
      "Fedora Atomic 기반 불변 게이밍 데스크톱으로 Steam, Proton, MangoHud, GameMode, 코덱, AMD/Intel 드라이버가 ISO에 사전 내장되어 첫 부팅 대기 없이 바로 사용할 수 있습니다.",
  },
  iso: {
    filename: "bazzite-stable-amd64.iso",
    size_bytes: 7_907_770_368,
    sha256: null,
    checksum_url: "https://download.bazzite.gg/bazzite-stable-amd64.iso-CHECKSUM",
    relative_path: "bazzite-stable-amd64.iso",
  },
  pools: {
    iso: "bazzite-releases",
    pkg: "fedora",
    rpmfusion: null,
    flathub: "flathub",
  },
};

const BAZZITE_NVIDIA_DISTRO: DistroSpec = {
  id: "bazzite-nvidia",
  family: "fedora",
  adapter: "fedora-atomic-v1",
  name: "Bazzite Desktop (KDE · NVIDIA RTX)",
  version: "45",
  codename: null,
  arch: "x86_64",
  scene_badge_i18n: {
    en: "Instant Gaming · Pre-Baked NVIDIA RTX Drivers",
    "zh-CN": "N卡游戏直装 · 出厂自带 NVIDIA 独显驱动与 Steam",
    "ja-JP": "NVIDIA RTX特化 · ドライバとSteamを事前統合",
    "ko-KR": "NVIDIA RTX 최적화 · 드라이버 및 Steam 사전 내장",
  },
  summary_i18n: {
    en: "Bazzite KDE edition for RTX 20/30/40/50 & GTX 16xx GPUs with pre-built NVIDIA Open kernel drivers, Steam, Proton, and Wayland VRR ready on first login.",
    "zh-CN":
      "专为 NVIDIA RTX 20/30/40/50 与 GTX 16 系独显打造：镜像内已预编译好 NVIDIA 驱动、Steam、Proton 与 Wayland 高刷支持，无需开机后再等编译驱动。",
    "ja-JP":
      "RTX 20/30/40/50およびGTX 16シリーズ向けにNVIDIA Openカーネルドライバ、Steam、Proton、Wayland VRRを事前ビルド済み。",
    "ko-KR":
      "RTX 20/30/40/50 및 GTX 16 시리즈 전용 에디션으로 NVIDIA 오픈 커널 드라이버, Steam, Proton, Wayland VRR이 사전 빌드되어 있습니다.",
  },
  iso: {
    filename: "bazzite-nvidia-open-stable-amd64.iso",
    size_bytes: 8_079_671_296,
    sha256: null,
    checksum_url:
      "https://download.bazzite.gg/bazzite-nvidia-open-stable-amd64.iso-CHECKSUM",
    relative_path: "bazzite-nvidia-open-stable-amd64.iso",
  },
  pools: {
    iso: "bazzite-releases",
    pkg: "fedora",
    rpmfusion: null,
    flathub: "flathub",
  },
};

function withMissingI18n(
  map: Record<string, string>,
  extra: Record<string, string>,
): Record<string, string> {
  const out = { ...map };
  for (const [k, v] of Object.entries(extra)) {
    if (!out[k]) out[k] = v;
  }
  return out;
}

export function enrichBundledCatalog(raw: RemoteCatalog): RemoteCatalog {
  const mirror_pools: Record<string, MirrorPool> = {
    ...raw.mirror_pools,
  };
  if (!mirror_pools["bazzite-releases"]) {
    mirror_pools["bazzite-releases"] = BAZZITE_RELEASES_POOL;
  }

  const distros: DistroSpec[] = raw.distros.map((d) => {
    if (d.id === "ubuntu-26.04-lts-desktop") {
      return {
        ...d,
        scene_badge_i18n: withMissingI18n(d.scene_badge_i18n, {
          "ja-JP": "王道・高互換 · 迷ったらこれ",
          "ko-KR": "최고의 호환성 · 가장 안정적인 표준 Linux",
        }),
        summary_i18n: withMissingI18n(d.summary_i18n, {
          "ja-JP":
            "普段使い・開発・古いPCの再生に最適。5年間の無償セキュリティ更新と最大の日本語・海外コミュニティを備えています。",
          "ko-KR":
            "일상 업무, 개발, 구형 PC 부활에 가장 무난한 올라운더 배포판으로 5년 무료 보안 업데이트와 가장 큰 커뮤니티를 제공합니다.",
        }),
      };
    }
    if (d.id === "fedora-kde-45") {
      return {
        ...d,
        scene_badge_i18n: withMissingI18n(d.scene_badge_i18n, {
          "ja-JP": "Windows風の操作感 · 最新ドライバ＆ゲーム向き",
          "ko-KR": "Windows와 친숙한 UI · 최신 드라이버 및 게이밍",
        }),
        summary_i18n: withMissingI18n(d.summary_i18n, {
          "ja-JP":
            "最初から馴染みのある下部タスクバーとスタートメニューを搭載。最新グラフィックドライバでゲームに強く、Snapなし。",
          "ko-KR":
            "설치 직후 익숙한 하단 작업 표시줄과 시작 메뉴를 제공하며, 최신 그래픽 드라이버와 Snap 없는 쾌적한 환경을 갖췄습니다.",
        }),
      };
    }
    return d;
  });

  if (!distros.some((d) => d.id === "bazzite-kde")) {
    distros.push(BAZZITE_KDE_DISTRO);
  }
  if (!distros.some((d) => d.id === "bazzite-nvidia")) {
    distros.push(BAZZITE_NVIDIA_DISTRO);
  }

  const curated_presets = raw.curated_presets.map((p) => {
    switch (p.id) {
      case "everyday":
        return {
          ...p,
          name_i18n: withMissingI18n(p.name_i18n, {
            "ja-JP": "日常オフィス＆メディア",
            "ko-KR": "일상 오피스 & 미디어",
          }),
          description_i18n: withMissingI18n(p.description_i18n, {
            "ja-JP": "ブラウザ、動画プレーヤー、オフィススイート、パスワード管理。",
            "ko-KR": "브라우저, 미디어 플레이어, 오피스 제품군 및 비밀번호 관리자.",
          }),
        };
      case "gaming":
        return {
          ...p,
          name_i18n: withMissingI18n(p.name_i18n, {
            "ja-JP": "PCゲーミング即戦力パック",
            "ko-KR": "PC 게이밍 올인원 팩",
          }),
          description_i18n: withMissingI18n(p.description_i18n, {
            "ja-JP":
              "Steam (Proton)、Discord、Heroic、ProtonUp-Qt、GameMode、MangoHud、GPUドライバ。",
            "ko-KR":
              "Steam (Proton), Discord, Heroic, ProtonUp-Qt, GameMode, MangoHud 및 GPU 드라이버.",
          }),
        };
      case "creator":
        return {
          ...p,
          name_i18n: withMissingI18n(p.name_i18n, {
            "ja-JP": "開発＆クリエイター",
            "ko-KR": "크리에이터 & 개발자",
          }),
          description_i18n: withMissingI18n(p.description_i18n, {
            "ja-JP": "VS Code、OBS Studio、GIMP、Blender、Obsidian。",
            "ko-KR": "VS Code, OBS Studio, GIMP, Blender 및 Obsidian.",
          }),
        };
      case "cn_daily":
        return {
          ...p,
          name_i18n: withMissingI18n(p.name_i18n, {
            "ja-JP": "中国語圏定番アプリ",
            "ko-KR": "중국권 필수 앱 세트",
          }),
          description_i18n: withMissingI18n(p.description_i18n, {
            "ja-JP": "WeChat、QQ、WPS Office。",
            "ko-KR": "WeChat, QQ 및 WPS Office.",
          }),
        };
      default:
        return p;
    }
  });

  const curated_apps = raw.curated_apps.map((a) => {
    switch (a.id) {
      case "chrome":
        return {
          ...a,
          description_i18n: withMissingI18n(a.description_i18n, {
            "ja-JP":
              "Google公式ブラウザ（公式アップデートリポジトリを自動登録）。",
            "ko-KR": "Google 공식 웹 브라우저 (공식 업데이트 저장소 자동 등록).",
          }),
        };
      case "vscode":
        return {
          ...a,
          description_i18n: withMissingI18n(a.description_i18n, {
            "ja-JP": "Microsoft公式コードエディタパッケージ。",
            "ko-KR": "Microsoft 공식 코드 에디터 패키지.",
          }),
        };
      case "steam":
        return {
          ...a,
          description_i18n: withMissingI18n(a.description_i18n, {
            "ja-JP":
              "ProtonでWindowsゲームも動くValveのPCゲームプラットフォーム。",
            "ko-KR":
              "Proton으로 Windows 게임을 실행할 수 있는 Valve PC 게임 플랫폼.",
          }),
        };
      case "wechat":
        return {
          ...a,
          description_i18n: withMissingI18n(a.description_i18n, {
            "ja-JP": "Tencent公式ネイティブLinuxクライアント。",
            "ko-KR": "Tencent 공식 네이티브 Linux 클라이언트.",
          }),
        };
      default:
        return a;
    }
  });

  return {
    ...raw,
    mirror_pools,
    distros,
    curated_presets,
    curated_apps,
  };
}
