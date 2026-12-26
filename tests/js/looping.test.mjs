import test from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import { loopModel, stopMessage, dismiss } from '../../ui/looping.js';
import { createT } from '../../ui/i18n.js';
import { cornerModel } from '../../ui/faces/corner.js';

const A = (o) => ({ kind: 'failing', count: 3, command: 'test', file: null, between: [], changed: 0, turn: 1000, ...o });
const S = (looping, id = 'a1') => ({ id, folder: 'D:\\x', looping });

test('no alert, nothing shown; an unknown kind neither', () => {
  for (const s of [null, {}, S(null), S(A({ kind: 'constructor' }))]) {
    assert.equal(loopModel(s), null);
    assert.equal(stopMessage(s), '');
  }
});

test('a failing command says what failed and what changed in between', () => {
  const m = loopModel(S(A({ between: ['a.rs', 'b.rs'], changed: 7 })));
  assert.equal(m.sum, 'The same test command failed 3 times and has not passed since.');
  assert.deepEqual(m.facts, ['Files changed between the tries: a.rs, b.rs and 5 more']);
  assert.deepEqual(loopModel(S(A({}))).facts, ['No file changed between the tries.']);
});

test('a silent AI is never said to fail', () => {
  const s = S(A({ kind: 'repeating', count: 6, command: 'other' }), 'codex:a');
  for (const [lang, word] of [['en', /fail|pass/i], ['fr', /échou|réussi/i]]) {
    const m = loopModel(s, createT(lang));
    for (const x of [m.sum, m.note, ...m.facts]) assert.doesNotMatch(x, word);
  }
});

test('every kind has words in both languages, never a raw key, and a message that carries the facts', () => {
  const all = [...['test', 'build', 'lint', 'install', 'push', 'other'].map((command) => A({ command })),
    A({ kind: 'repeating' }), A({ kind: 'churn', command: null, file: 'a.js', count: 5 })];
  for (const lang of ['en', 'fr']) {
    const t = createT(lang);
    for (const a of all) {
      const m = loopModel(S(a), t);
      const message = stopMessage(S(a), t);
      for (const x of [m.title, m.sum, message]) assert.doesNotMatch(x, /looping\.|\{|undefined/);
      assert.ok(message.includes(m.sum) && m.facts.every((f) => message.includes(f)));
    }
  }
});

test('dismissed for this turn only, and only for this session', () => {
  const s = S(A({ turn: 5 }), 'gone');
  dismiss(s);
  assert.equal(loopModel(s), null);
  assert.ok(loopModel(S(A({ turn: 6 }), 'gone')));
  assert.ok(loopModel(S(A({ turn: 5 }), 'other')));
});

test('the corner keeps the alert, and every page loads its style', () => {
  assert.equal(cornerModel([S(A({}))], {})[0].looping.count, 3);
  for (const page of ['ui/index.html', 'ui/compact.html', 'ui-dev/full-dev.html', 'ui-dev/compact-dev.html']) {
    const url = new URL(`../../${page}`, import.meta.url);
    // The mock-up pages (ui-dev) are not part of the public copy.
    if (page.startsWith('ui-dev/') && !existsSync(url)) continue;
    assert.match(readFileSync(url, 'utf8'), /looping\.css/, page);
  }
});
