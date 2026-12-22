import test from 'node:test';
import assert from 'node:assert/strict';
import {
  isScratchSlug, constellationGroups, SCRATCH_LABEL, constellationCenter, constellationSpread, MAX_CONSTELLATIONS,
  starPosition, starIndex, constellationLinks, busPath, RING,
} from '../../ui/engine/cosmos-layout.js';
import { BRAIN_C, brainSurface } from '../../ui/engine/brain-layout.js';

const dist = (a, b) => Math.hypot(a.x - b.x, a.y - b.y, a.z - b.z);
const SCR = 'C--Users-demo-AppData-Local-Claude-Data-claude-x-scratch-workspaces-aaaa-bbbb-scratch-2026-12-19-1';

test('groups: one constellation per project folder, temporary session folders merged into one', () => {
  assert.ok(isScratchSlug(SCR) && isScratchSlug(SCR.toLowerCase()) && !isScratchSlug('D--Demo'));
  const projects = [
    { slug: 'D--Demo', label: 'Demo', count: 5 },
    { slug: SCR + 'a', label: 'scratch-a', count: 1 },
    { slug: 'D--Demo-Forge', label: 'Forge', count: 2 },
    { slug: SCR + 'b', label: 'scratch-b', count: 3 },
  ];
  const { groups, of } = constellationGroups(projects);
  assert.equal(groups.length, 3);
  assert.deepEqual(groups.map((g) => g.label), ['Demo', SCRATCH_LABEL, 'Forge']);
  const s = groups[1];
  assert.ok(s.scratch);
  assert.deepEqual(s.members, [1, 3]);
  assert.equal(s.count, 4);
  assert.equal(s.primary, 3, 'the member with the most memories opens the galaxy');
  assert.deepEqual(of[1], { group: 1, sub: 0, subs: 2 });
  assert.deepEqual(of[3], { group: 1, sub: 1, subs: 2 });
  assert.deepEqual(of[2], { group: 2, sub: 0, subs: 1 });
  assert.equal(constellationGroups([]).groups.length, 0);
});

test('centers: deterministic, outside the brain, clear of the context ring, well apart', () => {
  const C = Array.from({ length: MAX_CONSTELLATIONS }, (_, k) => constellationCenter(k));
  assert.deepEqual(constellationCenter(3), C[3]);
  for (const c of C) {
    const d = { x: c.x - BRAIN_C.x, y: c.y - BRAIN_C.y, z: c.z - BRAIN_C.z }, l = Math.hypot(d.x, d.y, d.z);
    const surf = brainSurface(d.x / l, d.y / l, d.z / l);
    assert.ok(l > surf + 110, `slot far from the brain surface (${l.toFixed(0)} vs ${surf.toFixed(0)})`);
    const flat = Math.hypot(c.x, c.z);
    assert.ok(!(Math.abs(c.y - RING.y) < 70 && Math.abs(flat - RING.r) < 80), 'not on the context ring');
  }
  let min = Infinity;
  for (let i = 0; i < C.length; i++) for (let j = i + 1; j < C.length; j++) min = Math.min(min, dist(C[i], C[j]));
  assert.ok(min > 95, `min distance ${min.toFixed(1)}`);
  // the biggest constellations (first slots) are the most apart
  let min8 = Infinity;
  for (let i = 0; i < 8; i++) for (let j = i + 1; j < 8; j++) min8 = Math.min(min8, dist(C[i], C[j]));
  assert.ok(min8 > 200, `first 8 min distance ${min8.toFixed(1)}`);
});

test('centers: close to the brain (short buses) and spread all around it for any count', () => {
  const C = Array.from({ length: MAX_CONSTELLATIONS }, (_, k) => constellationCenter(k));
  for (const c of C) assert.ok(Math.hypot(c.x - BRAIN_C.x, c.z - BRAIN_C.z) <= 365, 'no constellation far out');
  for (const n of [8, 16, 30, 48]) {
    const az = C.slice(0, n).map((c) => Math.atan2(c.z - BRAIN_C.z, c.x - BRAIN_C.x)).sort((a, b) => a - b);
    let gap = az[0] + Math.PI * 2 - az[az.length - 1];
    for (let i = 1; i < az.length; i++) gap = Math.max(gap, az[i] - az[i - 1]);
    assert.ok(gap < Math.PI * 2 / n * 3.2 + 0.2, `${n} constellations: widest empty sector ${(gap * 180 / Math.PI).toFixed(0)} deg`);
  }
});

test('spread grows with the memory count, slowly', () => {
  assert.ok(constellationSpread(1) < constellationSpread(4));
  assert.ok(constellationSpread(30) < 70);
  assert.ok(constellationSpread(0) > 10);
});

test('stars: stable per index, inside the spread, not on top of each other', () => {
  const c = constellationCenter(0), sp = constellationSpread(30);
  const P = Array.from({ length: 30 }, (_, i) => starPosition(c, sp, i));
  assert.deepEqual(starPosition(c, sp, 7), P[7]);
  for (const p of P) assert.ok(dist(p, c) <= sp * 1.05);
  let min = Infinity;
  for (let i = 0; i < P.length; i++) for (let j = i + 1; j < P.length; j++) min = Math.min(min, dist(P[i], P[j]));
  assert.ok(min > 3, `min star distance ${min.toFixed(2)}`);
  // merged constellation: interleaved, distinct indices for every (member, slot)
  const seen = new Set();
  for (let sub = 0; sub < 3; sub++) for (let slot = 0; slot < 10; slot++) seen.add(starIndex(slot, sub, 3));
  assert.equal(seen.size, 30);
  assert.equal(starIndex(4, 0, 1), 4);
});

