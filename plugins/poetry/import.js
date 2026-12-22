// Takes the poems out of an existing EPUB, whatever its typesetting. The browser
// lays each chapter out in a hidden frame, and stanzas and indents are read from
// where the lines end up rather than from the markup, which differs in every book.
(function (root) {
  'use strict';

  // ---- the EPUB's files -----------------------------------------------------------

  // {name: () => Promise<Uint8Array>} of a zip.
  function unzip(buffer) {
    const v = new DataView(buffer), names = new TextDecoder(), files = new Map();
    let end = v.byteLength - 22;
    while (end >= 0 && v.getUint32(end, true) !== 0x06054b50) end--;
    if (end < 0) throw new Error('not an EPUB file');
    let at = v.getUint32(end + 16, true);
    for (let n = v.getUint16(end + 10, true); n > 0; n--) {
      if (v.getUint32(at, true) !== 0x02014b50) throw new Error('damaged EPUB file');
      const method = v.getUint16(at + 10, true), size = v.getUint32(at + 20, true), local = v.getUint32(at + 42, true);
      const nameLength = v.getUint16(at + 28, true);
      files.set(names.decode(new Uint8Array(buffer, at + 46, nameLength)), async () => {
        const start = local + 30 + v.getUint16(local + 26, true) + v.getUint16(local + 28, true);
        const data = new Uint8Array(buffer, start, size);
        if (method === 0) return data;
        if (method !== 8) throw new Error('unknown compression in the EPUB');
        const out = new Blob([data]).stream().pipeThrough(new DecompressionStream('deflate-raw'));
        return new Uint8Array(await new Response(out).arrayBuffer());
      });
      at += 46 + nameLength + v.getUint16(at + 30, true) + v.getUint16(at + 32, true);
    }
    return files;
  }

  // A link in the file `from`, as [file, fragment].
  function resolve(from, href) {
    const [path, fragment = ''] = href.split('#');
    const decode = (s) => { try { return decodeURIComponent(s); } catch (e) { return s; } };
    if (!path) return [from, decode(fragment)];
    const parts = from.split('/').slice(0, -1);
    for (const p of decode(path).split('/')) p === '..' ? parts.pop() : p !== '.' && parts.push(p);
    return [parts.join('/'), decode(fragment)];
  }

  const all = (node, name) => [...node.getElementsByTagNameNS('*', name)];
  const clean = (s) => s.replace(/[\u00ad\u200b\u2060\ufeff]/g, '').replace(/\s+/g, ' ').trim();

  async function openBook(buffer) {
    const files = unzip(buffer);
    const text = async (name) => {
      const read = files.get(name);
      if (!read) throw new Error(`the EPUB lacks ${name}`);
      return new TextDecoder().decode(await read());
    };
    const xml = async (name) => new DOMParser().parseFromString(await text(name), 'application/xml');
    if (files.has('META-INF/rights.xml') || files.has('META-INF/license.lcpl')) throw new Error('the book is copy-protected');

    const opfName = all(await xml('META-INF/container.xml'), 'rootfile')[0]?.getAttribute('full-path');
    const opf = await xml(opfName);
    const items = new Map(all(opf, 'item').map(i => [i.getAttribute('id'), i]));
    const path = (i) => resolve(opfName, i.getAttribute('href'))[0];
    const nav = [...items.values()].find(i => /\bnav\b/.test(i.getAttribute('properties') || ''));
    const ncx = [...items.values()].find(i => i.getAttribute('media-type') === 'application/x-dtbncx+xml');

    const toc = new Map();   // file -> Map(fragment -> title)
    const addToc = (from, href, title) => {
      if (!href || !clean(title)) return;
      const [file, fragment] = resolve(from, href);
      if (!toc.has(file)) toc.set(file, new Map());
      if (!toc.get(file).has(fragment)) toc.get(file).set(fragment, clean(title));
    };
    if (nav && files.has(path(nav))) {
      const lists = all(await xml(path(nav)), 'nav');
      const list = lists.find(n => /\btoc\b/.test(n.getAttribute('epub:type') || '')) || lists[0];
      if (list) for (const a of all(list, 'a')) addToc(path(nav), a.getAttribute('href'), a.textContent);
    }
    if (!toc.size && ncx && files.has(path(ncx))) {
      for (const p of all(await xml(path(ncx)), 'navPoint')) {
        addToc(path(ncx), all(p, 'content')[0]?.getAttribute('src'), all(p, 'text')[0]?.textContent || '');
      }
    }
    const spine = all(opf, 'itemref').map(r => items.get(r.getAttribute('idref'))).filter(i => i && i !== nav).map(path).filter(f => files.has(f));
    return {
      title: clean(all(opf, 'title')[0]?.textContent || ''), author: clean(all(opf, 'creator')[0]?.textContent || ''),
      files, text, toc, spine,
    };
  }

  // ---- reading lines off the laid-out page ------------------------------------------

  const DROP = 'script,style,link,meta,base,iframe,object,embed,video,audio,svg,math,template,noscript,form,' +
    '#pg-header,#pg-footer,.pg-boilerplate,#pg-machine-header';

  function parsePage(source) {
    const page = new DOMParser().parseFromString(source, 'application/xhtml+xml');
    if (!page.getElementsByTagName('parsererror').length && page.body) return page;
    // HTML has no <a id="x"/>: give such elements an end tag
    const tags = source.replace(/<(?!(?:br|hr|img|meta|link|input|col|wbr)\b)([a-z][\w:]*)((?:\s[^<>]*?)?)\/>/gi, '<$1$2></$1>');
    return new DOMParser().parseFromString(tags, 'text/html');
  }

  async function pageCss(book, name, page) {
    let css = '';
    for (const e of page.querySelectorAll('link[rel~="stylesheet"], style')) {
      if (e.localName === 'style') { css += e.textContent + '\n'; continue; }
      const file = resolve(name, e.getAttribute('href') || '')[0];
      if (book.files.has(file)) css += await book.text(file) + '\n';
    }
    // nothing may be loaded from the network, and columns or narrow pages only get in the way
    return css.replace(/@import[^;]*;/gi, '').replace(/url\([^)]*\)/gi, 'none') +
      '\n* { max-width: none !important; columns: auto !important; position: static !important; }' +
      '\nhtml, body { width: auto !important; height: auto !important; }';
  }

  function readLines(frame, page, css, anchors) {
    const doc = frame.contentDocument, view = frame.contentWindow, lines = [];
    for (const e of page.querySelectorAll(DROP)) e.remove();
    for (const img of page.querySelectorAll('img')) {   // a drop cap can be a picture
      const alt = (img.getAttribute('alt') || '').trim();
      img.replaceWith(alt.length === 1 ? alt : '');
    }
    const style = doc.createElement('style');
    style.textContent = css;
    doc.head.replaceChildren(style);
    for (const [to, from] of [[doc.documentElement, page.documentElement], [doc.body, page.body]]) {
      for (const a of ['class', 'id', 'style']) from?.hasAttribute(a) ? to.setAttribute(a, from.getAttribute(a)) : to.removeAttribute(a);
    }
    doc.body.replaceChildren(...[...(page.body?.childNodes || [])].map(n => doc.importNode(n, true)));

    let runs = [], hr = false, pageBreak = false, toc = anchors.get(''), blocks = 0;
    const rectAt = (node, i) => {
      const r = doc.createRange();
      r.setStart(node, i);
      r.setEnd(node, i + 1);
      return r.getBoundingClientRect();
    };
    const flush = () => {
      const seen = runs.filter(r => clean(r.text));
      const plain = clean(runs.map(r => r.text).join(''));
      if (plain) {
        const first = seen[0], last = seen[seen.length - 1];
        const a = rectAt(first.node, first.from + first.text.search(/[^\s\u00ad\u200b\u2060\ufeff]/));
        const z = rectAt(last.node, last.from + last.text.trimEnd().length - 1);
        const cs = view.getComputedStyle(last.node.parentElement), block = first.block, bs = view.getComputedStyle(block);
        let marked = '';
        for (let i = 0; i < runs.length;) {   // neighbouring italics become one _run_
          const italic = runs[i].italic;
          let s = '';
          while (i < runs.length && runs[i].italic === italic) s += runs[i++].text;
          marked += italic ? s.replace(/^(\s*)(.*\w.*?)(\s*)$/s, '$1_$2_$3') : s;
        }
        lines.push({
          text: plain, marked: clean(marked), italic: seen.every(r => r.italic),
          top: Math.min(a.top, z.top), bottom: Math.max(a.bottom, z.bottom), size: parseFloat(cs.fontSize),
          x: /center|right|end/.test(bs.textAlign) ? null : a.left, textIndent: parseFloat(bs.textIndent) || 0, block,
          bold: seen.every(r => +view.getComputedStyle(r.node.parentElement).fontWeight >= 600),
          heading: first.node.parentElement.closest('h1,h2,h3,h4,h5,h6')?.localName || '',
          named: /title|head(?:ing|er)?(?![a-z])/i.test(block.getAttribute('class') || ''),
          link: seen.every(r => r.node.parentElement.closest('a[href]')), toc, hr, pageBreak,
        });
        toc = undefined;
        hr = pageBreak = false;
      }
      runs = [];
    };
    const walk = (e, block) => {
      const cs = view.getComputedStyle(e);
      if (cs.display === 'none' || cs.visibility === 'hidden') return;
      for (const id of [e.id, e.localName === 'a' && e.getAttribute('name')]) {
        if (id && anchors.has(id)) { if (clean(runs.map(r => r.text).join(''))) flush(); toc = anchors.get(id); }
      }
      const type = e.getAttribute('epub:type') || '';
      if (/noteref|pagebreak/.test(type) || (e.localName === 'sup' && e.querySelector('a'))) return;
      if (/^\W*\d+\W*$/.test(e.textContent) && (cs.float === 'right' || /page-?num|line-?num/i.test(e.getAttribute('class') || ''))) return;
      if (e.localName === 'br') return flush();
      if (e.localName === 'hr') { flush(); hr = true; return; }
      const cell = cs.display === 'table-cell', inline = /^(inline|contents|ruby)/.test(cs.display) || cell || cs.float === 'left';
      if (!inline) { flush(); block = e; }
      if (/page|left|right|always/.test(cs.breakBefore)) pageBreak = true;
      const pre = /^(pre|break)/.test(cs.whiteSpace), italic = /italic|oblique/.test(cs.fontStyle);
      for (const n of e.childNodes) {
        if (n.nodeType === 1) walk(n, block);
        if (n.nodeType !== 3) continue;
        let from = 0;
        for (const text of pre ? n.data.split('\n') : [n.data]) {
          if (from) flush();
          if (text) runs.push({ node: n, from, text, italic, block });
          from += text.length + 1;
        }
      }
      if (cell && runs.length) runs.push({ node: runs[runs.length - 1].node, from: 0, text: ' ', italic: false, block });
      if (!inline) flush();
      if (/page|left|right|always/.test(cs.breakAfter)) pageBreak = true;
    };
    walk(doc.body, doc.body);
    // the space above each line; unknown for the first one of a file
    lines.forEach((l, i) => { l.gap = i ? Math.max(0, l.top - lines[i - 1].bottom) + (l.bottom - l.top) : null; });
    lines.forEach((l, i) => {
      l.first = lines[i - 1]?.block !== l.block;   // of its block
      l.shared = !l.first || lines[i + 1]?.block === l.block;
    });
    return lines;
  }

  async function layOut(book, onProgress = () => {}) {
    const frame = document.createElement('iframe');
    frame.setAttribute('sandbox', 'allow-same-origin');   // the book's scripts must not run
    frame.setAttribute('aria-hidden', 'true');
    frame.style.cssText = 'position:absolute;left:-9999px;top:0;width:3000px;height:600px;border:0;visibility:visible';
    frame.srcdoc = '<!DOCTYPE html><html><head><meta http-equiv="Content-Security-Policy" content="default-src \'none\'; style-src \'unsafe-inline\'"></head><body></body></html>';
    const ready = new Promise(r => { frame.onload = r; });
    document.body.appendChild(frame);
    try {
      await ready;
      if (!frame.contentDocument) throw new Error('this needs the web page of a real reader, as the emulator isolates plugins');
      const lines = [];
      for (const [i, name] of book.spine.entries()) {
        onProgress(i + 1, book.spine.length);
        const page = parsePage(await book.text(name)), css = await pageCss(book, name, page);
        const found = readLines(frame, page, css, book.toc.get(name) || new Map());
        if (found.length) found[0].file = true;
        for (const l of found) { delete l.block; lines.push(l); }
      }
      return lines;
    } finally {
      frame.remove();
    }
  }

  // ---- poems --------------------------------------------------------------------------

  const quartile = (list) => [...list].sort((a, b) => a - b)[Math.floor(list.length / 4)];
  // Whether a line stands further below the last one than lines usually do. Not in
  // proportion: a book can have a wide space between all lines and little more above a stanza.
  const isWide = (l, normal) => l.gap > normal + l.size * 0.35;
  const isNumber = (s) => /^(?:[IVXLC]+|\d{1,3})\.?$/.test(s);
  const isCaps = (s) => /\p{Lu}.*\p{Lu}.*\p{Lu}/u.test(s) && !/\p{Ll}/u.test(s);
  const SMALL = /^(?:a|an|and|as|at|but|by|for|from|in|into|nor|of|on|or|the|to|with)$/;
  // THE LONELY HOUSE to The Lonely House
  const uncap = (s) => s.toLowerCase().replace(/[\p{L}\p{N}'\u2019]+/gu, (w, at, whole) =>
    (/^(?:x{0,3}(?:ix|iv|v?i{0,3}))$/.test(w) ? w.toUpperCase() : at && SMALL.test(w) && !/[:.] $/.test(whole.slice(0, at)) ? w : w[0].toUpperCase() + w.slice(1)));
  const same = (a, b) => a.toLowerCase().replace(/[^\p{L}\p{N}]/gu, '') === b.toLowerCase().replace(/[^\p{L}\p{N}]/gu, '');
  const NOT_POEMS = /^(?:(?:table of )?contents|index\b.*|copyright.*|about the .*|(?:author.s |editor.s |translator.s )?(?:introduction|preface|foreword|afterword|notes?)|acknowledge?ments?|bibliography|title page|cover|imprint|colophon|uncopyright|dedication|also by .*|transcriber.*|(?:index|list) of .*|(?:notes?|introduction) (?:on|to) .*|footnotes|advertisement|publisher.*|(?:the full )?project gutenberg.*|e-?text .*)\W*$/i;

  // How a book is divided: 'auto', or by one kind of mark only.
  const MODES = { auto: 'Best guess', toc: 'Table of contents', titles: 'Titles on the page', files: 'Pages' };

  function split(lines, mode = 'auto') {
    if (!lines.length) return [];
    const sizes = new Map();
    for (const l of lines) sizes.set(l.size, (sizes.get(l.size) || 0) + l.text.length);
    const body = [...sizes].sort((a, b) => b[1] - a[1])[0][0];
    const boldBody = lines.filter(l => l.bold).length > lines.length / 2;
    const normal = quartile(lines.filter(l => l.gap !== null).map(l => l.gap)) || body;
    const hasToc = lines.some(l => l.toc);

    // Numbers standing alone head the poems in some books (Dickinson, Housman) and
    // the stanzas or sections of a poem in others. In the first kind nearly every
    // line comes after such a number.
    let under = false, numberedLines = 0;
    lines.forEach((l, i) => {
      if (isNumber(l.text)) under = true;
      else if (l.toc || (l.heading && !isNumber(lines[i - 1]?.text || ''))) under = false;
      if (under) numberedLines++;
    });
    const numbered = numberedLines > lines.length * 0.6;

    const poems = [];
    let poem;
    const start = () => poems.push(poem = { titles: [], lines: [] });
    start();
    lines.forEach((l, i) => {
      const next = lines[i + 1];
      const alone = !next || next.gap === null || isWide(next, normal) || !!next.heading;
      const short = l.text.length < 90;
      const mark = l.hr || l.pageBreak || l.file;
      const title = short && !l.link && (!!l.heading || l.size >= body * 1.15 || (l.named && alone) || (l.bold && !boldBody && alone) ||
        (l.toc && same(l.toc, l.text) && alone) || (isCaps(l.text) && alone && (l.gap === null || isWide(l, normal))) ||
        (isNumber(l.text) && alone && (mark || mode === 'titles' || numbered)));
      // a number below a poem's own title is a section of it, not the next poem
      const above = poem.titles[0];
      const section = mode !== 'titles' && isNumber(l.text) && !l.toc && !numbered && above && !isNumber(above.text) &&
        (!l.heading || l.heading !== above.heading);
      const begins = {
        auto: l.toc || l.hr || l.pageBreak || (l.file && !hasToc) || (title && !section),
        toc: l.toc, titles: title, files: l.file || l.pageBreak,
      }[mode];
      if (begins && (poem.lines.length || (l.toc && mode !== 'titles' && poem.titles.length))) start();
      if (begins && l.toc) poem.toc = l.toc;
      if (title && !section && !poem.lines.length) poem.titles.push(l);
      else poem.lines.push(section ? { ...l, section } : l);
    });
    let whole = '';   // the title above "Part I", "Part II"
    const found = [];
    for (const p of poems) {
      if (!p.lines.length) { whole = nameOf(p); continue; }
      const done = finish(p, normal);
      if (/^(?:part|book|canto|section|chapter)\s+\w+$/i.test(done.title)) { if (whole) done.title = `${whole}: ${done.title}`; }
      else whole = '';
      found.push(done);
    }
    return found;
  }

  const bare = (s) => s.replace(/(?<=\p{L})\.$/u, '');
  function nameOf({ titles, toc }) {
    // a number, and the heading of the part above it, only matter without a title
    const names = titles.map(t => t.text), lastNumber = names.findLastIndex(isNumber);
    let title = names.slice(lastNumber + 1).map(t => bare(t)).join(': ') || names[lastNumber] || '';
    if (toc && (!title || isCaps(title)) && !isNumber(toc) && !isNumber(title)) title = bare(toc);
    return isCaps(title) && !isNumber(title) ? uncap(title) : title;
  }

  function finish({ titles, lines, toc }, bookNormal) {
    const gaps = lines.slice(1).map(l => l.gap).filter(g => g !== null);
    const normal = gaps.length >= 4 ? Math.max(quartile(gaps), bookNormal * 0.8) : bookNormal;
    // In a paragraph of several lines a first-line indent is the book's habit,
    // not the poem's. In a paragraph per line it is how the poem is indented.
    const stanzaBlocks = lines.filter(l => l.shared).length > lines.length / 2;
    const left = lines.map((l) => (l.x === null ? null
      : l.x - (stanzaBlocks && l.first ? l.textIndent : 0)));
    const edge = Math.min(...left.filter(x => x !== null));
    const mostlyItalic = lines.filter(l => l.italic).length > lines.length / 2;
    const out = [];
    lines.forEach((l, i) => {
      const before = lines[i - 1];
      const stanza = i && (l.gap === null ? /[.!?\u2026]["'\u201d\u2019)]*$/.test(before.text) : isWide(l, normal));
      if (stanza || (i && (l.section || before.section))) out.push('');
      const indent = left[i] === null ? 0 : Math.round((left[i] - edge) / (l.size * 0.25));
      out.push(' '.repeat(Math.min(indent, 40)) + (mostlyItalic ? l.text : l.marked));
    });

    let title = nameOf({ titles, toc });
    const opening = lines[0].text.replace(/[\s,;:.\u2014-]+$/, '');
    if (!title) title = opening;
    else if (isNumber(title)) title = `${title.replace(/\.$/, '')}. ${opening}`;
    if (title.length > 90) title = title.slice(0, 88).replace(/\s+\S*$/, '') + '\u2026';

    const letters = lines.reduce((n, l) => n + l.text.length, 0);
    const prose = letters / lines.length > 85 || lines.some(l => l.text.length > 300);
    const links = lines.filter(l => l.link).length > lines.length / 2;
    const likely = !prose && !links && lines.length > 1 && !NOT_POEMS.test(title) && !/\bISBN\b|\u00a9|all rights reserved/i.test(lines.map(l => l.text).join(' '));
    return { title, lines: out, count: lines.length, likely };
  }

  // The poems of an EPUB (an ArrayBuffer). split(mode) divides it again.
  async function readEpub(buffer, onProgress) {
    const book = await openBook(buffer), lines = await layOut(book, onProgress);
    return { title: book.title, author: book.author, split: (mode) => split(lines, mode).map(p => ({ ...p, author: book.author })) };
  }

  root.PoetryImport = { readEpub, unzip, MODES };
})(self);
