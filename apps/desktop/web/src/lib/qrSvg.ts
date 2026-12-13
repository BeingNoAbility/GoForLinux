/**
 * Zero-dependency ISO/IEC 18004 QR Code Matrix & SVG Path encoder (Versions 1..14, ECC Level L,
 * Byte mode UTF-8) + Zero-Secret Offline Boot Cheat-Sheet text formatter.
 */

import type { UiLang } from "../i18n/index.ts";

interface VersionSpecL {
  version: number;
  totalDataCodewords: number;
  ecCodewordsPerBlock: number;
  group1Blocks: number;
  group1DataCodewords: number;
  group2Blocks: number;
  group2DataCodewords: number;
  alignmentCenters: number[];
}

const VERSION_SPECS_L: VersionSpecL[] = [
  {
    version: 1,
    totalDataCodewords: 19,
    ecCodewordsPerBlock: 7,
    group1Blocks: 1,
    group1DataCodewords: 19,
    group2Blocks: 0,
    group2DataCodewords: 0,
    alignmentCenters: [],
  },
  {
    version: 2,
    totalDataCodewords: 34,
    ecCodewordsPerBlock: 10,
    group1Blocks: 1,
    group1DataCodewords: 34,
    group2Blocks: 0,
    group2DataCodewords: 0,
    alignmentCenters: [6, 18],
  },
  {
    version: 3,
    totalDataCodewords: 55,
    ecCodewordsPerBlock: 15,
    group1Blocks: 1,
    group1DataCodewords: 55,
    group2Blocks: 0,
    group2DataCodewords: 0,
    alignmentCenters: [6, 22],
  },
  {
    version: 4,
    totalDataCodewords: 80,
    ecCodewordsPerBlock: 20,
    group1Blocks: 1,
    group1DataCodewords: 80,
    group2Blocks: 0,
    group2DataCodewords: 0,
    alignmentCenters: [6, 26],
  },
  {
    version: 5,
    totalDataCodewords: 108,
    ecCodewordsPerBlock: 26,
    group1Blocks: 1,
    group1DataCodewords: 108,
    group2Blocks: 0,
    group2DataCodewords: 0,
    alignmentCenters: [6, 30],
  },
  {
    version: 6,
    totalDataCodewords: 136,
    ecCodewordsPerBlock: 18,
    group1Blocks: 2,
    group1DataCodewords: 68,
    group2Blocks: 0,
    group2DataCodewords: 0,
    alignmentCenters: [6, 34],
  },
  {
    version: 7,
    totalDataCodewords: 156,
    ecCodewordsPerBlock: 20,
    group1Blocks: 2,
    group1DataCodewords: 78,
    group2Blocks: 0,
    group2DataCodewords: 0,
    alignmentCenters: [6, 22, 38],
  },
  {
    version: 8,
    totalDataCodewords: 194,
    ecCodewordsPerBlock: 24,
    group1Blocks: 2,
    group1DataCodewords: 97,
    group2Blocks: 0,
    group2DataCodewords: 0,
    alignmentCenters: [6, 24, 42],
  },
  {
    version: 9,
    totalDataCodewords: 232,
    ecCodewordsPerBlock: 30,
    group1Blocks: 2,
    group1DataCodewords: 116,
    group2Blocks: 0,
    group2DataCodewords: 0,
    alignmentCenters: [6, 26, 46],
  },
  {
    version: 10,
    totalDataCodewords: 274,
    ecCodewordsPerBlock: 18,
    group1Blocks: 2,
    group1DataCodewords: 68,
    group2Blocks: 2,
    group2DataCodewords: 69,
    alignmentCenters: [6, 28, 50],
  },
  {
    version: 11,
    totalDataCodewords: 324,
    ecCodewordsPerBlock: 20,
    group1Blocks: 4,
    group1DataCodewords: 81,
    group2Blocks: 0,
    group2DataCodewords: 0,
    alignmentCenters: [6, 30, 54],
  },
  {
    version: 12,
    totalDataCodewords: 370,
    ecCodewordsPerBlock: 24,
    group1Blocks: 2,
    group1DataCodewords: 92,
    group2Blocks: 2,
    group2DataCodewords: 93,
    alignmentCenters: [6, 32, 58],
  },
  {
    version: 13,
    totalDataCodewords: 428,
    ecCodewordsPerBlock: 26,
    group1Blocks: 4,
    group1DataCodewords: 107,
    group2Blocks: 0,
    group2DataCodewords: 0,
    alignmentCenters: [6, 34, 62],
  },
  {
    version: 14,
    totalDataCodewords: 461,
    ecCodewordsPerBlock: 30,
    group1Blocks: 3,
    group1DataCodewords: 115,
    group2Blocks: 1,
    group2DataCodewords: 116,
    alignmentCenters: [6, 26, 46, 66],
  },
];

