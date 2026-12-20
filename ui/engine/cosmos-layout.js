// Pure layout of the Circuit style's "cosmos" (no three.js or DOM), tested by tests/js/cosmos-layout.test.mjs.
// Claude's memory as constellations around the circuit-board brain: one constellation per project folder (the
// temporary session folders of the desktop app are merged into one), one star per memory, faint links between the
// stars of a constellation, a PCB bus from the brain surface out to each constellation; the context ring below.
import { BRAIN_C, brainSurface } from './brain-layout.js';

export const MAX_CONSTELLATIONS = 48;
export const SCRATCH_LABEL = 'Sessions without folder';
/** Context ring: centred under the brain, horizontal. */
export const RING = { y: -98, r: 150 };

/** Slug of a temporary session folder of the Claude desktop app (…\scratch-workspaces\…). */
export const isScratchSlug = (slug) => /scratch-workspaces/i.test(String(slug ?? ''));

/**
 * projects: [{ slug, label, count }] in spine order. Returns
 *   groups: [{ key, label, scratch, members: [project index], count, primary }]   (first-appearance order)
 *   of:     [{ group, sub, subs }] per project (sub = rank inside a merged constellation)
 */
export function constellationGroups(projects) {
  const groups = [], of = [], byKey = new Map();
  (projects || []).forEach((p, i) => {
    const scratch = isScratchSlug(p.slug), key = scratch ? '~scratch' : String(p.slug);
    let g = byKey.get(key);
    if (!g) { g = { key, label: scratch ? SCRATCH_LABEL : String(p.label ?? p.slug), scratch, members: [], count: 0, primary: i }; byKey.set(key, g); groups.push(g); }
    g.members.push(i);
    const c = Math.max(0, Number(p.count) || 0);
    if (c > (Number(projects[g.primary].count) || 0)) g.primary = i;
    g.count += c;
  });
  const gi = new Map(groups.map((g, k) => [g, k]));
  (projects || []).forEach((p, i) => {
    const g = byKey.get(isScratchSlug(p.slug) ? '~scratch' : String(p.slug));
    of[i] = { group: gi.get(g), sub: g.members.indexOf(i), subs: g.members.length };
  });
  return { groups, of };
}

// ------------------------------------------------------------------ constellation slots
const GOLDEN = Math.PI * (3 - Math.sqrt(5));
const norm = (v) => { const l = Math.hypot(v.x, v.y, v.z) || 1; return { x: v.x / l, y: v.y / l, z: v.z / l }; };
/**
 * Slot centres: candidates on a Fibonacci sphere (the cone above the context ring and straight above removed), each
 * at two distances from the brain, elevation flattened; then farthest-point order on the final positions, so any
 * number of constellations spreads evenly around the brain. The first sits beside the brain as seen from the
 * initial 3/4 view (camera toward +x +z), never in front of it. Kept close (300-360) so the buses stay short.
 */
const SLOT_R = [300, 360];
const SLOT_CENTERS = (() => {
  const N = 160, cand = [];
  for (let i = 0; i < N; i++) {
    const y = 1 - (i + 0.5) / N * 2, r = Math.sqrt(1 - y * y), a = i * GOLDEN;
    if (y < -0.5 || y > 0.86) continue;                  // below: the ring; straight above: framing
    const d = { x: Math.cos(a) * r, y, z: Math.sin(a) * r };
    for (const R of SLOT_R) {
      let c = { x: d.x * R, y: d.y * R * 0.62, z: d.z * R };
      const l = Math.hypot(c.x, c.y, c.z), u = norm(c), min = brainSurface(u.x, u.y, u.z) + 130;
      if (l < min) c = { x: u.x * min, y: u.y * min, z: u.z * min };
      const p = { x: BRAIN_C.x + c.x, y: BRAIN_C.y + c.y, z: BRAIN_C.z + c.z };
      if (Math.abs(p.y - RING.y) < 70 && Math.abs(Math.hypot(p.x, p.z) - RING.r) < 80) continue;   // clear of the ring
      cand.push({ p, d });
    }
  }
  const dist = (a, b) => Math.hypot(a.x - b.x, a.y - b.y, a.z - b.z);
  let first = 0, best = -Infinity;
  cand.forEach(({ d }, i) => { const s = d.z * 0.81 - d.x * 0.58 - Math.abs(d.y); if (s > best) { best = s; first = i; } });
  const out = [cand[first].p], left = cand.filter((_, i) => i !== first).map((c) => c.p), md = left.map((q) => dist(q, out[0]));
  while (out.length < MAX_CONSTELLATIONS && left.length) {
    let bi = 0; md.forEach((m, i) => { if (m > md[bi]) bi = i; });
    const p = left.splice(bi, 1)[0]; md.splice(bi, 1); out.push(p);
    left.forEach((q, i) => { md[i] = Math.min(md[i], dist(q, p)); });
  }
  return out;
})();

