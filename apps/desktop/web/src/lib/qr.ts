/**
 * Standards-compliant ISO/IEC 18004 QR Code SVG encoder powered by `qrcode-generator`
 * (UTF-8 Byte mode with standard 4-module quiet zone) + Zero-Secret Offline Boot Cheat-Sheet
 * text formatter (ECC Level M, <= 220 bytes for ultra-crisp 168px monitor scanning).
 */

import qrcode from "qrcode-generator";
import type { UiLang } from "../i18n/index.ts";

/** Safe UTF-8 payload byte budget for crisp phone-scannable ECC Level M cheat-sheet QR codes. */
export const QR_MAX_UTF8_BYTES = 220;
/** Higher byte budget for URL recipe handoff QR codes (ECC Level L). */
export const QR_URL_MAX_UTF8_BYTES = 458;

const utf8Encoder = new TextEncoder();

// Ensure `qrcode-generator` always encodes strings as exact UTF-8 byte arrays (critical for CJK).
qrcode.stringToBytes = (str: string): number[] =>
  Array.from(utf8Encoder.encode(str));

/**
 * Encode a UTF-8 string into a square boolean QR module matrix (default ECC Level M).
 *
 * Returns `null` when `text` exceeds `maxBytes` rather than silently truncating and corrupting
 * `#r=` base64url recipe links.
 */
export function encodeQrMatrix(
  text: string,
  ecc: "L" | "M" | "Q" | "H" = "M",
  maxBytes = ecc === "L" ? QR_URL_MAX_UTF8_BYTES : QR_MAX_UTF8_BYTES,
): boolean[][] | null {
  const payload = text || "GoForLinux";
  if (utf8Encoder.encode(payload).length > maxBytes) {
    return null;
  }
  const qr = qrcode(0, ecc);
  qr.addData(payload, "Byte");
  qr.make();
  const count = qr.getModuleCount();
  const matrix: boolean[][] = [];
  for (let r = 0; r < count; r++) {
    const row: boolean[] = [];
    for (let c = 0; c < count; c++) {
      row.push(qr.isDark(r, c));
    }
    matrix.push(row);
  }
  return matrix;
}

/**
 * Convert a QR boolean matrix into a single crisp SVG `<path d="..." />` string + viewBox size
 * including the ISO/IEC 18004 standard 4-module quiet zone around the symbol.
 * Returns `null` if the payload exceeds QR byte capacity for the chosen ECC level.
 */
export function renderQrSvgPath(
  text: string,
  ecc: "L" | "M" | "Q" | "H" = "M",
): {
  viewBoxSize: number;
  pathD: string;
} | null {
  const matrix = encodeQrMatrix(text, ecc);
  if (!matrix) {
    return null;
  }
  const quiet = 4;
  const n = matrix.length;
  const parts: string[] = [];
  for (let r = 0; r < n; r++) {
    for (let c = 0; c < n; c++) {
      if (matrix[r][c]) {
        parts.push(`M${c + quiet} ${r + quiet}h1v1h-1z`);
      }
    }
  }
  return {
    viewBoxSize: n + quiet * 2,
    pathD: parts.join(""),
  };
}

export interface OfflineCheatSheetParams {
  distroId?: string;
  distroName: string;
  username: string;
  hostname: string;
  safetyMode: "interactive_storage" | "full_wipe_unattended";
  isLinuxToGo?: boolean;
  outputMode?:
    | "usb_uefi"
    | "linux_to_go"
    | "ventoy_bundle"
    | "virtual_usb_image"
    | "vm_seed";
  showWindowsFormatPopupWarning?: boolean;
  oemBrand?: string | null;
  bootHotkey?: string | null;
  biosSetupKey?: string | null;
  vmdTip?: string | null;
  targetLocale?: string | null;
  uiLang: UiLang;
}

/**
 * Return exact installer disk-picker wording matching the **target OS language** (so a user
 * installing Ubuntu in Simplified Chinese sees the exact Chinese button text rendered by Subiquity,
 * while an English OS install shows the exact English button text).
 */
