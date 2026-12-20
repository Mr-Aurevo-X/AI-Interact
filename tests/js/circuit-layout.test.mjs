import test from 'node:test';
import assert from 'node:assert/strict';
import {
  rng, surfaceGrid, manhattanRoute, offsetPolyline, chamfer, traceBundle, resample, tangentFrame, onShell,
  lobeOfKind, lobeOfDir, moduleFrame, bracket,
} from '../../ui/engine/circuit-layout.js';
import { BRAIN_C, brainSurface } from '../../ui/engine/brain-layout.js';

const close = (a, b, eps = 1e-6) => Math.abs(a - b) < eps;
const angleDeg = (a, b) => Math.atan2(b[1] - a[1], b[0] - a[0]) * 180 / Math.PI;
const multipleOf = (deg, step) => { const r = ((deg % step) + step) % step; return r < 1e-6 || step - r < 1e-6; };

test('surfaceGrid: close to brainSurface away from the fissure, finite everywhere', () => {
  const radiusAt = surfaceGrid(96, 48);
  const R = rng(5);
  let n = 0, err = 0;
  for (let i = 0; i < 300; i++) {
    let d; do { d = { x: R() * 2 - 1, y: R() * 2 - 1, z: R() * 2 - 1 }; } while (Math.hypot(d.x, d.y, d.z) > 1);
    const l = Math.hypot(d.x, d.y, d.z); d = { x: d.x / l, y: d.y / l, z: d.z / l };
    const r = radiusAt(d.x, d.y, d.z);
    assert.ok(Number.isFinite(r) && r > 0);
    if (Math.abs(d.x) > 0.15) { err += Math.abs(r - brainSurface(d.x, d.y, d.z)); n++; }
  }
  assert.ok(err / n < 6, `mean error ${(err / n).toFixed(2)}`);
  // a custom surface: a sphere of radius 50 comes back exactly
  const sphere = surfaceGrid(16, 8, () => 50);
  assert.ok(close(sphere(0.3, -0.2, 0.9), 50));
});

test('manhattanRoute: axis-aligned segments, each turning 90 degrees (never back)', () => {
  const pts = manhattanRoute(rng(1), [0, 0], { turns: 7, minLen: 5, maxLen: 20, dir: 1 });
  assert.equal(pts.length, 9);
  for (let i = 1; i < pts.length; i++) {
    const a = angleDeg(pts[i - 1], pts[i]);
    assert.ok(multipleOf(a, 90), `segment ${i} not axis-aligned: ${a}`);
    const L = Math.hypot(pts[i][0] - pts[i - 1][0], pts[i][1] - pts[i - 1][1]);
    assert.ok(L >= 5 - 1e-9 && L <= 20 + 1e-9);
    if (i > 1) { const turn = Math.abs(((a - angleDeg(pts[i - 2], pts[i - 1]) + 540) % 360) - 180); assert.ok(close(turn, 90), `turn ${turn}`); }
  }
  assert.ok(close(angleDeg(pts[0], pts[1]), 90), 'first segment follows dir');
});

test('chamfer: corners cut at 45 degrees, ends kept, segments only at multiples of 45', () => {
  const route = [[0, 0], [20, 0], [20, 15], [5, 15]];
  const c = chamfer(route, 4);
  assert.equal(c.length, 2 + 2 * 2);
  assert.deepEqual(c[0], [0, 0]); assert.deepEqual(c[c.length - 1], [5, 15]);
  for (let i = 1; i < c.length; i++) assert.ok(multipleOf(angleDeg(c[i - 1], c[i]), 45));
  assert.ok(close(Math.hypot(c[2][0] - c[1][0], c[2][1] - c[1][1]), 4 * Math.SQRT2), 'chamfer of size 4');
  // a short segment limits the chamfer (40% of it)
  const s = chamfer([[0, 0], [10, 0], [10, 2], [20, 2]], 5);
  assert.ok(close(s[1][0], 10 - 0.8) && close(s[2][1], 0.8));
});

test('offsetPolyline: parallel segments at constant distance, through 45 and 90 degree corners', () => {
  const pts = chamfer([[0, 0], [30, 0], [30, 30], [60, 30]], 6);
  for (const off of [-3, 2.5]) {
    const o = offsetPolyline(pts, off);
    assert.equal(o.length, pts.length);
    for (let i = 1; i < pts.length; i++) {
      assert.ok(close(angleDeg(pts[i - 1], pts[i]), angleDeg(o[i - 1], o[i]), 1e-6), `segment ${i} parallel`);
      // distance from the offset segment's midpoint to the original line
      const [a, b] = [pts[i - 1], pts[i]], m = [(o[i - 1][0] + o[i][0]) / 2, (o[i - 1][1] + o[i][1]) / 2];
      const L = Math.hypot(b[0] - a[0], b[1] - a[1]);
      const d = ((b[0] - a[0]) * (m[1] - a[1]) - (b[1] - a[1]) * (m[0] - a[0])) / L;
      assert.ok(close(d, off, 1e-6), `segment ${i} at ${d}`);
    }
  }
});

