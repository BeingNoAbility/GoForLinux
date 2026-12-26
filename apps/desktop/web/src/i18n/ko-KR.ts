import type { Dictionary } from "./en.ts";

export const koKR: Dictionary = {
  regionLabel: "다운로드 미러 지역",
  regions: {
    global: "글로벌 (기본값)",
    cn: "중국 본토 (CN)",
    jp: "일본 (JP)",
    kr: "대한민국 (KR)",
  },
  nav: {
    next: "계속",
    previewConfig: "설정 미리보기",
  },
  workbench: {
    sections: {
      system: "시스템 및 언어",
      apps: "앱 및 오프라인",
      account: "계정 및 네트워크",
      flash: "확인 및 제작",
    },
    subtitles: {
      tweaksSuffix: "개 최적화",
      passwordPending: "비밀번호 필요",
      webLocalOnly: "PC 앱에서 로컬 설정",
      accountReady: "계정 준비됨",
      mirrorDefault: "공식 미러",
      appsSelected: "선택됨",
      appsUnit: "개 앱",
      appsClean: "클린 데스크톱",
      safeInstall: "안전 디스크 선택",
      toGoPortable: "포터블 SSD",
      webExportReady: "레시피 내보내기 준비됨",
      wipeArmed: "전체 초기화 활성화됨",
    },
    status: {
      readyToBuild: "모든 필수 확인을 통과했습니다",
      webWorkshopReady:
        "레시피 준비 완료 — 링크를 복사하거나 데스크톱 앱에서 USB를 제작하세요",
      pendingItems: "개 입력 필요",
      errorItems: "개 수정 필요",
      buildingLocked: "미디어 제작 중 — 설정 패널이 읽기 전용으로 잠겼습니다",
      webGoToExport: "레시피 내보내기 및 PC 제작",
      prevSection: "이전",
      nextSection: "다음 단계",
      hardwareOk: "호스트 UEFI 준비 완료",
      hardwareIssues: "개 하드웨어 안내",
      webWorkshopSidebarBadge: "온라인 레시피 공방",
      resetPrefsTitle: "저장된 로컬 환경설정을 기본값으로 초기화",
      collapseSidebar: "사이드바 접기 (Ctrl+\\)",
      expandSidebar: "사이드바 펼치기 (Ctrl+\\)",
      openNavMenu: "탐색 메뉴 열기",
      closeNavMenu: "탐색 메뉴 닫기",
    },
  },
  accountExtras: {
    sectionTitle: "관리자 계정 및 네트워크",
    sectionSubtitle:
      "관리자 계정을 설정하고 필요 시 Wi-Fi 자동 연결, 다운로드 미러 및 프록시를 조정합니다.",
    webPrivacyNotice:
      "웹 공방에서는 배포판, 입력기, 다운로드 미러 및 앱 구성을 맞춤 설정할 수 있습니다. 계정 이름, 비밀번호 및 SSH 키는 데스크톱 앱에서 미디어를 제작할 때 입력합니다.",
    derivedSummaryLabel: "시스템 식별자",
    passwordHint: "로그인 및 sudo 권한 승격에 필수 (최소 4자)",
    regionCardTitle: "다운로드 미러 및 네트워크 경로",
    regionSwitchDesc:
      "다운로드 미러 및 패키지 저장소만 변경하며, 시스템 언어·입력기·키보드 배열·선택한 앱은 바뀌지 않습니다.",
    sshKeysLabel: "SSH 공개 키 사전 등록 (선택)",
    sshKeysPlaceholder:
      "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAA... user@workstation (줄당 하나의 키)",
    sshKeysHint:
      "대상 시스템의 ~/.ssh/authorized_keys에 등록됩니다 (공유 레시피에는 포함되지 않음).",
    sshServerToggle:
      "OpenSSH 서버 활성화 (공개 키 설정 시 비밀번호 SSH 로그인 자동 비활성화)",
    sshKeyOnlyBadge: "공개 키 전용 인증 강화됨",
    sshKeyInvalid:
      "유효한 단일 줄 OpenSSH 공개 키를 입력하세요 (ssh-ed25519 / ecdsa / ssh-rsa, 최대 16개, command= 옵션 불가)",
    nonAsciiUsernameAlertTitle:
      "Linux 로그인 사용자 이름이 자동으로 `linuxuser`로 설정됩니다",
    nonAsciiUsernameAlertBody:
      "한글 등 비-ASCII 표시 이름은 Linux 로그인 계정으로 사용할 수 없습니다. 로그인 화면에서 사용자 이름 `linuxuser`를 입력하거나 아래에서 영문 사용자 이름을 직접 지정하세요.",
    nonAsciiUsernameCustomizeBtn: "영문 사용자 이름 변경",
    useMirrorsToggle:
      "지역 가속 미러 서버 사용 (자동 속도 테스트 및 패키지 미러)",
    useMirrorsDesc:
      "끄면 타사 미러를 사용하지 않고 공식 업스트림 ISO, APT/DNF, Flathub 서버에만 직접 연결합니다.",
    useMirrorsOffSummary: "공식 업스트림 원본만 사용 (미러 비활성화)",
    useMirrorsOffNote:
      "타사 미러 가속이 꺼져 있습니다. 다운로드, OS 업데이트 및 Flatpak은 모두 공식 업스트림 서버에서 직접 가져옵니다.",
    githubMirrorTitle: "GitHub 릴리스 미러 가속 (선택 · HTTPS 전용)",
    githubMirrorDesc:
      "GitHub 연결이 느리거나 차단된 환경에서 Linux To Go 이미지(.raw.zst / .part00), 카탈로그 및 체크섬 다운로드를 가속합니다.",
    githubMirrorPlaceholder: "https://gh-proxy.org",
    githubMirrorDirectPreset: "GitHub 직접 연결 (기본값)",
    githubMirrorInvalid:
      "자격 증명이나 쿼리 문자열이 없는 유효한 HTTPS 미러 접두사 URL을 입력하세요 (예: https://gh-proxy.org)",
    githubMirrorTrustBadge:
      "미러 경유 시에도 Ed25519 Minisign 서명 + SHA-256 검증을 엄격히 유지",
    keyboardLayouts: {
      us: "영어 US (QWERTY)",
      gb: "영어 UK (QWERTY)",
      de: "독일어 (QWERTZ)",
      fr: "프랑스어 (AZERTY)",
      es: "스페인어",
      br: "브라질 포르투갈어 (ABNT2)",
      jp: "일본어 (JIS)",
      kr: "한국어 (두벌식)",
    },
  },
  networkExtras: {
    sectionTitle: "사전 Wi-Fi 자동 연결, 미러 속도 테스트 및 프록시",
    sectionSubtitle:
      "모든 항목은 선택 사항입니다. Wi-Fi를 미리 설정하면 설치 및 첫 로그인 전에 그래픽 드라이버와 앱을 자동으로 구성합니다.",
    mirrorPoolPreviewBadge: "지역 추천 미러 풀",
  },
  bundleExtras: {
    stateAll: "전체 선택됨",
    statePartial: "사용자 지정",
    stateNonePrefix: "포함",
    stateNoneSuffix: "개 앱",
    gamingEnvChip: "게이밍 런타임 (32-bit Vulkan / GameMode / MangoHud)",
    preservedNotice: "다른 번들이나 개별 선택에서도 사용 중인 앱을 유지했습니다: ",
    libraryTitle: "통합 소프트웨어 라이브러리",
    librarySubtitle:
      "위의 번들 칩이나 아래 앱 카드를 클릭해 자유롭게 선택/해제하세요. 중복 없이 실시간 동기화됩니다.",
    nativeSteamTip:
      "팁: 원활한 GPU 드라이버, GameMode, 컨트롤러 udev 접근 및 NTFS 공유를 위해 Flatpak 대신 검증된 공식 네이티브 'Steam'(DEB/RPM)을 권장합니다.",
    manageQueue: "목록 관리",
    collapseQueue: "목록 접기",
    clearAll: "전체 해제",
    sourceNative: "공식 패키지",
    sourceFlatpak: "Flathub",
    categories: {
      all: "추천 및 전체",
      browser: "브라우저",
      social_office: "소셜 및 오피스",
      media: "미디어",
      gaming: "게이밍",
      dev_creator: "개발 및 창작",
    },
  },
  flashExtras: {
    readinessFixAction: "지금 입력하기 →",
    readinessPass: "모든 필수 설정과 대상 미디어가 준비되었습니다",
    readinessMsgs: {
      displayNamePending: "Linux 관리자 이름과 로그인 비밀번호가 아직 설정되지 않았습니다",
      passwordPending: "Linux 관리자 로그인 비밀번호가 아직 설정되지 않았습니다",
      passwordConfirmPending: "확인용 관리자 비밀번호를 한 번 더 입력하세요",
      usbTargetMissing:
        "대상 USB 드라이브 / 외장 SSD를 선택하세요 (또는 출력 모드 변경)",
      outputPathMissing: "대상 파일 또는 폴더 경로를 지정하세요",
      localIsoMissing: "로컬 공식 Linux ISO 파일을 선택하세요",
      localIsoLayoutInvalid:
        "로컬 ISO가 UEFI x86_64 부팅 레이아웃 검증에 실패했습니다",
      localIsoChecksumMismatch:
        "로컬 ISO의 SHA-256 해시가 공식 릴리스와 일치하지 않습니다",
      usbDiskTooSmall:
        "선택한 USB 드라이브 용량이 이 Linux 이미지에 비해 부족합니다 (16 GB 이상 USB 권장)",
      togoDiskTooSmall:
        "Linux To Go는 32 GB 이상의 USB 3.2 SSD 또는 NVMe 포터블 SSD가 필요합니다",
      togoSpeedTooSlow:
        "선택한 USB 드라이브가 Linux To Go 5.0 MB/s 4K 랜덤 쓰기 기준에 미달합니다",
      localToGoImageMissing:
        "로컬 Linux To Go 골든 이미지(.raw.zst / .part00 / .img.zst / .raw)를 선택하세요",
      localToGoImageInvalidExt:
        "유효한 .raw.zst, .raw.zst.part00, .img.zst, .raw 또는 .img 이미지를 선택하세요",
    },
    vmSeedModeNote:
      "VM 시드 ISO는 가상 머신용 초경량(~1 MiB) 무인 설정 ISO(CIDATA / OEMDRV)를 생성합니다. 수정되지 않은 공식 Linux ISO와 함께 보조 CD-ROM 드라이브로 마운트하세요.",
    armingSafeBadge: "안전 보호 모드",
    armingSafeSummary:
      "안전 사전 설정 설치: 계정, Wi-Fi, 미러, 드라이버 및 앱을 자동 구성하며, Windows 드라이브 보호를 위해 디스크 선택 화면에서만 멈춥니다.",
    armingUnlockBtn: "전체 디스크 초기화 잠금 해제…",
    armingArmedBadge: "전체 초기화 활성화됨",
    armingArmedSummary:
      "ERASES ENTIRE DISK 부팅 메뉴를 추가합니다(내장 디스크 1개 PC는 무인 초기화, 다중 디스크 PC는 수동 디스크 선택으로 자동 전환). 자동 로그인은 비활성화됩니다.",
    armingDisarmBtn: "안전 모드로 되돌리기",
    startFlashArmed: "전체 초기화 부팅 미디어 제작 (ERASES DISK)",
    topologyTitle: "적응형 UEFI 파티션 토폴로지 설계도",
    topologyEsp: "ESP · FAT32 (서명된 Secure Boot + gfl/)",
    topologyIso: "ISO9660 OS 페이로드",
    topologySingle: "단일 FAT32 (서명된 Secure Boot + ISO + gfl/)",
    topologyCache: "GFLCACHE · FAT32 (오프라인 Flatpak 및 패키지)",
    topologyFree: "여유 공간 (원클릭 exFAT 전체 용량 복원 가능)",
    bundleOfflineTitle:
      "선택한 앱 및 Flatpak 오프라인 USB 사전 번들링 (GFLCACHE 대기 시간 제로)",
    bundleOfflineDesc:
      "선택 사항(32 GB 이상 USB 권장): 선택한 Flatpak 및 공식 DEB/RPM 설치 파일을 미리 USB에 담아 오프라인으로 즉시 설치합니다. 16 GB USB는 꺼 둔 상태(온라인 자동 설치)를 권장합니다.",
    bundleOfflineBadge: "선택 · 32 GB+ USB 권장",
    stages: {
      payload: "페이로드",
      download: "ISO 및 오프라인 앱",
      verify: "SHA-256 검증",
      partition: "GPT 파티션",
      write: "쓰기 및 동기화",
    },
    eventLogToggle: "상세 로그",
    nvidiaAffinity:
      "이 PC에서 Secure Boot를 켠 상태로 서명된 NVIDIA 드라이버가 작동합니다",
    bazziteNvidiaAffinity:
      "사전 빌드된 NVIDIA Open RTX 드라이버와 Steam 내장 (첫 로그인 즉시 사용)",
    wireframeBottomDock: "하단 작업 표시줄",
    wireframeSideDock: "측면 독",
    fedoraNvidiaTitle:
      "Fedora KDE + NVIDIA를 Secure Boot 환경에서 사용하려면 MOK 키 등록이 필요합니다",
    fedoraNvidiaDetail:
      "Fedora는 NVIDIA 커널 모듈을 로컬에서 컴파일(akmod-nvidia)하므로 Secure Boot가 켜져 있으면 첫 부팅 후 로컬 MOK 키 등록이 필요합니다(KDE 바탕화면에 원클릭 가이드 제공). 별도 설정 없이 즉시 NVIDIA 드라이버를 사용하려면 Ubuntu 26.04 LTS 또는 Bazzite NVIDIA RTX로 전환하세요.",
    enterpriseWifiPrefix: "802.1X 엔터프라이즈 / 캠퍼스 Wi-Fi 감지됨",
    enterpriseWifiDetail:
      "eduroam / PEAP 등 학교·기업 네트워크는 개별 계정 인증을 사용하므로 단일 공유기 암호로 내보낼 수 없습니다. 설치 중에는 스마트폰 USB 테더링, 핫스팟 또는 유선 랜을 사용하고 데스크톱 진입 후 캠퍼스 Wi-Fi에 로그인하세요.",
    isoCacheHit: "공식 ISO 로컬 캐시 완료 — 재다운로드 없이 즉시 기록",
    isoCachePartial: "이전 다운로드 조각 감지됨 — 자동으로 이어받습니다",
    isoCacheClear: "캐시 삭제",
    ventoyDetectedTitle: "감지된 Ventoy 드라이브",
    ventoyRescanBtn: "Ventoy 스캔",
    ventoyMatchedIso: "Ventoy 내 일치하는 ISO:",
    ventoyNoIsoFound: "이 Ventoy 드라이브에서 공식 ISO를 아직 찾지 못했습니다.",
    ventoyCopyIsoLabel:
      "검증된 공식 ISO를 이 Ventoy 드라이브에 자동으로 다운로드/복사",
    usbEraseModalTitle: "선택한 USB 드라이브를 지우고 플래시하시겠습니까?",
    usbEraseModalBody:
      "선택한 USB 드라이브의 기존 파티션과 파일이 모두 삭제되고 사전 설정된 UEFI 설치 미디어가 기록됩니다. 필요한 파일은 미리 백업하세요.",
    usbEraseConfirmBtn: "삭제 확인 및 플래시 시작",
    cancelBuildBtn: "취소",
    cancellingBuildBtn: "취소 중…",
    rawWriteLockHint: "USB 원시 섹터 기록 중 — 분리하지 마세요",
    openDiskMgmtBtn: "Windows 디스크 관리 열기 (diskmgmt.msc)",
    openPowerCfgBtn: "전원 옵션 열기 (powercfg.cpl)",
    antiFormatTitle:
      "중요: Windows에서 '디스크를 포맷해야 합니다' 팝업이 뜨면 반드시 [취소]를 누르세요!",
    antiFormatBody:
      "Windows 탐색기는 Linux ISO 9660 / Btrfs 파티션을 읽지 못해 포맷을 요청할 수 있습니다. 포맷을 누르면 방금 제작한 Linux 드라이브가 지워집니다!",
    shiftRestartTip:
      "Windows 11 단축 팁: Shift 키를 누른 채 [다시 시작] -> [장치 사용] -> [EFI USB Device]를 선택하면 바로 부팅됩니다.",
    cheatSheetTitle:
      "오프라인 재부팅 & BIOS 요약 카드 (스마트폰 촬영 또는 QR 스캔)",
    cheatSheetSubtitle:
      "재부팅 전에 스마트폰 카메라로 스캔하거나 촬영해 두면 BIOS 화면과 디스크 선택 단계에서 바로 참고할 수 있습니다.",
    cheatSheetAccountLabel: "사전 설정 관리자",
    cheatSheetBootKeyLabel: "UEFI 부팅 메뉴 키",
    cheatSheetEntryLabel: "GRUB 메뉴 항목",
    cheatSheetDiskTipLabel: "듀얼 부팅 디스크 선택",
    webHandoffTitle: "설치 레시피가 준비되었습니다 — PC에서 USB를 제작하세요",
    webHandoffBody:
      "아래 방법 중 하나를 선택해 현재 구성한 레시피를 데스크톱 앱이나 CLI로 가져와 부팅 미디어를 제작하세요:",
    webCopiedAndDownloading: "레시피 복사됨! 다운로드 시작 중…",
    webMobileCopyLinkBtn: "레시피 링크 복사 (내 PC로 전송)",
    webMobileCopiedLink: "링크 복사됨! PC 브라우저에서 열어주세요",
    ventoyCoexistHint:
      "다중 레시피 공존: 프로필별 템플릿(gfl/ventoy/<distro>--<user>.yaml/.ks)을 생성하여 하나의 공식 ISO에 여러 자동 설치 메뉴를 함께 사용할 수 있습니다.",
    ventoyExistingCountPrefix: "이 ISO에 등록된 자동 설치 레시피 수:",
    ventoyReplaceLabel:
      "기존 레시피에 추가하지 않고 이 ISO의 자동 설치 설정을 덮어쓰기",
    ventoyArchiveIsoTip:
      "복사된 공식 ISO는 Ventoy 드라이브의 /ISO/ 폴더에 깔끔하게 정리됩니다.",
    nativeSteamRecommendedBadge: "NTFS 공유 및 Proton 권장",
    webDownloadGuideNote:
      "GoForLinux 데스크톱 앱 실행 후 시작 화면 또는 상단 바의 '레시피 가져오기'(또는 위의 '앱이 설치되어 있나요? 바로 열기')를 클릭하면 설정이 즉시 적용됩니다.",
    linuxToGo: {
      panelTitle: "Linux To Go 포터블 SSD 워크스테이션",
      panelSubtitle:
        "고속 USB 3.2 SSD 또는 NVMe 포터블 SSD에 완전한 영구 저장 Linux 데스크톱을 직접 구축합니다. 어느 x86_64 PC에서나 UEFI 부팅 메뉴로 부팅해 파일과 앱을 그대로 이어서 사용할 수 있습니다.",
      ironLaw1Title: "1. 고속 SSD 기준 확인 및 플래시 수명 최적화",
      ironLaw1Desc:
        "쾌적한 데스크톱 구동을 위해 32 GB 이상 용량과 5.0 MB/s 이상의 4K 랜덤 쓰기 속도를 확인하며, Btrfs zstd:1 압축과 zram 스왑으로 플래시 쓰기 부담을 줄입니다.",
      ironLaw2Title: "2. 사전 설치 .raw.zst 스트리밍 및 독립 UEFI 부팅",
      ironLaw2Desc:
        "사전 구성된 시스템 이미지를 직접 스트리밍해 GPT를 자동 정렬하고 표준 /EFI/BOOT/BOOTX64.EFI 이동식 부팅 경로로 독립 부팅합니다.",
      ironLaw3Title: "3. 첫 부팅 시 전체 용량 확장 및 앱 자동 적용",
      ironLaw3Desc:
        "첫 부팅 시 루트 파티션을 SSD 전체 용량으로 자동 확장하고 계정, Wi-Fi, SSH 키 및 GFLCACHE 오프라인 패키지를 적용한 뒤 임시 시드 파티션을 정리합니다.",
      ironLaw4Title: "4. 교차 PC 그래픽 호환 및 디스크 분리",
      ironLaw4Desc:
        "범용 AMD, Intel, NVIDIA Wayland KMS 드라이버로 여러 PC에서 바로 부팅되며, 내장 디스크 자동 마운트와 최대 절전 모드는 기본 비활성화됩니다.",
      safetyBypassBadge: "포터블 완성형 OS · 데스크톱 직접 부팅",
      safetyBypassTitle:
        "Linux To Go 모드에서는 내장 디스크 설치 정책이 적용되지 않습니다",
      safetyBypassDesc:
        "'안전 디스크 선택 vs 전체 초기화'는 내장 드라이브 설치용 USB에만 해당합니다. Linux To Go는 외장 SSD에 완성된 시스템으로 바로 데스크톱에 진입합니다.",
      imageSourceTitle: "Linux To Go 시스템 이미지 (.raw.zst)",
      imageDownload:
        "공식 .raw.zst 시스템 이미지 자동 다운로드 및 직접 스트리밍",
      imageLocal:
        "로컬에 다운로드한 .raw.zst / .raw.zst.part00 분할 파일 / .img.zst / .raw 시스템 이미지 사용 (수동 병합 없이 직접 스트리밍)",
      browseImage: "이미지 선택...",
      inspectImage: "이미지 검증",
      inspectingImage: "검증 중...",
      multipartBadge: "개 분할 · 무병합 스트리밍",
      layoutValid: "유효한 GPT + UEFI ESP + Rootfs",
      githubMirrorLabel: "GitHub 다운로드 경로:",
      githubMirrorDirect: "GitHub 직접 연결",
      configureGithubMirrorBtn: "미러 설정",
      compressedBadge: "다운로드 용량",
      expandedBadge: "첫 부팅 시 SSD 전체 용량으로 확장",
      capacityBlockedBadge: "< 32 GB 용량 부족",
      capacityBlockedDesc:
        "Linux To Go 최소 용량은 32 GB입니다 (128 GB ~ 1 TB USB 3.2 SSD / NVMe 포터블 SSD 권장).",
      benchBtn: "1초 4K 랜덤 쓰기 SSD 속도 확인",
      benchRetestBtn: "4K 속도 재측정",
      benchRunning: "4K 쓰기 속도 측정 중…",
      benchPassBadge: "SSD 적합 통과 (>= 5.0 MB/s)",
      benchFailBadge: "기준 속도 미달 (< 5.0 MB/s)",
      benchFailExplain:
        "일반 USB 메모리는 4K 랜덤 쓰기가 0.05~0.5 MB/s 수준이어서 전체 데스크톱 OS 구동 시 화면 멈춤과 수명 저하가 발생할 수 있습니다. USB 3.2 SSD 또는 NVMe 포터블 SSD(>= 5.0 MB/s)를 사용하거나 '부팅 가능한 UEFI USB 메모리' 모드를 이용해 주세요.",
      switchToInstallerBtn: "일반 UEFI 설치 USB 모드로 전환",
      topologyTitle: "Linux To Go 포터블 SSD 파티션 구성",
      topologyEfi: "ESP · BOOTX64.EFI",
      topologyRoot: "Btrfs zstd:1 Rootfs (자동 확장)",
      topologySeed: "GFLSEED (첫 부팅 시드)",
      startToGoBtn: "Linux To Go 포터블 SSD 제작 시작",
      eraseModalTitle: "외장 USB SSD를 지우고 Linux To Go를 제작하시겠습니까?",
      eraseModalBody:
        "선택한 외장 USB SSD의 기존 파티션과 파일이 모두 삭제되고 Linux To Go 시스템이 기록됩니다. 필요한 파일은 미리 백업하세요.",
    },
    webOsDownload: {
      targetOsLabel: "현재 OS:",
      primaryBtn: {
        windows: "레시피 복사 및 Windows 앱 다운로드 (.exe)",
        macos: "레시피 복사 및 macOS 앱 다운로드 (.dmg)",
        linux: "레시피 복사 및 Linux 앱 다운로드 (.deb)",
      },
      topBarBtn: {
        windows: "복사 & Windows 앱 받기",
        macos: "복사 & macOS .dmg 받기",
        linux: "복사 & Linux .deb 받기",
      },
      altFormatsLabel: "기타 패키지:",
      cliBinaryLabel: "헤드리스 CLI:",
      trustTipTitle: {
        windows: "Windows SmartScreen 첫 실행 안내",
        macos: "macOS Gatekeeper 첫 실행 안내 (Apple Silicon)",
        linux: "Linux 패키지 설치 명령 (.deb / .rpm)",
      },
      trustTipBody: {
        windows:
          "Windows Defender SmartScreen에서 'Windows의 PC 보호' 창이 나타나면 '추가 정보' -> '실행'을 클릭하세요. 관리자 권한은 물리적 USB 섹터 기록 시에만 요청됩니다.",
        macos:
          "GoForLinux-macos-arm64.dmg를 열어 Applications로 드래그하세요. 오픈소스 미공증 빌드가 차단되면 터미널에서 실행: xattr -cr /Applications/GoForLinux.app",
        linux:
          "Ubuntu/Debian: sudo apt install ./GoForLinux-linux-amd64.deb (Fedora: sudo dnf install ./GoForLinux-linux-x86_64.rpm).",
      },
    },
    oemQr: {
      brandPickerLabel: "대상 PC 브랜드 (부팅 키, VMD 팁 및 QR 실시간 업데이트):",
      biosSetupKeyLabel: "BIOS 설정 키",
      vmdTipLabel: "NVMe / Intel VMD & Secure Boot 안내",
    },
    ventoyManager: {
      title: "Ventoy 드라이브의 기존 레시피 관리",
      refreshBtn: "새로고침",
      empty:
        "이 드라이브의 ventoy/ventoy.json에 등록된 GoForLinux 자동 설치 레시피가 아직 없습니다.",
      isoPresentBadge: "ISO 확인됨",
      isoMissingBadge: "ISO 없음",
      removeBtn: "제거",
    },
    cacheDrawer: {
      title: "로컬 캐시 관리 (ISO / To-Go 이미지 & GFLCACHE 오프라인 패키지)",
      isoSection: "캐시된 시스템 이미지",
      isoEmpty: "로컬에 캐시된 ISO 또는 Linux To Go 이미지가 없습니다.",
      offlineSection: "GFLCACHE 오프라인 패키지 & Flatpak OSTree",
      offlineDirectUnit: "개 직접 패키지",
      offlineOstreeUnit: "개 Flatpak OSTree 객체",
      offlineEmpty: "로컬에 캐시된 오프라인 패키지가 없습니다.",
      clearOfflineBtn: "GFLCACHE 비우기",
      clearingBtn: "비우는 중…",
    },
  },
  previewExtras: {
    unsetPasswordBanner:
      "관리자 비밀번호가 아직 입력되지 않아 미리보기에 <PASSWORD_NOT_SET_YET> 자리 표시자가 표시됩니다. 제작 전 '계정 및 네트워크'에서 비밀번호를 설정하세요.",
  },
  recipes: {
    button: "레시피 공유",
    galleryTitle: "원클릭 추천 스타터 레시피 (자유롭게 수정 가능)",
    gallerySubtitle:
      "개발 워크스테이션, 고주사율 Steam 게이밍, 일상 노트북, 실습실 환경을 원클릭으로 불러온 뒤 원하는 대로 조정하세요.",
    bannerAppsSuffix: "개 앱",
    bannerDismiss: "닫기",
    modalTitle: "설치 레시피 — 사전 설정 빌드 공유 및 가져오기",
    modalSubtitle:
      "레시피에는 선택한 배포판, 지역, 데스크톱 설정 및 앱 목록이 포함됩니다 (개인 계정 이름, 비밀번호 및 네트워크 자격 증명은 제외).",
    zeroSecretsBadge: "OS 및 앱 구성 레시피",
    tabExport: "현재 설정 공유",
    tabImport: "레시피 가져오기",
    nameLabel: "레시피 이름 (선택)",
    namePlaceholder: "예: 개발 & Steam 게이밍 워크스테이션",
    descLabel: "간단한 설명 (선택)",
    descPlaceholder: "예: Ubuntu 26.04 LTS + NVIDIA + 한글 입력기 + 필수 앱",
    shareCodeLabel: "컴팩트 공유 링크 / 코드 (#r=)",
    copyShareLink: "#r= 공유 링크 복사",
    copiedShareLink: "클립보드에 복사됨!",
    downloadJson: ".gfl.json 다운로드",
    copyJson: "JSON 복사",
    copiedJson: "JSON 복사됨!",
    uploadFileBtn: ".gfl.json 파일 열기...",
    pasteClipboardBtn: "클립보드에서 붙여넣기",
    clipboardEmptyError:
      "클립보드에서 유효한 #r= 링크나 .gfl.json 레시피를 찾지 못했습니다.",
    importInputLabel: "또는 #r=... 공유 링크, URL, .gfl.json 내용을 붙여넣기",
    importPlaceholder:
      '#r=eyJzY2hlbWFfdmVyc2lvbiI6MS... 또는 { "schema_version": 1, ... } 붙여넣기',
    applyBtn: "검증 및 레시피 적용",
    applying: "검증 중...",
    importSuccess:
      "레시피가 적용되었습니다! 안전 모드가 강제 적용되었으며 로컬 계정과 네트워크를 확인하세요.",
    jumpToPasswordBtn: "관리자 비밀번호 설정하러 가기 →",
    copyRawCode: "#r= 토큰만 복사",
    copiedRawCode: "토큰 복사됨!",
    copyDeepLink: "앱 실행 링크 복사 (goforlinux://)",
    copiedDeepLink: "앱 링크 복사됨!",
    copyCliCmd: "CLI 명령 복사",
    copiedCliCmd: "CLI 복사됨!",
    webHubBadge: "온라인 레시피 공방",
    webHubSubtitle:
      "브라우저에서 배포판, 데스크톱 환경설정 및 필수 앱을 선택한 뒤 데스크톱 앱으로 바로 가져오세요.",
    openInDesktopBtn: "앱이 설치되어 있나요? 바로 열기",
    close: "닫기",
  },
  preflight: {
    firmwareUefi: "UEFI 펌웨어",
    firmwareLegacy: "레거시 BIOS",
    firmwareUnknown: "펌웨어 알 수 없음",
    secureBootOn: "Secure Boot: 켜짐",
    secureBootOff: "Secure Boot: 꺼짐",
    allClear: "이 호스트에서 듀얼 부팅이나 펌웨어 방해 요소가 감지되지 않았습니다.",
    severity: {
      info: "팁",
      warning: "권장 조치",
      blocker: "조치 필요",
    },
    switchToPrefix: "전환:",
    advisoryCopy: {
      legacy_bios_detected: {
        title: "레거시 BIOS 모드 감지됨 (비-UEFI)",
        detail:
          "UEFI 부팅 USB는 UEFI 부팅 모드가 필요합니다. 메인보드 펌웨어를 UEFI로 전환하거나 구형 BIOS 호환을 위해 Ventoy 자동 설치 번들을 선택하세요.",
      },
      intel_rst_vmd_active: {
        title: "Intel RST / VMD 스토리지 컨트롤러가 활성화되어 있습니다",
        detail:
          "Intel RST/VMD RAID 모드에서는 Linux 설치 프로그램이 내장 NVMe SSD를 인식할 수 없습니다. Windows 안전 부팅 설정 후 BIOS에서 AHCI 모드로 변경(또는 VMD 비활성화)하세요.",
      },
      nvidia_secure_boot: {
        title: "NVIDIA GPU + UEFI Secure Boot 켜짐",
        detail:
          "Ubuntu 26.04 LTS는 서명된 NVIDIA 커널 모듈을 포함해 Secure Boot 환경에서 즉시 작동하며, Bazzite NVIDIA RTX도 NVIDIA Open 드라이버가 사전 내장되어 있습니다. Fedora KDE는 첫 부팅 후 MOK 키 등록이 필요합니다.",
      },
      fast_startup_enabled: {
        title: "Windows '빠른 시작 켜기'(하이브리드 최대 절전)가 활성화됨",
        detail:
          "Windows와 듀얼 부팅하기 전에 '전원 옵션 -> 전원 단추 작동 설정'에서 빠른 시작을 끄거나 Shift를 누른 채 시스템 종료를 클릭하여 공유 NTFS 파티션 및 Wi-Fi/Bluetooth 잠금을 해제하세요.",
      },
      bit_locker_enabled: {
        title: "C: 드라이브에 BitLocker 암호화가 활성화되어 있습니다",
        detail:
          "Windows 파티션 크기를 줄이거나 UEFI 부팅 순서를 변경하기 전에 48자리 BitLocker 복구 키를 Microsoft 계정이나 별도 메모에 반드시 백업하세요.",
      },
      unsupported_wifi_chipset: {
        title: "설치 중 스마트폰 USB 테더링 또는 유선 랜이 필요할 수 있음",
        detail:
          "감지된 무선 칩셋 중 일부가 기본 커널 드라이버를 포함하지 않습니다. 첫 부팅 시 추가 드라이버 다운로드를 위해 USB 테더링이나 랜선을 준비해 주세요.",
      },
      low_unallocated_disk_space: {
        title: "내장 디스크의 할당되지 않은 공간이 25 GiB 미만입니다",
        detail:
          "이 PC에 듀얼 부팅하려면 Windows 디스크 관리(diskmgmt.msc)에서 C: 또는 D:를 우클릭해 '볼륨 축소'로 50~80 GiB를 확보하세요. 중요: 확보된 검은색 '할당되지 않음' 공간을 그대로 두고 새 단순 볼륨 만들기나 포맷을 하지 마세요!",
      },
      low_system_ram: {
        title: "호스트 시스템 RAM이 4 GiB 미만으로 감지됨",
        detail:
          "최신 GNOME/KDE 데스크톱 및 설치 프로그램은 최소 4~8 GiB RAM을 권장합니다. Linux To Go 모드에서는 zram 압축 스왑이 자동으로 활성화됩니다.",
      },
      apple_silicon_target_pc_note: {
        title: "Apple Silicon Mac 호스트 — x86_64 대상 PC용 부팅 미디어 제작",
        detail:
          "Apple Silicon(ARM64) Mac에서 실행 중입니다. 제작된 UEFI USB 및 Linux To Go 포터블 SSD는 표준 x86_64 PC 및 Intel Mac 부팅용입니다 (M 시리즈 Mac은 x86_64 UEFI 미디어를 직접 부팅하지 않습니다).",
      },
    },
  },
  usbRestore: {
    button: "전체 용량 복원",
    restoring: "USB 복원 중...",
    modalTitle: "USB 드라이브를 전체 용량 일반 저장소로 복원하시겠습니까?",
    labelInput: "볼륨 레이블 (영문, 숫자, _, - · 최대 11자)",
    confirmBtn: "지우고 전체 용량 복원",
    cancelBtn: "취소",
    successTitle: "USB 드라이브가 전체 용량으로 복원되었습니다",
  },
  step1: {
    title: "Linux 시스템 및 데스크톱 환경 선택",
    subtitle:
      "Microsoft 서명 공식 UEFI Secure Boot 로더를 바이트 단위로 그대로 보존하며, 선택한 모든 최적화와 드라이버를 자동으로 구성합니다.",
    isoSize: "공식 ISO",
    arch: "아키텍처",
    experienceTitle: "설치 직후 바로 쓰는 데스크톱 최적화",
    windowsLike: "익숙한 하단 작업 표시줄 및 클릭 최소화",
    windowsLikeDesc:
      "Ubuntu Dock을 Windows 11처럼 하단에 배치합니다 (Fedora KDE 및 Bazzite KDE는 기본으로 이 레이아웃을 사용합니다).",
    autoGpu: "NVIDIA / AMD 그래픽 드라이버 자동 감지 및 설치",
    autoGpuDesc:
      "대상 PC의 GPU를 lspci로 식별하며 Secure Boot가 미서명 모듈을 차단할 경우 안전하게 건너뜁니다.",
    codecs: "MP4 / H.264 / HEVC 동영상 및 음악 코덱 기본 설치",
    codecsDesc:
      "대화형 글꼴 약관 팝업에 멈추지 않고 멀티미디어 코덱을 자동 설치합니다.",
    gamingReady: "PC 게이밍 준비 완료 (32-bit Vulkan, GameMode, MangoHud)",
    gamingReadyDesc:
      "Steam Proton으로 Windows 게임을 부드럽게 실행하는 데 필요한 런타임을 모두 준비합니다.",
    cjkFonts: "선명한 한중일 글꼴 렌더링 (Noto Sans / Serif CJK)",
    cjkFontsDesc:
      "한국어, 중국어, 일본어 웹페이지와 문서에서 글자 깨짐(두부 상자)과 흐릿함을 방지합니다.",
    atomicPrebakedBadge: "Bazzite 기본 내장",
    devToolchain:
      "개발자 툴체인 & CLI (Git, C/C++, CMake, Python, ripgrep, JetBrains Mono)",
    devToolchainDesc:
      "필수 컴파일러, 터미널 도구 및 코딩용 고정폭 글꼴을 한 번에 설치합니다.",
    atomicDevToolchainDesc:
      "Bazzite는 불변(Immutable) OS이므로 컴파일러는 Homebrew / Distrobox / ujust로 설치합니다. 이 옵션을 켜면 CN 지역 미러 활성화 시 PyPI/Cargo/Go 미러 설정은 적용됩니다.",
    containerRuntimeLabel: "컨테이너 엔진 (실습실 및 개발용)",
    containerRuntimes: {
      none: "없음 — 컨테이너 데몬 사전 설치 안 함",
      podman_rootless:
        "Rootless Podman (권장 — 데몬 없음, Docker CLI 호환)",
      docker: "Docker Engine + Compose (사용자를 docker 그룹에 자동 추가)",
    },
    imeLabel: "한국어 / 중·일 입력기 프리셋 (Wayland 네이티브)",
    imes: {
      none: "없음 (영문 / 유럽 키보드)",
      pinyin: "중국어 간체 — Pinyin (IBus / Fcitx 5)",
      mozc: "일본어 — Mozc (IBus / Fcitx 5)",
      hangul: "한국어 — Hangul 한글 입력기 (IBus / Fcitx 5)",
    },
    dotfilesLabel:
      "읽기 전용 ~/dotfiles Git 클론 (선택 · 공개 HTTPS 전용)",
    dotfilesPlaceholder: "https://github.com/username/dotfiles",
    dotfilesHint:
      "첫 부팅 시 일반 사용자 권한으로 ~/dotfiles에 복제합니다 (저장소 내 스크립트 자동 실행 안 함).",
    dotfilesInvalid:
      "자격 증명이나 쿼리 문자열이 없는 공개 HTTPS Git 저장소 URL을 입력하세요 (예: https://github.com/user/dotfiles)",
    pendingDotfilesTitle:
      "가져온 외부 레시피에 공개 ~/dotfiles 저장소가 포함되어 있습니다",
    pendingDotfilesDetail:
      "보안을 위해 외부 레시피의 dotfiles 저장소는 기본적으로 해제되어 있습니다. 신뢰할 수 있는 저장소인 경우에만 아래를 체크하세요 (Hook 비활성화 읽기 전용 복제):",
    pendingDotfilesAllow: "이 저장소를 ~/dotfiles에 함께 복제",
  },
  step2: {
    title: "Linux 계정, 언어 및 네트워크",
    subtitle:
      "관리자 계정, 언어 및 네트워크 연결을 설정합니다 (비밀번호는 표준 SHA-512 해시 형식으로 기록됩니다).",
    accountCard: "기본 관리자 계정",
    displayName: "표시 이름",
    username: "Linux 사용자 이름 (소문자 시작)",
    password: "로그인 비밀번호 (최소 4자)",
    passwordConfirm: "비밀번호 확인",
    hostname: "컴퓨터 이름 (Hostname)",
    autoLogin: "시작 시 자동 로그인 (전체 초기화 모드에서는 안전상 비활성화)",
    locale: "시스템 언어",
    timezone: "시간대 (IANA)",
    keyboard: "키보드 레이아웃 (XKB)",
    keyboardVariant: "변형 (선택, 예: nodeadkeys, intl)",
    wifiCard: "사전 Wi-Fi 자동 연결 (선택)",
    wifiDesc:
      "설치 및 첫 부팅 중에 자동으로 Wi-Fi에 연결하여 데스크톱 진입 전에 드라이버와 앱을 완성합니다.",
    importWifi: "현재 Wi-Fi 가져오기",
    importingWifi: "WLAN 읽는 중...",
    noActiveWifi: "이 PC에서 활성 Wi-Fi 연결이 감지되지 않았습니다.",
    wifiLocationPermissionRequired:
      "Windows 11 위치 서비스가 꺼져 있어 Wi-Fi 정보를 읽을 수 없습니다. 설정 -> 개인 정보 및 보안 -> 위치 -> 데스크톱 앱에서 위치에 액세스하도록 허용을 켜거나 Wi-Fi 정보를 직접 입력하세요.",
    clearWifi: "Wi-Fi 지우기",
    ssid: "Wi-Fi 네트워크 이름 (SSID)",
    wifiSecurity: "보안 방식",
    wifiSecOptions: {
      wpa_psk: "WPA2 / WPA3 호환",
      wpa3_sae: "WPA3-Personal (SAE / 6 GHz)",
      open: "개방형 (비밀번호 없음)",
    },
    wifiPsk: "Wi-Fi 비밀번호",
    wifiHidden: "숨겨진 네트워크 (SSID 브로드캐스트 안 함)",
    wifiUsbNote:
      "보안 안내: Wi-Fi를 사전 등록하면 암호가 USB 설치 설정(Linux 권한 0600)에 저장됩니다. USB를 타인에게 빌려줄 때는 전체 용량 복원으로 초기화하세요.",
    mirrorDesc:
      "ISO, 시스템 패키지, RPM Fusion 및 Flathub 미러를 동시에 측정하고 공식 폴백을 유지합니다.",
    runSpeedtest: "최고 속도 미러 측정",
    testingMirrors: "측정 중...",
    fastestMirror: "최고 속도",
    officialFallback: "공식 폴백",
    poolIso: "ISO 이미지",
    poolPkg: "시스템 패키지",
    poolFlathub: "Flathub",
    poolRpmfusion: "RPM Fusion",
    proxyToggle: "수동 HTTP / SOCKS5 프록시 사용",
    proxyHttp: "HTTP 프록시 URL (예: http://127.0.0.1:7890)",
    proxyHttps: "HTTPS 프록시 URL (선택, 비워두면 HTTP 프록시 사용)",
    proxyApplyToTargetToggle: "이 프록시를 대상 Linux OS에도 함께 기록",
    proxyHostOnlyNotice:
      "로컬 루프백 프록시는 이 PC에서 이미지 및 오프라인 패키지를 다운로드할 때만 사용되며 대상 Linux OS에는 기록되지 않습니다.",
    proxyLanScopeNotice:
      "기본적으로 이 PC의 다운로드에만 사용됩니다. 위 옵션을 켜면 대상 Linux OS에도 설정되며, 다른 네트워크에서 연결 불가 시 자동으로 직접 연결로 폴백합니다.",
    proxyDefaultScopeHint:
      "기본적으로 이 PC의 다운로드에만 적용되며 대상 Linux OS에는 기록되지 않습니다.",
    proxyScopeHostOnlyShort: "이 PC 전용",
    proxyScopeBothShort: "이 PC + Linux",
    proxySummaryPrefix: "프록시: ",
    noProxy: "프록시 제외 호스트 (쉼표로 구분)",
    noProxyHintHostOnly: "이 PC의 다운로드에만 적용됩니다.",
    noProxyHintBoth: "이 PC의 다운로드와 대상 Linux OS 모두에 적용됩니다.",
    validation: {
      displayName: ":, \", \\, $, ` 문자를 제외한 1~64자를 입력하세요",
      usernameFormat:
        "영문 소문자, 숫자, `_`, `-`만 허용 (a-z 또는 `_`로 시작, 최대 32자)",
      usernameReserved: "시스템 예약 계정 이름은 사용할 수 없습니다: ",
      passwordShort: "비밀번호는 최소 4자 이상이어야 합니다",
      passwordMismatch: "비밀번호가 일치하지 않습니다",
      hostname:
        "RFC 1123 호스트 이름 형식만 허용됩니다 (영문, 숫자, `-`, 앞뒤 `-` 불가)",
      timezone: "유효한 IANA 시간대를 입력하세요 (예: Asia/Seoul, UTC)",
      keyboardVariant: "영문 소문자, 숫자, `_`, `-`만 허용 (최대 32자)",
      wifiSsid: "Wi-Fi SSID는 제어 문자 없는 1~32 UTF-8 바이트여야 합니다",
      wifiPsk: "WPA/WPA3 암호는 8~63 UTF-8 바이트 또는 64자리 16진수여야 합니다",
      proxyEmpty: "수동 프록시 모드에서는 HTTP 또는 HTTPS/SOCKS5 URL을 입력하세요",
      proxyInvalidUrl:
        "잘못된 프록시 URL 형식입니다 (http/https/socks5://host:port): ",
      proxyApplyTargetHostOnly:
        "로컬 루프백 또는 링크-로컬 프록시 주소는 대상 Linux OS에 적용할 수 없습니다.",
      noProxyInvalid: "쉼표로 구분된 호스트만 입력하세요 (공백 및 따옴표 불가)",
    },
  },
  step3: {
    title: "앱 및 시나리오 번들 — 첫 로그인 전에 준비 완료",
    subtitle:
      "번들을 클릭해 전체 앱을 한 번에 선택하거나 번들 안에서 개별 항목만 해제할 수 있습니다. GFLCACHE 오프라인 번들링을 켜면 OS 설치 중 인터넷 없이 즉시 설치됩니다.",
    presetsTitle: "원클릭 시나리오 번들 (개별 조정 가능)",
    searchPlaceholder:
      "앱 검색 (예: Firefox, Telegram, Krita, Spotify, OBS)...",
    searching: "검색 중...",
    selectedTitle: "선택된 사전 설치 대기열",
    noAppsSelected: "깨끗한 기본 데스크톱 — 추가 타사 앱이 선택되지 않았습니다.",
    verified: "공식 인증",
  },
  step4: {
    title: "디스크 안전 정책 및 부팅 미디어 제작",
    subtitle:
      "기본 안전 모드로 Windows 드라이브를 보호하거나, 'Linux To Go 포터블 SSD'를 선택해 내장 드라이브를 전혀 건드리지 않고 외장 SSD에서 완성된 Linux 데스크톱을 바로 실행하세요.",
    safeModeTitle: "안전 사전 설정 설치 (권장)",
    wipeModeTitle:
      "완전 무인 디스크 전체 초기화 (고급 — 디스크 전체 삭제)",
    includeLive:
      "'Live 데스크톱 체험 (PC 변경 없음)' 부팅 메뉴 항목 유지",
    modes: {
      usb_uefi:
        "부팅 가능한 UEFI USB 메모리 (적응형 FAT32 / 듀얼 ESP + ISO 9660)",
      linux_to_go:
        "Linux To Go (포터블 SSD 워크스테이션)",
      virtual_usb_image: "가상 UEFI 디스크 이미지 (QEMU / dd용 .img)",
      vm_seed: "초경량 VM 시드 ISO (CIDATA / OEMDRV, 약 1 MiB)",
      ventoy_bundle: "Ventoy 자동 설치 번들 (레거시 BIOS 호환)",
    },
    isoSourceTitle: "공식 Linux ISO 원본",
    isoDownload: "최고 속도 미러에서 자동 다운로드 및 공식 SHA-256 검증",
    isoLocal: "이미 다운로드한 공식 ISO 파일 사용",
    browseIso: "ISO 선택...",
    inspectIso: "SHA-256 검증",
    inspectingIso: "확인 중...",
    layoutSingleFat32: "단일 파티션 UEFI FAT32 (< 4 GiB)",
    layoutDualEsp: "적응형 듀얼 파티션 (FAT32 ESP + ISO 9660 >= 4 GiB)",
    shaVerified: "공식 SHA-256 해시 일치",
    shaMismatch: "SHA-256이 공식 릴리스와 일치하지 않습니다!",
    skipChecksumLabel: "사용자 지정 / 수정된 ISO 허용 (공식 SHA-256 검증 건너뛰기)",
    usbPickerTitle: "대상 USB 드라이브 / 포터블 SSD (내장 디스크 자동 차단)",
    refreshUsb: "새로고침",
    fixedUsbBadge: "외장 USB SSD/HDD",
    includeFixedUsb: "외장 USB SSD / HDD 표시 (포터블 NVMe SSD 사용 시 체크!)",
    noUsbFound:
      "이동식 USB 드라이브가 감지되지 않았습니다. USB를 삽입하세요 (외장 NVMe SSD는 아래 '외장 USB SSD / HDD 표시'를 켜세요).",
    outputPathLabel: "대상 파일 / 폴더 경로",
    browseOutput: "찾아보기...",
    idleHint: "볼륨: GOFORLINUX · Microsoft 서명 Secure Boot shim/GRUB 원본 보존",
    startFlash: "사전 설정 부팅 미디어 제작",
    building: "부팅 미디어 제작 중...",
    wipeModalTitle: "완전 무인 디스크 초기화 항목을 활성화하시겠습니까?",
    wipeModalBody:
      "내장 디스크가 1개인 PC에서 이 USB로 부팅해 'ERASES ENTIRE DISK' 항목을 선택하면 추가 확인 없이 내장 드라이브 전체를 초기화합니다(다중 디스크 PC는 보조 드라이브 보호를 위해 수동 디스크 확인에서 일시 중지). 확인하려면 아래에 대문자로 WIPE를 입력하세요.",
    wipeConfirmPlaceholder: "확인하려면 WIPE 입력",
    cancel: "취소",
    confirmWipe: "전체 초기화 모드 활성화",
    doneTitle: "GoForLinux 부팅 미디어가 준비되었습니다!",
    nextBootGuide:
      "대상 PC에 USB를 꽂고 전원을 켠 직후 UEFI 부팅 메뉴 키(Dell/Lenovo F12, MSI/ASRock F11, ASUS F8/Esc, HP F9)를 눌러 'GoForLinux: Safe Preconfigured Install'을 선택하세요.",
    nextToGoGuide:
      "Linux To Go 포터블 SSD를 USB 3.2(10Gbps/20Gbps) 또는 Thunderbolt 포트에 연결하고 전원 직후 UEFI 부팅 메뉴에서 외장 SSD를 선택하세요. 첫 부팅 시 시스템 파티션이 SSD 전체 용량으로 자동 확장되며 계정, Wi-Fi, SSH 및 오프라인 앱이 적용됩니다.",
    nextFileGuide: {
      virtual_usb_image:
        "이 UEFI GPT 디스크 이미지(.img)를 QEMU/KVM(OVMF) 가상 머신에 연결하거나 dd로 물리 USB에 직접 기록하세요.",
      vm_seed:
        "VMware, VirtualBox, Proxmox 또는 QEMU/KVM에서 공식 Linux 설치 ISO와 함께 이 시드 ISO(CIDATA / OEMDRV)를 보조 CD-ROM 드라이브로 마운트하세요.",
      ventoy_bundle:
        "생성된 Ventoy 폴더 내용물(ventoy/ventoy.json 및 gfl/)을 공식 Linux ISO와 함께 Ventoy USB 데이터 파티션 루트에 복사하세요.",
    },
    phases: {
      generatingPayload: "무인 설정 페이로드 생성 중",
      resolvingChecksum: "공식 SHA-256 체크섬 확인 중",
      downloadingIso: "미러에서 공식 이미지 다운로드 중:",
      downloadingOfflinePackages: "오프라인 앱 및 Flatpak 사전 번들링 중",
      mirrorSwitched: "미러 자동 전환됨",
      verifyingChecksum: "이미지 SHA-256 무결성 검증 중",
      checksumVerified: "공식 SHA-256 검증 완료",
      formattingUsb: "UEFI GPT 파티션 포맷 중:",
      writingFiles: "파일 기록 중:",
    },
  },
  preview: {
    title: "생성된 무인 매니페스트 및 UEFI GRUB 메뉴 미리보기",
    subtitle:
      "비밀번호는 솔트 해시($6$) 처리되며 모든 셸 값은 안전하게 이스케이프되고 공식 Secure Boot 바이너리는 원본 그대로 유지됩니다.",
    tabManifest: "무인 매니페스트",
    tabGrub: "UEFI GRUB 메뉴 (grub.cfg)",
    tabFiles: "오버레이 파일 트리",
    rendering: "미리보기 렌더링 중...",
    close: "미리보기 닫기",
  },
  studio: {
    webSteps: {
      system: "배포판 및 지역",
      apps: "소프트웨어",
      flash: "공유 및 전달",
    },
    webRegionLabel: "지역 및 미러 우선순위",
    webRecipeQrTitle: "레시피 QR 코드 스캔",
    webRecipeQrSubtitle:
      "민감한 비밀 정보는 전혀 포함되지 않습니다 — 다른 기기로 전달하거나 GoForLinux 데스크톱 앱에서 바로 여세요.",
    webRecipeQrTooLarge:
      "선택한 앱이 많아 단일 QR 코드 용량을 초과했습니다. 대신 '레시피 링크 복사' 또는 .gfl.json 다운로드를 사용해 주세요.",
    modeCards: {
      usb_uefi: {
        title: "UEFI USB 설치 디스크",
        desc: "공식 Secure Boot 서명을 유지하며 Windows 듀얼부팅 또는 클린 설치를 지원합니다.",
      },
      linux_to_go: {
        title: "Linux To Go SSD",
        desc: "USB 3.2 / NVMe 외장 SSD에 영구 Linux 데스크톱 구축 — 내장 디스크 무접촉.",
      },
      ventoy_bundle: {
        title: "Ventoy 멀티 ISO",
        desc: "기존 Ventoy 드라이브에 무인 설치 레시피를 추가해 여러 ISO와 공존합니다.",
      },
      vm_seed: {
        title: "VM 시드 ISO",
        desc: "QEMU, VMware, VirtualBox, Proxmox용 CIDATA / OEMDRV 시드 ISO.",
      },
    },
    devDrawerTitle: "개발자 및 고급 환경 설정",
    devDrawerSubtitle:
      "선택적 개발 도구 모음, Podman / Docker 컨테이너 런타임 및 샌드박스 HTTPS Dotfiles.",
    emptySearchTitle: "현재 검색 조건과 일치하는 앱이 없습니다.",
    emptySearchReset: "검색 및 필터 초기화",
    badges: {
      deb: "DEB",
      rpm: "RPM",
      flatpak: "Flatpak",
      pre_baked: "기본 포함",
      native: "네이티브",
    },
    resetModalTitle: "저장된 환경설정을 초기화할까요?",
    resetModalBody:
      "기본 배포판, 지역, 소프트웨어 선택 및 로컬 입력값이 초기화됩니다. 다운로드된 ISO 캐시는 삭제되지 않습니다.",
    resetModalConfirm: "환경설정 초기화",
    errorBoundaryTitle: "워크벤치 렌더링 중 오류가 발생했습니다",
    errorBoundaryReload: "화면 초기화 및 복구",
  },
  v05: {
    navAriaLabel: "설정 단계",
    wipeBadge: "전체 삭제",
    toGoBadge: "외장 SSD",
    webBadge: "웹 공방",
    arch64Label: "64비트 PC",
    toolsBtn: "디스크 및 캐시 도구",
    clipboardBanner: {
      detected: "클립보드에서 GoForLinux 레시피를 감지했습니다:",
    },
    preflightModal: {
      title: "현재 PC 하드웨어 및 펌웨어 점검",
      firmwareLabel: "펌웨어",
      memoryLabel: "메모리",
      bootMenuLabel: "부팅 메뉴 키",
      unallocatedLabel: "내장 미할당 공간",
      refreshBtn: "이 PC 다시 점검",
      refreshingBtn: "점검 중…",
      closeBtn: "닫기",
    },
    modes: {
      primaryTitle: "Linux 사용 방식을 선택하세요",
      primarySubtitle:
        "목적을 먼저 고르면 안전 검사, 이미지 형식 및 디스크 안내가 자동으로 맞춰집니다.",
      advancedTitle: "고급 미디어 모드 (Beta)",
      advancedSummary: "Ventoy 멀티 ISO, VM 시드 ISO, 가상 디스크 이미지",
      betaBadge: "Beta",
      virtualUsbTitle: "가상 UEFI 디스크 (.img)",
      virtualUsbDesc: "QEMU/KVM 테스트 또는 dd 직접 쓰기용 UEFI GPT 디스크 이미지.",
      recipeAppliedToast: "추천 레시피를 적용했습니다:",
    },
    apps: {
      showPkgFormats: "패키지 형식 배지 표시",
      clearSearchLabel: "검색 지우기",
      searchResultCountPrefix: "표시 중:",
      searchResultCountSuffix: "개 앱",
    },
    account: {
      displayNamePlaceholder: "예: Minjun Kim",
      usernamePlaceholder: "예: minjun",
      hostnamePlaceholder: "예: minjun-pc",
      timezoneLabel: "도시 / 시간대",
      timezoneSearchPlaceholder: "도시 또는 시간대 검색 (예: Seoul, Tokyo, UTC)…",
      timezoneCustomOption: "사용자 지정 IANA 시간대…",
      showPassword: "비밀번호 표시",
      hidePassword: "비밀번호 숨기기",
      mirrorSummaryPrefix: "최적 미러:",
      mirrorProxyTitle: "미러 속도 테스트 및 수동 프록시 (선택)",
    },
    flash: {
      targetScopeTitle: "이 드라이브는 어떤 PC용인가요?",
      targetScopeThisPc: "현재 이 PC에 설치",
      targetScopeOtherPc: "다른 PC용으로 제작",
      targetScopeOtherPcNote:
        "다른 컴퓨터용으로 제작 중이므로 현재 PC 전용 Windows 경고는 숨겼습니다.",
      prepChecklistTitle: "재부팅 전 준비 체크리스트",
      prepRecheckBtn: "이 PC 다시 점검",
      prepRecheckingBtn: "점검 중…",
      vmdGuideTitle: "BIOS에서 Intel VMD/RST를 AHCI로 안전하게 바꾸는 순서",
      vmdCopyCmdBtn: "명령 복사",
      vmdCopiedCmd: "복사됨!",
      vmdSteps: [
        "1. Windows 관리자 명령 프롬프트에서 실행: bcdedit /set {current} safeboot minimal",
        "2. 재부팅 후 BIOS에서 저장장치 모드를 Intel VMD/RST에서 AHCI로 변경하고 저장합니다.",
        "3. Windows가 안전 모드로 한 번 부팅되도록 둡니다 (AHCI 드라이버 자동 적용).",
        "4. 관리자 명령 프롬프트에서 bcdedit /deletevalue {current} safeboot 실행 후 정상 재부팅합니다.",
      ],
      summaryTitle: "제작 설정 요약",
      summaryDistro: "대상 시스템",
      summaryMode: "제작 모드",
      summaryAccount: "관리자 계정",
      summaryApps: "선택된 앱",
      ctaMissingPrefix: "먼저 완료하세요:",
      showExternalSsdBtn: "외장 포터블 SSD 표시",
      benchStepPrompt:
        "1단계: Linux To Go를 만들기 전에 1초 SSD 속도 점검을 먼저 실행하세요.",
      benchWriteSpeedLabel: "4K 랜덤 쓰기",
      benchMethodDirectIo: "Direct I/O 4K QD4",
      benchMethodBuffered: "버퍼 배치 4K",
      benchMethodHardwareProbe: "하드웨어 버스 감지",
      benchMethodRawDevice: "원시 장치 4K",
      benchHardwarePass: "외장 SSD / UASP 감지됨 (미마운트)",
      benchHardwareFail: "마운트된 파티션 없음 · 일반 USB 스틱 감지",
      benchOverrideBadge: "속도 제한 수동 우회됨",
      benchOverrideToggleTitle: "고급 옵션: 속도 검사 우회 계속 (권장하지 않음)",
      benchOverrideWarning:
        "USB 허브·어댑터나 미마운트 파티션 영향으로 외장 SSD 속도가 낮게 측정된 경우에만 사용하세요. 저속 USB 스틱에 강행하면 시스템이 심하게 멈출 수 있습니다.",
      benchOverrideCheckbox:
        "외장 SSD임을 확인했습니다 — 5.0 MB/s 속도 제한을 우회하고 계속 진행",
      topologyToggleTitle: "파티션 구조 상세 보기",
      topologyLegendEsp: "부팅 파티션 (ESP)",
      topologyLegendIso: "설치 이미지",
      topologyLegendSingle: "부팅 + 설치 (FAT32)",
      topologyLegendCache: "오프라인 앱 (GFLCACHE)",
      topologyLegendFree: "여유 공간",
      topologyLegendTogoRoot: "Linux 시스템 (첫 부팅 시 자동 확장)",
      topologyLegendTogoSeed: "초기 설정 시드",
      volumesPrefix: "볼륨/드라이브:",
      usbEraseWarningFixed:
        "주의: 외장 고정 드라이브(SSD/HDD)입니다. 삭제 전에 위 드라이브 문자와 모델명을 꼭 다시 확인하세요.",
      usbEraseArmedExtraTitle: "전체 디스크 자동 삭제 항목도 활성화됨",
      usbEraseArmedExtraBody:
        "위 USB 초기화 외에도 단일 디스크 PC에서 전체 삭제 부팅 항목을 선택하면 내장 디스크 전체가 삭제됩니다.",
      progressTitle: "부팅 미디어 제작 중",
      progressTechnicalDetails: "기술 오류 상세 보기",
      progressBackBtn: "설정 확인으로 돌아가기",
      completionStepsTitle: "Linux를 시작하는 3단계",
      completionMakeAnotherBtn: "다른 드라이브 제작",
      completionToGoBootActionLabel: "UEFI 부팅 작업",
      completionToGoBootActionValue: "부팅 메뉴에서 외장 USB SSD 선택",
      completionEntrySafe: "안전한 사전 설정 설치",
      completionEntryWipe: "전체 디스크 무인 삭제 (ERASES DISK)",
    },
    tools: {
      title: "도구 및 진단 로그",
      subtitle:
        "Linux 부팅 USB 전체 용량 복원, 로컬 캐시 관리, 또는 민감 정보가 제거된 진단 보고서를 내보낼 수 있습니다.",
      restoreTab: "USB 용량 복원",
      cacheTab: "로컬 캐시",
      diagnosticsTab: "진단 및 로그",
      selectDriveLabel: "복원할 USB 드라이브 선택",
      noDrivesFound: "이동식 USB가 감지되지 않았습니다. 연결 후 새로 고침을 누르세요.",
      restoreWarningHint:
        "선택한 드라이브의 모든 파티션과 파일이 삭제되고 단일 전체 용량 파티션으로 재포맷됩니다.",
      diagLogPathLabel: "롤링 로그 파일 경로",
      diagPrivacyNote:
        "비밀번호, Wi-Fi 키, 프록시 자격 증명 및 토큰은 로그 기록 및 내보내기 전에 자동으로 마스킹됩니다.",
      diagExportBtn: "민감 정보 제거 진단 보고서 내보내기 (.json)",
      diagExporting: "내보내는 중…",
      diagExportSuccess: "진단 보고서가 저장되었습니다:",
      diagRefreshBtn: "로그 새로 고침",
      diagEmptyLog: "아직 기록된 로그가 없습니다.",
      diagCopyPathBtn: "경로 복사",
    },
    updateBanner: {
      availablePrefix: "새 GoForLinux 버전이 출시되었습니다:",
      viewReleaseBtn: "릴리스 보기",
      dismissLabel: "업데이트 알림 닫기",
    },
    webHandoff: {
      summaryTitle: "현재 레시피 요약",
      summaryDistroLabel: "시스템",
      summaryRegionLabel: "지역",
      summaryTweaksLabel: "데스크톱 최적화",
      summaryAppsLabel: "선택된 앱",
      mobileTitle: "이 레시피를 PC로 보내기",
      mobileSubtitle:
        "USB 제작은 Windows, macOS 또는 Linux PC에서 진행합니다. 아래 링크를 복사하거나 PC에서 QR 코드를 스캔해 설정을 바로 불러오세요.",
      moreOptionsTitle: "추가 패키지, CLI 명령 및 공유 링크",
      webPreviewTitle: "레시피 설정 요약",
      webPreviewSubtitle:
        "비밀 정보가 없는 레시피 JSON(비밀번호 및 Wi-Fi 키 제외).",
      webPreviewTabRecipe: "레시피 JSON",
    },
  },
  guided: {
    theme: {
      groupLabel: "화면 테마",
      system: "시스템 설정",
      light: "라이트",
      dark: "다크",
      cycleLabel: "라이트/다크 테마 전환",
    },
    modeSwitch: {
      toExpert: "전문가 모드",
      toGuided: "초보자 가이드",
      toExpertTitle: "전체 전문가 워크벤치로 전환 (모든 설정 유지)",
      toGuidedTitle: "단계별 초보자 가이드로 돌아가기 (모든 설정 유지)",
    },
    welcome: {
      badge: "쉬운 Linux 시작",
      title: "가장 편한 방식으로 Linux를 시작하세요",
      subtitle:
        "원하는 방식을 선택하면 자동으로 기억되며, 오른쪽 상단에서 언제든 전환할 수 있습니다.",
      guidedTag: "추천",
      guidedTitle: "초보자 맞춤 가이드",
      guidedDesc:
        "간단한 질문 3~4개에 답하면 용도에 맞는 Linux, 그래픽 드라이버, 한글 입력기, 필수 앱까지 안전하게 자동 구성합니다.",
      guidedBullets: [
        "어려운 용어 없이 평소 사용 목적만으로 간편 선택",
        "그래픽 카드와 한국어·입력기 자동 맞춤 설정",
        "기존 Windows/macOS를 실수로 지우지 않는 안전 설계",
      ],
      guidedCta: "초보자 가이드 시작",
      expertTitle: "전문가 워크벤치",
      expertDesc:
        "5가지 제작 모드, 배포판 비교, SSH 키, Docker/Podman, 미러 속도 측정 및 원본 설정 프리뷰를 직접 제어합니다.",
      expertBullets: [
        "전체 5가지 출력 모드(USB, Linux To Go, Ventoy, VM 시드, 디스크 이미지)",
        "미러 속도 테스트, GitHub 미러 및 로컬 분할 이미지 검증",
        "자동 설치 설정 및 GRUB 소스 전체 미리보기",
      ],
      expertCta: "전문가 워크벤치 열기",
      footerNote: "두 모드는 동일한 설정을 공유하므로 언제든 전환해도 입력 내용이 사라지지 않습니다.",
      importRecipeBtn: "웹에서 미리 구성하셨나요? 레시피 가져오기",
      blockerWarningTitle: "이 컴퓨터에 대한 중요 안내",
    },
    shell: {
      desktopSteps: ["사용 방식", "주요 용도", "앱 선택", "계정 및 제작"],
      webSteps: ["주요 용도", "앱 선택", "레시피 가져오기"],
      stepProgressLabel: "단계",
      importedBannerPrefix: "공유 레시피를 불러왔습니다:",
      prevBtn: "이전",
      nextBtn: "다음",
    },
    goalStep: {
      title: "이 Linux를 어떻게 사용하고 싶으신가요?",
      subtitle: "원하는 방식을 골라주세요. 두 방식 모두 현재 컴퓨터의 데이터를 안전하게 보호합니다.",
      togoBadge: "기존 PC 무변경 · 무위험 체험",
      togoTitle: "외장 SSD에 담아 어느 PC에서나 부팅",
      togoDesc:
        "외장 포터블 SSD에 완전한 Linux를 담습니다. 꽂으면 바로 내 Linux로 부팅되고, 빼면 원래 컴퓨터는 그대로 유지됩니다.",
      togoTip: "32 GB 이상의 외장 포터블 SSD가 필요합니다",
      usbBadge: "설치 USB · 설치 디스크 직접 확인",
      usbTitle: "컴퓨터에 설치 (Windows와 듀얼 부팅 또는 교체)",
      usbDesc:
        "범용 Linux 설치 USB를 만듭니다. 재부팅 후 Windows 옆에 함께 설치하거나 원하는 디스크를 직접 확인해 설치할 수 있습니다.",
      usbTip: "16 GB 이상의 빈 USB 메모리만 있으면 됩니다",
      betaBadge: "Beta",
      advancedToggle: "Ventoy 멀티부팅, 가상 머신 시드 또는 전체 디스크 자동 삭제가 필요하신가요?",
      advancedSummary: "Ventoy 드라이브, VM 시드 ISO, 가상 디스크 또는 전문가 모드 전환",
      advancedSwitchExpert: "고급/초기화 옵션을 위해 전문가 모드로 전환",
    },
    purposeStep: {
      title: "이 컴퓨터로 주로 무엇을 하시나요?",
      subtitle:
        "가장 비슷한 용도를 선택하면 최적의 Linux 배포판, 드라이버, 한국어 환경을 자동으로 맞춰드립니다.",
      cards: {
        everyday: {
          title: "일상 업무, 웹 서핑, 영상 시청, 학습",
          badge: "안정적 & 익숙함",
          desc: "웹 서핑, 문서 작업, 영상 감상, 구형 노트북 활용에 가장 안정적이며 5년 무료 보안 업데이트를 제공합니다.",
        },
        gaming: {
          title: "PC 게임 (Steam / AAA / 게임패드)",
          badge: "즉시 플레이",
          desc: "Steam, 컨트롤러 지원, 그래픽 드라이버가 사전 구성되어 첫 부팅 후 바로 게임을 즐길 수 있습니다.",
        },
        dev: {
          title: "코딩, 개발 학습, 깔끔한 데스크톱",
          badge: "모던 & 쾌적",
          desc: "익숙한 Windows 스타일 하단 작업 표시줄과 최신 개발 도구를 쾌적하게 사용할 수 있습니다.",
        },
        custom: {
          title: "선호하는 Linux가 있어 직접 고를게요",
          badge: "직접 선택",
          desc: "지원되는 4가지 Linux 배포판을 직접 비교하고 데스크톱 스타일을 선택합니다.",
        },
      },
      recommendationTitle: "맞춤 추천 구성:",
      reasons: {
        everydayDefault: "하드웨어 호환성이 가장 뛰어나고 누구나 쉽게 적응할 수 있습니다.",
        gamingNvidia: "NVIDIA 그래픽 카드가 감지되어 드라이버가 사전 탑재된 게이밍 버전을 자동 선택했습니다.",
        gamingAmdIntel: "Steam, Proton 및 AMD/Intel 드라이버가 사전 내장되어 별도 설정 없이 바로 플레이할 수 있습니다.",
        devDefault: "익숙한 Windows 스타일 KDE 데스크톱과 최신 개발 도구를 함께 제공합니다.",
        devNvidiaSecureBoot:
          "NVIDIA 그래픽과 보안 부팅(Secure Boot)이 감지되어 보안 부팅을 끄지 않아도 원활한 Ubuntu를 우선 추천했습니다.",
        customChoice: "직접 선택한 Linux 배포판과 데스크톱 설정을 사용합니다.",
      },
      summaryTaskbarBottom: "익숙한 하단 작업 표시줄",
      summaryTaskbarSide: "기본 측면 독",
      summaryDriversCodecs: "GPU 드라이버 및 미디어 코덱 자동 구성",
      summaryImePrefix: "입력기:",
      tuneToggleOpen: "시스템 또는 데스크톱 스타일 미세 조정",
      tuneToggleClose: "미세 조정 닫기",
      chooseDistroLabel: "Linux 배포판 변경",
      desktopStyleLabel: "작업 표시줄 스타일",
      desktopStyleBottom: "하단 작업 표시줄 (Windows 스타일)",
      desktopStyleDefault: "배포판 기본 레이아웃",
      webRegionTitle: "사용 지역",
      webRegionHint: "지역에 맞는 필수 앱, 입력기, 빠른 미러 서버를 자동으로 맞춰줍니다.",
      bazziteCnMirrorHint:
        "안내: Bazzite 게이밍 이미지는 약 8 GB입니다 (16 GB 이상 USB 필요). 중국 본토 네트워크에서는 화면 상단 환경 표시줄에서 HTTPS GitHub 미러를 설정해 다운로드 속도를 높일 수 있습니다.",
    },
    appsStep: {
      title: "자주 쓰는 앱도 함께 설치해 드릴까요?",
      subtitle:
        "선택하신 용도에 맞춰 필수 앱을 미리 체크해 두었습니다. 눌러서 자유롭게 추가하거나 뺄 수 있습니다.",
      selectedPrefix: "선택됨",
      selectedUnit: "개 앱",
      noneSelected: "선택된 앱 없음 (깔끔한 기본 구성)",
      clearBtn: "전체 해제",
      searchPlaceholder: "앱 검색 (예: Chrome, VLC, VS Code)…",
      includedBadge: "기본 내장",
      offlineTitle: "설치 드라이브에 앱 미리 담아두기 (32 GB 이상 권장)",
      offlineDesc:
        "드라이브를 만들 때 앱을 미리 내려받아 저장하므로 첫 부팅 후 기다리지 않고 바로 사용할 수 있습니다.",
    },
    setupStep: {
      title: "계정 설정 및 드라이브 선택",
      subtitle: "거의 다 끝났습니다! 로그인 정보와 대상 드라이브를 선택하고 마지막으로 확인해 주세요.",
      accountTitle: "1. 로그인 계정",
      accountHint: "새 Linux 데스크톱 로그인에 사용되며 이 컴퓨터 안에서만 안전하게 처리됩니다.",
      passwordHint: "로그인 및 시스템 변경 확인에 사용됩니다 (최소 4자)",
      nonAsciiNoticePrefix: "로그인 사용자 이름은 자동으로 다음으로 설정됩니다:",
      nonAsciiCustomizeLink: "영문 이름으로 직접 변경",
      autoLoginLabel: "컴퓨터를 켜면 자동으로 데스크톱에 로그인",
      wifiTitle: "2. Wi-Fi 자동 연결 (선택)",
      wifiSubtitle: "첫 부팅부터 자동으로 Wi-Fi에 연결되도록 미리 설정합니다.",
      wifiSyncBtn: "현재 컴퓨터의 Wi-Fi 한 번에 가져오기",
      wifiSyncedBadge: "자동 연결 Wi-Fi:",
      wifiManualToggle: "Wi-Fi 이름과 비밀번호 직접 입력",
      regionSummaryTitle: "3. 지역, 다운로드 속도 및 로컬 이미지",
      regionEditBtn: "수정",
      regionDoneBtn: "닫기",
      regionMirrorsOn: "빠른 지역 미러 자동 최적화 켜짐",
      regionMirrorsOff: "공식 서버만 사용",
      regionLocalImageTag: "로컬 이미지",
      regionGithubMirrorTag: "GitHub 가속 켜짐",
      driveTitle: "3. 대상 드라이브 선택",
      confirmTitle: "제작 전 최종 확인",
      confirmRowGoal: "제작 대상",
      confirmRowSystem: "시스템 및 앱",
      confirmRowAccount: "로그인 계정",
      confirmRowTarget: "초기화될 드라이브",
      confirmNotSet: "미설정",
      confirmAutoLogin: "자동 로그인",
      confirmPasswordLogin: "부팅 시 비밀번호 입력",
      confirmSafeBanner:
        "안전 보장: 위에서 선택한 외장 드라이브에만 기록되며, 컴퓨터의 내장 디스크나 기존 Windows/macOS 파일은 절대 건드리지 않습니다.",
      confirmWipeWarning:
        "현재 '대상 PC 전체 디스크 삭제' 항목이 활성화되어 있습니다. 안전하게 체험하려면 안전 모드로 되돌리세요.",
      confirmDisarmBtn: "안전 모드로 되돌리기",
      missingCtaPrefix: "잠깐 — 먼저 완료해 주세요:",
      stages: ["설정 준비", "다운로드 및 검증", "드라이브 기록", "마무리 확인"],
      githubQuickFixTitle:
        "GitHub 다운로드 시간이 초과되었나요? 한 번 클릭해 가속 미러를 적용하고 다시 시도하세요:",
      githubQuickFixHint: "미러를 사용해도 암호화 서명 및 SHA-256 무결성 검증은 동일하게 유지됩니다.",
      githubQuickFixBtn: "적용:",
      githubCustomBtn: "미러 설정 열기",
      doneTitle: "제작 완료! Linux 부팅 드라이브가 준비되었습니다",
      doneSubtitle: "아래 3단계 안내에 따라 재부팅하면 바로 새 Linux를 사용할 수 있습니다.",
      webHandoffTitle: "Linux 레시피가 준비되었습니다!",
      webHandoffSubtitle:
        "링크를 복사하거나 QR 코드를 스캔해 PC의 데스크톱 앱으로 그대로 가져가세요 — 비밀번호 등 개인정보는 저장되지 않습니다.",
    },
  },
  envBar: {
    ariaLabel: "시스템 환경 및 다운로드 미러",
    localizationCardTitle: "시스템 언어, 입력기 및 키보드 배열",
    localizationWebHint:
      "대상 시스템 언어, 시간대 및 키보드 배열은 데스크톱 앱을 열 때 자동으로 감지됩니다.",
    keyboardUsHint:
      "표준 ANSI 키보드는 US (QWERTY), 한국어 전용 배열은 두벌식을 선택하세요.",
    timezoneAndVariantTitle: "시간대 및 키보드 변형",
    regionShort: {
      global: "글로벌 미러",
      cn: "중국 미러",
      jp: "일본 미러",
      kr: "한국 미러",
    },
    officialOnlyShort: "공식 원본만",
    imeShort: {
      none: "입력기 없음",
      pinyin: "병음",
      mozc: "Mozc",
      hangul: "한글",
    },
    modifiedFromHostBadge: "이 PC 기본값과 다름",
    resetToHostBtn: "PC 기본값 복원",
    adjustBtn: "조정",
    jumpLocalizationBtn: "언어 및 입력",
    jumpNetworkBtn: "미러 및 프록시",
    modalTitle: "시스템 환경 및 다운로드 미러 설정",
    modalSubtitle:
      "시스템 언어, 입력기, 키보드 배열은 다운로드 미러 지역과 완전히 독립되어 있습니다.",
    resetAllPrefsBtn: "모든 환경설정 초기화…",
    offlineSummaryOn: "오프라인 앱 번들 켜짐 (GFLCACHE)",
    offlineSummaryOff:
      "오프라인 번들 꺼짐 (선택한 앱은 첫 부팅 시 온라인 설치)",
    offlineChangeInAppsBtn: "앱 탭에서 변경",
    offlineSidebarOn: "오프라인 포함",
    guidedImageBarAuto: "공식 검증 이미지 자동 다운로드",
    guidedImageBarLocal: "로컬 이미지 사용",
    guidedImageBarToggle: "로컬 이미지 / GitHub 미러",
    summaryKeyboardLabel: "키보드",
    summaryRouteLabel: "다운로드 경로",
    webRegionInlineLabel: "다운로드 미러",
    proxyBadge: "프록시",
  },
};
