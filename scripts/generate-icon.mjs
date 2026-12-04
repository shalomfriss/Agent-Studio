// Generates a 1024x1024 source PNG for `tauri icon` without any image deps.
// A dark "Agent Studio" canvas with an accent rounded node — matches the
// spec's dark developer-tool palette (Canvas #111620, Accent #B7AAFF).
import { deflateSync } from "node:zlib";
import { writeFileSync, mkdirSync } from "node:fs";

const SIZE = 1024;
const canvas = [0x11, 0x16, 0x20]; // #111620
const accent = [0xb7, 0xaa, 0xff]; // #B7AAFF
const raised = [0x22, 0x2c, 0x3b]; // #222C3B

function px(x, y) {
  // Rounded-rect accent "node" centred, with an inner raised panel.
  const cx = SIZE / 2;
  const cy = SIZE / 2;
  const half = 300;
  const r = 90;
  const inHalf = 190;
  const inR = 56;

  const inRounded = (hx, hy, rad) => {
    const dx = Math.abs(x - cx) - (hx - rad);
    const dy = Math.abs(y - cy) - (hy - rad);
    if (dx <= 0 || dy <= 0) return Math.abs(x - cx) <= hx && Math.abs(y - cy) <= hy;
    return dx * dx + dy * dy <= rad * rad;
  };

  if (inRounded(inHalf, inHalf, inR)) return raised;
  if (inRounded(half, half, r)) return accent;
  return canvas;
}

// Build raw RGBA scanlines with filter byte 0 per row.
const raw = Buffer.alloc((SIZE * 4 + 1) * SIZE);
let o = 0;
for (let y = 0; y < SIZE; y++) {
  raw[o++] = 0; // filter: none
  for (let x = 0; x < SIZE; x++) {
    const [r, g, b] = px(x, y);
    raw[o++] = r;
    raw[o++] = g;
    raw[o++] = b;
    raw[o++] = 0xff;
  }
}

function crc32(buf) {
  let c = ~0;
  for (let i = 0; i < buf.length; i++) {
    c ^= buf[i];
    for (let k = 0; k < 8; k++) c = (c >>> 1) ^ (0xedb88320 & -(c & 1));
  }
  return (~c) >>> 0;
}

function chunk(type, data) {
  const len = Buffer.alloc(4);
  len.writeUInt32BE(data.length, 0);
  const typeBuf = Buffer.from(type, "ascii");
  const crcBuf = Buffer.alloc(4);
  crcBuf.writeUInt32BE(crc32(Buffer.concat([typeBuf, data])), 0);
  return Buffer.concat([len, typeBuf, data, crcBuf]);
}

const sig = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
const ihdr = Buffer.alloc(13);
ihdr.writeUInt32BE(SIZE, 0);
ihdr.writeUInt32BE(SIZE, 4);
ihdr[8] = 8; // bit depth
ihdr[9] = 6; // RGBA
const idat = deflateSync(raw, { level: 9 });
const png = Buffer.concat([
  sig,
  chunk("IHDR", ihdr),
  chunk("IDAT", idat),
  chunk("IEND", Buffer.alloc(0)),
]);

mkdirSync("src-tauri/icons", { recursive: true });
writeFileSync("src-tauri/icons/source.png", png);
console.log("wrote src-tauri/icons/source.png (%d bytes)", png.length);
