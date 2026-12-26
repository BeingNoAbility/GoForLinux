import type { Dictionary } from "./en.ts";

export const jaJP: Dictionary = {
  regionLabel: "ダウンロードミラー地域",
  regions: {
    global: "グローバル (標準)",
    cn: "中国本土 (CN)",
    jp: "日本 (JP)",
    kr: "韓国 (KR)",
  },
  nav: {
    next: "次へ",
    previewConfig: "設定確認",
  },
  workbench: {
    sections: {
      system: "OSと言語・入力",
      apps: "アプリとオフライン",
      account: "アカウントとネットワーク",
      flash: "確認と作成",
    },
    subtitles: {
      tweaksSuffix: "項目を最適化",
      passwordPending: "パスワード未設定",
      webLocalOnly: "PCアプリでローカル設定",
      accountReady: "設定完了",
      mirrorDefault: "公式ミラー",
      appsSelected: "選択済",
      appsUnit: "個",
      appsClean: "クリーン構成",
      safeInstall: "安全なディスク確認",
      toGoPortable: "ポータブルSSD",
      webExportReady: "レシピ出力可能",
      wipeArmed: "全消去モード有効",
    },
    status: {
      readyToBuild: "すべての必須チェックを通過しました",
      webWorkshopReady:
        "レシピ準備完了 — リンクをコピーするかデスクトップ版でUSBを作成",
      pendingItems: "件の未入力",
      errorItems: "件の要修正",
      buildingLocked: "メディア作成中 — 設定は一時的に読み取り専用です",
      webGoToExport: "レシピを出力してPCで作成",
      prevSection: "前へ",
      nextSection: "次へ進む",
      hardwareOk: "UEFI事前チェックOK",
      hardwareIssues: "件のハードウェア通知",
      webWorkshopSidebarBadge: "オンラインレシピ工房",
      resetPrefsTitle: "保存されたローカル設定を初期状態に戻す",
      collapseSidebar: "サイドバーを折りたたむ (Ctrl+\\)",
      expandSidebar: "サイドバーを展開する (Ctrl+\\)",
      openNavMenu: "ナビゲーションメニューを開く",
      closeNavMenu: "ナビゲーションメニューを閉じる",
    },
  },
  accountExtras: {
    sectionTitle: "管理者アカウントとネットワーク",
    sectionSubtitle:
      "管理者アカウントを設定し、必要に応じて Wi-Fi 自動接続・ダウンロードミラー・プロキシを調整します。",
    webPrivacyNotice:
      "Web工房ではOS、入力方式、ミラー地域、アプリ構成をカスタマイズできます。ユーザー名、パスワード、SSH公開鍵はデスクトップアプリでメディアを作成する際に入力します。",
    derivedSummaryLabel: "システム識別子",
    passwordHint: "ログインと sudo 権限昇格に必須（4文字以上）",
    regionCardTitle: "ダウンロードミラーとネットワーク経路",
    regionSwitchDesc:
      "ダウンロードミラーとパッケージ取得元のみを変更します。システム言語・入力方式・キーボード配列・選択済みアプリは変わりません。",
    sshKeysLabel: "SSH 公開鍵の事前登録（任意）",
    sshKeysPlaceholder:
      "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAA... user@workstation（1行に1鍵）",
    sshKeysHint:
      "対象システムの ~/.ssh/authorized_keys に配置されます（共有レシピには含まれません）。",
    sshServerToggle:
      "OpenSSH サーバーを有効化（公開鍵設定時はパスワードSSHログインを自動無効化）",
    sshKeyOnlyBadge: "公開鍵認証のみに強化済",
    sshKeyInvalid:
      "有効な1行形式の OpenSSH 公開鍵を入力してください（ssh-ed25519 / ecdsa / ssh-rsa、最大16鍵、command= 不可）",
    nonAsciiUsernameAlertTitle:
      "Linux ログインユーザー名は自動的に `linuxuser` に設定されます",
    nonAsciiUsernameAlertBody:
      "日本語などの非ASCII表示名は Linux のログインIDに使用できません。ログイン画面ではユーザー名 `linuxuser` を入力するか、下のボタンから半角英数のユーザー名を設定してください。",
    nonAsciiUsernameCustomizeBtn: "ユーザー名を変更",
    useMirrorsToggle:
      "地域ミラーサーバーを使用する（自動速度計測・ミラー最適化）",
    useMirrorsDesc:
      "オフにするとサードパーティミラーを使用せず、公式の ISO / APT / DNF / Flathub サーバーのみへ直接接続します。",
    useMirrorsOffSummary: "公式アップストリームのみ使用（ミラー無効）",
    useMirrorsOffNote:
      "地域ミラーは無効です。ダウンロード、OSパッケージ更新、Flatpak はすべて公式サーバーから直接取得されます。",
    githubMirrorTitle: "GitHub リリース用ミラー加速（任意・HTTPSのみ）",
    githubMirrorDesc:
      "GitHub への接続が遅い・不安定な環境で、Linux To Go イメージ（.raw.zst / .part00）やカタログ・チェックサムの取得を高速化します。",
    githubMirrorPlaceholder: "https://gh-proxy.org",
    githubMirrorDirectPreset: "GitHub 直結（デフォルト）",
    githubMirrorInvalid:
      "認証情報やクエリ文字列を含まない有効な HTTPS ミラープレフィックス URL を入力してください（例: https://gh-proxy.org）",
    githubMirrorTrustBadge:
      "ミラー経由でも Ed25519 Minisign 署名＋SHA-256 検証を厳格に維持",
    keyboardLayouts: {
      us: "英語 US (QWERTY)",
      gb: "英語 UK (QWERTY)",
      de: "ドイツ語 (QWERTZ)",
      fr: "フランス語 (AZERTY)",
      es: "スペイン語",
      br: "ブラジル・ポルトガル語 (ABNT2)",
      jp: "日本語 (JIS配列)",
      kr: "韓国語 (2ボル式)",
    },
  },
  networkExtras: {
    sectionTitle: "Wi-Fi 自動接続、ミラー速度テスト、プロキシ",
    sectionSubtitle:
      "すべて任意項目です。Wi-Fiを事前登録すると、インストール中および初回起動前にドライバとアプリを自動導入できます。",
    mirrorPoolPreviewBadge: "地域推奨ミラープール",
  },
  bundleExtras: {
    stateAll: "すべて選択中",
    statePartial: "カスタム選択",
    stateNonePrefix: "収録",
    stateNoneSuffix: "アプリ",
    gamingEnvChip: "ゲーミング基盤 (32-bit Vulkan / GameMode / MangoHud)",
    preservedNotice: "他のパックや個別選択で使用中のアプリを保持しました: ",
    libraryTitle: "統合ソフトウェアライブラリ",
    librarySubtitle:
      "上のパック内チップまたは下のカードをクリックして自由に増減できます。重複は自動的に統合されます。",
    nativeSteamTip:
      "ヒント：GPUドライバ、GameMode、コントローラudev連携の互換性が高い公式ネイティブ版「Steam」(DEB/RPM) の利用を推奨します。",
    manageQueue: "選択一覧を管理",
    collapseQueue: "一覧を閉じる",
    clearAll: "すべて解除",
    sourceNative: "公式パッケージ",
    sourceFlatpak: "Flathub",
    categories: {
      all: "すべて表示",
      browser: "ブラウザ",
      social_office: "連絡・オフィス",
      media: "メディア再生",
      gaming: "ゲーム",
      dev_creator: "開発・制作",
    },
  },
  flashExtras: {
    readinessFixAction: "今すぐ入力 →",
    readinessPass: "すべての必須設定と出力メディアの準備が整いました",
    readinessMsgs: {
      displayNamePending: "Linux 管理者名とログインパスワードが未設定です",
      passwordPending: "Linux 管理者パスワードが未入力です",
      passwordConfirmPending: "確認用パスワードを再入力してください",
      usbTargetMissing:
        "書き込み先のUSBメモリ／外付けSSDを選択してください（または出力モードを変更）",
      outputPathMissing: "出力先のファイルまたはフォルダパスを指定してください",
      localIsoMissing: "ローカルの公式 Linux ISO ファイルを選択してください",
      localIsoLayoutInvalid:
        "ローカル ISO が UEFI x86_64 構造検証に合格しませんでした",
      localIsoChecksumMismatch:
        "ローカル ISO の SHA-256 が公式リリースと一致しません",
      usbDiskTooSmall:
        "選択した USB メモリの容量がこのシステムイメージに対して不足しています（16 GB 以上の USB 推奨）",
      togoDiskTooSmall:
        "Linux To Go には 32 GB 以上の USB 3.2 SSD または NVMe ポータブル SSD が必要です",
      togoSpeedTooSlow:
        "選択したUSBドライブが Linux To Go の 5.0 MB/s 4Kランダム書込基準を満たしていません",
      localToGoImageMissing:
        "ローカルの Linux To Go イメージ (.raw.zst / .part00 / .img.zst / .raw) を選択してください",
      localToGoImageInvalidExt:
        "有効な .raw.zst、.raw.zst.part00、.img.zst、.raw、または .img イメージを選択してください",
    },
    vmSeedModeNote:
      "VM シード ISO は仮想マシン向けの軽量（約 1 MiB）無人設定 ISO（CIDATA / OEMDRV）を生成します。未改変の公式 Linux ISO と並べて第2光学ドライブとして接続してください。",
    armingSafeBadge: "安全保護モード",
    armingSafeSummary:
      "安全な事前設定インストール：アカウント、Wi-Fi、ミラー、ドライバ、アプリを自動設定し、ディスク選択画面でのみ停止して Windows 環境を保護します。",
    armingUnlockBtn: "全自動ディスク消去を解除…",
    armingArmedBadge: "全消去モード有効",
    armingArmedSummary:
      "ERASES ENTIRE DISK 起動メニューを追加します（内蔵ディスク1台のPCを無人初期化。複数ディスク搭載PCは安全のため手動選択に戻ります）。自動ログインは無効化されます。",
    armingDisarmBtn: "安全モードに戻す",
    startFlashArmed: "全自動消去メディアを作成 (ERASES DISK)",
    topologyTitle: "アダプティブ UEFI パーティション構成図",
    topologyEsp: "ESP · FAT32 (署名済み Secure Boot + gfl/)",
    topologyIso: "ISO9660 OSペイロード",
    topologySingle: "単一 FAT32 (署名済み Secure Boot + ISO + gfl/)",
    topologyCache: "GFLCACHE · FAT32 (オフライン Flatpak & パッケージ)",
    topologyFree: "空き領域（ワンクリックで exFAT 全容量復元可能）",
    bundleOfflineTitle:
      "選択アプリ＆FlatpakをUSBへ事前同梱（GFLCACHE 待ち時間ゼロ導入）",
    bundleOfflineDesc:
      "任意（32 GB 以上の USB 推奨）：選択した Flatpak および公式 DEB/RPM パッケージを事前同梱し、オフライン導入します。16 GB USB ではオフのままを推奨します（初回起動時に自動オンライン導入）。",
    bundleOfflineBadge: "任意 · 32 GB+ USB 推奨",
    stages: {
      payload: "設定生成",
      download: "ISOとオフライン包",
      verify: "SHA-256検証",
      partition: "GPT構成",
      write: "書き込み・同期",
    },
    eventLogToggle: "詳細ログ",
    nvidiaAffinity:
      "Secure Boot 有効のまま署名済み NVIDIA ドライバが動作します",
    bazziteNvidiaAffinity:
      "NVIDIA Open RTXドライバとSteamが事前統合済み（初回起動の待ち時間ゼロ）",
    wireframeBottomDock: "下部タスクバー",
    wireframeSideDock: "サイドドック",
    fedoraNvidiaTitle:
      "Fedora KDE + NVIDIA を Secure Boot 環境で使うには MOK キー登録が必要です",
    fedoraNvidiaDetail:
      "Fedora は NVIDIA カーネルモジュールをローカルビルド (akmod-nvidia) するため、Secure Boot 有効時は初回起動後に MOK キーの登録が必要です（KDEデスクトップに案内を配置します）。設定不要で最初から NVIDIA ドライバを使いたい場合は Ubuntu 26.04 LTS または Bazzite NVIDIA RTX への切り替えを推奨します。",
    enterpriseWifiPrefix: "802.1X エンタープライズ / 学内 Wi-Fi を検出",
    enterpriseWifiDetail:
      "eduroam / PEAP などの学内・企業Wi-Fiは個別ID認証を使用するため、ルーター共通パスワードとして出力できません。インストール時はスマホのUSBテザリングや有線LANを使用し、デスクトップ起動後にWi-Fiへログインしてください。",
    isoCacheHit: "公式 ISO キャッシュ済み — 再ダウンロード不要",
    isoCachePartial: "中断されたダウンロードを検出 — 自動レジュームします",
    isoCacheClear: "キャッシュ削除",
    ventoyDetectedTitle: "検出された Ventoy ドライブ",
    ventoyRescanBtn: "Ventoy を再スキャン",
    ventoyMatchedIso: "Ventoy 上の一致 ISO:",
    ventoyNoIsoFound: "この Ventoy ドライブにはまだ公式 ISO がありません。",
    ventoyCopyIsoLabel:
      "検証済みの公式 ISO をこの Ventoy ドライブへ自動ダウンロード／コピーする",
    usbEraseModalTitle: "選択した USB メモリを消去して書き込みますか？",
    usbEraseModalBody:
      "選択した USB ドライブ内の既存データとパーティションはすべて消去され、事前設定済みの UEFI インストーラが書き込まれます。必要なデータは事前にバックアップしてください。",
    usbEraseConfirmBtn: "消去を確認して書き込み開始",
    cancelBuildBtn: "キャンセル",
    cancellingBuildBtn: "キャンセル中…",
    rawWriteLockHint: "USBセクタへ直接書き込み中 — 抜かないでください",
    openDiskMgmtBtn: "Windows ディスクの管理を開く (diskmgmt.msc)",
    openPowerCfgBtn: "電源オプションを開く (powercfg.cpl)",
    antiFormatTitle:
      "重要：Windowsで「ディスクをフォーマットする必要があります」と表示されたら必ず【キャンセル】を押してください！",
    antiFormatBody:
      "Windows エクスプローラーは Linux の ISO 9660 / Btrfs パーティションを読めないためフォーマットを促すことがあります。フォーマットすると作成した起動ドライブが消去されてしまいます。",
    shiftRestartTip:
      "Windows 11 の裏技：Shift キーを押しながら「再起動」→「デバイスの使用」→「EFI USB Device」で直接USB起動できます。",
    cheatSheetTitle:
      "再起動＆BIOS操作オフラインメモ（スマホで撮影またはQR読取）",
    cheatSheetSubtitle:
      "再起動前にスマホのカメラで読み取るか撮影しておくと、BIOS操作やディスク選択時に手元で確認できます。",
    cheatSheetAccountLabel: "管理者アカウント",
    cheatSheetBootKeyLabel: "UEFI 起動メニューキー",
    cheatSheetEntryLabel: "GRUB メニュー項目",
    cheatSheetDiskTipLabel: "デュアルブート選択手順",
    webHandoffTitle: "セットアップレシピが完成しました — PCでUSBを作成",
    webHandoffBody:
      "以下のいずれかの方法で、作成したレシピをデスクトップアプリまたはCLIへ引き継いで起動メディアを作成できます：",
    webCopiedAndDownloading: "コピー完了！ダウンロードを開始しています…",
    webMobileCopyLinkBtn: "レシピのリンクをコピー（PCへ送る）",
    webMobileCopiedLink: "リンクをコピーしました！PCのブラウザで開いてください",
    ventoyCoexistHint:
      "複数レシピ共存：プロファイル別のテンプレート (gfl/ventoy/<distro>--<user>.yaml/.ks) を出力し、1つの公式ISOで複数の自動設定メニューを使い分けられます。",
    ventoyExistingCountPrefix: "このISOに登録済みの自動インストールレシピ数:",
    ventoyReplaceLabel:
      "既存のレシピに追記せず、このISOの自動インストール設定を置き換える",
    ventoyArchiveIsoTip:
      "コピーされた公式ISOは Ventoy ドライブ内の /ISO/ フォルダに整理されます。",
    nativeSteamRecommendedBadge: "NTFS共有＆Proton推奨",
    webDownloadGuideNote:
      "GoForLinux デスクトップアプリを起動後、ようこそ画面または上部バーの「レシピをインポート」（または上の「アプリ導入済み？直接開く」）をクリックすると設定が即座に読み込まれます。",
    linuxToGo: {
      panelTitle: "Linux To Go ポータブルSSDワークステーション",
      panelSubtitle:
        "高速 USB 3.2 SSD や NVMe ポータブルSSDにフル機能の永続 Linux デスクトップを直接構築します。どの x86_64 PCでも UEFI ブートメニューから起動して自分の環境とファイルをそのまま持ち歩けます。",
      ironLaw1Title: "1. 高速SSD基準チェック＆フラッシュ寿命最適化",
      ironLaw1Desc:
        "快適な動作のため容量 32 GB 以上・4Kランダム書込 5.0 MB/s 以上を確認。Btrfs zstd:1 圧縮と zram スワップでフラッシュ書き込み量を抑えます。",
      ironLaw2Title: "2. 構築済み .raw.zst ダイレクト書込＆独立UEFI起動",
      ironLaw2Desc:
        "事前構築済みイメージをストリーム書込してGPTを自動調整し、リムーバブル標準パス /EFI/BOOT/BOOTX64.EFI で独立起動します。",
      ironLaw3Title: "3. 初回起動時の全容量拡張＆アプリ一括適用",
      ironLaw3Desc:
        "初回起動時にルート領域をSSD全容量へ自動拡張し、アカウント・Wi-Fi・SSH鍵・GFLCACHEオフラインアプリを適用した後、一時シード領域を整理します。",
      ironLaw4Title: "4. 複数PC間のGPU自動対応＆ディスク分離",
      ironLaw4Desc:
        "AMD/Intel/NVIDIA 汎用 Wayland KMS ドライバにより異なるPC間でもそのまま起動。内蔵ドライブの自動マウントとハイバネートは標準でオフになります。",
      safetyBypassBadge: "ポータブル完成OS · 直接デスクトップ起動",
      safetyBypassTitle:
        "Linux To Go モードでは内蔵ディスクのインストール設定は不要です",
      safetyBypassDesc:
        "「安全なディスク確認 vs 全自動消去」は内蔵ドライブ用インストーラUSBの設定です。Linux To Go は外付けSSD上の完成済みシステムとしてそのままデスクトップへ起動します。",
      imageSourceTitle: "Linux To Go システムイメージ (.raw.zst)",
      imageDownload:
        "公式 .raw.zst システムイメージを自動取得して直接ストリーム書込",
      imageLocal:
        "ローカルの .raw.zst / .raw.zst.part00 分割ファイル / .img.zst / .raw イメージを使用（手動結合不要で直接書込）",
      browseImage: "イメージを選択...",
      inspectImage: "イメージ検証",
      inspectingImage: "検証中...",
      multipartBadge: "分割パート・結合不要",
      layoutValid: "GPT + UEFI ESP + Rootfs 正常",
      githubMirrorLabel: "GitHub ダウンロード経路:",
      githubMirrorDirect: "GitHub 直結",
      configureGithubMirrorBtn: "ミラー設定",
      compressedBadge: "ダウンロード容量",
      expandedBadge: "初回起動時にSSD全容量へ自動拡張",
      capacityBlockedBadge: "< 32 GB 容量不足",
      capacityBlockedDesc:
        "Linux To Go には 32 GB 以上が必要です（128 GB〜1 TB の USB 3.2 SSD / NVMe ポータブルSSDを推奨）。",
      benchBtn: "1秒 4Kランダム書込 SSD 速度チェック",
      benchRetestBtn: "4K速度を再測定",
      benchRunning: "4K 書込速度を計測中…",
      benchPassBadge: "SSD 合格 (>= 5.0 MB/s)",
      benchFailBadge: "基準速度未満 (< 5.0 MB/s)",
      benchFailExplain:
        "一般的なUSBメモリは 4Kランダム書込が 0.05〜0.5 MB/s 程度のため、フルOSを直接動かすと画面フリーズやフラッシュ劣化を招きます。USB 3.2 SSD または NVMe ポータブルSSD (>= 5.0 MB/s) を使用するか、「起動可能な UEFI USB メモリ」モードをご利用ください。",
      switchToInstallerBtn: "通常の UEFI インストーラUSBに切り替える",
      topologyTitle: "Linux To Go ポータブルSSD パーティション構成",
      topologyEfi: "ESP · BOOTX64.EFI",
      topologyRoot: "Btrfs zstd:1 Rootfs (全容量へ自動拡張)",
      topologySeed: "GFLSEED (初回設定シード)",
      startToGoBtn: "Linux To Go ポータブルSSDを作成",
      eraseModalTitle: "外付けUSB SSDを消去して Linux To Go を作成しますか？",
      eraseModalBody:
        "選択した外付け USB SSD 内の既存パーティションとデータはすべて消去され、Linux To Go システムが書き込まれます。必要なデータは事前にバックアップしてください。",
    },
    webOsDownload: {
      targetOsLabel: "ご利用中のOS:",
      primaryBtn: {
        windows: "レシピをコピー＆Windows版をダウンロード (.exe)",
        macos: "レシピをコピー＆macOS版をダウンロード (.dmg)",
        linux: "レシピをコピー＆Linux版をダウンロード (.deb)",
      },
      topBarBtn: {
        windows: "コピー＆Windows版入手",
        macos: "コピー＆macOS .dmg入手",
        linux: "コピー＆Linux .deb入手",
      },
      altFormatsLabel: "その他の形式:",
      cliBinaryLabel: "CLIバイナリ:",
      trustTipTitle: {
        windows: "Windows SmartScreen 初回起動ヒント",
        macos: "macOS Gatekeeper 初回起動ヒント (Apple Silicon)",
        linux: "Linux パッケージ導入コマンド (.deb / .rpm)",
      },
      trustTipBody: {
        windows:
          "Windows Defender SmartScreen で「Windows によって PC が保護されました」と表示された場合は、「詳細情報」→「実行」をクリックしてください。管理者権限はUSB物理書き込み時のみ要求されます。",
        macos:
          "GoForLinux-macos-arm64.dmg を開いて Applications へドラッグしてください。未公証ビルドがブロックされた場合はターミナルで次を実行: xattr -cr /Applications/GoForLinux.app",
        linux:
          "Ubuntu/Debian では sudo apt install ./GoForLinux-linux-amd64.deb、Fedora では sudo dnf install ./GoForLinux-linux-x86_64.rpm で導入できます。",
      },
    },
    oemQr: {
      brandPickerLabel: "ターゲットPCメーカー（起動キー・VMD対策・QRを即時更新）:",
      biosSetupKeyLabel: "BIOS設定キー",
      vmdTipLabel: "NVMe / Intel VMD ＆ Secure Boot 対策メモ",
    },
    ventoyManager: {
      title: "Ventoy ドライブ上の登録済みレシピを管理",
      refreshBtn: "更新",
      empty:
        "このドライブの ventoy/ventoy.json には GoForLinux 自動インストールレシピがまだ登録されていません。",
      isoPresentBadge: "ISO 確認済",
      isoMissingBadge: "ISO 未配置",
      removeBtn: "削除",
    },
    cacheDrawer: {
      title: "ローカルキャッシュ管理 (ISO / To-Go イメージ ＆ GFLCACHE)",
      isoSection: "キャッシュ済みシステムイメージ",
      isoEmpty: "ローカルにキャッシュされた ISO / To-Go イメージはありません。",
      offlineSection: "GFLCACHE オフラインパッケージ ＆ Flatpak OSTree",
      offlineDirectUnit: "個の直装パッケージ",
      offlineOstreeUnit: "個の Flatpak OSTree オブジェクト",
      offlineEmpty: "キャッシュ済みのオフラインパッケージはありません。",
      clearOfflineBtn: "GFLCACHE を削除",
      clearingBtn: "削除中…",
    },
  },
  previewExtras: {
    unsetPasswordBanner:
      "管理者パスワードが未入力のため、プレビューでは <PASSWORD_NOT_SET_YET> プレースホルダを表示しています。メディア作成前に「アカウントとネットワーク」で設定してください。",
  },
  recipes: {
    button: "レシピ共有",
    galleryTitle: "ワンクリック定番レシピ（後から自由に調整可能）",
    gallerySubtitle:
      "開発、高リフレッシュレートSteamゲーム、普段使いノートPC、研究室向けの最適構成をワンクリックで読み込めます。",
    bannerAppsSuffix: "アプリ",
    bannerDismiss: "閉じる",
    modalTitle: "セットアップレシピ — 事前設定構成の共有・インポート",
    modalSubtitle:
      "レシピには選択したOS、地域、デスクトップ設定、アプリ一覧が含まれます（個人のアカウント名、パスワード、ネットワーク認証情報は含まれません）。",
    zeroSecretsBadge: "OS・アプリ構成レシピ",
    tabExport: "現在の構成を共有",
    tabImport: "レシピを読み込む",
    nameLabel: "レシピ名（任意）",
    namePlaceholder: "例: 開発＆Steamゲーミング構成",
    descLabel: "メモ（任意）",
    descPlaceholder: "例: Ubuntu 26.04 LTS + NVIDIA + Mozc日本語入力 + 定番アプリ",
    shareCodeLabel: "コンパクト共有リンク / コード (#r=)",
    copyShareLink: "#r= 共有リンクをコピー",
    copiedShareLink: "コピーしました！",
    downloadJson: ".gfl.json を保存",
    copyJson: "JSONをコピー",
    copiedJson: "JSONをコピーしました！",
    uploadFileBtn: ".gfl.json ファイルを開く...",
    pasteClipboardBtn: "クリップボードから貼り付け",
    clipboardEmptyError:
      "クリップボードに有効な #r= リンクまたは .gfl.json レシピが見つかりません。",
    importInputLabel:
      "または #r=... 共有リンク、URL、.gfl.json の内容を貼り付け",
    importPlaceholder:
      '#r=eyJzY2hlbWFfdmVyc2lvbiI6MS... または { "schema_version": 1, ... } を貼り付け',
    applyBtn: "検証してレシピを適用",
    applying: "検証中...",
    importSuccess:
      "レシピを適用しました！安全モードが自動的に有効化されています。",
    jumpToPasswordBtn: "管理者パスワードを設定する →",
    copyRawCode: "#r= トークンのみコピー",
    copiedRawCode: "トークンをコピーしました！",
    copyDeepLink: "アプリ起動リンクをコピー (goforlinux://)",
    copiedDeepLink: "起動リンクをコピーしました！",
    copyCliCmd: "CLI コマンドをコピー",
    copiedCliCmd: "CLI コマンドをコピーしました！",
    webHubBadge: "オンラインレシピ工房",
    webHubSubtitle:
      "ブラウザ上でOS、デスクトップ設定、定番アプリを選択し、デスクトップアプリへそのまま引き継げます。",
    openInDesktopBtn: "アプリ導入済み？直接開く",
    close: "閉じる",
  },
  preflight: {
    firmwareUefi: "UEFI ファームウェア",
    firmwareLegacy: "レガシー BIOS",
    firmwareUnknown: "ファームウェア不明",
    secureBootOn: "Secure Boot: 有効",
    secureBootOff: "Secure Boot: 無効",
    allClear:
      "このPCではデュアルブートやファームウェアの阻害要因は検出されませんでした。",
    severity: {
      info: "ヒント",
      warning: "確認推奨",
      blocker: "要対処",
    },
    switchToPrefix: "切り替え:",
    advisoryCopy: {
      legacy_bios_detected: {
        title: "レガシー BIOS モード（非 UEFI）を検出",
        detail:
          "UEFI 起動USBにはマザーボードの UEFI モードが必要です。BIOS設定で UEFI に切り替えるか、レガシー BIOS 対応の Ventoy バンドル出力を選択してください。",
      },
      intel_rst_vmd_active: {
        title: "Intel RST / VMD ストレージコントローラが有効です",
        detail:
          "Intel RST/VMD モードでは Linux インストーラから内蔵 NVMe SSD が見えません。Windows のセーフブート設定後に BIOS で AHCI モードへ変更（または VMD を無効化）してください。",
      },
      nvidia_secure_boot: {
        title: "NVIDIA GPU + UEFI Secure Boot 有効",
        detail:
          "Ubuntu 26.04 LTS は署名済み NVIDIA モジュールを同梱しており Secure Boot 下でそのまま動作します。Bazzite NVIDIA RTX も NVIDIA Open ドライバを事前統合済みです。Fedora KDE は初回起動後に MOK キー登録が必要です。",
      },
      fast_startup_enabled: {
        title: "Windows「高速スタートアップ」が有効です",
        detail:
          "デュアルブート前に「電源オプション -> 電源ボタンの動作を選択する」から高速スタートアップを無効化（または Shift を押しながらシャットダウン）し、NTFS領域やWi-Fi/Bluetoothのロックを解除してください。",
      },
      bit_locker_enabled: {
        title: "C: ドライブで BitLocker 暗号化が有効です",
        detail:
          "パーティション縮小や起動順序の変更を行う前に、48桁の BitLocker 回復キーを Microsoft アカウントまたはメモに必ず控えてください。",
      },
      unsupported_wifi_chipset: {
        title: "セットアップ中に USB テザリングまたは有線 LAN が必要な可能性",
        detail:
          "一部の無線LANチップは標準カーネル外ドライバが必要です。初回起動時にスマホのUSBテザリングまたはLANケーブルをご用意ください。",
      },
      low_unallocated_disk_space: {
        title: "内蔵ディスクの未割り当て空き領域が 25 GiB 未満です",
        detail:
          "このPCでデュアルブートする場合は「ディスクの管理 (diskmgmt.msc)」で C: または D: を右クリックし「ボリュームの縮小」で 50〜80 GiB 空けてください。重要：黒い「未割り当て」のまま残し、新しいシンプルボリュームの作成やフォーマットは行わないでください！",
      },
      low_system_ram: {
        title: "ホストPCのシステムメモリが 4 GiB 未満です",
        detail:
          "最新の GNOME/KDE デスクトップおよびインストーラは 4〜8 GiB 以上の RAM を推奨します。Linux To Go では zram 圧縮スワップが自動有効化されます。",
      },
      apple_silicon_target_pc_note: {
        title: "Apple Silicon Mac ホスト — x86_64 ターゲットPC向けメディア作成",
        detail:
          "Apple Silicon (ARM64) Mac 上で動作しています。作成される UEFI USB および Linux To Go ポータブルSSDは一般的な x86_64 PC や Intel Mac 起動用です（MシリーズMac本体では x86_64 UEFI メディアをネイティブ起動できません）。",
      },
    },
  },
  usbRestore: {
    button: "フル容量に復元",
    restoring: "USBを復元中...",
    modalTitle: "USBメモリを通常のフル容量ドライブに復元しますか？",
    labelInput: "ボリュームラベル (半角英数字, _, - · 最大11文字)",
    confirmBtn: "消去してフル容量に復元",
    cancelBtn: "キャンセル",
    successTitle: "USBメモリをフル容量に復元しました",
  },
  step1: {
    title: "Linux システムとデスクトップ体験を選択",
    subtitle:
      "Microsoft 署名済みの公式 UEFI Secure Boot ローダーをそのまま保持し、選択した最適化やドライバをすべて自動構成します。",
    isoSize: "公式 ISO",
    arch: "アーキテクチャ",
    experienceTitle: "最初から快適なデスクトップ最適化",
    windowsLike: "馴染みのある下部タスクバー＆クリック最小化",
    windowsLikeDesc:
      "Ubuntu Dock を Windows 11 風の下部配置に設定します（Fedora KDE と Bazzite KDE は標準でこのレイアウトです）。",
    autoGpu: "NVIDIA / AMD グラフィックドライバを自動検出・導入",
    autoGpuDesc:
      "lspci でGPUを判別し、Secure Boot が未署名ドライバをブロックする場合は安全にスキップします。",
    codecs: "MP4 / H.264 / HEVC 動画・音楽コーデックを標準導入",
    codecsDesc:
      "対話式EULA確認で止まることなくマルチメディア再生環境を整えます。",
    gamingReady: "PCゲーミング最適化 (32-bit Vulkan, GameMode, MangoHud)",
    gamingReadyDesc:
      "Steam Proton で Windows ゲームを快適に動かすためのランタイムを一括準備します。",
    cjkFonts: "美しい日本語・中国語・韓国語フォント (Noto Sans / Serif CJK)",
    cjkFontsDesc: "文字化け（豆腐）や滲みを防ぎ、鮮明な東アジア文字表示を実現します。",
    atomicPrebakedBadge: "Bazzite に標準内蔵",
    devToolchain:
      "開発ツールチェーン＆CLI (Git, C/C++, CMake, Python, ripgrep, JetBrains Mono)",
    devToolchainDesc:
      "必須コンパイラ、ターミナルツール、コーディング用等幅フォントを一括導入します。",
    atomicDevToolchainDesc:
      "Bazzite はイミュータブルOSのためコンパイラは Homebrew / Distrobox / ujust で導入します（中国地域・ミラー有効時の PyPI/Cargo/Go ミラー設定には引き続き反映されます）。",
    containerRuntimeLabel: "コンテナ実行環境（開発・演習向け）",
    containerRuntimes: {
      none: "なし — コンテナデーモンを導入しない",
      podman_rootless:
        "Rootless Podman（推奨・デーモン不要、Docker CLI 互換）",
      docker: "Docker Engine + Compose（ユーザーを docker グループへ追加）",
    },
    imeLabel: "日本語・中国語・韓国語 入力メソッド (Waylandネイティブ)",
    imes: {
      none: "なし（英語・欧文キーボードのみ）",
      pinyin: "簡体字中国語 — Pinyin (IBus / Fcitx 5)",
      mozc: "日本語 — Mozc かな漢字変換 (IBus / Fcitx 5)",
      hangul: "韓国語 — Hangul (IBus / Fcitx 5)",
    },
    dotfilesLabel: "読み取り専用 ~/dotfiles Git クローン（任意・公開 HTTPS のみ）",
    dotfilesPlaceholder: "https://github.com/username/dotfiles",
    dotfilesHint:
      "初回起動時に一般ユーザー権限で ~/dotfiles にクローンします（リポジトリ内スクリプトの自動実行は行いません）。",
    dotfilesInvalid:
      "認証情報やクエリ文字列を含まない公開 HTTPS Git リポジトリURLを入力してください（例: https://github.com/user/dotfiles）",
    pendingDotfilesTitle:
      "インポートしたレシピに公開 ~/dotfiles リポジトリが含まれています",
    pendingDotfilesDetail:
      "安全のため、外部レシピの dotfiles リポジトリはデフォルトでオフになっています。信頼できるリポジトリの場合のみチェックを入れてください（Hook無効・読み取り専用でクローンされます）：",
    pendingDotfilesAllow: "このリポジトリを ~/dotfiles にクローンする",
  },
  step2: {
    title: "Linux アカウント、言語、ネットワーク設定",
    subtitle:
      "管理者アカウント、システム言語、ネットワーク接続を設定します（パスワードはローカルで SHA-512 ハッシュ形式に変換されます）。",
    accountCard: "メイン管理者アカウント",
    displayName: "表示名（フルネーム）",
    username: "Linux ユーザー名（半角小文字）",
    password: "ログインパスワード（4文字以上）",
    passwordConfirm: "パスワードの確認",
    hostname: "コンピュータ名（ホスト名）",
    autoLogin: "起動時に自動ログインする（全消去モード時は安全のため無効）",
    locale: "システム表示言語",
    timezone: "タイムゾーン (IANA)",
    keyboard: "キーボード配列 (XKB)",
    keyboardVariant: "バリアント（任意、例: nodeadkeys, intl）",
    wifiCard: "Wi-Fi 自動接続の事前登録（任意）",
    wifiDesc:
      "インストール中および初回起動時にWi-Fiへ自動接続し、ログイン前にドライバとアプリを整えます。",
    importWifi: "現在の Wi-Fi を読み込む",
    importingWifi: "WLAN 読取中...",
    noActiveWifi: "現在接続中の Wi-Fi ネットワークが見つかりませんでした。",
    wifiLocationPermissionRequired:
      "Windows 11 の位置情報サービスがオフのため Wi-Fi 情報の読み取りが拒否されました。「設定 -> プライバシーとセキュリティ -> 位置情報 -> デスクトップアプリに位置情報へのアクセスを許可する」を有効にするか、手動で入力してください。",
    clearWifi: "Wi-Fi をクリア",
    ssid: "Wi-Fi ネットワーク名 (SSID)",
    wifiSecurity: "セキュリティ方式",
    wifiSecOptions: {
      wpa_psk: "WPA2 / WPA3 互換",
      wpa3_sae: "WPA3-Personal (SAE / 6 GHz)",
      open: "オープン（パスワードなし）",
    },
    wifiPsk: "Wi-Fi パスワード",
    wifiHidden: "ステルスネットワーク（非公開SSID）",
    wifiUsbNote:
      "セキュリティ通知：Wi-Fiを事前登録するとパスフレーズがUSB内の設定ファイル（Linux上では0600権限）に保存されます。他人に貸す際はUSBを復元フォーマットしてください。",
    mirrorDesc:
      "ISO、システムパッケージ、RPM Fusion、Flathub ミラーを同時計測し、公式フォールバック付きで最適化します。",
    runSpeedtest: "最速ミラーを計測",
    testingMirrors: "計測中...",
    fastestMirror: "最速",
    officialFallback: "公式フォールバック",
    poolIso: "ISO イメージ",
    poolPkg: "システムパッケージ",
    poolFlathub: "Flathub",
    poolRpmfusion: "RPM Fusion",
    proxyToggle: "手動 HTTP / SOCKS5 プロキシを使用する",
    proxyHttp: "HTTP プロキシ URL (例: http://127.0.0.1:7890)",
    proxyHttps: "HTTPS プロキシ URL（空欄時は HTTP プロキシを流用）",
    proxyApplyToTargetToggle: "このプロキシをターゲット Linux OS にも書き込む",
    proxyHostOnlyNotice:
      "ローカルループバックアドレスは、この PC でのイメージ・オフラインパッケージ取得のみに使用され、ターゲット Linux OS には書き込まれません。",
    proxyLanScopeNotice:
      "既定ではこの PC のダウンロードのみに使用されます。上をオンにするとターゲット Linux OS にも反映されます（ローミング等で到達不可時は自動で直接接続にフォールバック）。",
    proxyDefaultScopeHint:
      "既定ではこの PC でのダウンロードのみに適用され、ターゲット Linux OS には書き込まれません。",
    proxyScopeHostOnlyShort: "この PC のみ",
    proxyScopeBothShort: "この PC + Linux",
    proxySummaryPrefix: "プロキシ: ",
    noProxy: "プロキシ除外ホスト（カンマ区切り）",
    noProxyHintHostOnly: "この PC のダウンロードのみに適用されます。",
    noProxyHintBoth: "この PC のダウンロードとターゲット Linux OS の両方に適用されます。",
    validation: {
      displayName:
        ":、\"、\\、$、` を含まない 1〜64 文字で入力してください",
      usernameFormat:
        "半角英小文字、数字、`_`、`-` のみ（先頭は a-z または `_`、最大32文字）",
      usernameReserved: "システム予約済みアカウント名のため使用できません: ",
      passwordShort: "パスワードは4文字以上で入力してください",
      passwordMismatch: "パスワードが一致しません",
      hostname:
        "RFC 1123 ホスト名形式で入力してください（英数字と `-`、先頭・末尾の `-` 不可）",
      timezone:
        "有効な IANA タイムゾーンを入力してください（例: Asia/Tokyo, UTC）",
      keyboardVariant: "半角英小文字、数字、`_`、`-` のみ（最大32文字）",
      wifiSsid: "SSID は制御文字を含まない 1〜32 UTF-8 バイトで入力してください",
      wifiPsk:
        "WPA/WPA3 パスフレーズは 8〜63 UTF-8 バイトまたは64桁の16進数が必要です",
      proxyEmpty:
        "手動プロキシ有効時は HTTP または HTTPS/SOCKS5 URL を入力してください",
      proxyInvalidUrl:
        "無効なプロキシ URL です (http/https/socks5://host:port): ",
      proxyApplyTargetHostOnly:
        "ループバックまたはリンクローカルのプロキシはターゲット Linux OS に適用できません。",
      noProxyInvalid:
        "カンマ区切りのホスト名のみ入力可能です（空白や引用符は不可）",
    },
  },
  step3: {
    title: "アプリ＆シナリオパック — 初回ログイン前に準備完了",
    subtitle:
      "パックをクリックして一括選択したり、パック内の個別アプリだけをオフにできます。GFLCACHE オフライン同梱を有効にすると、OSインストール中にネット不要で一括導入されます。",
    presetsTitle: "ワンクリック・シナリオパック（個別調整可）",
    searchPlaceholder:
      "アプリを検索 (例: Firefox, Telegram, Krita, Spotify, OBS)...",
    searching: "検索中...",
    selectedTitle: "導入予定アプリ一覧",
    noAppsSelected: "クリーンな標準デスクトップ — 追加アプリ未選択",
    verified: "公式認証",
  },
  step4: {
    title: "ディスク安全ポリシーと起動メディア作成",
    subtitle:
      "標準の安全モードでWindowsドライブを保護するか、「Linux To Go ポータブルSSD」を選んで内蔵ドライブに一切触れず外付けSSDから完成デスクトップを直接起動できます。",
    safeModeTitle: "安全な事前設定インストール（推奨）",
    wipeModeTitle:
      "完全無人ディスク全消去インストール（上級者向け・ディスク全体を消去）",
    includeLive:
      "「Live デスクトップを試す（PCに変更を加えない）」起動メニューを残す",
    modes: {
      usb_uefi: "起動可能な UEFI USB メモリ (自動 FAT32 / デュアル ESP + ISO 9660)",
      linux_to_go: "Linux To Go (ポータブルSSDワークステーション)",
      virtual_usb_image: "仮想 UEFI ディスクイメージ (QEMU / dd 用 .img)",
      vm_seed: "軽量 VM シード ISO (CIDATA / OEMDRV, 約 1 MiB)",
      ventoy_bundle: "Ventoy 自動インストールバンドル (レガシー BIOS 対応)",
    },
    isoSourceTitle: "公式 Linux ISO ソース",
    isoDownload: "最速ミラーから自動ダウンロードして公式 SHA-256 を検証",
    isoLocal: "ダウンロード済みの公式 ISO ファイルを使用する",
    browseIso: "ISOを選択...",
    inspectIso: "SHA-256 検証",
    inspectingIso: "検証中...",
    layoutSingleFat32: "単一パーティション UEFI FAT32 (< 4 GiB)",
    layoutDualEsp:
      "アダプティブ 2 パーティション (FAT32 ESP + ISO 9660 >= 4 GiB)",
    shaVerified: "公式 SHA-256 チェックサム一致",
    shaMismatch: "SHA-256 が公式リリースと一致しません！",
    skipChecksumLabel: "カスタム／改変済み ISO を許可（公式 SHA-256 検証を省略）",
    usbPickerTitle: "書き込み先 USB メモリ／ポータブル SSD（内蔵ドライブ除外）",
    refreshUsb: "更新",
    fixedUsbBadge: "外付け USB SSD/HDD",
    includeFixedUsb: "外付け USB SSD / HDD も表示する（ポータブルSSD利用時はチェック！）",
    noUsbFound:
      "リムーバブル USB ドライブが見つかりません。USB を挿入してください（外付け NVMe SSD の場合は下の「外付け USB SSD も表示する」を有効にしてください）。",
    outputPathLabel: "出力先ファイル／フォルダパス",
    browseOutput: "参照...",
    idleHint:
      "ボリューム: GOFORLINUX · Microsoft 署名済み Secure Boot shim/GRUB 保持",
    startFlash: "事前設定済み起動メディアを作成",
    building: "起動メディアを作成中...",
    wipeModalTitle: "完全無人ディスク消去メニューを有効化しますか？",
    wipeModalBody:
      "内蔵ディスクが1台のPCでこのUSBから『ERASES ENTIRE DISK』を選択すると、確認なしで内蔵ドライブ全体が消去されます（複数ディスク搭載PCでは副ドライブ保護のため自動的に手動選択画面で停止します）。確認のため下に大文字で WIPE と入力してください。",
    wipeConfirmPlaceholder: "確認のため WIPE と入力",
    cancel: "キャンセル",
    confirmWipe: "全消去モードを有効化",
    doneTitle: "GoForLinux 起動メディアの作成が完了しました！",
    nextBootGuide:
      "対象PCにUSBメモリを挿し、電源投入時に UEFI ブートメニューキー（Dell/Lenovo は F12、MSI/ASRock は F11、ASUS は F8/Esc、HP は F9）を連打して『GoForLinux: Safe Preconfigured Install』を選択してください。",
    nextToGoGuide:
      "Linux To Go ポータブルSSDを USB 3.2 (10Gbps/20Gbps) または Thunderbolt ポートへ接続し、電源投入時に UEFI ブートメニューから外付けSSDを選択してください。初回起動時にシステム領域がSSD全容量へ自動拡張され、アカウント・Wi-Fi・SSH・同梱アプリが適用されます。",
    nextFileGuide: {
      virtual_usb_image:
        "この UEFI GPT ディスクイメージ (.img) を QEMU/KVM (OVMF) 仮想マシンに接続するか、dd コマンドで物理USBへ書き込んでください。",
      vm_seed:
        "VMware、VirtualBox、Proxmox、QEMU/KVM で公式インストーラ ISO と一緒にこのシード ISO (CIDATA / OEMDRV) を第2光学ドライブとしてマウントしてください。",
      ventoy_bundle:
        "生成されたフォルダ内容（ventoy/ventoy.json と gfl/）を公式 Linux ISO とともに Ventoy USB ドライブのデータ領域ルートへコピーしてください。",
    },
    phases: {
      generatingPayload: "無人設定ペイロードを生成中",
      resolvingChecksum: "公式 SHA-256 チェックサムを取得中",
      downloadingIso: "ミラーから公式イメージをダウンロード中:",
      downloadingOfflinePackages:
        "オフラインアプリ＆Flatpakパッケージを事前取得中",
      mirrorSwitched: "ミラーを自動切替",
      verifyingChecksum: "イメージの SHA-256 整合性を検証中",
      checksumVerified: "公式 SHA-256 検証完了",
      formattingUsb: "UEFI GPT パーティションを構成中:",
      writingFiles: "書き込み中:",
    },
  },
  preview: {
    title: "生成された無人インストール定義＆UEFI GRUB メニュープレビュー",
    subtitle:
      "パスワードはソルト付きハッシュ化 ($6$) され、すべてのシェル変数は安全にエスケープ済みです。公式 Secure Boot バイナリは一切改変されません。",
    tabManifest: "無人インストール定義",
    tabGrub: "UEFI GRUB メニュー (grub.cfg)",
    tabFiles: "追加ファイルツリー",
    rendering: "プレビューを生成中...",
    close: "プレビューを閉じる",
  },
  studio: {
    webSteps: {
      system: "OS・地域",
      apps: "ソフトウェア",
      flash: "共有・引き継ぎ",
    },
    webRegionLabel: "地域とミラー優先設定",
    webRecipeQrTitle: "レシピ QR コードをスキャン",
    webRecipeQrSubtitle:
      "機密情報は一切含まれません — 別端末へ送信するか、GoForLinux デスクトップアプリで直接開けます。",
    webRecipeQrTooLarge:
      "選択アプリが多いため単一の QR コード容量を超えています。「レシピリンクをコピー」または .gfl.json ダウンロードをご利用ください。",
    modeCards: {
      usb_uefi: {
        title: "UEFI USB インストーラ",
        desc: "Secure Boot 署名を維持した USB 起動ディスク。Windows 共存またはクリーン導入に対応。",
      },
      linux_to_go: {
        title: "Linux To Go SSD",
        desc: "USB 3.2 / NVMe 外付け SSD に完結型 Linux を構築。PC 内蔵ドライブには一切触れません。",
      },
      ventoy_bundle: {
        title: "Ventoy マルチ ISO",
        desc: "既存の Ventoy USB に自動設定レシピを追加し、他 ISO と共存させます。",
      },
      vm_seed: {
        title: "VM シード ISO",
        desc: "QEMU・VMware・VirtualBox・Proxmox 向けの CIDATA / OEMDRV 自動設定 ISO。",
      },
    },
    devDrawerTitle: "開発者＆高度な設定",
    devDrawerSubtitle:
      "開発ツールチェーン、Podman / Docker コンテナ実行環境、サンドボックス HTTPS Dotfiles。",
    emptySearchTitle: "条件に一致するアプリが見つかりませんでした。",
    emptySearchReset: "検索とフィルタをクリア",
    badges: {
      deb: "DEB",
      rpm: "RPM",
      flatpak: "Flatpak",
      pre_baked: "同梱済",
      native: "ネイティブ",
    },
    resetModalTitle: "保存済みの設定をリセットしますか？",
    resetModalBody:
      "ディストリビューション、地域、アプリ選択、未保存フォームが初期値へ戻ります。ダウンロード済みの ISO キャッシュは削除されません。",
    resetModalConfirm: "設定をリセット",
    errorBoundaryTitle: "ワークベンチの表示中にエラーが発生しました",
    errorBoundaryReload: "画面をリセットして復旧",
  },
  v05: {
    navAriaLabel: "設定ステップ",
    wipeBadge: "全消去有効",
    toGoBadge: "外付けSSD",
    webBadge: "Web工房",
    arch64Label: "64ビット PC",
    toolsBtn: "ディスク＆キャッシュツール",
    clipboardBanner: {
      detected: "クリップボードから GoForLinux レシピを検出しました:",
    },
    preflightModal: {
      title: "このPCのハードウェア＆ファームウェア診断",
      firmwareLabel: "ファームウェア",
      memoryLabel: "メモリ",
      bootMenuLabel: "起動メニューキー",
      unallocatedLabel: "内蔵未割り当て領域",
      refreshBtn: "このPCを再チェック",
      refreshingBtn: "診断中…",
      closeBtn: "閉じる",
    },
    modes: {
      primaryTitle: "Linux の使い方を選択してください",
      primarySubtitle:
        "目的に応じて安全チェック・取得イメージ・ディスク案内が自動で最適化されます。",
      advancedTitle: "高度なメディアモード (Beta)",
      advancedSummary: "Ventoy マルチISO・VMシードISO・仮想ディスクイメージ",
      betaBadge: "Beta",
      virtualUsbTitle: "仮想 UEFI ディスク (.img)",
      virtualUsbDesc: "QEMU/KVM テストや dd 書き込み用の生 UEFI GPT イメージ。",
      recipeAppliedToast: "スターターレシピを適用しました:",
    },
    apps: {
      showPkgFormats: "パッケージ形式バッジを表示",
      clearSearchLabel: "検索をクリア",
      searchResultCountPrefix: "表示中:",
      searchResultCountSuffix: "件のアプリ",
    },
    account: {
      displayNamePlaceholder: "例: Taro Yamada",
      usernamePlaceholder: "例: taro",
      hostnamePlaceholder: "例: taro-pc",
      timezoneLabel: "都市・タイムゾーン",
      timezoneSearchPlaceholder: "都市やタイムゾーンを検索（例: Tokyo, Shanghai, UTC）…",
      timezoneCustomOption: "カスタム IANA タイムゾーン…",
      showPassword: "パスワードを表示",
      hidePassword: "パスワードを隠す",
      mirrorSummaryPrefix: "最速ミラー:",
      mirrorProxyTitle: "ミラー速度テスト＆手動プロキシ（任意）",
    },
    flash: {
      targetScopeTitle: "このメディアはどのPCで使いますか？",
      targetScopeThisPc: "このPCに導入する",
      targetScopeOtherPc: "別のPC用に作成する",
      targetScopeOtherPcNote:
        "別のPC向けに作成するため、このPC固有のWindows警告は非表示にしています。",
      prepChecklistTitle: "再起動前のチェックリスト",
      prepRecheckBtn: "このPCを再チェック",
      prepRecheckingBtn: "診断中…",
      vmdGuideTitle: "BIOSで Intel VMD/RST を AHCI へ切り替える安全な手順",
      vmdCopyCmdBtn: "コマンドをコピー",
      vmdCopiedCmd: "コピーしました！",
      vmdSteps: [
        "1. Windows の管理者コマンドプロンプトで実行: bcdedit /set {current} safeboot minimal",
        "2. 再起動して BIOS を開き、SATA/NVMe を Intel VMD/RST から AHCI に変更して保存します。",
        "3. Windows をセーフモードで一度起動します（AHCI ドライバが自動適用されます）。",
        "4. 管理者コマンドプロンプトで bcdedit /deletevalue {current} safeboot を実行し通常再起動します。",
      ],
      summaryTitle: "作成内容の確認",
      summaryDistro: "対象OS",
      summaryMode: "作成モード",
      summaryAccount: "管理者アカウント",
      summaryApps: "選択アプリ",
      ctaMissingPrefix: "先に完了してください:",
      showExternalSsdBtn: "外付けポータブル SSD を表示",
      benchStepPrompt:
        "ステップ1: Linux To Go を作成する前に、1秒間の SSD 速度チェックを実行してください。",
      benchWriteSpeedLabel: "4K ランダム書込",
      benchMethodDirectIo: "Direct I/O 4K QD4",
      benchMethodBuffered: "バッファ一括 4K",
      benchMethodHardwareProbe: "ハードウェアバス判定",
      benchMethodRawDevice: "生デバイス 4K",
      benchHardwarePass: "外付け SSD / UASP を検出（未マウント）",
      benchHardwareFail: "マウント済み領域なし・通常USBメモリ判定",
      benchOverrideBadge: "速度チェック手動スキップ",
      benchOverrideToggleTitle: "詳細設定: 速度チェックをスキップ（非推奨）",
      benchOverrideWarning:
        "USBハブや変換アダプタ等の影響で外付けSSDの計測値が低下した場合のみ有効にしてください。低速USBメモリで強行するとシステムが極端に重くなります。",
      benchOverrideCheckbox:
        "外付け SSD であることを確認済み — 5.0 MB/s 速度制限をスキップして続行",
      topologyToggleTitle: "パーティション構成の詳細",
      topologyLegendEsp: "起動パーティション (ESP)",
      topologyLegendIso: "インストーラ本体",
      topologyLegendSingle: "起動 + 本体 (FAT32)",
      topologyLegendCache: "オフラインアプリ (GFLCACHE)",
      topologyLegendFree: "空き領域",
      topologyLegendTogoRoot: "Linux 本体（初回自動拡張）",
      topologyLegendTogoSeed: "初回設定シード",
      volumesPrefix: "ドライブ/ボリューム:",
      usbEraseWarningFixed:
        "注意: 外付け固定ドライブ（SSD/HDD）です。消去前に上記のドライブ文字とモデル名を必ず確認してください。",
      usbEraseArmedExtraTitle: "全自動ディスク消去エントリも有効です",
      usbEraseArmedExtraBody:
        "上記USBの消去に加え、単一ディスクPCで全消去メニューを選ぶと内蔵ドライブ全体が消去されます。",
      progressTitle: "起動メディアを作成中",
      progressTechnicalDetails: "技術エラー詳細を表示",
      progressBackBtn: "設定確認に戻る",
      completionStepsTitle: "Linux を起動する 3 ステップ",
      completionMakeAnotherBtn: "別のメディアを作成",
      completionToGoBootActionLabel: "UEFI 起動操作",
      completionToGoBootActionValue: "起動メニューで外付け USB SSD を選択",
      completionEntrySafe: "安全な事前設定インストール",
      completionEntryWipe: "完全無人ディスク消去 (ERASES DISK)",
    },
    tools: {
      title: "ツールと診断ログ",
      subtitle:
        "使用済み Linux USB の全容量復元、ローカルキャッシュ管理、または秘匿情報除去済みの診断レポート出力を行います。",
      restoreTab: "USB 容量を復元",
      cacheTab: "ローカルキャッシュ",
      diagnosticsTab: "診断とログ",
      selectDriveLabel: "復元する USB ドライブを選択",
      noDrivesFound: "リムーバブル USB が見つかりません。接続後に更新を押してください。",
      restoreWarningHint:
        "選択したドライブのパーティションとファイルはすべて消去され、単一パーティションとして再フォーマットされます。",
      diagLogPathLabel: "ローリングログファイル",
      diagPrivacyNote:
        "パスワード、Wi-Fi キー、プロキシ認証情報、トークンはログ保存・エクスポート前に自動的にマスキングされます。",
      diagExportBtn: "診断レポートをエクスポート (.json)",
      diagExporting: "エクスポート中…",
      diagExportSuccess: "診断レポートを保存しました：",
      diagRefreshBtn: "ログを更新",
      diagEmptyLog: "記録されたログはまだありません。",
      diagCopyPathBtn: "パスをコピー",
    },
    updateBanner: {
      availablePrefix: "新しいバージョンの GoForLinux が利用可能です：",
      viewReleaseBtn: "リリースを見る",
      dismissLabel: "更新通知を閉じる",
    },
    webHandoff: {
      summaryTitle: "現在のレシピ概要",
      summaryDistroLabel: "選択OS",
      summaryRegionLabel: "地域",
      summaryTweaksLabel: "デスクトップ最適化",
      summaryAppsLabel: "選択アプリ",
      mobileTitle: "このレシピを PC へ送る",
      mobileSubtitle:
        "USB 作成は Windows / macOS / Linux PC で実行します。下のリンクをコピーするか、PC で QR コードを読み込んで設定を引き継いでください。",
      moreOptionsTitle: "他のパッケージ形式・CLI・共有リンク",
      webPreviewTitle: "レシピ構成プレビュー",
      webPreviewSubtitle:
        "機密情報を含まないレシピ JSON（パスワードや Wi-Fi キーは含まれません）。",
      webPreviewTabRecipe: "レシピ JSON",
    },
  },
  guided: {
    theme: {
      groupLabel: "外観テーマ",
      system: "システムに従う",
      light: "ライト",
      dark: "ダーク",
      cycleLabel: "ライト/ダークテーマを切替",
    },
    modeSwitch: {
      toExpert: "エキスパート",
      toGuided: "ガイドモード",
      toExpertTitle: "全機能ワークベンチへ切替（設定はすべて保持されます）",
      toGuidedTitle: "質問形式ガイドへ戻る（設定はすべて保持されます）",
    },
    welcome: {
      badge: "かんたん Linux セットアップ",
      title: "もっと気軽に Linux をはじめよう",
      subtitle:
        "使いやすい進め方を選んでください。選択は保存され、右上からいつでも切り替えられます。",
      guidedTag: "おすすめ",
      guidedTitle: "かんたん質問ガイド",
      guidedDesc:
        "3〜4つのシンプルな質問に答えるだけで、最適な Linux・ドライバ・日本語入力・定番アプリを自動設定します。",
      guidedBullets: [
        "専門用語なし — 普段の使い道から選ぶだけ",
        "グラフィックボードや日本語入力を自動で最適化",
        "既存の Windows / macOS を勝手に消さない安全設計",
      ],
      guidedCta: "質問ガイドをはじめる",
      expertTitle: "エキスパート・ワークベンチ",
      expertDesc:
        "5つの作成モード、ディストロ比較、SSH鍵、Docker/Podman、ミラー速度測定、設定ファイル検証をすべて直接操作できます。",
      expertBullets: [
        "全5モード対応（USB、Linux To Go、Ventoy、VMシード、仮想ディスク）",
        "ミラー速度計測・GitHubミラー・ローカル分割イメージ検証",
        "自動インストール設定と GRUB ソースの完全プレビュー",
      ],
      expertCta: "ワークベンチを開く",
      footerNote: "どちらのモードも同じ設定を共有するため、途中で切り替えても入力内容は消えません。",
      importRecipeBtn: "Web で作成済みのレシピをお持ちですか？レシピをインポート",
      blockerWarningTitle: "この PC に関する重要なお知らせ",
    },
    shell: {
      desktopSteps: ["使い方", "主な用途", "アプリ選択", "設定と作成"],
      webSteps: ["主な用途", "アプリ選択", "レシピを持ち出す"],
      stepProgressLabel: "ステップ",
      importedBannerPrefix: "共有レシピを読み込みました:",
      prevBtn: "戻る",
      nextBtn: "次へ",
    },
    goalStep: {
      title: "この Linux をどのように使いますか？",
      subtitle: "目的に合う方法を選んでください。どちらを選んでも今の PC のデータは守られます。",
      togoBadge: "内蔵ディスク無変更・リスクゼロ",
      togoTitle: "外付け SSD に入れてどの PC でも起動",
      togoDesc:
        "完全な Linux 環境を外付けポータブル SSD に作成します。挿せば Linux が起動し、抜けば元の PC は一切変わりません。",
      togoTip: "32 GB 以上の外付けポータブル SSD が必要です",
      usbBadge: "インストール USB・保存先は手動確認",
      usbTitle: "PC 本体にインストール（共存または入替）",
      usbDesc:
        "汎用の Linux インストール USB を作成します。再起動後、Windows とのデュアルブートや単独インストールを自分で確認して選べます。",
      usbTip: "16 GB 以上の空き USB メモリがあれば OK",
      betaBadge: "Beta",
      advancedToggle: "Ventoy マルチブート・仮想マシン用・全自動消去が必要ですか？",
      advancedSummary: "Ventoy、VM シード ISO、仮想ディスク、またはエキスパートモード",
      advancedSwitchExpert: "エキスパートモードで高度なオプションを開く",
    },
    purposeStep: {
      title: "この PC では主に何をしますか？",
      subtitle:
        "近い使い道を選ぶだけで、最適な Linux エディション・ドライバ・日本語環境を自動で整えます。",
      cards: {
        everyday: {
          title: "普段使い・ネット・動画・学習",
          badge: "安心・定番",
          desc: "ブラウジング、書類作成、動画視聴、古い PC の再生まで安定して使える定番構成です。",
        },
        gaming: {
          title: "PC ゲーム（Steam / 大作 / コントローラ）",
          badge: "即プレイ対応",
          desc: "Steam・コントローラ・GPU ドライバが最初から整っており、ログインしてすぐ遊べます。",
        },
        dev: {
          title: "プログラミング・学習・快適なデスクトップ",
          badge: "モダン＆高速",
          desc: "Windows 風の下部タスクバーと最新の開発ツールを最初から快適に利用できます。",
        },
        custom: {
          title: "自分で Linux システムを選びたい",
          badge: "自由に選択",
          desc: "対応する4つの Linux エディションから自由に比較・選択できます。",
        },
      },
      recommendationTitle: "あなたにおすすめの構成:",
      reasons: {
        everydayDefault: "ハードウェア互換性と安定性が最も高く、初めての Linux に最適です。",
        gamingNvidia: "NVIDIA GPU を検出しました — NVIDIA ドライバ内蔵のゲーム向け版を自動選択しました。",
        gamingAmdIntel: "Steam・Proton・AMD/Intel ドライバが事前統合されており、初回起動からすぐ遊べます。",
        devDefault: "馴染みやすい Windows 風デスクトップに最新パッケージと開発ツールを備えています。",
        devNvidiaSecureBoot:
          "NVIDIA GPU とセキュアブート有効を検出したため、セキュアブートのまま動く Ubuntu を優先選択しました。",
        customChoice: "手動で選択した Linux エディションとデスクトップ設定を使用します。",
      },
      summaryTaskbarBottom: "馴染みのある下部タスクバー",
      summaryTaskbarSide: "標準のサイドドック",
      summaryDriversCodecs: "GPU ドライバ＆動画コーデック自動設定",
      summaryImePrefix: "入力方式:",
      tuneToggleOpen: "OS やデスクトップ設定を微調整",
      tuneToggleClose: "微調整を閉じる",
      chooseDistroLabel: "Linux エディションを変更",
      desktopStyleLabel: "タスクバーの配置",
      desktopStyleBottom: "下部タスクバー（Windows 風）",
      desktopStyleDefault: "ディストロ標準レイアウト",
      webRegionTitle: "お住まいの地域",
      webRegionHint: "地域に合う定番アプリ・日本語入力・高速ミラーを自動で合わせます。",
      bazziteCnMirrorHint:
        "注：Bazzite ゲーミングイメージは約 8 GB です（16 GB 以上の USB が必要）。中国本土ネットワークでは画面上部の環境バーから HTTPS GitHub ミラーを設定すると高速化できます。",
    },
    appsStep: {
      title: "これらの定番アプリも一緒に入れますか？",
      subtitle:
        "選んだ用途に合う定番アプリを先にチェックしています。タップで自由に追加・解除できます。",
      selectedPrefix: "選択中",
      selectedUnit: "個",
      noneSelected: "未選択（最小構成）",
      clearBtn: "すべて解除",
      searchPlaceholder: "アプリ検索（例: Chrome, VLC, VS Code）…",
      includedBadge: "標準内蔵",
      offlineTitle: "アプリを起動ドライブに事前保存（32 GB 以上におすすめ）",
      offlineDesc:
        "作成時にアプリをドライブ内へ保存しておくため、初回起動後にダウンロードを待たずすぐ使えます。",
    },
    setupStep: {
      title: "アカウント設定とドライブ選択",
      subtitle: "あと少しです！ログイン情報と書き込むドライブを選んで内容を確認しましょう。",
      accountTitle: "1. ログインアカウント",
      accountHint: "新しい Linux のサインインに使います。パスワードはこの PC 内のみで処理されます。",
      passwordHint: "ログインやシステム変更の確認に使います（4文字以上）",
      nonAsciiNoticePrefix: "ログイン用ユーザー名は自動的に次になります:",
      nonAsciiCustomizeLink: "半角英数字で変更する",
      autoLoginLabel: "電源を入れたら自動でデスクトップへ入る",
      wifiTitle: "2. Wi-Fi 自動接続（任意）",
      wifiSubtitle: "初回起動時から自動で Wi-Fi に接続できるようにします。",
      wifiSyncBtn: "この PC の Wi-Fi をワンクリック取得",
      wifiSyncedBadge: "接続予定の Wi-Fi:",
      wifiManualToggle: "Wi-Fi 名とパスワードを手動入力",
      regionSummaryTitle: "3. 地域・ダウンロード経路・ローカルイメージ",
      regionEditBtn: "変更",
      regionDoneBtn: "閉じる",
      regionMirrorsOn: "高速ミラー自動最適化 ON",
      regionMirrorsOff: "公式サーバーのみ",
      regionLocalImageTag: "ローカルイメージ",
      regionGithubMirrorTag: "GitHub 高速化 ON",
      driveTitle: "3. 作成先のドライブを選択",
      confirmTitle: "作成前の最終確認",
      confirmRowGoal: "作成内容",
      confirmRowSystem: "OS とアプリ",
      confirmRowAccount: "ログイン名",
      confirmRowTarget: "消去されるドライブ",
      confirmNotSet: "未設定",
      confirmAutoLogin: "自動ログイン",
      confirmPasswordLogin: "起動時にパスワード入力",
      confirmSafeBanner:
        "安心設計: 上記で選んだ外付けドライブのみに書き込みます。PC 内蔵ディスクや既存の Windows / macOS は変更しません。",
      confirmWipeWarning:
        "現在「内蔵ディスク全消去」起動項目が有効です。安全な試用や共存の場合は安全モードへ戻してください。",
      confirmDisarmBtn: "安全モードに戻す",
      missingCtaPrefix: "あと少し — 先に完了してください:",
      stages: ["設定を準備", "取得と検証", "ドライブ書込", "完了確認"],
      githubQuickFixTitle:
        "GitHub からの取得がタイムアウトしました。ワンクリックで高速ミラーを設定して再試行できます:",
      githubQuickFixHint: "ミラー経由でも電子署名と SHA-256 検証は厳格に維持されます。",
      githubQuickFixBtn: "使用する:",
      githubCustomBtn: "ミラー設定を開く",
      doneTitle: "作成完了！Linux 起動ドライブの準備ができました",
      doneSubtitle: "下の 3 ステップに沿って再起動すれば、新しい Linux をすぐ体験できます。",
      webHandoffTitle: "Linux レシピが完成しました！",
      webHandoffSubtitle:
        "リンクをコピーするか QR コードで PC へ送り、デスクトップ版でそのまま作成できます（パスワード等の秘密情報は一切含まれません）。",
    },
  },
  envBar: {
    ariaLabel: "システム環境とダウンロードミラー",
    localizationCardTitle: "システム言語・入力方式・キーボード配列",
    localizationWebHint:
      "システム言語・タイムゾーン・キーボード配列はデスクトップアプリ起動時に自動検出されます。",
    keyboardUsHint:
      "一般的な US/英語配列キーボードは US (QWERTY)、日本語配列は JIS を選択してください。",
    timezoneAndVariantTitle: "タイムゾーンとキーボード変種",
    regionShort: {
      global: "グローバル",
      cn: "中国ミラー",
      jp: "日本ミラー",
      kr: "韓国ミラー",
    },
    officialOnlyShort: "公式のみ",
    imeShort: {
      none: "IMEなし",
      pinyin: "ピンイン",
      mozc: "Mozc",
      hangul: "ハングル",
    },
    modifiedFromHostBadge: "PC の既定値と異なります",
    resetToHostBtn: "PC の既定値に戻す",
    adjustBtn: "調整",
    jumpLocalizationBtn: "言語・入力",
    jumpNetworkBtn: "ミラー・プロキシ",
    modalTitle: "システム環境とダウンロード設定",
    modalSubtitle:
      "システム言語・入力方式・キーボード配列はダウンロードミラー地域と完全に独立しています。",
    resetAllPrefsBtn: "すべての設定を初期化…",
    offlineSummaryOn: "オフラインアプリ同梱 ON (GFLCACHE)",
    offlineSummaryOff:
      "オフライン同梱 OFF（選択アプリは初回起動時にオンライン導入）",
    offlineChangeInAppsBtn: "アプリタブで変更",
    offlineSidebarOn: "オフライン対応",
    guidedImageBarAuto: "公式検証済みイメージを自動取得",
    guidedImageBarLocal: "ローカルイメージを使用",
    guidedImageBarToggle: "ローカルイメージ / GitHub ミラー",
    summaryKeyboardLabel: "キーボード",
    summaryRouteLabel: "ダウンロード経路",
    webRegionInlineLabel: "ダウンロードミラー",
    proxyBadge: "プロキシ",
  },
};
