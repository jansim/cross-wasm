// Draws the cover of a book: a night sky with the moon as it was when the book was
// made, stars that differ from book to book and, if wanted, the date. It is a PNG in pure black and white, at the size of the
// reader's screen, so nothing needs dithering or scaling on e-ink.
(function (root) {
  'use strict';
  const WIDTH = 480, HEIGHT = 800;
  const MOON = { x: 240, y: 300, r: 115 };
  const STARS = 45;
  const DATE = { y: 650, dot: 5 };   // each dot of a digit is a square of this many pixels
  const DIGITS = {   // 5 by 7 dots, a row to a number
    0: [14, 17, 17, 17, 17, 17, 14], 1: [4, 12, 4, 4, 4, 4, 14], 2: [14, 17, 1, 2, 4, 8, 31], 3: [14, 17, 1, 6, 1, 17, 14],
    4: [2, 6, 10, 18, 31, 2, 2], 5: [31, 16, 30, 1, 1, 17, 14], 6: [6, 8, 16, 30, 17, 17, 14], 7: [31, 1, 2, 4, 8, 8, 8],
    8: [14, 17, 17, 14, 17, 17, 14], 9: [14, 17, 17, 15, 1, 2, 12], '.': [0, 0, 0, 0, 0, 12, 12],
  };

  // How far the moon is ahead of the sun, in degrees: 0 is new, 90 the first
  // quarter, 180 full. The mean motion and its largest corrections (Meeus,
  // Astronomical Algorithms, chapter 48), good to about a degree or two hours.
  function moonPhase(date) {
    const t = (date / 86400000 - 10957.5) / 36525, sin = (degrees) => Math.sin(degrees * Math.PI / 180);
    const d = 297.8502 + 445267.1114 * t, sun = 357.5291 + 35999.0503 * t, moon = 134.9634 + 477198.8675 * t;
    const phase = d + 6.289 * sin(moon) - 2.1 * sin(sun) + 1.274 * sin(2 * d - moon) + 0.658 * sin(2 * d);
    return (phase % 360 + 360) % 360;
  }

  // The seed places the stars. crc32 comes from epub.js, which needs it
  // for the ZIP file too.
  function drawCover({ seed, date, showDate }, crc32) {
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

    // as seen from the northern half of the Earth, so a waxing moon is lit on the right
    const phase = moonPhase(date), edge = Math.cos(phase * Math.PI / 180), isNew = edge > 0.97;
    draw(MOON.x, MOON.y, MOON.r, (x, y) => {
      const half = Math.sqrt(MOON.r ** 2 - y * y);   // width of the disc here
      if (isNew) return x * x + y * y <= MOON.r ** 2 && x * x + y * y > (MOON.r - 2) ** 2;   // an outline
      return Math.abs(x) <= half && (phase <= 180 ? x >= edge * half : x <= -edge * half);
    });

    if (showDate) {
      const text = date.toLocaleDateString('de-DE', { day: '2-digit', month: '2-digit', year: 'numeric' });
      const left = Math.round((WIDTH - (text.length * 6 - 1) * DATE.dot) / 2);
      [...text].forEach((c, i) => DIGITS[c].forEach((bits, line) => {
        for (let k = 0; k < 5; k++) {
          if (bits >> (4 - k) & 1) draw(left + (i * 6 + k) * DATE.dot + 2, DATE.y + line * DATE.dot + 2, 2, () => true);
        }
      }));
    }

    for (let i = 0; i < STARS; i++) {
      const x = 20 + random(WIDTH - 40), y = 20 + random(HEIGHT - 40);
      if (Math.hypot(x - MOON.x, y - MOON.y) < MOON.r + 25) continue;   // also not on its dark side
      if (showDate && Math.abs(y - DATE.y - 17) < 45) continue;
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