export function getInstallerDiskStepGuidance(
  distroIdOrName: string,
  safetyMode: "interactive_storage" | "full_wipe_unattended",
  uiLang: UiLang,
  isLinuxToGo = false,
  targetLocale?: string | null,
): string {
  if (isLinuxToGo) {
    switch (uiLang) {
      case "zh-CN":
        return "开机进启动菜单选外置固态硬盘，无需安装";
      case "ja-JP":
        return "起動メニューで外付けSSDを選択(内蔵ドライブ保護)";
      case "ko-KR":
        return "부팅 메뉴에서 외장 SSD 선택 (내장 디스크 미접촉)";
      default:
        return "Pick portable SSD in Boot Menu (host disks untouched)";
    }
  }
  if (safetyMode === "full_wipe_unattended") {
    switch (uiLang) {
      case "zh-CN":
        return "单硬盘自动清盘安装（多盘自动退回手动选盘）";
      case "ja-JP":
        return "単一ディスク自動消去（複数時は手動確認）";
      case "ko-KR":
        return "단일 디스크 자동 초기화 (다중 디스크는 수동 확인)";
      default:
        return "Unattended single-disk wipe (multi-disk pauses)";
    }
  }

  const lower = distroIdOrName.toLowerCase();
  const isAnaconda = lower.includes("fedora") || lower.includes("bazzite");
  const loc = (targetLocale ?? "").toLowerCase();
  const ubuntuTargetIsZh = loc.startsWith("zh_cn") || (!loc && uiLang === "zh-CN");
  const ubuntuTargetIsJa = loc.startsWith("ja_") || (!loc && uiLang === "ja-JP");
  const ubuntuTargetIsKo = loc.startsWith("ko_") || (!loc && uiLang === "ko-KR");

  if (isAnaconda) {
    switch (uiLang) {
      case "zh-CN":
        return loc.startsWith("zh_")
          ? "勾选内置SSD + 选「自动」(勿点释放空间)"
          : "勾选内置SSD + 选 Automatic (勿点释放空间)";
      case "ja-JP":
        return "内蔵SSD選択 + 自動 / Automatic (領域解放は押さない)";
      case "ko-KR":
        return "내장 SSD 선택 + 자동 / Automatic";
      default:
        return "Select internal SSD + Automatic (uses free space)";
    }
  }

  // Ubuntu Subiquity exact button wording matching target installer language
  if (ubuntuTargetIsZh) {
    return uiLang === "zh-CN"
      ? "选「在 Windows Boot Manager 旁安装 Ubuntu」"
      : "Pick '在 Windows Boot Manager 旁安装 Ubuntu'";
  }
  if (ubuntuTargetIsJa) {
    return uiLang === "ja-JP"
      ? "「Windows Boot Manager とは別に Ubuntu をインストール」を選択"
      : "Pick 'Windows Boot Manager とは別に Ubuntu をインストール'";
  }
  if (ubuntuTargetIsKo) {
    return uiLang === "ko-KR"
      ? "'Windows Boot Manager와 함께 Ubuntu 설치' 선택"
      : "Pick 'Windows Boot Manager와 함께 Ubuntu 설치'";
  }
  switch (uiLang) {
    case "zh-CN":
      return "选「Install Ubuntu alongside Windows Boot Manager」";
    case "ja-JP":
      return "「Install Ubuntu alongside Windows Boot Manager」を選択";
    case "ko-KR":
      return "'Install Ubuntu alongside Windows Boot Manager' 선택";
    default:
      return "Pick 'Install Ubuntu alongside Windows Boot Manager'";
  }
}

/**
 * Build a compact (<= 220 UTF-8 bytes), 100% secret-free offline plain-text cheat-sheet encoded
 * into the ECC Level M QR code. Never includes passwords, Wi-Fi keys, or proxy credentials.
 */
