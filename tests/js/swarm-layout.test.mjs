import test from 'node:test';
import assert from 'node:assert/strict';
import {
  SWARM, hiveRadius, hiveSeats, orbitY, queenOffset, swarmHomes, streamPoint, compactCurve, streamPhase,
} from '../../ui/engine/swarm-layout.js';
import { BRAIN_C, brainInside } from '../../ui/engine/brain-layout.js';
import { rng, surfaceGrid } from '../../ui/engine/circuit-layout.js';

const dist = (a, b) => Math.hypot(a.x - b.x, a.y - b.y, a.z - b.z);

test('hive radius grows with the memory count, sub-linearly', () => {
  assert.ok(hiveRadius(1) > 5);
  assert.ok(hiveRadius(20) > hiveRadius(5));
  assert.ok(hiveRadius(80) < hiveRadius(20) * 2.2);
});

test('hive seats stay in the band around the brain and never overlap', () => {
  const counts = Array.from({ length: 28 }, (_, i) => (i * 7) % 23 + 1);
  const seats = hiveSeats(counts);
  assert.equal(seats.length, counts.length);
  for (const s of seats) {
    const d = dist(s, BRAIN_C);
    assert.ok(d > SWARM.shell * 0.7 && d < SWARM.shell * 1.15, `shell ${d}`);
    assert.ok(!brainInside(s.x, s.y, s.z), 'a hive sits outside the brain');
  }
  for (let i = 0; i < seats.length; i++) for (let j = i + 1; j < seats.length; j++) {
    assert.ok(dist(seats[i], seats[j]) > seats[i].r + seats[j].r + 6, `hives ${i} and ${j} overlap`);
  }
});

test('hive seats are deterministic and keep their index order', () => {
  const a = hiveSeats([3, 5, 8]), b = hiveSeats([3, 5, 8, 2]);
  for (let k = 0; k < 3; k++) { assert.equal(a[k].x, b[k].x); assert.equal(a[k].y, b[k].y); }
});

test('orbitY turns around the vertical axis through the brain centre', () => {
  const p = { x: BRAIN_C.x + 100, y: 10, z: BRAIN_C.z };
  const q = orbitY(p, Math.PI / 2);
  assert.ok(Math.abs(dist(q, { x: BRAIN_C.x, y: 10, z: BRAIN_C.z }) - 100) < 1e-9);
  assert.equal(q.y, 10);
  const back = orbitY(q, -Math.PI / 2);
  assert.ok(dist(back, p) < 1e-9);
});

test('queen offsets fill the hive without leaving it and without repeats', () => {
  const n = 22, r = hiveRadius(n), seen = new Set();
  for (let k = 0; k < n; k++) {
    const o = queenOffset(k, n, r), l = Math.hypot(o.x, o.y, o.z);
    assert.ok(l <= r + 1e-9 && l > r * 0.3);
    seen.add(`${o.x.toFixed(3)},${o.y.toFixed(3)},${o.z.toFixed(3)}`);
  }
  assert.equal(seen.size, n);
});

test('swarm homes lie in the brain volume, with a share near the surface', () => {
  const radiusAt = surfaceGrid(64, 32), n = 4000;
  const P = swarmHomes(rng(5), n, radiusAt, { shell: 0.4 });
  assert.equal(P.length, n * 3);
  let outside = 0, near = 0;
  for (let i = 0; i < n; i++) {
    const x = P[i * 3], y = P[i * 3 + 1], z = P[i * 3 + 2];
    if (!brainInside(x, y, z)) outside++;
    const d = { x: x - BRAIN_C.x, y: y - BRAIN_C.y, z: z - BRAIN_C.z }, l = Math.hypot(d.x, d.y, d.z) || 1;
    if (l > radiusAt(d.x / l, d.y / l, d.z / l) * 0.85) near++;
  }
  assert.ok(outside / n < 0.03, `outside ${outside}`);
  assert.ok(near / n > 0.3, `near ${near}`);
});

