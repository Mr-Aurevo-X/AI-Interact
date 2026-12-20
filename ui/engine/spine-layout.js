// Pure layout of the spine (no three.js or DOM), tested by tests/js/spine-layout.test.mjs:
// neck and spine (7 cervical, 12 thoracic, lumbar beyond), the shape of each vertebra
// (body, arch around the cord, transverse and spinous processes, disc gap) and the spinal cord.
//
// One project = one vertebra, from the first thoracic one down (most used first). A vertebra without a
// project is still drawn, unlit. The memories themselves live in the hippocampus (hippo-layout.js).
import { STEM_TOP } from './brain-layout.js';

export const MAX_PROJECTS = 48;
export const PART_CORD = 60;          // "part" indices (shader uniforms): vertebrae 0..54, cord 60 (always lit)
export const PART_HIPPO = [61, 62];   // left and right hippocampus (+ fornix): warm, always lit
export const PARTS = 64;
const STEM_Y = -82, STEM_Z = -44, TAIL_K = 0.0024, TAIL_LEN = 46;

const bump = (s, c, w) => Math.exp(-(((s - c) / w) ** 2));
const clampN = (n) => Math.max(0, Math.min(MAX_PROJECTS, Number.isFinite(n) ? Math.floor(n) : 0));

/** Depth (z) of the spine axis at height y (cervical, thoracic, lumbar curves). */
export function spineZ(y, sk) {
  // S-shaped like a real spine: cervical lordosis (forward), thoracic kyphosis (back), lumbar lordosis (forward),
  // then the sacrum tucks back. The bends scale with the length of their region (same slopes whatever the
  // number of vertebrae), and the tail curl always has the same shape, starting a fixed length above its end.
  const kC = sk.kC ?? 1, kT = sk.kT ?? 1, curl0 = sk.curl0 ?? sk.T_BOT + 20;
  return STEM_Z + 13 * kC * bump(y, sk.C_TOP - sk.C_LEN * 0.55, sk.C_LEN * 0.55)
    - 22 * kT * bump(y, sk.C_BOT - sk.T_LEN * 0.5, sk.T_LEN * 0.62)
    + 10 * bump(y, sk.T_BOT - sk.L_LEN * 0.3, Math.max(30, sk.L_LEN * 0.3))
    - TAIL_K * Math.max(0, curl0 - y) ** 2;   // the lower spine sweeps back and curls like a tail
}

/** Tilt (radians, around x) of the spine axis at height y: the vertebrae follow the curve. */
function tiltAt(y, sk) {
  return Math.atan((spineZ(y + 1, sk) - spineZ(y - 1, sk)) / 2);
}

/** Rotates p around the x axis through the center of vertebra v by v.tilt (local frame -> world). */
export function tiltPoint(v, p) {
  const c = Math.cos(v.tilt), s = Math.sin(v.tilt), ly = p.y - v.y, lz = p.z - v.z;
  return { x: p.x, y: v.y + ly * c - lz * s, z: v.z + ly * s + lz * c };
}

/** Inverse of tiltPoint (world -> local frame of vertebra v). */
export function untiltPoint(v, p) {
  const c = Math.cos(v.tilt), s = Math.sin(v.tilt), ly = p.y - v.y, lz = p.z - v.z;
  return { x: p.x, y: v.y + ly * c + lz * s, z: v.z - ly * s + lz * c };
}

/** Nominal spans (height) of the N = 19 + nL vertebrae, top to bottom: one smooth size profile for the whole column. */
function spans(nL) {
  const N = 19 + nL, LEN = 44 + 160 + Math.max(9, Math.min(17, 170 / nL)) * nL;
  // small at the neck, growing down the back, and the last vertebrae shrinking like the bones of a tail
  // (down to ~45%). Height and width follow it together.
  const smooth = (t) => { t = Math.max(0, Math.min(1, t)); return t * t * (3 - 2 * t); };
  const f = Array.from({ length: N }, (_, i) => (0.5 + 0.8 * smooth(i / (N - 1) / 0.8)) * (1 - 0.55 * smooth((i - (N - 9)) / 8)));
  const sum = f.reduce((a, b) => a + b, 0);
  return f.map((x) => LEN * x / sum);
}
const sumFrom = (a, i) => a.slice(i).reduce((s, x) => s + x, 0);
// reference column (5 lumbar vertebrae, up to 17 projects): length of the tail curl, of the neck and of the back
const SP5 = spans(5), TAIL_REF = sumFrom(SP5, 19) + 20 + TAIL_LEN;
const C_REF = sumFrom(SP5.slice(0, 7), 0), T_REF = sumFrom(SP5.slice(7, 19), 0);

