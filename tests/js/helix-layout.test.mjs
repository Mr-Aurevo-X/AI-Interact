import test from 'node:test';
import assert from 'node:assert/strict';
import {
  NERVE, nerveTree, ganglionRadius, leafPath, pathPoints, edgeCurve, ganglionSoma, swayOffset, placeTags,
  tractRoots, tractFiber, bundleRadius,
  neuronSomas, neuronMorph, axonRoute, findSynapses, fireDelay, layoutLabels,
} from '../../ui/engine/helix-layout.js';
import { brainInside, STEM, BRAIN_HUB, BRAIN_C } from '../../ui/engine/brain-layout.js';
import { rng, surfaceGrid } from '../../ui/engine/circuit-layout.js';

const dist = (a, b) => Math.hypot(a.x - b.x, a.y - b.y, a.z - b.z);
const dot = (a, b) => a.x * b.x + a.y * b.y + a.z * b.z;
const close = (a, b, e = 1e-9) => assert.ok(Math.abs(a - b) < e, `${a} != ${b}`);
const norm = (v) => { const l = Math.hypot(v.x, v.y, v.z); return { x: v.x / l, y: v.y / l, z: v.z / l }; };

const COUNTS30 = [30, 17, 5, 5, 4, 4, 3, 3, 3, 3, 2, 2, 2, 2, 2, 2, 1, 1, 1, 1, 1, 2, 3, 4, 1, 1, 2, 3, 1, 2];

test('nerve tree: trunk then ~3 main nerves, one leaf per project, deterministic, wide rather than tall', () => {
  for (const counts of [[4], [6, 2], [9, 3, 1], [12, 5, 5, 2, 1, 1], COUNTS30]) {
    const T = nerveTree(counts), leaves = T.nodes.filter((o) => o.leaf >= 0);
    assert.equal(leaves.length, counts.length, 'leaf count = project count');
    assert.deepEqual([...new Set(leaves.map((o) => o.leaf))].sort((a, b) => a - b), counts.map((_, i) => i));
    assert.deepEqual(nerveTree(counts), T, 'deterministic');
    assert.equal(T.nodes[0].parent, -1); assert.equal(T.nodes[1].parent, 0);
    assert.ok(T.nodes[1].children.length <= NERVE.main);
    if (counts.length >= 3) assert.equal(T.nodes[1].children.length, NERVE.main);
    for (const o of T.nodes.slice(1)) {
      const P = T.nodes[o.parent];
      assert.ok(o.weight <= P.weight + 1e-9, 'a branch never carries more than its parent');
      assert.ok(o.pos.y < NERVE.top.y, 'below the brainstem');
      if (o.leaf < 0 && o.id > 1) assert.ok(o.children.length >= 2 && o.children.length <= 3, 'splits 2-3 ways');
    }
  }
  const T = nerveTree(COUNTS30), g = T.ganglia;
  const xs = g.map((q) => q.c.x), ys = g.map((q) => q.c.y), zs = g.map((q) => q.c.z);
  const wide = Math.max(Math.max(...xs) - Math.min(...xs), Math.max(...zs) - Math.min(...zs)), tall = Math.max(...ys) - Math.min(...ys);
  assert.ok(wide > tall * 1.3, `spreads wide (${wide.toFixed(0)}) more than tall (${tall.toFixed(0)})`);
  assert.ok(Math.max(...T.nodes.map((o) => o.depth)) >= 4, '30 projects: deeper branching');
});

