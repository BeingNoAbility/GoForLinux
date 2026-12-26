import type { UiLang } from "../i18n/index.ts";
import type { HostPreflightReport } from "../types/gfl.ts";

export type OemBrandId = "auto" | "asus" | "lenovo" | "dell" | "hp" | "acer" | "msi";

export const OEM_BRAND_ORDER: OemBrandId[] = [
  "auto",
  "asus",
  "lenovo",
  "dell",
  "hp",
  "acer",
  "msi",
];

export interface OemBiosProfile {
  id: OemBrandId;
  brandName: string | null;
  pillLabel: Record<UiLang, string>;
  bootMenuKey: string;
  biosSetupKey: string;
  qrVmdHint: Record<UiLang, string>;
}

export const OEM_BIOS_PROFILES: Record<OemBrandId, OemBiosProfile> = {
  auto: {
    id: "auto",
    brandName: null,
    pillLabel: { en: "Auto", "zh-CN": "自动" },
    bootMenuKey: "F12 / F11 / F8 / F9",
    biosSetupKey: "F2 / Del",
    qrVmdHint: {
      en: "No SSD? BIOS -> VMD Off / AHCI",
      "zh-CN": "认不到盘? BIOS关VMD或改AHCI",
    },
  },
  asus: {
    id: "asus",
    brandName: "ASUS",
    pillLabel: { en: "ASUS", "zh-CN": "华硕" },
    bootMenuKey: "Esc / F8",
    biosSetupKey: "F2 / Del",
    qrVmdHint: {
      en: "F7 -> Advanced -> VMD -> Disabled",
      "zh-CN": "F7 -> Advanced -> VMD 设为关闭",
    },
  },
  lenovo: {
    id: "lenovo",
    brandName: "Lenovo",
    pillLabel: { en: "Lenovo", "zh-CN": "联想" },
    bootMenuKey: "F12 / Fn+F12",
    biosSetupKey: "F2 / Fn+F2",
    qrVmdHint: {
      en: "F2 -> Configuration -> Storage -> AHCI",
      "zh-CN": "F2 -> Configuration -> Storage 改AHCI",
    },
  },
  dell: {
    id: "dell",
    brandName: "Dell",
    pillLabel: { en: "Dell", "zh-CN": "戴尔" },
    bootMenuKey: "F12",
    biosSetupKey: "F2",
    qrVmdHint: {
      en: "F2 -> Storage -> AHCI/NVMe",
      "zh-CN": "F2 -> Storage 改 AHCI/NVMe",
    },
  },
  hp: {
    id: "hp",
    brandName: "HP",
    pillLabel: { en: "HP", "zh-CN": "惠普" },
    bootMenuKey: "F9 / Esc",
    biosSetupKey: "F10",
    qrVmdHint: {
      en: "F10 -> System Config -> VMD Off",
      "zh-CN": "F10 -> 系统配置关闭 VMD",
    },
  },
  acer: {
    id: "acer",
    brandName: "Acer",
    pillLabel: { en: "Acer", "zh-CN": "宏碁" },
    bootMenuKey: "F12",
    biosSetupKey: "F2",
    qrVmdHint: {
      en: "F2 -> Main -> Ctrl+S -> VMD Off",
      "zh-CN": "F2 -> Main 按 Ctrl+S 关闭 VMD",
    },
  },
  msi: {
    id: "msi",
    brandName: "MSI",
    pillLabel: { en: "MSI", "zh-CN": "微星" },
    bootMenuKey: "F11",
    biosSetupKey: "Del",
    qrVmdHint: {
      en: "Del -> Settings -> VMD Off",
      "zh-CN": "Del -> Settings 关闭 VMD",
    },
  },
};

export function detectOemBrand(preflight: HostPreflightReport | null): OemBrandId {
  const m = (preflight?.system_manufacturer ?? "").toLowerCase();
  if (m.includes("asus") || m.includes("asustek")) return "asus";
  if (m.includes("lenovo") || m.includes("think")) return "lenovo";
  if (m.includes("dell")) return "dell";
  if (m.includes("hp") || m.includes("hewlett")) return "hp";
  if (m.includes("acer")) return "acer";
  if (m.includes("msi") || m.includes("micro-star")) return "msi";
  return "auto";
}
