// Pure layout of the three physics styles (no three.js or DOM), tested by tests/js/physics-layout.test.mjs.
// Everything is in local coordinates: the centre of the look is the origin.
// - seats: where the projects are. One form for the three looks, a point turning on a circle:
//     p(orb) = (0, y, 0) + r * (a cos(ph + w orb) + b sin(ph + w orb))      (GLSL twin: SEAT_GLSL in physics-kit.js)
//   atomSeats: electrons on real electron shells; ringSeats: orbits around the reactor; stringSeats: a sphere.
// - code tree: packNucleus (atom), torusPoint / plasmaSeats (tokamak), calabiPoint / calabiSeats (strings).
export const TAU = Math.PI * 2;
export const GOLDEN = Math.PI * (3 - Math.sqrt(5));
/** Deterministic random numbers (mulberry32). */
export const rng = (a) => () => { a |= 0; a = a + 0x6D2B79F5 | 0; let t = Math.imul(a ^ a >>> 15, 1 | a); t = t + Math.imul(t ^ t >>> 7, 61 | t) ^ t; return ((t ^ t >>> 14) >>> 0) / 4294967296; };
export const hash01 = (s, salt = 0) => { let h = 2166136261 ^ salt; for (const ch of String(s)) h = Math.imul(h ^ ch.charCodeAt(0), 16777619); h ^= h >>> 13; h = Math.imul(h, 0x5bd1e995); h ^= h >>> 15; return (h >>> 0) / 4294967296; };

// ------------------------------------------------------------------ projects
/** Position of a seat after the look has turned by `orb`. */
export function seatAt(s, orb, out = {}) {
  const t = s.ph + s.w * orb, c = Math.cos(t) * s.r, q = Math.sin(t) * s.r;
  out.x = s.a[0] * c + s.b[0] * q; out.y = s.y + s.a[1] * c + s.b[1] * q; out.z = s.a[2] * c + s.b[2] * q;
  return out;
}
/** Orbit radius of a project at work (0..1), as a share of its own: 1 at rest. `leap`: how far the look lets it go. */
export const leapOf = (lit, leap) => 1 - leap * smooth(0, 0.8, lit);

// Filling order of the subshells (Madelung rule): [shell, places].
const SUBSHELLS = [[1, 2], [2, 2], [2, 6], [3, 2], [3, 6], [4, 2], [3, 10], [4, 6], [5, 2], [4, 10], [5, 6], [6, 2], [4, 14], [5, 10], [6, 6], [7, 2], [5, 14], [6, 10], [7, 6], [8, 2], [5, 18], [6, 14], [7, 10], [8, 6]];
/** Electrons per shell of the element with n electrons (118: 2, 8, 18, 32, 32, 18, 8). Past the known ones: a last shell. */
export function electronShells(n) {
  const out = []; let left = Math.max(0, Math.floor(n));
  for (const [s, places] of SUBSHELLS) { if (left <= 0) break; const k = Math.min(left, places); out[s - 1] = (out[s - 1] || 0) + k; left -= k; }
  if (left > 0) out.push(left);
  return Array.from(out, (v) => v || 0);
}
export const ATOM_R = { inner: 78, outer: 196 };
/** Electron seats, shell by shell from the inside. Each: a seat plus { shell, plane } (one drawn orbit per plane). */
export function atomSeats(n) {
  const shells = electronShells(n), out = [], S = shells.length;
  let plane = 0;
  shells.forEach((cnt, s) => {
    const r = S < 2 ? ATOM_R.inner + 20 : ATOM_R.inner + (ATOM_R.outer - ATOM_R.inner) * s / Math.max(3, S - 1);
    const planes = Math.max(1, Math.round(cnt / 6));
    for (let q = 0; q < planes; q++, plane++) {
      const inc = planes === 1 ? 0.35 + s * 0.5 : 0.25 + (q / planes) * Math.PI, node = q * 2.4 + s * 1.1;
      const a = [Math.cos(node), 0, Math.sin(node)], b = [-Math.sin(node) * Math.cos(inc), Math.sin(inc), Math.cos(node) * Math.cos(inc)];
      const here = Math.floor(cnt / planes) + (q < cnt % planes ? 1 : 0), w = (s % 2 ? -1 : 1) * 0.13 * Math.sqrt(ATOM_R.inner / r);
      for (let e = 0; e < here; e++) out.push({ a, b, r, w, ph: e / here * TAU + q, y: 0, shell: s, plane });
    }
  });
  return out;
}

