// The CrossPoint firmware's web server, as far as its own pages (device-pages.js)
// and plugins' (plugin.js) use it, working on the emulated SD card. Loaded into worker.js.
// Requests come over a MessagePort from the sandboxed page (plugin-frame.js),
// which itself does the outbound ones (/api/relay, /api/fetch). See the
// firmware's docs/webserver-endpoints.md.
'use strict';

let hosted = null;                 // {port, changed}: the open page; the device is paused meanwhile
let pageStorage = {};              // the device's localStorage in the browser, until this page is closed
const deviceSecret = crypto.getRandomValues(new Uint8Array(32));

// name: the plugin whose page it is, or none for the device's own web UI. Going
// from one page to the next keeps the device paused.
function hostPage(name, port) {
  const changed = !!hosted && hosted.changed;
  if (hosted) hosted.port.close();
  const page = hosted = { port, changed };
  port.onmessage = async ({ data: m }) => {
    if (m.storage) { pageStorage = m.storage; return; }
    if (m.blocked) {
      postMessage({ type: 'pluginblocked', host: m.blocked });
      postMessage({ type: 'console', text: `[${name ? 'plugin ' + name : 'web UI'}] a web page can't request ${m.blocked} (no CORS headers, or no connection)\n` });
      return;
    }
    let r;
    try { r = await deviceRequest(m, page); }
    catch (err) { r = reply(500, err.message); }
    port.postMessage({ id: m.id, ...r });
  };
  const settings = readJson(settingsFile);
  port.postMessage({ storage: pageStorage, plugins: !!(settings && settings.pluginsEnabled) });
}

// Close the page; true when it changed the card.
function unhostPage() {
  if (!hosted) return false;
  const { port, changed } = hosted;
  port.close();
  hosted = null;
  return changed;
}

// ---- card access -----------------------------------------------------------------

// The path SdFat would open: no empty parts, leading spaces or trailing dots
// and spaces. Null for one with a "..".
function cardPath(path) {
  const parts = String(path || '/').split('/');
  if (parts.includes('..')) return null;
  return '/' + parts.map(p => p.replace(/^ +|[. ]+$/g, '')).filter(Boolean).join('/');
}
const parentOf = (path) => path.slice(0, path.lastIndexOf('/')) || '/';
const nameOf = (path) => path.slice(path.lastIndexOf('/') + 1);
const inDir = (dir, name) => (dir === '/' ? '/' : dir + '/') + name;
const HIDDEN = ['System Volume Information', 'XTCache'];
// The firmware's credential stores: no web request may read or write them.
const isSensitive = (path) => /^\/\.crosspoint\/(wifi|opds|koreader)\.json/i.test(path);
const isProtected = (path) => isSensitive(path) || HIDDEN.includes(nameOf(path));

function listDir(path) {
  const [pp, pn] = put(enc.encode(path));
  const n = x.xt_sd_list_dir(pp, pn);
  x.xt_free(pp, pn);
  if (n < 0) return null;
  return bufText(n).split('\n').filter(Boolean).map((l) => {
    const [name, size, kind] = l.split('\t');
    return { name, size: +size, isDirectory: kind === 'd' };
  });
}

// 'd', 'f' or '' when there is nothing at the path.
function kindOf(path) {
  if (path === '/') return 'd';
  const name = nameOf(path).toLowerCase();
  const e = (listDir(parentOf(path)) || []).find(i => i.name.toLowerCase() === name);
  return e ? (e.isDirectory ? 'd' : 'f') : '';
}

function makeDir(path) {
  const [pp, pn] = put(enc.encode(path));
  const r = x.xt_sd_mkdir(pp, pn);
  x.xt_free(pp, pn);
  return r === 0;
}

// ---- fonts -----------------------------------------------------------------------

const FONT_ROOTS = ['/.fonts', '/fonts'];     // where the firmware looks; new families go to the first
const isFontFamily = (name) => /^[A-Za-z0-9_-]+$/.test(name);

// Installed families: {name, sizes, files}. Size 0 is a scalable font.
function fontFamilies() {
  const found = new Map();
  for (const root of FONT_ROOTS) {
    for (const dir of listDir(root) || []) {
      if (!dir.isDirectory || dir.name.startsWith('.') || found.has(dir.name)) continue;
      const all = (listDir(`${root}/${dir.name}`) || []).filter(f => !f.isDirectory);
      const sized = all.filter(f => /._\d+\.cpfont$/.test(f.name)), scalable = all.filter(f => /.\.(ttf|otf|ttc)$/i.test(f.name));
      const files = sized.length ? sized : scalable;
      if (!files.length) continue;
      const sizes = sized.length ? [...new Set(sized.map(f => +/(\d+)\.cpfont$/.exec(f.name)[1]))].sort((a, b) => a - b) : [0];
      found.set(dir.name, { name: dir.name, sizes, files: files.map(({ name, size }) => ({ name, size })) });
    }
  }
  return [...found.values()].sort((a, b) => (a.name < b.name ? -1 : 1));
}

