// Pure layout of the "Helix" overview style (no three.js or DOM), tested by tests/js/helix-layout.test.mjs.
// The brain is a network of a few hundred legible neurons (pyramidal cells in the cortex shell, stellate cells
// deeper: a soma, 4-7 tapering primary dendrites that branch 2-3 times, one axon with myelin sheaths). The
// pyramidal axons converge on the roots of a tract that pours down the brainstem and branches out like a peripheral
// nervous system: a trunk, ~3 main nerves, finer branches, each ending in a ganglion: one per project, one neuron
// per memory. (The style keeps its name "helix" for the settings.)
import { BRAIN_C, BRAIN_HUB, STEM, STEM_TOP, brainInside } from './brain-layout.js';
import { lobeOfDir } from './circuit-layout.js';

const norm = (v) => { const l = Math.hypot(v.x, v.y, v.z) || 1; return { x: v.x / l, y: v.y / l, z: v.z / l }; };
const add = (a, b, k = 1) => ({ x: a.x + b.x * k, y: a.y + b.y * k, z: a.z + b.z * k });
const cross = (a, b) => ({ x: a.y * b.z - a.z * b.y, y: a.z * b.x - a.x * b.z, z: a.x * b.y - a.y * b.x });
const add3 = (a, b) => ({ x: a.x + b.x, y: a.y + b.y, z: a.z + b.z });
const scale3 = (a, k) => ({ x: a.x * k, y: a.y * k, z: a.z * k });
const dist = (a, b) => Math.hypot(a.x - b.x, a.y - b.y, a.z - b.z);

// ------------------------------------------------------------------ the nerve tree: brainstem -> nerves -> ganglia
/**
 * Below the brainstem the tract becomes a peripheral nerve tree: a trunk, then ~3 main nerves that branch 2-3 times,
 * thinner at every level (fewer fibres), spreading wide in 3D. Each leaf ends in a ganglion: one per project, a
 * cluster of neurons, one soma per memory. Big projects sit on short, thick branches (they are split off early).
 */
export const NERVE = {
  top: { x: 0, y: -84, z: -46 },          // where the brainstem tract becomes the trunk
  junction: { x: 0, y: -106, z: -44 },    // first branching point, just under the brainstem
  main: 3, mainLen: 118, decay: 0.72, tilt: 0.7, mainTilt: 1.2, drop: 0.3, sway: 3.2,
  gMin: 9, gK: 4.2, gGap: 10, gEmpty: 5.5, mainMax: 7,
};
/** Radius of the ganglion of a project holding n memories. */
export const ganglionRadius = (n) => NERVE.gMin + NERVE.gK * Math.sqrt(Math.max(1, n));
/** Folder-tree layout: azimuth of the back sector (away from the initial 3/4 view) left to the side branches, its width. */
const BACK_AZ = 3.93, SIDE_GAP = 1.5;
/** Radius of a ganglion in a folder-tree layout: projects without memories get a small, empty one. */
const shapedRadius = (n) => (Number(n) > 0 ? ganglionRadius(n) : NERVE.gEmpty);

/** Splits weighted items into k groups of balanced weight (largest first into the lightest group); groups keep order. */
export function balance(items, k) {
  const groups = Array.from({ length: k }, () => ({ w: 0, items: [] }));
  for (const it of [...items].sort((a, b) => (b.w - a.w) || (a.i - b.i))) {
    let g = groups[0]; for (const x of groups) if (x.w < g.w || (x.w === g.w && x.items.length < g.items.length)) g = x;
    g.w += it.w; g.items.push(it);
  }
  return groups.filter((g) => g.items.length).sort((a, b) => b.w - a.w);
}

function closestOnSegment(a, b, p) {
  const ab = { x: b.x - a.x, y: b.y - a.y, z: b.z - a.z }, l2 = ab.x * ab.x + ab.y * ab.y + ab.z * ab.z || 1;
  const t = Math.max(0, Math.min(1, ((p.x - a.x) * ab.x + (p.y - a.y) * ab.y + (p.z - a.z) * ab.z) / l2));
  return add3(a, scale3(ab, t));
}
function hash01(a, b = 0) { let h = Math.imul(a + 0x9e3779b9, 0x85ebca6b) ^ Math.imul(b + 0x27d4eb2f, 0xc2b2ae35); h ^= h >>> 15; h = Math.imul(h, 0x2c1b3c6d); h ^= h >>> 12; return (h >>> 0) / 4294967296; }
function frameOf(d) {
  const a = Math.abs(d.y) < 0.9 ? { x: 0, y: 1, z: 0 } : { x: 1, y: 0, z: 0 };
  const p1 = norm(cross(d, a)); return [p1, cross(d, p1)];
}

