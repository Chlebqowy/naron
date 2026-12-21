// A small QR code encoder for the terminal: byte mode, error correction L, versions 1-14 (up to
// 2 KB-ish links are never needed; a pairing link is about 250 bytes). Only the bridge's
// pairing prompt uses it, so the bridge needs no dependency for it. Test: tools/qr-test.mjs.

// [total codewords, EC codewords per block, [blocks, data codewords per block, ...]] for level L.
const L = [
  null,
  [26, 7, [1, 19]], [44, 10, [1, 34]], [70, 15, [1, 55]], [100, 20, [1, 80]], [134, 26, [1, 108]],
  [172, 18, [2, 68]], [196, 20, [2, 78]], [242, 24, [2, 97]], [292, 30, [2, 116]], [346, 18, [2, 68, 2, 69]],
  [404, 20, [4, 81]], [466, 24, [2, 92, 2, 93]], [532, 26, [4, 107]], [581, 30, [3, 115, 1, 116]],
];
const ALIGN = [null, [], [6, 18], [6, 22], [6, 26], [6, 30], [6, 34], [6, 22, 38], [6, 24, 42], [6, 26, 46], [6, 28, 50],
  [6, 30, 54], [6, 32, 58], [6, 34, 62], [6, 26, 46, 66]];

const dataCapacity = (v) => L[v][2].reduce((n, x, i, a) => (i % 2 ? n : n + x * a[i + 1]), 0);

// GF(256) with the QR polynomial 0x11D.
const EXP = new Uint8Array(512);
const LOG = new Uint8Array(256);
for (let i = 0, x = 1; i < 255; i++) {
  EXP[i] = x;
  LOG[x] = i;
  x <<= 1;
  if (x & 0x100) x ^= 0x11d;
}
for (let i = 255; i < 512; i++) EXP[i] = EXP[i - 255];
const mul = (a, b) => (a && b ? EXP[LOG[a] + LOG[b]] : 0);

function reedSolomon(data, degree) {
  let gen = [1];
  for (let i = 0; i < degree; i++) {
    const next = new Array(gen.length + 1).fill(0);
    gen.forEach((c, j) => {
      next[j] ^= c;
      next[j + 1] ^= mul(c, EXP[i]);
    });
    gen = next;
  }
  const rest = new Array(degree).fill(0);
  for (const byte of data) {
    const factor = byte ^ rest.shift();
    rest.push(0);
    for (let i = 0; i < degree; i++) rest[i] ^= mul(gen[i + 1], factor);
  }
  return rest;
}

function bchBits(value, poly, bits, degree) {
  let rem = value;
  for (let i = bits; i > 0; i--) if ((rem >>> (degree + i - 1)) & 1) rem ^= poly << (i - 1);
  return rem;
}

const MASKS = [
  (x, y) => (x + y) % 2 === 0,
  (x, y) => y % 2 === 0,
  (x) => x % 3 === 0,
  (x, y) => (x + y) % 3 === 0,
  (x, y) => (Math.floor(x / 3) + Math.floor(y / 2)) % 2 === 0,
  (x, y) => ((x * y) % 2) + ((x * y) % 3) === 0,
  (x, y) => (((x * y) % 2) + ((x * y) % 3)) % 2 === 0,
  (x, y) => (((x + y) % 2) + ((x * y) % 3)) % 2 === 0,
];

