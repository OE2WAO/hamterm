// Erfundene Kartenkacheln für die Bilder: Wald, Wiese, See und Straßen aus Formeln, keine fremden Kartendaten.
import { deflateSync } from "node:zlib";

const SIZE = 256;
const PALETTE = [[170, 205, 224], [232, 236, 214], [208, 225, 188], [184, 210, 166], [250, 250, 246], [196, 196, 188]];

const crcTable = Array.from({ length: 256 }, (_, n) => {
  let c = n;
  for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
  return c >>> 0;
});
function chunk(type, data) {
  const body = Buffer.concat([Buffer.from(type), data]);
  let c = 0xffffffff;
  for (const b of body) c = crcTable[(c ^ b) & 255] ^ (c >>> 8);
  const out = Buffer.alloc(body.length + 8);
  out.writeUInt32BE(data.length, 0);
  body.copy(out, 4);
  out.writeUInt32BE((c ^ 0xffffffff) >>> 0, body.length + 4);
  return out;
}

/** Farbe an einer Weltposition (Einheit: Pixel bei Zoom 11). */
function color(x, y) {
  const h = Math.sin(x / 91) + Math.sin(y / 73 + x / 160) + 0.6 * Math.sin((x + y) / 37) + 0.4 * Math.sin((x - 2 * y) / 53);
  if (h < -1.75) return 0;
  const road = Math.min(Math.abs(y - 60 * Math.sin(x / 130) - Math.round((y - 60 * Math.sin(x / 130)) / 310) * 310), Math.abs(x - 45 * Math.sin(y / 110) - Math.round((x - 45 * Math.sin(y / 110)) / 390) * 390));
  if (road < 1.4) return 4;
  if (road < 2.4) return 5;
  return h > 1.1 ? 3 : h > 0 ? 2 : 1;
}

/** PNG der Kachel z/x/y. */
export function tile(z, x, y) {
  const f = 2 ** (11 - z);
  const raw = Buffer.alloc((SIZE + 1) * SIZE);
  for (let r = 0; r < SIZE; r++) for (let c = 0; c < SIZE; c++) raw[r * (SIZE + 1) + 1 + c] = color((x * SIZE + c) * f, (y * SIZE + r) * f);
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(SIZE, 0);
  ihdr.writeUInt32BE(SIZE, 4);
  ihdr.set([8, 3, 0, 0, 0], 8);
  const sig = Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]);
  return Buffer.concat([sig, chunk("IHDR", ihdr), chunk("PLTE", Buffer.from(PALETTE.flat())), chunk("IDAT", deflateSync(raw)), chunk("IEND", Buffer.alloc(0))]);
}