/**
 * The tree for projects of these memory counts (index = project). Returns
 *   { nodes: [{ id, parent, depth, pos, dir, len, weight, children, leaf (project | -1), range: [l0, l1], path0 }],
 *     leafNode: project -> node id, rank: project -> leaf rank (depth-first order; a node covers ranks range[0..1]),
 *     ganglia: project -> { c, r, n } }
 * node 0 is the trunk top, node 1 the first junction. path0: distance along the nerves from the trunk top.
 *
 * With `shape` the nerves follow the folder tree instead of a balanced split: shape = { main: [item], side: [item] },
 * item = { leaf: project, own } | { key, label, path, children: [item] }. `main` (the main root's content: its level-1
 * folders and its own project, marked `own`) branches at the first junction, up to NERVE.mainMax main nerves, its own
 * ganglion on a short branch at that first fork; `side` (outside the main root, temporary sessions) leaves the trunk
 * top as lesser branches. A folder with more than 3 children splits them into 2-3 balanced bundles first. Branch
 * nodes of a folder carry its { key, label, path } (nodes[].folder); projects without memories get a small ganglion.
 */
export function nerveTree(counts, shape = null) {
  const N = NERVE, nodes = [], n = counts.length;
  const items = counts.map((c, i) => ({ i, w: Math.max(1, Number(c) || 0) + 1 }));
  // folder-tree items: leaves weigh as above, folders the sum of their children
  const shaped = (it) => {
    if (it && Number.isInteger(it.leaf) && it.leaf >= 0 && it.leaf < n) return { ...items[it.leaf], own: !!it.own };
    const ch = (it?.children || []).map(shaped).filter(Boolean);
    if (!ch.length) return null;
    return { i: -1, w: ch.reduce((a, x) => a + x.w, 0), folder: { key: String(it.key ?? ''), label: String(it.label ?? ''), path: String(it.path ?? '') }, children: ch };
  };
  const mainItems = shape ? (shape.main || []).map(shaped).filter(Boolean) : null;
  const sideItems = shape ? (shape.side || []).map(shaped).filter(Boolean) : [];
  if (shape) {                                                // every project gets a leaf: the missing ones on main
    const seen = new Set(), mark = (it) => (it.children ? it.children.forEach(mark) : seen.add(it.i));
    [...mainItems, ...sideItems].forEach(mark);
    for (const it of items) if (!seen.has(it.i)) mainItems.push({ ...it });
  }
  const total = items.reduce((s, x) => s + x.w, 0) || 1, wMax = Math.max(1, ...items.map((x) => x.w));
  const add = (o) => { o.id = nodes.length; o.children = []; nodes.push(o); if (o.parent >= 0) nodes[o.parent].children.push(o.id); return o; };
  const d0 = norm({ x: N.junction.x - N.top.x, y: N.junction.y - N.top.y, z: N.junction.z - N.top.z });
  add({ parent: -1, depth: 0, pos: { ...N.top }, dir: d0, len: 0, weight: total, leaf: -1 });
  const J = add({ parent: 0, depth: 1, pos: { ...N.junction }, dir: d0, len: dist(N.top, N.junction), weight: total, leaf: -1 });
  const grow = (parent, list) => {
    const P = nodes[parent];
    if (list.length === 1 && parent !== J.id) {
      const it = list[0];
      if (!it.children) { P.leaf = it.i; return; }
      // a bundle holding a single folder is that folder; a folder holding a single folder: "A › B"
      P.folder = P.folder ? { ...it.folder, label: `${P.folder.label} \u203a ${it.folder.label}` } : it.folder;
      grow(parent, it.children); return;
    }
    const k = parent === J.id ? Math.min(shape ? N.mainMax : N.main, list.length) : list.length <= 3 ? list.length : list.length >= 7 ? 3 : 2;
    const groups = balance(list, k), [p1, p2] = frameOf(P.dir);
    const spin = hash01(parent, list.length) * Math.PI * 2;
    groups.forEach((g, j) => {
      let dir;
      if (parent === J.id) {                                   // main nerves: spread all around, steeply outwards
        // with side branches (outside the main root), the main nerves leave the back sector to them
        const az = sideItems.length ? BACK_AZ + SIDE_GAP / 2 + (j + 0.5) * (2 * Math.PI - SIDE_GAP) / groups.length : 0.35 + j * 2 * Math.PI / groups.length;
        dir = norm({ x: Math.cos(az) * Math.sin(N.mainTilt), y: -Math.cos(N.mainTilt), z: Math.sin(az) * Math.sin(N.mainTilt) * 0.8 });
      } else {
        const ps = spin + j * 2 * Math.PI / groups.length, t = N.tilt * (groups.length === 1 ? 0.3 : 1);
        const side = add3(scale3(p1, Math.cos(ps)), scale3(p2, Math.sin(ps)));
        dir = norm(add3(add3(scale3(P.dir, Math.cos(t)), scale3(side, Math.sin(t))), { x: 0, y: -N.drop, z: 0 }));
      }
      const isLeaf = g.items.length === 1 && !g.items[0].children, fw = Math.sqrt(g.w / wMax);
      let len = N.mainLen * Math.pow(N.decay, P.depth - 1) * (0.85 + 0.3 * hash01(parent, j + 7));
      if (isLeaf) len *= 1.25 - 0.75 * Math.min(1, fw);         // big projects: short, thick branches
      if (isLeaf && g.items[0].own) len *= 0.45;                // the root's own memories: right at the first fork
      const pos = add3(P.pos, scale3(dir, len));
      const c = add({ parent, depth: P.depth + 1, pos, dir, len, weight: g.w, leaf: -1 });
      grow(c.id, g.items);
    });
  };
  if (shape) {
    if (mainItems.length) grow(J.id, mainItems);
    // lesser branches from the trunk top, behind and to the sides of the main nerves
    sideItems.forEach((it, j) => {
      const az = BACK_AZ + (j - (sideItems.length - 1) / 2) * SIDE_GAP / Math.max(2, sideItems.length), t = N.mainTilt * 1.05;
      const dir = norm({ x: Math.cos(az) * Math.sin(t), y: -Math.cos(t), z: Math.sin(az) * Math.sin(t) * 0.8 });
      const len = N.mainLen * (j ? 0.55 : 0.8), c = add({ parent: 0, depth: 2, pos: add3(N.top, scale3(dir, len)), dir, len, weight: it.w, leaf: -1 });
      grow(c.id, [it]);
    });
  } else if (n) grow(J.id, items);
  // ganglia at the leaves; push overlapping ones apart (leaves only, a few passes)
  const leafNode = new Array(n).fill(-1);
  for (const o of nodes) if (o.leaf >= 0) leafNode[o.leaf] = o.id;
  const gr = (i) => (shape ? shapedRadius(counts[i]) : ganglionRadius(counts[i]));
  const ancestors = (id) => { const out = new Set(); for (let x = id; x >= 0; x = nodes[x].parent) out.add(x); return out; };
  const anc = leafNode.map(ancestors);
  for (let pass = 0; pass < 24; pass++) {
    let moved = false;
    for (let a = 0; a < n; a++) {                              // no foreign nerve through a ganglion
      const A = nodes[leafNode[a]], ca = add3(A.pos, scale3(A.dir, gr(a)));
      for (const o of nodes) {
        if (o.parent < 0 || anc[a].has(o.id)) continue;
        const P = nodes[o.parent], q = closestOnSegment(P.pos, o.pos, ca), d = dist(q, ca), need = gr(a) + 4;
        if (d < need) {
          const u = d > 1e-6 ? scale3({ x: ca.x - q.x, y: ca.y - q.y, z: ca.z - q.z }, 1 / d) : { x: 1, y: 0, z: 0 };
          A.pos = add3(A.pos, scale3(u, need - d + 0.01)); moved = true;
        }
      }
    }
    for (let a = 0; a < n; a++) for (let b = a + 1; b < n; b++) {
      const A = nodes[leafNode[a]], B = nodes[leafNode[b]];
      const ca = add3(A.pos, scale3(A.dir, gr(a))), cb = add3(B.pos, scale3(B.dir, gr(b)));
      const d = dist(ca, cb), need = gr(a) + gr(b) + N.gGap;
      if (d < need) {
        const u = d > 1e-6 ? scale3({ x: cb.x - ca.x, y: cb.y - ca.y, z: cb.z - ca.z }, 1 / d) : { x: 1, y: 0, z: 0 }, m = (need - d) / 2 + 0.01;
        A.pos = add3(A.pos, scale3(u, -m)); B.pos = add3(B.pos, scale3(u, m)); moved = true;
      }
    }
    if (!moved) break;
  }
  // depth-first leaf ranks, ranges and path coordinates
  const rank = new Array(n).fill(-1); let r = 0;
  const walk = (id, q) => {
    const o = nodes[id]; o.path0 = q;
    if (o.leaf >= 0) { rank[o.leaf] = r; o.range = [r, r]; r++; return; }
    const r0 = r; for (const c of o.children) walk(c, q + edgeLength(nodes, c)); o.range = [r0, Math.max(r0, r - 1)];
  };
  walk(0, 0);
  const ganglia = counts.map((c, i) => { if (leafNode[i] < 0) return { c: { ...N.junction }, r: gr(i), n: 0 }; const o = nodes[leafNode[i]], R = gr(i); return { c: add3(o.pos, scale3(o.dir, R)), r: R, n: Math.max(0, Number(c) || 0) }; });
  return { nodes, leafNode, rank, ganglia };
}
/** World polyline of the nerve from node id's parent to node id (a gentle S, tangent to both ends), with arc lengths. */
export function edgeCurve(nodes, id, samples = 14) {
  const o = nodes[id], P = nodes[o.parent], L = dist(P.pos, o.pos);
  const d0 = norm(add3(P.dir, scale3(o.dir, 0.6))), a = P.pos, b = o.pos;
  const c1 = add3(a, scale3(d0, L * 0.38)), c2 = add3(b, scale3(o.dir, -L * 0.3));
  const [p1, p2] = frameOf(o.dir), ph = hash01(id, 3) * Math.PI * 2, wob = L * 0.05;
  const pts = [], arc = [0];
  for (let i = 0; i <= samples; i++) {
    const t = i / samples, u = 1 - t, k = Math.sin(Math.PI * t) * Math.sin(Math.PI * t * 2 + ph) * wob;
    const p = add3(add3(add3(scale3(a, u * u * u), scale3(c1, 3 * u * u * t)), add3(scale3(c2, 3 * u * t * t), scale3(b, t * t * t))),
      add3(scale3(p1, k), scale3(p2, k * 0.6)));
    if (i) arc.push(arc[i - 1] + dist(pts[i - 1], p));
    pts.push(p);
  }
  return { pts, arc };
}
function edgeLength(nodes, id) { const { arc } = edgeCurve(nodes, id, 10); return arc[arc.length - 1]; }
/** Node ids from the trunk top down to the ganglion of project i. */
export function leafPath(tree, i) {
  const out = []; for (let id = tree.leafNode[i]; id >= 0; id = tree.nodes[id].parent) out.unshift(id);
  return out;
}
/** World points from the trunk top down the nerves to the centre of the ganglion of project i. */
export function pathPoints(tree, i, samples = 10) {
  const ids = leafPath(tree, i), out = [{ ...tree.nodes[0].pos }];
  for (const id of ids.slice(1)) out.push(...edgeCurve(tree.nodes, id, samples).pts.slice(1));
  out.push({ ...tree.ganglia[i].c });
  return out;
}
/** Position of the soma of memory k (of n) inside a ganglion: a golden spiral filling the ball, stable per k. */
export function ganglionSoma(g, k, n) {
  const m = Math.max(1, n), kk = ((k % m) + m) % m;
  if (m === 1) return { ...g.c };
  const rr = g.r * 0.72 * Math.cbrt((kk + 0.5) / m), y = 1 - 2 * (kk + 0.5) / m, q = Math.sqrt(Math.max(0, 1 - y * y)), a = kk * 2.399963;
  return { x: g.c.x + Math.cos(a) * q * rr, y: g.c.y + y * rr, z: g.c.z + Math.sin(a) * q * rr };
}
/** Slow sway of the nerves (q: distance from the trunk top; the top never moves). GLSL twin: NERVE_GLSL. */
export function swayOffset(p, q, t) {
  const a = NERVE.sway * Math.min(1, Math.max(0, q / 160)) ** 1.5;
  return { x: Math.sin(t * 0.31 + p.y * 0.013 + p.z * 0.01) * a, y: Math.sin(t * 0.23 + p.x * 0.011) * a * 0.4, z: Math.cos(t * 0.27 + p.x * 0.012 + p.y * 0.008) * a };
}
export const NERVE_GLSL = `
  vec3 nvSway(vec3 p, float q, float t){ float a=${NERVE.sway.toFixed(2)}*pow(clamp(q/160.,0.,1.),1.5);
    return vec3(sin(t*.31+p.y*.013+p.z*.01)*a, sin(t*.23+p.x*.011)*a*.4, cos(t*.27+p.x*.012+p.y*.008)*a); }`;

