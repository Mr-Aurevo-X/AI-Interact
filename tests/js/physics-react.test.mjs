import test from 'node:test';
import assert from 'node:assert/strict';
import { createZones, zoneLight, reactUniforms, ZONES, ZONE_DIR } from '../../ui/engine/physics-react.js';
import { leapOf, loopPoint } from '../../ui/engine/physics-layout.js';

class Color { constructor(v) { this.v = v; } copy(o) { this.v = o.v; return this; } }
const THREE = { Color };
const make = () => { const U = reactUniforms(THREE); return { U, z: createZones(THREE, U) }; };
const run = (z, s) => { let busy = false; for (let t = 0; t < s; t += 1 / 60) busy = z.step(1 / 60); return busy; };

test('each kind of action has its own side, a memory starts from the centre', () => {
  assert.equal(new Set(ZONE_DIR.map(String)).size, ZONES.length);
  assert.deepEqual(ZONE_DIR[ZONES.indexOf('memory')], [0, 0]);
});
test('an action lights its zone only, then it goes out', () => {
  const { U, z } = make(); z.hit('write', new Color('orange')); z.step(1 / 60);
  assert.ok(U.uZ.value[1] > 0.9); assert.equal(U.uZ.value.filter((v) => v > 0).length, 1); assert.equal(U.uZC.value[1].v, 'orange');
  assert.equal(run(z, 6), false); assert.equal(Math.max(...U.uZ.value), 0);
});
test('thinking, nearly white, gets a hue; an unknown kind is harmless', () => {
  const { U, z } = make(); z.hit('think', new Color('white')); assert.notEqual(U.uZC.value[3].v, 'white');
  assert.doesNotThrow(() => z.hit('other', null));
});
test('a burst of actions gives at most one wave every 0.8 s: no flicker', () => {
  const { U, z } = make(); let waves = 0, last = 9;
  for (let i = 0; i < 240; i++) { z.hit('bash', new Color('violet')); if (U.uAge.value[2] < last) waves++; z.step(1 / 60); last = U.uAge.value[2]; }
  assert.ok(waves >= 4 && waves <= 5, String(waves));
});
test('zone light stays within 0..1', () => { for (const v of [-1, 0, 0.3, 1, 5]) assert.ok(zoneLight(v) >= 0 && zoneLight(v) <= 1); });
test('a project at work leaves its orbit and comes back', () => {
  assert.equal(leapOf(0, 0.2), 1); assert.ok(Math.abs(leapOf(0.9, 0.2) - 0.8) < 1e-9); assert.equal(leapOf(0.9, 0), 1);
});
test('a plucked string swings wider than a calm one', () => {
  const far = (kick) => Math.max(...Array.from({ length: 60 }, (_, i) => { const p = loopPoint(i / 60, 10, 3, 0, 0, kick); return Math.hypot(p.x, p.y, p.z); }));
  assert.ok(far(1) > far(0) * 1.3);
});
