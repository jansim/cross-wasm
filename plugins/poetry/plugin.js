// Poetry's card on the reader's Plugins page: find poems on PoetryDB or paste
// your own, and save them to /Poetry as one typeset EPUB (see epub.js).
CrossPoint.registerPlugin(async (container, api) => {
  'use strict';
  const DB = 'https://poetrydb.org/';
  const FOLDER = 'Poetry';
  const MAX_ROWS = 200;

  container.innerHTML = `
    <style>
      .poetry label { display: block; margin: 12px 0 4px; color: var(--label-color); }
      .poetry input, .poetry select, .poetry textarea { width: 100%; box-sizing: border-box; padding: 8px 12px; border: 1px solid var(--control-border); border-radius: 6px; background: var(--card-bg); color: var(--font-color); font: inherit; }
      .poetry textarea { min-height: 11em; white-space: pre; overflow-x: auto; }
      .poetry .bar { display: flex; flex-wrap: wrap; gap: 8px; margin: 12px 0; }
      .poetry .bar > select { flex: 0 1 9em; width: auto; }
      .poetry .bar > input { flex: 1 1 12em; width: auto; min-width: 0; }
      .poetry ul, .poetry ol { margin: 0; padding: 0; list-style: none; }
      .poetry .found { max-height: 20em; overflow-y: auto; }
      .poetry li { display: flex; align-items: center; gap: 12px; padding: 6px 0; border-bottom: 1px solid var(--border-color); }
      .poetry li > span { flex: 1; min-width: 0; overflow-wrap: anywhere; }
      .poetry small, .poetry-msg { color: var(--muted-color); }
      .poetry-msg.bad { color: var(--danger-color); }
      .poetry details { margin: 12px 0; }
      .poetry summary { cursor: pointer; }
    </style>
    <div class="poetry">
      <h2>Poetry</h2>
      <p>Pick poems and save them as a book set for verse. It goes in the /${FOLDER} folder.</p>
      <form class="bar" data-id="search">
        <select data-id="field" aria-label="Search in">
          <option value="author">Poet</option><option value="title">Title</option><option value="lines">Words</option>
        </select>
        <input data-id="query" type="search" placeholder="Emily Dickinson" aria-label="Search for" list="poetry-poets">
        <datalist id="poetry-poets"></datalist>
        <button class="action-btn" type="submit">Search</button>
        <button class="folder-action-btn" type="button" data-id="random">Surprise me</button>
      </form>
      <p class="poetry-msg" data-id="found-status" role="status"></p>
      <ul class="found" data-id="found"></ul>
      <details>
        <summary>Add a poem of your own</summary>
        <label for="poetry-own-title">Title</label><input id="poetry-own-title" data-id="own-title">
        <label for="poetry-own-author">Poet</label><input id="poetry-own-author" data-id="own-author">
        <label for="poetry-own-text">Poem (a blank line between stanzas, spaces for indents)</label>
        <textarea id="poetry-own-text" data-id="own-text" wrap="off"></textarea>
        <div class="bar"><button class="folder-action-btn" type="button" data-id="own-add">Add to the book</button></div>
      </details>
      <h3>Your book</h3>
      <ol data-id="book"></ol>
      <label for="poetry-book-title">Book title</label>
      <input id="poetry-book-title" data-id="book-title" placeholder="Poems">
      <div class="bar">
        <button class="action-btn" type="button" data-id="save">Save to the reader</button>
        <button class="folder-action-btn" type="button" data-id="starter">Copy the starter book</button>
      </div>
      <p class="poetry-msg" data-id="status" role="status"></p>
      <div data-id="align" hidden>
        <p>The reader is set to justify paragraphs, which stretches lines of verse that are too long for the screen. This setting applies to all books.</p>
        <button class="folder-action-btn" type="button" data-id="align-fix">Use each book's own alignment</button>
      </div>
    </div>`;
  const $ = (id) => container.querySelector(`[data-id="${id}"]`);
  const say = (id, text, bad = false) => { $(id).textContent = text; $(id).classList.toggle('bad', bad); };

  await new Promise((resolve, reject) => {
    if (window.PoetryEpub) return resolve();
    const s = document.createElement('script');
    s.src = api.pluginFile('epub.js');
    s.onload = resolve;
    s.onerror = () => reject(new Error('could not load epub.js'));
    document.body.appendChild(s);
  });
  const { buildEpub, fileName, stanzas } = window.PoetryEpub;

  // ---- PoetryDB -----------------------------------------------------------------

  // Straight from the browser when it is online, else through the reader (which
  // refuses large answers). "Nothing found" is an object, not a list.
  async function query(path) {
    let text;
    try {
      const r = await fetch(DB + path);
      if (!r.ok) throw new Error(`HTTP ${r.status}`);
      text = await r.text();
    } catch (e) {
      const r = await api.relay('GET', DB + path, {}, '');
      if (r.status !== 200) throw new Error(`PoetryDB answered HTTP ${r.status}`);
      text = r.body;
    }
    const data = JSON.parse(text);
    return Array.isArray(data) ? data : [];
  }
  // ";" and "/" separate the parts of a PoetryDB request, even when encoded: search for the text before one.
  const term = (s) => encodeURIComponent(s.split(/[;/]/)[0].trim());

  async function loadPoem(p) {
    const found = await query(`author,title/${term(p.author)};${term(p.title)}/title,author,lines,linecount`);
    const same = found.filter(q => q.title === p.title && q.author === p.author);
    const poem = same.find(q => q.linecount === p.linecount) || same[0];
    if (!poem) throw new Error('PoetryDB did not return it');
    return poem;
  }

  // ---- lists ----------------------------------------------------------------------

  let results = [];
  let searches = 0;     // only the latest search may show its results
  const book = [];      // {title, author, lines}

  function row(p, note, label, action) {
    const li = document.createElement('li'), text = document.createElement('span'), small = document.createElement('small');
    const b = document.createElement('button');
    text.append(p.title, document.createElement('br'), small);
    small.textContent = [p.author, note].filter(Boolean).join(' · ');
    b.type = 'button';
    b.className = 'folder-action-btn';
    b.textContent = label;
    b.setAttribute('aria-label', `${label} ${p.title}`);
    b.onclick = () => action(b);
    li.append(text, b);
    return li;
  }

  function showBook() {
    $('book').replaceChildren(...book.map((p, i) => row(p, '', 'Remove', () => { book.splice(i, 1); showBook(); })));
    if (!book.length) $('book').textContent = 'No poems yet.';
    $('save').disabled = !book.length;
  }

  function showResults() {
    $('found').replaceChildren(...results.slice(0, MAX_ROWS).map(p => row(p, `${p.linecount} lines`, 'Add', async (b) => {
      b.disabled = true;
      try {
        book.push(await loadPoem(p));
        b.textContent = 'Added';
        showBook();
      } catch (e) {
        b.disabled = false;
        say('found-status', `Could not get “${p.title}”: ${e.message}`, true);
      }
    })));
  }

  async function search(path) {
    const mine = ++searches;
    say('found-status', 'Searching…');
    try {
      const found = await query(path + '/title,author,linecount');
      if (mine !== searches) return;
      results = found;
      say('found-status', !found.length ? 'No poems found.' : found.length > MAX_ROWS
        ? `${found.length} poems, showing the first ${MAX_ROWS}.` : `${found.length} poem${found.length > 1 ? 's' : ''}.`);
      showResults();
    } catch (e) {
      if (mine === searches) say('found-status', `Search failed: ${e.message}`, true);
    }
  }

  $('search').onsubmit = (e) => {
    e.preventDefault();
    const q = term($('query').value);
    if (q) search(`${$('field').value}/${q}`);
  };
  $('field').onchange = () => {
    const f = $('field').value;
    $('query').placeholder = { author: 'Emily Dickinson', title: 'Ozymandias', lines: 'daffodils' }[f];
    f === 'author' ? $('query').setAttribute('list', 'poetry-poets') : $('query').removeAttribute('list');
  };
  $('random').onclick = () => search('random/10');

  $('own-add').onclick = () => {
    const lines = $('own-text').value;
    if (!stanzas(lines).length) { say('status', 'Paste the poem first.', true); return; }
    book.push({ title: $('own-title').value.trim() || 'Untitled', author: $('own-author').value.trim(), lines });
    for (const id of ['own-title', 'own-author', 'own-text']) $(id).value = '';
    say('status', '');
    showBook();
  };

  // ---- saving -----------------------------------------------------------------------

  // Through /upload, so that the reader drops its cache of an older copy and
  // lists the book in the Library. Returns false if the person keeps the old one.
  async function upload(name, bytes) {
    await fetch('/mkdir', { method: 'POST', body: new URLSearchParams({ name: FOLDER, path: '/' }) });   // 400 when it exists
    const send = (overwrite) => {
      const form = new FormData();
      form.append('file', new Blob([bytes], { type: 'application/epub+zip' }), name);
      return fetch(`/upload?path=/${FOLDER}${overwrite ? '&overwrite=1' : ''}`, { method: 'POST', body: form });
    };
    let r = await send(false);
    if (r.ok) return true;
    let why = await r.text();
    if (/already exists/i.test(why)) {
      if (!confirm(`Replace /${FOLDER}/${name}?`)) return false;
      r = await send(true);
      if (r.ok) return true;
      why = await r.text();
    }
    throw new Error(why || `HTTP ${r.status}`);
  }

  async function save(button, name, getBytes) {
    button.disabled = true;
    say('status', 'Saving…');
    try {
      say('status', await upload(name, await getBytes()) ? `Saved /${FOLDER}/${name}` : 'Not saved.');
    } catch (e) {
      say('status', `Could not save: ${e.message}`, true);
    }
    button.disabled = false;
  }

  $('save').onclick = () => {
    const title = $('book-title').value.trim() || (book.length === 1 ? book[0].title : 'Poems');
    save($('save'), fileName(title), () => buildEpub({ title, poems: book }));
  };
  $('starter').onclick = () => save($('starter'), 'Fifteen Poems.epub', async () => {
    const r = await fetch(api.pluginFile('starter.epub'));
    if (!r.ok) throw new Error(`starter.epub: HTTP ${r.status}`);
    return r.arrayBuffer();
  });

  // ---- paragraph alignment ----------------------------------------------------------

  // The reader's alignment setting overrides a book's. 0 is Justify, 4 Book's Style.
  $('align-fix').onclick = async () => {
    try {
      const r = await fetch('/api/settings', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: '{"paragraphAlignment":4}' });
      if (!r.ok) throw new Error(await r.text());
      $('align').hidden = true;
      say('status', 'Paragraph Alignment is now Book\'s Style.');
    } catch (e) {
      say('status', `Could not change the setting: ${e.message}`, true);
    }
  };

  showBook();
  try {
    const list = await (await fetch('/api/settings?keys=paragraphAlignment')).json();
    $('align').hidden = !list.some(s => s.key === 'paragraphAlignment' && s.value === 0);
  } catch (e) { /* only a hint */ }
  try {
    const { authors } = await (await fetch(DB + 'author')).json();
    container.querySelector('datalist').append(...authors.map(a => new Option(a)));
  } catch (e) { /* only suggestions */ }
});
