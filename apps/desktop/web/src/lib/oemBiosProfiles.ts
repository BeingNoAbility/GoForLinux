/**
 * Structured Target-PC OEM UEFI Boot Menu, BIOS Setup & Intel VMD / Secure Boot Profiles.
 *
 * Powers the interactive 1-click Target PC Brand picker on the Offline Emergency QR Card
 * in both Desktop completion mode and Web Workshop Ventoy `.zip` handoff mode — especially
 * crucial when flashing a USB on PC A (or a Mac) to boot an Acer, ASUS, Dell, or ThinkPad PC B.
 */

import type { UiLang } from "../i18n/index.ts";
import type { HostPreflightReport } from "../types/gfl.ts";

export type OemBrandId =
  | "auto"
  | "asus"
  | "lenovo"
  | "thinkpad"
  | "dell"
  | "hp"
  | "acer"
  | "msi"
  | "gigabyte";

export const OEM_BRAND_ORDER: OemBrandId[] = [
  "auto",
  "asus",
  "lenovo",
  "thinkpad",
  "dell",
  "hp",
  "acer",
  "msi",
  "gigabyte",
];

export interface OemBiosProfile {
  id: OemBrandId;
  brandName: string | null;
  pillLabel: Record<UiLang, string>;
  bootMenuKey: string;
  biosSetupKey: string;
  vmdTip: Record<UiLang, string>;
  qrVmdHint: Record<UiLang, string>;
}

