export const en = {
  brandSub: "Plain-English Linux Pre-Configured USB & VM Wizard",
  demoBadge: "Online Recipe Workshop",
  regionLabel: "Network Region",
  regions: {
    global: "Global (Default)",
    cn: "Mainland China",
    jp: "Japan (JP)",
    kr: "Korea (KR)",
  },
  steps: {
    system: "1. Choose System",
    setup: "2. Account & Network",
    apps: "3. Ready-Made Apps",
    flash: "4. Create Boot Media",
  },
  nav: {
    back: "Back",
    next: "Continue",
    previewConfig: "Inspect Configs",
  },
  workbench: {
    sections: {
      system: "System & Desktop",
      account: "Account & Region",
      network: "Network & Mirrors",
      apps: "Apps & Bundles",
      flash: "Media & Flash",
    },
    subtitles: {
      tweaksSuffix: "tweaks",
      passwordPending: "Password needed",
      webLocalOnly: "Set locally on PC",
      accountReady: "Account ready",
      mirrorReady: "Mirrors ranked",
      mirrorDefault: "Official mirrors",
      wifiConfigured: "Wi-Fi set",
      appsSelected: "Selected",
      appsUnit: "apps",
      appsClean: "Clean desktop",
      safeInstall: "Safe disk picker",
      toGoPortable: "Portable SSD",
      webExportReady: "Recipe ready to export",
      wipeArmed: "WIPE ARMED",
    },
    status: {
      readyToBuild: "All required checks passed",
      webWorkshopReady:
        "Recipe ready — copy link or launch Desktop App to flash USB",
      pendingItems: "pending",
      errorItems: "needs fix",
      buildingLocked: "Media build active — configuration locked read-only",
      goToBuild: "Go to Build",
      webGoToExport: "Export & Flash on PC",
      prevSection: "Previous",
      nextSection: "Continue",
      hardwareOk: "Host UEFI Ready",
      hardwareIssues: "advisories",
      webWorkshopSidebarBadge: "Online Workshop · Zero Secrets",
      resetPrefs: "Reset",
      resetPrefsTitle: "Reset local preferences to defaults",
      collapseSidebar: "Collapse sidebar (Ctrl+\\)",
      expandSidebar: "Expand sidebar (Ctrl+\\)",
      openNavMenu: "Open navigation menu",
      closeNavMenu: "Close navigation menu",
    },
  },
  accountExtras: {
    sectionTitle: "Admin Account, Network Region & Localization",
    sectionSubtitle:
      "Your password is salted and hashed locally via SHA-512 ($6$) — plain-text passwords are never stored or transmitted.",
    webPrivacyNotice:
      "Web Workshop privacy guarantee: Account usernames, passwords, and SSH keys are entered locally inside the Desktop App when creating your USB — they are never included in #r= share links or .gfl.json recipes. You can still configure your Region, Language, and Keyboard below.",
    derivedSummaryLabel: "System Identity & Keyboard",
    editAdvanced: "Customize",
    collapseAdvanced: "Collapse",
    passwordHint: "Required for login & sudo elevation (min 4 characters)",
    regionCardTitle: "Region Profile, System Language & Timezone",
    regionSwitchDesc:
      "Switching region optimizes mirror pools, default system language, and CJK input method preset together.",
    regionPrunedNotice:
      "Automatically removed apps unavailable in the new region: ",
    sshKeysLabel: "Pre-Seed SSH Public Keys (Optional · Local-Only)",
    sshKeysPlaceholder:
      "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAA... user@workstation (one key per line)",
    sshKeysHint:
      "Installed to ~/.ssh/authorized_keys (0600) — never exported into shared recipes.",
    sshServerToggle:
      "Enable OpenSSH Server (disables password SSH login automatically when keys are set)",
    sshKeyOnlyBadge: "Key-Only Auth Hardened",
    sshKeyInvalid:
      "Enter valid single-line OpenSSH public keys (ssh-ed25519 / ecdsa / ssh-rsa, max 16, no command= options)",
    keyboardLayouts: {
      us: "US (QWERTY)",
      gb: "UK (QWERTY)",
      de: "German (QWERTZ)",
      fr: "French (AZERTY)",
      es: "Spanish",
      br: "Brazilian ABNT2",
      jp: "Japanese (JIS)",
      kr: "Korean (2-Set)",
    },
  },
  networkExtras: {
    sectionTitle: "Pre-Seeded Wi-Fi, Mirror Speedtest & Proxy",
    sectionSubtitle:
      "All fields here are optional. Pre-seeding Wi-Fi lets your new Linux PC pull GPU drivers and apps automatically before first login.",
    webMirrorNotice:
      "Browsers cannot read your PC's saved Wi-Fi key or probe cross-origin mirrors directly. Shown below is the curated regional mirror chain for your selected Region Profile — real latency & throughput probing runs automatically in the Desktop App.",
    mirrorPoolPreviewBadge: "Regional Mirror Pool",
  },
  bundleExtras: {
    stateAll: "All Selected",
    statePartial: "Customized",
    stateNonePrefix: "Includes",
    stateNoneSuffix: "apps",
    gamingEnvChip: "Gaming Runtime (32-bit Vulkan / GameMode / MangoHud)",
    preservedNotice: "Kept apps also used by another bundle or manual pick: ",
    libraryTitle: "Unified Software Library",
    librarySubtitle:
      "Toggle any app card below or any chip inside a bundle above — selections stay deduplicated and synchronized in real time.",
    nativeSteamTip:
      "Tip: Prefer the verified native 'Steam' (DEB/RPM) card above over Flatpak Steam for seamless GPU driver, GameMode, and controller udev access.",
    manageQueue: "Manage List",
    collapseQueue: "Hide List",
    clearAll: "Clear All",
    sourceNative: "DEB / RPM",
    sourceFlatpak: "FLATPAK",
    categories: {
      all: "Featured & All",
      browser: "Browsers",
      social_office: "Social & Office",
      media: "Media",
      gaming: "Gaming",
      dev_creator: "Dev & Creator",
    },
  },
  flashExtras: {
    readinessTitle: "Pre-Build Readiness Checklist",
    readinessFixAction: "Complete now →",
    readinessPass: "All required settings and output media are ready",
    readinessMsgs: {
      passwordPending: "Linux admin login password is not set yet",
      usbTargetMissing: "Select a target USB flash drive (or switch output mode)",
      outputPathMissing: "Specify a destination file or directory path",
      localIsoMissing: "Choose a local official Linux ISO file",
      localIsoLayoutInvalid: "Local ISO failed UEFI x86_64 layout verification",
      localIsoChecksumMismatch:
        "Local ISO SHA-256 does not match official release",
      togoDiskTooSmall:
        "Linux To Go requires a >= 32 GB USB 3.2 SSD or NVMe Portable SSD",
      togoSpeedTooSlow:
        "Selected USB drive failed the 5.0 MB/s 4K random-write Linux To Go redline",
      localToGoImageMissing:
        "Choose a local Linux To Go golden image (.raw.zst / .img.zst / .raw)",
      localToGoImageInvalidExt:
        "Select a valid .raw.zst, .img.zst, .raw, or .img Linux To Go image",
    },
    armingSafeBadge: "SAFE GUARD",
    armingSafeSummary:
      "Safe Pre-Configured Install: automates account, Wi-Fi, mirrors, drivers & apps, stopping ONLY at disk selection so Windows drives stay protected.",
    armingUnlockBtn: "Unlock Full-Disk Wipe…",
    armingArmedBadge: "FULL WIPE ARMED",
    armingArmedSummary:
      "Adds ERASES ENTIRE DISK boot entry (wipes single-internal-disk PCs unattended; multi-disk PCs fall back to manual disk picker). Auto-login disabled.",
    armingDisarmBtn: "Revert to Safe Mode",
    startFlashArmed: "Create Full-Wipe Boot Media (ERASES DISK)",
    topologyTitle: "Adaptive UEFI Partition Topology Blueprint",
    topologyEsp: "ESP · FAT32 (Signed Secure Boot + gfl/)",
    topologyIso: "ISO9660 OS Payload",
    topologySingle: "Single FAT32 (Signed Secure Boot + ISO + gfl/)",
    topologyCache: "GFLCACHE · FAT32 (Offline Flatpaks & Packages)",
    topologyFree: "Free Space (1-click exFAT restore ready)",
    bundleOfflineTitle:
      "Zero-Wait Offline App & Flatpak Pre-Bundling (GFLCACHE)",
    bundleOfflineDesc:
      "Pre-downloads your selected Flatpaks and direct DEB/RPM installers onto the USB stick so everything installs 100% offline during OS setup — zero download progress bars on first login.",
    bundleOfflineBadge: "T=0s Desktop Ready",
    stages: {
      payload: "Payload",
      download: "ISO & Packages",
      verify: "SHA-256",
      partition: "GPT Layout",
      write: "Write & Sync",
    },
    eventLogToggle: "Telemetry Log",
    nvidiaAffinity:
      "Signed NVIDIA kernel driver loads under Secure Boot on this PC",
    bazziteNvidiaAffinity:
      "Pre-baked NVIDIA Open RTX drivers & Steam ready on first login",
    wireframeBottomDock: "Bottom Taskbar",
    wireframeSideDock: "Side Dock",
    fedoraNvidiaTitle:
      "Fedora KDE + NVIDIA under Secure Boot requires MOK enrollment",
    fedoraNvidiaDetail:
      "Fedora compiles NVIDIA kernel modules locally (akmod-nvidia), so UEFI Secure Boot blocks them until you enroll a local MOK key after first boot (GoForLinux places a 1-click guide on your KDE Desktop). Want pre-built NVIDIA drivers out of the box? Switch to Ubuntu 26.04 LTS or Bazzite NVIDIA RTX.",
    enterpriseWifiPrefix: "Detected 802.1X Enterprise / campus Wi-Fi",
    enterpriseWifiDetail:
      "Enterprise networks (such as eduroam / PEAP / EAP-TLS) use per-student account logins rather than a single router password. Use USB phone tethering, a personal mobile hotspot, or Ethernet during setup, then sign into campus Wi-Fi normally on the Linux desktop.",
    isoCacheHit: "Official ISO cached locally — zero re-download needed",
    isoCachePartial: "Partial download cached — will resume automatically",
    isoCacheClear: "Clear Cache",
    ventoyDetectedTitle: "Detected Ventoy Drive",
    ventoyRescanBtn: "Scan Ventoy Drives",
    ventoyMatchedIso: "Matched ISO on Ventoy stick:",
    ventoyNoIsoFound: "Official ISO not found on this Ventoy drive yet.",
    ventoyCopyIsoLabel:
      "Automatically download / copy verified official ISO onto this Ventoy drive",
    usbEraseModalTitle: "Erase & Flash Selected USB Drive?",
    usbEraseModalBody:
      "All existing files and partitions on this USB drive will be permanently overwritten with your pre-configured GoForLinux UEFI installer (your internal Windows disks are strictly untouched).",
    usbEraseConfirmBtn: "Confirm Erase & Start Flashing",
    cancelBuildBtn: "Cancel",
    cancellingBuildBtn: "Cancelling…",
    rawWriteLockHint: "Writing raw USB sectors — do not unplug",
    openDiskMgmtBtn: "Open Windows Disk Management (diskmgmt.msc)",
    openPowerCfgBtn: "Open Power Options (powercfg.cpl)",
    unallocatedBadgePrefix: "Internal Unallocated:",
    bootHotkeyBadgePrefix: "Boot Menu:",
    antiFormatTitle:
      "Important: Dismiss any Windows 'You need to format the disk' popup!",
    antiFormatBody:
      "Windows Explorer cannot read the Linux ISO 9660 / Btrfs system partition and may ask to format the drive letter. Click Cancel — clicking Format in Windows will erase your newly flashed Linux drive!",
    shiftRestartTip:
      "Windows 11 shortcut: Hold Shift while clicking Restart -> Use a device -> EFI USB Device.",
    cheatSheetTitle: "Offline Reboot & BIOS Cheat-Sheet (Scan or Snap a Photo)",
    cheatSheetSubtitle:
      "100% local offline QR code (zero passwords or Wi-Fi keys included) — scan with your phone camera before rebooting.",
    cheatSheetAccountLabel: "Pre-Configured Admin",
    cheatSheetBootKeyLabel: "UEFI Boot Menu Key",
    cheatSheetEntryLabel: "GRUB Menu Entry",
    cheatSheetDiskTipLabel: "Dual-Boot Disk Step",
    cheatSheetDiskTipSafe: "Confirm target disk / free unallocated space",
    cheatSheetDiskTipWipe: "Unattended single-disk wipe armed",
    webHandoffTitle: "Your Setup Recipe Is Ready — Flash It on Your PC",
    webHandoffBody:
      "Web browsers run in a security sandbox and cannot scan motherboard UEFI state or write raw sectors to a physical USB stick. Carry this zero-secret recipe into the Desktop App (or headless CLI) in one click:",
    webCopyAndDownloadBtn: "Copy Recipe & Download Windows App",
    webCopiedAndDownloading: "Recipe Copied! Starting Download…",
    webMobileCopyLinkBtn: "Copy Recipe Link (Send to Your PC)",
    webMobileCopiedLink: "Link Copied! Send It to Your PC Browser",
    ventoyCoexistHint:
      "Multi-Recipe Coexistence: GoForLinux writes profile-slugged templates (gfl/ventoy/<distro>--<user>.yaml/.ks) and appends them to Ventoy's boot menu so multiple setups share one ISO.",
    ventoyExistingCountPrefix: "Existing auto-install recipes on this ISO:",
    ventoyReplaceLabel:
      "Replace existing auto-install recipes for this ISO instead of adding alongside them",
    ventoyArchiveIsoTip:
      "Copied ISOs are organized cleanly under /ISO/ on your Ventoy drive.",
    webVentoyZipTitle:
      "Linux / macOS / Existing Ventoy USB? Download Ready-to-Unzip Ventoy Bundle (.zip)",
    webVentoyZipBody:
      "Already have a Ventoy USB stick (or running Linux/macOS)? Set your Linux username & password below — your browser hashes the password locally via 5,000-round $6$ SHA-512 crypt (zero server upload) and builds an offline GoForLinux-Ventoy-Bundle.zip.",
    webVentoyUsernamePlaceholder: "Linux username (e.g. alex)",
    webVentoyPasswordPlaceholder:
      "Login password (min 4 chars, hashed locally)",
    webVentoyDownloadBtn: "Build & Download GoForLinux-Ventoy-Bundle.zip",
    webVentoyBuildingBtn: "Hashing ($6$) & Packing ZIP…",
    webVentoyReadyPrefix: "Downloaded:",
    webVentoyUnzipHint:
      "Unzip to the root of your Ventoy USB drive and drop the untouched official ISO into /ISO/ (or root).",
    nativeSteamRecommendedBadge: "Recommended for NTFS & Proton",
    webDownloadGuideNote:
      "After launching the GoForLinux Desktop App, click 'Recipes & Share -> Paste from Clipboard' (or click 'Already Installed? Open App' above) to load your setup instantly.",
    linuxToGo: {
      modeBadge: "Zero Dual-Boot Risk · Plug & Boot Ready Desktop",
      panelTitle: "Linux To Go — Portable SSD Workstation (4 Engineering Iron Laws)",
      panelSubtitle:
        "Run a real, full-speed persistent Linux desktop directly from a USB 3.2 SSD or NVMe Portable SSD — zero internal disk partitioning, zero installer wait, and zero host Windows EFI modifications.",
      ironLaw1Title: "1. 4K Random Write >= 5.0 MB/s & >= 32 GB Redline",
      ironLaw1Desc:
        "Blocks slow thumb drives (0.05–0.5 MB/s 4K write) that freeze desktops; protects flash lifespan with Btrfs zstd:1 + zram + 64M journald cap.",
      ironLaw2Title: "2. 1-Step .raw.zst Stream & Zero Host EFI Pollution",
      ironLaw2Desc:
        "Streams a pre-installed golden image with pure-Rust GPT relocation and standalone Microsoft-signed /EFI/BOOT/BOOTX64.EFI — never touches internal SSDs or BIOS NVRAM.",
      ironLaw3Title: "3. < 3s First-Boot Auto-Expand & Local App Sideload",
      ironLaw3Desc:
        "Auto-grows rootfs to full 256 GB / 1 TB SSD capacity and imports your account, Wi-Fi, SSH keys, and GFLCACHE offline apps before first login, then wipes GFLSEED.",
      ironLaw4Title: "4. Cross-PC GPU Roaming & Host-Disk Isolation",
      ironLaw4Desc:
        "Universal AMD/Intel/NVIDIA Wayland KMS drivers roam across PCs cleanly while blocking host internal Windows drives from auto-mounting and disabling hibernation.",
      safetyBypassBadge: "PORTABLE SSD OS · NO INTERNAL INSTALLER",
      safetyBypassTitle:
        "Internal Disk Safety Policy Not Applicable in Linux To Go Mode",
      safetyBypassDesc:
        "Interactive Disk Picker vs. Full-Disk Wipe applies only to installer USB sticks. Linux To Go boots directly as a finished OS on your external SSD and never runs an installer against internal drives.",
      imageSourceTitle: "Linux To Go Golden Image (.raw.zst)",
      imageDownload:
        "Auto-download official signed .raw.zst golden image & stream directly",
      imageLocal:
        "Use an already downloaded .raw.zst / .img.zst / .raw golden image",
      browseImage: "Choose Image...",
      compressedBadge: "Download",
      expandedBadge: "Auto-Expands to Full SSD",
      capacityBlockedBadge: "< 32 GB BLOCKED",
      capacityBlockedDesc:
        "Too small for Linux To Go (minimum 32 GB; 128 GB – 1 TB USB 3.2 SSD / NVMe PSSD recommended).",
      benchBtn: "Run 1s 4K Random-Write SSD Test",
      benchRetestBtn: "Re-Test 4K Speed",
      benchRunning: "Benchmarking 4K IOPS…",
      benchPassBadge: "SSD QUALIFIED (>= 5.0 MB/s)",
      benchFailBadge: "SLOW FLASH BLOCKED (< 5.0 MB/s)",
      benchFailExplain:
        "Ordinary USB thumb drives stall at 0.05–0.5 MB/s in 4K random writes, causing multi-second UI freezes and rapid NAND wear under a live OS. Use a USB 3.2 SSD Flash Drive or NVMe Portable SSD (>= 5.0 MB/s), or switch to Bootable UEFI Installer USB.",
      switchToInstallerBtn: "Switch to UEFI Installer USB",
      topologyTitle: "Linux To Go Portable SSD GPT Blueprint",
      topologyEfi: "ESP · BOOTX64.EFI",
      topologyRoot: "Btrfs zstd:1 Rootfs (Auto-Expands)",
      topologySeed: "GFLSEED (<3s Wipe)",
      startToGoBtn: "Stream Linux To Go Portable SSD",
      eraseModalTitle: "Erase & Stream Linux To Go Portable SSD?",
      eraseModalBody:
        "All existing partitions and files on this portable USB SSD will be permanently overwritten with your pre-installed GoForLinux workstation (your PC's internal Windows/macOS drives and BIOS NVRAM remain 100% untouched).",
    },
    webOsDownload: {
      targetOsLabel: "Host OS:",
      primaryBtn: {
        windows: "Copy Recipe & Download for Windows (.exe)",
        macos: "Copy Recipe & Download for macOS (.dmg)",
        linux: "Copy Recipe & Download for Linux (.deb)",
      },
      topBarBtn: {
        windows: "Copy & Get Windows App",
        macos: "Copy & Get macOS .dmg",
        linux: "Copy & Get Linux .deb",
      },
      altFormatsLabel: "Alternate packages:",
      cliBinaryLabel: "Headless CLI:",
      trustTipTitle: {
        windows: "Windows SmartScreen First-Run Tip",
        macos: "macOS Gatekeeper First-Run Tip (Apple Silicon)",
        linux: "Linux Package Install Tip (.deb / .rpm)",
      },
      trustTipBody: {
        windows:
          "If Windows Defender SmartScreen shows 'Windows protected your PC', click 'More info' -> 'Run anyway'. USB flashing requests Administrator elevation only when writing physical sectors.",
        macos:
          "Open GoForLinux-macos-arm64.dmg and drag GoForLinux to Applications. If macOS Gatekeeper blocks the unsigned open-source build, run: xattr -cr /Applications/GoForLinux.app",
        linux:
          "Install on Ubuntu/Debian via: sudo apt install ./GoForLinux-linux-amd64.deb (or on Fedora via: sudo dnf install ./GoForLinux-linux-x86_64.rpm).",
      },
    },
    oemQr: {
      brandPickerLabel: "Target PC Brand (Updates Boot Keys, VMD Tip & QR Live):",
      biosSetupKeyLabel: "BIOS Setup Key",
      vmdTipLabel: "NVMe / Intel VMD & Secure Boot Guide",
    },
    ventoyManager: {
      title: "Manage Existing Recipes on Ventoy Drive",
      refreshBtn: "Refresh",
      empty:
        "No GoForLinux auto-install recipes registered in ventoy/ventoy.json on this drive yet.",
      isoPresentBadge: "ISO OK",
      isoMissingBadge: "ISO Missing",
      removeBtn: "Remove",
    },
    cacheDrawer: {
      title: "Local Cache (ISO / To-Go Images & GFLCACHE Offline Packages)",
      isoSection: "Cached System Images",
      isoEmpty: "No cached ISO or Linux To Go images on disk.",
      offlineSection: "GFLCACHE Offline Packages & Flatpak OSTree",
      offlineSummary: "direct packages · Flatpak OSTree objects",
      offlineEmpty: "No cached offline packages on disk.",
      clearOfflineBtn: "Clear GFLCACHE",
      clearingBtn: "Clearing…",
    },
  },
  previewExtras: {
    unsetPasswordBanner:
      "Admin password not entered yet — preview shows a <PASSWORD_NOT_SET_YET> placeholder hash until you set your password in Account & Region.",
  },
  recipes: {
    button: "Recipes & Share",
    galleryTitle: "1-Click Starter Recipes (Customizable)",
    gallerySubtitle:
      "Pick a ready-made persona build to pre-select distro, desktop optimizations, and apps — then tweak anything below.",
    bannerPrefix: "Recipe:",
    bannerMeta: "Safe Mode enforced · Account, password & Wi-Fi remain local",
    bannerAppsSuffix: "apps",
    bannerDismiss: "Dismiss",
    modalTitle: "Setup Recipes — Share or Import Pre-Configured Builds",
    modalSubtitle:
      "Recipes share only your Linux distro, region, desktop tweaks, and app list. Account names, passwords, Wi-Fi keys, proxies, and disk-wipe settings are stripped automatically.",
    zeroSecretsBadge: "Zero Secrets · Safe Mode Enforced",
    tabExport: "Share Current Setup",
    tabImport: "Import Recipe",
    nameLabel: "Recipe Name (optional)",
    namePlaceholder: "e.g. Creator & Steam Workstation",
    descLabel: "Short Note (optional)",
    descPlaceholder:
      "e.g. Ubuntu 26.04 LTS with NVIDIA, Pinyin & Flathub essentials",
    shareCodeLabel: "Compact Share Link / Code (#r=)",
    copyShareLink: "Copy #r= Share Link",
    copiedShareLink: "Copied to Clipboard!",
    downloadJson: "Download .gfl.json",
    copyJson: "Copy JSON",
    copiedJson: "JSON Copied!",
    uploadFileBtn: "Open .gfl.json File...",
    pasteClipboardBtn: "Paste from Clipboard",
    clipboardEmptyError: "No #r= link or .gfl.json recipe found in clipboard.",
    importInputLabel:
      "Or paste a #r=... share link, URL, or .gfl.json content",
    importPlaceholder:
      'Paste #r=eyJzY2hlbWFfdmVyc2lvbiI6MS... or { "schema_version": 1, ... }',
    applyBtn: "Validate & Apply Recipe",
    applying: "Validating...",
    importSuccess:
      "Recipe applied! Safe Mode is enforced; review your local account & network details whenever ready.",
    jumpToPasswordBtn: "Set Admin Password Now →",
    clipboardDetectedPrefix: "Detected recipe in clipboard:",
    clipboardImportBtn: "Apply Clipboard Recipe",
    copyRawCode: "Copy #r= Token",
    copiedRawCode: "Token Copied!",
    copyDeepLink: "Copy App Link (goforlinux://)",
    copiedDeepLink: "App Link Copied!",
    copyCliCmd: "Copy CLI Command",
    copiedCliCmd: "CLI Copied!",
    webHubBadge: "Online Recipe Workshop",
    webHubSubtitle:
      "Customize your Linux distro & apps online (zero secrets), then copy & download the Desktop App or export .gfl.json.",
    openInDesktopBtn: "Already Installed? Open App",
    downloadWindowsBtn: "Copy Recipe & Download Windows App",
    close: "Close",
  },
  preflight: {
    step1Title: "Host Hardware Readiness Scan",
    step4Title: "Host Dual-Boot & Firmware Advisories",
    step4Subtitle:
      "Detected on this PC — review these items if you plan to install or dual-boot Linux on this machine.",
    firmwareUefi: "UEFI Firmware",
    firmwareLegacy: "Legacy BIOS",
    firmwareUnknown: "Firmware Unknown",
    secureBootOn: "Secure Boot: ON",
    secureBootOff: "Secure Boot: OFF",
    wifiReady: "Wi-Fi Driver Ready",
    allClear: "No dual-boot or firmware blockers detected on this host.",
    severity: {
      info: "Tip",
      warning: "Action Advised",
      blocker: "Blocker",
    },
    switchToPrefix: "Switch to",
    advisoryCopy: {
      legacy_bios_detected: {
        title: "Legacy BIOS Mode Detected (Non-UEFI)",
        detail:
          "Direct UEFI USB sticks require UEFI boot mode. Switch your motherboard firmware to UEFI mode, or choose the Ventoy Auto-Install Bundle output mode for Legacy BIOS PCs.",
      },
      intel_rst_vmd_active: {
        title: "Intel RST / VMD Storage Controller Is Active",
        detail:
          "Linux installers cannot see NVMe SSDs hidden behind Intel RST/VMD RAID mode. Switch SATA/NVMe mode to AHCI (or disable VMD) in BIOS after setting Windows safeboot so both OSes boot cleanly.",
      },
      nvidia_secure_boot: {
        title: "NVIDIA GPU + UEFI Secure Boot Enabled",
        detail:
          "Ubuntu 26.04 LTS ships Canonical-signed NVIDIA kernel modules that load out-of-the-box under Secure Boot, and Bazzite NVIDIA RTX pre-bakes NVIDIA Open drivers. Fedora KDE skips unsigned NVIDIA modules while Secure Boot is on unless you enroll a MOK key.",
      },
      fast_startup_enabled: {
        title: "Windows Fast Startup (Hybrid Hibernation) Is Enabled",
        detail:
          "Before dual-booting alongside Windows, disable Fast Startup in Control Panel -> Power Options -> 'Choose what the power buttons do' (or hold Shift while clicking Shut down) so Windows unlocks shared NTFS partitions and Wi-Fi/Bluetooth firmware.",
      },
      bit_locker_enabled: {
        title: "BitLocker Drive Encryption Is Active on C:",
        detail:
          "Save your 48-digit BitLocker recovery key to your Microsoft account or a separate note before resizing Windows partitions or changing UEFI boot order.",
      },
      unsupported_wifi_chipset: {
        title: "Wi-Fi Adapter May Need USB Tethering or Ethernet During Setup",
        detail:
          "One or more detected wireless chipsets lack an in-tree Linux kernel driver. Keep USB phone tethering or an Ethernet cable handy during first boot so extra drivers and apps can download.",
      },
      low_unallocated_disk_space: {
        title: "Less Than 25 GiB of Unallocated Space on Internal Disks",
        detail:
          "If dual-booting on this PC, open Windows Disk Management (diskmgmt.msc), right-click C: or D:, and 'Shrink Volume' by 50–80 GiB. IMPORTANT: Leave the freed black bar as 'Unallocated' — do NOT click 'New Simple Volume' or format it! (Never resize BitLocker drives from outside Windows.)",
      },
      low_system_ram: {
        title: "Less Than 4 GiB System RAM Detected on This Host",
        detail:
          "Modern GNOME/KDE desktops and live installers recommend at least 4–8 GiB RAM. Enable zram swap (automatic in Linux To Go) and avoid running heavy browser tabs during OS installation.",
      },
      apple_silicon_target_pc_note: {
        title: "Apple Silicon Mac Host — Building Media for x86_64 Target PCs",
        detail:
          "You are running GoForLinux on an Apple Silicon (ARM64) Mac. Flashed UEFI USB sticks and Linux To Go portable SSDs boot standard x86_64 PCs and Intel Macs (Apple M-series Macs do not boot x86_64 UEFI media natively).",
      },
    },
  },
  usbRestore: {
    button: "Restore Full Capacity",
    restoring: "Restoring USB...",
    modalTitle: "Restore USB Drive to Full Capacity?",
    modalBody:
      "All Linux boot/ISO partitions on the selected USB stick will be erased and reformatted into a single full-capacity drive (exFAT for >32 GiB drives, FAT32 for <=32 GiB) for normal everyday use.",
    labelInput: "Volume Label (A–Z, 0–9, _, - · max 11)",
    confirmBtn: "Erase & Restore Full Capacity",
    cancelBtn: "Cancel",
    successTitle: "USB Drive Restored to Full Capacity",
  },
  step1: {
    title: "Choose Your Linux System & Desktop Experience",
    subtitle:
      "Official Microsoft-signed UEFI Secure Boot loaders are preserved byte-for-byte. Every choice you make here is pre-configured automatically.",
    isoSize: "Official ISO",
    arch: "Arch",
    experienceTitle: "Out-of-the-Box Desktop Experience",
    windowsLike: "Familiar bottom taskbar & minimize-on-click",
    windowsLikeDesc:
      "Configures Ubuntu Dock like Windows 11 (Fedora KDE & Bazzite KDE already use this layout natively).",
    autoGpu: "Auto-detect & install NVIDIA / AMD graphics drivers",
    autoGpuDesc:
      "Detects GPUs on the target PC via lspci and skips unsigned drivers safely if Secure Boot blocks them.",
    codecs: "Play MP4 / H.264 / HEVC videos & music out of the box",
    codecsDesc:
      "Installs multimedia codecs without getting stuck on interactive font EULA prompts.",
    gamingReady: "PC Gaming Ready (32-bit Vulkan, GameMode, MangoHud)",
    gamingReadyDesc:
      "Prepares everything Steam Proton needs to run Windows games smoothly.",
    cjkFonts: "Crisp CJK fonts (Noto Sans / Serif CJK)",
    cjkFontsDesc:
      "Prevents tofu boxes and blurry glyphs when browsing Chinese, Japanese, or Korean content.",
    devToolchain:
      "Developer Toolchain & CLI (Git, C/C++, CMake, Python, ripgrep, JetBrains Mono)",
    devToolchainDesc:
      "Installs essential compilers, terminal tools, and coding fonts (plus TUNA PyPI/Cargo mirrors in CN).",
    containerRuntimeLabel: "Container Engine (Classroom Lab & Dev)",
    containerRuntimes: {
      none: "None — No container daemon pre-installed",
      podman_rootless:
        "Rootless Podman (Recommended — daemonless, Docker-CLI compatible)",
      docker: "Docker Engine + Compose (adds your user to docker group)",
    },
    imeLabel: "Non-Latin Input Method (Wayland-native)",
    imes: {
      none: "None (Latin / European keyboards)",
      pinyin: "Simplified Chinese — Pinyin (IBus / Fcitx 5)",
      mozc: "Japanese — Mozc (IBus / Fcitx 5)",
      hangul: "Korean — Hangul (IBus / Fcitx 5)",
    },
    dotfilesLabel: "Read-Only ~/dotfiles Git Clone (Optional · Public HTTPS)",
    dotfilesPlaceholder: "https://github.com/username/dotfiles",
    dotfilesHint:
      "Cloned unprivileged to ~/dotfiles with Git hooks, submodules, and LFS smudge disabled — zero automatic script execution.",
    dotfilesInvalid:
      "Enter a public HTTPS Git repository URL without credentials, query parameters, or fragments (e.g. https://github.com/user/dotfiles)",
    pendingDotfilesTitle:
      "Imported recipe suggests a public ~/dotfiles repository",
    pendingDotfilesDetail:
      "For security, external dotfiles repositories are unchecked by default. Check below only if you trust this repository (cloned read-only with Git hooks disabled):",
    pendingDotfilesAllow: "Also clone this repository into ~/dotfiles",
  },
  step2: {
    title: "Your Linux Account, Language & Network",
    subtitle:
      "Your password is hashed locally using salted SHA-512 crypt ($6$) before touching any config file. Plain-text passwords are never saved.",
    accountCard: "Primary Administrator Account",
    displayName: "Full Name",
    username: "Linux Username",
    password: "Login Password (min 4 chars)",
    hostname: "Computer Name (Hostname)",
    autoLogin: "Log in automatically on startup (disabled in Full-Wipe mode)",
    localeCard: "Language, Timezone & Keyboard",
    locale: "System Language",
    timezone: "Timezone (IANA)",
    keyboard: "Keyboard Layout (XKB)",
    keyboardVariant: "Variant (optional, e.g. nodeadkeys, intl)",
    wifiCard: "Pre-Seed Wi-Fi Auto-Connect (Optional)",
    wifiDesc:
      "Connects automatically during installation and first boot so apps and drivers finish before you even reach the desktop.",
    importWifi: "Import Windows Wi-Fi",
    importingWifi: "Reading WLAN...",
    noActiveWifi: "No active Wi-Fi connection detected on this machine.",
    clearWifi: "Clear Wi-Fi",
    ssid: "Wi-Fi Network Name (SSID)",
    wifiSecurity: "Security",
    wifiSecOptions: {
      wpa_psk: "WPA2 / WPA3 Transition",
      wpa3_sae: "WPA3-Personal (SAE / 6 GHz)",
      open: "Open (No Password)",
    },
    wifiPsk: "Wi-Fi Password",
    wifiHidden: "Hidden network (non-broadcast SSID)",
    wifiUsbNote:
      "Security notice: When Wi-Fi is pre-seeded, the passphrase is stored inside the USB installer config (0600 on Linux). Wipe or keep your USB stick private.",
    mirrorCard: "Concurrent Mirror Speed Test & Proxy",
    mirrorDesc:
      "Concurrently probes ISO, system package, RPM Fusion, and Flathub mirrors with automatic official fallback.",
    runSpeedtest: "Probe Fastest Mirrors",
    testingMirrors: "Probing...",
    fastestMirror: "Fastest",
    officialFallback: "Official fallback",
    poolIso: "ISO Image",
    poolPkg: "System Packages",
    poolFlathub: "Flathub",
    poolRpmfusion: "RPM Fusion",
    proxyToggle: "Use manual HTTP / SOCKS5 proxy",
    proxyHttp: "HTTP Proxy URL (e.g. http://192.168.1.2:7890)",
    proxyHttps: "HTTPS Proxy URL (optional, defaults to HTTP proxy)",
    noProxy: "Bypass proxy for (comma-separated hosts)",
    validation: {
      displayName: "Enter 1–64 characters without :, \", \\, $, or `",
      usernameFormat:
        "Lowercase letters, digits, `_` or `-` only (must start with a-z or `_`, max 32)",
      usernameReserved: "Reserved system account name: ",
      passwordShort: "Password must be at least 4 characters",
      hostname:
        "RFC 1123 hostname labels (letters, digits, `-`; cannot start or end with `-`)",
      timezone:
        "Enter a valid IANA timezone (e.g. Europe/Berlin, Asia/Shanghai, UTC)",
      keyboardVariant: "Letters, digits, `_` or `-` only (max 32)",
      wifiSsid: "Wi-Fi SSID must be 1–32 UTF-8 bytes without control characters",
      wifiPsk: "WPA/WPA3 passphrase must be 8–63 UTF-8 bytes or 64 hex digits",
      proxyEmpty: "Provide at least an HTTP or HTTPS/SOCKS5 proxy URL",
      proxyInvalidUrl:
        "Invalid proxy URL (expected http/https/socks5://host:port): ",
      noProxyInvalid: "Comma-separated hosts only (no spaces or quotes)",
    },
  },
  step3: {
    title: "Apps & Scenario Bundles — Ready Before First Login",
    subtitle:
      "Click a bundle to check all its apps or uncheck individual items right inside the bundle. When GFLCACHE offline pre-bundling is enabled, Flatpaks and installers are pre-loaded onto the USB for zero-network installation.",
    presetsTitle: "One-Click Scenario Bundles (Customizable)",
    curatedTitle: "Verified Native Packages",
    flathubTitle: "Search 2,500+ Apps on Flathub",
    searchPlaceholder:
      "Search apps (e.g. Firefox, Telegram, Krita, Spotify, OBS)...",
    searching: "Searching...",
    selectedTitle: "Selected Pre-Install Queue",
    noAppsSelected: "Clean minimal desktop — no extra third-party apps selected.",
    verified: "Verified",
  },
  step4: {
    title: "Disk Safety Policy & Boot Media Creation",
    subtitle:
      "Default Safe Mode automates everything except choosing which disk to install to — or pick Linux To Go to run a full workstation OS directly from a portable USB SSD without touching internal drives.",
    safetyTitle: "Target PC Disk Safety Policy",
    safeModeTitle: "Safe Pre-Configured Install (Recommended)",
    safeModeDesc:
      "Automates language, account, Wi-Fi, mirrors, drivers, and apps — stops ONLY at the disk picker so you confirm where Linux goes.",
    wipeModeTitle:
      "Full Unattended Zero-Touch Wipe (Advanced — Erases Entire Disk)",
    wipeModeDesc:
      "Adds a clearly labeled boot entry that wipes a single-disk PC unattended (multi-disk PCs automatically fall back to interactive disk confirmation). Auto-login is disabled.",
    includeLive: "Keep a 'Try Live Desktop (No Changes to PC)' boot menu entry",
    outputTitle: "Output Destination",
    modes: {
      usb_uefi:
        "Bootable UEFI USB Stick (Adaptive FAT32 / Dual ESP + ISO 9660)",
      linux_to_go:
        "Linux To Go (Portable SSD Workstation)",
      virtual_usb_image: "Virtual UEFI Disk Image (.img for QEMU / dd)",
      vm_seed: "Tiny VM Seed ISO (CIDATA / OEMDRV, ~1 MiB)",
      ventoy_bundle: "Ventoy Auto-Install Bundle (Legacy BIOS Fallback)",
    },
    isoSourceTitle: "Official Linux ISO Source",
    isoDownload: "Auto-download from fastest mirror & verify official SHA-256",
    isoLocal: "Use an already downloaded official ISO file",
    browseIso: "Choose ISO...",
    inspectIso: "Verify SHA-256",
    inspectingIso: "Checking...",
    layoutReady: "Ready (UEFI x64 · Adaptive FAT32 / Dual-Partition)",
    layoutSingleFat32: "Single-Partition UEFI FAT32 (< 4 GiB)",
    layoutDualEsp: "Adaptive Dual-Partition (FAT32 ESP + ISO 9660 >= 4 GiB)",
    shaVerified: "Official SHA-256 matched",
    shaMismatch: "SHA-256 does NOT match official release!",
    skipChecksumLabel:
      "Allow custom / modified ISO (skip official SHA-256 check)",
    usbPickerTitle: "Target USB Flash Drive",
    refreshUsb: "Refresh",
    fixedUsbBadge: "Fixed USB SSD/HDD",
    includeFixedUsb: "Show external USB SSDs / HDDs (use caution!)",
    noUsbFound:
      "No removable USB drives detected. Insert a USB drive (or enable 'Show external USB SSDs' below for Portable NVMe SSDs).",
    outputPathLabel: "Destination File / Folder Path",
    browseOutput: "Browse...",
    idleHint:
      "Volume: GOFORLINUX · Microsoft-signed Secure Boot shim/GRUB intact",
    startFlash: "Create Pre-Configured Boot Media",
    building: "Building Boot Media...",
    wipeModalTitle: "Enable Full Unattended Disk-Wipe Entry?",
    wipeModalBody:
      "When you boot a single-internal-disk PC from this USB and choose the 'ERASES ENTIRE DISK' menu entry, the installer will wipe that internal drive without further prompts (multi-disk PCs automatically pause at interactive disk confirmation to protect secondary drives). Type WIPE below to confirm.",
    wipeConfirmPlaceholder: "Type WIPE to confirm",
    cancel: "Cancel",
    confirmWipe: "Arm Full-Wipe Mode",
    doneTitle: "Your GoForLinux Boot Media Is Ready!",
    nextBootGuide:
      "Plug the USB stick into your target PC, press the UEFI Boot Menu key at power-on (F12 on Dell/Lenovo, F11 on MSI/ASRock, F8/Esc on ASUS, F9 on HP), and select 'GoForLinux: Safe Preconfigured Install'.",
    nextToGoGuide:
      "Plug your Linux To Go Portable SSD into a USB 3.2 (10Gbps/20Gbps) or Thunderbolt port, press the UEFI Boot Menu key at power-on, and pick your USB SSD. On first boot (< 3s), GoForLinux auto-expands the Btrfs rootfs to full SSD capacity, imports your account/Wi-Fi/SSH/offline apps, and wipes GFLSEED — without ever touching internal Windows drives or motherboard NVRAM.",
    nextFileGuide: {
      virtual_usb_image:
        "Attach this raw UEFI GPT disk image (.img) to a QEMU/KVM OVMF virtual machine (with a separate blank virtual target disk) or write it directly to a USB stick via dd.",
      vm_seed:
        "Mount this seed ISO (CIDATA / OEMDRV) as a secondary CD-ROM drive alongside the official Linux installer ISO in VMware, VirtualBox, Proxmox, or QEMU/KVM.",
      ventoy_bundle:
        "Copy the generated Ventoy folder contents (including ventoy/ventoy.json and gfl/) onto the main data partition of your Ventoy USB drive alongside the official Linux ISO.",
    },
    phases: {
      generatingPayload: "Rendering unattended manifest",
      resolvingChecksum: "Fetching official SHA-256 checksum",
      downloadingIso: "Downloading official image from",
      downloadingOfflinePackages: "Pre-bundling offline apps & Flatpaks",
      mirrorSwitched: "Switched mirror",
      verifyingChecksum: "Verifying image SHA-256 integrity",
      checksumVerified: "Official SHA-256 verified",
      formattingUsb: "Formatting UEFI GPT on",
      writingFiles: "Writing",
    },
  },
  preview: {
    title: "Generated Unattended Manifest & GRUB Menu Preview",
    subtitle:
      "Secrets are hashed ($6$), shell values are single-quoted, and official Secure Boot binaries remain untouched.",
    tabManifest: "Unattended Manifest",
    tabGrub: "UEFI GRUB Menu (grub.cfg)",
    tabFiles: "Overlay File Tree",
    rendering: "Rendering preview...",
    close: "Close Preview",
  },
};

export type Dictionary = typeof en;
