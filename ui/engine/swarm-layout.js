// Pure layout of the "Swarm" style (no three.js): the swarm lives in the brain volume, the projects are hives on a
// band of a shell around it (they orbit slowly around the vertical axis), the memories are queen motes inside
// their hive. Streams of particles fly between the brain and a hive along an arc that bows outwards.
// The shader twins of streamPoint / streamPhase / compactCurve are in swarm-mat.js (SWARM_GLSL).
import { BRAIN_C, brainInside } from './brain-layout.js';

export const SWARM = {
  shell: 230,          // distance of the hive band from the brain centre
  lo: -0.62, hi: 0.5,  // elevation band (radians) of the hives
  squashY: 0.72,       // the band is flattened vertically
  squashZ: 0.86,       // and a bit in depth (the brain is longer than it is wide)
  orbit: 0.022,        // rad/s, the hives turn around the brain
  lift: 0.32,          // how much a stream bows outwards
  hold: 0.7,           // seconds a stream stays around its target
  backK: 1.3,          // the way back takes this many travel times
  compactLen: 3.2,     // seconds of the compaction contraction + re-bloom
};
export const GOLDEN = Math.PI * (3 - Math.sqrt(5));
const frac = (x) => x - Math.floor(x);
const smooth = (a, b, x) => { const t = Math.min(1, Math.max(0, (x - a) / (b - a))); return t * t * (3 - 2 * t); };

/** Radius of a hive holding `count` memories. */
export const hiveRadius = (count) => 7 + Math.sqrt(Math.max(1, count)) * 3.2;

/**
 * Seats of the hives, one per project, index k stays at the same place whatever follows it.
 * counts: memories per hive. Returns [{ x, y, z, r }] (unrotated: orbitY turns them).
 */
export function hiveSeats(counts, { shell = SWARM.shell } = {}) {
  // a Fibonacci lattice of HIVE_SLOTS seats over the band, visited in a scrambled order (stride coprime with the
  // slot count): the first hives already spread all around the brain, and each index keeps its seat
  return counts.map((n, k) => {
    const j = (k * HIVE_STRIDE) % HIVE_SLOTS;
    const e = Math.asin(Math.sin(SWARM.lo) + (Math.sin(SWARM.hi) - Math.sin(SWARM.lo)) * (j + 0.5) / HIVE_SLOTS);
    const a = j * GOLDEN + 0.6, r = hiveRadius(n);
    return { x: BRAIN_C.x + Math.cos(e) * Math.sin(a) * shell, y: BRAIN_C.y + Math.sin(e) * shell * SWARM.squashY, z: BRAIN_C.z + Math.cos(e) * Math.cos(a) * shell * SWARM.squashZ, r };
  });
}
export const HIVE_SLOTS = 32, HIVE_STRIDE = 13;

/** p turned by angle a around the vertical axis through the brain centre. */
export function orbitY(p, a, c = BRAIN_C) {
  const s = Math.sin(a), co = Math.cos(a), x = p.x - c.x, z = p.z - c.z;
  return { x: c.x + x * co + z * s, y: p.y, z: c.z - x * s + z * co };
}

/** Offset of the k-th of n queen motes inside a hive of radius r (Fibonacci sphere, inner shells for big hives). */
export function queenOffset(k, n, r) {
  const y = 1 - 2 * (k + 0.5) / n, rr = Math.sqrt(Math.max(0, 1 - y * y)), th = k * GOLDEN;
  const l = r * (n > 12 ? (k % 2 ? 0.5 : 0.78) : 0.7);
  return { x: Math.cos(th) * rr * l, y: y * l, z: Math.sin(th) * rr * l };
}

/** n home positions in the brain volume (Float32Array xyz), a `shell` share of them just under the surface. */
export function swarmHomes(R, n, radiusAt, { shell = 0.35 } = {}) {
  const out = new Float32Array(n * 3);
  for (let i = 0, guard = 0; i < n && guard < n * 40; guard++) {
    let d;
    for (;;) { d = { x: R() * 2 - 1, y: R() * 2 - 1, z: R() * 2 - 1 }; const l = Math.hypot(d.x, d.y, d.z); if (l <= 1 && l > 0.05) { d.x /= l; d.y /= l; d.z /= l; break; } }
    const f = R() < shell ? 0.84 + R() * 0.12 : Math.cbrt(R()) * 0.88;
    const r = radiusAt(d.x, d.y, d.z) * f, x = BRAIN_C.x + d.x * r, y = BRAIN_C.y + d.y * r, z = BRAIN_C.z + d.z * r;
    if (!brainInside(x, y, z)) continue;
    out[i * 3] = x; out[i * 3 + 1] = y; out[i * 3 + 2] = z; i++;
  }
  return out;
}

