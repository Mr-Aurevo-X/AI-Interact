import test from 'node:test';
import assert from 'node:assert/strict';
import { watchContext, RESTORE_WAIT_MS, RETRY_MS } from '../../ui/gl-recovery.js';
import { normNames } from '../../ui/settings-view.js';

function rig(over = {}) {
  const c = new EventTarget(), timers = [], log = { built: 0, fails: [] };
  const o = { live: true, result: () => true, ...over };
  watchContext(c, {
    isLive: () => o.live, rebuild: () => { log.built++; return o.result(); }, onFail: (e) => log.fails.push(e.message),
    setTimer: (fn, ms) => { timers.push({ fn, ms }); return timers.length; }, clearTimer: (id) => { if (timers[id - 1]) timers[id - 1].off = true; },
  });
  const fire = (n) => { const e = new Event(n, { cancelable: true }); c.dispatchEvent(e); return e; };
  const run = async () => { const x = timers.findLast((k) => !k.off && !k.ran); if (x) { x.ran = true; await x.fn(); } return x?.ms; };
  return { o, log, timers, fire, run };
}

test('a restored context builds the view again, once', async () => {
  const r = rig();
  assert.equal(r.fire('webglcontextlost').defaultPrevented, true);
  r.fire('webglcontextrestored');
  assert.equal(r.log.built, 1);
  r.fire('webglcontextlost'); r.fire('webglcontextrestored');
  await null; assert.equal(await r.run(), undefined, 'the fresh canvas has its own watch');
});

test('without a restored event, an attempt is made anyway', async () => {
  const r = rig(); r.fire('webglcontextlost');
  assert.equal(await r.run(), RESTORE_WAIT_MS);
  assert.equal(r.log.built, 1);
});

test('a context dropped on purpose rebuilds nothing', async () => {
  const r = rig({ live: false }); r.fire('webglcontextlost'); r.fire('webglcontextrestored');
  assert.equal(r.timers.length, 0);
  const late = rig(); late.fire('webglcontextlost'); late.o.live = false; await late.run();
  assert.equal(late.log.built, 0);
});

test('failed attempts go on, slower, and are told once', async () => {
  const r = rig({ result: () => { throw new Error('no gpu'); } }); r.fire('webglcontextlost');
  const waits = []; for (let i = 0; i < 6; i++) waits.push(await r.run());
  assert.deepEqual(waits, [RESTORE_WAIT_MS, ...RETRY_MS, RETRY_MS.at(-1)]);
  assert.deepEqual(r.log.fails, ['no gpu']);
  r.o.result = async () => true; await r.run();
  assert.equal(await r.run(), undefined);
});

test('names on the map: unknown values show everything', () => {
  assert.deepEqual(['all', 'projects', 'none', 'x', null].map(normNames), ['all', 'projects', 'none', 'all', 'all']);
});