function isFont(name, data) {
  const magic = dec.decode(data.subarray(0, 8));
  if (/^[\w-]+\.cpfont$/i.test(name)) return magic === 'CPFONT\0\0';
  return /^[\w-]+\.(ttf|otf)$/i.test(name) && /^(\0\x01\0\0|OTTO|true)/.test(magic);
}

// ---- requests ----------------------------------------------------------------------

const reply = (status, body = '', type = 'text/plain') => ({ status, body, type });
const json = (value, status = 200) => reply(status, JSON.stringify(value), 'application/json');
const b64 = (bytes) => btoa(Array.from(new Uint8Array(bytes), c => String.fromCharCode(c)).join(''));
const unb64 = (text) => Uint8Array.from(atob(text || ''), c => c.charCodeAt(0));

// m: {method, url, contentType, text | fields, file: {name, data}}
async function deviceRequest(m, page) {
  const url = new URL(m.url, 'http://device');
  const args = new Map(url.searchParams);
  if (m.text && /^application\/x-www-form-urlencoded/i.test(m.contentType || '')) {
    for (const [k, v] of new URLSearchParams(m.text)) args.set(k, v);
  }
  for (const [k, v] of Object.entries(m.fields || {})) args.set(k, v);
  const route = `${m.method} ${url.pathname}`;
  const asset = m.method === 'GET' && webPage(url.pathname);
  if (asset) return reply(200, asset.body, asset.type);
  const path = cardPath(args.get('path'));
  if (path === null) return reply(400, 'Invalid path');
  const body = () => { try { return JSON.parse(m.text) || {}; } catch { return {}; } };
  // Every change to the card goes through here.
  const write = (to, data) => {
    if (writeFile(to, new Uint8Array(data)) !== 0) return false;
    page.changed = true;
    return true;
  };

  switch (route) {
    case 'GET /api/status': {
      const status = {
        serial: 'Not found', version: pluginSupport ? pluginSupport.version : 'unknown', firmwareFamily: 'crosspoint', pluginApi: 1,
        pluginCapabilities: pluginSupport ? pluginSupport.capabilities.join(',') : '',
        ip: '127.0.0.1', mode: 'STA', rssi: -50, freeHeap: 200000, uptime: Math.floor(x.xt_time()),
        embeddedFonts: true, device: x.xt_board() === 1 ? 'xteink_x4_pro' : 'xteink_x4_classic',
      };
      const plugin = (args.get('plugin') || '').toLowerCase();
      if (plugin) {
        const hash = await crypto.subtle.digest('SHA-256', new Uint8Array([...deviceSecret, ...enc.encode(plugin)]));
        status.deviceId = Array.from(new Uint8Array(hash), b => b.toString(16).padStart(2, '0')).join('');
      }
      return json(status);
    }

    // files
    case 'GET /api/files': {
      const settings = readJson(settingsFile);
      const all = settings && settings.showHiddenFiles;
      return json((listDir(path) || [])
        .filter(f => !HIDDEN.includes(f.name) && (all || !f.name.startsWith('.')))
        .map(f => ({ ...f, isEpub: !f.isDirectory && /\.epub$/i.test(f.name) })));
    }
    case 'GET /download': {
      if (path === '/') return reply(400, 'Invalid path');
      if (isProtected(path) || nameOf(path).startsWith('.')) return reply(403, 'Cannot access system files');
      const kind = kindOf(path);
      if (kind !== 'f') return kind ? reply(400, 'Path is a directory') : reply(404, 'Item not found');
      return reply(200, readFile(path), /\.epub$/i.test(path) ? 'application/epub+zip' : 'application/octet-stream');
    }
    case 'POST /upload': {
      if (!m.file || !m.file.name) return reply(400, 'Unknown error during upload');
      const to = cardPath(inDir(path, m.file.name.replace(/^.*[\\/]/, '')));
      if (!to || isProtected(to)) return reply(400, 'Cannot write protected file');
      const kind = kindOf(to);
      if (kind === 'd') return reply(400, `A folder with this name already exists: ${nameOf(to)}`);
      if (kind && !/^(1|true)$/.test(args.get('overwrite') || '')) return reply(400, `File already exists: ${nameOf(to)}`);
      if (!write(to, m.file.data)) return reply(400, 'Failed to write to SD card');
      return reply(200, `File uploaded successfully: ${nameOf(to)}`);
    }
    case 'POST /mkdir': {
      const name = args.get('name') || '';
      if (!name || /[\\/]/.test(name) || name === '.' || name === '..') return reply(400, 'Invalid folder name');
      const dir = cardPath(inDir(path, name));
      if (name.startsWith('.') || isProtected(dir)) return reply(403, 'Cannot create protected item');
      if (kindOf(dir)) return reply(400, 'Folder already exists');
      if (!makeDir(dir)) return reply(500, 'Failed to create folder');
      page.changed = true;
      return reply(200, `Folder created: ${name}`);
    }
    case 'POST /rename':
    case 'POST /move': {
      const moving = route === 'POST /move';
      const name = (args.get('name') || '').trim(), dest = cardPath(args.get('dest'));
      if (path === '/' || dest === null || (!moving && (!name || /[\\/]/.test(name)))) return reply(400, 'Invalid path');
      const to = cardPath(moving ? inDir(dest, nameOf(path)) : inDir(parentOf(path), name));
      if (!to || isProtected(path) || isProtected(to) || nameOf(path).startsWith('.') || nameOf(to).startsWith('.')) {
        return reply(403, 'Cannot move protected item');
      }
      const kind = kindOf(path);
      if (!kind) return reply(404, 'Item not found');
      if (kind === 'd') return reply(400, `Only files can be ${moving ? 'moved' : 'renamed'}`);
      if (moving && kindOf(dest) !== 'd') return reply(404, 'Destination not found');
      if (to === path) return reply(200, moving ? 'Already in destination' : 'Name unchanged');
      if (kindOf(to)) return reply(409, 'Target already exists');
      if (!write(to, readFile(path))) return reply(500, 'Failed to move file');
      removePath(path);
      return reply(200, moving ? 'Moved successfully' : 'Renamed successfully');
    }
    case 'POST /delete': {
      let paths = [args.get('path')];
      if (args.has('paths')) { try { paths = JSON.parse(args.get('paths')); } catch { paths = null; } }
      if (!Array.isArray(paths) || !paths.length || !paths[0]) return reply(400, 'No paths provided');
      const failed = [];
      for (const p of paths) {
        const at = cardPath(p), kind = at && at !== '/' && kindOf(at);
        if (!at || at === '/' || isProtected(at)) failed.push(`${p} (protected file)`);
        else if (!kind) failed.push(`${p} (not found)`);
        else if (kind === 'd' && listDir(at).length) failed.push(`${p} (folder not empty)`);
        else if (removePath(at)) page.changed = true;
        else failed.push(`${p} (deletion failed)`);
      }
      return failed.length ? reply(500, `Failed to delete some items: ${failed.join('; ')}`) : reply(200, 'All items deleted successfully');
    }

    // plugins
    case 'GET /api/plugins':
      return json(installedPlugins(listFiles()).map(p => ({
        name: p.name, dir: p.dir, title: p.title, mount: p.mount, hasPluginJs: p.files.includes('plugin.js'),
        ...(p.version && { version: p.version }), ...(p.author && { author: p.author }),
      })));
    case 'GET /plugin': {
      const name = (args.get('name') || '').toLowerCase(), file = args.get('file') || '';
      if (!name || !file || /[\\/]|\.\./.test(name + file)) return reply(400, 'bad plugin path');
      const p = installedPlugins(listFiles()).find(q => q.name.toLowerCase() === name);
      if (!p || kindOf(`${p.dir}/${file}`) !== 'f') return reply(404, 'not found');
      const type = { js: 'text/javascript', css: 'text/css', json: 'application/json', html: 'text/html', svg: 'image/svg+xml',
        png: 'image/png', jpg: 'image/jpeg', wasm: 'application/wasm' }[file.split('.').pop().toLowerCase()];
      return reply(200, readFile(`${p.dir}/${file}`), type || 'application/octet-stream');
    }
    case 'POST /api/plugin-fs':
    case 'POST /emulator/store': {   // the second: a finished /api/fetch download, of any size
      const small = url.pathname === '/api/plugin-fs';
      if (!String(args.get('path') || '').startsWith('/') || path === '/' || isSensitive(path)) return json({ error: 'bad path' }, 400);
      if (!m.file) return json({ error: 'missing file part' }, 400);
      const bytes = m.file.data.byteLength;
      if (small && !bytes) return json({ error: 'empty body' }, 400);
      if (small && bytes > 256 * 1024) return json({ error: 'too large' }, 413);
      return write(path, m.file.data) ? json({ ok: true, bytes }) : json({ error: 'cannot write' }, 500);
    }
    case 'GET /api/plugin-jobs/claim': return json({});   // nothing outside can queue jobs here
    case 'POST /api/crypto': return json(await cryptoOp(body()));

    // fonts
    case 'GET /api/fonts': return json({ maxFamilies: 64, vectorFonts: true, families: fontFamilies() });
    case 'POST /api/fonts/upload': {
      const family = args.get('family') || '', name = m.file ? m.file.name.replaceAll(' ', '_') : '';
      if (!isFontFamily(family) || !m.file || !isFont(name, new Uint8Array(m.file.data))) return json({ error: 'Invalid font file' }, 400);
      const root = FONT_ROOTS.find(r => kindOf(`${r}/${family}`)) || FONT_ROOTS.find(r => kindOf(r)) || FONT_ROOTS[0];
      return write(`${root}/${family}/${name}`, m.file.data) ? json({ ok: true }) : json({ error: 'Failed to write to SD card' }, 500);
    }
    case 'POST /api/fonts/delete': {
      const { family } = body();
      if (typeof family !== 'string' || !isFontFamily(family)) return json({ error: 'Invalid request' }, 400);
      for (const root of FONT_ROOTS) {
        if (!kindOf(`${root}/${family}`)) continue;
        if (!removePath(`${root}/${family}`)) return json({ error: 'Delete failed' }, 500);
        page.changed = true;
      }
      const settings = readJson(settingsFile);
      if (settings && settings.sdFontFamilyName === family) {
        delete settings.sdFontFamilyName;
        write(settingsFile, enc.encode(JSON.stringify(settings)));
      }
      return json({ ok: true });
    }

    // settings
    case 'GET /api/settings': {
      const keys = args.get('keys') && args.get('keys').split(',');
      return json(webSettings(readJson(settingsFile) || {}).filter(s => !keys || keys.includes(s.key)).map(({ set, ...s }) => s));
    }
    case 'POST /api/settings': {
      const settings = readJson(settingsFile);
      if (!settings) return reply(500, 'No settings file on the card');
      const changes = body();
      let n = 0;
      for (const s of webSettings(settings)) if (s.key in changes && s.set(settings, changes[s.key])) n++;
      if (n && !write(settingsFile, enc.encode(JSON.stringify(settings)))) return reply(500, 'Failed to save settings');
      return reply(200, `Applied ${n} setting(s)`);
    }
    // Their passwords are stored encoded with a key of the device, and it has no Wi-Fi to use them.
    case 'GET /api/wifi':
    case 'GET /api/opds': return json([]);
    case 'POST /api/wifi':
    case 'POST /api/opds': return reply(501, 'the emulated device has no Wi-Fi, so this can\'t be saved');
  }
  return reply(404, `${route} is not available in the emulator`);
}

