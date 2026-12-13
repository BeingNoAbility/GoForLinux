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
    c = (c & 1) ? (0xedb88320 ^ (c >>> 1)) : (c >>> 1);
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

function distToSegmentSq(px, py, ax, ay, bx, by) {
  const vx = bx - ax;
  const vy = by - ay;
  const wx = px - ax;
  const wy = py - ay;
  const lenSq = vx * vx + vy * vy;
  const t = lenSq > 0 ? Math.max(0, Math.min(1, (wx * vx + wy * vy) / lenSq)) : 0;
  const dx = px - (ax + t * vx);
  const dy = py - (ay + t * vy);
  return dx * dx + dy * dy;
}

function renderRgbaPng(size) {
  const raw = Buffer.alloc(size * (1 + size * 4));
  const pad = size * 0.055;
  const radius = size * 0.22;
  const strokeSq = (size * 0.043) ** 2;

  for (let y = 0; y < size; y++) {
    const rowOffset = y * (1 + size * 4);
    raw[rowOffset] = 0;
    for (let x = 0; x < size; x++) {
      const px = x + 0.5;
      const py = y + 0.5;
      const qx = Math.max(0, Math.abs(px - size * 0.5) - (size * 0.5 - pad - radius));
      const qy = Math.max(0, Math.abs(py - size * 0.5) - (size * 0.5 - pad - radius));
      const distEdge = Math.hypot(qx, qy) - radius;
      const off = rowOffset + 1 + x * 4;
      if (distEdge > 0.5) {
        raw[off] = 0;
        raw[off + 1] = 0;
        raw[off + 2] = 0;
        raw[off + 3] = 0;
        continue;
      }

      const alpha = distEdge > -0.5 ? Math.round((0.5 - distEdge) * 255) : 255;
      const t = (px + py) / (2 * size);
      let r = Math.round(15 + t * 18);
      let g = Math.round(23 + t * 22);
      let b = Math.round(42 + t * 28);

      const nx = px / size;
      const ny = py / size;
      const d1 = distToSegmentSq(nx, ny, 0.30, 0.36, 0.48, 0.50);
      const d2 = distToSegmentSq(nx, ny, 0.48, 0.50, 0.30, 0.64);
      const d3 = distToSegmentSq(nx, ny, 0.53, 0.64, 0.72, 0.64);
      const minD = Math.min(d1, d2, d3);
      if (minD <= strokeSq / (size * size)) {
        r = 56;
        g = 189;
        b = 248;
      }

      raw[off] = r;
      raw[off + 1] = g;
      raw[off + 2] = b;
      raw[off + 3] = alpha;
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

function hasExpectedHeader(filePath, expectedPngSize, isIcns = false) {
  if (!fs.existsSync(filePath)) {
    return false;
  }
  try {
    const existing = fs.readFileSync(filePath);
    if (isIcns) {
      return (
        existing.length >= 16 &&
        existing.subarray(0, 4).toString("ascii") === "icns" &&
        existing.readUInt32BE(4) === existing.length
      );
    }
    if (expectedPngSize !== null) {
      return (
        existing.length >= 24 &&
        existing[0] === 0x89 &&
        existing.subarray(1, 4).toString("ascii") === "PNG" &&
        existing.readUInt32BE(16) === expectedPngSize &&
        existing.readUInt32BE(20) === expectedPngSize
      );
    }
    return existing.length > 0;
  } catch {
    return false;
  }
}

fs.mkdirSync(iconsDir, { recursive: true });
const png32 = renderRgbaPng(32);
const png48 = renderRgbaPng(48);
const png128 = renderRgbaPng(128);
const png256 = renderRgbaPng(256);
const png512 = renderRgbaPng(512);

const targets = [
  { name: "32x32.png", buf: png32, pngSize: 32, isIcns: false },
  { name: "128x128.png", buf: png128, pngSize: 128, isIcns: false },
  { name: "128x128@2x.png", buf: png256, pngSize: 256, isIcns: false },
  { name: "icon_512.png", buf: png512, pngSize: 512, isIcns: false },
  { name: "icon.png", buf: png512, pngSize: 512, isIcns: false },
  {
    name: "icon.ico",
    buf: buildIco([
      { size: 32, png: png32 },
      { size: 48, png: png48 },
      { size: 256, png: png256 },
    ]),
    pngSize: null,
    isIcns: false,
  },
  {
    name: "icon.icns",
    buf: buildIcns([
      { ostype: "icp5", png: png32 },
      { ostype: "ic07", png: png128 },
      { ostype: "ic08", png: png256 },
      { ostype: "ic09", png: png512 },
    ]),
    pngSize: null,
    isIcns: true,
  },
];

for (const { name, buf, pngSize, isIcns } of targets) {
  const dest = path.join(iconsDir, name);
  if (!hasExpectedHeader(dest, pngSize, isIcns)) {
    fs.writeFileSync(dest, buf);
  }
}