test('nerve tree: big projects on short, early branches; ganglia sized by memories and never overlapping', () => {
  const T = nerveTree(COUNTS30), L = (i) => T.nodes[T.leafNode[i]];
  const small = COUNTS30.map((c, i) => i).filter((i) => COUNTS30[i] === 1);
  const avg = (f) => small.reduce((s, i) => s + f(i), 0) / small.length;
  assert.ok(L(0).depth <= avg((i) => L(i).depth), 'the biggest project branches off early');
  assert.ok(L(0).len < avg((i) => L(i).len), 'on a shorter branch');
  for (let i = 0; i < COUNTS30.length; i++) close(T.ganglia[i].r, ganglionRadius(COUNTS30[i]));
  assert.ok(ganglionRadius(30) > ganglionRadius(17) && ganglionRadius(17) > ganglionRadius(1));
  for (let a = 0; a < COUNTS30.length; a++) for (let b = a + 1; b < COUNTS30.length; b++) {
    const A = T.ganglia[a], B = T.ganglia[b];
    assert.ok(dist(A.c, B.c) >= A.r + B.r, `ganglia ${a} and ${b} overlap`);
  }
  const seg = (p, q, x) => { const d = { x: q.x - p.x, y: q.y - p.y, z: q.z - p.z }, l2 = dot(d, d) || 1;
    const t = Math.max(0, Math.min(1, dot({ x: x.x - p.x, y: x.y - p.y, z: x.z - p.z }, d) / l2)); return { x: p.x + d.x * t, y: p.y + d.y * t, z: p.z + d.z * t }; };
  for (let a = 0; a < COUNTS30.length; a++) {
    const own = new Set(leafPath(T, a)), G = T.ganglia[a];
    for (const o of T.nodes) if (o.parent >= 0 && !own.has(o.id)) {
      const P = T.nodes[o.parent]; assert.ok(dist(seg(P.pos, o.pos, G.c), G.c) >= G.r, `nerve ${o.id} passes through ganglion ${a}`);
    }
  }
});

test('nerve tree: leaf ranks are contiguous per branch, a node covers exactly the leaves below it', () => {
  const T = nerveTree(COUNTS30);
  assert.deepEqual([...T.rank].sort((a, b) => a - b), COUNTS30.map((_, i) => i));
  const below = (id) => { const o = T.nodes[id]; return o.leaf >= 0 ? [o.leaf] : o.children.flatMap(below); };
  for (const o of T.nodes) {
    const ranks = below(o.id).map((i) => T.rank[i]).sort((a, b) => a - b);
    assert.deepEqual(o.range, [ranks[0], ranks[ranks.length - 1]]);
    assert.equal(ranks[ranks.length - 1] - ranks[0] + 1, ranks.length, 'contiguous');
  }
});

test('nerve path: from the trunk top down the exact branches to the ganglion, path coordinates increasing', () => {
  const T = nerveTree(COUNTS30);
  for (const i of [0, 1, 7, 29]) {
    const ids = leafPath(T, i);
    assert.equal(ids[0], 0); assert.equal(ids[ids.length - 1], T.leafNode[i]);
    for (let k = 1; k < ids.length; k++) {
      assert.equal(T.nodes[ids[k]].parent, ids[k - 1]);
      assert.ok(T.nodes[ids[k]].path0 > T.nodes[ids[k - 1]].path0);
      const r = T.nodes[ids[k]].range; assert.ok(T.rank[i] >= r[0] && T.rank[i] <= r[1], 'the branch covers its leaf');
    }
    const pts = pathPoints(T, i);
    close(dist(pts[0], NERVE.top), 0);
    close(dist(pts[pts.length - 1], T.ganglia[i].c), 0);
    for (const id of ids.slice(1)) assert.ok(Math.min(...pts.map((p) => dist(p, T.nodes[id].pos))) < 1e-6, 'passes every node');
    const { pts: e, arc } = edgeCurve(T.nodes, ids[1]);
    close(dist(e[0], T.nodes[0].pos), 0); close(dist(e[e.length - 1], T.nodes[ids[1]].pos), 0);
    for (let k = 1; k < arc.length; k++) assert.ok(arc[k] > arc[k - 1]);
  }
});