/** Centre of constellation slot k (stable: adding a project never moves the others). */
export function constellationCenter(k) {
  const c = SLOT_CENTERS[Math.max(0, Math.min(MAX_CONSTELLATIONS - 1, k | 0))];
  return { x: c.x, y: c.y, z: c.z };
}
/** Radius of a constellation of `count` memories. */
export const constellationSpread = (count) => 16 + 7 * Math.sqrt(Math.max(1, Number(count) || 0));
/** Radius of the empty frame of a project without memories. */
export const EMPTY_SPREAD = 11;

/** A project label is "close" when the camera is this near to it, or nearer than this share of its distance to the
 *  brain (zoomed onto the project, the brain behind it). */
export const NEAR_NAME = 230, NEAR_NAME_K = 0.55;
/** Whether a project (constellation, hive) is named at all: projects with memories always are; one without memories
 *  only on hover, while it is worked on, or when the camera is close to it (it stays a quiet shape otherwise). */
export function nameShown({ empty, hovered = false, worked = false, d = Infinity, dCentre = Infinity }) {
  return !empty || hovered || worked || d < NEAR_NAME || d < dCentre * NEAR_NAME_K;
}

// ------------------------------------------------------------------ folder-tree sectors
/** Azimuth (atan2(z, x)) of the first sector: just beside the front of the initial 3/4 view (camera at ~0.62). */
const SECTOR_AZ0 = 1.0;
const SECTOR_R = 330, OWN_R = 250, SECTOR_GAP = 0.16, ROW_Y = { 1: [35], 2: [-15, 105], 3: [-55, 45, 145], 4: [-75, 10, 95, 180] };
/** Space a constellation takes along its row (its frame brackets reach ~1.7 spreads from its core). */
const footprint = (spread) => spread * 3.5 + 16;
/**
 * Folder-tree layout of the constellations: one sector (a slice of azimuth around the brain) per level-1 group, its
 * width following its constellations; inside, the constellations in order (sub-groups stay contiguous) on 1-3 rows,
 * the row pushed out when it is too full. The main root's own constellation (`own`) sits alone, closer to the brain.
 * entries: [{ sector: key, own, spread }] in project order. Returns
 *   { centers: [{x,y,z}] per entry, sectors: [{ key, members, az, label: {x,y,z} }] }.
 */
