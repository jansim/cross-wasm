// Draws the cover of a book: its title below the moon as it was when the book was
// made, with stars that differ from book to book and, on some, a shooting star. It
// is a PNG in pure black and white, at the size of the reader's screen, so nothing
// needs dithering or scaling on e-ink.
(function (root) {
  'use strict';
  const WIDTH = 480, HEIGHT = 800;
  const MOON = { x: 240, y: 325, r: 115 };
  const STARS = 45;
  const TITLE = { y: 610, width: 400, lines: 3 };   // y of its middle

  // How far the moon is ahead of the sun, in degrees: 0 is new, 90 the first
  // quarter, 180 full. The mean motion and its largest corrections (Meeus,
  // Astronomical Algorithms, chapter 48), good to about a degree or two hours.
  function moonPhase(date) {
    const t = (date / 86400000 - 10957.5) / 36525, sin = (degrees) => Math.sin(degrees * Math.PI / 180);
    const d = 297.8502 + 445267.1114 * t, sun = 357.5291 + 35999.0503 * t, moon = 134.9634 + 477198.8675 * t;
    const phase = d + 6.289 * sin(moon) - 2.1 * sin(sun) + 1.274 * sin(2 * d - moon) + 0.658 * sin(2 * d);
    return (phase % 360 + 360) % 360;
  }

  // The title and author, as a test for the pixels they cover, and their extent.
  function setText(title, author) {
    const c = document.createElement('canvas').getContext('2d', { willReadFrequently: true });
    c.canvas.width = WIDTH;
    c.canvas.height = HEIGHT;
    c.fillStyle = '#fff';
    c.textAlign = 'center';
    c.textBaseline = 'middle';
    const wrap = (text, style, size, most) => {   // the largest size, up to this one, that fits
      for (;; size -= 2) {
        c.font = `${style} ${size}px Georgia, serif`;
        const lines = [];
        for (const word of text.split(' ')) {
          const longer = lines.length ? `${lines[lines.length - 1]} ${word}` : word;
          if (lines.length && c.measureText(longer).width <= TITLE.width) lines[lines.length - 1] = longer;
          else lines.push(word);
        }
        const width = Math.max(...lines.map(l => c.measureText(l).width));
        if (size <= 18 || (lines.length <= most && width <= TITLE.width)) return lines.slice(0, most).map(text => ({ text, width, font: c.font, height: size * 1.25 }));
      }
    };
    const lines = [...wrap(title, 'bold', 54, TITLE.lines), ...(author ? wrap(author, 'italic', 32, 2) : [])];
    const height = lines.reduce((n, l) => n + l.height, 0), top = TITLE.y - height / 2, width = Math.max(...lines.map(l => l.width));
    let y = top;
    for (const l of lines) {
      c.font = l.font;
      c.fillText(l.text, WIDTH / 2, y + l.height / 2);
      y += l.height;
    }
    const { data } = c.getImageData(0, 0, WIDTH, HEIGHT);
    return {
      covers: (x, y) => data[(y * WIDTH + x) * 4 + 3] > 127,
      isNear: (x, y) => Math.abs(x - WIDTH / 2) < width / 2 + 25 && Math.abs(y - TITLE.y) < height / 2 + 20,
    };
  }

  // The seed decides about the stars. crc32 comes from epub.js, which needs it
  // for the ZIP file too.
  function drawCover({ title, author, seed, date }, crc32) {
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

    const text = setText(title, author);
    for (let y = 0; y < HEIGHT; y++) for (let x = 0; x < WIDTH; x++) if (text.covers(x, y)) draw(x, y, 0, () => true);

    for (let i = 0; i < STARS; i++) {
      const x = 20 + random(WIDTH - 40), y = 20 + random(HEIGHT - 40);
      if (Math.hypot(x - MOON.x, y - MOON.y) < MOON.r + 25 || text.isNear(x, y)) continue;   // also not on its dark side
      if (i < 7) draw(x, y, 14, (dx, dy) => Math.sqrt(Math.abs(dx)) + Math.sqrt(Math.abs(dy)) <= Math.sqrt(14));   // four points
      else { const r = 1 + random(3); draw(x, y, r, (dx, dy) => dx * dx + dy * dy <= r * r); }
    }

    if (random(4) === 0) {   // a shooting star, above the moon
      const left = 40 + random(WIDTH - 220), top = 40 + random(70), falls = random(2);
      for (let i = 0; i <= 140; i++) {   // from the tail to the head
        const r = Math.round(i / 45);
        draw(left + (falls ? i : 140 - i), top + (i >> 1), r, (dx, dy) => dx * dx + dy * dy <= r * r);
      }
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

  root.poetryCover = drawCover;
})(self);