test('stream points start at the source, end at the target and bow outwards', () => {
  const a = { x: BRAIN_C.x, y: BRAIN_C.y + 40, z: BRAIN_C.z }, b = { x: BRAIN_C.x + 200, y: BRAIN_C.y - 30, z: BRAIN_C.z };
  assert.ok(dist(streamPoint(a, b, 0), a) < 1e-9);
  assert.ok(dist(streamPoint(a, b, 1), b) < 1e-9);
  const m = streamPoint(a, b, 0.5), mid = { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2, z: (a.z + b.z) / 2 };
  assert.ok(dist(m, BRAIN_C) > dist(mid, BRAIN_C), 'the arc bows away from the brain centre');
});

test('compaction: contract to a point, then bloom back, then rest', () => {
  assert.deepEqual(compactCurve(-1), { contract: 0, bloom: 0 });
  assert.ok(compactCurve(0.05).contract < 0.1);
  assert.ok(compactCurve(0.8).contract > 0.9);
  const b = compactCurve(1.4);
  assert.ok(b.bloom > 0.8 && b.contract < 0.6);
  const end = compactCurve(SWARM.compactLen + 0.01);
  assert.ok(end.contract === 0 && end.bloom < 0.01);
});

test('stream phase: out, hold at the target, back home, idle after', () => {
  const T = 1;
  assert.deepEqual(streamPhase(5, 10, T, 0), { go: 0, back: 0 });
  const mid = streamPhase(10.5, 10, T, 0);
  assert.ok(mid.go > 0.3 && mid.go < 0.7 && mid.back === 0);
  const hold = streamPhase(10 + T + SWARM.hold * 0.5, 10, T, 0);
  assert.equal(hold.go, 1); assert.equal(hold.back, 0);
  const after = streamPhase(10 + 10 * T, 10, T, 0);
  assert.equal(after.back, 1);
  // a staggered particle leaves later
  assert.ok(streamPhase(10.3, 10, T, 0.4).go < streamPhase(10.3, 10, T, 0).go);
});

test('grouped hive seats keep each folder group together and never overlap', async () => {
  const { groupedHiveSeats, groupAnchor, EMPTY_HIVE_R } = await import('../../ui/engine/swarm-layout.js');
  const keys = ['own', 'a', 'a', 'a', 'a', 'a', 'b', 'b', 'c', ...Array(12).fill('d'), 'e', 'e', ...Array(20).fill('f')];
  const entries = keys.map((group, i) => ({ group, r: i % 3 ? EMPTY_HIVE_R : hiveRadius((i * 5) % 17 + 1) }));
  const { seats, groups } = groupedHiveSeats(entries);
  assert.equal(seats.length, entries.length);
  assert.deepEqual(groups.map((G) => G.key), ['own', 'a', 'b', 'c', 'd', 'e', 'f']);
  for (const s of seats) assert.ok(!brainInside(s.x, s.y, s.z), 'a hive sits outside the brain');
  for (let i = 0; i < seats.length; i++) for (let j = i + 1; j < seats.length; j++) {
    assert.ok(dist(seats[i], seats[j]) > seats[i].r + seats[j].r, `hives ${i} and ${j} overlap`);
  }
  // going round the brain, each group is one contiguous run of hives
  const azOf = (s) => Math.atan2(s.x - BRAIN_C.x, (s.z - BRAIN_C.z) / SWARM.squashZ);
  const ring = seats.map((s, i) => ({ a: azOf(s), key: keys[i] })).sort((p, q) => p.a - q.a).map((o) => o.key);
  const runs = ring.filter((k, i) => k !== ring[(i + ring.length - 1) % ring.length]);
  assert.equal(runs.length, groups.length, `runs ${runs.join(',')}`);
  const A = groupAnchor(groups[1]);
  assert.ok(A.y > Math.min(...groups[1].members.map((m) => seats[m].y)), 'the group name sits above its hives');
});