/** Skeleton for n projects (clamped to 0..40). All lengths in world units. */
export function skeleton(nIn) {
  const n = clampN(nIn);
  const nL = Math.max(5, n - 12), N = 19 + nL, C_TOP = STEM_Y + 10, sp = spans(nL);
  const sk = { n, nL, C_TOP, kC: sumFrom(sp.slice(0, 7), 0) / C_REF, kT: sumFrom(sp.slice(7, 19), 0) / T_REF, verts: [] };
  const marks = (top) => {
    const C_BOT = top[7], T_BOT = top[19], L_BOT = top[N];
    Object.assign(sk, { C_LEN: C_TOP - C_BOT, C_BOT, T_LEN: C_BOT - T_BOT, T_BOT, L_LEN: T_BOT - L_BOT, L_BOT, bottom: L_BOT - TAIL_LEN - 40 });
    // the tail curl has the same length (hence depth and end tilt) for every column: bounded framing
    sk.curl0 = Math.min(T_BOT + 20, L_BOT - TAIL_LEN + TAIL_REF);
  };
  // first pass: spans along y; then spans along the curve (arc length), so that tilted vertebrae keep even gaps
  let top = [C_TOP];
  for (let i = 0; i < N; i++) top.push(top[i] - sp[i]);
  for (let pass = 0; pass < 4; pass++) {
    marks(top);
    const next = [C_TOP];
    for (let i = 0; i < N; i++) { const t = Math.tan(tiltAt(next[i] - sp[i] / 2, sk)); next.push(next[i] - sp[i] / Math.sqrt(1 + t * t)); }
    top = next;
  }
  marks(top);
  for (let i = 0; i < N; i++) {
    const kind = i < 7 ? 'C' : i < 19 ? 'T' : 'L', y = (top[i] + top[i + 1]) / 2, r = sp[i] * 1.3;
    const z = spineZ(y, sk), project = kind !== 'C' && i - 7 < n ? i - 7 : -1;
    const v = { kind, y, r, z, sp: sp[i], h: sp[i] * 0.3, tilt: tiltAt(y, sk), part: i, project };
    v.body = tiltPoint(v, { x: 0, y, z: z + r * 1.15 });
    sk.verts.push(v);
  }
  return sk;
}

/** Anchor of project p: { kind: 'T' | 'L', vert }; null outside the skeleton. */
export function projectAnchor(sk, p) {
  if (!(p >= 0 && p < sk.n)) return null;
  const vert = sk.verts[7 + p];
  return { kind: vert.kind, vert };
}

/**
 * Shape of a vertebra, in world units:
 *   body: { c, rb, h }   cylinder in front of the cord (center, radius, half-height)
 *   canal                radius of the hole the cord runs through
 *   arch: [p]            arc around the cord, from the left pedicle to the right one, through the lamina
 *   pedicles: [[a, b]]   body -> arch, left then right
 *   transverse: [[a, b]] left then right process
 *   spinous: [a, b]      backward and downward process
 */
