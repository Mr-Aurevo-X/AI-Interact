// Pure geometry of the "Circuit" overview style (no three.js or DOM), tested by tests/js/circuit-layout.test.mjs:
// PCB-like trace routing (Manhattan polylines with 45° chamfers, parallel bundles), a cached radius grid of the
// brain surface, lobes for the activity colors, and the wireframe shapes of the spine modules.
//
// Frame: same as brain-layout.js (front = +z). Directions are unit vectors from BRAIN_C.
import { BRAIN_C, brainSurface } from './brain-layout.js';

/** Seeded PRNG (mulberry32), same as the other engine modules. */
export function rng(a) { return () => { a |= 0; a = (a + 0x6d2b79f5) | 0; let t = Math.imul(a ^ (a >>> 15), 1 | a); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; }; }

const norm3 = (v) => { const l = Math.hypot(v.x, v.y, v.z) || 1; return { x: v.x / l, y: v.y / l, z: v.z / l }; };
const cross = (a, b) => ({ x: a.y * b.z - a.z * b.y, y: a.z * b.x - a.x * b.z, z: a.x * b.y - a.y * b.x });

/**
 * Radius of the brain surface along a direction, from a grid of brainSurface samples (azimuth x elevation),
 * bilinear in between: thousands of trace points cost no ray march. surface(dx, dy, dz) defaults to brainSurface.
 * Returns radiusAt(dx, dy, dz).
 */
export function surfaceGrid(nu = 128, nv = 64, surface = brainSurface) {
  const g = new Float32Array((nu + 1) * (nv + 1));
  for (let j = 0; j <= nv; j++) {
    const phi = -Math.PI / 2 + Math.PI * j / nv, c = Math.cos(phi), s = Math.sin(phi);
    for (let i = 0; i <= nu; i++) {
      const th = -Math.PI + 2 * Math.PI * (i + 0.5) / nu;    // half a cell off: no sample right on the fissure
      g[j * (nu + 1) + i] = surface(c * Math.sin(th), s, c * Math.cos(th));
    }
  }
  return (dx, dy, dz) => {
    const l = Math.hypot(dx, dy, dz) || 1, th = Math.atan2(dx / l, dz / l), phi = Math.asin(Math.max(-1, Math.min(1, dy / l)));
    let u = ((th + Math.PI) / (2 * Math.PI)) * nu - 0.5; if (u < 0) u += nu;
    const v = Math.min(nv - 1e-6, Math.max(0, ((phi + Math.PI / 2) / Math.PI) * nv));
    const i = Math.min(nu - 1, Math.floor(u)), j = Math.floor(v), fu = u - i, fv = v - j;
    const a = g[j * (nu + 1) + i], b = g[j * (nu + 1) + i + 1], c = g[(j + 1) * (nu + 1) + i], d = g[(j + 1) * (nu + 1) + i + 1];
    return (a * (1 - fu) + b * fu) * (1 - fv) + (c * (1 - fu) + d * fu) * fv;
  };
}

/**
 * Manhattan route in a plane: `turns` axis-aligned segments, each turning ±90° from the previous one (never back),
 * lengths in [minLen, maxLen]. start [u, v], dir 0..3 (+u, +v, -u, -v). Returns the corner points, start first.
 */
export function manhattanRoute(R, start, { turns = 5, minLen = 6, maxLen = 30, dir = 0 } = {}) {
  const D = [[1, 0], [0, 1], [-1, 0], [0, -1]];
  const pts = [[start[0], start[1]]];
  let d = dir & 3, [u, v] = start;
  for (let k = 0; k <= turns; k++) {
    const L = minLen + R() * (maxLen - minLen);
    u += D[d][0] * L; v += D[d][1] * L; pts.push([u, v]);
    d = (d + (R() < 0.5 ? 1 : 3)) & 3;
  }
  return pts;
}

