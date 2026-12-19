/**
 * Pure TypeScript, zero-dependency, ISO/IEC 18004 compliant QR Code encoder
 * (Byte mode, Error Correction Level L, Versions 1..6 — up to 134 UTF-8 bytes)
 * producing crisp SVG markup and `data:image/svg+xml` URIs with a 4-module quiet zone.
 */

interface QrVersionSpec {
  version: number;
  size: number;
  dataCodewords: number;
  ecCodewordsPerBlock: number;
  blocks: number;
  alignmentCenters: readonly number[];
}

// EC Level L table for Versions 1..6
const VERSION_SPECS: readonly QrVersionSpec[] = [
  { version: 1, size: 21, dataCodewords: 19, ecCodewordsPerBlock: 7, blocks: 1, alignmentCenters: [] },
  { version: 2, size: 25, dataCodewords: 34, ecCodewordsPerBlock: 10, blocks: 1, alignmentCenters: [6, 18] },
  { version: 3, size: 29, dataCodewords: 55, ecCodewordsPerBlock: 15, blocks: 1, alignmentCenters: [6, 22] },
  { version: 4, size: 33, dataCodewords: 80, ecCodewordsPerBlock: 20, blocks: 1, alignmentCenters: [6, 26] },
  { version: 5, size: 37, dataCodewords: 108, ecCodewordsPerBlock: 26, blocks: 1, alignmentCenters: [6, 30] },
  { version: 6, size: 41, dataCodewords: 136, ecCodewordsPerBlock: 18, blocks: 2, alignmentCenters: [6, 34] },
];

// GF(256) with primitive polynomial x^8 + x^4 + x^3 + x^2 + 1 (0x11d)
const GF_EXP = new Uint8Array(512);
const GF_LOG = new Uint8Array(256);
(() => {
  let x = 1;
  for (let i = 0; i < 255; i += 1) {
    GF_EXP[i] = x;
    GF_LOG[x] = i;
    x <<= 1;
    if (x & 0x100) {
      x ^= 0x11d;
    }
  }
  for (let i = 255; i < 512; i += 1) {
    GF_EXP[i] = GF_EXP[i - 255];
  }
})();

function gfMul(a: number, b: number): number {
  if (a === 0 || b === 0) return 0;
  return GF_EXP[GF_LOG[a] + GF_LOG[b]];
}

function rsGeneratorPoly(degree: number): Uint8Array {
  let poly = new Uint8Array([1]);
  for (let i = 0; i < degree; i += 1) {
    const next = new Uint8Array(poly.length + 1);
    const factor = GF_EXP[i];
    for (let j = 0; j < poly.length; j += 1) {
      next[j] ^= poly[j];
      next[j + 1] ^= gfMul(poly[j], factor);
    }
    poly = next;
  }
  return poly;
}

function rsComputeRemainder(data: Uint8Array, ecCount: number): Uint8Array {
  const gen = rsGeneratorPoly(ecCount);
  const rem = new Uint8Array(ecCount);
  for (let i = 0; i < data.length; i += 1) {
    const factor = data[i] ^ rem[0];
    rem.copyWithin(0, 1);
    rem[ecCount - 1] = 0;
    if (factor !== 0) {
      for (let j = 0; j < ecCount; j += 1) {
        rem[j] ^= gfMul(gen[j + 1], factor);
      }
    }
  }
  return rem;
}

function utf8Bytes(text: string): Uint8Array {
  const out: number[] = [];
  for (let i = 0; i < text.length; i += 1) {
    let cp = text.charCodeAt(i);
    if (cp >= 0xd800 && cp <= 0xdbff && i + 1 < text.length) {
      const next = text.charCodeAt(i + 1);
      if (next >= 0xdc00 && next <= 0xdfff) {
        cp = 0x10000 + ((cp - 0xd800) << 10) + (next - 0xdc00);
        i += 1;
      }
    }
    if (cp < 0x80) {
      out.push(cp);
    } else if (cp < 0x800) {
      out.push(0xc0 | (cp >> 6), 0x80 | (cp & 0x3f));
    } else if (cp < 0x10000) {
      out.push(0xe0 | (cp >> 12), 0x80 | ((cp >> 6) & 0x3f), 0x80 | (cp & 0x3f));
    } else {
      out.push(
        0xf0 | (cp >> 18),
        0x80 | ((cp >> 12) & 0x3f),
        0x80 | ((cp >> 6) & 0x3f),
        0x80 | (cp & 0x3f)
      );
    }
  }
  return new Uint8Array(out);
}

