import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { STRINGS, LANGS, createT, errorText, normLang, normTheme, THEMES } from '../../ui/i18n.js';

test('English is the default and the fallback', () => {
  assert.equal(normLang(undefined), 'en');
  assert.equal(normLang('de'), 'en');
  assert.equal(normLang('fr'), 'fr');
  assert.deepEqual(LANGS, ['en', 'fr']);
  const t = createT('xx');
  assert.equal(t('mood.rest'), 'Resting');
});

test('every English key has a French translation and the other way round', () => {
  const en = Object.keys(STRINGS.en).sort();
  const fr = Object.keys(STRINGS.fr).sort();
  assert.deepEqual(fr, en);
  for (const k of en) {
    const vars = (s) => [...String(s).matchAll(/\{(\w+)\}/g)].map((m) => m[1]).sort();
    assert.deepEqual(vars(STRINGS.fr[k]), vars(STRINGS.en[k]), `placeholders of ${k}`);
  }
});

test('placeholders are filled, unknown keys come back as the key', () => {
  const t = createT('en');
  assert.equal(t('act.read', { x: 'body.js' }), 'Reads body.js');
  assert.equal(t('no.such.key'), 'no.such.key');
  assert.equal(t('act.read', {}), 'Reads {x}');
});

test('plural forms: English singular only for 1, French for 0 and 1', () => {
  const en = createT('en');
  assert.equal(en('recap.read', { n: 1 }), '1 file read');
  assert.equal(en('recap.read', { n: 0 }), '0 files read');
  assert.equal(en('recap.read', { n: 12 }), '12 files read');
  const fr = createT('fr');
  assert.equal(fr('recap.read', { n: 0 }), '0 fichier lu');
  assert.equal(fr('recap.read', { n: 1 }), '1 fichier lu');
  assert.equal(fr('recap.read', { n: 3 }), '3 fichiers lus');
});

test('theme names are checked', () => {
  assert.deepEqual(THEMES, ['neon', 'soft']);
  assert.equal(normTheme('soft'), 'soft');
  assert.equal(normTheme('pink'), 'neon');
  assert.equal(normTheme(null), 'neon');
});

test('refusals of the program are shown in the chosen language, other errors as they came', () => {
  const fr = createT('fr'), en = createT('en');
  assert.equal(errorText(fr, 'memory not found'), 'souvenir introuvable');
  assert.equal(errorText(fr, 'code folder refused (drive root, too large): D:\\. Pick a subfolder.'),
    "dossier de code refusé (un disque entier, c'est trop grand) : D:\\. Choisis un sous-dossier.");
  assert.equal(errorText(fr, new Error('settings not saved: Access denied')), 'réglages non enregistrés : Access denied');
  assert.equal(errorText(fr, 'something new'), 'something new');
  assert.equal(errorText(fr, 'code folder ignored (inside C:\\a): C:\\a\\b'), 'dossier de code ignoré (déjà compris dans C:\\a) : C:\\a\\b'.replace(' : ', ': '));
  for (const k of Object.keys(STRINGS.en).filter((x) => x.startsWith('no.'))) {
    const raw = STRINGS.en[k].replace('{x}', 'C:\\a');
    assert.equal(errorText(en, raw), raw, k);
    assert.equal(errorText(fr, raw), fr(k, { x: 'C:\\a' }), k);
  }
});

test('the refusals looked for are the ones the program really sends', () => {
  const dir = new URL('../../src-tauri/src/', import.meta.url);
  const rust = readdirSync(dir).filter((f) => f.endsWith('.rs')).map((f) => readFileSync(new URL(f, dir), 'utf8')).join('\n');
  for (const [k, text] of Object.entries(STRINGS.en)) {
    if (k.startsWith('no.')) for (const part of text.split('{x}')) assert.ok(rust.includes(part), `${k}: ${part}`);
  }
});

test('no message of the full window is written outside the string table', () => {
  const src = readFileSync(new URL('../../ui/full.js', import.meta.url), 'utf8');
  assert.deepEqual(src.match(/toast\((?:`|'|"|String)[^\n]*/g) ?? [], []);
  for (const [, key] of src.matchAll(/\bt\('((?:msg|ask)\.\w+)'/g)) assert.ok(STRINGS.en[key], key);
});