export const OEM_BIOS_PROFILES: Record<OemBrandId, OemBiosProfile> = {
  auto: {
    id: "auto",
    brandName: null,
    pillLabel: {
      en: "Auto",
      "zh-CN": "自动",
      "ja-JP": "自動",
      "ko-KR": "자동",
    },
    bootMenuKey: "F12 / F11 / F8 / F9 / Esc",
    biosSetupKey: "F2 / Del / F10",
    vmdTip: {
      en: "Secure Boot works out of the box. If NVMe SSD is missing in installer, switch RAID/VMD to AHCI in BIOS (enable Windows Safe Boot first).",
      "zh-CN":
        "默认兼容 Secure Boot；若安装界面认不到内置 NVMe 硬盘，进 BIOS 关闭 Intel VMD 或将 RAID 改为 AHCI（双系统先设 Windows 安全引导）。",
      "ja-JP":
        "Secure Boot対応。インストーラで内蔵NVMeが見えない場合はBIOSでVMD無効化またはAHCIへ変更（事前にWindowsセーフブート設定）。",
      "ko-KR":
        "Secure Boot 기본 호환. 설치 화면에서 내장 NVMe가 안 보이면 BIOS에서 VMD를 끄거나 AHCI로 전환하세요(Windows 안전 부팅 선행).",
    },
    qrVmdHint: {
      en: "No SSD? BIOS Storage -> VMD Off / AHCI",
      "zh-CN": "无SSD? BIOS关VMD或改AHCI",
      "ja-JP": "SSD非表示時はBIOSでVMD無効/AHCI",
      "ko-KR": "SSD 미표시 시 BIOS에서 VMD 끄기/AHCI",
    },
  },
  asus: {
    id: "asus",
    brandName: "ASUS",
    pillLabel: {
      en: "ASUS",
      "zh-CN": "华硕 ASUS",
      "ja-JP": "ASUS",
      "ko-KR": "ASUS",
    },
    bootMenuKey: "Esc / F8",
    biosSetupKey: "F2 / Del",
    vmdTip: {
      en: "No NVMe SSD visible? Press F2 -> F7 -> Advanced -> VMD Setup Menu -> Enable VMD controller: Disabled. Keep Secure Boot OS Type on Windows UEFI / Other OS.",
      "zh-CN":
        "认不到内置固态？开机按 F2 -> F7 -> Advanced -> VMD Setup Menu -> 将 VMD controller 设为 Disabled（双系统请先在 Win 开一次安全模式）。",
      "ja-JP":
        "SSDが見えない場合: F2 -> F7 -> Advanced -> VMD Setup Menu -> Enable VMD controller を Disabled に変更。",
      "ko-KR":
        "NVMe 미인식 시: F2 -> F7 -> Advanced -> VMD Setup Menu -> Enable VMD controller를 Disabled로 설정.",
    },
    qrVmdHint: {
      en: "F7 -> Advanced -> VMD Setup Menu -> Disabled",
      "zh-CN": "F7 -> Advanced -> VMD Setup Menu -> 关VMD",
      "ja-JP": "F7 -> Advanced -> VMD Setup Menu -> Disabled",
      "ko-KR": "F7 -> Advanced -> VMD Setup Menu -> Disabled",
    },
  },
  lenovo: {
    id: "lenovo",
    brandName: "Lenovo",
    pillLabel: {
      en: "Lenovo",
      "zh-CN": "联想 / 拯救者",
      "ja-JP": "Lenovo",
      "ko-KR": "Lenovo",
    },
    bootMenuKey: "F12 (Fn+F12 / Novo)",
    biosSetupKey: "F2 (Fn+F2)",
    vmdTip: {
      en: "Legion / IdeaPad / Yoga: tap F12 (or Fn+F12 / side Novo pinhole). If NVMe is hidden, F2 -> More Settings -> Configuration -> Storage -> AHCI mode.",
      "zh-CN":
        "拯救者/小新/Yoga：开机连按 F12（或 Fn+F12 / 侧面 Novo 针孔）；若认不到硬盘，按 F2 -> 更多设置 -> Configuration -> Storage 改为 AHCI。",
      "ja-JP":
        "Legion/IdeaPad: F12 (またはFn+F12/Novoボタン)。SSD非表示時は F2 -> Configuration -> Storage -> AHCI mode。",
      "ko-KR":
        "Legion/IdeaPad: F12 (또는 Fn+F12/Novo 버튼). SSD 미표시 시 F2 -> Configuration -> Storage -> AHCI mode.",
    },
    qrVmdHint: {
      en: "Configuration -> Storage -> AHCI mode",
      "zh-CN": "Configuration -> Storage -> 改 AHCI",
      "ja-JP": "Configuration -> Storage -> AHCI mode",
      "ko-KR": "Configuration -> Storage -> AHCI mode",
    },
  },
  thinkpad: {
    id: "thinkpad",
    brandName: "ThinkPad",
    pillLabel: {
      en: "ThinkPad",
      "zh-CN": "ThinkPad",
      "ja-JP": "ThinkPad",
      "ko-KR": "ThinkPad",
    },
    bootMenuKey: "F12 (Enter -> F12)",
    biosSetupKey: "F1 (Enter -> F1)",
    vmdTip: {
      en: "If USB Secure Boot blocks boot on 2022+ ThinkPads: F1 -> Security -> Secure Boot -> enable 'Allow Microsoft 3rd Party UEFI CA'.",
      "zh-CN":
        "若新款 ThinkPad 拦截 U 盘引导：按 F1 -> Security -> Secure Boot -> 开启 Allow Microsoft 3rd Party UEFI CA 即可免关安全启动直接引导。",
      "ja-JP":
        "USB起動がブロックされる場合: F1 -> Security -> Secure Boot -> Allow Microsoft 3rd Party UEFI CA を ON。",
      "ko-KR":
        "USB 부팅 차단 시: F1 -> Security -> Secure Boot -> Allow Microsoft 3rd Party UEFI CA 켜기.",
    },
    qrVmdHint: {
      en: "Security -> Secure Boot -> Allow MS 3rd Party CA: ON",
      "zh-CN": "Security -> Secure Boot -> 开 MS 3rd Party CA",
      "ja-JP": "Security -> Secure Boot -> Allow MS 3rd Party CA: ON",
      "ko-KR": "Security -> Secure Boot -> Allow MS 3rd Party CA: ON",
    },
  },
  dell: {
    id: "dell",
    brandName: "Dell",
    pillLabel: {
      en: "Dell",
      "zh-CN": "戴尔 Dell",
      "ja-JP": "Dell",
      "ko-KR": "Dell",
    },
    bootMenuKey: "F12",
    biosSetupKey: "F2",
    vmdTip: {
      en: "Dell XPS / Inspiron / Alienware often default to RAID On: press F2 -> Storage -> SATA/NVMe Operation -> switch from RAID On to AHCI/NVMe.",
      "zh-CN":
        "戴尔/外星人出厂常默认 RAID On：若认不到固态，先在 Win 设安全引导，再按 F2 -> Storage -> SATA/NVMe Operation 改为 AHCI/NVMe。",
      "ja-JP":
        "Dellは標準でRAID Onの場合あり: F2 -> Storage -> SATA/NVMe Operation を AHCI/NVMe に変更。",
      "ko-KR":
        "Dell 기본 RAID On 주의: F2 -> Storage -> SATA/NVMe Operation을 AHCI/NVMe로 변경.",
    },
    qrVmdHint: {
      en: "Storage -> SATA/NVMe Operation -> AHCI/NVMe",
      "zh-CN": "Storage -> SATA/NVMe -> 改 AHCI/NVMe",
      "ja-JP": "Storage -> SATA/NVMe -> AHCI/NVMe",
      "ko-KR": "Storage -> SATA/NVMe -> AHCI/NVMe",
    },
  },
  hp: {
    id: "hp",
    brandName: "HP",
    pillLabel: {
      en: "HP",
      "zh-CN": "惠普 HP",
      "ja-JP": "HP",
      "ko-KR": "HP",
    },
    bootMenuKey: "F9 (Esc -> F9)",
    biosSetupKey: "F10 (Esc -> F10)",
    vmdTip: {
      en: "Tap Esc at power-on -> F9 Boot Device Options -> pick EFI USB Device. If NVMe SSD is missing, F10 -> Configuration -> disable Intel VMD.",
      "zh-CN":
        "暗影精灵/战66：开机按 Esc -> F9 选 EFI USB Device；若认不到固态，按 F10 在 Configuration 中关闭 Intel VMD。",
      "ja-JP":
        "起動時 Esc -> F9 で EFI USB Device を選択。SSD非表示時は F10 -> Configuration で VMD を無効化。",
      "ko-KR":
        "전원 직후 Esc -> F9에서 EFI USB Device 선택. SSD 미표시 시 F10 -> Configuration에서 VMD 비활성화.",
    },
    qrVmdHint: {
      en: "Esc -> F9 Boot Menu; F10 -> VMD Off if no SSD",
      "zh-CN": "Esc -> F9 选盘; 无SSD按 F10 关 VMD",
      "ja-JP": "Esc -> F9 起動選択; SSD非表示は F10 でVMD無効",
      "ko-KR": "Esc -> F9 부팅 메뉴; SSD 미표시 시 F10 VMD 끄기",
    },
  },
  acer: {
    id: "acer",
    brandName: "Acer",
    pillLabel: {
      en: "Acer",
      "zh-CN": "宏碁 Acer",
      "ja-JP": "Acer",
      "ko-KR": "Acer",
    },
    bootMenuKey: "F12",
    biosSetupKey: "F2",
    vmdTip: {
      en: "Hidden Acer BIOS options: press F2 -> Main tab -> enable 'F12 Boot Menu', then press Ctrl+S on Main -> set VMD Controller to Disabled (Main -> Ctrl+S -> VMD Off).",
      "zh-CN":
        "宏碁隐藏解锁技：按 F2 进 Main 页开启 F12 Boot Menu；再在 Main 页按 Ctrl+S 呼出隐藏项 -> 将 VMD Controller 设为 Disabled（Main -> Ctrl+S -> VMD Off）。",
      "ja-JP":
        "Acer隠し設定: F2 -> Mainタブで F12 Boot Menu を有効化し、Main -> Ctrl+S -> VMD Off (Disabled) に設定。",
      "ko-KR":
        "Acer 숨김 메뉴: F2 -> Main 탭에서 F12 Boot Menu 활성화 후 Main -> Ctrl+S -> VMD Off (Disabled) 설정.",
    },
    qrVmdHint: {
      en: "Main -> F12 Menu ON; Main -> Ctrl+S -> VMD Off",
      "zh-CN": "Main开F12菜单; Main -> Ctrl+S -> VMD Off",
      "ja-JP": "MainでF12有効化; Main -> Ctrl+S -> VMD Off",
      "ko-KR": "Main F12 켜기; Main -> Ctrl+S -> VMD Off",
    },
  },
  msi: {
    id: "msi",
    brandName: "MSI",
    pillLabel: {
      en: "MSI",
      "zh-CN": "微星 MSI",
      "ja-JP": "MSI",
      "ko-KR": "MSI",
    },
    bootMenuKey: "F11",
    biosSetupKey: "Del",
    vmdTip: {
      en: "Tap F11 for Boot Menu. On MSI laptops if VMD is hidden in Del BIOS, press Right Ctrl + Right Shift + Left Alt + F2 -> System Agent -> VMD -> Disabled.",
      "zh-CN":
        "开机连按 F11 选盘；微星笔记本若 BIOS 隐藏了 VMD，在 BIOS 内按 右Ctrl + 右Shift + 左Alt + F2 解锁高级项关闭 VMD。",
      "ja-JP":
        "F11で起動メニュー。MSIノートでVMDが非表示の場合はBIOS内で 右Ctrl+右Shift+左Alt+F2 で詳細表示しVMD無効化。",
      "ko-KR":
        "F11 부팅 메뉴. MSI 노트북 VMD 숨김 시 BIOS에서 우Ctrl+우Shift+좌Alt+F2로 고급 메뉴 해제 후 VMD 끄기.",
    },
    qrVmdHint: {
      en: "F11 Boot; BIOS Advanced -> VMD Disabled",
      "zh-CN": "F11选盘; BIOS解锁高级项关VMD",
      "ja-JP": "F11起動; BIOS詳細でVMD Disabled",
      "ko-KR": "F11 부팅; BIOS 고급 메뉴에서 VMD 끄기",
    },
  },
  gigabyte: {
    id: "gigabyte",
    brandName: "Gigabyte",
    pillLabel: {
      en: "Gigabyte",
      "zh-CN": "技嘉 Gigabyte",
      "ja-JP": "Gigabyte",
      "ko-KR": "Gigabyte",
    },
    bootMenuKey: "F12",
    biosSetupKey: "Del / F2",
    vmdTip: {
      en: "Tap F12 for Boot Menu. If NVMe SSD is hidden behind Intel VMD, press Del/F2 -> Settings -> IO Ports -> VMD Setup Menu -> Disabled.",
      "zh-CN":
        "开机连按 F12 选盘；若认不到固态硬盘，按 Del/F2 -> Settings -> IO Ports -> VMD Setup Menu 设为 Disabled。",
      "ja-JP":
        "F12で起動メニュー。SSD非表示時は Del/F2 -> Settings -> IO Ports -> VMD Setup Menu -> Disabled。",
      "ko-KR":
        "F12 부팅 메뉴. SSD 미표시 시 Del/F2 -> Settings -> IO Ports -> VMD Setup Menu -> Disabled.",
    },
    qrVmdHint: {
      en: "Settings -> IO Ports -> VMD Setup Menu -> Off",
      "zh-CN": "Settings -> IO Ports -> VMD Setup Menu -> 关",
      "ja-JP": "Settings -> IO Ports -> VMD Setup Menu -> Off",
      "ko-KR": "Settings -> IO Ports -> VMD Setup Menu -> Off",
    },
  },
};

