import test from 'node:test';
import assert from 'node:assert/strict';
import { STRINGS, LANGS, createT, normLang, normTheme, THEMES } from '../../ui/i18n.js';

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