test('links: a spanning tree (n - 1 edges, connected) plus a few short extra edges, no duplicates', () => {
  const c = constellationCenter(2), sp = constellationSpread(12);
  const P = Array.from({ length: 12 }, (_, i) => starPosition(c, sp, i));
  const E = constellationLinks(P);
  const key = (a, b) => (a < b ? a + ':' + b : b + ':' + a);
  assert.equal(new Set(E.map(([a, b]) => key(a, b))).size, E.length);
  assert.ok(E.length >= 11 && E.length <= 11 + 4);
  const parent = P.map((_, i) => i), find = (i) => (parent[i] === i ? i : (parent[i] = find(parent[i])));
  for (const [a, b] of E) { assert.notEqual(a, b); parent[find(a)] = find(b); }
  assert.equal(new Set(P.map((_, i) => find(i))).size, 1);
  assert.deepEqual(constellationLinks([P[0]]), []);
  assert.deepEqual(constellationLinks([]), []);
});

test('bus: from the brain surface out toward the constellation, horizontal run then a 45 degree climb', () => {
  for (const k of [0, 5, 11, 30]) {
    const c = constellationCenter(k), end = { x: c.x * 0.9, y: c.y * 0.9, z: c.z * 0.9 };
    const pts = busPath(end);
    const d = { x: end.x - BRAIN_C.x, y: end.y - BRAIN_C.y, z: end.z - BRAIN_C.z }, l = Math.hypot(d.x, d.y, d.z);
    const s = brainSurface(d.x / l, d.y / l, d.z / l);
    assert.ok(Math.abs(dist(pts[0], BRAIN_C) - s) < 3, 'starts on the surface');
    assert.ok(dist(pts[pts.length - 1], end) < 1e-6, 'ends at the target');
    for (let i = 1; i < pts.length; i++) assert.ok(dist(pts[i], BRAIN_C) >= dist(pts[i - 1], BRAIN_C) - 1e-6, 'always moving away');
    const a = pts[pts.length - 2], b = pts[pts.length - 1], h = Math.hypot(b.x - a.x, b.z - a.z);
    if (h > 1) assert.ok(Math.abs(Math.abs(b.y - a.y) - h) < 1e-6 || Math.abs(b.y - a.y) < 1e-6, 'last leg at 45 degrees or flat');
  }
});

test('folder sectors: the own constellation sits closest, each group keeps one contiguous slice', async () => {
  const { sectorLayout, EMPTY_SPREAD } = await import('../../ui/engine/cosmos-layout.js');
  const keys = ['own', ...Array(22).fill('dct'), 'android', ...Array(4).fill('games'), ...Array(3).fill('priv'), 'tracker', ...Array(8).fill('out'), 'scratch'];
  const entries = keys.map((sector, i) => ({ sector, own: sector === 'own', spread: i % 3 ? EMPTY_SPREAD : constellationSpread((i * 3) % 16 + 1) }));
  const { centers, sectors } = sectorLayout(entries);
  assert.equal(centers.length, entries.length);
  assert.deepEqual(sectors.map((S) => S.key), ['own', 'dct', 'android', 'games', 'priv', 'tracker', 'out', 'scratch']);
  const r = (c) => Math.hypot(c.x, c.z);
  for (let i = 1; i < centers.length; i++) assert.ok(r(centers[0]) < r(centers[i]), `own closer than ${i}`);
  // going round the brain, each sector is one contiguous run
  const ring = centers.map((c, i) => ({ a: Math.atan2(c.z, c.x), key: keys[i] })).sort((p, q) => p.a - q.a).map((o) => o.key);
  const runs = ring.filter((k, i) => k !== ring[(i + ring.length - 1) % ring.length]);
  assert.equal(runs.length, sectors.length, `runs ${runs.join(',')}`);
  // frames of two constellations never overlap
  for (let i = 0; i < centers.length; i++) for (let j = i + 1; j < centers.length; j++) {
    const d = Math.hypot(centers[i].x - centers[j].x, centers[i].y - centers[j].y, centers[i].z - centers[j].z);
    assert.ok(d > (entries[i].spread + entries[j].spread) * 1.2, `constellations ${i} and ${j} overlap (${d.toFixed(1)})`);
  }
});

test('names: projects with memories always, empty ones on hover, while worked on, or close up', async () => {
  const { nameShown, NEAR_NAME } = await import('../../ui/engine/cosmos-layout.js');
  assert.equal(nameShown({ empty: false, d: 5000, dCentre: 900 }), true);
  assert.equal(nameShown({ empty: true, d: 900, dCentre: 1000 }), false, 'overview: a quiet shape');
  assert.equal(nameShown({ empty: true, hovered: true, d: 900, dCentre: 1000 }), true);
  assert.equal(nameShown({ empty: true, worked: true, d: 900, dCentre: 1000 }), true);
  assert.equal(nameShown({ empty: true, d: NEAR_NAME - 1, dCentre: 100 }), true, 'close up');
  assert.equal(nameShown({ empty: true, d: 300, dCentre: 700 }), true, 'zoomed onto it, the brain behind');
  assert.equal(nameShown({ empty: true, d: 600, dCentre: 700 }), false);
});
