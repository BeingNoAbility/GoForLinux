import type { Dictionary } from "./en.ts";

export const jaJP: Dictionary = {
  brandSub: "専門用語不要の事前設定済み Linux 起動USB＆VM作成ワークベンチ",
  demoBadge: "オンラインレシピ工房",
  regionLabel: "ネットワーク地域",
  regions: {
    global: "グローバル (標準)",
    cn: "中国本土 (CN)",
    jp: "日本 (JP)",
    kr: "韓国 (KR)",
  },
  steps: {
    system: "1. OSを選択",
    setup: "2. アカウントと通信",
    apps: "3. アプリ一括導入",
    flash: "4. 起動メディア作成",
  },
  nav: {
    back: "戻る",
    next: "次へ",
    previewConfig: "設定プレビュー",
  },
  workbench: {
    sections: {
      system: "OSとデスクトップ",
      account: "アカウントと地域",
      network: "Wi-Fiとミラー",
      apps: "アプリとパック",
      flash: "メディア作成",
    },
    subtitles: {
      tweaksSuffix: "項目を最適化",
      passwordPending: "パスワード未設定",
      webLocalOnly: "PCアプリでローカル設定",
      accountReady: "設定完了",
      mirrorReady: "最速ミラー選択済",
      mirrorDefault: "公式ミラー",
      wifiConfigured: "Wi-Fi設定済",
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
      goToBuild: "メディア作成へ進む",
      webGoToExport: "レシピを出力してPCで作成",
      prevSection: "前へ",
      nextSection: "次へ進む",
      hardwareOk: "UEFI事前チェックOK",
      hardwareIssues: "件のハードウェア通知",
      webWorkshopSidebarBadge: "オンライン工房 · 秘密情報ゼロ",
      resetPrefs: "リセット",
      resetPrefsTitle: "保存されたローカル設定を初期状態に戻す",
      collapseSidebar: "サイドバーを折りたたむ (Ctrl+\\)",
      expandSidebar: "サイドバーを展開する (Ctrl+\\)",
      openNavMenu: "ナビゲーションメニューを開く",
      closeNavMenu: "ナビゲーションメニューを閉じる",
    },
  },
  accountExtras: {
    sectionTitle: "管理者アカウント、ネットワーク地域、言語・タイムゾーン",
    sectionSubtitle:
      "パスワードは端末内でソルト付き SHA-512 ($6$) にハッシュ化され、平文のまま保存・送信されることは一切ありません。",
    webPrivacyNotice:
      "Web工房のプライバシー保証：ユーザー名、パスワード、SSH公開鍵は #r= 共有リンクや .gfl.json には一切含まれません（USB作成時にデスクトップアプリ内でローカル入力します）。地域、言語、キーボード配列は以下で事前設定できます。",
    derivedSummaryLabel: "システム識別子とキーボード",
    editAdvanced: "詳細を編集",
    collapseAdvanced: "折りたたむ",
    passwordHint: "ログインと sudo 権限昇格に必須（4文字以上）",
    regionCardTitle: "地域プロファイル、システム言語、タイムゾーン",
    regionSwitchDesc:
      "地域を切り替えると、最適なミラーサーバー群、標準言語、日本語入力（Mozc）などが一括設定されます。",
    regionPrunedNotice:
      "選択した地域で提供されていないアプリを自動的に除外しました: ",
    sshKeysLabel: "SSH 公開鍵の事前登録（任意・ローカル専用）",
    sshKeysPlaceholder:
      "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAA... user@workstation（1行に1鍵）",
    sshKeysHint:
      "~/.ssh/authorized_keys (0600) に配置され、共有レシピ出力時には自動的に除外されます。",
    sshServerToggle:
      "OpenSSH サーバーを有効化（公開鍵設定時はパスワードSSHログインを自動無効化）",
    sshKeyOnlyBadge: "公開鍵認証のみに強化済",
    sshKeyInvalid:
      "有効な1行形式の OpenSSH 公開鍵を入力してください（ssh-ed25519 / ecdsa / ssh-rsa、最大16鍵、command= 不可）",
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
    webMirrorNotice:
      "ブラウザのサンドボックスからはPCに保存されたWi-Fi鍵の読み取りやクロスオリジン速度計測はできません。以下は選択地域の推奨ミラー一覧です（実測ランキングはデスクトップアプリで自動実行されます）。",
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
    readinessTitle: "作成前の準備チェックリスト",
    readinessFixAction: "今すぐ入力 →",
    readinessPass: "すべての必須設定と出力メディアの準備が整いました",
    readinessMsgs: {
      passwordPending: "Linux 管理者パスワードが未入力です",
      usbTargetMissing:
        "書き込み先のUSBメモリ／外付けSSDを選択してください（または出力モードを変更）",
      outputPathMissing: "出力先のファイルまたはフォルダパスを指定してください",
      localIsoMissing: "ローカルの公式 Linux ISO ファイルを選択してください",
      localIsoLayoutInvalid:
        "ローカル ISO が UEFI x86_64 構造検証に合格しませんでした",
      localIsoChecksumMismatch:
        "ローカル ISO の SHA-256 が公式リリースと一致しません",
      togoDiskTooSmall:
        "Linux To Go には 32 GB 以上の USB 3.2 SSD または NVMe ポータブル SSD が必要です",
      togoSpeedTooSlow:
        "選択したUSBドライブが Linux To Go の 5.0 MB/s 4Kランダム書込基準を満たしていません",
      localToGoImageMissing:
        "ローカルの Linux To Go イメージ (.raw.zst / .img.zst / .raw) を選択してください",
      localToGoImageInvalidExt:
        "有効な .raw.zst、.img.zst、.raw、または .img イメージを選択してください",
    },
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
      "選択したFlatpakおよび公式DEB/RPMパッケージをUSB作成時にPC上で事前ダウンロードして同梱します。OSインストール中に100%オフラインで導入されるため、初回ログイン直後から待ち時間ゼロで使えます。",
    bundleOfflineBadge: "初回起動 T=0秒で即利用可能",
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
      "この USB メモリ内の既存データとパーティションはすべて上書きされます（PC内蔵の Windows システムディスクは厳格に保護され、一切変更されません）。",
    usbEraseConfirmBtn: "消去を確認して書き込み開始",
    cancelBuildBtn: "キャンセル",
    cancellingBuildBtn: "キャンセル中…",
    rawWriteLockHint: "USBセクタへ直接書き込み中 — 抜かないでください",
    openDiskMgmtBtn: "Windows ディスクの管理を開く (diskmgmt.msc)",
    openPowerCfgBtn: "電源オプションを開く (powercfg.cpl)",
    unallocatedBadgePrefix: "内蔵の未割り当て領域:",
    bootHotkeyBadgePrefix: "起動メニューキー:",
    antiFormatTitle:
      "重要：Windowsで「ディスクをフォーマットする必要があります」と表示されたら必ず【キャンセル】を押してください！",
    antiFormatBody:
      "Windows エクスプローラーは Linux の ISO 9660 / Btrfs パーティションを読めないためフォーマットを促すことがあります。フォーマットすると作成した起動ドライブが消去されてしまいます。",
    shiftRestartTip:
      "Windows 11 の裏技：Shift キーを押しながら「再起動」→「デバイスの使用」→「EFI USB Device」で直接USB起動できます。",
    cheatSheetTitle:
      "再起動＆BIOS操作オフラインメモ（スマホで撮影またはQR読取）",
    cheatSheetSubtitle:
      "100%ローカル生成のQRコード（パスワードやWi-Fi鍵は一切含まれません）。再起動前にスマホで読み取っておくと安心です。",
    cheatSheetAccountLabel: "管理者アカウント",
    cheatSheetBootKeyLabel: "UEFI 起動メニューキー",
    cheatSheetEntryLabel: "GRUB メニュー項目",
    cheatSheetDiskTipLabel: "デュアルブート選択手順",
    cheatSheetDiskTipSafe: "対象ディスク／未割り当て空き領域を確認して選択",
    cheatSheetDiskTipWipe: "単一内蔵ディスクの自動消去が有効",
    webHandoffTitle: "セットアップレシピが完成しました — PCでUSBを作成",
    webHandoffBody:
      "Webブラウザはセキュリティサンドボックス内で動作するため、UEFI状態の検査や物理USBへの直接書き込みはできません。秘密情報を含まないこのレシピをワンクリックでデスクトップ版またはCLIへ引き継げます：",
    webCopyAndDownloadBtn: "レシピをコピーして Windows 版をダウンロード",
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
    webVentoyZipTitle:
      "Linux / macOS / 既存の Ventoy USB をお持ちですか？解凍するだけの Ventoy バンドル (.zip)",
    webVentoyZipBody:
      "デスクトップアプリ不要！下でLinuxユーザー名とパスワードを設定すると、ブラウザ内で 5,000 ラウンド $6$ SHA-512 ハッシュ化（サーバー送信ゼロ）を行い、オフライン用 GoForLinux-Ventoy-Bundle.zip を生成します。",
    webVentoyUsernamePlaceholder: "Linux ユーザー名 (例: alex)",
    webVentoyPasswordPlaceholder:
      "ログインパスワード (4文字以上・ブラウザ内ハッシュ化)",
    webVentoyDownloadBtn: "GoForLinux-Ventoy-Bundle.zip を生成・ダウンロード",
    webVentoyBuildingBtn: "ハッシュ化 ($6$) ＆ ZIP作成中…",
    webVentoyReadyPrefix: "ダウンロード完了:",
    webVentoyUnzipHint:
      "Ventoy USB のルートに解凍し、未改変の公式 ISO を /ISO/（またはルート）に配置してください。",
    nativeSteamRecommendedBadge: "NTFS共有＆Proton推奨",
    webDownloadGuideNote:
      "GoForLinux デスクトップアプリを起動後、「レシピ共有 -> クリップボードから貼り付け」（または上の「アプリ導入済み？直接開く」）をクリックすると設定が即座に読み込まれます。",
    linuxToGo: {
      modeBadge: "デュアルブートリスクゼロ · 挿すだけで完成デスクトップ起動",
      panelTitle: "Linux To Go ポータブルSSDワークステーション（4つの設計鉄則）",
      panelSubtitle:
        "高速 USB 3.2 SSD や NVMe ポータブルSSDからフル機能の永続 Linux デスクトップを直接起動。内蔵ドライブのパーティション変更不要、インストーラ不要、Windows EFI や BIOS NVRAM も一切汚しません。",
      ironLaw1Title: "1. 4Kランダム書込 >= 5.0 MB/s ＆ >= 32 GB 必須基準",
      ironLaw1Desc:
        "フリーズの原因となる低速USBメモリ（0.05〜0.5 MB/s）を自動ブロック。Btrfs zstd:1 圧縮 + zram + journald 64M制限でフラッシュ寿命を保護します。",
      ironLaw2Title: "2. .raw.zst ダイレクト書込・Windows EFI 汚染ゼロ",
      ironLaw2Desc:
        "構築済みゴールデンイメージを直接ストリーム書込し、GPTを自動再配置。Microsoft署名済み /EFI/BOOT/BOOTX64.EFI で独立起動し内蔵SSDに一切触れません。",
      ironLaw3Title: "3. 初回起動 < 3秒でSSD全容量拡張＆オフライン導入",
      ironLaw3Desc:
        "初回ログイン前にルート領域を 256 GB / 1 TB 全容量へ自動拡張し、アカウント・Wi-Fi・SSH鍵・GFLCACHEアプリを取り込んだ後 GFLSEED を自動消去します。",
      ironLaw4Title: "4. 複数PC間のGPUローミング＆内蔵ディスク隔離",
      ironLaw4Desc:
        "AMD/Intel/NVIDIA 汎用 Wayland KMS ドライバにより異なるPC間でもそのまま起動。ホストPC内蔵の Windows ドライブ自動マウントとハイバネートを遮断します。",
      safetyBypassBadge: "ポータブル完成OS · 内蔵インストーラ不使用",
      safetyBypassTitle:
        "Linux To Go モードでは内蔵ディスク消去／選択ポリシーは不要です",
      safetyBypassDesc:
        "「安全なディスク確認 vs 全自動消去」は内蔵ドライブへOSを入れるインストーラUSB専用です。Linux To Go は外付けSSD上の完成済みOSを直接起動するため、内蔵ドライブに対してインストーラを実行しません。",
      imageSourceTitle: "Linux To Go ゴールデンイメージ (.raw.zst)",
      imageDownload:
        "署名済み公式 .raw.zst ゴールデンイメージを自動取得して直接ストリーム書込",
      imageLocal:
        "ダウンロード済みの .raw.zst / .img.zst / .raw イメージファイルを使用",
      browseImage: "イメージを選択...",
      compressedBadge: "ダウンロード容量",
      expandedBadge: "初回起動時にSSD全容量へ自動拡張",
      capacityBlockedBadge: "< 32 GB 容量不足ブロック",
      capacityBlockedDesc:
        "Linux To Go には 32 GB 以上が必要です（128 GB〜1 TB の USB 3.2 SSD / NVMe ポータブルSSDを推奨）。",
      benchBtn: "1秒 4Kランダム書込 SSD 速度テストを実行",
      benchRetestBtn: "4K速度を再テスト",
      benchRunning: "4K IOPS を計測中…",
      benchPassBadge: "SSD 合格 (>= 5.0 MB/s)",
      benchFailBadge: "低速USBメモリ ブロック (< 5.0 MB/s)",
      benchFailExplain:
        "一般的な安価なUSBメモリは 4Kランダム書込が 0.05〜0.5 MB/s しか出ず、デスクトップの深刻なフリーズとNAND寿命の急激な劣化を招きます。USB 3.2 SSD または NVMe ポータブルSSD (>= 5.0 MB/s) をご使用いただくか、「起動可能な UEFI USB メモリ」モードへ切り替えてください。",
      switchToInstallerBtn: "通常の UEFI インストーラUSBに切り替える",
      topologyTitle: "Linux To Go ポータブルSSD GPT構成図",
      topologyEfi: "ESP · BOOTX64.EFI",
      topologyRoot: "Btrfs zstd:1 Rootfs (全容量へ自動拡張)",
      topologySeed: "GFLSEED (<3秒で消去)",
      startToGoBtn: "Linux To Go ポータブルSSDを作成",
      eraseModalTitle: "外付けUSB SSDを消去して Linux To Go を書き込みますか？",
      eraseModalBody:
        "選択したポータブルUSB SSD内の既存パーティションとデータはすべて GoForLinux ワークステーション環境で上書きされます（PC内蔵の Windows/macOS ドライブと BIOS NVRAM は 100% 保護され一切変更されません）。",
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
      offlineSummary: "個のパッケージ · Flatpak OSTree オブジェクト",
      offlineEmpty: "キャッシュ済みのオフラインパッケージはありません。",
      clearOfflineBtn: "GFLCACHE を削除",
      clearingBtn: "削除中…",
    },
  },
  previewExtras: {
    unsetPasswordBanner:
      "管理者パスワードが未入力のため、プレビューでは <PASSWORD_NOT_SET_YET> プレースホルダを表示しています。メディア作成前に「アカウントと地域」で設定してください。",
  },
  recipes: {
    button: "レシピ共有",
    galleryTitle: "ワンクリック定番レシピ（後から自由に調整可能）",
    gallerySubtitle:
      "開発、高リフレッシュレートSteamゲーム、普段使いノートPC、研究室向けの最適構成をワンクリックで読み込めます。",
    bannerPrefix: "適用中レシピ:",
    bannerMeta:
      "安全モード強制適用 · アカウント・パスワード・Wi-Fiはローカル保持",
    bannerAppsSuffix: "アプリ",
    bannerDismiss: "閉じる",
    modalTitle: "セットアップレシピ — 事前設定構成の共有・インポート",
    modalSubtitle:
      "レシピにはディストリビューション、地域、デスクトップ設定、アプリ一覧のみが含まれます。アカウント名、パスワード、Wi-Fi鍵、プロキシ、ディスク消去設定は自動的に除外されます。",
    zeroSecretsBadge: "秘密情報ゼロ · 安全モード強制",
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
    clipboardDetectedPrefix: "クリップボード内のレシピを検出:",
    clipboardImportBtn: "このレシピを適用",
    copyRawCode: "#r= トークンのみコピー",
    copiedRawCode: "トークンをコピーしました！",
    copyDeepLink: "アプリ起動リンクをコピー (goforlinux://)",
    copiedDeepLink: "起動リンクをコピーしました！",
    copyCliCmd: "CLI コマンドをコピー",
    copiedCliCmd: "CLI コマンドをコピーしました！",
    webHubBadge: "オンラインレシピ工房",
    webHubSubtitle:
      "ブラウザ上でOSとアプリを安全にカスタマイズ（秘密情報ゼロ）し、デスクトップ版アプリへ引き継げます。",
    openInDesktopBtn: "アプリ導入済み？直接開く",
    downloadWindowsBtn: "レシピをコピー＆アプリ入手",
    close: "閉じる",
  },
  preflight: {
    step1Title: "ホストPC ハードウェア互換性スキャン",
    step4Title: "デュアルブート＆ファームウェア診断",
    step4Subtitle:
      "このPCで検出された項目です — このマシンにLinuxをインストールまたはデュアルブートする場合はご確認ください。",
    firmwareUefi: "UEFI ファームウェア",
    firmwareLegacy: "レガシー BIOS",
    firmwareUnknown: "ファームウェア不明",
    secureBootOn: "Secure Boot: 有効",
    secureBootOff: "Secure Boot: 無効",
    wifiReady: "Wi-Fi ドライバ対応",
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
    modalBody:
      "選択したUSBメモリ内の Linux 起動パーティションをすべて消去し、日常利用できる単一のフル容量ドライブ（32 GiB超は exFAT、32 GiB以下は FAT32）に再フォーマットします。",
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
    devToolchain:
      "開発ツールチェーン＆CLI (Git, C/C++, CMake, Python, ripgrep, JetBrains Mono)",
    devToolchainDesc:
      "必須コンパイラ、ターミナルツール、コーディング用等幅フォントを一括導入します。",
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
      "一般ユーザー権限で ~/dotfiles にクローンします（Git hooks・サブモジュール・LFS smudge は強制無効化され、スクリプトの自動実行は一切行いません）。",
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
      "パスワードは設定ファイル出力前にソルト付き SHA-512 ($6$) でローカルハッシュ化され、平文は一切保存されません。",
    accountCard: "メイン管理者アカウント",
    displayName: "表示名（フルネーム）",
    username: "Linux ユーザー名（半角小文字）",
    password: "ログインパスワード（4文字以上）",
    hostname: "コンピュータ名（ホスト名）",
    autoLogin: "起動時に自動ログインする（全消去モード時は安全のため無効）",
    localeCard: "システム言語、タイムゾーン、キーボード",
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
    mirrorCard: "ミラーサーバー並列速度テスト＆プロキシ",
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
    proxyHttp: "HTTP プロキシ URL (例: http://192.168.1.2:7890)",
    proxyHttps: "HTTPS プロキシ URL（空欄時は HTTP プロキシを流用）",
    noProxy: "プロキシ除外ホスト（カンマ区切り）",
    validation: {
      displayName:
        ":、\"、\\、$、` を含まない 1〜64 文字で入力してください",
      usernameFormat:
        "半角英小文字、数字、`_`、`-` のみ（先頭は a-z または `_`、最大32文字）",
      usernameReserved: "システム予約済みアカウント名のため使用できません: ",
      passwordShort: "パスワードは4文字以上で入力してください",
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
      noProxyInvalid:
        "カンマ区切りのホスト名のみ入力可能です（空白や引用符は不可）",
    },
  },
  step3: {
    title: "アプリ＆シナリオパック — 初回ログイン前に準備完了",
    subtitle:
      "パックをクリックして一括選択したり、パック内の個別アプリだけをオフにできます。GFLCACHE オフライン同梱を有効にすると、OSインストール中にネット不要で一括導入されます。",
    presetsTitle: "ワンクリック・シナリオパック（個別調整可）",
    curatedTitle: "検証済みネイティブパッケージ",
    flathubTitle: "Flathub の 2,500 以上のアプリを検索",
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
    safetyTitle: "ターゲットPC ディスク安全ポリシー",
    safeModeTitle: "安全な事前設定インストール（推奨）",
    safeModeDesc:
      "言語、アカウント、Wi-Fi、最速ミラー、ドライバ、アプリを自動設定し、インストール先ディスクの確認画面でのみ停止します。",
    wipeModeTitle:
      "完全無人ディスク全消去インストール（上級者向け・ディスク全体を消去）",
    wipeModeDesc:
      "単一内蔵ディスク搭載PCを無人初期化する ERASES ENTIRE DISK メニューを追加します（複数ディスク検出時は安全のため手動確認へ戻ります）。自動ログインは無効化されます。",
    includeLive:
      "「Live デスクトップを試す（PCに変更を加えない）」起動メニューを残す",
    outputTitle: "出力メディア形式",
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
    layoutReady: "検証OK (UEFI x64 · 自動 FAT32 / デュアルパーティション)",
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
      "Linux To Go ポータブルSSDを USB 3.2 (10Gbps/20Gbps) または Thunderbolt ポートへ接続し、電源投入時に UEFI ブートメニューから外付けSSDを選択してください。初回起動時（3秒未満）に Btrfs ルート領域がSSD全容量へ自動拡張され、アカウント・Wi-Fi・SSH・オフラインアプリを取り込んで GFLSEED を消去します（内蔵 Windows ドライブや NVRAM には一切触れません）。",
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
};