export function buildOfflineCheatSheetText(p: OfflineCheatSheetParams): string {
  const effectiveMode =
    p.outputMode ?? (p.isLinuxToGo ? "linux_to_go" : "usb_uefi");
  const isToGo = Boolean(p.isLinuxToGo) || effectiveMode === "linux_to_go";
  const isVentoy = effectiveMode === "ventoy_bundle";
  const showWinFormatTip =
    p.showWindowsFormatPopupWarning !== false &&
    (effectiveMode === "usb_uefi" || effectiveMode === "linux_to_go");
  const cleanVmd = !isToGo ? p.vmdTip?.trim() || "" : "";

  const keyHint = p.bootHotkey
    ? `${p.oemBrand ? `${p.oemBrand} ` : ""}${p.bootHotkey}`
    : "F12/F11/F8/F9";
  const diskStep = getInstallerDiskStepGuidance(
    p.distroId ?? p.distroName,
    p.safetyMode,
    p.uiLang,
    isToGo,
    p.targetLocale,
  );
  const shortDistro = p.distroName.replace(" Plasma Desktop", "");
  const menuEntry = isVentoy
    ? p.safetyMode === "full_wipe_unattended"
      ? "Ventoy -> ISO -> Full Wipe YAML"
      : "Ventoy -> ISO -> Safe Install YAML"
    : p.safetyMode === "full_wipe_unattended"
      ? "Full Unattended Wipe"
      : "Safe Preconfigured Install";

  const lines =
    p.uiLang === "zh-CN"
      ? [
          `GoForLinux: ${shortDistro}`,
          `启动键: ${keyHint}${p.biosSetupKey ? ` / BIOS:${p.biosSetupKey}` : ""}`,
          ...(isToGo ? [] : [`菜单: ${menuEntry}`]),
          `选盘: ${diskStep}`,
          `账号: ${p.username}@${p.hostname}`,
          ...(cleanVmd ? [`VMD: ${cleanVmd}`] : []),
          ...(showWinFormatTip ? [`注意: Win弹格式化点取消!`] : []),
        ]
      : p.uiLang === "ja-JP"
        ? [
            `GoForLinux: ${shortDistro}`,
            `起動キー: ${keyHint}${p.biosSetupKey ? ` / BIOS:${p.biosSetupKey}` : ""}`,
            ...(isToGo ? [] : [`メニュー: ${menuEntry}`]),
            `手順: ${diskStep}`,
            `ID: ${p.username}@${p.hostname}`,
            ...(cleanVmd ? [`VMD: ${cleanVmd}`] : []),
            ...(showWinFormatTip ? [`注意: フォーマット通知はキャンセル`] : []),
          ]
        : p.uiLang === "ko-KR"
          ? [
              `GoForLinux: ${shortDistro}`,
              `부팅키: ${keyHint}${p.biosSetupKey ? ` / BIOS:${p.biosSetupKey}` : ""}`,
              ...(isToGo ? [] : [`메뉴: ${menuEntry}`]),
              `디스크: ${diskStep}`,
              `계정: ${p.username}@${p.hostname}`,
              ...(cleanVmd ? [`VMD: ${cleanVmd}`] : []),
              ...(showWinFormatTip ? [`주의: 포맷 팝업 취소!`] : []),
            ]
          : [
              `GoForLinux: ${shortDistro}`,
              `Boot: ${keyHint}${p.biosSetupKey ? ` / BIOS:${p.biosSetupKey}` : ""}`,
              ...(isToGo ? [] : [`Menu: ${menuEntry}`]),
              `Disk: ${diskStep}`,
              `User: ${p.username}@${p.hostname}`,
              ...(cleanVmd ? [`VMD: ${cleanVmd}`] : []),
              ...(showWinFormatTip ? [`Tip: Cancel Win Format popup!`] : []),
            ];

  let out = lines.join("\n");
  while (utf8Encoder.encode(out).length > QR_MAX_UTF8_BYTES && lines.length > 3) {
    // Drop least-critical trailing line first (format tip before VMD) so boot key, account,
    // and OEM VMD guidance stay intact inside the 220-byte QR budget.
    lines.pop();
    out = lines.join("\n");
  }
  return out;
}