// ------------------------------------------------------------------ the tract: brain -> brainstem -> trunk
/** Number of tract fibres (full / lite view). */
export const TRACT_FIBRES = { full: 34, lite: 14 };
/** Roots of the tract fibres: a disc of points in the white matter around the hub (where pyramidal axons end). */
export function tractRoots(n) {
  const out = [], ga = Math.PI * (3 - Math.sqrt(5));
  for (let j = 0; j < n; j++) {
    const r = Math.sqrt((j + 0.5) / n), a = j * ga;
    out.push({ x: BRAIN_HUB.x + Math.cos(a) * r * 34, y: BRAIN_HUB.y - 10 - r * 6, z: BRAIN_HUB.z - 6 + Math.sin(a) * r * 26 });
  }
  return out;
}
/** Offset of fibre j (rank of n in its bundle) across a bundle of radius R, in the plane of (p1, p2). */
export function bundleOffset(j, n, R, p1, p2) {
  const a = j * 2.399963, r = R * Math.sqrt((j + 0.5) / Math.max(1, n));
  return add3(scale3(p1, Math.cos(a) * r), scale3(p2, Math.sin(a) * r));
}
export const bundleRadius = (fibres) => 0.9 + 0.85 * Math.sqrt(fibres);
function catmull(pts, perSeg) {
  const out = [];
  for (let i = 0; i < pts.length - 1; i++) {
    const p0 = pts[Math.max(0, i - 1)], p1 = pts[i], p2 = pts[i + 1], p3 = pts[Math.min(pts.length - 1, i + 2)];
    for (let k = 0; k < perSeg; k++) {
      const t = k / perSeg, t2 = t * t, t3 = t2 * t;
      const f = (a, b, c, d) => 0.5 * (2 * b + (-a + c) * t + (2 * a - 5 * b + 4 * c - d) * t2 + (-a + 3 * b - 3 * c + d) * t3);
      out.push({ x: f(p0.x, p1.x, p2.x, p3.x), y: f(p0.y, p1.y, p2.y, p3.y), z: f(p0.z, p1.z, p2.z, p3.z) });
    }
  }
  out.push({ ...pts[pts.length - 1] });
  return out;
}
/**
 * World polyline of tract fibre j of n: from its root through the internal capsule and down the brainstem (a tight
 * bundle) to the trunk top, where it ends at its place in the trunk's bundle.
 */
