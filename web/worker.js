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
const BOARDS = ['X4 Classic', 'X4 Pro'];
// The stock Xteink firmware only stays on if Power is held for about 2 s after
// it is switched on (otherwise it goes straight back to deep sleep), so after
// loading or restarting it the worker holds Power for the user.
const POWER_PIN = 3;
const POWER_ON_HOLD = 2.5 * HZ;
const STOCK_MARKER = '/sdcard/XTData/';
let autoPower = false;
// The emulated device always has a USB host attached (for the serial console).
// Some firmware (CrossInk on the X4 Pro) takes a power-on with USB attached for
// a charger being plugged in and goes straight back to deep sleep, as the
// real device would; one then presses Power to switch it on. The worker does
// that once for the user if the firmware sleeps soon after power-on, before
// any input.
const WAKE_WINDOW = 3 * HZ;
const WAKE_HOLD = 1.5 * HZ;
let bootAt = 0;           // emulated cycles at the last power-on
let wakeTried = false;    // the one automatic wake press is used up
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
    // revalidated so the wasm always matches this worker after a deploy
    fetch('xtemu.wasm', { cache: 'no-cache' }).then(r => { if (!r.ok) throw new Error('xtemu.wasm: ' + r.status); return r.arrayBuffer(); }),
    fetch('esp32s3_rom.bin').then(r => { if (!r.ok) throw new Error('esp32s3_rom.bin: ' + r.status); return r.arrayBuffer(); }),
  ]);
  const { instance } = await WebAssembly.instantiate(wasm, {});
  x = instance.exports;
  const [p, n] = put(new Uint8Array(rom));
  x.xt_set_rom(p, n);
  x.xt_free(p, n);
  postMessage({ type: 'ready' });
}

// Files for the card inserted when the page opens, listed in sd/index.json
// (e.g. sd/Books/<book>.epub goes to /Books/<book>.epub). Fetched once.
let defaultCard = null;
function defaultCardFiles() {
  defaultCard ??= (async () => {
    try {
      const r = await fetch('sd/index.json');
      if (!r.ok) return [];
      const { files = [] } = await r.json();
      const out = [];
      for (const path of files) {
        const f = await fetch('sd/' + path.split('/').map(encodeURIComponent).join('/'));
        if (f.ok) out.push({ path: '/' + path, data: new Uint8Array(await f.arrayBuffer()) });
        else postMessage({ type: 'console', text: `[emulator] could not fetch default card file ${path}: ${f.status}\n` });
      }
      return out;
    } catch (err) {
      postMessage({ type: 'console', text: `[emulator] could not fetch the default card files: ${err.message}\n` });
      return [];
    }
  })();
  return defaultCard;
}

function writeFile(path, data) {
  const [pp, pn] = put(enc.encode(path));
  const [dp, dn] = put(data);
  const r = x.xt_sd_write(pp, pn, dp, dn);
  x.xt_free(pp, pn); x.xt_free(dp, dn);
  return r;
}

function localUnixTime() {
  const d = new Date();
  return d.getTime() / 1000 - d.getTimezoneOffset() * 60;
}

function contains(bytes, text) {
  const t = enc.encode(text), first = t[0];
  outer: for (let i = bytes.indexOf(first); i >= 0 && i <= bytes.length - t.length; i = bytes.indexOf(first, i + 1)) {
    for (let j = 1; j < t.length; j++) if (bytes[i + j] !== t[j]) continue outer;
    return true;
  }
  return false;
}

// Hold Power from now on for POWER_ON_HOLD (stock firmware only).
function powerOn() {
  pending = []; lastEventAt = 0; powerHeldUntil = 0;
  bootAt = nowCycles(); wakeTried = false;
  if (!autoPower) return;
  const now = nowCycles();
  pending.push({ apply: () => x.xt_button(POWER_PIN, 1), at: now },
    { apply: () => x.xt_button(POWER_PIN, 0), at: now + POWER_ON_HOLD });
  lastEventAt = now + POWER_ON_HOLD;
  postMessage({ type: 'console', text: '[emulator] holding Power for 2.5 s to switch the Xteink firmware on\n' });
}

// Power-cycle the device (keeps flash and the SD card).
function restart() {
  x.xt_reset();
  x.xt_set_time(localUnixTime());
  lastFrame = -1;
  powerOn();
}

