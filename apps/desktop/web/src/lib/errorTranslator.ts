import type { UiLang } from "../i18n";

export interface FriendlyErrorMessage {
  headline: string;
  suggestion: string;
  rawDetail: string;
  suggestGithubMirror?: boolean;
}

/**
 * Translate raw Rust/OS/HTTP backend error strings into clear, actionable messages in the
 * active UI language while preserving the exact technical message for expandable inspection.
 */
export function translateBackendError(
  raw: string,
  uiLang: UiLang,
  uiMode: "guided" | "expert" = "expert",
): FriendlyErrorMessage {
  const lower = raw.toLowerCase();
  const isZh = uiLang === "zh-CN";
  const isJa = uiLang === "ja-JP";
  const isKo = uiLang === "ko-KR";

  if (
    lower.includes("uac") ||
    lower.includes("authorization was cancelled") ||
    lower.includes("notauthorized") ||
    lower.includes("dismissed") ||
    lower.includes("permission denied")
  ) {
    return {
      headline: isZh
        ? "未获得管理员权限，写入已取消"
        : isJa
          ? "管理者権限が許可されなかったため中止しました"
          : isKo
            ? "관리자 권한이 거부되어 작업이 취소되었습니다"
            : "Administrator permission was declined",
      suggestion: isZh
        ? "直接写入物理 U 盘或移动硬盘需要一次性管理员授权。请重试并在系统弹窗中点击「是 / 允许」。"
        : isJa
          ? "USB ドライブへの書き込みには管理者権限が必要です。もう一度お試しいただき、確認ダイアログで許可してください。"
          : isKo
            ? "USB 드라이브에 직접 기록하려면 관리자 권한이 필요합니다. 다시 시도하고 시스템 창에서 허용해 주세요."
            : "Writing sectors to a physical USB drive requires one-time administrator approval. Try again and approve the system prompt.",
      rawDetail: raw,
    };
  }

  if (lower.includes("cancelled") || lower.includes("canceled")) {
    return {
      headline: isZh
        ? "制作已安全取消"
        : isJa
          ? "作成をキャンセルしました"
          : isKo
            ? "작성이 취소되었습니다"
            : "Media creation was cancelled",
      suggestion: isZh
        ? "已停止写入任务；若 U 盘写了一半，可在「磁盘与缓存工具」中一键恢复 U 盘完整容量后再重做。"
        : isJa
          ? "書き込みを停止しました。途中で止まった USB は「ツール」から全容量へ復元できます。"
          : isKo
            ? "쓰기가 중단되었습니다. 중단된 USB는 '도구' 메뉴에서 전체 용량으로 복원할 수 있습니다."
            : "The write job has stopped cleanly. If your USB was partially written, you can restore its full capacity in Disk & Cache Tools.",
      rawDetail: raw,
    };
  }

  const isNetworkTransportErr =
    lower.includes("timed out") ||
    lower.includes("timeout") ||
    lower.includes("connect") ||
    lower.includes("unavailable") ||
    lower.includes("dns") ||
    lower.includes("error sending request") ||
    lower.includes("connection reset") ||
    lower.includes("tls") ||
    lower.includes("handshake") ||
    lower.includes("unexpected eof") ||
    lower.includes("broken pipe") ||
    lower.includes("http status server error");

  const mentionsGithub =
    lower.includes("github.com") ||
    lower.includes("githubusercontent") ||
    lower.includes("github.io");

  if (mentionsGithub && isNetworkTransportErr) {
    return {
      headline: isZh
        ? "无法连接 GitHub 下载镜像或校验文件"
        : isJa
          ? "GitHub からイメージまたはチェックサムを取得できませんでした"
          : isKo
            ? "GitHub에서 이미지 또는 체크섬 파일을 가져오지 못했습니다"
            : "Could not reach GitHub to fetch image or checksum files",
      suggestion: isZh
        ? "当前网络直连 GitHub 超时或受阻。请点击下方「配置 GitHub 镜像加速」填入 HTTPS 镜像前缀（或配置代理）后重试；开启加速后仍会强制验证 Ed25519 签名与 SHA-256，无需跳过校验。"
        : isJa
          ? "GitHub への直接接続がタイムアウトしました。「GitHub ミラー設定」から HTTPS ミラー（またはプロキシ）を設定して再試行してください。Ed25519 署名と SHA-256 検証は引き続き強制されます。"
          : isKo
            ? "GitHub 직접 연결이 시간 초과되었습니다. 아래에서 HTTPS GitHub 미러(또는 프록시)를 설정한 뒤 다시 시도하세요. Ed25519 서명 및 SHA-256 검증은 그대로 유지됩니다."
            : "Direct access to GitHub timed out or was blocked. Configure an HTTPS GitHub mirror accelerator (or proxy) and retry — Ed25519 Minisign + SHA-256 verification remain strictly enforced.",
      rawDetail: raw,
      suggestGithubMirror: true,
    };
  }

  if (lower.includes("sha-256") || lower.includes("checksum") || lower.includes("signature")) {
    return {
      headline: isZh
        ? "镜像完整性校验未通过"
        : isJa
          ? "イメージの整合性検証に失敗しました"
          : isKo
            ? "이미지 무결성 검증에 실패했습니다"
            : "Image integrity verification failed",
      suggestion: isZh
        ? "下载的文件可能损坏或与官方校验和不一致。请前往「磁盘与缓存工具」清理损坏缓存后重试；若因 GitHub 校验文件拉取失败，可先配置 HTTPS GitHub 镜像加速。"
        : isJa
          ? "ダウンロード済みファイルが破損している可能性があります。「ツール」からキャッシュを削除して再試行してください。"
          : isKo
            ? "다운로드된 파일이 손상되었을 수 있습니다. '도구'에서 캐시를 비운 뒤 다시 시도하세요."
            : "The downloaded file may be corrupted or tampered with. Clear the cached image in Disk & Cache Tools and try again.",
      rawDetail: raw,
      suggestGithubMirror: mentionsGithub || lower.includes("minisig"),
    };
  }

  const isCaptivePortalErr =
    lower.includes("captive portal") ||
    lower.includes("text/html") ||
    lower.includes("application/xhtml+xml") ||
    lower.includes("<!doctype html") ||
    lower.includes("<html") ||
    lower.includes("unexpected html") ||
    lower.includes("returned html") ||
    lower.includes("html response") ||
    lower.includes("html login");

  if (isCaptivePortalErr) {
    return {
      headline: isZh
        ? "当前网络被认证页面拦截"
        : isJa
          ? "ネットワークがログイン画面に遮断されています"
          : isKo
            ? "네트워크 로그인 페이지에 의해 차단되었습니다"
            : "Network intercepted by a Wi-Fi login portal",
      suggestion: isZh
        ? "校园网或酒店 Wi-Fi 返回了网页登录框而非镜像文件。请先在浏览器完成上网认证，或切换至手机热点后重试。"
        : isJa
          ? "ホテルや学内 Wi-Fi のログイン認証をブラウザで完了してから、再度お試しください。"
          : isKo
            ? "브라우저에서 와이파이 인증을 완료하거나 모바일 핫스팟으로 전환한 뒤 다시 시도하세요."
            : "Sign in to your hotel or campus Wi-Fi portal in a browser first, or switch to another network and retry.",
      rawDetail: raw,
    };
  }

  const isHostDiskFull =
    lower.includes("no space left on device") ||
    lower.includes("os error 28") ||
    lower.includes("os error 112") ||
    lower.includes("not enough space on the disk") ||
    lower.includes("disk full") ||
    ((lower.includes("cache") || lower.includes("download") || lower.includes("temp")) &&
      lower.includes("space") &&
      !lower.includes("target drive") &&
      !lower.includes("usb") &&
      !lower.includes("32 gb"));

  if (isHostDiskFull) {
    return {
      headline: isZh
        ? "本机电脑硬盘剩余空间不足"
        : isJa
          ? "この PC の空きディスク容量が不足しています"
          : isKo
            ? "현재 PC의 저장 공간이 부족합니다"
            : "Not enough free disk space on this computer",
      suggestion: isZh
        ? "下载或缓存系统镜像需要 5–10 GB 本机临时空间。请清理电脑系统盘空间，或在「磁盘与缓存工具」中删除旧的本地镜像缓存后重试。"
        : isJa
          ? "イメージのダウンロードとキャッシュには 5〜10 GB の空き容量が必要です。PC の空き容量を確保するか、「ツール」から古いキャッシュを削除して再試行してください。"
          : isKo
            ? "이미지 다운로드 및 캐시에 5~10 GB의 여유 공간이 필요합니다. PC 용량을 확보하거나 '도구'에서 오래된 캐시를 삭제한 뒤 다시 시도하세요."
            : "Downloading and caching OS images requires 5–10 GB of temporary space on this PC. Free up host disk space or clear old image caches in Disk & Cache Tools and retry.",
      rawDetail: raw,
    };
  }

  if (
    lower.includes("too small") ||
    lower.includes("32 gb") ||
    lower.includes("insufficient capacity") ||
    ((lower.includes("usb") || lower.includes("target") || lower.includes("partition")) &&
      lower.includes("space"))
  ) {
    return {
      headline: isZh
        ? "目标 U 盘 / 移动硬盘容量不足"
        : isJa
          ? "ターゲット USB / SSD の容量が不足しています"
          : isKo
            ? "대상 USB / 외장 SSD의 용량이 부족합니다"
            : "Target USB drive does not have enough capacity",
      suggestion: isZh
        ? "标准安装 U 盘建议使用 >= 16 GB U 盘（含离线软件包建议 >= 32 GB）；Linux To Go 随身固态系统要求 >= 32 GB 移动固态硬盘。"
        : isJa
          ? "標準インストーラー USB は 16 GB 以上（オフラインアプリ同梱は 32 GB 以上）、Linux To Go は 32 GB 以上の外付け SSD が必要です。"
          : isKo
            ? "표준 설치 USB는 16 GB 이상(오프라인 앱 포함 시 32 GB 이상), Linux To Go는 32 GB 이상의 외장 SSD가 필요합니다."
            : "Use a 16 GB+ USB drive for standard installers (32 GB+ with offline apps) or a 32 GB+ portable SSD for Linux To Go.",
      rawDetail: raw,
    };
  }

  if (lower.includes("safety guard") || lower.includes("system disk") || lower.includes("changed")) {
    return {
      headline: isZh
        ? "安全防护拦截了本次写盘操作"
        : isJa
          ? "安全ガードがディスク書き込みをブロックしました"
          : isKo
            ? "안전 가드가 디스크 쓰기를 차단했습니다"
            : "Safety guard blocked writing to this drive",
      suggestion: isZh
        ? "目标磁盘可能刚被拔插、身份发生变化，或属于本机系统盘。请重新插拔 U 盘并点击「刷新设备」后重试。"
        : isJa
          ? "ドライブが抜かれたか、システムドライブとして保護されています。USB を挿し直して一覧を更新してください。"
          : isKo
            ? "드라이브가 분리되었거나 시스템 디스크로 보호되고 있습니다. USB를 다시 연결하고 새로 고침하세요."
            : "The drive may have been unplugged, changed identity, or is protected as a host system disk. Reconnect your USB drive and refresh.",
      rawDetail: raw,
    };
  }

  const isOstreeResolutionErr =
    lower.includes("flatpak ostree metadata resolution failed") ||
    lower.includes("flatpak ostree resolution failed") ||
    lower.includes("not found in flathub summary") ||
    lower.includes("no from-scratch delta") ||
    lower.includes("no from-scratch static delta") ||
    lower.includes("missing required runtime") ||
    lower.includes("ostree summary") ||
    lower.includes("ostree ref") ||
    (lower.includes("summary.idx") && lower.includes("missing"));

  if (isOstreeResolutionErr) {
    return {
      headline: isZh
        ? "离线软件索引解析失败（Flathub 仓库元信息不匹配）"
        : isJa
          ? "オフライン Flatpak メタデータの解決に失敗しました"
          : isKo
            ? "오프라인 Flatpak 메타데이터 해석에 실패했습니다"
            : "Could not resolve offline Flatpak metadata from Flathub",
      suggestion: isZh
        ? "部分所选应用或其运行库扩展在当前镜像索引中缺失静态增量包。可尝试关闭离线预打包（改在首次开机后联网安装），或切换下载镜像源后重试；展开下方技术详情可查看具体缺失的 Flatpak 名称。"
        : isJa
          ? "選択したアプリまたはランタイム拡張のオフライン差分がミラー索引に見つかりませんでした。オフライン同梱をオフにして初回起動後にオンライン導入するか、ダウンロードミラーを切り替えて再試行してください。"
          : isKo
            ? "선택한 앱 또는 런타임 확장의 오프라인 델타를 미러 색인에서 찾지 못했습니다. 오프라인 번들을 끄고 첫 부팅 후 온라인으로 설치하거나 다운로드 미러를 변경해 다시 시도하세요."
            : "A selected app or runtime extension could not be resolved to an offline static delta on the current Flathub mirror. Try turning off offline pre-bundling (apps will install online on first boot) or switch mirrors and retry.",
      rawDetail: raw,
    };
  }

  if (lower.includes("timed out") || lower.includes("timeout") || lower.includes("network") || lower.includes("connect")) {
    return {
      headline: isZh
        ? "网络连接超时或镜像暂时不可用"
        : isJa
          ? "ネットワーク接続がタイムアウトしました"
          : isKo
            ? "네트워크 연결 시간이 초과되었습니다"
            : "Network request timed out",
      suggestion:
        uiMode === "guided"
          ? isZh
            ? "请检查网络连接，或在页面顶部「环境与下载」中点击「调整」切换区域镜像 / 配置代理后重试（已下载进度会自动断点续传）。"
            : isJa
              ? "ネットワークを確認するか、画面上部の環境バーから「調整」を開いてミラーやプロキシを切り替えて再試行してください（途中から再開されます）。"
              : isKo
                ? "네트워크를 확인하거나 화면 상단 환경 표시줄의 '조정'에서 미러/프록시를 변경한 뒤 다시 시도하세요(이어받기 지원)."
                : "Check your internet connection or click Adjust in the top Environment Bar to switch mirrors or configure a proxy (downloads resume automatically)."
          : isZh
            ? "请检查网络连接，或在「账号与网络」中切换区域镜像 / 配置代理后重试（已下载进度会自动断点续传）。"
            : isJa
              ? "ネットワークを確認し、必要であれば「アカウントとネットワーク」からプロキシや地域ミラーを切り替えて再試行してください（途中から再開されます）。"
              : isKo
                ? "네트워크 연결을 확인하거나 '계정 및 네트워크'에서 지역 미러/프록시를 변경한 뒤 다시 시도하세요(이어받기 지원)."
                : "Check your internet connection or switch mirrors / proxy in Account & Network and retry (downloads resume automatically).",
      rawDetail: raw,
    };
  }

  return {
    headline: isZh
      ? "制作过程中遇到错误"
      : isJa
        ? "メディア作成中にエラーが発生しました"
        : isKo
          ? "미디어 생성 중 오류가 발생했습니다"
          : "An error occurred while creating boot media",
    suggestion: isZh
      ? "请确认目标 U 盘未被其他软件（如杀毒软件或文件管理器）占用，然后重试；可展开下方技术详情排查原因。"
      : isJa
        ? "他のアプリが USB ドライブを使用していないか確認し、再試行してください。詳細は以下で確認できます。"
        : isKo
          ? "다른 프로그램이 USB 드라이브를 사용 중이지 않은지 확인하고 다시 시도하세요."
          : "Make sure no other program is locking the USB drive, then try again. Expand technical details below if needed.",
    rawDetail: raw,
  };
}
