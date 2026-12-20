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
  const next = [S({ id: 'a', state: 'wait', detail: 'Bash' }), S({ id: 'b', state: 'wait' })];
  assert.equal(notifyWaiting(prev, next, { notifyOnWait: true }, { Notification: N, focused: false }), 1);
  assert.equal(N.shown[0].title, 'X is waiting for you');
  assert.equal(N.shown[0].opts.body, 'Bash');
  assert.equal(notifyWaiting(prev, next, { notifyOnWait: false }, { Notification: N, focused: false }), 0, 'setting off');
  assert.equal(notifyWaiting(prev, next, { notifyOnWait: true }, { Notification: N, focused: true }), 0, 'window focused');
  assert.equal(notifyWaiting(null, next, { notifyOnWait: true }, { Notification: N, focused: false }), 0, 'first snapshot');
  assert.equal(notifyWaiting(prev, next, { notifyOnWait: true }, { Notification: fakeNotif('denied'), focused: false }), 0, 'permission refused');
  assert.equal(notifyWaiting(prev, next, { notifyOnWait: true }, { Notification: null, focused: false }), 0, 'no API');
});

test('ensureNotifyPermission asks only from the default state', async () => {
  assert.equal(await ensureNotifyPermission({ Notification: fakeNotif('default') }), 'granted');
  assert.equal(await ensureNotifyPermission({ Notification: fakeNotif('denied') }), 'denied');
  assert.equal(await ensureNotifyPermission({ Notification: null }), 'denied');
});
