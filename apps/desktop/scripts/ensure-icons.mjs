#!/usr/bin/env node
import fs from "node:fs";
import path from "node:path";
import zlib from "node:zlib";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const iconsDir = path.resolve(__dirname, "../src-tauri/icons");

const CRC_TABLE = new Uint32Array(256);
for (let n = 0; n < 256; n++) {
  let c = n;
  for (let k = 0; k < 8; k++) {
    c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
  }
  CRC_TABLE[n] = c >>> 0;
}

function crc32(buf) {
  let c = 0xffffffff;
  for (let i = 0; i < buf.length; i++) {
    c = CRC_TABLE[(c ^ buf[i]) & 0xff] ^ (c >>> 8);
  }
  return (c ^ 0xffffffff) >>> 0;
}

function pngChunk(type, data) {
  const typeBuf = Buffer.from(type, "ascii");
  const lenBuf = Buffer.alloc(4);
  lenBuf.writeUInt32BE(data.length, 0);
  const body = Buffer.concat([typeBuf, data]);
  const crcBuf = Buffer.alloc(4);
  crcBuf.writeUInt32BE(crc32(body), 0);
  return Buffer.concat([lenBuf, body, crcBuf]);
}

function sdRoundedBox(px, py, cx, cy, halfW, halfH, r) {
  const qx = Math.abs(px - cx) - (halfW - r);
  const qy = Math.abs(py - cy) - (halfH - r);
  return Math.hypot(Math.max(qx, 0), Math.max(qy, 0)) + Math.min(Math.max(qx, qy), 0) - r;
}

function inLaunchpadGWhite(ux, uy) {
  // Exact set-theoretic match to the single-contour Launchpad G path in `icon.svg`:
  //   G bowl center (248, 268), R_out = 136, R_in = 102 (stroke weight W = 34)
  //   Crossbar: x >= 248, y in [268, 302], clipped cleanly to outer circle (dist <= 136)
  //   45 deg shaft: |x + y - 516| <= 17 * sqrt(2) bounded by x in [248, 378], y in [138, 268]
  //   Arrowhead: top [284..378] x [138..172], right [344..378] x [138..232]
  const cx = 248;
  const cy = 268;
  const dx = ux - cx;
  const dy = uy - cy;
  const dist = Math.hypot(dx, dy);

  const onGArc = dist >= 102 && dist <= 136 && !(dx > 0 && dy < 0);
  const onCrossbar = ux >= cx && uy >= cy && uy <= cy + 34 && dist <= 136;
  const onShaft =
    ux >= cx &&
    ux <= 378 &&
    uy >= 138 &&
    uy <= cy &&
    Math.abs(ux + uy - 516) <= 17 * Math.SQRT2;
  const onArrowTop = ux >= 284 && ux <= 378 && uy >= 138 && uy <= 172;
  const onArrowRight = ux >= 344 && ux <= 378 && uy >= 138 && uy <= 232;

  return onGArc || onCrossbar || onShaft || onArrowTop || onArrowRight;
}

function sampleIconPixel(ux, uy) {
  const distOuter = sdRoundedBox(ux, uy, 256, 256, 232, 232, 112);
  if (distOuter > 0) {
    return [0, 0, 0, 0];
  }

  // Diagonal gradient from upper-right vibrant teal (#14B8A6) through #0E7C73 to deep teal (#084C47)
  const tRaw = ((468 - ux) * 0.5 + (uy - 36) * 0.5) / 440;
  const t = Math.max(0, Math.min(1, tRaw));
  let r;
  let g;
  let b;
  if (t <= 0.52) {
    const k = t / 0.52;
    r = 20 + (14 - 20) * k;
    g = 184 + (124 - 184) * k;
    b = 166 + (115 - 166) * k;
  } else {
    const k = (t - 0.52) / 0.48;
    r = 14 + (8 - 14) * k;
    g = 124 + (76 - 124) * k;
    b = 115 + (71 - 115) * k;
  }

  // Subtle studio inner rim highlight (x=40..472, rx=98, stroke=3.5, opacity=0.18)
  const distInner = Math.abs(sdRoundedBox(ux, uy, 256, 256, 216, 216, 98));
  if (distInner <= 1.75) {
    const rimA = 0.18;
    r = r * (1 - rimA) + 255 * rimA;
    g = g * (1 - rimA) + 255 * rimA;
    b = b * (1 - rimA) + 255 * rimA;
  }

  // Warm Ubuntu amber-orange glow + solid spark dot at (412, 104)
  const sparkDist = Math.hypot(ux - 412, uy - 104);
  if (sparkDist < 40) {
    const glowA = 0.55 * (1 - sparkDist / 40);
    r = r * (1 - glowA) + 249 * glowA;
    g = g * (1 - glowA) + 115 * glowA;
    b = b * (1 - glowA) + 22 * glowA;
  }
  if (sparkDist <= 18) {
    return [249, 115, 22, 255];
  }

  if (inLaunchpadGWhite(ux, uy)) {
    return [255, 255, 255, 255];
  }

  return [r, g, b, 255];
}

