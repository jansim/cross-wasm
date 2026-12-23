// The Plugins panel: browses CrossPoint's community plugin catalog and puts
// plugins on the emulated SD card, as the firmware's Plugin Hub does over Wi-Fi.
// Also shows the device's web UI and plugins' web pages.
// Shares the page's globals ($, worker, log, toast, loaded) with app.js.
'use strict';

// The catalog Plugin Hub generates. pluginhub.crosspointreader.com redirects to
// the same files but without CORS headers, so they are read from GitHub.
const PLUGIN_CATALOG = 'https://raw.githubusercontent.com/crosspoint-reader/crosspoint-plugin-hub/main/catalog.json';

let catalog = null;          // entries of the catalog, once fetched
let catalogError = '';
let catalogLoading = false;
let installed = [];          // plugin folders on the card (from the worker)
let pluginSupport = null;    // the running firmware's plugin system: {capabilities}
const installing = new Map();   // plugin name -> progress text

// ---- catalog entries -----------------------------------------------------------

// A file path of a plugin package, or an error for one that could end up outside
// the plugin's folder or replace its sign-in (FAT ignores case and trailing dots).
function packagePath(path) {
  const parts = typeof path === 'string' ? path.split('/') : [];
  if (!parts.length || parts.some(p => !p || /[\\:*?"<>|\x00-\x1f]|^ |[. ]$/.test(p)) ||
      parts[parts.length - 1].toLowerCase() === 'token.json') {
    throw new Error(`unsafe file path in the package: ${path}`);
  }
  return path;
}

const validEntry = (p) => p && /^[a-z0-9][a-z0-9-]{0,63}$/.test(p.name) &&
  /^https:\/\//.test(p.base) && Array.isArray(p.files) && p.files.length > 0;

// Why the running firmware can't use a catalog entry, or ''. The plugin API is
// level 1 in every firmware with plugins so far.
function incompatible(p) {
  const c = p.compatibility;
  if (!loaded || !pluginSupport || !c) return '';
  const list = (v) => (typeof v === 'string' ? v.split(',').map(s => s.trim()).filter(Boolean) : []);
  const family = list(c.firmware_family);
  if (family.length && !family.includes('crosspoint')) return `Needs ${family.join(' or ')} firmware`;
  if (+c.plugin_api_min > 1) return `Needs plugin API ${c.plugin_api_min}`;
  const missing = list(c.requires).filter(r => !pluginSupport.capabilities.includes(r));
  return missing.length ? `This firmware lacks ${missing.join(', ')}` : '';
}

// MAJOR.MINOR.PATCH only; an installed copy without a valid version is outdated.
function isNewer(remote, local) {
  const parse = (v) => (/^\d+\.\d+\.\d+$/.test(v) ? v.split('.').map(Number) : null);
  const r = parse(remote), l = parse(local);
  if (!r) return false;
  if (!l) return true;
  const i = r.findIndex((n, k) => n !== l[k]);
  return i >= 0 && r[i] > l[i];
}

async function loadCatalog() {
  if (catalogLoading) return;
  catalogLoading = true;
  catalogError = '';
  renderPlugins();
  try {
    const { plugins } = await getJson(PLUGIN_CATALOG);
    if (!Array.isArray(plugins)) throw new Error('not a plugin catalog');
    catalog = plugins.filter(validEntry);
  } catch (err) {
    catalogError = `Could not load the plugin catalog: ${err.message}`;
  }
  catalogLoading = false;
  renderPlugins();
}

// ---- install and remove --------------------------------------------------------

// Download every file first, so a failed download leaves the card as it was.
async function installPlugin(p) {
  if (installing.has(p.name)) return;
  let done = 0, over = false;
  // files still arriving after another one failed no longer count
  const progress = () => { if (over) return; installing.set(p.name, `${done}/${p.files.length} files`); renderPlugins(); };
  progress();
  try {
    const base = p.base.replace(/\/*$/, '/');
    const paths = p.files.map(packagePath);
    const files = await Promise.all(paths.map(async (path) => {
      const data = await getBin(base + path.split('/').map(encodeURIComponent).join('/'));
      done++;
      progress();
      return { path, data };
    }));
    worker.postMessage({ type: 'installplugin', name: p.name, files }, files.map(f => f.data));
    toast(`Installing ${p.title || p.name}, restarting`);
  } catch (err) {
    toast(`Could not install ${p.title || p.name}: ${err.message}`, true);
    log(`[emulator] could not install plugin ${p.name}: ${err.message}\n`);
  }
  over = true;
  installing.delete(p.name);
  renderPlugins();
}

// The catalog entry for a plugin's GitHub repository, given as owner/repo or
// owner/repo@<branch, tag or commit>, in the layout Plugin Hub asks for.
async function repositoryEntry(where) {
  const [, repo, ref] = /^([\w-]+\/[\w.-]+)(?:@(.+))?$/.exec(where) || [];
  if (!repo) throw new Error('expected owner/repo');
  const api = `https://api.github.com/repos/${repo}`;
  // by commit, as GitHub serves the files of a branch from a cache for minutes
  const { sha } = await getJson(`${api}/commits/${encodeURIComponent(ref || 'HEAD')}`);
  const folders = (await getJson(`${api}/contents?ref=${sha}`)).filter(f => f.type === 'dir' && f.name.endsWith('.crosspoint-plugin'));
  if (folders.length !== 1) throw new Error('the repository needs one <name>.crosspoint-plugin folder');
  const base = `https://raw.githubusercontent.com/${repo}/${sha}/${encodeURIComponent(folders[0].name)}/`;
  const { name, title, files } = await getJson(base + 'manifest.json');
  const entry = { name, title, files, base };
  if (!validEntry(entry)) throw new Error('its manifest.json needs a name and files');
  return entry;
}

function removePlugin(p) {
  if (confirm(`Remove ${p.title} and everything in ${p.dir}/ from the card?`)) {
    worker.postMessage({ type: 'removeplugin', dir: p.dir });
  }
}

// ---- web pages -----------------------------------------------------------------

// Shows a page the device would serve to a browser: one of the running firmware's
// web UI, {page: '/files?path=/Books'}, or an installed plugin's own (plugin.js),
// {plugin}. It runs in a sandboxed iframe, without access to this page or its
// site: all it gets is a port to the emulated device's web API in the worker.
// The device is paused until the page is closed.
let openedPage = null;
let pageToken = '';      // names the open frame in its messages: one being unloaded has no e.source
const blockedHosts = new Set();
function openPage(target) {
  const { plugin, page } = openedPage = target;
  blockedHosts.clear();
  $('pg-blocked').hidden = true;
  $('pg-title').textContent = plugin ? plugin.title : 'Device web UI';
  $('pg-note').textContent = plugin ? 'Third-party page, sandboxed. The device is paused.'
    : 'The running firmware\'s own pages. The device is paused, and restarts on close if the card changed.';
  if (!$('device-page').open) $('device-page').showModal();
  const token = pageToken = crypto.randomUUID();
  const frame = document.createElement('iframe');
  frame.sandbox = 'allow-scripts allow-forms allow-modals allow-downloads allow-popups allow-popups-to-escape-sandbox';
  frame.allow = 'clipboard-write';
  frame.title = plugin ? `${plugin.title} web page` : 'Device web UI';
  frame.src = plugin ? 'plugin-frame.html' : 'web-frame.html';
  let started = false;
  frame.onload = () => {
    if (started) {
      // a plugin reloading its page: start over. The web UI's ask for it (below),
      // and also load a second time when they replace the frame's document.
      if (plugin) openPage(target);
      return;
    }
    started = true;
    const { port1, port2 } = new MessageChannel();
    worker.postMessage({ type: 'hostpage', name: plugin && plugin.name, port: port1 }, [port1]);
    // '*': a sandboxed page has no origin to name
    frame.contentWindow.postMessage(plugin ? { name: plugin.name, mount: plugin.mount } : { page, token }, '*', [port2]);
  };
  $('pg-frame').replaceChildren(frame);
}

// A page of the web UI going to another one, or reloading.
window.addEventListener('message', (e) => {
  if (!openedPage || !openedPage.page || !e.data || e.data.token !== pageToken) return;
  const page = e.data.open;
  if (typeof page === 'string' && /^\/(?!\/)/.test(page)) openPage({ page });
});

function showBlocked(host) {
  if (!openedPage) return;
  blockedHosts.add(host);
  $('pg-blocked').textContent = `No answer from ${[...blockedHosts].join(', ')}: the service doesn't accept requests from a web page, ` +
    'or can\'t be reached. A real device can still use it.';
  $('pg-blocked').hidden = false;
}

$('device-page').addEventListener('close', () => {
  openedPage = null;
  $('pg-frame').replaceChildren();
  worker.postMessage({ type: 'unhostpage' });
});
$('pg-close').onclick = () => $('device-page').close();
$('web-ui').onclick = () => openPage({ page: '/' });

// ---- list ----------------------------------------------------------------------

function el(tag, className, text) {
  const e = document.createElement(tag);
  if (className) e.className = className;
  if (text) e.textContent = text;
  return e;
}

// One row; `entry` is its catalog entry and `local` the installed copy (either may be missing).
function pluginRow({ entry, local, update }) {
  const li = el('li'), info = el('div', 'info'), head = el('div'), actions = el('div', 'actions');
  const files = (entry || local).files;
  head.append(el('b', '', (entry && entry.title) || (local && local.title) || entry.name), ' ');
  if (local) head.append(el('span', 'tag on', `Installed${local.version ? ' ' + local.version : ''}`), ' ');
  if (!files.includes('device.json')) head.append(el('span', 'tag', files.includes('plugin.js') ? 'web page only' : 'info only'));
  info.append(head, el('div', '', (entry && entry.description) || (local && local.description) || ''));
  const meta = el('div', 'meta', entry ? [entry.author, entry.version].filter(Boolean).join(' · ') : local.dir);
  if (entry && /^[\w.-]+\/[\w.-]+$/.test(entry.repository || '')) {
    const a = el('a', 'link', 'Source');
    a.href = 'https://github.com/' + entry.repository;
    a.target = '_blank';
    a.rel = 'noopener';
    meta.append(' · ', a);
  }
  info.append(meta);

  const why = entry ? incompatible(entry) : '';
  if (why) info.append(el('div', 'meta', why));
  if (entry) {
    const busy = installing.get(entry.name);
    const b = el('button', '', busy || (update ? 'Update' : local ? 'Reinstall' : 'Install'));
    b.disabled = !!busy || !loaded || !pluginSupport || !!why;
    if (!loaded) b.title = 'Load a firmware first';
    b.onclick = () => installPlugin(entry);
    actions.append(b);
  }
  if (local && local.files.includes('plugin.js')) {
    const b = el('button', 'button primary', 'Open page');
    b.title = 'Open the plugin\'s web page, as the device would serve it';
    b.onclick = () => openPage({ plugin: local });
    actions.prepend(b);
  }
  if (local) {
    const b = el('button', '', 'Remove');
    b.onclick = () => removePlugin(local);
    actions.append(b);
  }
  li.append(info, actions);
  return li;
}

function renderPlugins() {
  const byName = new Map(installed.map(p => [p.name.toLowerCase(), p]));
  const rows = (catalog || []).map((entry) => {
    const local = byName.get(entry.name);
    byName.delete(entry.name);
    return { entry, local, update: !!local && isNewer(entry.version, local.version) };
  });
  // installed ones, including those not in the catalog, come first
  const all = [...[...byName.values()].map(local => ({ local })), ...rows.filter(r => r.local), ...rows.filter(r => !r.local)];
  const filter = $('pl-filter').value, words = $('pl-search').value.toLowerCase().split(/\s+/).filter(Boolean);
  const shown = all.filter(({ entry, local, update }) => {
    if (filter === 'installed' && !local || filter === 'updates' && !update) return false;
    const text = [entry, local].map(p => (p ? `${p.name} ${p.title} ${p.description} ${p.author || ''}` : '')).join(' ').toLowerCase();
    return words.every(w => text.includes(w));
  });
  const ul = $('pl-list'), top = ul.scrollTop;
  ul.replaceChildren(...shown.map(pluginRow));
  if (catalogLoading) ul.append(el('li', 'empty', 'Loading the catalog…'));
  else if (catalogError) ul.append(el('li', 'empty', catalogError));
  else if (!shown.length) ul.append(el('li', 'empty', 'No plugins match.'));
  ul.scrollTop = top;
  $('pl-count').textContent = installed.length ? `${installed.length} installed` : '';
}

// The worker's view of the card, after each change to it.
function showPlugins(m) {
  installed = m.plugins;
  pluginSupport = m.support;
  const off = m.support && installed.length && !m.enabled;
  $('pl-warn').hidden = !!m.support && !off;
  $('pl-warn').firstElementChild.textContent = off
    ? 'Plugins are turned off in the firmware\'s settings.' : 'The running firmware has no CrossPoint plugin support.';
  $('pl-enable').hidden = !off;
  renderPlugins();
}

$('pl-enable').onclick = () => worker.postMessage({ type: 'enableplugins' });
$('pl-search').oninput = renderPlugins;
$('pl-filter').onchange = renderPlugins;
$('pl-reload').onclick = loadCatalog;
// The catalog is only fetched once the panel is opened.
$('plugins-panel').ontoggle = () => {
  if (!$('plugins-panel').open) return;
  worker.postMessage({ type: 'list' });
  if (!catalog) loadCatalog();
};

// ?plugin= installs a plugin from its repository, once a firmware is loaded.
{
  const where = new URLSearchParams(location.search).get('plugin');
  if (where) {
    (async () => {
      try {
        const entry = await repositoryEntry(where);
        if (!loaded) await new Promise(r => loadedWaiters.push(r));
        await installPlugin(entry);
      } catch (err) {
        toast(`Could not install ${where}: ${err.message}`, true);
        log(`[emulator] could not install plugin ${where}: ${err.message}\n`);
      }
    })();
  }
}
