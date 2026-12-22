// Draws the cover that all the books share: a moon, and its reflection in the
// water as lines of verse. It is a PNG in pure black and white, at the size of the
// reader's screen, so nothing needs dithering or scaling on e-ink.
(function (root) {
  'use strict';
  const WIDTH = 480, HEIGHT = 800;
  const MOON = { x: 240, y: 235, r: 105 };
  const STARS = [[92, 118, 4], [388, 92, 3], [68, 300, 3], [412, 268, 4], [150, 66, 2], [330, 60, 2], [120, 212, 2], [396, 180, 2]];
  const STANZAS = [[250, 210, 270, 180], [220, 160, 200, 130], [150, 90]];   // line lengths
  const LINE = 10, LINE_STEP = 24, STANZA_GAP = 22;

  const bars = [];
  let y = 440;
  for (const stanza of STANZAS) {
    for (const length of stanza) { bars.push([y, length / 2]); y += LINE_STEP; }
    y += STANZA_GAP;
  }

  const inDisc = (x, y, cx, cy, r) => (x - cx) ** 2 + (y - cy) ** 2 <= r * r;
  function isWhite(x, y) {
    const edge = Math.min(x, y, WIDTH - 1 - x, HEIGHT - 1 - y);
    if (edge >= 18 && edge < 21) return true;   // frame
    return inDisc(x, y, MOON.x, MOON.y, MOON.r) || STARS.some(([sx, sy, r]) => inDisc(x, y, sx, sy, r)) ||
      bars.some(([top, half]) => y >= top && y < top + LINE && Math.abs(x + 0.5 - MOON.x) < half);
  }

  // crc32 comes from epub.js, which needs it for the ZIP file too.
  function drawCover(crc32) {
    const row = WIDTH / 8 + 1, pixels = new Uint8Array(row * HEIGHT);   // a filter byte, then 8 pixels to a byte
    for (let y = 0; y < HEIGHT; y++) {
      for (let x = 0; x < WIDTH; x++) if (isWhite(x, y)) pixels[y * row + 1 + (x >> 3)] |= 0x80 >> (x & 7);
    }
    let a = 1, b = 0;
    for (const p of pixels) { a = (a + p) % 65521; b = (b + a) % 65521; }

    const u32 = (n) => [n >>> 24, n >>> 16 & 255, n >>> 8 & 255, n & 255];
    const chunk = (type, data) => {
      const body = [...type].map(c => c.charCodeAt(0)).concat(data);
      return [...u32(data.length), ...body, ...u32(crc32(body))];
    };
    const size = pixels.length;   // below 64 KB, so it fits one uncompressed block
    return new Uint8Array([
      0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A,
      ...chunk('IHDR', [...u32(WIDTH), ...u32(HEIGHT), 1, 0, 0, 0, 0]),
      ...chunk('IDAT', [0x78, 0x01, 1, size & 255, size >> 8, ~size & 255, ~size >> 8 & 255, ...pixels, ...u32((b << 16 | a) >>> 0)]),
      ...chunk('IEND', []),
    ]);
  }

  if (typeof module === 'object' && module.exports) module.exports = drawCover;
  else root.poetryCover = drawCover;
})(typeof self !== 'undefined' ? self : this);