/**
 * Parallel copy of a polyline at signed distance `off` (left of the direction of travel), mitred at the corners.
 * The result has the same number of points; each segment stays parallel to its original.
 */
export function offsetPolyline(pts, off) {
  const n = pts.length; if (n < 2 || !off) return pts.map((p) => [p[0], p[1]]);
  const nrm = (a, b) => { const dx = b[0] - a[0], dy = b[1] - a[1], l = Math.hypot(dx, dy) || 1; return [-dy / l, dx / l]; };
  const out = [];
  for (let i = 0; i < n; i++) {
    const n0 = i > 0 ? nrm(pts[i - 1], pts[i]) : null, n1 = i < n - 1 ? nrm(pts[i], pts[i + 1]) : null;
    let m;
    if (!n0) m = n1; else if (!n1) m = n0;
    else {
      const sx = n0[0] + n1[0], sy = n0[1] + n1[1], dot = 1 + n0[0] * n1[0] + n0[1] * n1[1];
      m = dot < 1e-6 ? n1 : [sx / dot, sy / dot];      // mitre: the corner moves so both offset segments stay at `off`
    }
    out.push([pts[i][0] + m[0] * off, pts[i][1] + m[1] * off]);
  }
  return out;
}

/** Replaces every interior corner by a 45° chamfer of size min(r, 40% of each adjacent segment). */
export function chamfer(pts, r) {
  if (pts.length < 3 || !(r > 0)) return pts.map((p) => [p[0], p[1]]);
  const out = [[pts[0][0], pts[0][1]]];
  for (let i = 1; i < pts.length - 1; i++) {
    const a = pts[i - 1], b = pts[i], c = pts[i + 1];
    const l0 = Math.hypot(b[0] - a[0], b[1] - a[1]), l1 = Math.hypot(c[0] - b[0], c[1] - b[1]);
    const k = Math.min(r, l0 * 0.4, l1 * 0.4);
    if (!(k > 1e-9)) { out.push([b[0], b[1]]); continue; }
    out.push([b[0] + (a[0] - b[0]) / l0 * k, b[1] + (a[1] - b[1]) / l0 * k], [b[0] + (c[0] - b[0]) / l1 * k, b[1] + (c[1] - b[1]) / l1 * k]);
  }
  const z = pts[pts.length - 1]; out.push([z[0], z[1]]);
  return out;
}

/**
 * A bundle of `lanes` parallel traces at `pitch` apart, routed as one Manhattan path, chamfered.
 * Lanes keep a constant spacing through the 45° bends (each lane chamfered at the same size, offset afterwards).
 * Returns [[ [u, v], ... ], ...] one polyline per lane.
 */
export function traceBundle(R, start, { lanes = 4, pitch = 1.6, chamferR = 5, ...route } = {}) {
  const spine = chamfer(manhattanRoute(R, start, route), chamferR);
  const out = [];
  for (let k = 0; k < lanes; k++) out.push(offsetPolyline(spine, (k - (lanes - 1) / 2) * pitch));
  return out;
}

/** Points along a polyline every `step` at most (keeps the corners): to bend straight segments onto a surface. */
export function resample(pts, step) {
  const out = [pts[0]];
  for (let i = 1; i < pts.length; i++) {
    const a = pts[i - 1], b = pts[i], L = Math.hypot(b[0] - a[0], b[1] - a[1]), m = Math.max(1, Math.ceil(L / step));
    for (let k = 1; k <= m; k++) out.push([a[0] + (b[0] - a[0]) * k / m, a[1] + (b[1] - a[1]) * k / m]);
  }
  return out;
}

/**
 * Tangent frame at a direction d (unit): e1, e2 orthonormal and perpendicular to d. `twist` rotates them (radians):
 * each bundle gets its own "two local directions".
 */
