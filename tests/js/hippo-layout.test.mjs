import test from 'node:test';
import assert from 'node:assert/strict';
import { hippoPoints, fornixPoints, hippoRadius, memoryRuns, beadSlot, BEAD_U0, BEAD_U1 } from '../../ui/engine/hippo-layout.js';
import { brainInside, BRAIN_HUB } from '../../ui/engine/brain-layout.js';

const finite = (p) => Number.isFinite(p.x) && Number.isFinite(p.y) && Number.isFinite(p.z);

test('hippocampus: two mirrored seahorses deep in the medial temporal lobes', () => {
  const L = hippoPoints(-1), R = hippoPoints(1);
  assert.ok(L.length >= 6);
  assert.equal(L.length, R.length);
  L.forEach((p, i) => {
    assert.ok(finite(p));
    assert.ok(Math.abs(p.x + R[i].x) < 1e-9 && p.y === R[i].y && p.z === R[i].z, 'mirror image');
    assert.ok(p.x < 0 && Math.abs(p.x) >= 16 && Math.abs(p.x) <= 40, `medial, not on the surface (x=${p.x})`);
    assert.ok(brainInside(p.x, p.y, p.z), `inside the brain ${JSON.stringify(p)}`);
  });
  const head = L[0], tail = L[L.length - 1];
  assert.ok(head.z > 30 && head.y < 15, 'head: front and low');
  assert.ok(tail.z < -25 && tail.y > 30, 'tail: back and high');
});

test('fornix: starts at the tail, arches over and joins the hub', () => {
  for (const s of [-1, 1]) {
    const H = hippoPoints(s), F = fornixPoints(s);
    assert.deepEqual(F[0], H[H.length - 1]);
    const end = F[F.length - 1];
    assert.ok(Math.hypot(end.x - BRAIN_HUB.x, end.y - BRAIN_HUB.y, end.z - BRAIN_HUB.z) < 10, 'ends at the hub');
    assert.ok(Math.max(...F.map((p) => p.y)) > end.y, 'arches above the hub');
    for (const p of F) assert.ok(finite(p) && Math.sign(p.x) === s);
  }
});

test('hippoRadius: positive, thick head, thin tail', () => {
  for (let u = 0; u <= 1.0001; u += 0.05) assert.ok(hippoRadius(u) > 0.5, `r(${u})`);
  assert.ok(hippoRadius(0.15) > hippoRadius(0.9) * 1.6);
  assert.ok(hippoRadius(0.15) > hippoRadius(0));
});

test('memoryRuns: one contiguous run per project, both sides, ordered, inside the bead range', () => {
  assert.deepEqual(memoryRuns([]), []);
  const one = memoryRuns([5]);
  assert.equal(one.length, 1);
  assert.ok(one[0].u0 >= BEAD_U0 && one[0].u1 <= BEAD_U1 && one[0].u1 > one[0].u0);
  const counts = [22, 18, 10, 7, 6, 5, 5, 4, 4, 4, 3, 3, 3, 3, 3, 3, 2, 2, 2, 2, 2, 2, 2, 2, 1, 1, 1, 1, 1, 0, 0];
  const runs = memoryRuns(counts);
  assert.equal(runs.length, counts.length);
  assert.deepEqual(runs, memoryRuns(counts), 'deterministic');
  assert.ok(runs.some((r) => r.side === -1) && runs.some((r) => r.side === 1), 'both sides used');
  for (const s of [-1, 1]) {
    const mine = runs.filter((r) => r.side === s);
    for (const r of mine) assert.ok(r.u0 >= BEAD_U0 - 1e-9 && r.u1 <= BEAD_U1 + 1e-9 && r.u1 > r.u0);
    for (let i = 1; i < mine.length; i++) assert.ok(mine[i].u0 >= mine[i - 1].u1 - 1e-9, 'runs do not overlap, in project order');
  }
  // the busiest project gets more room than an empty one
  assert.ok(runs[0].u1 - runs[0].u0 > (runs[30].u1 - runs[30].u0) * 3);
  // the two busiest projects start at the head, one per side
  assert.notEqual(runs[0].side, runs[1].side);
  assert.ok(Math.abs(runs[0].u0 - BEAD_U0) < 1e-9 && Math.abs(runs[1].u0 - BEAD_U0) < 1e-9);
});

test('memoryRuns: 40 projects still fit', () => {
  const runs = memoryRuns(Array.from({ length: 40 }, (_, i) => 40 - i));
  assert.equal(runs.length, 40);
  for (const r of runs) assert.ok(r.u1 - r.u0 > 0.005);
});

test('beadSlot: stable, distinct positions inside the run', () => {
  const run = { side: 1, u0: 0.2, u1: 0.4 };
  const seen = new Set();
  for (let s = 0; s < 40; s++) {
    const b = beadSlot(run, s);
    assert.ok(b.u > run.u0 && b.u < run.u1, `u ${b.u}`);
    assert.ok(Number.isFinite(b.ang));
    const key = `${b.u.toFixed(6)}:${(b.ang % (2 * Math.PI)).toFixed(4)}`;
    assert.ok(!seen.has(key), `slot ${s} repeated`);
    seen.add(key);
    assert.deepEqual(beadSlot(run, s), b);
  }
  assert.ok(Math.abs(beadSlot(run, 0).u - 0.3) < 1e-9, 'the first memory sits in the middle of the run');
});
