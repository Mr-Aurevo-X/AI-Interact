import test from 'node:test';
import assert from 'node:assert/strict';
import { waitLabel, ctxWarning, cardModel, newlyWaiting, badges, detailText, WARN_AT, CRIT_AT } from '../../ui/faces/control.js';
import { createT } from '../../ui/i18n.js';

const S = (o) => ({ id: 'a1b2c3d4', folder: 'D:\\Code\\X', name: 'X', state: 'idle', detail: '', subagents: 0, lastMs: 0, sinceMs: 0, ...o });

test('waitLabel: seconds, minutes, hours; nothing for a bad time', () => {
  assert.equal(waitLabel(1000, 13000), '12s');
  assert.equal(waitLabel(0, 60000), '1m');
  assert.equal(waitLabel(0, 65 * 60000), '1h 5m');
  assert.equal(waitLabel(5000, 1000), '0s');
  assert.equal(waitLabel(undefined, 1000), '');
  assert.equal(waitLabel(0, 0), '0s');
});

test('ctxWarning: only from an exact limit, warn then crit', () => {
  assert.equal(ctxWarning({ tokens: 100, limit: 200 }), null);
  assert.equal(ctxWarning({ tokens: 200 * WARN_AT, limit: 200 }).level, 'warn');
  assert.equal(ctxWarning({ tokens: 200 * CRIT_AT, limit: 200 }).level, 'crit');
  const w = ctxWarning({ tokens: 170000, limit: 200000 });
  assert.deepEqual([w.level, w.pct], ['warn', 85]);
  assert.match(w.text, /85 %/);
  assert.equal(ctxWarning({ tokens: 900000, limit: null }), null, 'uncertain limit: no warning');
  assert.equal(ctxWarning({ tokens: 5, limit: 0 }), null);
  assert.equal(ctxWarning(null), null);
  assert.equal(ctxWarning({ tokens: 400000, limit: 200000 }).pct, 100, 'capped');
});

test('cardModel: folder, activity, sub-agents, wait, context, id', () => {
  const m = cardModel(S({ state: 'wait', detail: 'Bash', subagents: 2, sinceMs: 1000 }), { tokens: 100000, limit: 200000 }, 61000);
  assert.equal(m.title, 'X');
  assert.equal(m.folder, 'D:\\Code\\X');
  assert.equal(m.canOpenFolder, true);
  assert.equal(m.activity, 'Bash');
  assert.equal(m.subagents, 2);
  assert.equal(m.waiting, '1m');
  assert.match(m.context, /50 %/);
  assert.equal(m.warning, null);
  assert.equal(m.sessionId, 'a1b2c3d4');
});

test('detailText: known words are translated, names are kept', () => {
  const fr = createT('fr');
  for (const d of ['Permission requested', 'Plan to approve', 'Wants to run a command', 'Wants to edit a file', 'Wants to edit lib.rs', 'Wants to use do_thing', 'Failed: Bash', 'API error', 'Command']) {
    assert.equal(detailText(d), d, 'English gives back the backend text');
    assert.notEqual(detailText(d, fr), d);
  }
  assert.equal(detailText('Wants to edit lib.rs', fr), 'Veut modifier lib.rs');
  assert.equal(detailText('main.rs', fr), 'main.rs');
  assert.equal(detailText('constructor', fr), 'constructor');
  assert.equal(detailText(undefined, fr), '');
});

test('cardModel: only a Claude session can be shown in the Claude app', () => {
  assert.equal(cardModel(S(), undefined, 0).canGo, true);
  assert.equal(cardModel(S({ id: 'codex:a1' }), undefined, 0).canGo, false);
});

test('cardModel: no folder, no context, not waiting', () => {
  const m = cardModel(S({ folder: '', state: 'run' }), undefined, 5000);
  assert.equal(m.canOpenFolder, false);
  assert.equal(m.waiting, null);
  assert.equal(m.context, null);
  assert.equal(m.activity, '');
  const u = cardModel(S(), { tokens: 211000, limit: null }, 0);
  assert.match(u.context, /211k/);
  assert.equal(u.warning, null);
});

test('newlyWaiting: only a transition into wait, never the first snapshot', () => {
  const a = S({ id: 'a', state: 'think' }), b = S({ id: 'b', state: 'wait' });
  assert.deepEqual(newlyWaiting(null, [a, b]), []);
  assert.deepEqual(newlyWaiting([a, b], [{ ...a, state: 'wait' }, b]).map((s) => s.id), ['a']);
  assert.deepEqual(newlyWaiting([a, b], [a, b]), []);
  assert.deepEqual(newlyWaiting([a], [a, { ...b }]).map((s) => s.id), ['b'], 'a session that appears already waiting');
});

test('badges: wait label and context warning per session id', () => {
  const m = badges([S({ id: 'a', state: 'wait', sinceMs: 0 }), S({ id: 'b', state: 'run' })], new Map([['b', { tokens: 170000, limit: 200000 }]]), 120000);
  assert.deepEqual(m.get('a'), { wait: '2m', ctx: null, issues: 0, clashes: 0 });
  assert.equal(m.get('b').wait, null);
  assert.equal(m.get('b').ctx.level, 'warn');
});

test('badges: tool issues per session id, none when absent or zero', () => {
  const m = badges([S({ id: 'a', state: 'run' }), S({ id: 'b', state: 'run' }), S({ id: 'c', state: 'run' })], null, 0, { a: 3, b: 0 });
  assert.equal(m.get('a').issues, 3);
  assert.equal(m.get('b').issues, 0);
  assert.equal(m.get('c').issues, 0);
  assert.equal(badges([S({ id: 'a', state: 'run' })], null, 0).get('a').issues, 0);
});

test('shared files: one sentence per file, a count on the tile, both languages', () => {
  const list = [S({ id: 'aaaa1111', clashes: [{ file: 'main.rs', with: ['bbbb2222', 'cccc3333'] }] }), S({ id: 'bbbb2222', name: 'Y' })];
  const names = new Map([['bbbb2222', 'Y']]);
  assert.deepEqual(cardModel(list[0], null, 0, undefined, names).clashes, ['main.rs was also edited by Y, cccc3333 less than 30 minutes ago. Check that nothing was overwritten.']);
  assert.match(cardModel(list[0], null, 0, createT('fr'), names).clashes[0], /^main\.rs a aussi été modifié par Y, cccc3333/);
  assert.deepEqual(cardModel(list[1], null, 0).clashes, [], 'an older backend sends no list');
  const b = badges(list, null, 0);
  assert.equal(b.get('aaaa1111').clashes, 1);
  assert.equal(b.get('bbbb2222').clashes, 0);
});