export function tractFiber(j, n, R) {
  const root = tractRoots(n)[j], d = norm({ x: NERVE.junction.x - NERVE.top.x, y: NERVE.junction.y - NERVE.top.y, z: NERVE.junction.z - NERVE.top.z });
  const [p1, p2] = frameOf(d), end = add3(NERVE.top, bundleOffset(j, n, bundleRadius(n), p1, p2));
  const a = j * 2.399963, ox = Math.cos(a), oz = Math.sin(a), spread = 1.5 + 5 * Math.sqrt((j + 0.5) / n);
  const jit = () => (R ? (R() - 0.5) * 2 : 0);
  const ctrl = [
    root,
    { x: root.x * 0.45 + ox * spread * 2, y: (root.y + STEM_TOP.y) / 2 + jit(), z: (root.z + STEM_TOP.z) / 2 + oz * spread },
    { x: STEM_TOP.x + ox * spread, y: STEM_TOP.y, z: STEM_TOP.z + oz * spread },
    { x: STEM.x + ox * spread * 0.9, y: (STEM_TOP.y + STEM.y) / 2, z: (STEM_TOP.z + STEM.z) / 2 + oz * spread * 0.9 },
    end,
  ];
  return catmull(ctrl, 9);
}
/** Frame (p1, p2) across a direction (shared with the body for bundle offsets). */
export const crossFrame = frameOf;