/** Maximum UTF-8 payload byte capacity of Version 14 ECC Level L Byte-mode QR codes. */
export const QR_MAX_UTF8_BYTES = 458;

const GF_EXP = new Uint8Array(512);
const GF_LOG = new Uint8Array(256);
(() => {
  let x = 1;
  for (let i = 0; i < 255; i++) {
    GF_EXP[i] = x;
    GF_LOG[x] = i;
    x <<= 1;
    if (x & 0x100) x ^= 0x11d;
  }
  for (let i = 255; i < 512; i++) {
    GF_EXP[i] = GF_EXP[i - 255];
  }
})();

function gfMul(a: number, b: number): number {
  if (a === 0 || b === 0) return 0;
  return GF_EXP[GF_LOG[a] + GF_LOG[b]];
}

function rsGeneratorPoly(degree: number): Uint8Array {
  let poly = new Uint8Array([1]);
  for (let i = 0; i < degree; i++) {
    const next = new Uint8Array(poly.length + 1);
    const root = GF_EXP[i];
    for (let j = 0; j < poly.length; j++) {
      next[j] ^= poly[j];
      next[j + 1] ^= gfMul(poly[j], root);
    }
    poly = next;
  }
  return poly;
}

function rsRemainder(data: Uint8Array, ecLen: number): Uint8Array {
  const gen = rsGeneratorPoly(ecLen);
  const rem = new Uint8Array(ecLen);
  for (let i = 0; i < data.length; i++) {
    const factor = data[i] ^ rem[0];
    rem.copyWithin(0, 1);
    rem[ecLen - 1] = 0;
    if (factor !== 0) {
      for (let j = 0; j < ecLen; j++) {
        rem[j] ^= gfMul(gen[j + 1], factor);
      }
    }
  }
  return rem;
}

function pushBits(bits: number[], val: number, len: number): void {
  for (let i = len - 1; i >= 0; i--) {
    bits.push((val >>> i) & 1);
  }
}

function computeFormatBitsL(mask: number): number {
  const data = (0b01 << 3) | (mask & 0b111);
  let rem = data << 10;
  for (let i = 14; i >= 10; i--) {
    if ((rem >>> i) & 1) {
      rem ^= 0x537 << (i - 10);
    }
  }
  return ((data << 10) | rem) ^ 0x5412;
}

function computeVersionBits(version: number): number {
  let rem = version << 12;
  for (let i = 17; i >= 12; i--) {
    if ((rem >>> i) & 1) {
      rem ^= 0x1f25 << (i - 12);
    }
  }
  return (version << 12) | rem;
}

function maskBit(mask: number, row: number, col: number): boolean {
  switch (mask) {
    case 0:
      return (row + col) % 2 === 0;
    case 1:
      return row % 2 === 0;
    case 2:
      return col % 3 === 0;
    case 3:
      return (row + col) % 3 === 0;
    case 4:
      return (Math.floor(row / 2) + Math.floor(col / 3)) % 2 === 0;
    case 5:
      return ((row * col) % 2) + ((row * col) % 3) === 0;
    case 6:
      return (((row * col) % 2) + ((row * col) % 3)) % 2 === 0;
    default:
      return (((row + col) % 2) + ((row * col) % 3)) % 2 === 0;
  }
}

function penaltyScore(modules: boolean[][]): number {
  const n = modules.length;
  let score = 0;
  for (let r = 0; r < n; r++) {
    let runLen = 1;
    for (let c = 1; c < n; c++) {
      if (modules[r][c] === modules[r][c - 1]) {
        runLen++;
        if (runLen === 5) score += 3;
        else if (runLen > 5) score += 1;
      } else {
        runLen = 1;
      }
    }
  }
  for (let c = 0; c < n; c++) {
    let runLen = 1;
    for (let r = 1; r < n; r++) {
      if (modules[r][c] === modules[r - 1][c]) {
        runLen++;
        if (runLen === 5) score += 3;
        else if (runLen > 5) score += 1;
      } else {
        runLen = 1;
      }
    }
  }
  for (let r = 0; r < n - 1; r++) {
    for (let c = 0; c < n - 1; c++) {
      const v = modules[r][c];
      if (
        v === modules[r][c + 1] &&
        v === modules[r + 1][c] &&
        v === modules[r + 1][c + 1]
      ) {
        score += 3;
      }
    }
  }
  return score;
}

