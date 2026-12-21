'use strict';

// GPIO numbers of the X4 Classic buttons (active low)
const PINS = { up: 0, down: 7, power: 3, left: 5, right: 2, confirm: 8, back: 9 };
const KEYS = {
  ArrowUp: 'up', PageUp: 'up',
  ArrowDown: 'down', PageDown: 'down',
  ArrowLeft: 'left', ArrowRight: 'right',
  Enter: 'confirm', ' ': 'confirm',
  Escape: 'back', Backspace: 'back',
  p: 'power', P: 'power',
};

const $ = (id) => document.getElementById(id);
const canvas = $('screen');
const ctx = canvas.getContext('2d');
const consoleEl = $('console');
const worker = new Worker('worker.js');

let ready = false;
let loaded = false;
let paused = false;
let landscape = false;
let lastFrame = null;
const held = new Set();

// ---- screen ----------------------------------------------------------------

const PAPER = [0xec, 0xeb, 0xe4];
const INK = [0x1c, 0x1c, 0x1c];
const lut = new Uint32Array(256);
for (let v = 0; v < 256; v++) {
  const t = v / 255;
  const r = Math.round(INK[0] + (PAPER[0] - INK[0]) * t);
  const g = Math.round(INK[1] + (PAPER[1] - INK[1]) * t);
  const b = Math.round(INK[2] + (PAPER[2] - INK[2]) * t);
  lut[v] = (255 << 24) | (b << 16) | (g << 8) | r; // little-endian RGBA
}

function draw() {
  if (!lastFrame) return;
  const { w, h, px } = lastFrame;
  // The panel is 800x480 landscape; the device is held in portrait,
  // which is the panel rotated a quarter turn clockwise.
  const cw = landscape ? w : h, ch = landscape ? h : w;
  if (canvas.width !== cw || canvas.height !== ch) { canvas.width = cw; canvas.height = ch; }
  const img = ctx.createImageData(cw, ch);
  const out = new Uint32Array(img.data.buffer);
  if (landscape) {
    for (let i = 0; i < w * h; i++) out[i] = lut[px[i]];
  } else {
    for (let y = 0; y < ch; y++) {
      const row = y * cw;
      for (let x = 0; x < cw; x++) out[row + x] = lut[px[(h - 1 - x) * w + y]];
    }
  }
  ctx.putImageData(img, 0, 0);
}

function blank() {
  ctx.fillStyle = `rgb(${PAPER.join(',')})`;
  ctx.fillRect(0, 0, canvas.width, canvas.height);
}
blank();

// ---- ui helpers --------------------------------------------------------------

let toastTimer = 0;
function toast(text, err = false) {
  const t = $('toast');
  t.textContent = text;
  t.className = 'toast on' + (err ? ' err' : '');
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => { t.className = 'toast'; }, err ? 6000 : 2500);
}

function log(text) {
  const atBottom = consoleEl.scrollTop + consoleEl.clientHeight >= consoleEl.scrollHeight - 4;
  consoleEl.textContent += text;
  if (consoleEl.textContent.length > 300000) consoleEl.textContent = consoleEl.textContent.slice(-200000);
  if (atBottom) consoleEl.scrollTop = consoleEl.scrollHeight;
}

function fmtSize(n) {
  if (n < 1024) return n + ' B';
  if (n < 1 << 20) return (n / 1024).toFixed(1) + ' KB';
  return (n / (1 << 20)).toFixed(1) + ' MB';
}

function setLoaded() {
  loaded = true;
  $('hint').classList.add('hidden');
  for (const id of ['reset', 'pause', 'format', 'refresh']) $(id).disabled = false;
}

// ---- worker ------------------------------------------------------------------

worker.onmessage = (e) => {
  const m = e.data;
  switch (m.type) {
    case 'ready': ready = true; break;
    case 'loaded': setLoaded(); toast('Firmware loaded, booting…'); break;
    case 'frame': lastFrame = m; draw(); break;
    case 'console': log(m.text); break;
    case 'error': toast(m.text, true); log('[emulator] ' + m.text + '\n'); break;
    case 'stats':
      $('stats').textContent =
        `${m.status} · ${m.emu.toFixed(1)} s emulated · ${m.ratio.toFixed(2)}× real time · ` +
        `${m.mips.toFixed(0)} MIPS · ${m.frames} refreshes` + (m.restarts ? ` · ${m.restarts} restarts` : '');
      break;
    case 'files': {
      const ul = $('files');
      ul.textContent = '';
      if (!m.files.length) { ul.innerHTML = '<li class="empty">Empty</li>'; break; }
      for (const f of m.files) {
        const li = document.createElement('li');
        const a = document.createElement('a');
        a.textContent = f.path;
        a.title = 'Download';
        a.onclick = () => worker.postMessage({ type: 'download', path: f.path });
        const s = document.createElement('span');
        s.className = 'size';
        s.textContent = fmtSize(f.size);
        li.append(a, s);
        ul.append(li);
      }
      break;
    }
    case 'download': {
      const url = URL.createObjectURL(new Blob([m.data]));
      const a = document.createElement('a');
      a.href = url;
      a.download = m.path.split('/').pop();
      a.click();
      setTimeout(() => URL.revokeObjectURL(url), 1000);
      break;
    }
  }
};
worker.onerror = (e) => toast('Worker error: ' + e.message, true);