export function sectorLayout(entries) {
  const list = Array.isArray(entries) ? entries : [], sectors = [], byKey = new Map();
  list.forEach((e, i) => {
    const key = String(e?.sector ?? i);
    let S = byKey.get(key);
    if (!S) { S = { key, own: !!e?.own, members: [] }; byKey.set(key, S); sectors.push(S); }
    S.members.push(i);
  });
  const fp = (i) => footprint(Math.max(1, Number(list[i].spread) || 1));
  const need = (S) => S.members.reduce((a, i) => a + fp(i), 0);
  // the own constellation takes the room of its footprint at its radius, the others share the rest by need
  const own = sectors.filter((S) => S.own), rest = sectors.filter((S) => !S.own);
  const gaps = SECTOR_GAP * sectors.length;
  const ownSpan = own.reduce((a, S) => a + Math.min(1.2, need(S) / OWN_R), 0);
  const free = Math.max(0.5, 2 * Math.PI - gaps - ownSpan);
  // spans by need, never narrower than their widest constellation (a column of rows)
  const minSpan = (S) => Math.max(...S.members.map(fp)) / SECTOR_R * 1.05;
  const spanOf = new Map();
  let pinned = new Set();
  for (let pass = 0; pass < 4; pass++) {
    const left = free - [...pinned].reduce((a, S) => a + minSpan(S), 0), loose = rest.filter((S) => !pinned.has(S));
    const total = loose.reduce((a, S) => a + need(S), 0) || 1;
    let changed = false;
    for (const S of rest) {
      const sp = pinned.has(S) ? minSpan(S) : Math.max(0, left) * need(S) / total;
      if (!pinned.has(S) && sp < minSpan(S)) { pinned.add(S); changed = true; }
      spanOf.set(S, Math.max(sp, minSpan(S)));
    }
    if (!changed) break;
  }
  const centers = new Array(list.length);
  // the own constellation (first) centred beside the brain as seen from the initial view
  let az = sectors[0]?.own ? SECTOR_AZ0 - Math.min(1.2, need(sectors[0]) / OWN_R) / 2 : SECTOR_AZ0;
  const out = [];
  for (const S of sectors) {
    const span = S.own ? Math.min(1.2, need(S) / OWN_R) : spanOf.get(S);
    const mid = az + span / 2;
    if (S.own) {
      S.members.forEach((i, j) => {
        const a = mid + (j - (S.members.length - 1) / 2) * fp(i) / OWN_R;
        centers[i] = { x: Math.cos(a) * OWN_R, y: BRAIN_C.y + 20, z: Math.sin(a) * OWN_R };
      });
      out.push({ key: S.key, members: S.members, az: mid, label: { x: Math.cos(mid) * OWN_R, y: BRAIN_C.y + 20 + footprint(list[S.members[0]].spread) * 0.55, z: Math.sin(mid) * OWN_R } });
    } else {
      // rows: as few as fit at the sector radius (at most 4), members in order, filled row by row
      const fits = (r) => { const per = Math.ceil(S.members.length / r); let worst = 0;
        for (let k = 0; k < r; k++) worst = Math.max(worst, S.members.slice(k * per, (k + 1) * per).reduce((a, i) => a + fp(i), 0));
        return worst <= span * SECTOR_R * 1.1; };
      let rows = 1; while (rows < Math.min(4, S.members.length) && !fits(rows)) rows++;
      const per = Math.ceil(S.members.length / rows), ys = ROW_Y[rows];
      let top = -Infinity;
      for (let r = 0; r < rows; r++) {
        const row = S.members.slice(r * per, (r + 1) * per); if (!row.length) continue;
        const len = row.reduce((a, i) => a + fp(i), 0), R = Math.max(SECTOR_R, len / Math.max(0.2, span)) + (r % 2) * 18;
        let at = mid - len / R / 2;
        for (const i of row) {
          const a = at + fp(i) / R / 2; at += fp(i) / R;
          centers[i] = { x: Math.cos(a) * R, y: BRAIN_C.y + ys[r], z: Math.sin(a) * R };
          top = Math.max(top, BRAIN_C.y + ys[r] + Number(list[i].spread) * 1.7);
        }
      }
      out.push({ key: S.key, members: S.members, az: mid, label: { x: Math.cos(mid) * (SECTOR_R + 10), y: top + 26, z: Math.sin(mid) * (SECTOR_R + 10) } });
    }
    az += span + SECTOR_GAP;
  }
  return { centers, sectors: out };
}

