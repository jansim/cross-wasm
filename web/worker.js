// Runs the emulator off the main thread, paced to real time.
'use strict';

const HZ = 240e6;
let x = null;            // wasm exports
let loaded = false;
let paused = false;
let speed = 1;           // emulated seconds per wall second; 0 = as fast as possible
let lastFrame = -1;
let debt = 0;            // emulated cycles owed to the wall clock
let lastTick = 0;
let statT = 0, statInsns = 0, statEmu = 0;
// Button, Home-key and touch changes are queued in emulated time so that even
// a very short tap is held long enough (MIN_GAP) for the firmware to see it.
// Touch moves keep their order but need no gap.
const MIN_GAP = 0.08 * HZ;
let pending = [];         // {apply, at}
let lastEventAt = 0;
let firmware = null;      // the loaded image, to reload it as another device
const BOARDS = ['X4 Classic', 'X4 Pro'];
const enc = new TextEncoder();
const dec = new TextDecoder();

function put(bytes) {
  const p = x.xt_alloc(bytes.length);
  new Uint8Array(x.memory.buffer, p, bytes.length).set(bytes);
  return [p, bytes.length];
}
function buf(n) { return new Uint8Array(x.memory.buffer, x.xt_buf_ptr(), n).slice(); }
// Text in the staging buffer; n defaults to its whole length (e.g. the error
// message after a call returned -1).
function bufText(n = x.xt_buf_len()) { return dec.decode(buf(n)); }

async function init() {
  const [wasm, rom] = await Promise.all([
    fetch('xtemu.wasm').then(r => { if (!r.ok) throw new Error('xtemu.wasm: ' + r.status); return r.arrayBuffer(); }),
    fetch('esp32s3_rom.bin').then(r => { if (!r.ok) throw new Error('esp32s3_rom.bin: ' + r.status); return r.arrayBuffer(); }),
  ]);
  const { instance } = await WebAssembly.instantiate(wasm, {});
  x = instance.exports;
  const [p, n] = put(new Uint8Array(rom));
  x.xt_set_rom(p, n);
  x.xt_free(p, n);
  postMessage({ type: 'ready' });
}

function localUnixTime() {
  const d = new Date();
  return d.getTime() / 1000 - d.getTimezoneOffset() * 60;
}

// board: 0 = X4 Classic, 1 = X4 Pro, 'auto' = from the image.
function load(fw, board) {
  firmware = fw;
  const [p, n] = put(new Uint8Array(fw));
  const r = x.xt_load(p, n, 2048, board === 'auto' ? 255 : board);
  x.xt_free(p, n);
  if (r !== 0) {
    postMessage({ type: 'error', text: 'Could not load firmware: ' + bufText() });
    return;
  }
  x.xt_set_time(localUnixTime());
  loaded = true;
  pending = []; lastEventAt = 0;
  lastFrame = -1;
  debt = 0;
  lastTick = performance.now();
  statT = lastTick; statInsns = x.xt_insns(); statEmu = x.xt_time();
  const b = x.xt_board();
  postMessage({ type: 'loaded', board: b, auto: board === 'auto' });
  postMessage({ type: 'console', text: `[emulator] device: ${BOARDS[b]}${board === 'auto' ? ' (from the firmware)' : ''}\n` });
  sendFiles();
}

function sendFrame() {
  const f = x.xt_fb_frame();
  if (f === lastFrame) return;
  lastFrame = f;
  const w = x.xt_fb_width(), h = x.xt_fb_height();
  const px = new Uint8Array(x.memory.buffer, x.xt_fb_ptr(), w * h).slice();
  postMessage({ type: 'frame', w, h, px }, [px.buffer]);
}

function sendConsole() {
  const n = x.xt_console();
  if (n > 0) postMessage({ type: 'console', text: bufText(n) });
}

function sendFiles() {
  if (!x || !loaded) return;
  const n = x.xt_sd_list();
  const files = bufText(n).split('\n').filter(Boolean).map(l => {
    const [path, size] = l.split('\t');
    return { path, size: +size };
  });
  postMessage({ type: 'files', files });
}

function nowCycles() { return x.xt_time() * HZ; }

function queue(apply, gap = MIN_GAP) {
  const at = Math.max(nowCycles(), lastEventAt + gap);
  lastEventAt = at;
  pending.push({ apply, at });
}

// Apply due input events; return how many cycles may run before the next one.
function applyButtons(limit) {
  const now = nowCycles();
  while (pending.length && pending[0].at <= now) pending.shift().apply();
  return pending.length ? Math.max(1, Math.min(limit, pending[0].at - now)) : limit;
}

function runChunk(limit) {
  const n = x.xt_run(applyButtons(limit));
  applyButtons(limit);
  return n;
}

function status() {
  const s = x.xt_status();
  return s & 1 ? 'halted' : s & 2 ? 'deep sleep' : paused ? 'paused' : 'running';
}

