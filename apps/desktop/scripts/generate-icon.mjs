// Draws src/assets/icone.svg into src-tauri/icons/icon.ico (16 to 256 px) and icon.png.
// Run `node scripts/generate-icon.mjs` after changing the SVG; no dependency is needed.
import { readFileSync, writeFileSync } from "node:fs";
import { crc32, deflateSync } from "node:zlib";

const file = (path) => new URL(path, import.meta.url);
const svg = readFileSync(file("../src/assets/icone.svg"), "utf8");
const shapes = [...svg.matchAll(/<rect ([^>]*)\/>/g)].map(([, attributes]) => {
  const read = (name) => attributes.match(new RegExp(`(?:^| )${name}="([^"]*)"`))?.[1];
  const [x, y, width, height, rx] = ["x", "y", "width", "height", "rx"].map((name) => Number(read(name)));
  const color = [1, 3, 5].map((at) => Number.parseInt(read("fill").slice(at, at + 2), 16));
  return { x, y, width, height, rx, color, opacity: Number(read("opacity") ?? 1) };
});
if (!shapes.length) throw new Error("No <rect> found in icone.svg");

function inside({ x, y, width, height, rx }, px, py) {
  if (px < x || px > x + width || py < y || py > y + height) return false;
  const dx = px - Math.min(Math.max(px, x + rx), x + width - rx);
  const dy = py - Math.min(Math.max(py, y + rx), y + height - rx);
  return dx * dx + dy * dy <= rx * rx;
}

/** Straight-alpha RGBA rows, top to bottom, with 8 × 8 samples per pixel. */
function draw(size) {
  const samples = 8;
  const pixels = Buffer.alloc(size * size * 4);
  for (let row = 0; row < size; row++) {
    for (let column = 0; column < size; column++) {
      const sum = [0, 0, 0];
      let covered = 0;
      for (let j = 0; j < samples; j++) {
        for (let i = 0; i < samples; i++) {
          const px = (column + (i + .5) / samples) * 64 / size;
          const py = (row + (j + .5) / samples) * 64 / size;
          let color = null;
          for (const shape of shapes) {
            if (!inside(shape, px, py)) continue;
            color = shape.color.map((value, at) => value * shape.opacity + (color?.[at] ?? 0) * (1 - shape.opacity));
          }
          if (!color) continue;
          covered++;
          color.forEach((value, at) => { sum[at] += value; });
        }
      }
      if (!covered) continue;
      const alpha = Math.round(255 * covered / samples ** 2);
      pixels.set([...sum.map((value) => Math.round(value / covered)), alpha], (row * size + column) * 4);
    }
  }
  return pixels;
}

function png(size) {
  const chunk = (type, data) => {
    const body = Buffer.concat([Buffer.from(type, "latin1"), data]);
    const out = Buffer.alloc(body.length + 8);
    out.writeUInt32BE(data.length, 0);
    body.copy(out, 4);
    out.writeUInt32BE(crc32(body), body.length + 4);
    return out;
  };
  const header = Buffer.alloc(13);
  header.writeUInt32BE(size, 0);
  header.writeUInt32BE(size, 4);
  header.set([8, 6], 8); // 8-bit RGBA
  const pixels = draw(size);
  const rows = Buffer.alloc(size * (size * 4 + 1));
  for (let row = 0; row < size; row++) pixels.copy(rows, row * (size * 4 + 1) + 1, row * size * 4, (row + 1) * size * 4);
  return Buffer.concat([Buffer.from("89504e470d0a1a0a", "hex"), chunk("IHDR", header),
    chunk("IDAT", deflateSync(rows, { level: 9 })), chunk("IEND", Buffer.alloc(0))]);
}

/** Classic icon bitmap: bottom-up BGRA followed by an empty transparency mask. */
function bitmap(size) {
  const header = Buffer.alloc(40);
  header.writeUInt32LE(40, 0);
  header.writeInt32LE(size, 4);
  header.writeInt32LE(size * 2, 8);
  header.writeUInt16LE(1, 12);
  header.writeUInt16LE(32, 14);
  const pixels = draw(size);
  const body = Buffer.alloc(size * size * 4);
  for (let row = 0; row < size; row++) {
    for (let column = 0; column < size; column++) {
      const from = (row * size + column) * 4;
      body.set([pixels[from + 2], pixels[from + 1], pixels[from], pixels[from + 3]], ((size - 1 - row) * size + column) * 4);
    }
  }
  return Buffer.concat([header, body, Buffer.alloc(Math.ceil(size / 32) * 4 * size)]);
}

// Tauri takes the first entry as the window icon, so 32 px comes first.
const sizes = [32, 16, 20, 24, 40, 48, 64, 128, 256];
const images = sizes.map((size) => size === 256 ? png(size) : bitmap(size));
const directory = Buffer.alloc(6 + 16 * sizes.length);
directory.writeUInt16LE(1, 2);
directory.writeUInt16LE(sizes.length, 4);
let offset = directory.length;
sizes.forEach((size, index) => {
  const at = 6 + 16 * index;
  directory.set([size % 256, size % 256], at);
  directory.writeUInt16LE(1, at + 4);
  directory.writeUInt16LE(32, at + 6);
  directory.writeUInt32LE(images[index].length, at + 8);
  directory.writeUInt32LE(offset, at + 12);
  offset += images[index].length;
});
writeFileSync(file("../src-tauri/icons/icon.ico"), Buffer.concat([directory, ...images]));
writeFileSync(file("../src-tauri/icons/icon.png"), png(256));