// ------------------------------------------------------------------ stars
function vdc(k) { let q = 0, b = 0.5; while (k > 0) { if (k & 1) q += b; k >>= 1; b /= 2; } return q; }
const hash = (i, s = 0) => { let h = Math.imul((i + 1) ^ 0x9e3779b9, 0x85ebca6b) ^ Math.imul(s + 7, 0xc2b2ae35); h ^= h >>> 13; h = Math.imul(h, 0x27d4eb2f); h ^= h >>> 16; return (h >>> 0) / 4294967296; };
/** Local frame of a constellation: n points away from the brain, u and v span its plane. */
export function constellationFrame(center) {
  const n = norm({ x: center.x - BRAIN_C.x, y: center.y - BRAIN_C.y, z: center.z - BRAIN_C.z });
  let u = { x: n.z, y: 0, z: -n.x }; if (Math.hypot(u.x, u.z) < 1e-3) u = { x: 1, y: 0, z: 0 }; u = norm(u);
  const v = { x: n.y * u.z - n.z * u.y, y: n.z * u.x - n.x * u.z, z: n.x * u.y - n.y * u.x };
  return { n, u, v };
}
/** Index of a star in a (possibly merged) constellation: member `sub` of `subs`, its memory slot `slot`. */
export const starIndex = (slot, sub = 0, subs = 1) => (slot | 0) * Math.max(1, subs | 0) + (sub | 0);
/** Position of star `index` of a constellation (stable per index): a flat disc facing away from the brain. */
export function starPosition(center, spread, index) {
  const { n, u, v } = constellationFrame(center), k = Math.max(0, index | 0);
  const r = spread * (0.18 + 0.82 * Math.sqrt(vdc(k + 1))), a = k * GOLDEN + hash(k, 1) * 0.5, dz = (hash(k, 2) - 0.5) * spread * 0.45;
  const cu = Math.cos(a) * r, cv = Math.sin(a) * r * 0.8;
  return { x: center.x + u.x * cu + v.x * cv + n.x * dz, y: center.y + u.y * cu + v.y * cv + n.y * dz, z: center.z + u.z * cu + v.z * cv + n.z * dz };
}

/** Links of a constellation: minimum spanning tree (Prim) plus a few short extra edges. Returns [[i, j]]. */
export function constellationLinks(points) {
  const n = points.length; if (n < 2) return [];
  const d = (i, j) => Math.hypot(points[i].x - points[j].x, points[i].y - points[j].y, points[i].z - points[j].z);
  const inTree = new Array(n).fill(false), best = new Array(n).fill(Infinity), from = new Array(n).fill(-1), E = [], lens = [];
  best[0] = 0;
  for (let it = 0; it < n; it++) {
    let k = -1; for (let i = 0; i < n; i++) if (!inTree[i] && (k < 0 || best[i] < best[k])) k = i;
    inTree[k] = true;
    if (from[k] >= 0) { E.push([from[k], k]); lens.push(best[k]); }
    for (let i = 0; i < n; i++) if (!inTree[i]) { const x = d(k, i); if (x < best[i]) { best[i] = x; from[i] = k; } }
  }
  const has = new Set(E.map(([a, b]) => (a < b ? a + ':' + b : b + ':' + a)));
  const med = [...lens].sort((a, b) => a - b)[lens.length >> 1], extra = [];
  for (let i = 0; i < n; i++) for (let j = i + 1; j < n; j++) if (!has.has(i + ':' + j)) { const x = d(i, j); if (x < med * 1.1) extra.push([x, i, j]); }
  extra.sort((a, b) => a[0] - b[0]);
  for (const [, i, j] of extra.slice(0, n >> 2)) E.push([i, j]);
  return E;
}

/**
 * PCB bus from the brain surface out to `end`: radial exit, a horizontal run, then a 45° climb (or the 45° leg
 * first and a vertical drop when the target is steep). Returns [{x,y,z}], from the surface to `end`.
 */
export function busPath(end) {
  const C = BRAIN_C, d = norm({ x: end.x - C.x, y: end.y - C.y, z: end.z - C.z });
  const s = brainSurface(d.x, d.y, d.z);
  const p0 = { x: C.x + d.x * s, y: C.y + d.y * s, z: C.z + d.z * s }, p1 = { x: C.x + d.x * (s + 24), y: C.y + d.y * (s + 24), z: C.z + d.z * (s + 24) };
  const dy = end.y - p1.y, hx = end.x - p1.x, hz = end.z - p1.z, h = Math.hypot(hx, hz);
  if (h > Math.abs(dy) + 1) {
    const k = (h - Math.abs(dy)) / h;
    return [p0, p1, { x: p1.x + hx * k, y: p1.y, z: p1.z + hz * k }, { ...end }];
  }
  return [p0, p1, { x: end.x, y: p1.y + Math.sign(dy) * h, z: end.z }, { ...end }];
}