function selectSpec(byteLen: number): QrVersionSpec {
  // Byte mode needs 4-bit mode + 8-bit length + 8*byteLen + 4-bit terminator = 16 + 8*byteLen bits
  for (const spec of VERSION_SPECS) {
    if (byteLen + 2 <= spec.dataCodewords) {
      return spec;
    }
  }
  return VERSION_SPECS[VERSION_SPECS.length - 1];
}

function buildCodewords(bytes: Uint8Array, spec: QrVersionSpec): Uint8Array {
  const maxBytes = spec.dataCodewords - 2;
  const payload = bytes.length > maxBytes ? bytes.subarray(0, maxBytes) : bytes;

  const bits: number[] = [];
  const pushBits = (val: number, len: number) => {
    for (let i = len - 1; i >= 0; i -= 1) {
      bits.push((val >>> i) & 1);
    }
  };

  // Mode indicator: Byte (0100)
  pushBits(0b0100, 4);
  // Character count indicator (8 bits for versions 1..9)
  pushBits(payload.length, 8);
  for (let i = 0; i < payload.length; i += 1) {
    pushBits(payload[i], 8);
  }
  // Terminator (up to 4 zero bits)
  const capacityBits = spec.dataCodewords * 8;
  const termLen = Math.min(4, capacityBits - bits.length);
  pushBits(0, termLen);
  // Pad to byte boundary
  while (bits.length % 8 !== 0) {
    bits.push(0);
  }

  const data = new Uint8Array(spec.dataCodewords);
  for (let i = 0; i < bits.length / 8; i += 1) {
    let b = 0;
    for (let j = 0; j < 8; j += 1) {
      b = (b << 1) | bits[i * 8 + j];
    }
    data[i] = b;
  }
  let padIdx = bits.length / 8;
  let toggle = true;
  while (padIdx < spec.dataCodewords) {
    data[padIdx] = toggle ? 0xec : 0x11;
    toggle = !toggle;
    padIdx += 1;
  }

  // Split into RS blocks & interleave
  const blockLen = Math.floor(spec.dataCodewords / spec.blocks);
  const dataBlocks: Uint8Array[] = [];
  const ecBlocks: Uint8Array[] = [];
  for (let b = 0; b < spec.blocks; b += 1) {
    const slice = data.subarray(b * blockLen, (b + 1) * blockLen);
    dataBlocks.push(slice);
    ecBlocks.push(rsComputeRemainder(slice, spec.ecCodewordsPerBlock));
  }

  const result = new Uint8Array(
    spec.dataCodewords + spec.blocks * spec.ecCodewordsPerBlock
  );
  let outIdx = 0;
  for (let i = 0; i < blockLen; i += 1) {
    for (let b = 0; b < spec.blocks; b += 1) {
      result[outIdx++] = dataBlocks[b][i];
    }
  }
  for (let i = 0; i < spec.ecCodewordsPerBlock; i += 1) {
    for (let b = 0; b < spec.blocks; b += 1) {
      result[outIdx++] = ecBlocks[b][i];
    }
  }
  return result;
}

function drawFinderPattern(
  modules: boolean[][],
  isFunc: boolean[][],
  top: number,
  left: number,
  size: number
): void {
  for (let dy = -1; dy <= 7; dy += 1) {
    const y = top + dy;
    if (y < 0 || y >= size) continue;
    for (let dx = -1; dx <= 7; dx += 1) {
      const x = left + dx;
      if (x < 0 || x >= size) continue;
      const dist = Math.max(Math.abs(dx - 3), Math.abs(dy - 3));
      const dark = dist !== 2 && dist !== 4;
      modules[y][x] = dark;
      isFunc[y][x] = true;
    }
  }
}

function drawAlignmentPattern(
  modules: boolean[][],
  isFunc: boolean[][],
  cy: number,
  cx: number
): void {
  for (let dy = -2; dy <= 2; dy += 1) {
    for (let dx = -2; dx <= 2; dx += 1) {
      const dist = Math.max(Math.abs(dx), Math.abs(dy));
      modules[cy + dy][cx + dx] = dist !== 1;
      isFunc[cy + dy][cx + dx] = true;
    }
  }
}