// ------------------------------------------------------------------ the brain silhouette of this style
/**
 * The shared brain volume (brain-layout.js) with its landmarks carved deeper, so that the neuron field reads as a
 * brain and not a ball: a wide longitudinal fissure between the hemispheres (above the corpus callosum), a wide
 * lateral (Sylvian) sulcus over the temporal lobes, central and parieto-occipital sulci on the convexity, and a
 * transverse fissure that sets the cerebellum apart.
 */
export function helixBrainInside(x, y, z) {
  if (!brainInside(x, y, z)) return false;
  if (Math.abs(x) < 9 && y > 48) return false;                                   // longitudinal fissure
  if (Math.abs(x) > 44 && z > -36 && z < 76 && Math.abs(y - (30 + z * 0.22)) < 5.5) return false;   // Sylvian
  const ax = Math.abs(x);
  if (ax > 9 && y > 62 && Math.abs(z - (10 - (y - 60) * 0.32)) < 2.4 && cortexDepth(x, y, z) < 9) return false;   // central
  if (ax > 9 && y > 44 && Math.abs(z - (-64 + (y - 50) * 0.25)) < 2.2 && cortexDepth(x, y, z) < 8) return false; // parieto-occipital
  const e = 1 - (x / 74) ** 2 - ((z + 78) / 38) ** 2;                            // transverse fissure over the cerebellum
  if (e > 0 && z < -46) { const top = -4 + 30 * Math.sqrt(e); if (y > top - 1 && y < top + 6) return false; }
  return true;
}
/** Rough depth of (x, y, z) under the brain surface, along the ray from BRAIN_C (0 at the surface). */
function cortexDepth(x, y, z) {
  const dx = x - BRAIN_C.x, dy = y - BRAIN_C.y, dz = z - BRAIN_C.z, l = Math.hypot(dx, dy, dz) || 1;
  let t = l; while (t < l + 40 && brainInside(BRAIN_C.x + dx / l * t, BRAIN_C.y + dy / l * t, BRAIN_C.z + dz / l * t)) t += 1.5;
  return t - l;
}
/** Distance from BRAIN_C to the surface of helixBrainInside along a unit direction (for surfaceGrid). */
export function helixBrainSurface(dx, dy, dz) {
  const C = BRAIN_C; let last = 0, hit = false;
  for (let t = 0; t < 420; t += 2) {
    if (helixBrainInside(C.x + dx * t, C.y + dy * t, C.z + dz * t)) { last = t; hit = true; } else if (hit && t - last > 24) break;
  }
  if (!hit) return 60;
  let lo = last, hi = last + 3;
  for (let k = 0; k < 6; k++) { const m = (lo + hi) / 2; if (helixBrainInside(C.x + dx * m, C.y + dy * m, C.z + dz * m)) lo = m; else hi = m; }
  return lo;
}
/** Folding of the cortex at a point (> 0 on a gyrus crown, < 0 in a sulcus), the same noise as brainInside. */
export const cortexFold = (x, y, z) => Math.sin(x * 0.15 + Math.sin(z * 0.06) * 2.2) * Math.sin(y * 0.16 + Math.sin(x * 0.05) * 2) * Math.sin(z * 0.14 + Math.sin(y * 0.07) * 2.4);

