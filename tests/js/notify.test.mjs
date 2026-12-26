import test from 'node:test';
import assert from 'node:assert/strict';
import { notifyWaiting, notifyContext, ensureNotifyPermission } from '../../ui/faces/notify.js';

const S = (o) => ({ id: 'a', name: 'X', state: 'think', detail: '', ...o });
function fakeNotif(permission = 'granted') {
  const shown = [];
  const N = function (title, opts) { shown.push({ title, opts }); };
  N.permission = permission; N.shown = shown;
  N.requestPermission = async () => { N.permission = 'granted'; return 'granted'; };
  return N;
}

test('notifies once per session that starts waiting, only when unfocused and enabled', () => {
  const N = fakeNotif();
  const prev = [S({ id: 'a' }), S({ id: 'b', state: 'wait' })];
  const next = [S({ id: 'a', state: 'wait', detail: 'Bash' }), S({ id: 'b', name: 'Y', state: 'wait' })];
  assert.equal(notifyWaiting(prev, next, { notifyOnWait: true }, { Notification: N, focused: false }), 1);
  assert.equal(N.shown[0].title, 'Claude · X is waiting for you');
  assert.equal(N.shown[0].opts.body, 'Bash');
  assert.equal(notifyWaiting(prev, next, { notifyOnWait: false }, { Notification: N, focused: false }), 0, 'setting off');
  assert.equal(notifyWaiting(prev, next, { notifyOnWait: true }, { Notification: N, focused: true }), 0, 'window focused');
  assert.equal(notifyWaiting(null, next, { notifyOnWait: true }, { Notification: N, focused: false }), 0, 'first snapshot');
  assert.equal(notifyWaiting(prev, next, { notifyOnWait: true }, { Notification: fakeNotif('denied'), focused: false }), 0, 'permission refused');
  assert.equal(notifyWaiting(prev, next, { notifyOnWait: true }, { Notification: null, focused: false }), 0, 'no API');
});

test('a Codex session is named as such, never as Claude; one tag per session', () => {
  const N = fakeNotif();
  const next = [S({ id: 'codex:s1', state: 'wait' }), S({ id: 's1', name: 'Y', state: 'wait' })];
  assert.equal(notifyWaiting([], next, { notifyOnWait: true }, { Notification: N, focused: false }), 2);
  assert.equal(N.shown[0].title, 'Codex · X is waiting for you');
  assert.equal(N.shown[0].opts.body, 'Codex needs an answer or a permission.');
  assert.doesNotMatch(JSON.stringify(N.shown[0]), /Claude/);
  assert.equal(N.shown[1].opts.body, 'Claude needs an answer or a permission.');
  assert.notEqual(N.shown[0].opts.tag, N.shown[1].opts.tag);
});

test('ensureNotifyPermission asks only from the default state', async () => {
  assert.equal(await ensureNotifyPermission({ Notification: fakeNotif('default') }), 'granted');
  assert.equal(await ensureNotifyPermission({ Notification: fakeNotif('denied') }), 'denied');
  assert.equal(await ensureNotifyPermission({ Notification: null }), 'denied');
});

test('context: told once at 80 %, once at 90 %, again after a compaction; the first reading is only noted', () => {
  const N = fakeNotif(), seen = new Map(), list = [S({ id: 'a' }), S({ id: 'b', name: 'Y' })];
  const go = (session, pct, over = {}) => notifyContext(seen, { session, tokens: pct * 1000, limit: 100000 }, list, over.settings ?? { notifyOnContext: true }, { Notification: N, focused: over.focused ?? false });
  assert.equal(go('b', 85), false, 'first reading');
  assert.equal(go('a', 50), false);
  assert.equal(go('a', 81), true);
  assert.equal(go('a', 84), false, 'already told');
  assert.equal(go('a', 91), true);
  assert.equal(go('a', 85), false, 'going down');
  assert.equal(go('a', 20), false);
  assert.equal(go('a', 82), true, 'after a compaction');
  assert.equal(N.shown[0].title, 'Claude · X: context 81 % full');
  assert.equal(N.shown.length, 3);
  assert.equal(go('b', 92, { settings: {} }), false, 'setting off');
  go('a', 10);
  assert.equal(go('a', 95, { focused: true }), false, 'window focused');
  assert.equal(go('gone', 10), false);
  assert.equal(go('gone', 95), false, 'unknown session');
  assert.equal(notifyContext(seen, { session: 'a', tokens: 5 }, list, { notifyOnContext: true }, { Notification: N, focused: false }), false, 'no known limit');
});