test('ganglion somas: inside their ganglion, distinct, stable per memory, wrapping past the count', () => {
  const g = { c: { x: 10, y: -200, z: 5 }, r: ganglionRadius(17) }, n = 17;
  const s = Array.from({ length: n }, (_, k) => ganglionSoma(g, k, n));
  for (const p of s) assert.ok(dist(p, g.c) < g.r);
  for (let a = 0; a < n; a++) for (let b = a + 1; b < n; b++) assert.ok(dist(s[a], s[b]) > 1.5);
  assert.deepEqual(ganglionSoma(g, 3, n), s[3]); assert.deepEqual(ganglionSoma(g, n + 3, n), s[3]);
  assert.deepEqual(ganglionSoma(g, 0, 1), g.c);
});

test('sway: the trunk top never moves, the far branches drift a little', () => {
  const p = { x: 40, y: -250, z: 30 };
  const z = swayOffset(p, 0, 7); assert.equal(Math.hypot(z.x, z.y, z.z), 0);
  const o = swayOffset(p, 300, 7); assert.ok(Math.hypot(o.x, o.y, o.z) <= NERVE.sway * 1.5 && Math.hypot(o.x, o.y, o.z) > 0);
});

test('tract: fibres start around the hub, pour down the brainstem and end in the trunk bundle', () => {
  const n = 24, roots = tractRoots(n);
  assert.equal(roots.length, n);
  for (const r of roots) assert.ok(dist(r, BRAIN_HUB) < 45);
  const R = rng(5);
  for (let j = 0; j < n; j += 5) {
    const f = tractFiber(j, n, R);
    close(dist(f[0], roots[j]), 0, 1e-9);
    assert.ok(dist(f[f.length - 1], NERVE.top) <= bundleRadius(n) + 1e-9, 'ends in the trunk bundle');
    assert.ok(Math.min(...f.map((p) => dist(p, STEM))) < 12, 'passes down the brainstem');
  }
});

test('tags: next to their ganglion, never overlapping each other or another ganglion, priority first', () => {
  const R = rng(11), items = [];
  for (let i = 0; i < 40; i++) items.push({ id: i, x: 100 + R() * 600, y: 80 + R() * 400, r: 4 + R() * 12, w: 60 + R() * 60, h: 14, priority: i === 39 ? 1e9 : R() });
  const out = placeTags(items, { W: 800, H: 560 });
  const rect = (o) => { const it = items[o.id]; return { x0: o.side > 0 ? o.x : o.x - it.w, x1: o.side > 0 ? o.x + it.w : o.x, y0: o.y - it.h / 2, y1: o.y + it.h / 2 }; };
  for (let a = 0; a < out.length; a++) for (let b = a + 1; b < out.length; b++) {
    const A = rect(out[a]), B = rect(out[b]);
    assert.ok(!(A.x0 < B.x1 && A.x1 > B.x0 && A.y0 < B.y1 && A.y1 > B.y0), 'tags overlap');
  }
  for (const o of out) {
    const A = rect(o), it = items[o.id];
    assert.ok(A.x0 >= 0 && A.x1 <= 800 && A.y0 >= 0 && A.y1 <= 560);
    assert.ok(Math.abs(o.y - it.y) <= it.h * 4.7 && Math.abs(o.x - it.x) <= it.r + 20, "next to its ganglion (at most 4 rows off, the leader joins them)");
    for (const g of items) if (g !== it) {
      const cx = Math.max(A.x0, Math.min(g.x, A.x1)), cy = Math.max(A.y0, Math.min(g.y, A.y1));
      assert.ok(Math.hypot(cx - g.x, cy - g.y) >= g.r, 'covers another ganglion');
    }
  }
  assert.ok(out.some((o) => o.id === 39), 'the top priority tag is placed');
  assert.ok(out.length >= 15, `most tags fit (${out.length})`);
});