// ------------------------------------------------------------------ neurons
export function randDir(R) {
  for (;;) { const d = { x: R() * 2 - 1, y: R() * 2 - 1, z: R() * 2 - 1 }, l = Math.hypot(d.x, d.y, d.z); if (l <= 1 && l > 0.1) return { x: d.x / l, y: d.y / l, z: d.z / l }; }
}
const perpTo = (R, d) => { for (;;) { const p = cross(d, randDir(R)); if (Math.hypot(p.x, p.y, p.z) > 0.2) return norm(p); } };
/** Rotates unit vector d towards unit vector axis-perpendicular p by angle a. */
const turn = (d, p, a) => norm(add({ x: d.x * Math.cos(a), y: d.y * Math.cos(a), z: d.z * Math.cos(a) }, p, Math.sin(a)));

/**
 * Somas, spaced out: `cortex` share of them in the outer shell (0.78..0.93 of the surface radius, pyramidal cells),
 * the rest deeper (stellate). No two somas closer than `minGap`. radiusAt(dx, dy, dz) = surface distance from
 * BRAIN_C; inside(x, y, z) tells if a point is in the brain. Returns [{ p, d, depth, lobe, cortex }].
 */
export function neuronSomas(R, n, radiusAt, inside, { cortex = 0.6, minGap = 14 } = {}) {
  const out = [];
  let guard = 0, gap = minGap;
  while (out.length < n && guard++ < n * 60) {
    if (guard % (n * 15) === 0) gap *= 0.85;              // too crowded: relax the spacing a little
    const d = randDir(R), isC = out.length < n * cortex;
    const depth = isC ? 0.78 + R() * 0.15 : 0.28 + Math.pow(R(), 0.8) * 0.45;
    const r = radiusAt(d.x, d.y, d.z) * depth;
    const p = { x: BRAIN_C.x + d.x * r, y: BRAIN_C.y + d.y * r, z: BRAIN_C.z + d.z * r };
    if (!inside(p.x, p.y, p.z)) continue;
    if (out.some((o) => Math.hypot(o.p.x - p.x, o.p.y - p.y, o.p.z - p.z) < gap)) continue;
    out.push({ p, d, depth, lobe: lobeOfDir(d), cortex: isC });
  }
  return out;
}

/**
 * One tapering, gently curved branch and its sub-branches. Returns into `out.branches` [{ pts, w, arc, level }]
 * (pts and w per point, arc = path distance from the soma) and into `out.tips` the ends of the last level.
 */
function growBranch(R, out, p, d, { len, w0, level, levels, arc, pieces, taper, shrink, spread, forks }) {
  const bendAxis = perpTo(R, d), bend = (R() - 0.5) * 0.9 / pieces;
  const pts = [p], w = [w0], arcs = [arc];
  let q = p, dd = d, a = arc;
  for (let k = 1; k <= pieces; k++) {
    dd = turn(dd, perpTo(R, dd), (R() - 0.5) * 0.22);
    dd = turn(dd, bendAxis, bend);
    const l = len / pieces; q = add(q, dd, l); a += l;
    pts.push(q); w.push(w0 * (1 - (1 - taper) * k / pieces)); arcs.push(a);
  }
  out.branches.push({ pts, w, arc: arcs, level });
  if (level + 1 >= levels) { out.tips.push({ p: q, arc: a, d: dd }); return; }
  const n = forks ?? 2, side = perpTo(R, dd);
  for (let c = 0; c < n; c++) {
    const rot = turn(side, cross(dd, side), (c / n) * Math.PI * 2 + (R() - 0.5) * 0.6);
    const child = turn(dd, rot, spread * (0.7 + R() * 0.5));
    growBranch(R, out, q, child, { len: len * shrink * (0.85 + R() * 0.3), w0: w[w.length - 1] * 0.82, level: level + 1, levels, arc: a,
      pieces: Math.max(2, pieces - 1), taper, shrink, spread, forks: 2 });
  }
}

