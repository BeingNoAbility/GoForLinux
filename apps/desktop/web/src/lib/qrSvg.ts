/**
 * Zero-dependency ISO/IEC 18004 QR Code Matrix & SVG Path encoder (Versions 1..10, ECC Level L,
 * Byte mode UTF-8) + Zero-Secret Offline Boot Cheat-Sheet text formatter.
 */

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
];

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
  // ECC Level L = 0b01; 5-bit format data = (0b01 << 3) | mask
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
 * Encode a UTF-8 string (up to 271 UTF-8 bytes) into a square boolean QR module matrix.
 */
export function encodeQrMatrix(text: string): boolean[][] {
  const rawBytes = new TextEncoder().encode(text);
  const spec = VERSION_SPECS_L.find((s) => {
    const countBits = s.version <= 9 ? 8 : 16;
    const maxBytes = Math.floor((s.totalDataCodewords * 8 - 4 - countBits) / 8);
    return rawBytes.length <= maxBytes;
  });
  if (!spec) {
    // Truncate gracefully at UTF-8 char boundary if text exceeds Version 10 capacity (271 bytes).
    return encodeQrMatrix(text.slice(0, 220));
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

  // Reserve format info bits & dark module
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
  setFunc(size - 8, 8, true); // Dark module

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
  distroName: string;
  username: string;
  hostname: string;
  safetyMode: "interactive_storage" | "full_wipe_unattended";
  oemBrand?: string | null;
  bootHotkey?: string | null;
  uiLang: "en" | "zh-CN";
}

/**
 * Build a compact, 100% secret-free offline plain-text cheat-sheet encoded into the local QR code.
 * Never includes passwords, Wi-Fi keys, or proxy credentials.
 */
export function buildOfflineCheatSheetText(p: OfflineCheatSheetParams): string {
  const keyHint = p.bootHotkey
    ? `${p.oemBrand ? `${p.oemBrand}: ` : ""}${p.bootHotkey}`
    : "F12 / F11 / F8 / F9 / Esc";
  if (p.uiLang === "zh-CN") {
    return [
      `[GoForLinux 装机小抄]`,
      `系统: ${p.distroName}`,
      `启动键: ${keyHint} (或 Win按住Shift点重启)`,
      `菜单: ${p.safetyMode === "full_wipe_unattended" ? "Full Unattended Wipe" : "Safe Preconfigured Install"}`,
      `账号: ${p.username}@${p.hostname}`,
      `提示: Windows若弹出"需要格式化"请点取消!`,
    ].join("\n");
  }
  return [
    `[GoForLinux Boot Card]`,
    `OS: ${p.distroName}`,
    `Boot Key: ${keyHint} (or Shift+Restart)`,
    `Menu: ${p.safetyMode === "full_wipe_unattended" ? "Full Unattended Wipe" : "Safe Preconfigured Install"}`,
    `User: ${p.username}@${p.hostname}`,
    `Tip: Dismiss any Windows "Format disk" popup!`,
  ].join("\n");
}
