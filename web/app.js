'use strict';

// GPIO numbers of the buttons (active low). The X4 Pro has only the two side
// keys (up/down) and power; Back/Confirm come from the touchscreen and the
// capacitive Home key ('home', not a GPIO).
const PINS = { up: 0, down: 7, power: 3, left: 5, right: 2, confirm: 8, back: 9 };
const KEYS = {
  ArrowUp: 'up', PageUp: 'up',
  ArrowDown: 'down', PageDown: 'down',
  ArrowLeft: 'left', ArrowRight: 'right',
  Enter: 'confirm', ' ': 'confirm',
  Escape: 'back', Backspace: 'back',
  p: 'power', P: 'power',
};
const PRO_KEYS = {
  ArrowUp: 'up', PageUp: 'up', ArrowLeft: 'up',
  ArrowDown: 'down', PageDown: 'down', ArrowRight: 'down',
  Escape: 'home', Backspace: 'home', h: 'home', H: 'home',
  p: 'power', P: 'power',
};
const X4C = 0, X4PRO = 1;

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
let board = X4C;          // the device running (from the worker)

// ---- device model ----------------------------------------------------------------

// The device selector (X4 Classic by default). A device only runs firmware built
// for it. ?device=x4c / x4pro preselects one.
const deviceParam = (() => {
  const want = (new URLSearchParams(location.search).get('device') || '').toLowerCase();
  if (want === 'x4pro' || want === 'pro') return X4PRO;
  if (want === 'x4c' || want === 'classic') return X4C;
  return null;
})();
if (deviceParam !== null) $('model').value = String(deviceParam);
function modelChoice() { return +$('model').value; }
function showBoard() {
  const b = loaded ? board : modelChoice();
  document.body.classList.toggle('pro', b === X4PRO);
}
showBoard();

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
  loadedWaiters.splice(0).forEach(f => f());
}

// ---- worker ------------------------------------------------------------------