/**
 * Morphology of one neuron. kind 'pyramidal': an apical dendrite toward the surface (outward `out`) ending in a tuft,
 * 3-6 basal dendrites spreading sideways and down; 'stellate': 4-7 dendrites radiating in all directions.
 * Every primary dendrite branches `levels - 1` times (2 or 3 levels in all). Widths taper along each branch and
 * children start thinner than their parent ends. Returns { kind, somaR, primaries, branches, tips }.
 */
export function neuronMorph(R, p, out, { kind = 'pyramidal', scale = 1, levels = 3, apical = null } = {}) {
  const res = { kind, somaR: (kind === 'pyramidal' ? 2.6 : 1.8) * scale, primaries: 0, branches: [], tips: [] };
  const o = norm(out);
  const grow = (d, len, w0, pieces, lv = levels) => { res.primaries++; growBranch(R, res, p, d, { len, w0, level: 0, levels: lv, arc: 0, pieces, taper: 0.6, shrink: 0.7, spread: 0.62 }); };
  if (kind === 'pyramidal') {
    const al = (22 + R() * 10) * scale;
    grow(turn(o, perpTo(R, o), (R() - 0.5) * 0.25), apical != null ? Math.min(al, apical) : al, 1.9 * scale, 5);
    const nb = 3 + ((R() * 4) | 0);                     // basal: 3..6, so 4..7 primaries in all
    for (let j = 0; j < nb; j++) {
      const lateral = turn(perpTo(R, o), o, -0.35 - R() * 0.6);
      grow(lateral, (11 + R() * 7) * scale, 1.35 * scale, 4);
    }
  } else {
    const nd = 4 + ((R() * 4) | 0);
    for (let j = 0; j < nd; j++) grow(randDir(R), (8 + R() * 6) * scale, 1.1 * scale, 3, Math.max(2, levels - 1 + (R() < 0.4 ? 1 : 0)));
  }
  return res;
}

/**
 * Axon from soma p to target: a smooth curve sampled every `step`, pulled a little toward the brain centre.
 * Segments: an initial bare stretch, then myelin sheaths (`node` long) and short bare gaps (nodes of Ranvier)
 * in turn. Returns { pts, arc, myelin: [bool per segment], length }.
 */
export function axonRoute(R, p, target, { node = 5, gap = 1.4, step = 1.2, initial = 3, bow = 0.22 } = {}) {
  const mid = { x: (p.x + target.x) / 2, y: (p.y + target.y) / 2, z: (p.z + target.z) / 2 };
  const ctl = { x: mid.x + (BRAIN_C.x - mid.x) * bow + (R() - 0.5) * 8, y: mid.y + (BRAIN_C.y - mid.y) * bow + (R() - 0.5) * 8, z: mid.z + (BRAIN_C.z - mid.z) * bow + (R() - 0.5) * 8 };
  const at = (t) => { const u = 1 - t; return { x: u * u * p.x + 2 * u * t * ctl.x + t * t * target.x, y: u * u * p.y + 2 * u * t * ctl.y + t * t * target.y, z: u * u * p.z + 2 * u * t * ctl.z + t * t * target.z }; };
  let L = 0, prev = p;
  for (let k = 1; k <= 32; k++) { const q = at(k / 32); L += Math.hypot(q.x - prev.x, q.y - prev.y, q.z - prev.z); prev = q; }
  const n = Math.max(2, Math.ceil(L / step)), pts = [p], arc = [0], myelin = [];
  let a = 0;
  for (let k = 1; k <= n; k++) {
    const q = k === n ? { ...target } : at(k / n); a += Math.hypot(q.x - pts[k - 1].x, q.y - pts[k - 1].y, q.z - pts[k - 1].z);
    pts.push(q); arc.push(a);
    const m = (a + arc[k - 1]) / 2;                     // where the middle of this segment falls in the pattern
    myelin.push(m > initial && ((m - initial) % (node + gap)) < node);
  }
  return { pts, arc, myelin, length: a };
}

/**
 * Synapses: for each neuron (axon sample points `from`), the nearest dendrite tip of another neuron within maxDist.
 * neurons: [{ axonPts: [p], tips: [{ p }] }]. Returns [{ from, at: axon point index, to, tip }] (at most `per` each).
 */