const FLAT = { a: [1, 0, 0], b: [0, 0, 1] };
export const RINGS = [{ r: 170, y: 0 }, { r: 196, y: 12 }, { r: 222, y: -10 }];
/** Orbits around the reactor, sorted by azimuth: neighbours in the list are neighbours on screen. All turn together. */
export function ringSeats(n) {
  const rings = n <= 24 ? [RINGS[1]] : n <= 60 ? RINGS.slice(0, 2) : RINGS, sum = rings.reduce((s, r) => s + r.r, 0), out = [];
  let left = n;
  rings.forEach((R, k) => {
    const m = k === rings.length - 1 ? left : Math.min(left, Math.round(n * R.r / sum)); left -= m;
    for (let e = 0; e < m; e++) out.push({ ...FLAT, r: R.r, y: R.y, w: 0.022, ph: (e + k / rings.length) / m * TAU, shell: k });
  });
  return out.sort((p, q) => p.ph - q.ph);
}
/** Strings all around the hidden dimensions: a flattened sphere, sorted by azimuth, no two close together. */
export function stringSeats(n) {
  const out = [];
  for (let i = 0; i < n; i++) {
    const y = 0.94 * (1 - 2 * (i + 0.5) / n), q = Math.sqrt(1 - y * y), r = 182 + 16 * Math.sin(i * 1.7);
    out.push({ ...FLAT, r: q * r, y: y * r * 0.84, w: 0.018, ph: (i * GOLDEN) % TAU, shell: i % 4 });
  }
  return out.sort((p, q) => p.ph - q.ph);
}
/** Order in which projects take the seats: same folder side by side, biggest folders first; stable inside a folder. */
export function seatOrder(keys) {
  const by = new Map(); keys.forEach((k, i) => { if (!by.has(k)) by.set(k, []); by.get(k).push(i); });
  return [...by.values()].sort((a, b) => b.length - a.length || a[0] - b[0]).flat();
}
/** Size of a project: grows with its memories; small without any. */
export const projectSize = (n) => (n > 0 ? Math.min(15, 3.6 + Math.sqrt(n) * 1.15) : 2.4);
/** Memory k of n in a cluster of radius r. */
export function clusterOffset(k, n, r) {
  if (n <= 1) return { x: 0, y: r, z: 0 };
  const y = 1 - 2 * (k + 0.5) / n, q = Math.sqrt(Math.max(0, 1 - y * y)), t = k * GOLDEN, l = r * (n > 12 && k % 2 ? 0.62 : 1);
  return { x: Math.cos(t) * q * l, y: y * l, z: Math.sin(t) * q * l };
}
/** Point u (0..1) of a vibrating string of radius s (GLSL twin: LOOP_GLSL in physics-kit.js). `kick`: 0..1, plucked. */
export function loopPoint(u, s, mode, seed, t, kick = 0) {
  const a = u * TAU, amp = 0.16 + 0.62 * kick, w = s * (1 + amp * Math.sin(a * mode) * Math.cos(t * 3 + seed));
  const x = Math.cos(a) * w, y = Math.sin(a) * w, z = amp * s * Math.sin(a * mode + t * 2), g = seed + t * 0.3, c = Math.cos(g), q = Math.sin(g);
  return { x: x * c + z * q, y, z: z * c - x * q };
}
/** Compaction, t seconds after it: everything shrinks to a point, then blooms again. */
export const COMPACT_S = 3.2;
const smooth = (a, b, x) => { const k = Math.min(1, Math.max(0, (x - a) / (b - a))); return k * k * (3 - 2 * k); };
export function compactCurve(t) {
  if (t < 0 || t > COMPACT_S) return { contract: 0, bloom: 0 };
  return { contract: smooth(0, 0.7, t) * (1 - smooth(0.95, 1.7, t)), bloom: Math.exp(-(((t - 1.45) / 0.45) ** 2)) * (1 - smooth(COMPACT_S - 0.6, COMPACT_S, t)) };
}