test('neurons: somas inside the brain, spaced out, most in the cortex shell, deterministic', () => {
  const radiusAt = surfaceGrid(48, 24);
  const a = neuronSomas(rng(3), 200, radiusAt, brainInside), b = neuronSomas(rng(3), 200, radiusAt, brainInside);
  assert.ok(a.length >= 190, 'count ' + a.length);
  assert.deepEqual(a.map((x) => x.p), b.map((x) => x.p));
  for (const s of a) assert.ok(brainInside(s.p.x, s.p.y, s.p.z));
  assert.ok(a.filter((s) => s.cortex).length > a.length * 0.5);
  let minD = Infinity;
  for (let i = 0; i < a.length; i++) for (let j = i + 1; j < a.length; j++) minD = Math.min(minD, dist(a[i].p, a[j].p));
  assert.ok(minD > 6, 'no clumps: ' + minD);
});

test('morphology: 4-7 primary dendrites branching 2-3 times, tapering, children thinner', () => {
  for (const kind of ['pyramidal', 'stellate']) for (let seed = 1; seed < 30; seed++) {
    const out = { x: 0, y: 1, z: 0 }, m = neuronMorph(rng(seed), { x: 0, y: 0, z: 0 }, out, { kind, levels: 3 });
    assert.ok(m.primaries >= 4 && m.primaries <= 7, `${kind} primaries ${m.primaries}`);
    const maxLevel = Math.max(...m.branches.map((b) => b.level));
    assert.ok(maxLevel >= 1 && maxLevel <= 2, 'branches 2-3 levels deep');
    for (const b of m.branches) {
      for (let i = 1; i < b.w.length; i++) assert.ok(b.w[i] < b.w[i - 1], 'tapers');
      for (let i = 1; i < b.arc.length; i++) assert.ok(b.arc[i] > b.arc[i - 1]);
      for (const p of b.pts) assert.ok(Number.isFinite(p.x + p.y + p.z));
    }
    for (const b of m.branches.filter((x) => x.level > 0)) {
      const parent = m.branches.find((x) => x.level === b.level - 1 && dist(x.pts[x.pts.length - 1], b.pts[0]) < 1e-9);
      assert.ok(parent, 'attached'); assert.ok(b.w[0] < parent.w[parent.w.length - 1], 'children thinner');
    }
    assert.ok(m.tips.length >= m.primaries * 2);
    if (kind === 'pyramidal') {
      const apical = m.branches[0], end = apical.pts[apical.pts.length - 1];
      assert.ok(dot(end, out) > 10, 'the apical dendrite heads for the surface');
      assert.ok(m.somaR > neuronMorph(rng(seed), { x: 0, y: 0, z: 0 }, out, { kind: 'stellate' }).somaR);
    }
  }
});

test('axons: reach their target, an initial bare stretch, then myelin sheaths and gaps in turn', () => {
  const R = rng(9), p = { x: 40, y: 80, z: 10 }, t = { x: 0, y: 30, z: -12 };
  const ax = axonRoute(R, p, t, { node: 5, gap: 1.4 });
  close(dist(ax.pts[0], p), 0); close(dist(ax.pts[ax.pts.length - 1], t), 0);
  assert.equal(ax.myelin.length, ax.pts.length - 1);
  assert.equal(ax.myelin[0], false);
  let runs = 0; for (let i = 1; i < ax.myelin.length; i++) if (ax.myelin[i] !== ax.myelin[i - 1]) runs++;
  assert.ok(runs >= 6, 'several sheaths');
  assert.ok(ax.myelin.filter(Boolean).length > ax.myelin.length * 0.6, 'mostly myelinated');
  close(ax.arc[ax.arc.length - 1], ax.length, 1e-9);
});

test('synapses: an axon meets the dendrite tip of another neuron, near it, at most `per` each', () => {
  const R = rng(4), ns = [];
  for (let i = 0; i < 12; i++) {
    const p = { x: (i % 4) * 20, y: ((i / 4) | 0) * 20, z: 0 }, m = neuronMorph(R, p, { x: 0, y: 1, z: 0 }, { kind: 'stellate' });
    const ax = axonRoute(R, p, { x: p.x + 15, y: p.y + 10, z: 5 });
    ns.push({ axonPts: ax.pts, tips: m.tips });
  }
  const syn = findSynapses(ns, { maxDist: 26, per: 2 });
  assert.ok(syn.length >= 8);
  for (const s of syn) {
    assert.notEqual(s.from, s.to);
    assert.ok(dist(ns[s.from].axonPts[s.at], ns[s.to].tips[s.tip].p) < 26);
  }
  for (let i = 0; i < ns.length; i++) assert.ok(syn.filter((s) => s.from === i).length <= 2);
});

