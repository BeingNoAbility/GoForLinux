export const en = {
  regionLabel: "Download Mirror Region",
  regions: {
    global: "Global (Default)",
    cn: "Mainland China",
    jp: "Japan (JP)",
    kr: "Korea (KR)",
  },
  nav: {
    next: "Continue",
    previewConfig: "Configs",
  },
  workbench: {
    sections: {
      system: "System & Language",
      apps: "Apps & Offline",
      account: "Account & Network",
      flash: "Review & Create",
    },
    subtitles: {
      tweaksSuffix: "tweaks",
      passwordPending: "Password needed",
      webLocalOnly: "Set locally on PC",
      accountReady: "Account ready",
      mirrorDefault: "Official mirrors",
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
      webGoToExport: "Export & Flash on PC",
      prevSection: "Previous",
      nextSection: "Continue",
      hardwareOk: "Host UEFI Ready",
      hardwareIssues: "advisories",
      webWorkshopSidebarBadge: "Online Recipe Workshop",
      resetPrefsTitle: "Reset local preferences to defaults",
      collapseSidebar: "Collapse sidebar (Ctrl+\\)",
      expandSidebar: "Expand sidebar (Ctrl+\\)",
      openNavMenu: "Open navigation menu",
      closeNavMenu: "Close navigation menu",
    },
  },
  accountExtras: {
    sectionTitle: "Admin Account & Network",
    sectionSubtitle:
      "Create your Linux login, optionally pre-configure Wi-Fi, and adjust download mirrors or proxy settings.",
    webPrivacyNotice:
      "Customize your Linux edition, input method, mirror region, and software list here in the Web Workshop; enter your username, password, and SSH keys in the Desktop App when creating your drive.",
    derivedSummaryLabel: "System Identity",
    passwordHint: "Required for login & sudo elevation (min 4 characters)",
    regionCardTitle: "Download Mirrors & Network Route",
    regionSwitchDesc:
      "Only changes download mirrors and package repositories — never alters your system language, input method, keyboard layout, or selected apps.",
    sshKeysLabel: "SSH Authorized Public Keys (Optional)",
    sshKeysPlaceholder:
      "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAA... user@workstation (one key per line)",
    sshKeysHint:
      "Installed to ~/.ssh/authorized_keys on the target system (excluded when sharing recipes).",
    sshServerToggle:
      "Enable OpenSSH Server (disables password SSH login automatically when keys are set)",
    sshKeyOnlyBadge: "Key-Only Auth Hardened",
    sshKeyInvalid:
      "Enter valid single-line OpenSSH public keys (ssh-ed25519 / ecdsa / ssh-rsa, max 16, no command= options)",
    nonAsciiUsernameAlertTitle:
      "Your Linux login username is automatically set to `linuxuser`",
    nonAsciiUsernameAlertBody:
      "Non-ASCII display names cannot be used as Linux login accounts. At the login screen, enter username `linuxuser` (or click below to customize an English username).",
    nonAsciiUsernameCustomizeBtn: "Customize Linux Username",
    useMirrorsToggle:
      "Use regional acceleration mirrors (auto speedtest & package mirrors)",
    useMirrorsDesc:
      "Turn off to use only official upstream ISO, APT/DNF, Flathub, and PyPI/Cargo/Go servers without third-party mirrors.",
    useMirrorsOffSummary: "Official upstream sources only (mirrors disabled)",
    useMirrorsOffNote:
      "Third-party mirrors are disabled. Downloads, OS package updates, and Flatpaks will pull directly from official upstream servers.",
    githubMirrorTitle: "GitHub Release Mirror Acceleration (Optional · HTTPS)",
    githubMirrorDesc:
      "Accelerates Linux To Go images (.raw.zst / .part00), catalog updates, and release checksums when GitHub is slow or unreachable.",
    githubMirrorPlaceholder: "https://gh-proxy.org",
    githubMirrorDirectPreset: "Direct GitHub (Default)",
    githubMirrorInvalid:
      "Enter a valid HTTPS mirror prefix URL without credentials, query strings, or fragments (e.g. https://gh-proxy.org)",
    githubMirrorTrustBadge:
      "Ed25519 Minisign + SHA-256 strictly verified even via mirror",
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
    readinessFixAction: "Complete now →",
    readinessPass: "All required settings and output media are ready",
    readinessMsgs: {
      displayNamePending: "Set your Linux admin name & password",
      passwordPending: "Linux admin login password is not set yet",
      passwordConfirmPending: "Please confirm your Linux admin password",
      usbTargetMissing: "Select a target USB flash drive (or switch output mode)",
      outputPathMissing: "Specify a destination file or directory path",
      localIsoMissing: "Choose a local official Linux ISO file",
      localIsoLayoutInvalid: "Local ISO failed UEFI x86_64 layout verification",
      localIsoChecksumMismatch:
        "Local ISO SHA-256 does not match official release",
      usbDiskTooSmall:
        "Selected USB drive is too small for this Linux image (use a 16 GB+ USB drive)",
      togoDiskTooSmall:
        "Linux To Go requires a >= 32 GB USB 3.2 SSD or NVMe Portable SSD",
      togoSpeedTooSlow:
        "Selected USB drive failed the 5.0 MB/s 4K random-write Linux To Go redline",
      localToGoImageMissing:
        "Choose a local Linux To Go golden image (.raw.zst / .part00 / .img.zst / .raw)",
      localToGoImageInvalidExt:
        "Select a valid .raw.zst, .raw.zst.part00, .img.zst, .raw, or .img Linux To Go image",
    },
    vmSeedModeNote:
      "VM Seed ISO builds a tiny (~1 MiB) unattended configuration ISO (CIDATA / OEMDRV) for virtual machines. Attach it as a secondary CD-ROM alongside an unmodified official Linux ISO.",
    armingSafeBadge: "SAFE GUARD",
    armingSafeSummary:
      "Safe Pre-Configured Install: configures account, Wi-Fi, mirrors, drivers, and apps automatically, pausing at disk selection for your confirmation.",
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
      "Optional (recommended for 32 GB+ USB drives): pre-downloads your selected Flatpaks and direct DEB/RPM installers onto the USB stick so everything installs 100% offline during OS setup. Keep off for 16 GB USB sticks (apps install online automatically).",
    bundleOfflineBadge: "Optional · 32 GB+ USB",
    stages: {
      payload: "Payload",
      download: "ISO & Packages",
      verify: "SHA-256",
      partition: "GPT Layout",
      write: "Write & Sync",
    },
    eventLogToggle: "Build Log",
    nvidiaAffinity:
      "Signed NVIDIA kernel driver loads under Secure Boot on this PC",
    bazziteNvidiaAffinity:
      "Includes NVIDIA Open RTX drivers & Steam ready on first login",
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
      "All existing partitions and files on the selected USB drive will be erased and replaced with your pre-configured UEFI installer. Back up any needed files on this USB drive first.",
    usbEraseConfirmBtn: "Confirm Erase & Start Flashing",
    cancelBuildBtn: "Cancel",
    cancellingBuildBtn: "Cancelling…",
    rawWriteLockHint: "Writing raw USB sectors — do not unplug",
    openDiskMgmtBtn: "Open Windows Disk Management (diskmgmt.msc)",
    openPowerCfgBtn: "Open Power Options (powercfg.cpl)",
    antiFormatTitle:
      "Important: Dismiss any Windows 'You need to format the disk' popup!",
    antiFormatBody:
      "Windows Explorer cannot read the Linux ISO 9660 / Btrfs system partition and may ask to format the drive letter. Click Cancel — clicking Format in Windows will erase your newly flashed Linux drive!",
    shiftRestartTip:
      "Windows 11 shortcut: Hold Shift while clicking Restart -> Use a device -> EFI USB Device.",
    cheatSheetTitle: "Offline Reboot & BIOS Cheat-Sheet (Scan or Snap a Photo)",
    cheatSheetSubtitle:
      "Scan with your phone camera or snap a quick photo before rebooting so your boot keys and disk steps stay handy in BIOS.",
    cheatSheetAccountLabel: "Pre-Configured Admin",
    cheatSheetBootKeyLabel: "UEFI Boot Menu Key",
    cheatSheetEntryLabel: "GRUB Menu Entry",
    cheatSheetDiskTipLabel: "Dual-Boot Disk Step",
    webHandoffTitle: "Your Setup Recipe Is Ready — Flash It on Your PC",
    webHandoffBody:
      "Choose how you'd like to bring this system and app recipe into the Desktop App or CLI to build your media:",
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
    nativeSteamRecommendedBadge: "Recommended for NTFS & Proton",
    webDownloadGuideNote:
      "After launching the GoForLinux Desktop App, click 'Import Recipe' on the welcome screen or top bar (or click 'Already Installed? Open App' above) to load your setup instantly.",
    linuxToGo: {
      panelTitle: "Linux To Go — Portable SSD Workstation",
      panelSubtitle:
        "Write a complete, persistent Linux desktop directly onto a USB 3.2 SSD or NVMe Portable SSD. Boot on any x86_64 PC from the UEFI Boot Menu with your files, drivers, and apps saved on the external drive.",
      ironLaw1Title: "1. Fast SSD Qualification & Flash Wear Tuning",
      ironLaw1Desc:
        "Requires >= 32 GB capacity and >= 5.0 MB/s 4K random writes for smooth desktop responsiveness, with Btrfs zstd:1 compression and zram swap to reduce flash wear.",
      ironLaw2Title: "2. Direct .raw.zst Streaming & Standalone UEFI Boot",
      ironLaw2Desc:
        "Streams a pre-installed system image, relocates GPT headers to fit your SSD, and boots via the standard /EFI/BOOT/BOOTX64.EFI removable media path.",
      ironLaw3Title: "3. Automatic Full-Disk Expansion & App Import",
      ironLaw3Desc:
        "Expands the root filesystem across your full SSD on first boot, applies your account, Wi-Fi, SSH keys, and GFLCACHE offline packages, then cleans up the temporary seed partition.",
      ironLaw4Title: "4. Cross-PC Graphics Roaming & Disk Isolation",
      ironLaw4Desc:
        "Ships universal AMD, Intel, and NVIDIA Wayland KMS drivers for plug-and-play roaming across PCs, leaves internal host drives unmounted by default, and disables hibernation.",
      safetyBypassBadge: "PORTABLE SSD OS · DIRECT DESKTOP BOOT",
      safetyBypassTitle:
        "Internal Disk Install Policy Does Not Apply to Linux To Go",
      safetyBypassDesc:
        "Disk Picker vs. Full-Disk Wipe applies only to installer USB sticks. Linux To Go is already a complete OS on your portable SSD and boots straight into the desktop.",
      imageSourceTitle: "Linux To Go System Image (.raw.zst)",
      imageDownload:
        "Auto-download official .raw.zst system image & stream directly",
      imageLocal:
        "Use a local .raw.zst / .raw.zst.part00 / .img.zst / .raw system image (split parts stream directly without manual merging)",
      browseImage: "Choose Image...",
      inspectImage: "Verify Image",
      inspectingImage: "Checking...",
      multipartBadge: "parts · zero-merge stream",
      layoutValid: "Valid GPT + UEFI ESP + Rootfs",
      githubMirrorLabel: "GitHub Download Route:",
      githubMirrorDirect: "Direct GitHub",
      configureGithubMirrorBtn: "Configure Mirror",
      compressedBadge: "Download",
      expandedBadge: "Auto-Expands to Full SSD",
      capacityBlockedBadge: "< 32 GB MINIMUM",
      capacityBlockedDesc:
        "Requires at least 32 GB (128 GB – 1 TB USB 3.2 SSD or NVMe Portable SSD recommended).",
      benchBtn: "Run 1s 4K Random-Write SSD Check",
      benchRetestBtn: "Re-Test 4K Speed",
      benchRunning: "Measuring 4K Write Speed…",
      benchPassBadge: "SSD QUALIFIED (>= 5.0 MB/s)",
      benchFailBadge: "BELOW 5.0 MB/s THRESHOLD",
      benchFailExplain:
        "Standard USB thumb drives typically average 0.05–0.5 MB/s in 4K random writes, which causes desktop freezes and heavy flash wear under a full OS. Use a USB 3.2 SSD flash drive or NVMe Portable SSD (>= 5.0 MB/s), or switch to a Bootable UEFI Installer USB.",
      switchToInstallerBtn: "Switch to UEFI Installer USB",
      topologyTitle: "Linux To Go Portable SSD Partition Layout",
      topologyEfi: "ESP · BOOTX64.EFI",
      topologyRoot: "Btrfs zstd:1 Rootfs (Auto-Expands)",
      topologySeed: "GFLSEED (First-Boot Seed)",
      startToGoBtn: "Create Linux To Go Portable SSD",
      eraseModalTitle: "Erase & Create Linux To Go Portable SSD?",
      eraseModalBody:
        "All existing partitions and files on the selected portable USB SSD will be erased and replaced with your Linux To Go workstation. Back up any needed files on this drive first.",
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
      offlineDirectUnit: "direct packages",
      offlineOstreeUnit: "Flatpak OSTree objects",
      offlineEmpty: "No cached offline packages on disk.",
      clearOfflineBtn: "Clear GFLCACHE",
      clearingBtn: "Clearing…",
    },
  },
  previewExtras: {
    unsetPasswordBanner:
      "Admin password not entered yet — preview shows a <PASSWORD_NOT_SET_YET> placeholder hash until you set your password in Account & Network.",
  },
  recipes: {
    button: "Recipes",
    galleryTitle: "1-Click Starter Recipes (Customizable)",
    gallerySubtitle:
      "Pick a ready-made persona build to pre-select distro, desktop optimizations, and apps — then tweak anything below.",
    bannerAppsSuffix: "apps",
    bannerDismiss: "Dismiss",
    modalTitle: "Setup Recipes — Share or Import Pre-Configured Builds",
    modalSubtitle:
      "Recipes include your selected Linux edition, region, desktop tweaks, and app list (excluding personal account names, passwords, and network credentials) for easy sharing.",
    zeroSecretsBadge: "Distro & App Config",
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
    copyRawCode: "Copy #r= Token",
    copiedRawCode: "Token Copied!",
    copyDeepLink: "Copy App Link (goforlinux://)",
    copiedDeepLink: "App Link Copied!",
    copyCliCmd: "Copy CLI Command",
    copiedCliCmd: "CLI Copied!",
    webHubBadge: "Online Recipe Workshop",
    webHubSubtitle:
      "Customize your Linux edition, desktop preferences, and apps online, then open in the Desktop App or export .gfl.json.",
    openInDesktopBtn: "Already Installed? Open App",
    close: "Close",
  },
  preflight: {
    firmwareUefi: "UEFI Firmware",
    firmwareLegacy: "Legacy BIOS",
    firmwareUnknown: "Firmware Unknown",
    secureBootOn: "Secure Boot: ON",
    secureBootOff: "Secure Boot: OFF",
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
    atomicPrebakedBadge: "Built into Bazzite",
    devToolchain:
      "Developer Toolchain & CLI (Git, C/C++, CMake, Python, ripgrep, JetBrains Mono)",
    devToolchainDesc:
      "Installs essential compilers, terminal tools, and coding fonts (plus TUNA PyPI/Cargo mirrors in CN).",
    atomicDevToolchainDesc:
      "Bazzite uses an immutable base image (install compilers via Homebrew/Distrobox/ujust); enabling this still applies China PyPI/Cargo/Go mirrors when mirrors are enabled in CN.",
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
    dotfilesLabel: "Clone Public ~/dotfiles Repository (Optional · HTTPS)",
    dotfilesPlaceholder: "https://github.com/username/dotfiles",
    dotfilesHint:
      "Cloned as your regular user into ~/dotfiles on first boot without running repository scripts automatically.",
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
      "Configure your administrator account, language, and network settings (your password is stored as a standard salted SHA-512 hash).",
    accountCard: "Primary Administrator Account",
    displayName: "Full Name",
    username: "Linux Username",
    password: "Login Password (min 4 chars)",
    passwordConfirm: "Confirm Password",
    hostname: "Computer Name (Hostname)",
    autoLogin: "Log in automatically on startup (disabled in Full-Wipe mode)",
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
    wifiLocationPermissionRequired:
      "Windows 11 blocked Wi-Fi reading because Location Services are off. Enable Settings -> Privacy & security -> Location -> Let desktop apps access your location, or type your SSID and password manually.",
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
    proxyHttp: "HTTP Proxy URL (e.g. http://127.0.0.1:7890)",
    proxyHttps: "HTTPS Proxy URL (optional, defaults to HTTP proxy)",
    proxyApplyToTargetToggle: "Also write this proxy into the target Linux OS",
    proxyHostOnlyNotice:
      "This local loopback proxy is used only on this PC to accelerate image & offline cache downloads and will NOT be written into the target Linux OS.",
    proxyLanScopeNotice:
      "Used on this PC for downloads by default. Enable the toggle above to also configure this LAN proxy in the target Linux OS (automatically falls back to direct internet when roaming).",
    proxyDefaultScopeHint:
      "By default, manual proxies apply only to downloads on this PC and are not written into the target Linux OS.",
    proxyScopeHostOnlyShort: "This PC only",
    proxyScopeBothShort: "This PC + Linux",
    proxySummaryPrefix: "Proxy: ",
    noProxy: "Bypass proxy for (comma-separated hosts)",
    noProxyHintHostOnly: "Applies to downloads on this PC only.",
    noProxyHintBoth: "Applies to both downloads on this PC and the target Linux OS.",
    validation: {
      displayName: "Enter 1–64 characters without :, \", \\, $, or `",
      usernameFormat:
        "Lowercase letters, digits, `_` or `-` only (must start with a-z or `_`, max 32)",
      usernameReserved: "Reserved system account name: ",
      passwordShort: "Password must be at least 4 characters",
      passwordMismatch: "Passwords do not match",
      hostname:
        "Use letters, digits, and `-` only (cannot start or end with `-`)",
      timezone:
        "Enter a valid IANA timezone (e.g. Europe/Berlin, Asia/Shanghai, UTC)",
      keyboardVariant: "Letters, digits, `_` or `-` only (max 32)",
      wifiSsid: "Wi-Fi SSID must be 1–32 UTF-8 bytes without control characters",
      wifiPsk: "WPA/WPA3 passphrase must be 8–63 UTF-8 bytes or 64 hex digits",
      proxyEmpty: "Provide at least an HTTP or HTTPS/SOCKS5 proxy URL",
      proxyInvalidUrl:
        "Invalid proxy URL (expected http/https/socks5://host:port): ",
      proxyApplyTargetHostOnly:
        "Host loopback or link-local proxy addresses cannot be written to the target Linux OS — keep them for this PC only.",
      noProxyInvalid: "Comma-separated hosts only (no spaces or quotes)",
    },
  },
  step3: {
    title: "Apps & Scenario Bundles — Ready Before First Login",
    subtitle:
      "Click a bundle to check all its apps or uncheck individual items right inside the bundle. When GFLCACHE offline pre-bundling is enabled, Flatpaks and installers are pre-loaded onto the USB for zero-network installation.",
    presetsTitle: "One-Click Scenario Bundles (Customizable)",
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
    safeModeTitle: "Safe Pre-Configured Install (Recommended)",
    wipeModeTitle:
      "Full Unattended Zero-Touch Wipe (Advanced — Erases Entire Disk)",
    includeLive: "Keep a 'Try Live Desktop (No Changes to PC)' boot menu entry",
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
      "Plug your Linux To Go Portable SSD into a USB 3.2 (10Gbps/20Gbps) or Thunderbolt port, press the UEFI Boot Menu key at power-on, and select your USB SSD. First boot automatically expands the system partition across your full SSD and imports your account, Wi-Fi, SSH keys, and bundled apps.",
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
  studio: {
    webSteps: {
      system: "Distro & Region",
      apps: "Software",
      flash: "Share & Handoff",
    },
    webRegionLabel: "Region & Mirrors",
    webRecipeQrTitle: "Scan Recipe QR Code",
    webRecipeQrSubtitle:
      "Zero secrets embedded — scan on another device or open directly in the GoForLinux Desktop App.",
    webRecipeQrTooLarge:
      "This recipe includes too many apps to fit in a single QR code. Use Copy Recipe Link or Download .gfl.json instead.",
    modeCards: {
      usb_uefi: {
        title: "UEFI USB Installer",
        desc: "Bootable Secure-Boot USB stick for installing Linux alongside Windows or clean.",
      },
      linux_to_go: {
        title: "Linux To Go SSD",
        desc: "Complete portable Linux desktop on a USB 3.2 / NVMe SSD — host PC untouched.",
      },
      ventoy_bundle: {
        title: "Ventoy Multi-ISO",
        desc: "Drop-in unattended profile on an existing Ventoy drive alongside other ISOs.",
      },
      vm_seed: {
        title: "VM Seed ISO",
        desc: "CIDATA / OEMDRV seed ISO for QEMU, VMware, VirtualBox, or Proxmox.",
      },
    },
    devDrawerTitle: "Developer & Advanced Provisioning",
    devDrawerSubtitle:
      "Optional dev toolchain, Podman/Docker container runtime, and sandboxed HTTPS dotfiles.",
    emptySearchTitle: "No apps match your current filter.",
    emptySearchReset: "Clear search & filter",
    badges: {
      deb: "DEB",
      rpm: "RPM",
      flatpak: "Flatpak",
      pre_baked: "Included",
      native: "Native",
    },
    resetModalTitle: "Reset Saved Preferences?",
    resetModalBody:
      "This restores the default distro, region, software selection, and unsaved local form settings. Your downloaded ISO cache will not be deleted.",
    resetModalConfirm: "Reset Preferences",
    errorBoundaryTitle: "Something went wrong in the workbench",
    errorBoundaryReload: "Reset View & Recover",
  },
  v05: {
    navAriaLabel: "Setup steps",
    wipeBadge: "Full Wipe",
    toGoBadge: "Portable SSD",
    webBadge: "Web Studio",
    arch64Label: "64-bit PC",
    toolsBtn: "Disk & Cache Tools",
    clipboardBanner: {
      detected: "Found a GoForLinux recipe in your clipboard:",
    },
    preflightModal: {
      title: "This PC Hardware & Firmware Check",
      firmwareLabel: "Firmware",
      memoryLabel: "Memory",
      bootMenuLabel: "Boot Menu Key",
      unallocatedLabel: "Unallocated Internal Space",
      refreshBtn: "Re-check This PC",
      refreshingBtn: "Checking…",
      closeBtn: "Close",
    },
    modes: {
      primaryTitle: "Choose how you want to use Linux",
      primarySubtitle:
        "Pick your main goal first — GoForLinux adapts safety checks, image format, and disk guidance automatically.",
      advancedTitle: "Advanced Media Modes (Beta)",
      advancedSummary: "Ventoy multi-ISO, VM seed ISO, virtual disk image",
      betaBadge: "Beta",
      virtualUsbTitle: "Virtual UEFI Disk (.img)",
      virtualUsbDesc:
        "Raw UEFI GPT disk image for QEMU/KVM testing or direct dd writing.",
      recipeAppliedToast: "Applied starter recipe:",
    },
    apps: {
      showPkgFormats: "Show package formats",
      clearSearchLabel: "Clear search",
      searchResultCountPrefix: "Showing",
      searchResultCountSuffix: "apps",
    },
    account: {
      displayNamePlaceholder: "e.g. Sam Chen",
      usernamePlaceholder: "e.g. sam",
      hostnamePlaceholder: "e.g. sam-pc",
      timezoneLabel: "City / Timezone",
      timezoneSearchPlaceholder: "Search city or timezone (e.g. Shanghai, Tokyo, New York)…",
      timezoneCustomOption: "Custom IANA timezone…",
      showPassword: "Show password",
      hidePassword: "Hide password",
      mirrorSummaryPrefix: "Fastest mirror:",
      mirrorProxyTitle: "Mirror Speedtest & Manual Proxy (Optional)",
    },
    flash: {
      targetScopeTitle: "Which computer is this drive for?",
      targetScopeThisPc: "For THIS PC",
      targetScopeOtherPc: "For ANOTHER PC",
      targetScopeOtherPcNote:
        "Host-specific Windows advisories are hidden because this media is for another computer.",
      prepChecklistTitle: "Before You Reboot This PC",
      prepRecheckBtn: "Re-check This PC",
      prepRecheckingBtn: "Checking…",
      vmdGuideTitle: "Safe Mode steps before switching BIOS from Intel VMD/RST to AHCI",
      vmdCopyCmdBtn: "Copy Command",
      vmdCopiedCmd: "Copied!",
      vmdSteps: [
        "1. Open Command Prompt (Admin) in Windows and run: bcdedit /set {current} safeboot minimal",
        "2. Restart and enter BIOS Setup, switch Storage / SATA / NVMe mode from Intel VMD / RST to AHCI, then save & exit.",
        "3. Let Windows boot once into Safe Mode (this automatically loads the standard AHCI driver).",
        "4. In Safe Mode Command Prompt (Admin), run: bcdedit /deletevalue {current} safeboot and reboot normally.",
      ],
      summaryTitle: "Configuration Summary",
      summaryDistro: "System",
      summaryMode: "Media Mode",
      summaryAccount: "Admin Account",
      summaryApps: "Selected Apps",
      ctaMissingPrefix: "Complete first:",
      showExternalSsdBtn: "Show External Portable SSDs",
      benchStepPrompt:
        "Step 1: Run a 1-second SSD speed check before creating Linux To Go.",
      benchWriteSpeedLabel: "4K Random Write",
      benchMethodDirectIo: "Direct I/O 4K QD4",
      benchMethodBuffered: "Buffered 4K Batched",
      benchMethodHardwareProbe: "Hardware Bus Probe",
      benchMethodRawDevice: "Raw Device 4K",
      benchHardwarePass: "External SSD / UASP Detected (Unmounted)",
      benchHardwareFail: "No Mounted Partition · Non-SSD USB Bus",
      benchOverrideBadge: "SPEED CHECK OVERRIDDEN",
      benchOverrideToggleTitle: "Advanced: Bypass Speed Check (Not Recommended)",
      benchOverrideWarning:
        "Only enable this if you are certain this is an external SSD whose benchmark was throttled by a USB hub, adapter, or read-only/unmounted partition. Running Linux To Go on a slow flash stick causes severe freezing.",
      benchOverrideCheckbox:
        "I confirm this is an external SSD — bypass the 5.0 MB/s speed gate and continue",
      topologyToggleTitle: "Partition Layout Details",
      topologyLegendEsp: "Boot Partition (ESP)",
      topologyLegendIso: "Installer Image",
      topologyLegendSingle: "Boot + Installer (FAT32)",
      topologyLegendCache: "Offline Apps (GFLCACHE)",
      topologyLegendFree: "Free Space",
      topologyLegendTogoRoot: "Linux System (Auto-Expands)",
      topologyLegendTogoSeed: "First-Boot Seed",
      volumesPrefix: "Volumes:",
      usbEraseWarningFixed:
        "Caution: This is an external fixed drive (portable SSD/HDD). Verify the drive letters and model above before erasing.",
      usbEraseArmedExtraTitle: "Full-Disk Wipe Boot Entry Is Also Enabled",
      usbEraseArmedExtraBody:
        "Besides erasing the USB drive above, selecting the Full-Wipe entry on a single-disk PC will erase that PC's internal drive.",
      progressTitle: "Creating Your Boot Media",
      progressTechnicalDetails: "Technical Error Details",
      progressBackBtn: "Back to Review",
      completionStepsTitle: "3 Steps to Start Linux",
      completionMakeAnotherBtn: "Make Another Drive",
      completionToGoBootActionLabel: "UEFI Boot Action",
      completionToGoBootActionValue: "Select your Portable USB SSD in the Boot Menu",
      completionEntrySafe: "Safe Pre-Configured Install",
      completionEntryWipe: "Full Unattended Wipe (ERASES DISK)",
    },
    tools: {
      title: "Tools & Diagnostics",
      subtitle:
        "Restore a used Linux USB drive back to full everyday capacity, manage local caches, or export redacted diagnostic logs.",
      restoreTab: "Restore USB Drive",
      cacheTab: "Local Cache",
      diagnosticsTab: "Diagnostics & Logs",
      selectDriveLabel: "Select USB drive to restore",
      noDrivesFound:
        "No removable USB drives detected. Plug in your drive and click Refresh.",
      restoreWarningHint:
        "All partitions and files on the chosen drive will be erased and reformatted into a single full-capacity partition.",
      diagLogPathLabel: "Rolling Log File",
      diagPrivacyNote:
        "Passwords, Wi-Fi keys, proxy credentials, and tokens are automatically stripped before logging or exporting.",
      diagExportBtn: "Export Redacted Diagnostic Report (.json)",
      diagExporting: "Exporting…",
      diagExportSuccess: "Diagnostic report saved:",
      diagRefreshBtn: "Refresh Log",
      diagEmptyLog: "No log entries recorded yet.",
      diagCopyPathBtn: "Copy Path",
    },
    updateBanner: {
      availablePrefix: "New GoForLinux release available:",
      viewReleaseBtn: "View Release",
      dismissLabel: "Dismiss update notice",
    },
    webHandoff: {
      summaryTitle: "Your Recipe Summary",
      summaryDistroLabel: "System",
      summaryRegionLabel: "Region",
      summaryTweaksLabel: "Desktop Tweaks",
      summaryAppsLabel: "Selected Apps",
      mobileTitle: "Send This Recipe to Your PC",
      mobileSubtitle:
        "USB creation runs on Windows, macOS, or Linux computers. Copy the link below or scan the QR code on your PC to import your exact choices.",
      moreOptionsTitle: "More Packages, CLI Command & Share Link",
      webPreviewTitle: "Recipe Configuration Summary",
      webPreviewSubtitle:
        "Zero-secret recipe JSON (excludes passwords, Wi-Fi keys, and personal account details).",
      webPreviewTabRecipe: "Recipe JSON",
    },
  },
  guided: {
    theme: {
      groupLabel: "Color theme",
      system: "Follow system",
      light: "Light",
      dark: "Dark",
      cycleLabel: "Switch light/dark theme",
    },
    modeSwitch: {
      toExpert: "Expert Mode",
      toGuided: "Guided Setup",
      toExpertTitle: "Switch to full Expert Workbench (all settings preserved)",
      toGuidedTitle: "Switch to step-by-step Guided Setup (all settings preserved)",
    },
    welcome: {
      badge: "Easy Linux Setup",
      title: "Start Your Linux Journey, Effortlessly",
      subtitle:
        "Pick the experience that feels right for you — your choice is saved and you can switch anytime.",
      guidedTag: "Recommended",
      guidedTitle: "Guided Setup",
      guidedDesc:
        "Answer 3–4 simple everyday questions. We automatically match the best Linux edition, drivers, language, and apps — with built-in safety against accidental disk wipes.",
      guidedBullets: [
        "No technical jargon — choose by what you want to do",
        "Auto-detects graphics card, language, and input method",
        "Never touches your existing Windows or macOS files without confirmation",
      ],
      guidedCta: "Start Guided Setup",
      expertTitle: "Expert Workbench",
      expertDesc:
        "Direct control over all 5 output modes, distro comparisons, SSH keys, Docker/Podman, mirror speedtests, partition layouts, and raw config previews.",
      expertBullets: [
        "All 5 media targets (USB, Linux To Go, Ventoy, VM Seed, Disk Image)",
        "Mirror speedtest ranking, GitHub mirrors, and local split-volume verification",
        "Full autoinstall/Kickstart & GRUB source inspection",
      ],
      expertCta: "Open Expert Workbench",
      footerNote:
        "Both modes share the exact same configuration — switching back and forth never loses your progress.",
      importRecipeBtn: "Already configured on the Web? Import Recipe",
      blockerWarningTitle: "Important note about this computer",
    },
    shell: {
      desktopSteps: [
        "How to Use",
        "What You Do",
        "Pick Apps",
        "Account & Start",
      ],
      webSteps: ["What You Do", "Pick Apps", "Take Your Recipe"],
      stepProgressLabel: "Step",
      importedBannerPrefix: "Imported shared recipe:",
      prevBtn: "Back",
      nextBtn: "Next",
    },
    goalStep: {
      title: "How would you like to use Linux?",
      subtitle:
        "Pick the way that fits you best — both options keep your current computer safe.",
      togoBadge: "Zero risk · Keeps your PC untouched",
      togoTitle: "Run from a Portable SSD Anywhere",
      togoDesc:
        "Install a full Linux desktop onto an external portable SSD. Plug it in to boot Linux on any computer; unplug it and your PC stays completely unchanged.",
      togoTip: "Requires an external portable SSD (32 GB or larger)",
      usbBadge: "Installer USB · You confirm the disk",
      usbTitle: "Install onto a Computer",
      usbDesc:
        "Create a ready-to-use Linux installer USB stick. Restart your PC to install alongside Windows (dual boot) or replace an old system — you always pick the drive yourself.",
      usbTip: "Works with any spare 16 GB+ USB flash drive",
      betaBadge: "Beta",
      advancedToggle:
        "Need Ventoy multi-boot, a virtual machine seed, or unattended full-disk wipe?",
      advancedSummary:
        "Ventoy drive, VM seed ISO, raw disk image, or switch to Expert Mode",
      advancedSwitchExpert: "Switch to Expert Mode for full-wipe & deep options",
    },
    purposeStep: {
      title: "What do you mainly do on this computer?",
      subtitle:
        "Choose the closest match and we'll automatically pick the right Linux edition, drivers, and everyday settings.",
      cards: {
        everyday: {
          title: "Everyday Work, Browsing & Study",
          badge: "Stable & Familiar",
          desc: "Smooth web browsing, office documents, video streaming, and reviving older laptops with 5 years of updates.",
        },
        gaming: {
          title: "PC Gaming (Steam / AAA / Controllers)",
          badge: "Game Ready",
          desc: "Steam, controller support, and graphics drivers come pre-configured so you can jump straight into games.",
        },
        dev: {
          title: "Coding, Learning & Sleek Desktop",
          badge: "Modern & Crisp",
          desc: "Familiar Windows-style taskbar paired with clean developer tools and up-to-date system packages.",
        },
        custom: {
          title: "I Have a Preference — Let Me Pick",
          badge: "Choose Manually",
          desc: "Browse all 4 supported Linux editions yourself and customize your desktop style.",
        },
      },
      recommendationTitle: "Matched for you:",
      reasons: {
        everydayDefault:
          "Chosen for rock-solid hardware compatibility and the easiest learning curve.",
        gamingNvidia:
          "Detected your NVIDIA graphics card — automatically matched the pre-built NVIDIA gaming edition.",
        gamingAmdIntel:
          "Steam, Proton, and AMD/Intel graphics drivers are pre-baked with zero extra driver setup.",
        devDefault:
          "Clean Windows-style KDE desktop with fresh developer tools and zero Snap slowdown.",
        devNvidiaSecureBoot:
          "Detected NVIDIA graphics with Secure Boot enabled — matched Ubuntu so drivers work smoothly without disabling Secure Boot.",
        customChoice:
          "Using your manually chosen Linux edition with your preferred desktop settings.",
      },
      summaryTaskbarBottom: "Familiar bottom taskbar",
      summaryTaskbarSide: "Classic side dock",
      summaryDriversCodecs: "Auto GPU drivers & media playback",
      summaryImePrefix: "Input method:",
      tuneToggleOpen: "Fine-tune system or desktop style",
      tuneToggleClose: "Hide fine-tuning",
      chooseDistroLabel: "Pick a Linux edition",
      desktopStyleLabel: "Taskbar style",
      desktopStyleBottom: "Bottom taskbar (Windows-style)",
      desktopStyleDefault: "Distro default layout",
      webRegionTitle: "Your region",
      webRegionHint:
        "Tailors recommended everyday apps, input method, and fast local mirrors.",
      bazziteCnMirrorHint:
        "Note: Bazzite gaming image is ~8 GB (requires a 16 GB+ USB drive). In Mainland China, configuring an HTTPS GitHub mirror in the top Environment Bar accelerates downloads while keeping SHA-256 & Ed25519 verification enforced.",
    },
    appsStep: {
      title: "Would you like these everyday apps pre-installed?",
      subtitle:
        "We've pre-checked a handy starter set for your goal. Tap any app to add or remove it.",
      selectedPrefix: "Selected",
      selectedUnit: "apps",
      noneSelected: "None selected — clean desktop only",
      clearBtn: "Clear",
      searchPlaceholder: "Search apps (e.g. Chrome, VLC, Obsidian)…",
      includedBadge: "Built-in",
      offlineTitle: "Store apps on the drive ahead of time (Recommended for 32 GB+ drives)",
      offlineDesc:
        "Downloads your chosen apps while creating the drive so they install immediately on first boot — no waiting on slow downloads later.",
    },
    setupStep: {
      title: "Set up your account & choose your drive",
      subtitle:
        "Almost done! Add your sign-in info, pick your USB drive or SSD, and check the final summary.",
      accountTitle: "1. Your Linux Account",
      accountHint:
        "Used to sign in to your new Linux desktop. Stays strictly on your computer.",
      passwordHint:
        "Used to sign in and approve system changes (at least 4 characters)",
      nonAsciiNoticePrefix: "Your sign-in username will be",
      nonAsciiCustomizeLink: "Change to a custom English name",
      autoLoginLabel: "Sign in to the desktop automatically when turning on",
      wifiTitle: "2. Connect Wi-Fi Automatically (Optional)",
      wifiSubtitle:
        "Your new Linux desktop will connect to Wi-Fi right away on first boot.",
      wifiSyncBtn: "Sync Current Computer's Wi-Fi",
      wifiSyncedBadge: "Ready to connect:",
      wifiManualToggle: "Enter Wi-Fi name and password manually",
      regionSummaryTitle: "3. Language, Download Speed & Local Image",
      regionEditBtn: "Edit",
      regionDoneBtn: "Done",
      regionMirrorsOn: "Fast local mirrors enabled",
      regionMirrorsOff: "Official servers only",
      regionLocalImageTag: "Local image",
      regionGithubMirrorTag: "GitHub acceleration active",
      driveTitle: "3. Pick Your Target Drive",
      confirmTitle: "Final Check Before Starting",
      confirmRowGoal: "What we're creating",
      confirmRowSystem: "System & apps",
      confirmRowAccount: "Sign-in account",
      confirmRowTarget: "Drive to be erased",
      confirmNotSet: "Not set yet",
      confirmAutoLogin: "Auto sign-in",
      confirmPasswordLogin: "Ask password on boot",
      confirmSafeBanner:
        "Safe for your PC: this will NOT touch your computer's built-in hard drive or existing Windows / macOS files.",
      confirmWipeWarning:
        "Full-disk wipe boot entry is currently armed. Switch back to Safe Mode unless you intend to erase the target PC's internal drive.",
      confirmDisarmBtn: "Switch Back to Safe Mode",
      missingCtaPrefix: "Almost ready — first:",
      stages: [
        "Preparing Setup",
        "Downloading & Verifying",
        "Writing to Drive",
        "Final Checks",
      ],
      githubQuickFixTitle:
        "GitHub download timed out? Apply a 1-click accelerator and retry:",
      githubQuickFixHint:
        "Cryptographic signature & SHA-256 verification remain strictly enforced.",
      githubQuickFixBtn: "Use",
      githubCustomBtn: "Open Mirror Settings",
      doneTitle: "All Done! Your Linux Drive Is Ready",
      doneSubtitle:
        "Safely keep it plugged in or take it to your target PC and follow the quick start steps below.",
      webHandoffTitle: "Your Linux Recipe Is Ready!",
      webHandoffSubtitle:
        "Copy the link, scan the QR code, or download GoForLinux on your computer to build your drive with these exact settings — zero passwords stored online.",
    },
  },
  envBar: {
    ariaLabel: "System environment and download mirrors",
    localizationCardTitle: "System Language, Input Method & Keyboard",
    localizationWebHint:
      "Target system language, timezone, and keyboard layout are detected automatically when you open the Desktop App.",
    keyboardUsHint:
      "Most Mainland China and US keyboards use the standard US (QWERTY) layout.",
    timezoneAndVariantTitle: "Timezone & keyboard variant",
    regionShort: {
      global: "Global Mirrors",
      cn: "CN Mirrors",
      jp: "JP Mirrors",
      kr: "KR Mirrors",
    },
    officialOnlyShort: "Official Only",
    imeShort: {
      none: "No IME",
      pinyin: "Pinyin",
      mozc: "Mozc",
      hangul: "Hangul",
    },
    modifiedFromHostBadge: "Differs from this PC",
    resetToHostBtn: "Restore PC Defaults",
    adjustBtn: "Adjust",
    jumpLocalizationBtn: "Language & Input",
    jumpNetworkBtn: "Mirrors & Proxy",
    modalTitle: "System Environment & Download Mirrors",
    modalSubtitle:
      "System language, input method, and keyboard layout stay completely independent from your download mirror region.",
    resetAllPrefsBtn: "Reset all preferences…",
    offlineSummaryOn: "Offline app bundling enabled (GFLCACHE)",
    offlineSummaryOff:
      "Offline app bundling off (selected apps install online on first boot)",
    offlineChangeInAppsBtn: "Change in Apps",
    offlineSidebarOn: "Offline ready",
    guidedImageBarAuto: "Auto-downloading official verified image",
    guidedImageBarLocal: "Using local image",
    guidedImageBarToggle: "Local image / GitHub mirror",
    summaryKeyboardLabel: "Keyboard",
    summaryRouteLabel: "Download Route",
    webRegionInlineLabel: "Download Mirror",
    proxyBadge: "Proxy",
  },
};

export type Dictionary = typeof en;