worker.onmessage = (e) => {
  const m = e.data;
  switch (m.type) {
    case 'ready': ready = true; readyWaiters.splice(0).forEach(f => f()); break;
    case 'loaded':
      for (const n of [...held]) press(n, false);
      board = m.board;
      setLoaded();
      $('web-ui').disabled = !m.webUi;
      $('web-ui').title = m.webUi ? 'Open the pages the device serves to a browser: File Manager, Settings, Fonts, Plugins'
        : 'The running firmware has no web UI the emulator can show';
      showBoard();
      toast(`Firmware loaded as ${board === X4PRO ? 'X4 Pro' : 'X4 Classic'}, booting…`);
      break;
    case 'frame': lastFrame = m; draw(); break;
    case 'setup': $('setup-note').hidden = !m.pending; break;
    case 'console': log(m.text); break;
    case 'error': toast(m.text, true); log('[emulator] ' + m.text + '\n'); break;
    case 'stats':
      $('stats').textContent =
        `${m.status} · ${m.ratio.toFixed(2)}× real time · ` +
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
    case 'plugins': showPlugins(m); break;   // plugins.js
    case 'pluginblocked': showBlocked(m.host); break;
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

// Folders whose top level holds one of these are CrossPoint SD-card plugins.
const PLUGIN_MARKERS = ['manifest.json', 'plugin.js', 'device.json'];
const JUNK = /(^|\/)(\.DS_Store|Thumbs\.db|desktop\.ini|\._[^/]*)$|(^|\/)__MACOSX\//;

// Read a dropped FileSystemEntry tree into [{rel, file}] (rel uses '/').
async function readEntry(entry, prefix, out) {
  if (entry.isFile) {
    const file = await new Promise((res, rej) => entry.file(res, rej));
    out.push({ rel: prefix + entry.name, file });
  } else if (entry.isDirectory) {
    const reader = entry.createReader();
    for (;;) {
      const batch = await new Promise((res, rej) => reader.readEntries(res, rej));
      if (!batch.length) break;
      for (const e of batch) await readEntry(e, prefix + entry.name + '/', out);
    }
  }
}

// Where each item goes on the card: loose files to the root, folders keep
// their structure, and plugin folders go under /plugins/.
function cardPaths(items) {
  const tops = new Map();
  for (const it of items) {
    const i = it.rel.indexOf('/');
    if (i < 0) continue;
    const top = it.rel.slice(0, i);
    if (PLUGIN_MARKERS.includes(it.rel.slice(i + 1))) tops.set(top, true);
    else if (!tops.has(top)) tops.set(top, false);
  }
  const plugins = [...tops].filter(([, p]) => p).map(([t]) => t);
  const mapped = items.map(it => {
    const top = it.rel.split('/')[0];
    return { path: (tops.get(top) ? '/plugins/' : '/') + it.rel, file: it.file };
  });
  return { mapped, plugins };
}

async function handleFiles(list, forceSd = false) {
  // list: File objects, or {rel, file} items from a folder drop/picker
  const items = [...list]
    .map(f => (f instanceof File ? { rel: f.webkitRelativePath || f.name, file: f } : f))
    .filter(it => !JUNK.test(it.rel));
  if (!items.length) return;
  if (!ready) { toast('Still starting, try again in a moment.', true); return; }
  const loose = forceSd ? [] : items.filter(it => !it.rel.includes('/'));
  const fw = loose.find(it => /\.bin$/i.test(it.rel));
  const img = loose.find(it => /\.(img|iso)$/i.test(it.rel));
  if (fw) {
    const data = await fw.file.arrayBuffer();
    worker.postMessage({ type: 'load', data, board: modelChoice() }, [data]);
    log(`[emulator] loading ${fw.rel} (${fmtSize(fw.file.size)})\n`);
  }
  if (img) {
    const data = await img.file.arrayBuffer();
    worker.postMessage({ type: 'sdimage', data }, [data]);
  }
  const rest = items.filter(it => it !== fw && it !== img);
  if (!rest.length) return;
  if (!loaded && !fw) { toast('Load a firmware .bin first, then add files.', true); return; }
  const { mapped, plugins } = cardPaths(rest);
  const out = [];
  for (const m of mapped) out.push({ path: m.path, data: await m.file.arrayBuffer() });
  worker.postMessage({ type: 'files', files: out, plugins: plugins.length > 0 }, out.map(f => f.data));
  const what = plugins.length
    ? `plugin${plugins.length > 1 ? 's' : ''} ${plugins.join(', ')} to /plugins/`
    : `${out.length} file${out.length > 1 ? 's' : ''} to the SD card`;
  toast(`Copied ${what}, restarting`);
  if (plugins.length) log('[emulator] open Home → Plugins on the device to see them\n');
}

let dragDepth = 0;
window.addEventListener('dragenter', (e) => { e.preventDefault(); dragDepth++; $('dropping').classList.add('on'); });
window.addEventListener('dragleave', () => { if (--dragDepth <= 0) { dragDepth = 0; $('dropping').classList.remove('on'); } });
window.addEventListener('dragover', (e) => e.preventDefault());
window.addEventListener('drop', (e) => {
  e.preventDefault();
  dragDepth = 0;
  $('dropping').classList.remove('on');
  const entries = [...(e.dataTransfer.items || [])]
    .map(i => (i.kind === 'file' && i.webkitGetAsEntry ? i.webkitGetAsEntry() : null));
  if (entries.length && entries.every(Boolean) && entries.some(en => en.isDirectory)) {
    (async () => {
      const items = [];
      for (const en of entries) await readEntry(en, '', items);
      handleFiles(items);
    })().catch(err => toast('Could not read the dropped folder: ' + err.message, true));
  } else {
    handleFiles(e.dataTransfer.files);
  }
});
// ---- firmware picker (empty state) --------------------------------------------
// CrossPoint's latest release is the default and loads in place (see loadRelease).
// Xteink's public API lists the official full-flash packages of each device and allows any
// origin, but its CDN only allows xtcloud.xteink.com, so those are offered as downloads.

const OFFICIAL_API = 'https://api-prod.xteink.cc/api/v2/public/firmware/full-packages/history?lang=en&limit=50&model_code=';
const OFFICIAL_MODELS = { [X4C]: 'ESP32S3_X4_CLA', [X4PRO]: 'ESP32S3_X4_TL' };
const OFFICIAL_PAGE = 'https://eu.xteink.com/pages/firmware';
// Options of the "Official Xteink" group by device, once looked up.
const officialVersions = {};

// Values of the CrossPoint and fork entries are their ids in firmwares.json;
// official Xteink entries are download URLs.
const isRelease = (v) => !/^https?:/.test(v);

function updateFwChoice() {
  const v = $('fw-choice').value, btn = $('latest-hint');
  const official = !isRelease(v);
  btn.textContent = official ? 'Download' : 'Load';
  btn.href = official ? v : releaseHref(v);
  $('fw-note').hidden = !official;
  const fw = !official && firmwares.find(f => f.id === v);
  $('fork-note').hidden = !(fw && fw.note);
  $('fork-note').textContent = (fw && fw.note) || '';
  if (official && v === OFFICIAL_PAGE) btn.target = '_blank'; else btn.removeAttribute('target');
}
$('fw-choice').onchange = updateFwChoice;

// Show the chosen device's official packages, looking them up the first time.
function fillOfficial() {
  const choice = modelChoice();
  const items = officialVersions[choice];
  $('fw-official').replaceChildren(...(items || [{ text: 'Loading versions…' }]).map((i) => {
    const o = document.createElement('option');
    o.textContent = i.text;
    if (i.url) o.value = i.url; else o.disabled = true;
    return o;
  }));
  if (!items) loadOfficialVersions(choice);
}

const officialLookups = new Set();  // devices being looked up
async function loadOfficialVersions(device) {
  if (officialLookups.has(device)) return;
  officialLookups.add(device);
  try {
    const r = await fetch(OFFICIAL_API + OFFICIAL_MODELS[device]);
    const j = await r.json();
    const items = (j && j.success && j.data && j.data.items || []).filter((i) => i.download_url);
    if (!items.length) throw new Error('no packages');
    officialVersions[device] = items.map((i) => {
      const mb = i.file_size ? ` · ${(i.file_size / 1048576).toFixed(1)} MB` : '';
      const channel = i.release_channel && i.release_channel !== 'public' ? ` (${i.release_channel})` : '';
      return { url: i.download_url, text: `Xteink ${i.version}${channel}${mb}` };
    });
  } catch {
    officialVersions[device] = [{ url: OFFICIAL_PAGE, text: 'Versions on xteink.com' }];
  }
  if (modelChoice() === device) fillReleases();
}

$('pick-fw').onchange = (e) => { handleFiles(e.target.files); e.target.value = ''; };
$('pick-sd').onchange = (e) => { handleFiles(e.target.files, true); e.target.value = ''; };
$('pick-dir').onchange = (e) => { handleFiles(e.target.files, true); e.target.value = ''; };
$('pick-img').onchange = async (e) => {
  const f = e.target.files[0];
  e.target.value = '';
  if (!f) return;
  if (!loaded) { toast('Load a firmware .bin first.', true); return; }
  const data = await f.arrayBuffer();
  worker.postMessage({ type: 'sdimage', data }, [data]);
};

// ---- CrossPoint and fork releases -------------------------------------------

// Releases attach one app image per device; CrossPoint's X4 Classic build is
// crosspoint-<version>-x4c.bin. A page can't download it from GitHub: the
// release files (and the API's asset endpoint, which redirects to them) are
// served from release-assets.githubusercontent.com without CORS headers, so
// the browser blocks the response. The Pages deployment therefore keeps a
// copy of the latest release of CrossPoint and of each fork in firmwares.json
// under firmware/<id>/, updated on each deploy (see .github/workflows/pages.yml
// and tools/mirror-firmware.sh).
const DEFAULT_FIRMWARES = [
  { id: 'crosspoint-x4pro', name: 'CrossPoint', repo: 'crosspoint-reader/crosspoint-reader', board: 'X4 Pro' },
  { id: 'crosspoint', name: 'CrossPoint', repo: 'crosspoint-reader/crosspoint-reader' },
];
let firmwares = DEFAULT_FIRMWARES;
let fetching = false;
const readyWaiters = [];  // resolved when the worker is ready
const loadedWaiters = []; // resolved when a firmware is loaded

async function getJson(url) {
  const r = await fetch(url, { cache: 'no-cache' });
  if (!r.ok) throw new Error(`${url}: ${r.status}`);
  return r.json();
}

async function getBin(url) {
  const r = await fetch(url);
  if (!r.ok) throw new Error(`${url}: ${r.status}`);
  return r.arrayBuffer();
}

const firmwareById = (id) => firmwares.find(f => f.id === id);

// ?firmware= value that loads a firmware's latest release
let running = 'crosspoint';   // the firmware family last loaded from a release
const releaseHref = (id) => {
  const f = firmwareById(id), fam = family(id);
  return `?device=${f && fwBoard(f) === X4PRO ? 'x4pro' : 'x4c'}&firmware=${fam === 'crosspoint' ? 'latest' : fam}`;
};

// The device a release is built for: firmwares.json "board", X4 Classic when unset.
const fwBoard = (f) => (f.board === 'X4 Pro' ? X4PRO : X4C);
const BOARD_NAMES = ['X4 Classic', 'X4 Pro'];
// Builds of one firmware share an id up to a -x4pro suffix (crossink, crossink-x4pro).
const family = (id) => id.replace(/-x4pro$/, '');
// The build of firmware `id`'s family for device `b`, if firmwares.json lists one.
const buildFor = (id, b) => firmwares.find(f => family(f.id) === family(id) && fwBoard(f) === b);

// The version of each firmware's mirrored latest release, by id (from its
// latest.json), once known; the picker shows it next to the name.
const versions = {};
const version = (tag) => tag.replace(/^v(?=\d)/i, '');

// Fill the "Latest release" group of the picker from firmwares.json: only
// the builds for the chosen Device, and that device's official Xteink packages.
function fillReleases() {
  const choice = modelChoice();
  const group = $('fw-releases'), sel = $('fw-choice').value;
  group.innerHTML = '';
  for (const f of firmwares) {
    if (fwBoard(f) !== choice) continue;
    const o = document.createElement('option');
    o.value = f.id;
    o.textContent = `${f.name}${versions[f.id] ? ' ' + versions[f.id] : ''} · latest release`;
    group.append(o);
  }
  fillOfficial();
  // Refilling the groups moved the selection elsewhere, so always set it
  // again: the same entry, or the same firmware's build for this device, or
  // the first release.
  const opts = [...group.children].map(o => o.value);
  const same = isRelease(sel) && buildFor(sel, choice);
  const official = [...$('fw-official').children].some(o => !o.disabled && o.value === sel);
  const keep = opts.includes(sel) || official ? sel : same && opts.includes(same.id) ? same.id : null;
  $('fw-choice').value = keep || opts[0] || '';
  updateFwChoice();
}

const firmwaresLoaded = (async () => {
  try {
    const j = await getJson('firmwares.json');
    if (Array.isArray(j.firmwares) && j.firmwares.length) firmwares = j.firmwares;
  } catch { /* keep CrossPoint only */ }
  fillReleases();
  // then label each with the version of its mirrored release
  await Promise.all(firmwares.map(async (f) => {
    try { const m = await getJson(`firmware/${f.id}/latest.json`); if (m.tag) versions[f.id] = version(m.tag); }
    catch { /* not mirrored here */ }
  }));
  if (Object.keys(versions).length) fillReleases();
})();

// The copy of a firmware's latest release deployed with this page: {tag, name, file}.
async function mirroredRelease(fw) {
  const dir = `firmware/${fw.id}/`;
  let m;
  try { m = await getJson(dir + 'latest.json'); }
  catch { throw new Error(`this deployment has no copy of the latest ${fw.name} release`); }
  return { tag: m.tag, name: m.name, file: dir + m.name };
}

const sameTag = (a, b) => a.replace(/^v/i, '') === b.replace(/^v/i, '');


// Load the latest release of firmware `id` (from firmwares.json); with a tag,
// only if that is the latest one (the deployment keeps no other).
async function loadRelease(id = 'crosspoint', tag = 'latest') {
  if (fetching) return;
  fetching = true;
  $('latest-hint').classList.add('busy');
  await firmwaresLoaded;
  // the build for the chosen Device, when the firmware has one
  { const b = buildFor(id, modelChoice()); if (b) id = b.id; }
  const fw = firmwareById(id) || { id, name: id, repo: '' };
  let ok = false;
  const label = tag === 'latest' ? `the latest ${fw.name} release` : `${fw.name} ${tag}`;
  toast(`Looking up ${label}…`);
  try {
    if (!firmwareById(id)) throw new Error(`unknown firmware "${id}" (known: ${firmwares.map(f => f.id).join(', ')})`);
    // a device only runs firmware built for it
    const choice = modelChoice();
    if (fwBoard(fw) !== choice) {
      const e = new Error(`it is built for the ${BOARD_NAMES[fwBoard(fw)]}, not the ${BOARD_NAMES[choice]}; ` +
        `set Device to ${BOARD_NAMES[fwBoard(fw)]} to run it`);
      e.wrongBoard = true;
      throw e;
    }
    if (!ready) await new Promise(res => { readyWaiters.push(res); });
    const got = await mirroredRelease(fw);
    if (tag !== 'latest' && !sameTag(tag, got.tag)) {
      throw new Error(`only the latest release (${got.tag}) can be loaded from here`);
    }
    toast(`Downloading ${got.name}…`);
    const data = await getBin(got.file);
    log(`[emulator] loading ${got.name} (${fw.name} ${got.tag}, ${fmtSize(data.byteLength)})\n`);
    if (fw.note) log(`[emulator] note: ${fw.note}\n`);
    versions[fw.id] = version(got.tag);
    $('latest-info').textContent = `${fw.name} ${versions[fw.id]}`;
    running = fw.id;
    worker.postMessage({ type: 'load', data, board: fwBoard(fw) }, [data]);
    ok = true;
  } catch (err) {
    toast(`Could not load ${label}: ${err.message}`, true);
    log(`[emulator] could not load ${label}: ${err.message}\n` +
      (fw.repo && !err.wrongBoard ? `[emulator] download it from https://github.com/${fw.repo}/releases and drop the .bin here\n` : ''));
  } finally {
    fetching = false;
    $('latest-hint').classList.remove('busy');
  }
  return ok;
}

$('latest-hint').onclick = (e) => {
  const choice = $('fw-choice').value;
  // an official Xteink version selected: let the link download it
  if (!isRelease(choice)) return;
  e.preventDefault();
  // The address is left alone: ?firmware= is only read on open.
  loadRelease(choice);
};

// ?firmware= loads a release on open: latest (CrossPoint), <tag> (a CrossPoint
// tag, e.g. v2.1.0), <id> (a fork's latest release, e.g. crossink) or <id>:<tag>.
{
  const want = new URLSearchParams(location.search).get('firmware');
  if (want) {
    (async () => {
      await firmwaresLoaded;
      const [head, tag] = want.split(':');
      const id = head === 'latest' ? 'crosspoint' : head.toLowerCase();
      if (!firmwareById(id)) { loadRelease('crosspoint', want); return; }
      // a link that names no device runs the firmware on a device it is built for
      if (deviceParam === null && !buildFor(id, modelChoice())) {
        $('model').value = String(fwBoard(firmwareById(id)));
        modelBefore = $('model').value;
        fillReleases();
        showBoard();
      }
      const b = buildFor(id, modelChoice());
      if (b) { $('fw-choice').value = b.id; updateFwChoice(); }
      loadRelease(id, head === 'latest' ? 'latest' : tag || 'latest');
    })();
  }
}

// ---- buttons -----------------------------------------------------------------

function press(name, down) {
  if (!loaded) return;
  if (down === held.has(name)) return;
  if (down) held.add(name); else held.delete(name);
  document.querySelectorAll(`[data-btn="${name}"]`).forEach(b => b.classList.toggle('pressed', down));
  if (name === 'home') worker.postMessage({ type: 'home', down });
  else worker.postMessage({ type: 'button', pin: PINS[name], down });
}

const keyName = (key) => (board === X4PRO ? PRO_KEYS : KEYS)[key];

for (const b of document.querySelectorAll('[data-btn]')) {
  const name = b.dataset.btn;
  b.addEventListener('pointerdown', (e) => { e.preventDefault(); b.setPointerCapture(e.pointerId); press(name, true); });
  b.addEventListener('pointerup', () => press(name, false));
  b.addEventListener('pointercancel', () => press(name, false));
}

window.addEventListener('keydown', (e) => {
  if (e.target.closest('input, select, textarea, dialog') || e.ctrlKey || e.metaKey || e.altKey) return;
  const name = keyName(e.key);
  if (!name) return;
  e.preventDefault();
  if (!e.repeat) press(name, true);
});
window.addEventListener('keyup', (e) => {
  const name = keyName(e.key);
  if (name) press(name, false);
});
window.addEventListener('blur', () => { for (const n of [...held]) press(n, false); });

// ---- touchscreen (X4 Pro) -------------------------------------------------------

// A pointer position on the canvas as panel pixels (800x480 landscape); the
// portrait view is the panel turned a quarter clockwise (see draw()).
function panelPoint(e) {
  const r = canvas.getBoundingClientRect();
  const cx = Math.floor((e.clientX - r.left) / r.width * canvas.width);
  const cy = Math.floor((e.clientY - r.top) / r.height * canvas.height);
  const clamp = (v, n) => Math.max(0, Math.min(n - 1, v));
  if (landscape) return [clamp(cx, 800), clamp(cy, 480)];
  return [clamp(cy, 800), clamp(479 - cx, 480)];
}

let touching = null;  // pointerId of the finger on the screen
let lastTouch = null;
function touch(e, down, move = false) {
  const [x, y] = down ? panelPoint(e) : lastTouch;
  if (move && lastTouch && x === lastTouch[0] && y === lastTouch[1]) return;
  lastTouch = [x, y];
  worker.postMessage({ type: 'touch', x, y, down, move });
}
canvas.addEventListener('pointerdown', (e) => {
  if (!loaded || board !== X4PRO || touching !== null || e.button > 0) return;
  e.preventDefault();
  canvas.setPointerCapture(e.pointerId);
  touching = e.pointerId;
  touch(e, true);
});
canvas.addEventListener('pointermove', (e) => {
  if (e.pointerId === touching) touch(e, true, true);
});
for (const ev of ['pointerup', 'pointercancel', 'lostpointercapture']) {
  canvas.addEventListener(ev, (e) => {
    if (e.pointerId !== touching) return;
    touching = null;
    touch(e, false);
  });
}

// ---- controls ----------------------------------------------------------------

$('reset').onclick = () => worker.postMessage({ type: 'reset' });
$('skip-setup').onclick = () => worker.postMessage({ type: 'skipsetup' });
$('pause').onclick = () => {
  paused = !paused;
  $('pause').textContent = paused ? 'Resume' : 'Pause';
  worker.postMessage({ type: 'pause', value: paused });
};
$('speed').onchange = (e) => worker.postMessage({ type: 'speed', value: +e.target.value });
// Changing the Device never runs the loaded firmware as the other model: if a
// firmware for another device is running, the chosen device's build of it (or
// of CrossPoint, when that firmware has none) is loaded instead.
let modelBefore = $('model').value;
$('model').onchange = async () => {
  const choice = modelChoice();
  fillReleases();
  showBoard();
  if (!loaded || choice === board) { modelBefore = $('model').value; return; }
  const same = buildFor(running, choice);
  const next = same ? same.id : (choice === X4PRO ? 'crosspoint-x4pro' : 'crosspoint');
  log(`[emulator] switching to the ${BOARD_NAMES[choice]}: loading ${firmwareById(next) ? firmwareById(next).name : next}\n`);
  if (await loadRelease(next)) { modelBefore = $('model').value; return; }
  // no build for that device here: stay on the running one
  $('model').value = modelBefore;
  fillReleases();
  showBoard();
};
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
$('clear').onclick = (e) => { e.preventDefault(); consoleEl.textContent = ''; };
