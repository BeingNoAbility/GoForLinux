import type { UiLang } from "./index";
import { RecipeParseError, type RecipeErrorCode } from "../lib/recipe";

export interface AdvisoryText {
  title: string;
  detail: string;
}

export interface AdvisoryDictionary {
  legacy_bios_detected: AdvisoryText;
  intel_rst_vmd_active: AdvisoryText;
  nvidia_secure_boot: AdvisoryText;
  fast_startup_enabled: AdvisoryText;
  bit_locker_enabled: AdvisoryText;
  apple_silicon_target_pc_note: AdvisoryText;
  unsupported_wifi_chipset: (names: string, noDriver: boolean) => AdvisoryText;
  low_esp_free_space: (espMiB: string, isBlocker: boolean) => AdvisoryText;
  low_unallocated_disk_space: (reqGiB: string, freeGiB: string) => AdvisoryText;
  low_system_ram: (ramGiB: string) => AdvisoryText;
}

export const ADVISORY_MESSAGES: Record<UiLang, AdvisoryDictionary> = {
  en: {
    legacy_bios_detected: {
      title: "Legacy BIOS (CSM) boot mode detected",
      detail:
        "This PC booted in Legacy BIOS / CSM mode instead of 64-bit UEFI. GoForLinux requires 64-bit UEFI firmware; switch your motherboard firmware from CSM/Legacy to UEFI 64-bit before booting the installer.",
    },
    intel_rst_vmd_active: {
      title: "Intel RST / VMD storage controller active",
      detail:
        "Intel Rapid Storage Technology (RST / VMD RAID) is active and hides internal NVMe SSDs from Linux installers. Switch the storage controller mode to AHCI (or disable Intel VMD) in UEFI settings — if dual-booting Windows, enable Windows Safe Boot once before switching to AHCI so Windows loads its standard NVMe driver.",
    },
    nvidia_secure_boot: {
      title: "NVIDIA GPU with UEFI Secure Boot enabled",
      detail:
        "Ubuntu 26.04 LTS installs Canonical/Microsoft pre-signed NVIDIA kernel modules out of the box with Secure Boot ON, or launches a guided one-time MOK enrollment wizard if your GPU requires a newer open driver.",
    },
    fast_startup_enabled: {
      title: "Windows Fast Startup is enabled",
      detail:
        "Windows Fast Startup hibernates NTFS volumes and can leave shared Wi-Fi/Bluetooth firmware locked. Disable Fast Startup above or hold Shift while clicking Restart before booting the USB.",
    },
    bit_locker_enabled: {
      title: "BitLocker drive encryption is active",
      detail:
        "Save your 48-digit BitLocker recovery key (for example at aka.ms/myrecoverykey) before changing UEFI boot order, Secure Boot settings, or disk partitions.",
    },
    apple_silicon_target_pc_note: {
      title: "Apple Silicon Mac host — flashed USB boots Intel/AMD (x86_64) PCs",
      detail:
        "USB drives flashed on Apple Silicon (M-series) Macs boot Intel and AMD x86_64 UEFI PCs natively (including Secure Boot). Apple Silicon Macs themselves use ARM64 boot firmware and cannot boot x86_64 USB media directly.",
    },
    unsupported_wifi_chipset: (names, noDriver) => ({
      title: `Wi-Fi chipset caveat: ${names}`,
      detail: noDriver
        ? `Detected Wi-Fi adapter "${names}" does not have an in-tree Linux kernel driver yet. Keep USB phone tethering, an Ethernet cable, or a Linux-compatible USB Wi-Fi dongle handy during and after installation.`
        : `Detected Wi-Fi adapter "${names}" may require an additional driver download during setup. Keep USB phone tethering or an Ethernet connection handy during installation.`,
    }),
    low_esp_free_space: (espMiB, isBlocker) => ({
      title: `EFI System Partition (ESP) has low free space (${espMiB} MiB free)`,
      detail: isBlocker
        ? "Your Windows EFI System Partition has under 30 MiB free — Ubuntu's GRUB + shim bootloader and future kernel updates can fail to install into a nearly-full ESP. Clean unused vendor files in the ESP or create a separate >= 300 MiB ESP for Linux during manual partitioning."
        : "Your EFI System Partition has under 40 MiB free. Dual-booting is safest when the ESP has at least 40–100 MiB of free space for Ubuntu's shim/GRUB binaries.",
    }),
    low_unallocated_disk_space: (reqGiB, freeGiB) => ({
      title: `Less than ${reqGiB} GiB of unallocated space on internal drives (${freeGiB} GiB free)`,
      detail: `If dual-booting on this PC, shrink an internal partition in Windows Disk Management by at least ${reqGiB} GiB to leave unallocated space for Ubuntu + offline apps (never resize BitLocker partitions from outside Windows). Ignore this if you are installing onto a different PC or wiping the whole drive.`,
    }),
    low_system_ram: (ramGiB) => ({
      title: `Less than 4 GiB of system memory detected (${ramGiB} GiB RAM)`,
      detail:
        "Modern desktop Linux live environments recommend at least 4 GiB of RAM (8 GiB+ ideal). Close memory-heavy applications while flashing, or target a PC with >= 4 GiB RAM.",
    }),
  },
  "zh-CN": {
    legacy_bios_detected: {
      title: "检测到传统 BIOS（CSM）启动模式",
      detail:
        "当前电脑正以传统 BIOS / CSM 模式启动，而非 64 位 UEFI。GoForLinux 启动盘需要 64 位 UEFI 主板固件，请在主板 BIOS 中关闭 CSM / 切换为 UEFI 64 位模式后再启动安装。",
    },
    intel_rst_vmd_active: {
      title: "检测到 Intel RST / VMD 存储模式已开启",
      detail:
        "Intel RST / VMD 模式会导致 Linux 安装程序无法识别内置 NVMe 固态硬盘。请在主板 UEFI 设置中将存储模式改为 AHCI（或关闭 Intel VMD）；如需保留 Windows 双系统，切换前请先在 Windows 中开启一次安全模式引导再切换。",
    },
    nvidia_secure_boot: {
      title: "检测到 NVIDIA 显卡且已开启安全启动",
      detail:
        "Ubuntu 26.04 LTS 默认支持官方签名 NVIDIA 驱动在安全启动开启状态下直接使用；若显卡型号需要更新版开源驱动，装机后会提供一次性 MOK 密钥引导。",
    },
    fast_startup_enabled: {
      title: "Windows 快速启动处于开启状态",
      detail:
        "Windows 快速启动会让系统盘处于休眠锁定状态，并可能导致双系统下 Wi-Fi / 蓝牙固件异常。建议点击上方「一键关闭快速启动」，或在重启进入 U 盘时按住 Shift 点击重启。",
    },
    bit_locker_enabled: {
      title: "检测到 Windows BitLocker 磁盘加密已启用",
      detail:
        "在调整分区大小、UEFI 启动项或安全启动设置前，请务必提前备份 48 位 BitLocker 恢复密钥（可在 aka.ms/myrecoverykey 查看）。",
    },
    apple_silicon_target_pc_note: {
      title: "当前为 Apple Silicon Mac — 制作出的启动盘用于 x86_64 PC",
      detail:
        "在 M 系列 Mac 上制作的启动盘可直接用于 Intel / AMD x86_64 电脑（支持安全启动）。Apple Silicon Mac 本身采用 ARM64 架构，无法直接从 x86_64 U 盘启动。",
    },
    unsupported_wifi_chipset: (names, noDriver) => ({
      title: `无线网卡兼容性提示：${names}`,
      detail: noDriver
        ? `检测到无线网卡「${names}」目前尚无 Linux 内核原生驱动。安装与首次开机时请提前准备手机 USB 共享网络、网线或免驱 USB 无线网卡。`
        : `检测到无线网卡「${names}」在安装过程中可能需要额外下载驱动，建议准备手机 USB 共享网络或网线备用。`,
    }),
    low_esp_free_space: (espMiB, isBlocker) => ({
      title: `EFI 引导分区（ESP）剩余空间不足（仅剩 ${espMiB} MiB）`,
      detail: isBlocker
        ? "当前 Windows EFI 引导分区剩余不足 30 MiB，安装 Ubuntu 引导或后续内核更新可能因空间不足而失败。请先清理引导分区中无用的厂商残留文件，或在手动分区时为 Linux 单独新建 >= 300 MiB 的引导分区。"
        : "当前 EFI 引导分区剩余不足 40 MiB。双系统建议至少预留 40–100 MiB 空余空间，以保证 Ubuntu 引导与更新顺畅。",
    }),
    low_unallocated_disk_space: (reqGiB, freeGiB) => ({
      title: `内置硬盘未分配空间不足 ${reqGiB} GiB（当前 ${freeGiB} GiB）`,
      detail: `如果打算在本机安装双系统，建议先在 Windows「磁盘管理」中压缩卷并留出至少 ${reqGiB} GiB 未分配空间用于安装 Ubuntu（请勿在 Windows 外部强行调整 BitLocker 加密分区）。若是给另一台电脑做盘或全盘重装，可忽略此提示。`,
    }),
    low_system_ram: (ramGiB) => ({
      title: `本机内存低于 4 GiB（当前 ${ramGiB} GiB）`,
      detail:
        "现代桌面 Linux 环境建议至少 4 GiB 内存（推荐 8 GiB 及以上）。制作前请关闭占用内存较大的程序，或确认目标电脑具备 4 GiB 以上内存。",
    }),
  },
};

