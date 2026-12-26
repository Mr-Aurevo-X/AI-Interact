import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { createT, errorText, STRINGS } from '../../ui/i18n.js';
import { doubtFiles, resultText, sideText, sortFiles, splitPath, stateText, sureFiles } from '../../ui/undo-panel.js';

const f = (id, state, more = {}) => ({ id, path: `D:\\Work\\app\\${id}.txt`, state, why: null, doubt: null, ...more });

test('the session button takes only the files nobody else touched', () => {
  const files = [f('a', 'changed'), f('b', 'created'), f('c', 'deleted'), f('d', 'changed', { doubt: 'since' }), f('e', 'same'), f('f', 'back'), f('g', 'none', { why: 'secret' })];
  assert.deepEqual(sureFiles(files).map((x) => x.id), ['a', 'b', 'c']);
  assert.deepEqual(doubtFiles(files).map((x) => x.id), ['d']);
});

test('what can be put back comes first, in the order of the backend', () => {
  const files = [f('a', 'same'), f('b', 'none'), f('c', 'back'), f('d', 'changed'), f('e', 'created')];
  assert.deepEqual(sortFiles(files).map((x) => x.id), ['d', 'e', 'c', 'b', 'a']);
});

test('folders are written from the one of the session', () => {
  assert.deepEqual(splitPath('D:\\Work\\app\\src\\a.js', 'd:/work/app/'), { name: 'a.js', folder: 'src' });
  assert.deepEqual(splitPath('D:\\Work\\app\\a.js', 'D:\\Work\\app'), { name: 'a.js', folder: '' });
  assert.deepEqual(splitPath('D:\\Work\\app2\\a.js', 'D:\\Work\\app'), { name: 'a.js', folder: 'D:\\Work\\app2' });
});

test('sizes, states and results in both languages', () => {
  const en = createT('en'), fr = createT('fr');
  assert.equal(sideText({ bytes: 2048, lines: 1 }, en, 'en'), '1 line, 2 KB');
  assert.equal(sideText({ bytes: 2048, lines: 12 }, fr, 'fr'), '12 lignes, 2 Ko');
  assert.equal(sideText({ bytes: 2048, lines: null }, en, 'en'), '2 KB');
  assert.equal(sideText(null, en, 'en'), 'no file');
  assert.match(stateText(f('a', 'none', { why: 'secret' }), en), /passwords or keys/);
  assert.match(stateText(f('a', 'none', { why: 'brand new' }), en), /no copy was kept/);
  assert.equal(resultText([{ error: null }, { error: null }, { error: 'in_use' }], en), '2 files put back · 1 file not put back: see why below');
  assert.equal(resultText([{ error: 'in_use' }], en), '1 file not put back: see why below');
  assert.equal(errorText(fr, 'copies not deleted: x'), 'copies non supprimées : x');
});

test('every code of the backend has its words', () => {
  const rust = ['../../src-tauri/src/undo.rs', '../../crates/memcore-hook/src/backup.rs'].map((p) => readFileSync(new URL(p, import.meta.url), 'utf8'));
  const whys = /Why there is no copy: ([a-z_ |]+)/.exec(rust[1])[1].split('|').map((s) => s.trim());
  assert.equal(whys.length, 9);
  for (const w of whys) assert.ok(STRINGS.en[`undo.why.${w}`], w);
  const errors = /\/\/\/ (unknown \| [a-z_ |]+), or one of/.exec(rust[0])[1].split('|').map((s) => s.trim());
  for (const e of errors) assert.ok(STRINGS.en[`undo.err.${e}`], e);
  for (const s of ['changed', 'created', 'deleted', 'same', 'back', 'none']) assert.ok(STRINGS.en[`undo.st.${s}`], s);
  for (const d of ['since', 'between', 'unknown']) assert.ok(STRINGS.en[`undo.doubt.${d}`], d);
});

test('the page sends identifiers, never a path', () => {
  const src = readFileSync(new URL('../../ui/undo-panel.js', import.meta.url), 'utf8');
  for (const [, args] of src.matchAll(/invoke\('undo_[a-z_]+', (.*)\)/g)) assert.ok(!args.includes('path'), args);
});