function computeFormatBits(mask: number): number {
  // EC Level L = 01
  const data = (0b01 << 3) | (mask & 0b111);
  let rem = data;
  for (let i = 0; i < 10; i += 1) {
    rem = (rem << 1) ^ ((rem >>> 9) * 0x537);
  }
  return ((data << 10) | rem) ^ 0x5412;
}

function drawFormatBits(modules: boolean[][], isFunc: boolean[][], mask: number): void {
  const size = modules.length;
  const bits = computeFormatBits(mask);
  const bit = (idx: number) => ((bits >>> idx) & 1) !== 0;

  for (let i = 0; i <= 5; i += 1) {
    modules[8][i] = bit(14 - i);
    isFunc[8][i] = true;
  }
  modules[8][7] = bit(8);
  isFunc[8][7] = true;
  modules[8][8] = bit(7);
  isFunc[8][8] = true;
  modules[7][8] = bit(6);
  isFunc[7][8] = true;
  for (let i = 9; i < 15; i += 1) {
    modules[14 - i][8] = bit(14 - i);
    isFunc[14 - i][8] = true;
  }

  for (let i = 0; i < 8; i += 1) {
    modules[8][size - 1 - i] = bit(i);
    isFunc[8][size - 1 - i] = true;
  }
  for (let i = 8; i < 15; i += 1) {
    modules[size - 15 + i][8] = bit(i);
    isFunc[size - 15 + i][8] = true;
  }
  // Dark module
  modules[size - 8][8] = true;
  isFunc[size - 8][8] = true;
}

function maskCondition(mask: number, r: number, c: number): boolean {
  switch (mask) {
    case 0: return (r + c) % 2 === 0;
    case 1: return r % 2 === 0;
    case 2: return c % 3 === 0;
    case 3: return (r + c) % 3 === 0;
    case 4: return (Math.floor(r / 2) + Math.floor(c / 3)) % 2 === 0;
    case 5: return ((r * c) % 2) + ((r * c) % 3) === 0;
    case 6: return (((r * c) % 2) + ((r * c) % 3)) % 2 === 0;
    default: return (((r + c) % 2) + ((r * c) % 3)) % 2 === 0;
  }
}

function scorePenalty(modules: boolean[][]): number {
  const n = modules.length;
  let penalty = 0;
  // Adjacent runs in rows & columns
  for (let r = 0; r < n; r += 1) {
    let runLen = 1;
    for (let c = 1; c < n; c += 1) {
      if (modules[r][c] === modules[r][c - 1]) {
        runLen += 1;
        if (runLen === 5) penalty += 3;
        else if (runLen > 5) penalty += 1;
      } else {
        runLen = 1;
      }
    }
  }
  for (let c = 0; c < n; c += 1) {
    let runLen = 1;
    for (let r = 1; r < n; r += 1) {
      if (modules[r][c] === modules[r - 1][c]) {
        runLen += 1;
        if (runLen === 5) penalty += 3;
        else if (runLen > 5) penalty += 1;
      } else {
        runLen = 1;
      }
    }
  }
  // 2x2 blocks
  for (let r = 0; r < n - 1; r += 1) {
    for (let c = 0; c < n - 1; c += 1) {
      const v = modules[r][c];
      if (v === modules[r][c + 1] && v === modules[r + 1][c] && v === modules[r + 1][c + 1]) {
        penalty += 3;
      }
    }
  }
  return penalty;
}

/**
 * Encodes a string into a deterministic, scannable QR code boolean matrix (true = dark module).
 */
