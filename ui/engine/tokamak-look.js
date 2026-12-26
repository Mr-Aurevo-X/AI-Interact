// "Tokamak" style: a fusion reactor. The code is the plasma, a ring of fire held by its magnets: every file is carried
// by it, a folder is one sector of the ring. The projects orbit around the reactor, their memories around them.
import { BRAIN_C as C } from './brain-layout.js';
import { ringSeats, RINGS, plasmaSeats, torusPoint, windOf, TORUS, TAU, rng } from './physics-layout.js';
import { cloud, linear, mixRgb, curve, repeat, TORUS_GLSL } from './physics-kit.js';
import { createCore } from './physics-core.js';
import { createPhysicsBody } from './physics-body.js';

const COILS = 18, FILE_W = 0.045;              // the files drift with the plasma, slowly enough to be pointed at

export function createTokamakBrain(THREE, { withDust = true, lite = false } = {}) {
  const K = createCore(THREE, { withStars: withDust, strike: 'arc', flare: 140 }), { core, U } = K, lin = linear(THREE), R = rng(77), gauss = () => (R() + R() + R() + R() - 2) * 0.87;
  const ramp = (k) => (k < 0.5 ? mixRgb(lin('#ffb14a', 1.5), lin('#ff2f7a'), k * 2) : mixRgb(lin('#ff3d7f'), lin('#5a35ff'), k * 2 - 1));
  // plasma: short streaks along the magnetic field lines, hot in the middle, violet at the edge. At work the side of
  // the action takes its colour and a wave crosses the ring; the rest darkens but keeps its own fire.
  {
    const pos = [], aP = [], c = [], n = lite ? 12000 : 46000, gain = lite ? 1.9 : 1;
    for (let i = 0; i < n; i++) {
      const k = Math.sqrt(R()), r = TORUS.r * k, q = windOf(k), ph = R() * TAU, th = Math.floor(R() * 26) / 26 * TAU + ph * q + gauss() * 0.07, w = 0.5 * (1.25 - k * 0.7), L = 0.05 + R() * 0.05, cc = ramp(k).map((v) => v * (0.17 + 0.2 * R()) * gain);
      pos.push(r, 0, 0, r, 0, 0); aP.push(ph, th, q, w, ph + L, th + L * q, q, w); c.push(...cc.map((v) => v * 0.25), ...cc);
    }
    core.add(cloud(THREE, U, 'lines', { position: [3, pos], aP: [4, aP], aC: [3, c] }, TORUS_GLSL + 'c=react(aC,p,118.)*(.85+.45*uFill)*(1.-.35*wave);'));
  }
  // the magnets
  {
    const lp = [], lc = [], cu = [], at = (ph, th, m) => { const p = torusPoint(ph, th, TORUS.r * m); return [p.x, p.y, p.z]; };
    for (let k = 0; k < COILS; k++) {
      const ph = k / COILS * TAU, from = lp.length / 3;
      for (const [m, l] of [[1.36, 0.36], [1.5, 0.19]]) for (const off of [-0.035, 0.035]) { const v = curve((u) => at(ph + off, u * TAU, m), lite ? 40 : 60); lp.push(...v); lc.push(...repeat(lin('#58a8ff', l), v.length / 3)); }
      for (let j = 0; j < 20; j++) { const t = j / 20 * TAU, a = at(ph - 0.035, t, 1.36); lp.push(...a, ...at(ph + 0.035, t, 1.36), ...a, ...at(ph - 0.035, t, 1.5)); lc.push(...repeat(lin('#58a8ff', 0.12), 4)); }
      cu.push(...repeat([k / COILS], lp.length / 3 - from));
    }
    // at work a current runs from coil to coil, and the coils of the action's side light up
    core.add(cloud(THREE, U, 'lines', { position: [3, lp], aC: [3, lc], aU: [1, cu] }, 'float w=exp(-fract(aU-uT*.55)*6.)*uAct; c=react(aC,p,140.); c=mix(c*(1.+1.2*wave),uMood*max(aC.r,max(aC.g,aC.b))*3.4,w);'));
  }
  const p = {};
  return K.brain({
    treeMoves: true, nodeRest: 0.42, nodeHot: 1.9, placeTree: plasmaSeats, nodeSize: (n) => (n.isDir ? 17 : 10),
    nodeAt(n, out) { const s = n.seat; if (!s) return out.set(C.x, C.y, C.z); const f = U.uFlow.value * FILE_W; torusPoint(s.ph + f, s.th + f * s.q, s.r, p); return out.set(C.x + p.x, C.y + p.y, C.z + p.z); },
  });
}

const HUES = ['#ffc08a', '#ff8fc0', '#a99aff', '#7fd0ff', '#ffd76a', '#ff9d8a', '#d58bff'];
const LOOK = {
  seats: ringSeats, hue: (seat, h) => HUES[Math.floor(h * HUES.length)],
  ring: { r: 252, y: -22 }, frame: { h: 214, w: 276, elev: 0.6, dy: -58 }, core: { r: 132, flat: 2.6 }, satR: 30, arc: 74, sectors: { r: 238, y: 30 },
  draw({ THREE, U, items, group, lin }) {
    const used = new Set(items.map((h) => `${h.seat.r}|${h.seat.y}`)), lp = [], lc = [];
    for (const { r, y } of RINGS) if (used.has(`${r}|${y}`)) { const v = curve((u) => [Math.cos(u * TAU) * r, y, Math.sin(u * TAU) * r], 240); lp.push(...v); lc.push(...repeat(lin('#7a6cff', 0.14), v.length / 3)); }
    if (lp.length) group.add(cloud(THREE, U, 'lines', { position: [3, lp], aC: [3, lc] }, 'c=aC;'));
  },
};
export const createTokamakBody = (THREE, opts) => createPhysicsBody(THREE, LOOK, opts);
