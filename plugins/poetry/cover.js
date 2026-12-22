// Draws the cover of a book: a night sky, with a phase of the moon and stars that
// differ from book to book. It is a PNG in pure black and white, at the size of the
// reader's screen, so nothing needs dithering or scaling on e-ink.
(function (root) {
  'use strict';
  const WIDTH = 480, HEIGHT = 800;
  const MOON = { x: 240, y: 300, r: 115 };
  const STARS = 45;

  // The same seed gives the same cover. crc32 comes from epub.js, which needs it
  // for the ZIP file too.
  function drawCover(seed, crc32) {
    const random = (n) => {   // 0 to n - 1
      seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
      return Math.floor(seed / 2 ** 32 * n);
    };
    const row = WIDTH / 8 + 1, pixels = new Uint8Array(row * HEIGHT);   // a filter byte, then 8 pixels to a byte
    const draw = (cx, cy, r, isWhite) => {
      for (let y = -r; y <= r; y++) {
        for (let x = -r; x <= r; x++) if (isWhite(x, y)) pixels[(cy + y) * row + 1 + (cx + x >> 3)] |= 0x80 >> (cx + x & 7);
      }
    };

    // from a thin crescent (1) over full (4) to a thin crescent on the other side (7)
    const phase = 1 + random(7), edge = Math.cos(phase / 4 * Math.PI);
    draw(MOON.x, MOON.y, MOON.r, (x, y) => {
      const half = Math.sqrt(MOON.r ** 2 - y * y);   // width of the disc here
      return Math.abs(x) <= half && (phase <= 4 ? x >= edge * half : x <= -edge * half);
    });

    for (let i = 0; i < STARS; i++) {
      const x = 20 + random(WIDTH - 40), y = 20 + random(HEIGHT - 40);
      if (Math.hypot(x - MOON.x, y - MOON.y) < MOON.r + 25) continue;   // also not on its dark side
      if (i < 7) draw(x, y, 14, (dx, dy) => Math.sqrt(Math.abs(dx)) + Math.sqrt(Math.abs(dy)) <= Math.sqrt(14));   // four points
      else { const r = 1 + random(3); draw(x, y, r, (dx, dy) => dx * dx + dy * dy <= r * r); }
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