/** Point at f (0..1) of the arc from a to b; the control point is pushed away from the brain centre. */
export function streamPoint(a, b, f, lift = SWARM.lift) {
  const m = { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2, z: (a.z + b.z) / 2 };
  let o = { x: m.x - BRAIN_C.x, y: m.y - BRAIN_C.y, z: m.z - BRAIN_C.z };
  const ol = Math.hypot(o.x, o.y, o.z) || 1, L = Math.hypot(b.x - a.x, b.y - a.y, b.z - a.z);
  o = { x: o.x / ol, y: o.y / ol + 0.35, z: o.z / ol };
  const c = { x: m.x + o.x * L * lift, y: m.y + o.y * L * lift, z: m.z + o.z * L * lift };
  const u = 1 - f;
  return { x: u * u * a.x + 2 * u * f * c.x + f * f * b.x, y: u * u * a.y + 2 * u * f * c.y + f * f * b.y, z: u * u * a.z + 2 * u * f * c.z + f * f * b.z };
}

/** Phase of a streaming particle: go 0..1 on the way out, hold, back 0..1 on the way home. stagger in seconds. */
export function streamPhase(t, t0, travel, stagger) {
  const dt = t - t0 - stagger;
  if (dt <= 0) return { go: 0, back: 0 };
  const go = smooth(0, 1, dt / travel);
  const back = smooth(0, 1, (dt - travel - SWARM.hold) / (travel * SWARM.backK));
  return { go, back };
}

/** Compaction at time t (s) after it: the swarm contracts to a point, then re-blooms (bloom: the burst outwards). */
export function compactCurve(t) {
  if (t < 0 || t > SWARM.compactLen) return { contract: 0, bloom: 0 };
  const contract = smooth(0, 0.7, t) * (1 - smooth(0.95, 1.7, t));
  const bloom = Math.exp(-Math.pow((t - 1.45) / 0.45, 2)) * (1 - smooth(SWARM.compactLen - 0.6, SWARM.compactLen, t));
  return { contract, bloom };
}

/** Radius of the hive of a project without memories: small and pale. */
export const EMPTY_HIVE_R = 5.5;
const GROUP_GAP = 0.16;                       // radians between two neighbouring groups
const ROW_E = { 1: [0.04], 2: [0.2, -0.16], 3: [0.34, 0.02, -0.3], 4: [0.42, 0.14, -0.14, -0.42] };
const COL_PAD = 16;

/**
 * Seats of the hives grouped by folder: the hives of one group sit side by side on the band, in columns of up to
 * three (four when the band is full), and the groups follow each other around the brain with a gap between them.
 * entries: [{ group, r }] in display order (a group's members are contiguous). Returns
 * { seats: [{ x, y, z, r }], groups: [{ key, members, az, top }] } (unrotated: orbitY turns them; az in radians,
 * top = highest elevation used by the group).
 */
export function groupedHiveSeats(entries, { shell = SWARM.shell, az0 = 0.6 } = {}) {
  const groups = [];
  entries.forEach((e, i) => {
    const last = groups[groups.length - 1];
    if (last && last.key === e.group) last.members.push(i); else groups.push({ key: e.group, members: [i] });
  });
  const ref = shell * 0.92, gaps = groups.length > 1 ? GROUP_GAP * groups.length : 0;
  const columns = (G, rows) => {
    const cols = [];
    for (let i = 0; i < G.members.length; i += rows) cols.push(G.members.slice(i, i + rows));
    return cols.map((c) => ({ members: c, w: Math.max(...c.map((m) => entries[m].r * 2)) + COL_PAD }));
  };
  let rows = 3, layout;
  for (;;) {
    layout = groups.map((G) => { const cols = columns(G, Math.min(rows, G.members.length)); return { G, cols, span: cols.reduce((a, c) => a + c.w, 0) / ref }; });
    if (rows >= 4 || layout.reduce((a, L) => a + L.span, 0) + gaps <= Math.PI * 2) break;
    rows++;
  }
  const sum = layout.reduce((a, L) => a + L.span, 0);
  // the columns share the whole band (squeezed when it is full, spread up to 2.5x when not), fixed gaps between groups
  const fit = Math.min(2.5, (Math.PI * 2 - gaps) / Math.max(1e-6, sum));
  const gap = groups.length > 1 ? Math.max(GROUP_GAP, (Math.PI * 2 - sum * fit) / groups.length) : 0;
  const seats = new Array(entries.length), out = [];
  let az = az0;
  for (const L of layout) {
    const start = az;
    let top = -Infinity;
    for (const c of L.cols) {
      const w = c.w / ref * fit, a = az + w / 2, es = ROW_E[c.members.length];
      c.members.forEach((m, j) => {
        const e = es[j], r = entries[m].r;
        top = Math.max(top, e);
        seats[m] = { x: BRAIN_C.x + Math.cos(e) * Math.sin(a) * shell, y: BRAIN_C.y + Math.sin(e) * shell * SWARM.squashY, z: BRAIN_C.z + Math.cos(e) * Math.cos(a) * shell * SWARM.squashZ, r };
      });
      az += w;
    }
    out.push({ key: L.G.key, members: L.G.members, az: (start + az) / 2, top });
    az += gap;
  }
  return { seats, groups: out };
}

/** Anchor of a group's name: above the group's top row on the band (unrotated). */
export function groupAnchor(G, shell = SWARM.shell) {
  const e = G.top + 0.3;
  return { x: BRAIN_C.x + Math.cos(e) * Math.sin(G.az) * shell, y: BRAIN_C.y + Math.sin(e) * shell * SWARM.squashY, z: BRAIN_C.z + Math.cos(e) * Math.cos(G.az) * shell * SWARM.squashZ };
}