function renderRgbaPng(size) {
  const raw = Buffer.alloc(size * (1 + size * 4));
  // 4x4 supersampling for crisp anti-aliased edges at every icon resolution (32px..512px)
  const ss = size <= 64 ? 4 : 2;
  const invSamples = 1 / (ss * ss);
  const scale = 512 / size;

  for (let y = 0; y < size; y++) {
    const rowOffset = y * (1 + size * 4);
    raw[rowOffset] = 0;
    for (let x = 0; x < size; x++) {
      let accR = 0;
      let accG = 0;
      let accB = 0;
      let accA = 0;
      for (let sy = 0; sy < ss; sy++) {
        const uy = (y + (sy + 0.5) / ss) * scale;
        for (let sx = 0; sx < ss; sx++) {
          const ux = (x + (sx + 0.5) / ss) * scale;
          const [sr, sg, sb, sa] = sampleIconPixel(ux, uy);
          const a = sa / 255;
          accR += sr * a;
          accG += sg * a;
          accB += sb * a;
          accA += a;
        }
      }
      const off = rowOffset + 1 + x * 4;
      const outA = accA * invSamples;
      if (outA <= 0.001) {
        raw[off] = 0;
        raw[off + 1] = 0;
        raw[off + 2] = 0;
        raw[off + 3] = 0;
      } else {
        raw[off] = Math.min(255, Math.round(accR / accA));
        raw[off + 1] = Math.min(255, Math.round(accG / accA));
        raw[off + 2] = Math.min(255, Math.round(accB / accA));
        raw[off + 3] = Math.min(255, Math.round(outA * 255));
      }
    }
  }

  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(size, 0);
  ihdr.writeUInt32BE(size, 4);
  ihdr[8] = 8; // bit depth
  ihdr[9] = 6; // RGBA
  ihdr[10] = 0;
  ihdr[11] = 0;
  ihdr[12] = 0;

  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    pngChunk("IHDR", ihdr),
    pngChunk("IDAT", zlib.deflateSync(raw, { level: 9 })),
    pngChunk("IEND", Buffer.alloc(0)),
  ]);
}

function buildIco(entries) {
  const header = Buffer.alloc(6);
  header.writeUInt16LE(0, 0);
  header.writeUInt16LE(1, 2);
  header.writeUInt16LE(entries.length, 4);

  const dir = Buffer.alloc(16 * entries.length);
  let dataOffset = 6 + dir.length;
  entries.forEach(({ size, png }, idx) => {
    const base = idx * 16;
    dir[base] = size >= 256 ? 0 : size;
    dir[base + 1] = size >= 256 ? 0 : size;
    dir[base + 2] = 0;
    dir[base + 3] = 0;
    dir.writeUInt16LE(1, base + 4);
    dir.writeUInt16LE(32, base + 6);
    dir.writeUInt32LE(png.length, base + 8);
    dir.writeUInt32LE(dataOffset, base + 12);
    dataOffset += png.length;
  });

  return Buffer.concat([header, dir, ...entries.map((e) => e.png)]);
}

/**
 * Build a spec-compliant Apple Icon Image (`icon.icns`) container:
 * - 8-byte file header: `"icns"` ASCII magic + UInt32BE total file length
 * - Repeating PNG-encoded icon elements: 4-byte OSType (`icp5`, `ic07`, `ic08`, `ic09`)
 *   + UInt32BE element byte length (`8 + png.length`) + raw PNG payload.
 */
function buildIcns(elements) {
  const chunks = elements.map(({ ostype, png }) => {
    if (Buffer.byteLength(ostype, "ascii") !== 4) {
      throw new Error(`ICNS OSType must be 4 ASCII bytes, got: ${ostype}`);
    }
    const elemHeader = Buffer.alloc(8);
    elemHeader.write(ostype, 0, 4, "ascii");
    elemHeader.writeUInt32BE(8 + png.length, 4);
    return Buffer.concat([elemHeader, png]);
  });

  const payloadLength = chunks.reduce((sum, chunk) => sum + chunk.length, 0);
  const fileHeader = Buffer.alloc(8);
  fileHeader.write("icns", 0, 4, "ascii");
  fileHeader.writeUInt32BE(8 + payloadLength, 4);
  return Buffer.concat([fileHeader, ...chunks]);
}

fs.mkdirSync(iconsDir, { recursive: true });
const png32 = renderRgbaPng(32);
const png48 = renderRgbaPng(48);
const png128 = renderRgbaPng(128);
const png256 = renderRgbaPng(256);
const png512 = renderRgbaPng(512);

const targets = [
  { name: "32x32.png", buf: png32 },
  { name: "128x128.png", buf: png128 },
  { name: "128x128@2x.png", buf: png256 },
  { name: "icon_512.png", buf: png512 },
  { name: "icon.png", buf: png512 },
  {
    name: "icon.ico",
    buf: buildIco([
      { size: 32, png: png32 },
      { size: 48, png: png48 },
      { size: 256, png: png256 },
    ]),
  },
  {
    name: "icon.icns",
    buf: buildIcns([
      { ostype: "icp5", png: png32 },
      { ostype: "ic07", png: png128 },
      { ostype: "ic08", png: png256 },
      { ostype: "ic09", png: png512 },
    ]),
  },
];

for (const { name, buf } of targets) {
  const dest = path.join(iconsDir, name);
  const upToDate = fs.existsSync(dest) && fs.readFileSync(dest).equals(buf);
  if (!upToDate) {
    fs.writeFileSync(dest, buf);
  }
}
