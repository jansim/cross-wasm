// Runs in a sandboxed iframe (an opaque origin: no access to the emulator page
// or its site) and makes it look like a page served by the device to the
// firmware's own plugin host (device/plugin-host.js) and the plugin. Requests to
// the page's own address go to the emulated device (device-api.js) over a
// MessagePort; requests elsewhere are ordinary browser requests, so they work
// only with services that allow other sites (CORS).
'use strict';

(() => {
  const home = location.href, origin = new URL(home).origin;
  const realFetch = window.fetch.bind(window), realOpen = window.open.bind(window);
  const setAttribute = Element.prototype.setAttribute;
  // Scripts the device serves besides the plugins' own.
  const STATIC = { '/js/jszip.min.js': 'device/jszip.min.js', '/js/epub-optimizer.js': 'device/epub-optimizer.js' };
  let port = null, nextId = 1, only = null;
  const waiting = new Map();

  // Path and query of a URL on the device, or null for one elsewhere.
  function devicePath(u) {
    try {
      const url = new URL(u, home);
      return url.origin === origin ? url.pathname + url.search : null;
    } catch { return null; }
  }

  // ---- requests ------------------------------------------------------------------

  function send(m, transfer = []) {
    return new Promise((resolve) => {
      const id = nextId++;
      waiting.set(id, resolve);
      port.postMessage({ id, ...m }, transfer);
    });
  }
  const store = (path, data) =>
    send({ method: 'POST', url: '/emulator/store?path=' + encodeURIComponent(path), file: { name: 'data', data } }, [data]);
  const jsonResponse = (value, status = 200) =>
    new Response(JSON.stringify(value), { status, headers: { 'Content-Type': 'application/json' } });

  async function deviceFetch(path, request) {
    const { pathname } = new URL(path, origin);
    if (pathname === '/api/relay') return relay(await request.json());
    if (pathname === '/api/fetch') return fetchToCard(await request.json());
    const m = { method: request.method, url: path, contentType: request.headers.get('Content-Type') || '' };
    if (/^multipart\/form-data/i.test(m.contentType)) {
      for (const v of (await request.formData()).values()) {
        if (typeof v !== 'string') { m.file = { name: v.name, data: await v.arrayBuffer() }; break; }
      }
    } else if (request.method !== 'GET') m.text = await request.text();
    const r = await send(m, m.file ? [m.file.data] : []);
    let body = r.body;
    // the plugin host asks for all plugins first; this page shows only one
    if (pathname === '/api/plugins' && only) {
      body = JSON.stringify(JSON.parse(body).filter(p => p.name === only));
      only = null;
    }
    return new Response(body, { status: r.status, headers: { 'Content-Type': r.type } });
  }

  window.fetch = async (input, init) => {
    const path = devicePath(input instanceof Request ? input.url : input);
    if (path === null) return realFetch(input, init);
    const request = new Request(input instanceof Request ? input : origin + path, init);
    const { signal } = request;
    signal.throwIfAborted();
    return Promise.race([
      deviceFetch(path, request),
      new Promise((_, reject) => signal.addEventListener('abort', () => reject(signal.reason))),
    ]);
  };

  // A request the device would make itself. Unlike the device's, it follows
  // redirects, and the browser leaves out headers such as Cookie.
  async function outbound({ url, method = 'GET', headers, body }) {
    const sent = new Headers();
    for (const [k, v] of Object.entries(headers || {})) {
      // set by the browser; asking for one only makes a service refuse the request
      if (!/^(user-agent|host|content-length|accept-encoding|connection)$/i.test(k)) sent.set(k, v);
    }
    const plain = /^(GET|HEAD)$/i.test(method);
    try {
      return await realFetch(url, { method, headers: sent, body: plain ? undefined : body || undefined, credentials: 'omit', cache: 'no-store' });
    } catch (err) {
      let host = String(url);
      try { host = new URL(url).host; } catch { /* as given */ }
      port.postMessage({ blocked: host });
      throw err;
    }
  }

  async function relay(req) {
    if (!req.plugin || !req.url) return jsonResponse({ error: 'missing plugin/url' }, 400);
    try {
      const r = await outbound(req);
      const body = await r.arrayBuffer();
      if (body.byteLength > 64 * 1024) throw new Error('over the device\'s 64 KB limit');
      const latin1 = Array.from(new TextEncoder().encode(JSON.stringify([...r.headers])), c => String.fromCharCode(c)).join('');
      return new Response(body, { headers: { 'X-Relay-Status': String(r.status), 'X-Relay-Headers': latin1 } });
    } catch (err) {
      return jsonResponse({ error: `relay failed (${err.message}); large bodies need /api/fetch` }, 502);
    }
  }

  async function fetchToCard(req) {
    const dest = String(req.dest || '');
    if (!req.url || !dest.startsWith('/') || dest.split('/').includes('..')) return jsonResponse({ error: 'bad url/dest' }, 400);
    const failed = (status, error) => jsonResponse({ status, bytes: 0, complete: false, error });
    let r, data;
    try { r = await outbound(req); data = await r.arrayBuffer(); }
    catch { return failed(-1, 'transport failure'); }
    if (!r.ok) return failed(r.status, 'http status');
    const bytes = data.byteLength;
    const saved = await store(dest, data);
    return saved.status === 200 ? jsonResponse({ status: r.status, bytes, complete: true, total: bytes }) : failed(r.status, 'sd write failed');
  }

  // For uploads with progress; does everything through fetch above.
  window.XMLHttpRequest = class extends EventTarget {
    constructor() {
      super();
      Object.assign(this, { readyState: 0, status: 0, statusText: '', responseText: '', response: null, responseType: '', timeout: 0 });
      this.upload = new EventTarget();
      this._headers = new Headers();
      this._abort = new AbortController();
    }
    open(method, url) { this._method = method; this._url = url; this.readyState = 1; }
    setRequestHeader(k, v) { this._headers.append(k, v); }
    getResponseHeader(k) { return this._got ? this._got.headers.get(k) : null; }
    getAllResponseHeaders() { return this._got ? [...this._got.headers].map(h => h.join(': ')).join('\r\n') : ''; }
    abort() { this._abort.abort(); }
    _fire(target, type, init) {
      const e = new ProgressEvent(type, init);
      if (typeof target['on' + type] === 'function') target['on' + type](e);
      target.dispatchEvent(e);
    }
    async send(body) {
      const size = body instanceof FormData ? [...body.values()].reduce((n, v) => n + (v.size || v.length || 0), 0) : (body && (body.size || body.length)) || 0;
      try {
        const r = await fetch(this._url, { method: this._method, headers: this._headers, body: body || undefined, signal: this._abort.signal });
        const data = await r.arrayBuffer();
        this._got = r;
        this.status = r.status;
        const text = new TextDecoder().decode(data);
        if (!this.responseType || this.responseType === 'text') this.response = this.responseText = text;
        else if (this.responseType === 'json') { try { this.response = JSON.parse(text); } catch { this.response = null; } }
        else this.response = this.responseType === 'blob' ? new Blob([data]) : data;
        this._fire(this.upload, 'progress', { lengthComputable: true, loaded: size, total: size });
        this._fire(this.upload, 'load');
        this.readyState = 4;
        this._fire(this, 'readystatechange');
        this._fire(this, 'load');
      } catch {
        this.readyState = 4;
        this._fire(this, 'readystatechange');
        this._fire(this, this._abort.signal.aborted ? 'abort' : 'error');
      }
      this._fire(this, 'loadend');
    }
  };

  // The device's upload socket isn't emulated: plugins fall back to /upload.
  const RealWebSocket = window.WebSocket;
  window.WebSocket = class extends RealWebSocket {
    constructor(url, protocols) {
      if (new URL(url, home).hostname === new URL(home).hostname) throw new DOMException('no WebSocket on the emulated device', 'SecurityError');
      super(url, protocols);
    }
  };

  // ---- files the page loads by URL -------------------------------------------------

  // A blob: URL with a file of the device.
  async function blobUrl(path) {
    const r = await fetch(path);
    if (!r.ok) throw new Error(`${path}: ${r.status}`);
    const type = r.headers.get('Content-Type');
    // import() can't be redirected from outside, so scripts call a stand-in
    const data = /javascript/.test(type) ? (await r.text()).replace(/(?<![\w$.])import\(/g, '__deviceImport(') : await r.arrayBuffer();
    return URL.createObjectURL(new Blob([data], { type }));
  }
  window.__deviceImport = async (spec) => {
    const path = devicePath(spec);
    return import(path === null ? spec : await blobUrl(path));
  };

  // Point a script, image, ... at the device's file. True when `value` is one.
  function redirect(el, attr, value) {
    const path = devicePath(value);
    if (path === null || !value) return false;
    const fixed = STATIC[new URL(path, origin).pathname];
    if (fixed) setAttribute.call(el, attr, new URL(fixed, home).href);
    else blobUrl(path).then(url => setAttribute.call(el, attr, url), () => el.dispatchEvent(new Event('error')));
    return true;
  }
  const LOADS = [[HTMLScriptElement, 'src'], [HTMLImageElement, 'src'], [HTMLLinkElement, 'href']];
  for (const [type, attr] of LOADS) {
    const own = Object.getOwnPropertyDescriptor(type.prototype, attr);
    Object.defineProperty(type.prototype, attr, { ...own, set(v) { if (!redirect(this, attr, String(v))) own.set.call(this, v); } });
    type.prototype.setAttribute = function (name, v) {
      if (String(name).toLowerCase() !== attr || !redirect(this, attr, String(v))) setAttribute.call(this, name, v);
    };
  }
  // The same for images that arrive as HTML
  new MutationObserver((changes) => {
    for (const { addedNodes } of changes) for (const n of addedNodes) {
      if (n.nodeType !== 1) continue;
      for (const img of [n, ...n.querySelectorAll('img[src]')]) {
        if (img instanceof HTMLImageElement && img.hasAttribute('src')) redirect(img, 'src', img.getAttribute('src'));
      }
    }
  }).observe(document, { childList: true, subtree: true });

  // Links: device files download, other device pages don't exist here, and
  // everything else opens in a new tab.
  window.addEventListener('click', async (e) => {
    const a = e.target.closest && e.target.closest('a[href]');
    if (!a || e.defaultPrevented || /^(#|blob:|data:|javascript:|mailto:)/i.test(a.getAttribute('href'))) return;
    const path = devicePath(a.href);
    if (path === null) { a.target = '_blank'; a.rel = 'noopener'; return; }
    e.preventDefault();
    if (!/^\/(download|plugin)\?/.test(path)) return;
    const q = new URL(path, origin).searchParams, link = document.createElement('a');
    try { link.href = await blobUrl(path); } catch { return; }
    link.download = a.download || (q.get('path') || q.get('file') || 'download').split('/').pop();
    link.click();
  });
  window.addEventListener('submit', (e) => { if (devicePath(e.target.action) !== null) e.preventDefault(); });
  window.open = (url, ...rest) => (url && devicePath(url) !== null ? null : realOpen(url, ...rest));

  // ---- storage ---------------------------------------------------------------------

  // A sandboxed page has none: localStorage is kept by the emulator until its page is closed.
  function storage(initial, changed) {
    const m = new Map(Object.entries(initial));
    const save = () => changed(Object.fromEntries(m));
    return {
      get length() { return m.size; },
      key: (i) => [...m.keys()][i] ?? null,
      getItem: (k) => m.get(String(k)) ?? null,
      setItem(k, v) { m.set(String(k), String(v)); save(); },
      removeItem(k) { m.delete(String(k)); save(); },
      clear() { m.clear(); save(); },
    };
  }

  // ---- start -----------------------------------------------------------------------

  window.addEventListener('message', function start(e) {
    if (e.source !== window.parent || !e.ports[0]) return;
    window.removeEventListener('message', start);
    const { name, mount } = e.data;
    port = e.ports[0];
    port.onmessage = ({ data: m }) => {
      if (m.storage) {
        Object.defineProperty(window, 'localStorage', { value: storage(m.storage, (s) => port.postMessage({ storage: s })) });
        Object.defineProperty(window, 'sessionStorage', { value: storage({}, () => {}) });
        // the address the device serves the page at, which some plugins look at
        try { history.replaceState(null, '', mount === 'files' ? '/files' : '/plugins'); } catch { /* keep ours */ }
        only = name;
        loadPlugins(mount);
        return;
      }
      const done = waiting.get(m.id);
      waiting.delete(m.id);
      if (done) done(m);
    };
  });
})();
