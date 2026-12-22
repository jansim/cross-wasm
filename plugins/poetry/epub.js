// Sets poems as an EPUB for CrossPoint's reader. Used by plugin.js in the
// browser and by tools/poetry/build-starter.js in Node.
(function (root) {
  'use strict';

  // What the reader does with verse, and so how a poem is marked up:
  // - Each line is a <p> of its own, so that a line too long for the screen
  //   continues further in (negative text-indent) and the poem's own indents are
  //   margins. The negative indent also turns off the reader's first-line indent.
  // - All but a stanza's last line end in <br/> inside the <p>. It adds no line
  //   there, but stops the reader's "extra paragraph spacing" between lines.
  // - A margin or padding is capped at 2em each, hence the split below.
  // - Each poem is its own file: it starts on a new page and is a chapter.
  // - The only thing a person can record while reading is a bookmark on a page. So
  //   each poem has a sheet of five small pages at the back of the book, one per
  //   number of stars, that the links below the poem open. A bookmark on one of
  //   them is the rating; a bookmark on the poem makes it a favorite. library.js
  //   reads both from the card.
  const MAX_INDENT = 12;   // spaces, of 0.25em each
  const HANG = 1;
  const indentCss = Array.from({ length: MAX_INDENT - 1 }, (_, i) => {
    const em = (i + 2) * 0.25, margin = Math.min(em, 2);
    return `p.i${i + 2} { margin-left: ${margin}em;${em > margin ? ` padding-left: ${HANG + em - margin}em;` : ''} }\n`;
  }).join('');
  const CSS = `h1 { text-align: left; font-size: 1.2em; margin: 0.5em 0 0.2em 0; }
p { text-align: left; margin: 0; padding-left: ${HANG}em; text-indent: -${HANG}em; }
p.poet { font-style: italic; margin-bottom: 0.6em; }
p.line { font-size: 0.88em; }
p.end { margin-bottom: 0.3em; }
p.part { font-variant: small-caps; margin: 0.3em 0 0.1em 0; }
h1.book { text-align: center; font-size: 1.6em; margin: 4em 0 1em 0; }
h1.poets { text-align: center; font-size: 1em; font-style: italic; margin: 0; }
p.rate { margin-top: 0.8em; font-size: 0.8em; }
h1.stars { margin-top: 3em; page-break-before: always; }
p.how { font-size: 0.88em; margin-top: 0.8em; padding-left: 0; text-indent: 0; }
${indentCss}`;

  const escapeXml = (s) => String(s)
    .replace(/[^\t\n\r\x20-\uFFFD\u{10000}-\u{10FFFF}]/gu, '')
    .replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');

  // Typewriter dashes to em dashes.
  const dashes = (s) => s.replace(/ ?(?<!-)--(?!-) ?/g, '\u2014');
  const tidy = (s) => dashes(String(s || '')).replace(/\s+/g, ' ').trim();

  // Lines (or text) to stanzas of {indent, text}: blank lines separate stanzas,
  // tabs count as 4 spaces, and an indent the whole poem shares is dropped.
  function stanzas(source) {
    const lines = (Array.isArray(source) ? source : String(source).split(/\r\n?|\n/))
      .map(l => String(l).replace(/\t/g, '    ').replace(/\u00a0/g, ' ').trimEnd());
    const shared = Math.min(...lines.filter(Boolean).map(l => l.search(/\S/)));
    const out = [];
    let open = null;
    for (const line of lines) {
      if (!line) { open = null; continue; }
      if (!open) out.push(open = []);
      const indent = line.search(/\S/) - shared;
      // a single space is a slip in the source, not an indent
      open.push({ indent: indent < 2 ? 0 : Math.min(indent, MAX_INDENT), text: dashes(line.trim()).replace(/ {2,}/g, ' ') });
    }
    return out;
  }

  // _emphasis_ as plain-text editions mark it.
  const inline = (text) => escapeXml(text).replace(/(^|[^\w])_([^_]+)_(?!\w)/g, '$1<i>$2</i>');
  const verseLine = (l, i, all) => {
    const last = i === all.length - 1;
    return `<p class="line${last ? ' end' : ''}${l.indent ? ' i' + l.indent : ''}">${inline(l.text)}${last ? '' : '<br/>'}</p>\n`;
  };
  const isPart = (l) => /^(?:[IVXLC]+|\d{1,3})\.?$/.test(l.text);

  function poemBody(poem) {
    let html = `<h1>${escapeXml(tidy(poem.title))}</h1>\n`;
    if (tidy(poem.author)) html += `<p class="poet">${escapeXml(tidy(poem.author))}</p>\n`;
    for (let s of stanzas(poem.lines)) {
      if (isPart(s[0])) {   // a section number, on its own or on top of its stanza
        html += `<p class="part">${escapeXml(s[0].text)}</p>\n`;
        s = s.slice(1);
      }
      if (s.length) html += `<div class="stanza">\n${s.map(verseLine).join('')}</div>\n`;
    }
    return html;
  }

  const page = (title, body) => `<?xml version="1.0" encoding="utf-8"?>
<!DOCTYPE html>
<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops">
<head><title>${escapeXml(title)}</title><link rel="stylesheet" type="text/css" href="style.css"/></head>
<body>
${body}</body>
</html>
`;

  // ---- zip (stored, no compression: books are small and need no library) ------

  const CRC = new Uint32Array(256).map((_, n) => {
    for (let k = 0; k < 8; k++) n = n & 1 ? 0xEDB88320 ^ (n >>> 1) : n >>> 1;
    return n;
  });
  function crc32(data) {
    let c = 0xFFFFFFFF;
    for (const b of data) c = CRC[(c ^ b) & 0xFF] ^ (c >>> 8);
    return (c ^ 0xFFFFFFFF) >>> 0;
  }

  function zip(files) {
    const enc = new TextEncoder(), local = [], central = [];
    let offset = 0, centralSize = 0;
    const record = (size, fields) => {   // fields: [offset, bytes, value]
      const b = new Uint8Array(size), v = new DataView(b.buffer);
      for (const [at, n, x] of fields) n === 4 ? v.setUint32(at, x, true) : v.setUint16(at, x, true);
      return b;
    };
    const DATE = 0x21;   // 1980-01-01, so the same poems give the same file
    for (const [name, text] of files) {
      const n = enc.encode(name), data = enc.encode(text), crc = crc32(data);
      const head = record(30, [[0, 4, 0x04034b50], [4, 2, 20], [6, 2, 0x800], [12, 2, DATE], [14, 4, crc],
        [18, 4, data.length], [22, 4, data.length], [26, 2, n.length]]);
      const entry = record(46, [[0, 4, 0x02014b50], [4, 2, 20], [6, 2, 20], [8, 2, 0x800], [14, 2, DATE], [16, 4, crc],
        [20, 4, data.length], [24, 4, data.length], [28, 2, n.length], [42, 4, offset]]);
      local.push(head, n, data);
      central.push(entry, n);
      offset += head.length + n.length + data.length;
      centralSize += entry.length + n.length;
    }
    const end = record(22, [[0, 4, 0x06054b50], [8, 2, files.length], [10, 2, files.length],
      [12, 4, centralSize], [16, 4, offset]]);
    const parts = [...local, ...central, end], out = new Uint8Array(offset + centralSize + end.length);
    let at = 0;
    for (const p of parts) { out.set(p, at); at += p.length; }
    return out;
  }

  // ---- the book ---------------------------------------------------------------

  const STARS = [1, 2, 3, 4, 5];
  const rateLinks = (n) => `<p class="rate">Rate: ${STARS.map(s => `<a href="rate${n}.xhtml#s${s}">\u00a0${s}\u00a0</a>`).join(' ')}</p>\n`;
  // The id is not on the heading: the reader would open the page before the break.
  const ratePages = (title) => STARS.map(s => `<h1 class="stars">${s} of 5 stars</h1>
<p class="how" id="s${s}"><i>${escapeXml(title)}</i></p>
<p class="how">Bookmark this page to give the poem ${s} star${s > 1 ? 's' : ''}. Back returns to the poem.</p>\n`).join('');

  // {title, poems: [{title, author, lines}]} to {bytes, docs}: an EPUB 3 (with an
  // NCX) and its spine, as [{file, size, poem, rates}] where poem and rates are
  // indexes of poems. lines is an array of lines or one string.
  function typeset({ title, poems, end = '', modified = new Date() }) {
    if (!poems.length) throw new Error('no poems');
    const name = tidy(title) || 'Poems';
    const poets = [...new Set(poems.map(p => tidy(p.author)).filter(Boolean))];
    const creator = poets.length === 1 ? poets[0] : 'Various poets';
    const chapters = poems.map((p, i) => ({ file: `poem${i + 1}.xhtml`, title: tidy(p.title) || 'Untitled', body: poemBody({ ...p, title: tidy(p.title) || 'Untitled' }) + rateLinks(i + 1), poem: i }));
    const docs = [];
    if (poems.length > 1) {   // a single poem opens on the poem itself
      const cover = `<h1 class="book">${escapeXml(name)}</h1>\n<h1 class="poets">${escapeXml(poets.length <= 4 ? poets.join(', ') : creator)}</h1>\n`;
      docs.push({ file: 'title.xhtml', title: name, body: cover });
    }
    docs.push(...chapters);
    if (end) docs.push({ file: 'end.xhtml', title: 'The end', body: `<h1>The end</h1>\n<p class="how">${escapeXml(end)}</p>\n` });
    // the rating pages come last, under one entry in the contents
    docs.push(...chapters.map((c, i) => ({ file: `rate${i + 1}.xhtml`, title: i ? '' : 'Ratings', body: ratePages(c.title), rates: i })));
    const listed = docs.filter(d => d.title);
    // identifies the content, so the same book keeps its reading position
    const id = 'poetry-' + crc32(new TextEncoder().encode(name + docs.map(d => d.body).join(''))).toString(16);
    const x = escapeXml;
    const opf = `<?xml version="1.0" encoding="utf-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id">
<metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
<dc:identifier id="id">${id}</dc:identifier>
<dc:title>${x(name)}</dc:title>
<dc:creator>${x(creator)}</dc:creator>
<dc:language>en</dc:language>
<meta property="dcterms:modified">${modified.toISOString().slice(0, 19)}Z</meta>
</metadata>
<manifest>
<item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
<item id="ncx" href="toc.ncx" media-type="application/x-dtbncx+xml"/>
<item id="css" href="style.css" media-type="text/css"/>
${docs.map((d, i) => `<item id="d${i}" href="${d.file}" media-type="application/xhtml+xml"/>`).join('\n')}
</manifest>
<spine toc="ncx">
${docs.map((_, i) => `<itemref idref="d${i}"/>`).join('\n')}
</spine>
</package>
`;
    const nav = page('Contents', `<nav epub:type="toc"><h1>Contents</h1><ol>\n${listed.map(d => `<li><a href="${d.file}">${x(d.title)}</a></li>`).join('\n')}\n</ol></nav>\n`);
    const ncx = `<?xml version="1.0" encoding="utf-8"?>
<ncx xmlns="http://www.daisy.org/z3986/2005/ncx/" version="2005-1">
<head><meta name="dtb:uid" content="${id}"/></head>
<docTitle><text>${x(name)}</text></docTitle>
<navMap>
${listed.map((d, i) => `<navPoint id="n${i}" playOrder="${i + 1}"><navLabel><text>${x(d.title)}</text></navLabel><content src="${d.file}"/></navPoint>`).join('\n')}
</navMap>
</ncx>
`;
    const files = docs.map(d => ['OEBPS/' + d.file, page(d.title || 'Rating', d.body)]);
    const bytes = zip([
      ['mimetype', 'application/epub+zip'],
      ['META-INF/container.xml', '<?xml version="1.0"?>\n<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>\n'],
      ['OEBPS/content.opf', opf],
      ['OEBPS/nav.xhtml', nav],
      ['OEBPS/toc.ncx', ncx],
      ['OEBPS/style.css', CSS],
      ...files,
    ]);
    const size = (text) => new TextEncoder().encode(text).length;
    return { bytes, docs: docs.map((d, i) => ({ file: d.file, size: size(files[i][1]), poem: d.poem, rates: d.rates })) };
  }
  const buildEpub = (book) => typeset(book).bytes;

  // A file name FAT and the reader accept, within its 100-byte limit.
  function fileName(title) {
    let s = tidy(title).replace(/[\\/:*?"<>|\x00-\x1f]+/g, ' ').replace(/\s+/g, ' ').replace(/^[. ]+|[. ]+$/g, '');
    while (new TextEncoder().encode(s).length > 90) s = [...s].slice(0, -1).join('').trimEnd();
    return (s.replace(/[. ]+$/, '') || 'Poems') + '.epub';
  }

  const api = { typeset, buildEpub, tidy, stanzas, poemBody, fileName };
  if (typeof module === 'object' && module.exports) module.exports = api;
  else root.PoetryEpub = api;
})(typeof self !== 'undefined' ? self : this);
