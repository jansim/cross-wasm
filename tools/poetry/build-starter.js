#!/usr/bin/env node
// Builds plugins/poetry/starter.epub from starter.json, in a browser as the plugin
// does. Needs Playwright.
'use strict';
const fs = require('fs'), path = require('path'), { chromium } = require('playwright');
const dir = path.join(__dirname, '../../plugins/poetry');
const book = JSON.parse(fs.readFileSync(path.join(__dirname, 'starter.json'), 'utf8'));

(async () => {
  const browser = await chromium.launch(), page = await browser.newPage();
  for (const file of ['cover.js', 'epub.js']) await page.addScriptTag({ path: path.join(dir, file) });
  // a fixed date, so the file only changes with the poems, the typesetting or the fonts
  const bytes = await page.evaluate(b => [...PoetryEpub.buildEpub({ ...b, modified: new Date('2026-01-01T00:00:00Z') })], book);
  fs.writeFileSync(path.join(dir, 'starter.epub'), Buffer.from(bytes));
  await browser.close();
})();