/** The modules of the QR code for `text` (UTF-8): an array of rows of booleans (true is dark). */
export function qrModules(text) {
  const bytes = [...Buffer.from(String(text), 'utf8')];
  let version = 1;
  while (version < L.length && dataCapacity(version) * 8 < 4 + (version < 10 ? 8 : 16) + bytes.length * 8) version++;
  if (version >= L.length) throw new Error('Too much data for a QR code');

  // Data codewords: mode, count, bytes, terminator, padding.
  const bits = [];
  const put = (value, n) => { for (let i = n - 1; i >= 0; i--) bits.push((value >>> i) & 1); };
  put(0b0100, 4);
  put(bytes.length, version < 10 ? 8 : 16);
  bytes.forEach((b) => put(b, 8));
  const capacity = dataCapacity(version) * 8;
  put(0, Math.min(4, capacity - bits.length));
  while (bits.length % 8) bits.push(0);
  const words = [];
  for (let i = 0; i < bits.length; i += 8) words.push(parseInt(bits.slice(i, i + 8).join(''), 2));
  for (let pad = 0xec; words.length < dataCapacity(version); pad ^= 0xec ^ 0x11) words.push(pad);

  // Blocks, with their error correction, interleaved.
  const [total, ecLen, groups] = L[version];
  const blocks = [];
  let at = 0;
  for (let g = 0; g < groups.length; g += 2) {
    for (let b = 0; b < groups[g]; b++) {
      const data = words.slice(at, at + groups[g + 1]);
      at += groups[g + 1];
      blocks.push({ data, ec: reedSolomon(data, ecLen) });
    }
  }
  const out = [];
  const longest = Math.max(...blocks.map((b) => b.data.length));
  for (let i = 0; i < longest; i++) blocks.forEach((b) => { if (i < b.data.length) out.push(b.data[i]); });
  for (let i = 0; i < ecLen; i++) blocks.forEach((b) => out.push(b.ec[i]));
  if (out.length !== total) throw new Error('QR layout error');

  const size = version * 4 + 17;
  const dark = Array.from({ length: size }, () => new Array(size).fill(false));
  const fixed = Array.from({ length: size }, () => new Array(size).fill(false));
  const set = (x, y, on) => { dark[y][x] = on; fixed[y][x] = true; };

  // Function patterns.
  const finder = (cx, cy) => {
    for (let dy = -4; dy <= 4; dy++) {
      for (let dx = -4; dx <= 4; dx++) {
        const x = cx + dx;
        const y = cy + dy;
        if (x < 0 || y < 0 || x >= size || y >= size) continue;
        const d = Math.max(Math.abs(dx), Math.abs(dy));
        set(x, y, d !== 2 && d !== 4);
      }
    }
  };
  finder(3, 3);
  finder(size - 4, 3);
  finder(3, size - 4);
  for (let i = 0; i < size; i++) {
    if (!fixed[6][i]) set(i, 6, i % 2 === 0);
    if (!fixed[i][6]) set(6, i, i % 2 === 0);
  }
  const pos = ALIGN[version];
  const last = pos.length - 1;
  for (const [j, cy] of pos.entries()) {
    for (const [i, cx] of pos.entries()) {
      if ((i === 0 && j === 0) || (i === 0 && j === last) || (i === last && j === 0)) continue; // under a finder
      for (let dy = -2; dy <= 2; dy++) for (let dx = -2; dx <= 2; dx++) set(cx + dx, cy + dy, Math.max(Math.abs(dx), Math.abs(dy)) !== 1);
    }
  }
  const drawFormat = (mask) => {
    const data = (0b01 << 3) | mask; // level L is 01
    const bitsOfFormat = ((data << 10) | bchBits(data << 10, 0x537, 11, 10)) ^ 0x5412;
    const bit = (i) => ((bitsOfFormat >>> i) & 1) === 1;
    for (let i = 0; i <= 5; i++) set(8, i, bit(i));
    set(8, 7, bit(6));
    set(8, 8, bit(7));
    set(7, 8, bit(8));
    for (let i = 9; i < 15; i++) set(14 - i, 8, bit(i));
    for (let i = 0; i < 8; i++) set(size - 1 - i, 8, bit(i));
    for (let i = 8; i < 15; i++) set(8, size - 15 + i, bit(i));
    set(8, size - 8, true);
  };
  drawFormat(0);
  if (version >= 7) {
    const info = (version << 12) | bchBits(version << 12, 0x1f25, 13, 12);
    for (let i = 0; i < 18; i++) {
      const on = ((info >>> i) & 1) === 1;
      const a = size - 11 + (i % 3);
      const b = Math.floor(i / 3);
      set(a, b, on);
      set(b, a, on);
    }
  }

  // Data in the zigzag.
  const stream = [];
  out.forEach((byte) => { for (let i = 7; i >= 0; i--) stream.push(((byte >>> i) & 1) === 1); });
  const place = (maskFn) => {
    const grid = dark.map((row) => row.slice());
    let k = 0;
    for (let right = size - 1; right >= 1; right -= 2) {
      if (right === 6) right = 5;
      for (let v = 0; v < size; v++) {
        for (let j = 0; j < 2; j++) {
          const x = right - j;
          const y = ((right + 1) & 2) === 0 ? size - 1 - v : v;
          if (fixed[y][x]) continue;
          const bit = k < stream.length ? stream[k++] : false;
          grid[y][x] = bit !== maskFn(x, y);
        }
      }
    }
    return grid;
  };

  // The mask with the lowest penalty.
  let best = null;
  MASKS.forEach((fn, mask) => {
    const grid = place(fn);
    const saved = dark.map((r) => r.slice());
    dark.forEach((row, y) => row.forEach((_, x) => { dark[y][x] = grid[y][x]; }));
    drawFormat(mask);
    const result = dark.map((r) => r.slice());
    const score = penalty(result);
    dark.forEach((row, y) => row.forEach((_, x) => { dark[y][x] = saved[y][x]; }));
    if (!best || score < best.score) best = { score, result };
  });
  return best.result;
}

function penalty(m) {
  const n = m.length;
  let score = 0;
  const runs = (get) => {
    for (let a = 0; a < n; a++) {
      let run = 1;
      for (let b = 1; b < n; b++) {
        if (get(a, b) === get(a, b - 1)) {
          run++;
          if (run === 5) score += 3;
          else if (run > 5) score++;
        } else run = 1;
      }
    }
  };
  runs((a, b) => m[a][b]);
  runs((a, b) => m[b][a]);
  for (let y = 0; y < n - 1; y++) for (let x = 0; x < n - 1; x++) if (m[y][x] === m[y][x + 1] && m[y][x] === m[y + 1][x] && m[y][x] === m[y + 1][x + 1]) score += 3;
  const pattern = [true, false, true, true, true, false, true, false, false, false, false];
  const matches = (get, start) => {
    for (const flip of [false, true]) {
      if (pattern.every((p, i) => get(start + i) === (flip ? pattern[10 - i] : p))) score += 40;
    }
  };
  for (let a = 0; a < n; a++) for (let b = 0; b <= n - 11; b++) { matches((i) => m[a][i], b); matches((i) => m[i][a], b); }
  const darkCount = m.flat().filter(Boolean).length;
  score += Math.floor(Math.abs((darkCount * 20) - (n * n * 10)) / (n * n)) * 10;
  return score;
}

/** The code as text for a terminal: two rows per line in half blocks, light on dark, quiet zone of 2. */
export function qrText(text) {
  const m = qrModules(text);
  const pad = 2;
  const n = m.length + pad * 2;
  const at = (x, y) => m[y - pad]?.[x - pad] === true; // true = dark
  const rows = [];
  for (let y = 0; y < n; y += 2) {
    let line = '';
    for (let x = 0; x < n; x++) {
      const top = at(x, y);
      const bottom = at(x, y + 1);
      // Inverted: dark modules are drawn as background, light ones as ink (the usual dark terminal).
      line += !top && !bottom ? '█' : !top && bottom ? '▀' : top && !bottom ? '▄' : ' ';
    }
    rows.push(line);
  }
  return rows.join('\n');
}
