// Poetry's card on the reader's Plugins page: find poems on PoetryDB, take
// them out of an EPUB (see import.js) or paste your own, and save them to /Poetry
// as one typeset EPUB (see epub.js). Also keeps a book of random poems and the favorites
// and ratings (see library.js).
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
      .poetry .heart, .poetry .stars button { border: 0; padding: 4px; background: none; color: var(--muted-color); font-size: 1.3em; line-height: 1; cursor: pointer; }
      .poetry .heart.on, .poetry .stars .on { color: var(--accent-color, var(--font-color)); }
      .poetry li > .stars { flex: none; white-space: nowrap; }
      .poetry li.top { align-items: flex-start; }
      .poetry h3 { margin: 24px 0 8px; }
      .poetry details { margin: 12px 0; }
      .poetry summary { cursor: pointer; }
    </style>
    <div class="poetry">
      <h2>Poetry</h2>
      <h3>Random poems</h3>
      <p class="poetry-msg" data-id="random-status" role="status">Reading your bookmarks…</p>
      <div class="bar">
        <button class="action-btn" type="button" data-id="refresh" disabled>Refresh</button>
        <select data-id="source" aria-label="Draw from"><option value="">From PoetryDB</option></select>
        <select data-id="length" aria-label="Length">
          <option value="40">Up to 40 lines</option><option value="100" selected>Up to 100 lines</option><option value="">Any length</option>
        </select>
      </div>
      <h3>Favorites and ratings</h3>
      <div class="bar">
        <select data-id="show" aria-label="Show">
          <option value="favorite">Favorites</option><option value="rated">All rated</option>
          <option value="5">5 stars</option><option value="4">4 stars</option><option value="3">3 stars</option><option value="2">2 stars</option><option value="1">1 star</option>
        </select>
        <select data-id="order" aria-label="Sort by"><option value="new">Newest first</option><option value="stars">Best first</option><option value="author">By poet</option><option value="title">By title</option></select>
        <input data-id="filter" type="search" placeholder="Filter" aria-label="Filter">
      </div>
      <p class="poetry-msg" data-id="library-status" role="status"></p>
      <ul class="found" data-id="library"></ul>
      <details>
        <summary>How to favorite and rate while reading</summary>
        <p>Bookmark a poem to make it a favorite. To rate it, open a number after “Rate:” below the poem and bookmark the page that opens. Then come back to this page: it reads the bookmarks.</p>
        <div data-id="hold" hidden>
          <p>Holding Select can set a bookmark, which is quicker than the menu. This applies to all books.</p>
          <button class="folder-action-btn" type="button" data-id="hold-fix">Bookmark by holding Select</button>
        </div>
      </details>
      <h3>Make a book</h3>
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
            <button class="folder-action-btn" type="button" data-id="import-source">Draw random poems from these</button>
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
  const { buildEpub, typeset, tidy, fileName, stanzas } = await load('epub.js', 'PoetryEpub');
  const { readEpub, unzip, MODES } = await load('import.js', 'PoetryImport');
  const { createLibrary } = await load('library.js', 'PoetryLibrary');
  const library = createLibrary({ typeset, unzip, tidy, writeFile: api.writeFile });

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

  // ---- random poems, favorites and ratings ------------------------------------------------

  // A line of text and, when opened, the poem.
  function poemDetails(p, note) {
    const details = document.createElement('details'), summary = document.createElement('summary'), small = document.createElement('small');
    small.textContent = ' ' + note;
    summary.append(p.title, small);
    details.append(summary);
    details.ontoggle = () => {
      if (details.children.length > 1) return;
      const pre = document.createElement('pre');
      pre.textContent = Array.isArray(p.lines) ? p.lines.join('\n') : p.lines;
      details.append(pre);
    };
    return details;
  }

  let busy = 0;
  // Does something with the library, then shows it.
  async function withLibrary(id, message, work) {
    busy++;
    $('refresh').disabled = $('source').disabled = true;
    say(id, message);
    let failed = '';
    try {
      const { problems } = await work();
      if (problems.length) failed = `Could not read ${problems.join('; ')}`;
    } catch (e) {
      failed = `That did not work: ${e.message}`;
    }
    if (--busy) return;
    $('refresh').disabled = $('source').disabled = false;
    showLibrary();
    if (failed) say(id, failed, true);
  }

  function showLibrary() {
    const all = library.poems(), show = $('show').value, words = $('filter').value.trim().toLowerCase(), source = library.source;
    const at = library.random && new Date(library.random.at).toLocaleDateString();
    const favorites = all.filter(p => p.favorite).length;
    say('random-status', library.random
      ? `${library.random.count} random poems on the reader since ${at}, and ${favorites} favorite${favorites === 1 ? '' : 's'}. Refresh replaces the random ones and keeps the favorites.`
      : `Refresh puts ${library.RANDOM_COUNT} random poems on the reader, to read offline as “Random Poems”.`);
    $('source').replaceChildren(new Option('From PoetryDB', ''), ...(source ? [new Option(`From ${source}`, source, true, true)] : []));

    const by = {
      new: (a, b) => (b.since || 0) - (a.since || 0), stars: (a, b) => b.stars - a.stars,
      author: (a, b) => a.author.localeCompare(b.author), title: (a, b) => a.title.localeCompare(b.title),
    }[$('order').value];
    const shown = all.filter(p => (show === 'favorite' ? p.favorite : show === 'rated' ? p.stars : p.stars === +show))
      .filter(p => !words || `${p.title}\n${p.author}\n${p.lines}`.toLowerCase().includes(words)).sort(by);
    say('library-status', shown.length ? `${shown.length} poem${shown.length === 1 ? '' : 's'}.` : words ? 'Nothing matches.' : 'None yet.');
    const open = new Set([...$('library').querySelectorAll('li')].filter(li => li.querySelector('details').open).map(li => li.dataset.poem));
    $('library').replaceChildren(...shown.map(p => {
      const li = document.createElement('li'), text = document.createElement('span'), stars = document.createElement('span'), heart = document.createElement('button');
      li.className = 'top';
      li.dataset.poem = p.id;
      const details = poemDetails(p, p.author);
      details.open = open.has(p.id);
      text.append(details);
      stars.className = 'stars';
      for (let n = 1; n <= 5; n++) {
        const b = document.createElement('button');
        b.type = 'button';
        b.textContent = n <= p.stars ? '★' : '☆';
        b.classList.toggle('on', n <= p.stars);
        b.setAttribute('aria-label', n === p.stars ? `Remove the rating of ${p.title}` : `Give ${p.title} ${n} of 5 stars`);
        b.onclick = () => withLibrary('library-status', 'Saving…', () => library.set(p.id, { stars: n === p.stars ? 0 : n }));
        stars.append(b);
      }
      heart.type = 'button';
      heart.className = `heart${p.favorite ? ' on' : ''}`;
      heart.textContent = p.favorite ? '♥' : '♡';
      heart.setAttribute('aria-label', `${p.title} is a favorite`);
      heart.setAttribute('aria-pressed', !!p.favorite);
      heart.onclick = () => withLibrary('library-status', 'Saving…', () => library.set(p.id, { favorite: p.favorite ? 0 : 1 }));
      li.append(text, stars, heart);
      return li;
    }));
  }

  for (const id of ['show', 'order']) $(id).onchange = showLibrary;
  $('filter').oninput = showLibrary;
  $('refresh').onclick = () => withLibrary('random-status', 'Getting new poems…', () => library.refresh({
    maxLines: +$('length').value || Infinity,
    draw: () => query('random/15/title,author,lines'),   // few at a time, as the reader relays only small answers
  }));
  $('source').onchange = () => withLibrary('random-status', 'Saving…', () => library.chooseSource($('source').value));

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
    $('import-add').disabled = $('import-source').disabled = !n;
  }

  function showImport() {
    found = imported.split($('import-mode').value).map(poem => {
      const li = document.createElement('li'), tick = document.createElement('input'), text = document.createElement('span');
      tick.type = 'checkbox';
      tick.checked = poem.likely;
      tick.setAttribute('aria-label', poem.title);
      tick.onchange = countTicks;
      text.append(poemDetails(poem, `${poem.count} line${poem.count === 1 ? '' : 's'}`));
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
  $('import-source').onclick = async () => {
    const author = $('import-author').value.trim(), poems = found.filter(f => f.tick.checked).map(({ poem }) => ({ title: poem.title, author, lines: poem.lines }));
    $('import').hidden = true;
    say('import-status', 'Saving…');
    await withLibrary('random-status', 'Saving…', () => library.chooseSource(imported.title || 'your book', poems));
    say('import-status', library.source ? `Refresh, at the top, now draws from the ${poems.length} poems of “${library.source}”.` : 'Not saved.', !library.source);
  };
  $('import-add').onclick = () => {
    const author = $('import-author').value.trim(), added = found.filter(f => f.tick.checked);
    book.push(...added.map(({ poem }) => ({ title: poem.title, author, lines: poem.lines })));
    if (!$('book-title').value) $('book-title').value = imported.title;
    $('import').hidden = true;
    say('import-status', `Added ${added.length} poem${added.length === 1 ? '' : 's'} to your book below.`);
    showBook();
  };

  // ---- saving -----------------------------------------------------------------------

  async function save(button, name, getBytes) {
    button.disabled = true;
    say('status', 'Saving…');
    try {
      const bytes = await getBytes();
      const { value } = await library.saveBook(name, bytes, () => confirm(`Replace /${FOLDER}/${name}? Its favorites and ratings are kept.`));
      say('status', value ? `Saved /${FOLDER}/${name}` : 'Not saved.');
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

  // ---- settings of the reader ---------------------------------------------------------

  async function change(key, value, id, done) {
    try {
      const r = await fetch('/api/settings', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ [key]: value }) });
      if (!r.ok) throw new Error(await r.text());
      $(id).hidden = true;
      say('status', done);
    } catch (e) {
      say('status', `Could not change the setting: ${e.message}`, true);
    }
  }
  // The reader's alignment setting overrides a book's. 0 is Justify, 4 Book's Style.
  $('align-fix').onclick = () => change('paragraphAlignment', 4, 'align', 'Paragraph Alignment is now Book\'s Style.');
  // 2 is Bookmark
  $('hold-fix').onclick = () => change('longPressMenuFunction', 2, 'hold', 'Holding Select now sets a bookmark.');

  showBook();
  withLibrary('random-status', 'Reading your bookmarks…', library.sync);
  try {
    const list = await (await fetch('/api/settings?keys=paragraphAlignment,longPressMenuFunction')).json();
    $('align').hidden = !list.some(s => s.key === 'paragraphAlignment' && s.value === 0);
    $('hold').hidden = !list.some(s => s.key === 'longPressMenuFunction' && s.value !== 2);
  } catch (e) { /* only a hint */ }
  try {
    const { authors } = await (await fetch(DB + 'author')).json();
    container.querySelector('datalist').append(...authors.map(a => new Option(a)));
  } catch (e) { /* only suggestions */ }
});
