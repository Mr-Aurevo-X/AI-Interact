import test from 'node:test';
import assert from 'node:assert/strict';
import {
  skeleton, spineZ, projectAnchor, vertebraShape, cordPoints, createSlotAllocator, untiltPoint, tiltPoint, tailEnd, spineLabelBudget, topByPriority, SPINE_LABEL_PITCH,
  MAX_PROJECTS, PARTS, PART_CORD, PART_HIPPO,
} from '../../ui/engine/spine-layout.js';
import { STEM_TOP } from '../../ui/engine/brain-layout.js';

const finite = (p) => Number.isFinite(p.x) && Number.isFinite(p.y) && Number.isFinite(p.z);

for (const n of [0, 1, 12, 13, 40]) {
  test(`skeleton n=${n}: 7 cervical, 12 thoracic, lumbar beyond, decreasing y, bounds, no ribcage`, () => {
    const sk = skeleton(n);
    const nL = Math.max(5, n - 12);
    assert.equal(sk.nL, nL);
    assert.equal(sk.verts.length, 7 + 12 + nL);
    assert.deepEqual(sk.verts.map((v) => v.kind), [...'C'.repeat(7), ...'T'.repeat(12), ...'L'.repeat(nL)]);
    for (let i = 1; i < sk.verts.length; i++) assert.ok(sk.verts[i].y < sk.verts[i - 1].y, `y not decreasing at ${i}`);
    for (const v of sk.verts) {
      assert.ok(finite(v.body) && Number.isFinite(v.z) && v.r > 0 && v.h > 0);
      assert.ok(v.y <= sk.C_TOP && v.y >= sk.bottom, `vertebra out of bounds (${v.y})`);
      assert.ok(v.part < PART_CORD, 'vertebra part index below the cord one');
    }
    // projects: from the first thoracic vertebra down (thoracic then lumbar)
    sk.verts.forEach((v, i) => assert.equal(v.project, v.kind !== 'C' && i - 7 < n ? i - 7 : -1, `vertebra ${i}`));
    assert.equal(sk.ribs, undefined, 'no ribs');
    assert.equal(sk.heart, undefined, 'no heart');
  });
}

test('parts: vertebrae, cord and both hippocampi fit in the uniform array', () => {
  const sk = skeleton(40);
  assert.ok(sk.verts[sk.verts.length - 1].part < PART_CORD);
  assert.ok(PART_CORD < PART_HIPPO[0] && PART_HIPPO[0] < PART_HIPPO[1] && PART_HIPPO[1] < PARTS);
});

test('skeleton: more than MAX_PROJECTS projects -> MAX_PROJECTS (spine constraint)', () => {
  assert.equal(skeleton(70).n, MAX_PROJECTS);
  assert.equal(skeleton(-3).n, 0);
  assert.equal(skeleton(NaN).n, 0);
});

test('projectAnchor: one vertebra per project, thoracic first', () => {
  const sk = skeleton(40);
  for (let p = 0; p < 40; p++) {
    const a = projectAnchor(sk, p);
    assert.equal(a.vert, sk.verts[7 + p]);
    assert.equal(a.kind, p < 12 ? 'T' : 'L');
    assert.equal(a.vert.project, p);
  }
  assert.equal(projectAnchor(skeleton(3), 3), null);
  assert.equal(projectAnchor(sk, 40), null);
});

test('vertebraShape: distinct vertebrae (gap between bodies), arch around the cord, processes', () => {
  const sk = skeleton(29);
  sk.verts.forEach((v, i) => {
    const W = vertebraShape(v), L = (p) => untiltPoint(v, p);   // checks in the vertebra's own (untilted) frame
    const S = { ...W, body: { ...W.body, c: L(W.body.c) }, arch: W.arch.map(L), transverse: W.transverse.map((s) => s.map(L)), spinous: W.spinous.map(L) };
    // body in front of the cord, arch around it
    assert.ok(S.body.c.z - S.body.rb > v.z, 'body in front of the canal');
    for (const p of S.arch) assert.ok(finite(p) && Math.hypot(p.x, p.z - v.z) >= S.canal, 'arch outside the canal');
    assert.ok(S.arch.some((p) => p.z < v.z - S.canal) && S.arch.some((p) => p.x < -S.canal) && S.arch.some((p) => p.x > S.canal), 'arch wraps the cord');
    // transverse processes: left and right; spinous process: backward
    assert.ok(S.transverse[0][1].x < -v.r && S.transverse[1][1].x > v.r);
    assert.ok(S.spinous[1].z < v.z - v.r);
    if (i) {
      const up = vertebraShape(sk.verts[i - 1]).body, a = W.body.c, b = up.c;
      assert.ok(Math.hypot(b.y - a.y, b.z - a.z) - up.h - W.body.h > 1.5, `visible disc between ${i - 1} and ${i}`);
    }
  });
});

test('cordPoints: from the top of the brainstem to the bottom of the canal, along the spine', () => {
  const sk = skeleton(20), P = cordPoints(sk);
  assert.deepEqual(P[0], STEM_TOP);
  for (let i = 1; i < P.length; i++) assert.ok(P[i].y < P[i - 1].y);
  assert.ok(P[P.length - 1].y < sk.verts[sk.verts.length - 1].y);
  for (const p of P) if (p.y <= sk.C_TOP) assert.ok(Math.abs(p.z - spineZ(p.y, sk)) < 3, 'inside the canal');
});