export function findSynapses(neurons, { maxDist = 26, per = 2 } = {}) {
  const tips = [];
  neurons.forEach((n, i) => n.tips.forEach((t, k) => tips.push({ i, k, p: t.p })));
  const out = [];
  neurons.forEach((n, i) => {
    const used = new Set(), cand = [];
    const pts = n.axonPts;
    for (let a = Math.min(pts.length - 1, 3); a < pts.length; a += Math.max(2, (pts.length / 6) | 0)) {
      const q = pts[a];
      let best = null, bd = maxDist;
      for (const t of tips) {
        if (t.i === i || used.has(t.i)) continue;
        const d = Math.hypot(t.p.x - q.x, t.p.y - q.y, t.p.z - q.z);
        if (d < bd) { bd = d; best = t; }
      }
      if (best) cand.push({ from: i, at: a, to: best.i, tip: best.k, d: bd });
    }
    cand.sort((x, y) => x.d - y.d);
    for (const c of cand) { if (out.filter((o) => o.from === i).length >= per || used.has(c.to)) continue; used.add(c.to); out.push({ from: c.from, at: c.at, to: c.to, tip: c.tip }); }
  });
  return out;
}
/** Delay (s) of a neuron in an action potential that starts at the hub: farther neurons fire later. */
export const fireDelay = (p) => Math.hypot(p.x - BRAIN_HUB.x, p.y - BRAIN_HUB.y, p.z - BRAIN_HUB.z) / 190;

// ------------------------------------------------------------------ labels
/**
 * Screen-space label layout that never overlaps. items: [{ id, y (anchor, px), side: -1 | 1, priority }].
 * Each side is a column; it holds at most floor((bottom - top) / minGap) + 1 labels, picked by priority (ties: lower
 * index first), then spread so that neighbours are at least minGap apart, each as close to its anchor as possible.
 * Items whose anchor is outside [top - margin, bottom + margin] are dropped. Returns [{ id, y, side, anchor }].
 */
export function layoutLabels(items, { top = 0, bottom = 600, minGap = 18, margin = 40 } = {}) {
  const out = [];
  const cap = Math.max(0, Math.floor((bottom - top) / minGap) + 1);
  for (const side of [-1, 1]) {
    const col = items.map((it, i) => ({ ...it, i })).filter((it) => it.side === side && it.y >= top - margin && it.y <= bottom + margin);
    col.sort((a, b) => (b.priority - a.priority) || (a.i - b.i));
    const kept = col.slice(0, cap).sort((a, b) => (a.y - b.y) || (a.i - b.i));
    const y = kept.map((k) => Math.min(bottom, Math.max(top, k.y)));
    for (let i = 1; i < y.length; i++) y[i] = Math.max(y[i], y[i - 1] + minGap);
    if (y.length && y[y.length - 1] > bottom) {
      y[y.length - 1] = bottom;
      for (let i = y.length - 2; i >= 0; i--) y[i] = Math.min(y[i], y[i + 1] - minGap);
    }
    kept.forEach((k, i) => out.push({ id: k.id, y: y[i], side, anchor: k.y }));
  }
  return out;
}

/**
 * Tags next to their ganglia on screen, never overlapping each other nor another ganglion. items: { id, x, y, r
 * (ganglion disc radius, px), w, h (tag size, px), priority }. Tags are placed by priority: right of the ganglion,
 * else left, else a little above / below on either side; a tag that fits nowhere is left out.
 * Returns [{ id, x, y, side }]: x the tag's inner edge (side 1: its left edge, -1: its right edge), y its middle.
 */
export function placeTags(items, { W = Infinity, H = Infinity, gap = 8, pad = 3 } = {}) {
  const out = [], rects = [];
  const hitsRect = (a) => rects.some((b) => a.x0 < b.x1 + pad && a.x1 > b.x0 - pad && a.y0 < b.y1 + pad && a.y1 > b.y0 - pad);
  const hitsDisc = (a, self) => items.some((g) => g !== self && (() => {
    const cx = Math.max(a.x0, Math.min(g.x, a.x1)), cy = Math.max(a.y0, Math.min(g.y, a.y1));
    return Math.hypot(cx - g.x, cy - g.y) < g.r;
  })());
  const order = items.map((it, i) => ({ it, i })).sort((a, b) => (b.it.priority - a.it.priority) || (a.i - b.i));
  for (const { it } of order) {
    const dy = it.h * 1.15, tries = [];
    for (const k of [0, -1, 1, -2, 2, -3, 3, -4, 4]) for (const side of [1, -1]) tries.push({ side, y: it.y + k * dy, x: it.x + side * (it.r + gap + Math.abs(k) * 2) });
    for (const c of tries) {
      const a = c.side > 0 ? { x0: c.x, x1: c.x + it.w } : { x0: c.x - it.w, x1: c.x };
      a.y0 = c.y - it.h / 2; a.y1 = c.y + it.h / 2;
      if (a.x0 < 0 || a.x1 > W || a.y0 < 0 || a.y1 > H || hitsRect(a) || hitsDisc(a, it)) continue;
      rects.push(a); out.push({ id: it.id, x: c.x, y: c.y, side: c.side }); break;
    }
  }
  return out;
}