export function detectOemBrandFromManufacturer(
  manufacturer?: string | null,
): Exclude<OemBrandId, "auto"> | null {
  const m = (manufacturer ?? "").trim().toLowerCase();
  if (!m) return null;
  if (m.includes("thinkpad")) return "thinkpad";
  if (m.includes("asus") || m.includes("rog")) return "asus";
  if (m.includes("lenovo")) return "lenovo";
  if (m.includes("dell") || m.includes("alienware")) return "dell";
  if (m.includes("hp") || m.includes("hewlett")) return "hp";
  if (m.includes("acer")) return "acer";
  if (m.includes("msi") || m.includes("micro-star")) return "msi";
  if (m.includes("gigabyte") || m.includes("aorus")) return "gigabyte";
  return null;
}

export interface ResolvedTargetOemGuidance {
  selectedId: OemBrandId;
  brandName: string | null;
  bootMenuKey: string;
  biosSetupKey: string;
  vmdTip: string;
  qrVmdHint: string;
}

export function resolveTargetOemGuidance(
  selected: OemBrandId,
  hostPreflight: HostPreflightReport | null | undefined,
  uiLang: UiLang,
): ResolvedTargetOemGuidance {
  if (selected !== "auto") {
    const p = OEM_BIOS_PROFILES[selected];
    return {
      selectedId: selected,
      brandName: p.brandName,
      bootMenuKey: p.bootMenuKey,
      biosSetupKey: p.biosSetupKey,
      vmdTip: p.vmdTip[uiLang],
      qrVmdHint: p.qrVmdHint[uiLang],
    };
  }

  const matchedHostBrand = detectOemBrandFromManufacturer(
    hostPreflight?.system_manufacturer,
  );
  if (matchedHostBrand) {
    const p = OEM_BIOS_PROFILES[matchedHostBrand];
    return {
      selectedId: "auto",
      brandName: hostPreflight?.system_manufacturer?.trim() || p.brandName,
      bootMenuKey: hostPreflight?.boot_menu_hotkey?.trim() || p.bootMenuKey,
      biosSetupKey: p.biosSetupKey,
      vmdTip: p.vmdTip[uiLang],
      qrVmdHint: p.qrVmdHint[uiLang],
    };
  }

  const fallback = OEM_BIOS_PROFILES.auto;
  return {
    selectedId: "auto",
    brandName: hostPreflight?.system_manufacturer?.trim() || null,
    bootMenuKey:
      hostPreflight?.boot_menu_hotkey?.trim() || fallback.bootMenuKey,
    biosSetupKey: fallback.biosSetupKey,
    vmdTip: fallback.vmdTip[uiLang],
    qrVmdHint: fallback.qrVmdHint[uiLang],
  };
}
