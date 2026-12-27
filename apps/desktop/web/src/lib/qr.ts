import qrcode from "qrcode-generator";
import type { UiLang } from "../i18n/index.ts";

export const QR_MAX_UTF8_BYTES = 220;
export const QR_URL_MAX_UTF8_BYTES = 458;

const utf8Encoder = new TextEncoder();

qrcode.stringToBytes = (str: string): number[] =>
  Array.from(utf8Encoder.encode(str));

export function encodeQrMatrix(
  text: string,
  ecc: "L" | "M" | "Q" | "H" = "M",
  maxBytes = ecc === "L" ? QR_URL_MAX_UTF8_BYTES : QR_MAX_UTF8_BYTES,
): boolean[][] | null {
  const payload = text || "GoForLinux";
  if (utf8Encoder.encode(payload).length > maxBytes) return null;
  const qr = qrcode(0, ecc);
  qr.addData(payload, "Byte");
  qr.make();
  const count = qr.getModuleCount();
  const matrix: boolean[][] = [];
  for (let r = 0; r < count; r++) {
    const row: boolean[] = [];
    for (let c = 0; c < count; c++) row.push(qr.isDark(r, c));
    matrix.push(row);
  }
  return matrix;
}

export function renderQrSvgPath(
  text: string,
  ecc: "L" | "M" | "Q" | "H" = "M",
): { viewBoxSize: number; pathD: string } | null {
  const matrix = encodeQrMatrix(text, ecc);
  if (!matrix) return null;
  const quiet = 4;
  const n = matrix.length;
  const parts: string[] = [];
  for (let r = 0; r < n; r++) {
    for (let c = 0; c < n; c++) {
      if (matrix[r][c]) parts.push(`M${c + quiet} ${r + quiet}h1v1h-1z`);
    }
  }
  return { viewBoxSize: n + quiet * 2, pathD: parts.join("") };
}

export interface OfflineCheatSheetParams {
  distroName: string;
  username: string;
  hostname: string;
  safetyMode: "interactive_storage" | "full_wipe_unattended";
  isLinuxToGo?: boolean;
  oemBrand?: string | null;
  bootHotkey?: string | null;
  biosSetupKey?: string | null;
  vmdTip?: string | null;
  uiLang: UiLang;
}

export function buildOfflineCheatSheetText(p: OfflineCheatSheetParams): string {
  const keyHint = p.bootHotkey
    ? `${p.oemBrand ? `${p.oemBrand} ` : ""}${p.bootHotkey}`
    : "F12/F11/F8/F9";
  const menuEntry = p.isLinuxToGo
    ? "Linux To Go (Portable SSD)"
    : p.safetyMode === "full_wipe_unattended"
      ? "Full Unattended Wipe"
      : "Safe Preconfigured Install";
  const diskStep = p.isLinuxToGo
    ? p.uiLang === "zh-CN"
      ? "从外置 SSD 启动（绝不改动本机硬盘）"
      : "Boot USB SSD (host disks untouched)"
    : p.safetyMode === "full_wipe_unattended"
      ? p.uiLang === "zh-CN"
        ? "单硬盘自动重装(多盘自动暂停)"
        : "Single-disk wipe (multi-disk pauses)"
      : p.uiLang === "zh-CN"
        ? "选「在 Windows 旁安装 Ubuntu」"
        : "Pick 'Install Ubuntu alongside Windows'";

  const lines =
    p.uiLang === "zh-CN"
      ? [
          `GoForLinux: ${p.distroName}`,
          `启动键: ${keyHint}${p.biosSetupKey ? ` / BIOS:${p.biosSetupKey}` : ""}`,
          `菜单: ${menuEntry}`,
          `选盘: ${diskStep}`,
          `账号: ${p.username}@${p.hostname}`,
          ...(p.vmdTip ? [`VMD: ${p.vmdTip}`] : []),
        ]
      : [
          `GoForLinux: ${p.distroName}`,
          `Boot: ${keyHint}${p.biosSetupKey ? ` / BIOS:${p.biosSetupKey}` : ""}`,
          `Menu: ${menuEntry}`,
          `Disk: ${diskStep}`,
          `User: ${p.username}@${p.hostname}`,
          ...(p.vmdTip ? [`VMD: ${p.vmdTip}`] : []),
        ];

  let out = lines.join("\n");
  while (utf8Encoder.encode(out).length > QR_MAX_UTF8_BYTES && lines.length > 3) {
    lines.pop();
    out = lines.join("\n");
  }
  return out;
}