export function vertebraShape(v) {
  const { y, z, r, sp } = v, canal = Math.max(4.5, r * 0.45), ra = canal + Math.max(1.5, r * 0.12);
  const at = (deg, rad = ra, dy = 0) => { const t = deg * Math.PI / 180; return { x: rad * Math.sin(t), y: y + dy, z: z + rad * Math.cos(t) }; };
  const arch = [];
  for (let k = 0; k <= 12; k++) { const deg = -60 - k * 20; arch.push(at(deg, ra * (1 + 0.08 * bump(deg, -180, 50)))); }
  const back = z + r * 1.15 - r * 0.8;
  const pedicles = [-1, 1].map((s) => [{ x: s * r * 0.42, y, z: back + 0.5 }, at(s * 60)]);
  const reach = v.kind === 'C' ? 1.5 : v.kind === 'L' ? 2.3 : 1.9;
  const transverse = [-1, 1].map((s) => [at(s * 100), { x: s * r * reach, y: y + 1, z: z - r * 0.45 }]);
  const spinous = [at(180, ra * 1.05), { x: 0, y: y - sp * 0.55, z: z - ra * 0.3 - r * (v.kind === 'C' ? 1.3 : 1.9) }];
  const T = (p) => tiltPoint(v, p), TT = (seg) => seg.map(T);
  return { body: { c: { ...v.body }, rb: r * 0.8, h: v.h }, canal, arch: arch.map(T), pedicles: pedicles.map(TT), transverse: transverse.map(TT), spinous: TT(spinous) };
}

/** Axis of the spinal cord: from the top of the brainstem, down the canal, to below the last vertebra. */
export function cordPoints(sk) {
  const pts = [{ ...STEM_TOP }, { x: 0, y: -28, z: -36 }, { x: 0, y: -52, z: -40 }];
  for (let y = sk.C_TOP; y > sk.L_BOT + 6; y -= 14) pts.push({ x: 0, y, z: spineZ(y, sk) });
  for (let y = sk.L_BOT - 4; y >= sk.L_BOT - TAIL_LEN; y -= 10) pts.push({ x: 0, y, z: spineZ(y, sk) });
  return pts;
}

/** End of the tail (bottom of the cord) and its downward direction: where the fiber-optic filaments sprout. */
export function tailEnd(sk) {
  const y = sk.L_BOT - TAIL_LEN, p = { x: 0, y, z: spineZ(y, sk) };
  const dz = spineZ(y - 1, sk) - spineZ(y + 1, sk), n = Math.hypot(2, dz);
  return { p, dir: { x: 0, y: -2 / n, z: dz / n } };
}

/**
 * Stable memory slots per project: a memory keeps its slot as long as it exists;
 * a new one takes the lowest free slot (first seen, first served; ordered by id on the first call).
 */
export function createSlotAllocator() {
  const byKey = new Map();          // key -> Map(id -> slot)
  const table = (key) => { let t = byKey.get(key); if (!t) { t = new Map(); byKey.set(key, t); } return t; };
  const lowestFree = (t) => { const used = new Set(t.values()); let s = 0; while (used.has(s)) s++; return s; };
  return {
    assign(key, ids) {
      const t = table(key), want = new Set(ids);
      for (const id of [...t.keys()]) if (!want.has(id)) t.delete(id);
      for (const id of [...want].sort()) if (!t.has(id)) t.set(id, lowestFree(t));
      return new Map(t);
    },
    add(key, id) { const t = table(key); if (!t.has(id)) t.set(id, lowestFree(t)); return t.get(id); },
  };
}

/** Screen pixels of spine per project label: fewer labels when the spine is small on screen. */
export const SPINE_LABEL_PITCH = 44;
/** How many project labels the spine shows for `spanPx` pixels of spine on screen (`n` projects, at least `min`). */
export function spineLabelBudget(spanPx, n, min = 6) {
  return Math.max(0, Math.min(n, Math.max(min, Math.floor((Number(spanPx) || 0) / SPINE_LABEL_PITCH))));
}
/** The `budget` items with the highest priority (ties: the first), in their original order. items: { priority }. */
export function topByPriority(items, budget) {
  const keep = new Set(items.map((it, i) => ({ p: it.priority, i })).sort((a, b) => (b.p - a.p) || (a.i - b.i)).slice(0, Math.max(0, budget)).map((o) => o.i));
  return items.filter((_, i) => keep.has(i));
}
