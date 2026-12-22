// Finds the web pages a CrossPoint firmware serves (File Manager, Settings, ...)
// in its image, where they are stored gzipped, so the emulator can show exactly
// those of the running firmware. Loaded into worker.js.
'use strict';

let webPages = new Map();     // path or file name -> {body, type}; empty without a web UI
let isCrossPoint = false;     // CrossPoint itself, not a fork that may number its settings differently

const hasWebUi = () => webPages.has('/') && webPages.has('/files');

function findWebPages(fw) {
  webPages = new Map();
  for (let i = fw.indexOf(0x1f); i >= 0 && i < fw.length - 18; i = fw.indexOf(0x1f, i + 1)) {
    if (fw[i + 1] !== 0x8b || fw[i + 2] !== 8 || (fw[i + 3] & ~8)) continue;
    let at = i + 10;
    if (fw[i + 3] & 8) while (fw[at++]);   // file name
    let data;
    try { data = inflate(fw, at); } catch { continue; }   // not a gzip file after all
    const [name, type] = identify(dec.decode(data));
    if (name && !webPages.has(name)) webPages.set(name, { body: data, type });
  }
  const home = webPages.get('/');
  isCrossPoint = !!home && dec.decode(home.body).includes('<title>CrossPoint Reader</title>');
}

// The image doesn't say which file is which: tell by what is in them.
function identify(text) {
  const has = (s) => text.includes(s);
  if (/^<!doctype html/i.test(text)) {
    const page = has('/api/files') ? '/files' : has('/api/settings') ? '/settings' : has('/api/fonts') ? '/fonts'
      : has('loadPlugins(null)') ? '' : has('plugin-host.js') ? '/plugins' : has('/api/status') ? '/' : '';
    return [page, 'text/html'];
  }
  if (text.startsWith('<svg')) return [has('<symbol') ? 'icons.svg' : 'icon.svg', 'image/svg+xml'];
  if (has('registerPlugin')) return ['plugin-host.js', 'text/javascript'];
  if (has('JSZip v')) return ['jszip.min.js', 'text/javascript'];
  if (has('DEFENSIVE_STYLE')) return ['epub-optimizer.js', 'text/javascript'];
  if (has('--font-color')) return ['style.css', 'text/css'];
  return [''];
}

// The page or asset at a path of the device, if the firmware has it. Forks
// serve the assets at other paths, but there is one style sheet and one icon.
function webPage(path) {
  const file = path.slice(path.lastIndexOf('/') + 1);
  return webPages.get(path) || webPages.get(file) ||
    (/\.css$/.test(file) ? webPages.get('style.css') : /\.svg$/.test(file) ? webPages.get('icon.svg') : undefined);
}

// ---- inflate -----------------------------------------------------------------------

// DecompressionStream fails when anything follows the compressed data, and where
// a file ends in the image is only known once it is decompressed: so inflate
// (RFC 1951) here. Throws on invalid data, or when the size in the gzip trailer
// doesn't match.
function inflate(src, pos) {
  const ORDER = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
  const LIMIT = 4 << 20;
  let out = new Uint8Array(1 << 16), n = 0, hold = 0, held = 0;
  const bits = (count) => {
    while (held < count) {
      if (pos >= src.length) throw new Error('truncated');
      hold |= src[pos++] << held;
      held += 8;
    }
    const v = hold & ((1 << count) - 1);
    hold >>>= count;
    held -= count;
    return v;
  };
  const room = (count) => {
    if (n + count > LIMIT) throw new Error('too large');
    if (n + count <= out.length) return;
    const bigger = new Uint8Array(Math.max(out.length * 2, n + count));
    bigger.set(out);
    out = bigger;
  };
  // Canonical Huffman code: how many codes there are of each length, and the symbols in order.
  const code = (lengths) => {
    const count = new Uint16Array(16), start = new Uint16Array(16), symbols = new Uint16Array(lengths.length);
    for (const l of lengths) count[l]++;
    count[0] = 0;
    for (let l = 1; l < 15; l++) start[l + 1] = start[l] + count[l];
    lengths.forEach((l, s) => { if (l) symbols[start[l]++] = s; });
    return { count, symbols };
  };
  const symbol = ({ count, symbols }) => {
    let value = 0, first = 0, index = 0;
    for (let l = 1; l < 16; l++) {
      value |= bits(1);
      if (value - count[l] < first) return symbols[index + value - first];
      index += count[l];
      first = (first + count[l]) << 1;
      value <<= 1;
    }
    throw new Error('bad code');
  };

  for (let last = 0; !last;) {
    last = bits(1);
    const type = bits(2);
    if (type === 3) throw new Error('bad block');
    if (type === 0) {
      hold = held = 0;      // never holds a whole byte here
      const size = src[pos] | src[pos + 1] << 8;
      if ((size ^ 0xffff) !== (src[pos + 2] | src[pos + 3] << 8)) throw new Error('bad block');
      room(size);
      out.set(src.subarray(pos + 4, pos + 4 + size), n);
      pos += 4 + size;
      n += size;
      continue;
    }
    let literals, distances;
    if (type === 1) {
      literals = code(Array.from({ length: 288 }, (_, i) => (i < 144 ? 8 : i < 256 ? 9 : i < 280 ? 7 : 8)));
      distances = code(new Array(30).fill(5));
    } else {
      const nl = bits(5) + 257, nd = bits(5) + 1, nc = bits(4) + 4;
      const small = new Array(19).fill(0), lengths = [];
      for (let i = 0; i < nc; i++) small[ORDER[i]] = bits(3);
      const lengthCode = code(small);
      while (lengths.length < nl + nd) {
        const s = symbol(lengthCode);
        if (s < 16) { lengths.push(s); continue; }
        if (s === 16 && !lengths.length) throw new Error('bad lengths');
        const value = s === 16 ? lengths[lengths.length - 1] : 0;
        for (let r = s === 16 ? 3 + bits(2) : s === 17 ? 3 + bits(3) : 11 + bits(7); r > 0; r--) lengths.push(value);
      }
      if (lengths.length !== nl + nd) throw new Error('bad lengths');
      literals = code(lengths.slice(0, nl));
      distances = code(lengths.slice(nl));
    }
    for (;;) {
      const s = symbol(literals);
      if (s < 256) { room(1); out[n++] = s; continue; }
      if (s === 256) break;
      if (s > 285) throw new Error('bad length');
      const e = s < 265 || s === 285 ? 0 : (s - 261) >> 2;
      const length = s === 285 ? 258 : s < 265 ? s - 254 : ((4 + ((s - 261) & 3)) << e) + 3 + bits(e);
      const d = symbol(distances);
      if (d > 29) throw new Error('bad distance');
      const f = d < 4 ? 0 : (d - 2) >> 1;
      const distance = d < 4 ? d + 1 : ((2 + (d & 1)) << f) + 1 + bits(f);
      if (distance > n) throw new Error('bad distance');
      room(length);
      for (let i = 0; i < length; i++, n++) out[n] = out[n - distance];
    }
  }
  const size = pos + 4;     // after the CRC
  if ((src[size] | src[size + 1] << 8 | src[size + 2] << 16 | src[size + 3] << 24) !== n) throw new Error('bad size');
  return out.slice(0, n);
}