const RECIPE_ERROR_TEMPLATES: Record<
  UiLang,
  Record<RecipeErrorCode, (detail?: string) => string>
> = {
  en: {
    empty_input: () => "Paste a #r=... share link or .gfl.json recipe first.",
    too_large: () => "Recipe content exceeds the safety size limit (64 KiB JSON / 16 KiB link).",
    invalid_share_code: () =>
      "Invalid share link or recipe code. Paste the full #r=... link or a valid .gfl.json file.",
    invalid_json: () => "Invalid JSON format. Check that the entire .gfl.json file was pasted.",
    unsupported_schema: (d) =>
      d
        ? `Unsupported recipe version (${d}). Update GoForLinux or export a new recipe.`
        : "Missing or unsupported recipe schema version.",
    forbidden_field: (d) =>
      d
        ? `Rejected for your privacy: recipes must not include secret or device-specific field "${d}".`
        : "Rejected for your privacy: recipes cannot contain passwords, Wi-Fi keys, or device settings.",
    unknown_distro: (d) =>
      d
        ? `Unsupported Linux edition in recipe: "${d}".`
        : "Unsupported Linux edition in recipe.",
    unknown_app: (d) =>
      d
        ? `Unknown or unsupported app/pack in recipe: "${d}".`
        : "Recipe contains an unknown or unsupported app.",
    invalid_field: () => "Recipe contains an invalid option value. Verify the file and try again.",
  },
  "zh-CN": {
    empty_input: () => "请先粘贴 #r=... 分享链接或 .gfl.json 配方内容。",
    too_large: () => "配方内容超过安全大小上限（JSON 64 KiB / 分享码 16 KiB）。",
    invalid_share_code: () =>
      "分享链接或配方码格式无效，请粘贴完整的 #r=... 链接或 .gfl.json 文件内容。",
    invalid_json: () => "JSON 格式不正确，请确认粘贴了完整的 .gfl.json 文件内容。",
    unsupported_schema: (d) =>
      d
        ? `不支持的配方版本（${d}），请升级 GoForLinux 或重新导出配方。`
        : "配方缺少版本号或版本不受支持。",
    forbidden_field: (d) =>
      d
        ? `出于隐私安全已拦截：配方中禁止包含敏感或本机专属字段「${d}」。`
        : "出于隐私安全已拦截：配方中不得包含密码、Wi-Fi 或本机隐私字段。",
    unknown_distro: (d) =>
      d ? `配方中的系统版本不受支持：「${d}」。` : "配方中的系统版本不受支持。",
    unknown_app: (d) =>
      d ? `配方中包含未知或不支持的软件项：「${d}」。` : "配方中包含未知或不支持的软件项。",
    invalid_field: () => "配方中包含无效配置项，请核对文件内容后重试。",
  },
};

export function formatRecipeError(err: unknown, uiLang: UiLang): string {
  const map = RECIPE_ERROR_TEMPLATES[uiLang];
  if (err instanceof RecipeParseError) {
    return map[err.code](err.detail);
  }
  const msg = err instanceof Error ? err.message : String(err);
  if (/JSON/i.test(msg)) return map.invalid_json();
  return map.invalid_field();
}