test('traceBundle: lanes of the same shape, evenly spaced', () => {
  const B = traceBundle(rng(9), [0, 0], { lanes: 5, pitch: 1.5, turns: 4, minLen: 10, maxLen: 25 });
  assert.equal(B.length, 5);
  for (const lane of B) assert.equal(lane.length, B[0].length);
  const d01 = Math.hypot(B[1][0][0] - B[0][0][0], B[1][0][1] - B[0][0][1]);
  const d34 = Math.hypot(B[4][0][0] - B[3][0][0], B[4][0][1] - B[3][0][1]);
  assert.ok(close(d01, 1.5) && close(d34, 1.5));
});

test('resample: keeps the corners, no step longer than asked', () => {
  const r = resample([[0, 0], [10, 0], [10, 3]], 2);
  assert.deepEqual(r[0], [0, 0]); assert.deepEqual(r[r.length - 1], [10, 3]);
  assert.ok(r.some((p) => close(p[0], 10) && close(p[1], 0)));
  for (let i = 1; i < r.length; i++) assert.ok(Math.hypot(r[i][0] - r[i - 1][0], r[i][1] - r[i - 1][1]) <= 2 + 1e-9);
});

test('tangentFrame and onShell: orthonormal frame, points on the shell at the asked depth', () => {
  for (const d of [{ x: 0, y: 1, z: 0 }, { x: 0.6, y: 0, z: 0.8 }, { x: 0, y: -0.6, z: -0.8 }]) {
    const { e1, e2 } = tangentFrame(d, 0.7);
    const dot = (a, b) => a.x * b.x + a.y * b.y + a.z * b.z;
    assert.ok(close(dot(e1, d), 0) && close(dot(e2, d), 0) && close(dot(e1, e2), 0));
    assert.ok(close(dot(e1, e1), 1) && close(dot(e2, e2), 1));
  }
  const radiusAt = surfaceGrid(32, 16, () => 60), d0 = { x: 0, y: 0, z: 1 }, F = tangentFrame(d0);
  const p = onShell(radiusAt, d0, F, 10, -5, 0.8);
  assert.ok(close(Math.hypot(p.x - BRAIN_C.x, p.y - BRAIN_C.y, p.z - BRAIN_C.z), 48, 1e-6));
});

test('lobes: kinds map to lobes, directions to the expected lobe', () => {
  assert.deepEqual(['think', 'read', 'write', 'bash', 'other'].map(lobeOfKind), [0, 1, 2, 3, 0]);
  assert.equal(lobeOfDir({ x: 0, y: 0.2, z: 0.98 }), 0);
  assert.equal(lobeOfDir({ x: 0.1, y: 0.95, z: 0 }), 1);
  assert.equal(lobeOfDir({ x: 0, y: 0.1, z: -0.99 }), 2);
  assert.equal(lobeOfDir({ x: -0.9, y: -0.2, z: 0.3 }), 3);
  assert.equal(lobeOfDir({ x: 0, y: -0.6, z: 0.8 }), 3, 'the underside is the low (exec) lobe');
});

test('moduleFrame: 24 edges of a chamfered box inside its bounds', () => {
  const F = moduleFrame(10, 4, 7, 0.3);
  assert.equal(F.segments.length, 24);
  for (const [a, b] of F.segments) for (const p of [a, b]) assert.ok(Math.abs(p.x) <= 10 && Math.abs(p.y) <= 4 && Math.abs(p.z) <= 7);
  assert.equal(F.top.length, 8);
  // the chamfered corners: no point at the box corner itself
  assert.ok(!F.top.some((p) => Math.abs(p.x) === 10 && Math.abs(p.z) === 7));
});

test('bracket: straight run along the dominant axis, then one 45 degree leg', () => {
  const a = { x: 2, y: 0, z: 0 }, b = { x: 22, y: -3, z: -8 };
  const [p0, k, p1] = bracket(a, b);
  assert.deepEqual(p0, a); assert.deepEqual(p1, b);
  assert.ok(close(k.z, 0) && close(k.x, 14), 'run along x first');
  assert.ok(close(Math.abs(b.x - k.x), Math.abs(b.z - k.z)), '45 degree leg');
  assert.ok(k.y <= 0 && k.y >= -3);
});
