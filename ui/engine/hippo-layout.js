// Pure layout of the hippocampus = Claude's memory (no three.js or DOM), tested by tests/js/hippo-layout.test.mjs.
// Same frame as brain-layout.js (front = +z). One curved "seahorse" per hemisphere, deep in the medial temporal
// lobe: thick head at the front and low, body sweeping back and up, thin tail curling into the fornix, which
// arches over and joins the hub (root of the code tree).
//
// Memories are beads on its surface, grouped by project: each project owns one contiguous run of one
// hippocampus (memoryRuns), and a memory keeps its place inside the run (beadSlot, stable slots).

export const BEAD_U0 = 0.05, BEAD_U1 = 0.95;   // part of the hippocampus (curve parameter) that carries beads

// control points of the left hippocampus (x < 0), from the head (front) to the tail (back)
const HIPPO = [
  [-26, 3, 50], [-31, 5, 40], [-33, 7, 26], [-33, 11, 12], [-32, 16, -2],
  [-30, 23, -16], [-27, 31, -28], [-23, 38, -37],
];
// fornix of the left side, from the tail to the hub
const FORNIX = [
  [-23, 38, -37], [-19, 50, -40], [-13, 61, -32], [-8, 63, -21], [-5, 56, -13], [-3, 46, -9],
];
const mirror = (pts, side) => pts.map(([x, y, z]) => ({ x: x * -side, y, z }));

/** Control points of one hippocampus (side -1 = left, 1 = right), head first (Catmull-Rom on the three.js side). */
export const hippoPoints = (side) => mirror(HIPPO, side);
/** Control points of the fornix of one side: from the tail of the hippocampus to the hub. */
export const fornixPoints = (side) => mirror(FORNIX, side);

/** Radius of the hippocampus at u (0 = head, 1 = tail): rounded tip, swollen head, thin tail. */
export function hippoRadius(u) {
  const tip = Math.sqrt(Math.min(1, (u + 0.05) / 0.14));
  return (3 + 6.5 * Math.exp(-(((u - 0.17) / 0.24) ** 2))) * tip;
}

/**
 * One contiguous run per project, both hippocampi used: projects (in order, busiest first) go to the side
 * with less room taken so far; on each side, runs follow the project order from the head, with a length
 * mostly proportional to 1 + the number of memories (plus an equal floor). counts[i] = memory count of project i.
 * Returns [{ side, u0, u1 }] (same index as counts).
 */
export function memoryRuns(counts) {
  const runs = [], sides = { '-1': [], 1: [] }, load = { '-1': 0, 1: 0 };
  counts.forEach((c, i) => {
    const w = 1 + Math.max(0, Number.isFinite(c) ? c : 0), s = load[-1] <= load[1] ? -1 : 1;
    load[s] += w; sides[s].push({ i, w });
    runs.push(null);
  });
  for (const s of [-1, 1]) {
    const list = sides[s]; if (!list.length) continue;
    const gap = Math.min(0.012, 0.3 / list.length), span = BEAD_U1 - BEAD_U0 - gap * (list.length - 1);
    let u = BEAD_U0;
    for (const { i, w } of list) {
      const len = span * (0.3 / list.length + 0.7 * w / load[s]);   // a floor so that a small project stays visible
      runs[i] = { side: s, u0: u, u1: u + len }; u += len + gap;
    }
  }
  return runs;
}

/** Van der Corput in base 2: 1/2, 1/4, 3/4, 1/8... fills the interval without ever moving the earlier ones. */
function vdc(k) { let q = 0, b = 0.5; while (k > 0) { if (k & 1) q += b; k >>= 1; b /= 2; } return q; }
const GOLDEN = Math.PI * (3 - Math.sqrt(5));

/** Place of slot `slot` in a run: u along the hippocampus (stable), angle around it (golden angle). */
export function beadSlot(run, slot) {
  const k = Math.max(0, slot | 0);
  return { u: run.u0 + (run.u1 - run.u0) * (0.06 + 0.88 * vdc(k + 1)), ang: 0.6 + k * GOLDEN };
}