// board: 0 = X4 Classic, 1 = X4 Pro, 'auto' = from the image. A device only
// runs firmware built for it: an image that names the other board is refused.
async function load(fw, board) {
  {
    const [p, n] = put(new Uint8Array(fw));
    const built = x.xt_detect(p, n);
    x.xt_free(p, n);
    if (board !== 'auto' && built !== 255 && built !== board) {
      postMessage({ type: 'error', text: `This firmware is built for the ${BOARDS[built]}, not the ${BOARDS[board]}. Set Device to ${BOARDS[built]} to run it.` });
      return;
    }
  }
  // The first firmware gets a new card; later ones keep it.
  const fresh = !loaded;
  const files = fresh ? await defaultCardFiles() : [];
  const bytes = new Uint8Array(fw);
  autoPower = contains(bytes, STOCK_MARKER);
  const [p, n] = put(bytes);
  const r = x.xt_load(p, n, 2048, board === 'auto' ? 255 : board);
  x.xt_free(p, n);
  if (r !== 0) {
    postMessage({ type: 'error', text: 'Could not load firmware: ' + bufText() });
    return;
  }
  // Nothing has run yet, so the firmware finds these files when it mounts the card.
  for (const f of files) {
    if (writeFile(f.path, f.data) !== 0) postMessage({ type: 'error', text: `Could not copy ${f.path}: ${bufText()}` });
  }
  if (files.length) postMessage({ type: 'console', text: `[emulator] inserted a card with ${files.map(f => f.path).join(', ')}\n` });
  x.xt_set_time(localUnixTime());
  loaded = true;
  powerOn();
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

let powerHeldUntil = 0;   // a wake press is held at least until then

// Queue an input change; `pin`/`down` name a button, for the stock firmware's
// Power handling.
function queue(apply, gap = MIN_GAP, pin = -1, down = false) {
  wakeTried = true;   // the user is driving it
  let at = Math.max(nowCycles(), lastEventAt + gap);
  if (autoPower && pin === POWER_PIN) {
    // Waking the stock firmware also needs Power held for about 2 s, so a
    // press while it is off (in deep sleep) is held that long.
    if (down && x.xt_status() & 2) powerHeldUntil = at + POWER_ON_HOLD;
    else if (!down) { at = Math.max(at, powerHeldUntil); powerHeldUntil = 0; }
  }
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
    // asleep right after power-on: press Power once (see WAKE_WINDOW)
    if (!autoPower && !wakeTried && x.xt_status() & 2 && nowCycles() - bootAt < WAKE_WINDOW) {
      wakeTried = true;
      const t = nowCycles();
      pending.push({ apply: () => x.xt_button(POWER_PIN, 1), at: t },
        { apply: () => x.xt_button(POWER_PIN, 0), at: t + WAKE_HOLD });
      lastEventAt = t + WAKE_HOLD;
      postMessage({ type: 'console', text: '[emulator] the firmware went to sleep right after power-on: holding Power for 1.5 s to switch it on\n' });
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
    case 'load':   // async: fetches the default card first
      load(m.data, m.board).catch(err => postMessage({ type: 'error', text: 'Could not load firmware: ' + err.message }));
      break;
    case 'button':
      if (loaded) queue(() => x.xt_button(m.pin, m.down ? 1 : 0), MIN_GAP, m.pin, m.down);
      break;
    case 'home':
      if (loaded) queue(() => x.xt_home(m.down ? 1 : 0));
      break;
    case 'touch':
      // panel pixels; moves need no gap, presses and lifts do
      if (loaded) queue(() => x.xt_touch(m.x, m.y, m.down ? 1 : 0), m.move ? 0 : MIN_GAP);
      break;
    case 'reset':
      if (loaded) restart();
      break;
    case 'pause': paused = m.value; break;
    case 'speed': speed = m.value; debt = 0; break;
    case 'files': {
      if (!loaded) { postMessage({ type: 'error', text: 'Load a firmware first, then add files.' }); break; }
      for (const f of m.files) {
        const r = writeFile(f.path, new Uint8Array(f.data));
        if (r !== 0) postMessage({ type: 'error', text: `Could not copy ${f.path}: ${bufText()}` });
        else postMessage({ type: 'console', text: `[emulator] copied ${f.path} (${f.data.byteLength} bytes) to SD card\n` });
      }
      // The firmware caches FAT and directory sectors of the mounted card, so
      // changing the card under it is like swapping cards: restart the device.
      restart();
      postMessage({ type: 'console', text: '[emulator] restarted so the firmware sees the new files\n' });
      sendFiles();
      break;
    }
    case 'sdimage': {
      if (!loaded) { postMessage({ type: 'error', text: 'Load a firmware first.' }); break; }
      const [p, n] = put(new Uint8Array(m.data));
      x.xt_sd_image(p, n);
      x.xt_free(p, n);
      restart();
      postMessage({ type: 'console', text: `[emulator] inserted SD card image (${m.data.byteLength} bytes) and restarted\n` });
      sendFiles();
      break;
    }
    case 'format':
      if (loaded) { x.xt_sd_format(2048); restart(); sendFiles(); }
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

init().then(() => { lastTick = performance.now(); tick(); defaultCardFiles(); })
  .catch(err => postMessage({ type: 'error', text: 'Could not start the emulator: ' + err.message }));