test('action potential: farther neurons fire later', () => {
  assert.ok(fireDelay({ x: 0, y: 40, z: 80 }) > fireDelay({ x: 0, y: 40, z: 10 }));
  close(fireDelay(BRAIN_HUB), 0);
  assert.ok(fireDelay(BRAIN_C) < 0.1);
});

test('labels: never overlap, stay in the column, priority first, nearest to their anchors', () => {
  const R = rng(11), items = [];
  for (let i = 0; i < 30; i++) items.push({ id: 'g' + i, y: 100 + R() * 300, side: i % 2 ? -1 : 1, priority: i === 17 ? 1000 : 30 - i });
  const out = layoutLabels(items, { top: 80, bottom: 420, minGap: 22 });
  for (const side of [-1, 1]) {
    const col = out.filter((o) => o.side === side).sort((a, b) => a.y - b.y);
    assert.ok(col.length <= Math.floor((420 - 80) / 22) + 1);
    for (let i = 1; i < col.length; i++) assert.ok(col[i].y - col[i - 1].y >= 22 - 1e-9, 'no overlap');
    for (const o of col) assert.ok(o.y >= 80 - 1e-9 && o.y <= 420 + 1e-9);
  }
  assert.ok(out.some((o) => o.id === 'g17'), 'the hovered one is always shown');
  const few = layoutLabels([{ id: 'a', y: 100, side: 1, priority: 1 }, { id: 'b', y: 300, side: 1, priority: 1 }], { top: 0, bottom: 600, minGap: 20 });
  assert.deepEqual(few.map((o) => o.y), [100, 300]);
  const many = Array.from({ length: 40 }, (_, i) => ({ id: i, y: 200, side: 1, priority: i }));
  const kept = layoutLabels(many, { top: 100, bottom: 300, minGap: 20 });
  assert.equal(kept.length, 11);
  assert.ok(kept.every((o) => o.id >= 29));
  assert.equal(layoutLabels([{ id: 'x', y: -500, side: 1, priority: 9 }], { top: 0, bottom: 500 }).length, 0);
  assert.deepEqual(layoutLabels(items, { top: 80, bottom: 420, minGap: 22 }), out);
});

import { helixBrainInside, helixBrainSurface } from '../../ui/engine/helix-layout.js';

test('helix brain: two hemispheres split by a fissure, a separate cerebellum', () => {
  assert.equal(helixBrainInside(34, 60, 4), true, 'left hemisphere');
  assert.equal(helixBrainInside(-34, 60, 4), true, 'right hemisphere');
  for (const y of [70, 90, 100]) assert.equal(helixBrainInside(0, y, 4), false, 'midline fissure at y ' + y);
  assert.equal(helixBrainInside(0, -4, -78), true, 'cerebellum');
  assert.equal(helixBrainInside(0, 28, -78), false, 'transverse fissure above the cerebellum');
});

test('helix brain surface: inside just below, outside just above', () => {
  for (const d of [{ x: 1, y: 0, z: 0 }, { x: -0.6, y: 0.7, z: 0.3 }, { x: 0.3, y: 0.2, z: -0.93 }]) {
    const l = Math.hypot(d.x, d.y, d.z), u = { x: d.x / l, y: d.y / l, z: d.z / l };
    const r = helixBrainSurface(u.x, u.y, u.z);
    assert.ok(r > 20 && r < 140, 'radius ' + r);
    const at = (k) => helixBrainInside(BRAIN_C.x + u.x * r * k, BRAIN_C.y + u.y * r * k, BRAIN_C.z + u.z * r * k);
    assert.equal(at(1.15), false);
  }
});
