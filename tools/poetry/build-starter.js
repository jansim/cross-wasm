#!/usr/bin/env node
// Builds plugins/poetry/starter.epub from starter.json.
'use strict';
const fs = require('fs'), path = require('path');
const dir = path.join(__dirname, '../../plugins/poetry');
const { buildEpub } = require(path.join(dir, 'epub.js'));
const book = JSON.parse(fs.readFileSync(path.join(__dirname, 'starter.json'), 'utf8'));
// a fixed date, so the file only changes with the poems or the typesetting
fs.writeFileSync(path.join(dir, 'starter.epub'), buildEpub({ ...book, modified: new Date('2026-01-01T00:00:00Z') }));
