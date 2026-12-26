import test from 'node:test';
import assert from 'node:assert/strict';
import { createPace, FPS, EASE_MS, SETTLE_MS } from '../../ui/engine/pace.js';

test('full effects: 60 fps at work, 15 at rest, and the scene never stops', () => {
  const p = createPace();
  assert.deepEqual(p.step(0, true), { fps: 60, motion: 1, still: false });
  assert.deepEqual(p.step(1000, false), { fps: 15, motion: 1, still: false });
  assert.deepEqual(p.step(1e9, false), { fps: 15, motion: 1, still: false });
  assert.equal(p.halo, 1);
});

test('reduced effects: 30 fps at work, then slower and slower, then still', () => {
  const p = createPace(true);
  assert.deepEqual(p.step(0, true), { fps: FPS.reducedActive, motion: 1, still: false });
  assert.equal(p.step(1000, false).motion, 1);
  let last = 1;
  for (let t = 1500; t < 1000 + EASE_MS; t += 500) { const s = p.step(t, false); assert.ok(s.motion < last && !s.still); last = s.motion; }
  assert.deepEqual(p.step(1000 + EASE_MS, false), { fps: 15, motion: 0, still: true });
  assert.ok(p.halo < 1);
});

test('an action brings everything back at once, and the rest starts over after it', () => {
  const p = createPace(true);
  p.step(0, false); assert.ok(p.step(EASE_MS, false).still);
  assert.equal(p.step(EASE_MS + 10, true).motion, 1);
  assert.equal(p.step(EASE_MS + 20, false).still, false);
});

test('new content on a still scene is drawn for a short while, without moving the scene', () => {
  const p = createPace(true), t = EASE_MS * 3;
  p.step(0, false); assert.ok(p.step(t, false).still);
  p.touch(t);
  assert.deepEqual(p.step(t + 10, false), { fps: 30, motion: 0, still: false });
  assert.ok(p.step(t + SETTLE_MS, false).still);
});

test('changing the choice: told once, and the scene slows down instead of stopping dead', () => {
  const p = createPace();
  p.step(0, false);
  assert.equal(p.set(true), true); assert.equal(p.set(true), false);
  assert.equal(p.step(1e6, false).still, false);
  p.set(false); assert.equal(p.step(2e6, false).still, false);
});