export function tangentFrame(d, twist = 0) {
  const ref = Math.abs(d.y) > 0.9 ? { x: 1, y: 0, z: 0 } : { x: 0, y: 1, z: 0 };
  const a = norm3(cross(ref, d)), b = cross(d, a), c = Math.cos(twist), s = Math.sin(twist);
  return { e1: { x: a.x * c + b.x * s, y: a.y * c + b.y * s, z: a.z * c + b.z * s }, e2: { x: -a.x * s + b.x * c, y: -a.y * s + b.y * c, z: -a.z * s + b.z * c } };
}

/**
 * Point of a plane trace on a shell of the brain: (u, v) in world units around the anchor direction d0
 * (frame e1, e2), projected radially at `depth` x the surface radius. radiusAt from surfaceGrid.
 */
export function onShell(radiusAt, d0, frame, u, v, depth, R0 = 80) {
  const d = norm3({ x: d0.x + (frame.e1.x * u + frame.e2.x * v) / R0, y: d0.y + (frame.e1.y * u + frame.e2.y * v) / R0, z: d0.z + (frame.e1.z * u + frame.e2.z * v) / R0 });
  const r = radiusAt(d.x, d.y, d.z) * depth;
  return { x: BRAIN_C.x + d.x * r, y: BRAIN_C.y + d.y * r, z: BRAIN_C.z + d.z * r, d };
}

// ------------------------------------------------------------------ lobes (activity colors)
export const LOBES = ['front', 'top', 'back', 'low'];
const KIND_LOBE = { think: 0, read: 1, write: 2, bash: 3 };
/** Lobe that lights up for a code activity kind: think = front, read = top, write = back, bash (exec) = low. */
export const lobeOfKind = (kind) => KIND_LOBE[kind] ?? 0;
/** Lobe of a direction from the brain center: low (temporal lobes, underside), else top, else front / back. */
export function lobeOfDir(d) {
  if (d.y < -0.32 || (Math.abs(d.x) > 0.62 && d.y < 0.5)) return 3;
  if (d.y > 0.55) return 1;
  return d.z >= 0 ? 0 : 2;
}

// ------------------------------------------------------------------ spine modules
/**
 * Chamfered box (octagonal prism, the four vertical edges cut at 45°), centred on 0, half sizes hx, hy, hz,
 * chamfer `ch` (fraction of the smaller half width). Returns { ring(y) -> 8 corner points, segments: [[a, b]] }
 * with 24 edges: 8 on the top face, 8 on the bottom face, 8 vertical.
 */
export function moduleFrame(hx, hy, hz, ch = 0.3) {
  const c = Math.min(hx, hz) * ch;
  const ring = (y) => [[hx - c, hz], [hx, hz - c], [hx, -hz + c], [hx - c, -hz], [-hx + c, -hz], [-hx, -hz + c], [-hx, hz - c], [-hx + c, hz]]
    .map(([x, z]) => ({ x, y, z }));
  const top = ring(hy), bot = ring(-hy), segments = [];
  for (let k = 0; k < 8; k++) {
    segments.push([top[k], top[(k + 1) % 8]], [bot[k], bot[(k + 1) % 8]], [bot[k], top[k]]);
  }
  return { ring, top, bot, segments };
}

/**
 * Angular bracket from a to b (a process of a vertebra), routed like a PCB trace in the horizontal plane: a straight
 * run along the dominant axis (x or z), then one 45° leg that covers the other axis. Height is interpolated.
 * Returns 3 points [a, knee, b].
 */
export function bracket(a, b) {
  const dx = b.x - a.x, dz = b.z - a.z, ax = Math.abs(dx), az = Math.abs(dz);
  const major = Math.max(ax, az), minor = Math.min(ax, az, major), run = major - minor, f = major > 0 ? run / (run + minor * Math.SQRT2) : 0;
  const knee = ax >= az ? { x: a.x + Math.sign(dx) * run, z: a.z } : { x: a.x, z: a.z + Math.sign(dz) * run };
  return [{ ...a }, { x: knee.x, y: a.y + (b.y - a.y) * f, z: knee.z }, { ...b }];
}
