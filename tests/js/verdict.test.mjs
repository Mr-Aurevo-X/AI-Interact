import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { verdictModel, askMessage, testTools } from '../../ui/verdict.js';
import { createT, STRINGS } from '../../ui/i18n.js';
import { cornerModel } from '../../ui/faces/corner.js';

const V = (o) => ({ state: 'checked', reasons: [], files: 0, docs: 0, test: null, build: null, lint: null, partial: false, ...o });
const R = (kind, o = {}) => ({ kind, count: 0, files: [], kinds: [], ...o });
const S = (verdict, id = 'a1') => ({ id, folder: 'D:\\x', verdict });

test('no verdict, nothing shown; an unknown state neither', () => {
  for (const s of [null, {}, S(null), S(V({ state: 'allGood' })), S(V({ state: 'constructor' }))]) {
    assert.equal(verdictModel(s), null);
    assert.equal(askMessage(s), '');
  }
});

test('the three states: their own sign, the facts, a request only when something is left', () => {
  const ok = verdictModel(S(V({ files: 3, docs: 1, test: 'ok', build: 'ok' })));
  assert.deepEqual([ok.title, ok.sign, ok.ask], ['Checked', '✓', false]);
  assert.deepEqual(ok.facts, ['3 files changed for this request', '1 document or picture changed (no test needed)', 'Last tests: passed', 'Last build: succeeded']);
  const left = verdictModel(S(V({ state: 'toCheck', test: 'ok', reasons: [R('changedAfterTest', { count: 7, files: ['a.js', 'b.js'] })] })));
  assert.deepEqual([left.title, left.sign, left.ask], ['To check', '!', true]);
  assert.deepEqual(left.reasons, ['7 files changed after the last tests that passed: a.js, b.js and 5 more']);
  const none = verdictModel(S(V({ state: 'notVerified', files: 1, reasons: [R('testsNotSeen')] })));
  assert.deepEqual([none.title, none.sign, none.reasons], ['Not verified', '?', ['No test was seen in this session']]);
});

test('every reason has words in both languages, never a raw key', () => {
  const all = [
    ...['test', 'build', 'lint', 'install', 'push'].map((k) => R('failed', { count: 1, kinds: [k] })),
    R('failed', { count: 1, kinds: ['build', 'test'] }), R('changedAfterTest', { count: 1, files: ['a'] }), R('changedAfterBuild', { count: 1, files: ['a'] }),
    R('testsNotSeen'), R('testsUnknown'), R('helpersRunning', { count: 2 }),
  ];
  for (const lang of ['en', 'fr']) {
    const m = verdictModel(S(V({ state: 'toCheck', reasons: all, test: 'failed', build: 'failed', lint: 'ok', partial: true })), createT(lang));
    assert.equal(m.reasons.length, all.length);
    for (const x of [...m.reasons, ...m.facts, m.title, m.sum]) assert.doesNotMatch(x, /verdict\.|\{|undefined/);
  }
  assert.match(verdictModel(S(V({ state: 'toCheck', reasons: [all[5]] }))).reasons[0], /: build, tests$/);
  assert.deepEqual(verdictModel(S(V({ state: 'toCheck', reasons: [R('new one')] }))).reasons, []);
});

test('the reasons and states are the ones the program sends', () => {
  const rust = readFileSync(new URL('../../crates/memcore-core/src/facts.rs', import.meta.url), 'utf8');
  const js = readFileSync(new URL('../../ui/verdict.js', import.meta.url), 'utf8');
  const names = (e) => [...rust.match(new RegExp(`pub enum ${e} \\{([^}]*)\\}`))[1].matchAll(/^\s*([A-Z]\w+),/gm)].map((m) => m[1][0].toLowerCase() + m[1].slice(1));
  assert.equal(names('ReasonKind').length, 6);
  for (const k of names('ReasonKind')) assert.ok(js.includes(`case '${k}'`), k);
  assert.deepEqual(names('VerdictState'), ['checked', 'toCheck', 'notVerified']);
});

test('an AI that gives no results is said to be so, Claude is not', () => {
  const v = V({ state: 'notVerified', test: 'unknown', reasons: [R('testsUnknown')] });
  assert.equal(verdictModel(S(v, 'codex:a1')).reasons.length, 2);
  assert.equal(verdictModel(S(v)).reasons.length, 1);
});

test('nothing claims that all is well', () => {
  for (const lang of ['en', 'fr']) {
    for (const [k, x] of Object.entries(STRINGS[lang])) if (k.startsWith('verdict.')) assert.doesNotMatch(x, /all good|everything (is|works)|tout (est|va|marche|fonctionne)/i, k);
  }
});

test('the message lists every fact, for any AI', () => {
  const s = S(V({ state: 'toCheck', files: 2, test: 'failed', reasons: [R('failed', { count: 1, kinds: ['test'] })] }));
  for (const t of [createT('en'), createT('fr')]) {
    const m = verdictModel(s, t), text = askMessage(s, t);
    for (const x of [...m.facts, ...m.reasons]) assert.ok(text.includes(`- ${x}`), x);
    assert.doesNotMatch(text, /Claude|Codex|\{/);
  }
});

test('only a declared tool that runs tests on a folder gets a button', () => {
  const T = (o) => ({ id: 'x', name: 'x', command: 'x', args: [], scopes: ['project'], ...o });
  const yes = [T({ command: 'npm', args: ['test'] }), T({ command: 'C:\\tools\\cargo.exe', args: ['test', '--workspace'] }), T({ command: 'node', args: ['--test'] }),
    T({ command: 'python', args: ['-m', 'pytest'] }), T({ command: 'pytest' }), T({ name: 'My tests', command: 'C:\\x\\run.cmd' })];
  for (const d of yes) assert.equal(testTools([d]).length, 1, JSON.stringify(d));
  const no = [T({ command: 'gitleaks', args: ['dir'] }), T({ command: 'cargo', args: ['audit'] }), T({ command: 'npm', args: ['test'], scopes: ['files'] }), T({ name: 'contest', command: 'y' }), null];
  assert.deepEqual(testTools(no), []);
  assert.deepEqual(testTools(undefined), []);
  assert.equal(testTools([...yes]).length, 3, 'a few buttons at most');
});

test('the face carries its verdict', () => {
  const v = V({});
  const list = [{ id: 'a', folder: '', name: 'A', state: 'done', verdict: v }, { id: 'b', folder: '', name: 'B', state: 'idle' }];
  assert.deepEqual(cornerModel(list, { defaultFace: 'blob', faces: {} }).map((e) => e.verdict), [v, null]);
});