// ------------------------------------------------------------------ code tree
/** Indices of the nodes in folder order (depth first, by id), the root left out: a folder is one contiguous stretch. */
export function folderOrder(nodes) {
  const kids = nodes.map(() => []), roots = [];
  nodes.forEach((n, i) => (n.parent >= 0 && n.parent !== i && kids[n.parent] ? kids[n.parent] : roots).push(i));
  const cmp = (a, b) => (nodes[a].id < nodes[b].id ? -1 : nodes[a].id > nodes[b].id ? 1 : 0), out = [], stack = roots.sort(cmp).reverse();
  while (stack.length) { const i = stack.pop(); if (nodes[i].depth > 0) out.push(i); stack.push(...kids[i].sort(cmp).reverse()); }
  return out;
}
export const NUCLEUS_R = 54;
/** n balls packed in a sphere: { r, pts: [[x, y, z]] }, sorted by direction so a stretch of the list is one side of it. */
export function packNucleus(n) {
  if (n <= 0) return { r: 0, R: 0, pts: [] };
  const R = Math.min(NUCLEUS_R, 9.5 * Math.cbrt(n / 0.64)), r = R * 0.86 / Math.cbrt(n), D = r * 1.84, rnd = rng(77), P = [];
  while (P.length < n) { const v = [rnd() * 2 - 1, rnd() * 2 - 1, rnd() * 2 - 1]; if (v[0] ** 2 + v[1] ** 2 + v[2] ** 2 <= 1) P.push(v.map((x) => x * (R - r) * 0.9)); }
  const key = (x, y, z) => (x + 512) * 1048576 + (y + 512) * 1024 + z + 512, cell = (v) => Math.floor(v / D);
  for (let k = 0; k < 46; k++) {                     // push apart what overlaps, pull gently inwards
    const grid = new Map();
    P.forEach((p, i) => { const g = key(cell(p[0]), cell(p[1]), cell(p[2])), l = grid.get(g); if (l) l.push(i); else grid.set(g, [i]); });
    for (let i = 0; i < n; i++) {
      const a = P[i], cx = cell(a[0]), cy = cell(a[1]), cz = cell(a[2]);
      for (let x = -1; x < 2; x++) for (let y = -1; y < 2; y++) for (let z = -1; z < 2; z++) for (const j of grid.get(key(cx + x, cy + y, cz + z)) || []) {
        if (j <= i) continue;
        const b = P[j], dx = b[0] - a[0], dy = b[1] - a[1], dz = b[2] - a[2], l = Math.hypot(dx, dy, dz) || 1e-3, m = (D - l) / 2 / l * 0.8;
        if (m > 0) { a[0] -= dx * m; a[1] -= dy * m; a[2] -= dz * m; b[0] += dx * m; b[1] += dy * m; b[2] += dz * m; }
      }
      a[0] *= 0.994; a[1] *= 0.994; a[2] *= 0.994;
    }
  }
  const side = (p) => { const l = Math.hypot(...p) || 1, band = Math.min(4, Math.floor((1 - p[1] / l) / 2 * 5)); return [band, (Math.atan2(p[2], p[0]) + Math.PI) * (band % 2 ? -1 : 1)]; };
  const pts = P.map((p) => ({ p, s: side(p) })).sort((a, b) => a.s[0] - b.s[0] || a.s[1] - b.s[1]).map((e) => e.p);
  return { r, R, pts };
}
const CODE_EXT = /\.(rs|js|mjs|cjs|ts|tsx|jsx|py|c|h|cc|cpp|hpp|cs|java|kt|go|rb|php|lua|swift|sh|ps1|bat|cmd|css|scss|html|vue|svelte|sql|glsl|wgsl|dart|zig)$/i;
/** Neutrons are code; protons are the folders and the rest (documents, settings, images). */
export const isNeutron = (n) => !n.isDir && CODE_EXT.test(n.id);

export const TORUS = { R: 88, r: 36, tall: 1.28 };
/** Point of the plasma ring: angle around the ring, angle around the plasma, distance from its axis. */
export function torusPoint(ph, th, r, out = {}) {
  const e = TORUS.R + r * Math.cos(th + 0.32 * Math.sin(th));
  out.x = Math.cos(ph) * e; out.y = r * TORUS.tall * Math.sin(th); out.z = Math.sin(ph) * e;
  return out;
}
export const windOf = (k) => 1 / (1.1 + 2.4 * k * k);          // turns around the plasma per turn of the ring
/** Files carried by the plasma: one folder = one sector of the ring. */
export function plasmaSeats(nodes) {
  const out = new Array(nodes.length).fill(null), order = folderOrder(nodes);
  order.forEach((i, j) => { const k = 0.4 + 0.6 * Math.sqrt(hash01(nodes[i].id, 5)); out[i] = { ph: j / order.length * TAU, th: hash01(nodes[i].id, 6) * TAU, r: TORUS.r * k, q: windOf(k) }; });
  return out;
}

export const CALABI = { n: 5, K: 62 };
const cpow = (re, im, k, e) => { const r = Math.hypot(re, im) ** e, a = Math.atan2(im, re) * e + TAU * k / CALABI.n; return [r * Math.cos(a), r * Math.sin(a)]; };
/** Patch (k1, k2) of the Calabi-Yau section z1^5 + z2^5 = 1, at (x, y): [Re z1, Re z2, Im z1, Im z2]. */
export function calabiPoint(k1, k2, x, y) {
  const e = 2 / CALABI.n, a = cpow(Math.cosh(x) * Math.cos(y), Math.sinh(x) * Math.sin(y), k1, e), b = cpow(Math.cosh(x) * Math.sin(y), -Math.sinh(x) * Math.cos(y), k2, e);
  return [a[0], b[0], a[1], b[1]];
}
/** Files on the surface: one folder = neighbouring patches. */
export function calabiSeats(nodes) {
  const out = new Array(nodes.length).fill(null), order = folderOrder(nodes), P = CALABI.n * CALABI.n;
  order.forEach((i, j) => { const p = Math.min(P - 1, Math.floor(j / order.length * P)); out[i] = calabiPoint(Math.floor(p / CALABI.n), p % CALABI.n, ((j * 0.7548777) % 1 * 2 - 1) * 0.98, (j * 0.5698403) % 1 * Math.PI / 2); });
  return out;
}
