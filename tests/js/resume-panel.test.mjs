import test from 'node:test';
import assert from 'node:assert/strict';
import { AWAY_MS, agoText, awaySince, projectsOf, resumeMessage, stateOf } from '../../ui/resume-panel.js';
import { createT } from '../../ui/i18n.js';

const en = createT('en'), fr = createT('fr');
const R = (session, folder, atMs, o = {}) => ({ session, folder, project: folder, name: folder.split('\\').pop(), atMs, changedMs: atMs, files: ['a.rs'], more: 0, test: null, build: null, verdict: null, partial: false, ...o });
const V = (state, reasons = [], o = {}) => ({ state, reasons, files: 1, docs: 0, test: null, build: null, lint: null, partial: false, ...o });

test('sessions are grouped by project, latest first', () => {
  const got = projectsOf([
    R('a', 'C:\\P\\web', 10, { files: ['a.rs'] }),
    R('codex:b', 'c:/p/web/', 30, { project: 'c:/p/web/', files: ['b.rs', 'a.rs'], more: 4 }),
    R('c', 'C:\\P\\api', 20),
  ]);
  assert.deepEqual(got.map((p) => p.atMs), [30, 20]);
  assert.deepEqual(got[0].sessions.map((r) => r.session), ['codex:b', 'a']);
  assert.deepEqual(got[0].agents, ['Codex', 'Claude']);
  assert.deepEqual(got[0].files, ['b.rs', 'a.rs']);
  assert.equal(got[0].more, 4);
  assert.deepEqual(projectsOf(null), []);
});

test('what is left is said honestly, with or without a verdict', () => {
  const todo = stateOf(R('a', 'x', 1, { verdict: V('toCheck', [{ kind: 'testsNotSeen', count: 0, files: [], kinds: [] }], { build: 'ok' }) }), en);
  assert.equal(todo.state, 'toCheck');
  assert.equal(todo.left.length, 1);
  assert.equal(stateOf(R('a', 'x', 1, { verdict: V('checked') }), en).left.length, 0);
  const cut = stateOf(R('a', 'x', 1, { test: 'ok' }), en);
  assert.equal(cut.state, 'notVerified');
  assert.deepEqual(cut.left, [en('resume.notChecked')]);
  assert.deepEqual(cut.checks, [en('verdict.test.ok')]);
  const docs = stateOf(R('a', 'x', 1, { changedMs: 0, files: ['README.md'] }), en);
  assert.equal(docs.state, 'none');
  assert.equal(docs.left.length, 0);
});

test('time ago, in both languages', () => {
  assert.equal(agoText(20_000, en), 'Just now');
  assert.equal(agoText(-5, en), 'Just now');
  assert.equal(agoText(60_000, en), '1 minute ago');
  assert.equal(agoText(5 * 3_600_000, en), '5 hours ago');
  assert.equal(agoText(47 * 3_600_000, fr), 'Il y a 47 heures');
  assert.equal(agoText(48 * 3_600_000, fr), 'Il y a 2 jours');
});

test('the message to resume: facts, then "check yourself", for any AI', () => {
  const [p] = projectsOf([R('codex:x', 'C:\\P\\api', 0, { files: Array.from({ length: 12 }, (_, i) => `f${i}.py`), more: 3, verdict: V('notVerified', [{ kind: 'testsNotSeen', count: 0, files: [], kinds: [] }]) })]);
  const msg = resumeMessage(p, en, 'en');
  for (const part of ['C:\\P\\api', 'with Codex', 'f7.py', 'and 7 more', 'Check these facts yourself', 'does not know the goal']) assert.ok(msg.includes(part), part);
  assert.ok(!msg.includes('f8.py'));
  assert.ok(resumeMessage(p, fr, 'fr').includes('Vérifie d’abord'));
});

test('the line shows only after a long absence, until dismissed', () => {
  const list = [R('a', 'x', 1_000), R('b', 'y', 2_000)];
  assert.equal(awaySince(list, 2_000 + AWAY_MS - 1, 0), null);
  assert.deepEqual(awaySince(list, 2_000 + AWAY_MS, 0), { atMs: 2_000, ms: AWAY_MS });
  assert.equal(awaySince(list, 2_000 + AWAY_MS, 2_000), null);
  assert.equal(awaySince([], 1e12, 0), null);
});