// ---- files -------------------------------------------------------------------

async function handleFiles(list, forceSd = false) {
  const files = [...list];
  if (!files.length) return;
  if (!ready) { toast('Still starting, try again in a moment.', true); return; }
  const fw = forceSd ? null : files.find(f => /\.bin$/i.test(f.name));
  const img = forceSd ? null : files.find(f => /\.(img|iso)$/i.test(f.name));
  if (fw) {
    const data = await fw.arrayBuffer();
    worker.postMessage({ type: 'load', data }, [data]);
    log(`[emulator] loading ${fw.name} (${fmtSize(fw.size)})\n`);
  }
  if (img) {
    const data = await img.arrayBuffer();
    worker.postMessage({ type: 'sdimage', data }, [data]);
  }
  const rest = files.filter(f => f !== fw && f !== img);
  if (rest.length) {
    if (!loaded && !fw) { toast('Load a firmware .bin first, then add files.', true); return; }
    const out = [];
    for (const f of rest) {
      const path = '/' + (f.webkitRelativePath || f.name);
      out.push({ path, data: await f.arrayBuffer() });
    }
    worker.postMessage({ type: 'files', files: out }, out.map(f => f.data));
    toast(`Copied ${rest.length} file${rest.length > 1 ? 's' : ''} to the SD card, restarting`);
  }
}

let dragDepth = 0;
window.addEventListener('dragenter', (e) => { e.preventDefault(); dragDepth++; $('dropping').classList.add('on'); });
window.addEventListener('dragleave', () => { if (--dragDepth <= 0) { dragDepth = 0; $('dropping').classList.remove('on'); } });
window.addEventListener('dragover', (e) => e.preventDefault());
window.addEventListener('drop', (e) => {
  e.preventDefault();
  dragDepth = 0;
  $('dropping').classList.remove('on');
  handleFiles(e.dataTransfer.files);
});
$('pick-fw').onchange = (e) => { handleFiles(e.target.files); e.target.value = ''; };
$('pick-sd').onchange = (e) => { handleFiles(e.target.files, true); e.target.value = ''; };
$('pick-img').onchange = async (e) => {
  const f = e.target.files[0];
  e.target.value = '';
  if (!f) return;
  if (!loaded) { toast('Load a firmware .bin first.', true); return; }
  const data = await f.arrayBuffer();
  worker.postMessage({ type: 'sdimage', data }, [data]);
};

// ---- buttons -----------------------------------------------------------------

function press(name, down) {
  if (!loaded) return;
  if (down === held.has(name)) return;
  if (down) held.add(name); else held.delete(name);
  document.querySelectorAll(`[data-btn="${name}"]`).forEach(b => b.classList.toggle('down', down));
  worker.postMessage({ type: 'button', pin: PINS[name], down });
}

for (const b of document.querySelectorAll('[data-btn]')) {
  const name = b.dataset.btn;
  b.addEventListener('pointerdown', (e) => { e.preventDefault(); b.setPointerCapture(e.pointerId); press(name, true); });
  b.addEventListener('pointerup', () => press(name, false));
  b.addEventListener('pointercancel', () => press(name, false));
}

window.addEventListener('keydown', (e) => {
  if (e.target.closest('input, select, textarea') || e.ctrlKey || e.metaKey || e.altKey) return;
  const name = KEYS[e.key];
  if (!name) return;
  e.preventDefault();
  if (!e.repeat) press(name, true);
});
window.addEventListener('keyup', (e) => {
  const name = KEYS[e.key];
  if (name) press(name, false);
});
window.addEventListener('blur', () => { for (const n of [...held]) press(n, false); });

// ---- controls ----------------------------------------------------------------

$('reset').onclick = () => worker.postMessage({ type: 'reset' });
$('pause').onclick = () => {
  paused = !paused;
  $('pause').textContent = paused ? 'Resume' : 'Pause';
  worker.postMessage({ type: 'pause', value: paused });
};
$('speed').onchange = (e) => worker.postMessage({ type: 'speed', value: +e.target.value });
$('landscape').onchange = (e) => {
  landscape = e.target.checked;
  $('device').classList.toggle('landscape', landscape);
  if (lastFrame) draw(); else {
    canvas.width = landscape ? 800 : 480; canvas.height = landscape ? 480 : 800; blank();
  }
};
$('format').onclick = () => {
  if (confirm('Replace the SD card with a blank one? Files on the current card are lost.')) {
    worker.postMessage({ type: 'format' });
  }
};
$('refresh').onclick = () => worker.postMessage({ type: 'list' });
$('clear').onclick = () => { consoleEl.textContent = ''; };