/**
 * Encode a UTF-8 string (up to 458 UTF-8 bytes) into a square boolean QR module matrix.
 */
export function encodeQrMatrix(text: string): boolean[][] {
  const rawBytes = new TextEncoder().encode(text);
  const spec = VERSION_SPECS_L.find((s) => {
    const countBits = s.version <= 9 ? 8 : 16;
    const maxBytes = Math.floor((s.totalDataCodewords * 8 - 4 - countBits) / 8);
    return rawBytes.length <= maxBytes;
  });
  if (!spec) {
    let trimmed = text;
    while (new TextEncoder().encode(trimmed).length > 455 && trimmed.length > 0) {
      trimmed = trimmed.slice(0, -4);
    }
    return encodeQrMatrix(trimmed);
  }

  const countBits = spec.version <= 9 ? 8 : 16;
  const bitBuf: number[] = [];
  pushBits(bitBuf, 0b0100, 4); // Byte mode
  pushBits(bitBuf, rawBytes.length, countBits);
  for (const b of rawBytes) {
    pushBits(bitBuf, b, 8);
  }
  const capacityBits = spec.totalDataCodewords * 8;
  const terminator = Math.min(4, capacityBits - bitBuf.length);
  pushBits(bitBuf, 0, terminator);
  while (bitBuf.length % 8 !== 0) {
    bitBuf.push(0);
  }
  const dataCodewords = new Uint8Array(spec.totalDataCodewords);
  for (let i = 0; i < bitBuf.length / 8; i++) {
    let byte = 0;
    for (let b = 0; b < 8; b++) {
      byte = (byte << 1) | bitBuf[i * 8 + b];
    }
    dataCodewords[i] = byte;
  }
  const padBytes = [0xec, 0x11];
  for (let i = bitBuf.length / 8, p = 0; i < spec.totalDataCodewords; i++, p++) {
    dataCodewords[i] = padBytes[p & 1];
  }

  const dataBlocks: Uint8Array[] = [];
  const ecBlocks: Uint8Array[] = [];
  let offset = 0;
  for (let i = 0; i < spec.group1Blocks; i++) {
    const blk = dataCodewords.slice(offset, offset + spec.group1DataCodewords);
    offset += spec.group1DataCodewords;
    dataBlocks.push(blk);
    ecBlocks.push(rsRemainder(blk, spec.ecCodewordsPerBlock));
  }
  for (let i = 0; i < spec.group2Blocks; i++) {
    const blk = dataCodewords.slice(offset, offset + spec.group2DataCodewords);
    offset += spec.group2DataCodewords;
    dataBlocks.push(blk);
    ecBlocks.push(rsRemainder(blk, spec.ecCodewordsPerBlock));
  }

  const interleaved: number[] = [];
  const maxDataLen = Math.max(
    spec.group1DataCodewords,
    spec.group2DataCodewords,
  );
  for (let col = 0; col < maxDataLen; col++) {
    for (const blk of dataBlocks) {
      if (col < blk.length) interleaved.push(blk[col]);
    }
  }
  for (let col = 0; col < spec.ecCodewordsPerBlock; col++) {
    for (const ec of ecBlocks) {
      interleaved.push(ec[col]);
    }
  }

  const size = spec.version * 4 + 17;
  const baseGrid: boolean[][] = Array.from({ length: size }, () =>
    Array<boolean>(size).fill(false),
  );
  const isFunc: boolean[][] = Array.from({ length: size }, () =>
    Array<boolean>(size).fill(false),
  );

  const setFunc = (r: number, c: number, dark: boolean) => {
    if (r >= 0 && r < size && c >= 0 && c < size) {
      baseGrid[r][c] = dark;
      isFunc[r][c] = true;
    }
  };

  const drawFinder = (top: number, left: number) => {
    for (let dy = -1; dy <= 7; dy++) {
      for (let dx = -1; dx <= 7; dx++) {
        const dist = Math.max(Math.abs(dx - 3), Math.abs(dy - 3));
        const dark = dy >= 0 && dy <= 6 && dx >= 0 && dx <= 6 && dist !== 2;
        setFunc(top + dy, left + dx, dark);
      }
    }
  };
  drawFinder(0, 0);
  drawFinder(0, size - 7);
  drawFinder(size - 7, 0);

  for (let i = 8; i < size - 8; i++) {
    setFunc(6, i, i % 2 === 0);
    setFunc(i, 6, i % 2 === 0);
  }

  const centers = spec.alignmentCenters;
  for (let i = 0; i < centers.length; i++) {
    for (let j = 0; j < centers.length; j++) {
      if (
        (i === 0 && j === 0) ||
        (i === 0 && j === centers.length - 1) ||
        (i === centers.length - 1 && j === 0)
      ) {
        continue;
      }
      const cr = centers[i];
      const cc = centers[j];
      for (let dy = -2; dy <= 2; dy++) {
        for (let dx = -2; dx <= 2; dx++) {
          setFunc(cr + dy, cc + dx, Math.max(Math.abs(dx), Math.abs(dy)) !== 1);
        }
      }
    }
  }

  for (let i = 0; i <= 8; i++) {
    if (i !== 6) {
      setFunc(8, i, false);
      setFunc(i, 8, false);
    }
  }
  for (let i = 0; i < 8; i++) {
    setFunc(8, size - 1 - i, false);
    setFunc(size - 1 - i, 8, false);
  }
  setFunc(size - 8, 8, true);

  if (spec.version >= 7) {
    const vbits = computeVersionBits(spec.version);
    for (let i = 0; i < 18; i++) {
      const bit = ((vbits >>> i) & 1) === 1;
      const a = size - 11 + (i % 3);
      const b = Math.floor(i / 3);
      setFunc(b, a, bit);
      setFunc(a, b, bit);
    }
  }

  const streamBits: number[] = [];
  for (const cw of interleaved) {
    pushBits(streamBits, cw, 8);
  }

  let bitIdx = 0;
  for (let right = size - 1; right >= 1; right -= 2) {
    if (right === 6) right = 5;
    for (let vert = 0; vert < size; vert++) {
      const upward = ((size - 1 - right) & 2) === 0;
      const r = upward ? size - 1 - vert : vert;
      for (let j = 0; j < 2; j++) {
        const c = right - j;
        if (!isFunc[r][c]) {
          baseGrid[r][c] =
            bitIdx < streamBits.length ? streamBits[bitIdx] === 1 : false;
          bitIdx++;
        }
      }
    }
  }

  const writeFormatInfo = (grid: boolean[][], mask: number) => {
    const bits = computeFormatBitsL(mask);
    for (let i = 0; i <= 5; i++) grid[8][i] = ((bits >>> (14 - i)) & 1) === 1;
    grid[8][7] = ((bits >>> 8) & 1) === 1;
    grid[8][8] = ((bits >>> 7) & 1) === 1;
    grid[7][8] = ((bits >>> 6) & 1) === 1;
    for (let i = 9; i < 15; i++) {
      grid[14 - i][8] = ((bits >>> (14 - i)) & 1) === 1;
    }
    for (let i = 0; i < 8; i++) {
      grid[8][size - 1 - i] = ((bits >>> i) & 1) === 1;
    }
    for (let i = 8; i < 15; i++) {
      grid[size - 15 + i][8] = ((bits >>> i) & 1) === 1;
    }
    grid[size - 8][8] = true;
  };

  let bestGrid = baseGrid;
  let bestPenalty = Number.POSITIVE_INFINITY;
  for (let mask = 0; mask < 8; mask++) {
    const candidate = baseGrid.map((row, r) =>
      row.map((val, c) => (!isFunc[r][c] && maskBit(mask, r, c) ? !val : val)),
    );
    writeFormatInfo(candidate, mask);
    const pen = penaltyScore(candidate);
    if (pen < bestPenalty) {
      bestPenalty = pen;
      bestGrid = candidate;
    }
  }
  return bestGrid;
}

/**
 * Convert a QR boolean matrix into a single crisp SVG `<path d="..." />` string + viewBox size
 * (including a 2-module quiet zone around the symbol).
 */
export function renderQrSvgPath(text: string): {
  viewBoxSize: number;
  pathD: string;
} {
  const matrix = encodeQrMatrix(text);
  const quiet = 2;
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
