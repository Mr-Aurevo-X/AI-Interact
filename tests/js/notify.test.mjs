import test from 'node:test';
import assert from 'node:assert/strict';
import { notifyWaiting, ensureNotifyPermission } from '../../ui/faces/notify.js';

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