test('spineZ: finite and identical for the same skeleton', () => {
  const sk = skeleton(20);
  for (let y = sk.C_TOP; y > sk.bottom; y -= 7) assert.ok(Number.isFinite(spineZ(y, sk)));
  assert.equal(spineZ(-150, sk), spineZ(-150, skeleton(20)));
});

test('allocator: one unique slot per memory', () => {
  const A = createSlotAllocator();
  const ids = Array.from({ length: 23 }, (_, i) => `m${i}`);
  const m = A.assign('p', ids);
  assert.equal(m.size, 23);
  assert.deepEqual([...m.values()].sort((a, b) => a - b), Array.from({ length: 23 }, (_, i) => i));
});

test('allocator: adding or removing a memory does not move the others', () => {
  const A = createSlotAllocator();
  const first = A.assign('p', ['a', 'b', 'c', 'd']);
  const added = A.assign('p', ['a', 'b', 'c', 'd', 'aa']);
  for (const id of ['a', 'b', 'c', 'd']) assert.equal(added.get(id), first.get(id));
  assert.equal(added.get('aa'), 4);
  const removed = A.assign('p', ['a', 'c', 'd', 'aa']);
  for (const id of ['a', 'c', 'd', 'aa']) assert.equal(removed.get(id), added.get(id));
  assert.equal(removed.has('b'), false);
  const refill = A.assign('p', ['a', 'c', 'd', 'aa', 'zz']);
  assert.equal(refill.get('zz'), first.get('b'), 'the lowest gap is reused');
  for (const id of ['a', 'c', 'd', 'aa']) assert.equal(refill.get(id), added.get(id));
  // the order of the received list makes no difference
  const shuffled = A.assign('p', ['zz', 'aa', 'd', 'c', 'a']);
  for (const [id, s] of refill) assert.equal(shuffled.get(id), s);
});

test('allocator: independent projects, add() for a provisional memory', () => {
  const A = createSlotAllocator();
  A.assign('p', ['a', 'b']); A.assign('q', ['x']);
  assert.equal(A.assign('q', ['x']).get('x'), 0);
  assert.equal(A.add('p', 'c'), 2);
  assert.equal(A.add('p', 'a'), 0, 'add() of a known memory returns its slot');
  assert.equal(A.assign('p', ['a', 'b', 'c']).get('c'), 2);
});

test('tail: the lower spine sweeps back, vertebrae follow the curve, filaments sprout from the tail end', () => {
  const sk = skeleton(30), last = sk.verts[sk.verts.length - 1], t1 = sk.verts[7];
  assert.ok(last.z < t1.z, 'the lumbar end is behind the upper back');
  assert.ok(last.tilt > 0.25 && last.tilt > sk.verts[19].tilt + 0.4, 'the vertebrae tilt more toward the tail');
  const p = { x: 3, y: last.y + 2, z: last.z - 5 }, back = untiltPoint(last, tiltPoint(last, p));
  for (const k of ['x', 'y', 'z']) assert.ok(Math.abs(back[k] - p[k]) < 1e-9);
  const T = tailEnd(sk), P = cordPoints(sk);
  assert.ok(T.p.y < last.y && T.p.y >= sk.bottom && T.dir.y < 0 && T.dir.z < 0);
  assert.ok(Math.abs(Math.hypot(T.dir.x, T.dir.y, T.dir.z) - 1) < 1e-9);
  assert.ok(Math.abs(P[P.length - 1].y - T.p.y) < 10, 'the cord reaches the tail end');
});

for (const n of [0, 17, 25, 40]) {
  test(`skeleton n=${n}: the tail curl stays bounded and the gaps between vertebrae stay even`, () => {
    const sk = skeleton(n), T = tailEnd(sk);
    assert.ok(T.p.z > -110, `tail end too far back (z ${T.p.z.toFixed(1)})`);
    for (const v of sk.verts) assert.ok(Math.abs(v.tilt) < 0.55, `vertebra ${v.part} tilted ${(v.tilt * 180 / Math.PI).toFixed(0)} deg`);
    // centre-to-centre distance along the curve vs the nominal spacing (mean of the two spans)
    for (let i = 1; i < sk.verts.length; i++) {
      const a = sk.verts[i - 1], b = sk.verts[i];
      const ratio = Math.hypot(b.y - a.y, b.z - a.z) / ((a.sp + b.sp) / 2);
      assert.ok(ratio > 0.92 && ratio < 1.08, `uneven gap at ${i}: ${ratio.toFixed(2)}`);
    }
  });
}

test('spine labels: a budget that grows with the spine on screen, the highest priorities kept in order', () => {
  assert.equal(spineLabelBudget(0, 30), 6);
  assert.equal(spineLabelBudget(SPINE_LABEL_PITCH * 10, 30), 10);
  assert.equal(spineLabelBudget(1e5, 30), 30);
  assert.equal(spineLabelBudget(1e5, 3), 3);
  assert.equal(spineLabelBudget(100, 2), 2);
  const items = [{ id: 'a', priority: 1 }, { id: 'b', priority: 5 }, { id: 'c', priority: 3 }, { id: 'd', priority: 5 }];
  assert.deepEqual(topByPriority(items, 2).map((x) => x.id), ['b', 'd']);
  assert.deepEqual(topByPriority(items, 3).map((x) => x.id), ['b', 'c', 'd']);
  assert.deepEqual(topByPriority(items, 0), []);
  assert.deepEqual(topByPriority(items, 9).map((x) => x.id), ['a', 'b', 'c', 'd']);
});
