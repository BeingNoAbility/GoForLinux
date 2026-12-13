/**
 * Standards-compliant ISO/IEC 18004 QR Code SVG encoder powered by `qrcode-generator`
 * (UTF-8 Byte mode with standard 4-module quiet zone) + Zero-Secret Offline Boot Cheat-Sheet
 * text formatter.
 */

import qrcode from "qrcode-generator";
import type { UiLang } from "../i18n/index.ts";

/** Safe UTF-8 payload byte budget for crisp phone-scannable ECC Level L QR codes. */
export const QR_MAX_UTF8_BYTES = 458;

const utf8Encoder = new TextEncoder();

// Ensure `qrcode-generator` always encodes strings as exact UTF-8 byte arrays (critical for CJK).
qrcode.stringToBytes = (str: string): number[] => Array.from(utf8Encoder.encode(str));

/**
 * Encode a UTF-8 string into a square boolean QR module matrix using ECC Level L.
 */
export function encodeQrMatrix(text: string): boolean[][] {
  let payload = text;
  while (utf8Encoder.encode(payload).length > QR_MAX_UTF8_BYTES && payload.length > 0) {
    payload = payload.slice(0, -4);
  }
  const qr = qrcode(0, "L");
  qr.addData(payload || "GoForLinux", "Byte");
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
 */
export function renderQrSvgPath(text: string): {
  viewBoxSize: number;
  pathD: string;
} {
  const matrix = encodeQrMatrix(text);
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
  oemBrand?: string | null;
  bootHotkey?: string | null;
  biosSetupKey?: string | null;
  vmdTip?: string | null;
  uiLang: UiLang;
}

/**
 * Return exact installer disk-picker wording for Ubuntu Subiquity vs Fedora/Bazzite Anaconda
 * (or zero-installer roaming guidance for Linux To Go portable SSDs).
 */
export function getInstallerDiskStepGuidance(
  distroIdOrName: string,
  safetyMode: "interactive_storage" | "full_wipe_unattended",
  uiLang: UiLang,
  isLinuxToGo = false,
): string {
  if (isLinuxToGo) {
    switch (uiLang) {
      case "zh-CN":
        return "免安装随身系统(自动扩容SSD,零触碰本机硬盘)";
      case "ja-JP":
        return "インストール不要・SSD自動拡張(内蔵ドライブ保護)";
      case "ko-KR":
        return "설치 불필요·외장 SSD 자동 확장(내장 디스크 미접촉)";
      default:
        return "Plug & boot portable SSD (host disks untouched)";
    }
  }
  if (safetyMode === "full_wipe_unattended") {
    switch (uiLang) {
      case "zh-CN":
        return "单硬盘自动清盘安装（多盘自动退回手动选盘）";
      case "ja-JP":
        return "単一ディスク自動消去インストール（複数時は手動確認）";
      case "ko-KR":
        return "단일 디스크 자동 초기화 설치 (다중 디스크는 수동 확인)";
      default:
        return "Unattended single-disk wipe (multi-disk pauses)";
    }
  }
  const lower = distroIdOrName.toLowerCase();
  const isAnaconda = lower.includes("fedora") || lower.includes("bazzite");
  switch (uiLang) {
    case "zh-CN":
      return isAnaconda
        ? "勾内置SSD+选Automatic(勿点释放空间!)"
        : "选 Install Ubuntu alongside Windows Boot Manager";
    case "ja-JP":
      return isAnaconda
        ? "内蔵SSDを選択+Automatic(領域解放は押さない!)"
        : "Install Ubuntu alongside Windows Boot Manager を選択";
    case "ko-KR":
      return isAnaconda
        ? "내장 SSD 선택 + Automatic (공간 확보 클릭 금지!)"
        : "Install Ubuntu alongside Windows Boot Manager 선택";
    default:
      return isAnaconda
        ? "Select internal SSD + Automatic (uses free space)"
        : "Pick 'Install Ubuntu alongside Windows Boot Manager'";
  }
}

/**
 * Build a compact, 100% secret-free offline plain-text cheat-sheet encoded into the local QR code.
 * Never includes passwords, Wi-Fi keys, or proxy credentials, and stays strictly within QR byte capacity.
 */
export function buildOfflineCheatSheetText(p: OfflineCheatSheetParams): string {
  const keyHint = p.bootHotkey
    ? `${p.oemBrand ? `${p.oemBrand}: ` : ""}${p.bootHotkey}`
    : "F12 / F11 / F8 / F9 / Esc";
  const diskStep = getInstallerDiskStepGuidance(
    p.distroId ?? p.distroName,
    p.safetyMode,
    p.uiLang,
    Boolean(p.isLinuxToGo),
  );
  const menuEntry = p.isLinuxToGo
    ? "Linux To Go Portable SSD"
    : p.safetyMode === "full_wipe_unattended"
      ? "Full Unattended Wipe"
      : "Safe Preconfigured Install";
  const cleanVmd = p.vmdTip?.trim() || null;

  if (p.uiLang === "zh-CN") {
    return [
      `[GoForLinux 装机卡]`,
      `系统: ${p.distroName}`,
      `热键: ${keyHint}${p.biosSetupKey ? ` (BIOS: ${p.biosSetupKey})` : " (或Win按Shift重启)"}`,
      ...(cleanVmd ? [`VMD: ${cleanVmd}`] : []),
      `菜单: ${menuEntry}`,
      `选盘: ${diskStep}`,
      `账号: ${p.username}@${p.hostname}`,
      `防坑: Win若弹"格式化"务必点取消!`,
    ].join("\n");
  }
  if (p.uiLang === "ja-JP") {
    return [
      `[GoForLinux 起動メモ]`,
      `OS: ${p.distroName}`,
      `起動キー: ${keyHint}${p.biosSetupKey ? ` (BIOS: ${p.biosSetupKey})` : " (Shift+再起動も可)"}`,
      ...(cleanVmd ? [`VMD: ${cleanVmd}`] : []),
      `メニュー: ${menuEntry}`,
      `ディスク: ${diskStep}`,
      `アカウント: ${p.username}@${p.hostname}`,
      `注意: Windowsの「フォーマット」通知はキャンセル!`,
    ].join("\n");
  }
  if (p.uiLang === "ko-KR") {
    return [
      `[GoForLinux 부팅 카드]`,
      `OS: ${p.distroName}`,
      `부팅 키: ${keyHint}${p.biosSetupKey ? ` (BIOS: ${p.biosSetupKey})` : " (또는 Shift+다시 시작)"}`,
      ...(cleanVmd ? [`VMD: ${cleanVmd}`] : []),
      `메뉴: ${menuEntry}`,
      `디스크: ${diskStep}`,
      `계정: ${p.username}@${p.hostname}`,
      `주의: Windows '디스크 포맷' 팝업은 반드시 취소!`,
    ].join("\n");
  }
  return [
    `[GoForLinux Boot Card]`,
    `OS: ${p.distroName}`,
    `Boot Key: ${keyHint}${p.biosSetupKey ? ` (BIOS: ${p.biosSetupKey})` : " (or Shift+Restart)"}`,
    ...(cleanVmd ? [`VMD: ${cleanVmd}`] : []),
    `Menu: ${menuEntry}`,
    `Disk: ${diskStep}`,
    `User: ${p.username}@${p.hostname}`,
    `Tip: Dismiss any Windows "Format disk" popup!`,
  ].join("\n");
}
