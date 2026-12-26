import test from 'node:test';
import assert from 'node:assert/strict';
import { dangerModel, dangerAsk, newDangers, notifyDanger } from '../../ui/danger.js';
import { createT } from '../../ui/i18n.js';

const A = (o) => ({ kind: 'push', turn: 0, atMs: 1000, upto: 1, count: 1, files: [], state: 'done', ...o });
const S = (danger, id = 'a1') => ({ id, name: 'app', folder: 'D:\\x', danger });
const ALL = [
  A({ kind: 'wideDelete', count: 2, upto: 4, state: 'pending' }), A({ kind: 'delete', state: 'unknown' }),
  A({ kind: 'push', state: 'failed' }), A({ kind: 'outside', count: 7, upto: 9, files: ['a.js', 'b.js'] }),
  A({ kind: 'aiSettings', files: ['settings.json'] }),
];

test('nothing to say: no alert, an older backend, an unknown kind', () => {
  for (const s of [null, {}, S([]), S([A({ kind: 'meteor' })])]) {
    assert.equal(dangerModel(s), null);
    assert.equal(dangerAsk(s), '');
  }
});

test('what, how and when, without claiming more than is known', () => {
  const m = dangerModel(S(ALL), 121_000);
  assert.equal(m.upto, 9);
  assert.deepEqual(m.items[0], { kind: 'wideDelete', what: '2 commands that can delete many files at once', how: 'On its way: it may not have run yet', when: '2m ago' });
  assert.equal(m.items[1].how, 'It was started, how it went is not known');
  assert.equal(m.items[3].what, '7 files written outside the project folder: a.js, b.js and 5 more');
  assert.equal(m.items[3].how, 'Already written');
  assert.equal(m.items[4].what, '1 settings file of an AI changed: settings.json');
});

test('words in both languages, never a raw key', () => {
  for (const lang of ['en', 'fr']) {
    const t = createT(lang);
    const texts = [...dangerModel(S(ALL), 5000, t).items.flatMap((i) => [i.what, i.how, i.when]), dangerAsk(S(ALL), t), t('danger.note'), t('danger.title'), t('danger.mark')];
    for (const x of texts) assert.doesNotMatch(x, /danger\.|\{|undefined/);
  }
});

test('new alerts: not on the first snapshot, once per kind and turn', () => {
  const one = [S([A({})])];
  assert.deepEqual(newDangers(null, one), []);
  assert.deepEqual(newDangers(one, [S([A({ count: 3, upto: 8 })])]), []);
  assert.equal(newDangers([S([])], one).length, 1);
  assert.equal(newDangers(one, [S([A({}), A({ turn: 5, upto: 9 })])])[0].alert.turn, 5);
  assert.equal(newDangers(one, [S([A({ kind: 'outside' }), A({})])]).length, 1);
});

test('a notification only when they are switched on and no window has focus', () => {
  const shown = [];
  class Notif { static permission = 'granted'; constructor(title, o) { shown.push([title, o.body]); } }
  const run = (settings, focused = false) => notifyDanger([], [S([A({})])], settings, { Notification: Notif, focused });
  assert.equal(run({}), 0);
  assert.equal(run({ notifyOnWait: true }, true), 0);
  assert.equal(run({ notifyOnWait: true }), 1);
  assert.equal(run({ notifyOnContext: true }), 1);
  assert.deepEqual(shown[0], ['Careful: Claude · app', '1 command that sends something online']);
});