async function cryptoOp({ op, len = 16, key, iv, data }) {
  const aes = (use) => crypto.subtle.importKey('raw', unb64(key), 'AES-CBC', false, use);
  try {
    switch (op) {
      case 'random': return { data: b64(crypto.getRandomValues(new Uint8Array(Math.max(1, Math.min(4096, len))))) };
      case 'sha1': return { data: b64(await crypto.subtle.digest('SHA-1', unb64(data))) };
      case 'sha256': return { data: b64(await crypto.subtle.digest('SHA-256', unb64(data))) };
      case 'aesenc': return { data: b64(await crypto.subtle.encrypt({ name: 'AES-CBC', iv: unb64(iv) }, await aes(['encrypt']), unb64(data))) };
      case 'aesdec': {
        // The device leaves the padding in place, WebCrypto insists on removing
        // it: so append a block that decrypts to nothing but padding.
        const k = await aes(['encrypt', 'decrypt']), sealed = unb64(data);
        const pad = await crypto.subtle.encrypt({ name: 'AES-CBC', iv: sealed.slice(-16) }, k, new Uint8Array(0));
        const all = new Uint8Array([...sealed, ...new Uint8Array(pad)]);
        return { data: b64(await crypto.subtle.decrypt({ name: 'AES-CBC', iv: unb64(iv) }, k, all)) };
      }
    }
  } catch (err) { return { error: err.message || 'crypto failed' }; }
  return { error: `${op} is not available in the emulator` };
}