export function encodeQrMatrix(value: string): boolean[][] {
  const text = value.trim().length > 0 ? value.trim() : 'http://127.0.0.1/';
  const bytes = utf8Bytes(text);
  const spec = selectSpec(bytes.length);
  const codewords = buildCodewords(bytes, spec);
  const size = spec.size;

  const baseModules: boolean[][] = Array.from({ length: size }, () =>
    Array.from({ length: size }, () => false)
  );
  const isFunc: boolean[][] = Array.from({ length: size }, () =>
    Array.from({ length: size }, () => false)
  );

  // Finder patterns
  drawFinderPattern(baseModules, isFunc, 0, 0, size);
  drawFinderPattern(baseModules, isFunc, 0, size - 7, size);
  drawFinderPattern(baseModules, isFunc, size - 7, 0, size);

  // Timing patterns
  for (let i = 8; i < size - 8; i += 1) {
    const dark = i % 2 === 0;
    baseModules[6][i] = dark;
    isFunc[6][i] = true;
    baseModules[i][6] = dark;
    isFunc[i][6] = true;
  }

  // Alignment patterns
  const centers = spec.alignmentCenters;
  for (let i = 0; i < centers.length; i += 1) {
    for (let j = 0; j < centers.length; j += 1) {
      const cy = centers[i];
      const cx = centers[j];
      if ((i === 0 && j === 0) || (i === 0 && j === centers.length - 1) || (i === centers.length - 1 && j === 0)) {
        continue;
      }
      drawAlignmentPattern(baseModules, isFunc, cy, cx);
    }
  }

  // Reserve format info slots before data placement
  drawFormatBits(baseModules, isFunc, 0);

  // Place data bits in zigzag columns
  let bitIdx = 0;
  const totalBits = codewords.length * 8;
  for (let right = size - 1; right >= 1; right -= 2) {
    if (right === 6) right = 5;
    for (let vert = 0; vert < size; vert += 1) {
      for (let j = 0; j < 2; j += 1) {
        const col = right - j;
        const upward = ((right + 1) & 2) === 0;
        const row = upward ? size - 1 - vert : vert;
        if (!isFunc[row][col]) {
          let dark = false;
          if (bitIdx < totalBits) {
            dark = ((codewords[bitIdx >>> 3] >>> (7 - (bitIdx & 7))) & 1) !== 0;
          }
          baseModules[row][col] = dark;
          bitIdx += 1;
        }
      }
    }
  }

  // Choose lowest-penalty mask pattern (0..7)
  let bestMask = 0;
  let bestScore = Number.POSITIVE_INFINITY;
  let bestGrid = baseModules;

  for (let mask = 0; mask < 8; mask += 1) {
    const grid = baseModules.map((row, r) =>
      row.map((val, c) => (isFunc[r][c] ? val : maskCondition(mask, r, c) ? !val : val))
    );
    drawFormatBits(grid, isFunc, mask);
    const score = scorePenalty(grid);
    if (score < bestScore) {
      bestScore = score;
      bestMask = mask;
      bestGrid = grid;
    }
  }

  drawFormatBits(bestGrid, isFunc, bestMask);
  return bestGrid;
}

const qrUriCache = new Map<string, string>();

/**
 * Generates a crisp SVG string for a real scannable QR code with a 4-module quiet zone.
 */
export function getQrSvgString(
  value: string,
  size = 168,
  fg = '#0B0D11',
  bg = '#FFFFFF'
): string {
  const matrix = encodeQrMatrix(value);
  const count = matrix.length;
  const quiet = 4;
  const total = count + quiet * 2;
  const safeSize = Math.max(48, Math.round(size));

  const pathParts: string[] = [];
  for (let r = 0; r < count; r += 1) {
    for (let c = 0; c < count; c += 1) {
      if (matrix[r][c]) {
        pathParts.push(`M${c + quiet},${r + quiet}h1v1h-1z`);
      }
    }
  }

  return (
    `<svg xmlns="http://www.w3.org/2000/svg" width="${safeSize}" height="${safeSize}" viewBox="0 0 ${total} ${total}" shape-rendering="crispEdges">` +
    `<rect width="${total}" height="${total}" fill="${bg}"/>` +
    `<path d="${pathParts.join('')}" fill="${fg}"/>` +
    `</svg>`
  );
}

/**
 * Returns a memoized `data:image/svg+xml` URI for Canvas `<Image>` and Web surfaces.
 */
export function getQrSvgDataUri(
  value: string,
  size = 168,
  fg = '#0B0D11',
  bg = '#FFFFFF'
): string {
  const safeSize = Math.max(48, Math.round(size));
  const key = `${value}|${safeSize}|${fg}|${bg}`;
  const cached = qrUriCache.get(key);
  if (cached) return cached;

  const svg = getQrSvgString(value, safeSize, fg, bg);
  const uri = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
  qrUriCache.set(key, uri);
  return uri;
}