function tick() {
  const now = performance.now();
  let dt = Math.min(now - lastTick, 250);
  lastTick = now;
  if (loaded && !paused && !(x.xt_status() & 1)) {
    const deadline = now + 40;    // never block the worker for long
    if (speed > 0) {
      debt += dt / 1000 * HZ * speed;
      while (debt > 0 && performance.now() < deadline) {
        const n = runChunk(Math.min(debt, 12e6));
        if (n <= 0) { debt = 0; break; }
        debt -= n;
      }
      if (debt > HZ / 4) debt = HZ / 4;   // fell behind: drop it instead of racing
    } else {
      while (performance.now() < deadline) {
        if (runChunk(24e6) <= 0) break;
      }
      debt = 0;
    }
    sendFrame();
    sendConsole();
    if (x.xt_status() & 1) {
      const n = x.xt_halt_reason();
      postMessage({ type: 'error', text: 'Emulation stopped: ' + bufText(n) });
    }
  }
  if (loaded && now - statT > 500) {
    const insns = x.xt_insns(), emu = x.xt_time();
    const wall = (now - statT) / 1000;
    postMessage({
      type: 'stats',
      emu,
      ratio: (emu - statEmu) / wall,
      mips: (insns - statInsns) / wall / 1e6,
      frames: x.xt_fb_frame(),
      restarts: x.xt_restarts(),
      status: status(),
    });
    statT = now; statInsns = insns; statEmu = emu;
  }
  setTimeout(tick, 8);
}

onmessage = (e) => {
  const m = e.data;
  if (!x) return;
  switch (m.type) {
    case 'load': load(m.data, m.board); break;
    case 'board':
      // the same firmware as another device (keeps the SD card)
      if (firmware) load(firmware, m.board);
      break;
    case 'button':
      if (loaded) queue(() => x.xt_button(m.pin, m.down ? 1 : 0));
      break;
    case 'home':
      if (loaded) queue(() => x.xt_home(m.down ? 1 : 0));
      break;
    case 'touch':
      // panel pixels; moves need no gap, presses and lifts do
      if (loaded) queue(() => x.xt_touch(m.x, m.y, m.down ? 1 : 0), m.move ? 0 : MIN_GAP);
      break;
    case 'reset':
      if (loaded) { x.xt_reset(); x.xt_set_time(localUnixTime()); lastFrame = -1; }
      break;
    case 'pause': paused = m.value; break;
    case 'speed': speed = m.value; debt = 0; break;
    case 'files': {
      if (!loaded) { postMessage({ type: 'error', text: 'Load a firmware first, then add files.' }); break; }
      for (const f of m.files) {
        const [pp, pn] = put(enc.encode(f.path));
        const [dp, dn] = put(new Uint8Array(f.data));
        const r = x.xt_sd_write(pp, pn, dp, dn);
        x.xt_free(pp, pn); x.xt_free(dp, dn);
        if (r !== 0) postMessage({ type: 'error', text: `Could not copy ${f.path}: ${bufText()}` });
        else postMessage({ type: 'console', text: `[emulator] copied ${f.path} (${f.data.byteLength} bytes) to SD card\n` });
      }
      // The firmware caches FAT and directory sectors of the mounted card, so
      // changing the card under it is like swapping cards: restart the device.
      x.xt_reset();
      x.xt_set_time(localUnixTime());
      lastFrame = -1;
      postMessage({ type: 'console', text: '[emulator] restarted so the firmware sees the new files\n' });
      sendFiles();
      break;
    }
    case 'sdimage': {
      if (!loaded) { postMessage({ type: 'error', text: 'Load a firmware first.' }); break; }
      const [p, n] = put(new Uint8Array(m.data));
      x.xt_sd_image(p, n);
      x.xt_free(p, n);
      x.xt_reset();
      x.xt_set_time(localUnixTime());
      postMessage({ type: 'console', text: `[emulator] inserted SD card image (${m.data.byteLength} bytes) and restarted\n` });
      sendFiles();
      break;
    }
    case 'format':
      if (loaded) { x.xt_sd_format(2048); x.xt_reset(); x.xt_set_time(localUnixTime()); sendFiles(); }
      break;
    case 'list': sendFiles(); break;
    case 'download': {
      const [pp, pn] = put(enc.encode(m.path));
      const n = x.xt_sd_read(pp, pn);
      x.xt_free(pp, pn);
      if (n >= 0) {
        const data = buf(n);
        postMessage({ type: 'download', path: m.path, data }, [data.buffer]);
      }
      break;
    }
    case 'uart': {
      const [p, n] = put(enc.encode(m.text));
      x.xt_uart_input(p, n);
      x.xt_free(p, n);
      break;
    }
  }
};

init().then(() => { lastTick = performance.now(); tick(); })
  .catch(err => postMessage({ type: 'error', text: 'Could not start the emulator: ' + err.message }));
