// Poetry's card on the reader's Plugins page: find poems on PoetryDB, take
// them out of an EPUB (see import.js) or paste your own, and save them to /Poetry as one typeset EPUB (see epub.js).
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
      .poetry .bar > select[data-id="import-mode"] { flex-basis: 17em; }
      .poetry .bar > input { flex: 1 1 12em; width: auto; min-width: 0; }
      .poetry ul, .poetry ol { margin: 0; padding: 0; list-style: none; }
      .poetry .found, .poetry .book { max-height: 20em; overflow-y: auto; }
      .poetry li { display: flex; align-items: center; gap: 12px; padding: 6px 0; border-bottom: 1px solid var(--border-color); }
      .poetry li > span { flex: 1; min-width: 0; overflow-wrap: anywhere; }
      .poetry small, .poetry-msg { color: var(--muted-color); }
      .poetry-msg.bad { color: var(--danger-color); }
      .poetry li > input { width: auto; flex: none; align-self: flex-start; margin-top: 6px; }
      .poetry li pre { margin: 4px 0; font: inherit; white-space: pre-wrap; }
      .poetry li details { margin: 0; }
      .poetry .drop { margin: 12px 0; padding: 4px 12px; border: 2px dashed var(--border-color); border-radius: 6px; }
      .poetry .drop.over { border-color: var(--font-color); }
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
      <div class="drop" data-id="drop">
        <label for="poetry-file">Or drop an EPUB of poems here to take the poems out of it</label>
        <input id="poetry-file" data-id="file" type="file" accept=".epub,application/epub+zip">
        <p class="poetry-msg" data-id="import-status" role="status"></p>
        <div data-id="import" hidden>
          <div class="bar">
            <select data-id="import-mode" aria-label="Divide the book by"></select>
            <input data-id="import-author" placeholder="Poet" aria-label="Poet">
          </div>
          <ul class="found" data-id="import-list"></ul>
          <div class="bar">
            <button class="action-btn" type="button" data-id="import-add">Add</button>
            <button class="folder-action-btn" type="button" data-id="import-all">Tick all</button>
            <button class="folder-action-btn" type="button" data-id="import-none">Untick all</button>
          </div>
        </div>
      </div>
      <details>
        <summary>Add a poem of your own</summary>
        <label for="poetry-own-title">Title</label><input id="poetry-own-title" data-id="own-title">
        <label for="poetry-own-author">Poet</label><input id="poetry-own-author" data-id="own-author">
        <label for="poetry-own-text">Poem (a blank line between stanzas, spaces for indents)</label>
        <textarea id="poetry-own-text" data-id="own-text" wrap="off"></textarea>
        <div class="bar"><button class="folder-action-btn" type="button" data-id="own-add">Add to the book</button></div>
      </details>
      <h3>Your book</h3>
      <p class="poetry-msg" data-id="book-count"></p>
      <ol class="book" data-id="book"></ol>
      <div class="bar">
        <button class="folder-action-btn" type="button" data-id="shuffle">Shuffle</button>
        <button class="folder-action-btn" type="button" data-id="clear">Remove all</button>
      </div>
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

  const load = (file, name) => new Promise((resolve, reject) => {
    if (window[name]) return resolve(window[name]);
    const s = document.createElement('script');
    s.src = api.pluginFile(file);
    s.onload = () => resolve(window[name]);
    s.onerror = () => reject(new Error(`could not load ${file}`));
    document.body.appendChild(s);
  });
  const { buildEpub, fileName, stanzas } = await load('epub.js', 'PoetryEpub');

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
    $('book-count').textContent = !book.length ? 'No poems yet.' : book.length > 1 ? `${book.length} poems, in this order.` : '1 poem.';
    $('save').disabled = $('clear').disabled = !book.length;
    $('shuffle').disabled = book.length < 2;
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

  $('shuffle').onclick = () => {
    for (let i = book.length - 1; i > 0; i--) {
      const j = Math.floor(Math.random() * (i + 1));
      [book[i], book[j]] = [book[j], book[i]];
    }
    showBook();
  };
  $('clear').onclick = () => {
    if (book.length > 1 && !confirm(`Remove all ${book.length} poems from the list?`)) return;
    book.length = 0;
    showBook();
  };

  // ---- poems from an EPUB -------------------------------------------------------------

  let imported = null;   // the open EPUB
  let found = [];        // {poem, tick, li}

  function countTicks() {
    const n = found.filter(f => f.tick.checked).length;
    $('import-add').textContent = `Add ${n} poem${n === 1 ? '' : 's'}`;
    $('import-add').disabled = !n;
  }

  function showImport() {
    found = imported.split($('import-mode').value).map(poem => {
      const li = document.createElement('li'), tick = document.createElement('input'), text = document.createElement('span');
      const details = document.createElement('details'), summary = document.createElement('summary'), small = document.createElement('small');
      tick.type = 'checkbox';
      tick.checked = poem.likely;
      tick.setAttribute('aria-label', poem.title);
      tick.onchange = countTicks;
      small.textContent = ` ${poem.count} line${poem.count === 1 ? '' : 's'}`;
      summary.append(poem.title, small);
      details.append(summary);
      details.ontoggle = () => {
        if (details.children.length > 1) return;
        const pre = document.createElement('pre');
        pre.textContent = poem.lines.join('\n');
        details.append(pre);
      };
      text.append(details);
      li.append(tick, text);
      return { poem, tick, li };
    });
    $('import-list').replaceChildren(...found.map(f => f.li));
    say('import-status', found.length
      ? `“${imported.title}”: ${found.length} pieces. Those that look like poems are ticked; open one to check it. If poems are cut or run together, divide the book another way.`
      : 'Nothing found this way. Divide the book another way.');
    countTicks();
  }

  async function openEpub(file) {
    if (!file) return;
    $('import').hidden = true;
    $('file').disabled = true;
    say('import-status', 'Reading…');
    try {
      const { readEpub, MODES } = await load('import.js', 'PoetryImport');
      imported = await readEpub(await file.arrayBuffer(), (i, n) => say('import-status', `Reading part ${i} of ${n}…`));
      $('import-mode').replaceChildren(...Object.entries(MODES).map(([value, label]) => new Option(`Divide by: ${label}`, value)));
      $('import-author').value = imported.author;
      $('import').hidden = false;
      showImport();
    } catch (e) {
      say('import-status', `Could not read ${file.name}: ${e.message}`, true);
    }
    $('file').disabled = false;
    $('file').value = '';
  }

  $('file').onchange = () => openEpub($('file').files[0]);
  $('drop').ondragover = (e) => { e.preventDefault(); $('drop').classList.add('over'); };
  $('drop').ondragleave = () => $('drop').classList.remove('over');
  $('drop').ondrop = (e) => {
    e.preventDefault();
    $('drop').classList.remove('over');
    if (!$('file').disabled) openEpub(e.dataTransfer.files[0]);
  };
  $('import-mode').onchange = showImport;
  for (const [id, on] of [['import-all', true], ['import-none', false]]) {
    $(id).onclick = () => { for (const f of found) f.tick.checked = on; countTicks(); };
  }
  $('import-add').onclick = () => {
    const author = $('import-author').value.trim(), added = found.filter(f => f.tick.checked);
    book.push(...added.map(({ poem }) => ({ title: poem.title, author, lines: poem.lines })));
    if (!$('book-title').value) $('book-title').value = imported.title;
    $('import').hidden = true;
    say('import-status', `Added ${added.length} poem${added.length === 1 ? '' : 's'} to your book below.`);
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
