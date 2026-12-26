import test from 'node:test';
import assert from 'node:assert/strict';
import {
  electronShells, atomSeats, ringSeats, stringSeats, seatAt, seatOrder, projectSize, clusterOffset, loopPoint, compactCurve, COMPACT_S, folderOrder, packNucleus, isNeutron, NUCLEUS_R,
  torusPoint, plasmaSeats, TORUS, RINGS, calabiPoint, calabiSeats, CALABI, TAU,
} from '../../ui/engine/physics-layout.js';

const COUNTS = [0, 1, 2, 7, 24, 48, 118, 240], dist = (a, b) => Math.hypot(a.x - b.x, a.y - b.y, a.z - b.z);
const TREE = [{ id: '', parent: -1, isDir: true, depth: 0 }, { id: 'src', parent: 0, isDir: true, depth: 1 }, { id: 'docs', parent: 0, isDir: true, depth: 1 }, { id: 'src/b.js', parent: 1, isDir: false, depth: 2 },
  { id: 'docs/a.md', parent: 2, isDir: false, depth: 2 }, { id: 'src/a.rs', parent: 1, isDir: false, depth: 2 }];

test('electron shells: those of the real elements', () => {
  assert.deepEqual(electronShells(118), [2, 8, 18, 32, 32, 18, 8], 'oganesson');
  assert.deepEqual(electronShells(26), [2, 8, 14, 2], 'iron');
  assert.deepEqual(electronShells(1), [1]); assert.deepEqual(electronShells(0), []);
  for (const n of COUNTS) assert.equal(electronShells(n).reduce((a, b) => a + b, 0), n);
});

test('seats: one per project whatever their number, all distinct, outside the core, deterministic', () => {
  for (const [name, seats, min] of [['atom', atomSeats, NUCLEUS_R + 15], ['rings', ringSeats, RINGS[0].r - 1], ['strings', stringSeats, 130]]) for (const n of COUNTS) {
    const S = seats(n), P = S.map((s) => ({ ...seatAt(s, 0) }));
    assert.equal(S.length, n, `${name} ${n}`); assert.deepEqual(seats(n), S);
    for (const p of P) assert.ok(Math.hypot(p.x, p.y, p.z) > min && Number.isFinite(p.x + p.y + p.z), `${name} ${n}: clear of the core`);
    for (let i = 0; i < n; i++) for (let j = i + 1; j < n; j++) assert.ok(dist(P[i], P[j]) > 0.5, `${name} ${n}: ${i} and ${j} apart`);
  }
});

test('seats: turning keeps the distance to the axis or centre', () => {
  for (const s of [...atomSeats(30), ...ringSeats(30)]) for (const o of [0, 3, 50]) { const p = seatAt(s, o); assert.ok(Math.abs(Math.hypot(p.x, p.y - s.y, p.z) - s.r) < 1e-6); }
});

test('seat order: a folder stays together, the biggest first, nobody lost', () => {
  assert.deepEqual(seatOrder(['a', 'b', 'b', 'a', 'b', 'c']), [1, 2, 4, 0, 3, 5]);
  assert.deepEqual(seatOrder([]), []);
});

test('sizes and memories: grow slowly, stay bounded, memories apart', () => {
  assert.ok(projectSize(0) < projectSize(1) && projectSize(1) < projectSize(40) && projectSize(9999) <= 15);
  const P = Array.from({ length: 40 }, (_, k) => clusterOffset(k, 40, 10));
  for (let i = 0; i < 40; i++) { assert.ok(Math.hypot(P[i].x, P[i].y, P[i].z) <= 10.001); for (let j = i + 1; j < 40; j++) assert.ok(dist(P[i], P[j]) > 0.8); }
  assert.ok(dist(loopPoint(0, 8, 3, 1, 2), loopPoint(1, 8, 3, 1, 2)) < 1e-9, 'a string is closed');
});

test('compaction: starts and ends at rest, shrinks in between', () => {
  assert.deepEqual(compactCurve(-1), { contract: 0, bloom: 0 }); assert.deepEqual(compactCurve(COMPACT_S + 0.1), { contract: 0, bloom: 0 });
  assert.equal(compactCurve(0.8).contract, 1); assert.ok(compactCurve(COMPACT_S).bloom < 0.01);
});

test('code: folder order keeps a folder together and leaves the root out; code and the rest told apart', () => {
  assert.deepEqual(folderOrder(TREE).map((i) => TREE[i].id), ['docs', 'docs/a.md', 'src', 'src/a.rs', 'src/b.js']);
  assert.deepEqual(TREE.map(isNeutron), [false, false, false, true, false, true]);
});

test('nucleus: every ball inside, almost no overlap, any size of project', () => {
  for (const n of [1, 5, 60, 300, 1500]) {
    const { r, R, pts } = packNucleus(n);
    assert.equal(pts.length, n); assert.ok(R <= NUCLEUS_R + 1e-9 && r > 0);
    let deep = 0;
    pts.forEach((p, i) => { assert.ok(Math.hypot(...p) < R * 1.25, `${n}: ball ${i} inside`); for (let j = i + 1; j < n; j++) if (Math.hypot(p[0] - pts[j][0], p[1] - pts[j][1], p[2] - pts[j][2]) < r * 1.2) deep++; });
    assert.ok(deep <= n * 0.05, `${n}: ${deep} deep overlaps`);
  }
  assert.deepEqual(packNucleus(0).pts, []);
});

test('plasma: files inside the ring, a folder in one stretch of it', () => {
  const S = plasmaSeats(TREE); assert.equal(S[0], null, 'the root has no place');
  for (const s of S.slice(1)) { const p = torusPoint(s.ph, s.th, s.r); assert.ok(Math.abs(Math.hypot(p.x, p.z) - TORUS.R) <= TORUS.r + 1e-9 && Math.abs(p.y) <= TORUS.r * TORUS.tall && s.ph < TAU); }
  assert.ok(Math.max(S[2].ph, S[4].ph) < Math.min(S[1].ph, S[3].ph, S[5].ph));
});

test('Calabi-Yau: every point satisfies z1^5 + z2^5 = 1', () => {
  const pow = (re, im, n) => { let a = 1, b = 0; for (let k = 0; k < n; k++) [a, b] = [a * re - b * im, a * im + b * re]; return [a, b]; };
  const ok = (v) => { const p = pow(v[0], v[2], CALABI.n), q = pow(v[1], v[3], CALABI.n); assert.ok(Math.abs(p[0] + q[0] - 1) < 1e-6 && Math.abs(p[1] + q[1]) < 1e-6); };
  for (let k1 = 0; k1 < 5; k1++) for (let k2 = 0; k2 < 5; k2++) for (const x of [-1, -0.3, 0.6]) for (const y of [0.1, 0.8, 1.4]) ok(calabiPoint(k1, k2, x, y));
  const S = calabiSeats(TREE); assert.equal(S[0], null); S.slice(1).forEach(ok);
});
