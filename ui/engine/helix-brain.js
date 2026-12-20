// "Helix" style brain decor: the brain silhouette (helix-layout.js helixBrainInside: hemispheres, fissures, lobes,
// cerebellum) holding a few hundred legible neurons.
// - pyramidal cells in the cortex shell: a bright soma with a halo, a thick apical dendrite toward the surface ending
//   in a tuft, 3-6 basal dendrites, all tapering and branching 2-3 times (camera-facing ribbons, helix-mat.js); their
//   axons, myelinated (bright sheaths, dark gaps), converge on the roots of the tract that pours down the brainstem
//   and branches into the nerve tree (helix-body.js draws the tract);
// - stellate cells deeper: smaller, 4-7 radiating dendrites, a short local axon;
// - synapse sparks where an axon terminal touches another neuron's dendrite tip;
// - underneath, clearly secondary: fine neurites, glia specks, a faint membrane of points on the folded surface,
//   the nucleus at the hub (root of the code tree) in the mood colour.
// An action fires an action potential through the neurons of the matching lobe (think front, read top, write back,
// exec low): a wave from the hub outwards, each neuron dendrites -> soma -> axon, its synapses flashing in turn.
// At rest the network only breathes. No eyes in this style (createHelixEyes is a silent stub).
//
//   const B = createHelixBrain(THREE, { glowMap, withDust, lite });  scene.add(B.object3d);
//   B.flashHub(color, amount) ; B.lobe(kind, color) ; B.mood(color) ; B.setViewport(heightPx) ; B.update(dt, t, act) ; B.dispose()
import { BRAIN_C, BRAIN_HUB } from './brain-layout.js';
import { rng, surfaceGrid, lobeOfDir, lobeOfKind } from './circuit-layout.js';
import { neuronSomas, neuronMorph, axonRoute, findSynapses, fireDelay, tractRoots, TRACT_FIBRES, randDir, helixBrainInside as brainInside, helixBrainSurface, cortexFold } from './helix-layout.js';
import { neuronUniforms, neuronRibbonMaterial, neuronLineMaterial, neuronPointMaterial, attrBuffers, ribbonBuffers } from './helix-mat.js';
import { releaseAfterUpload } from './body.js';

const NONE = 4;
const IDLE_MOOD = '#3fe8ff';
const DEND = ['#2fd8e6', '#3fc0ff', '#38e0c4', '#5aa8ff'];
const SYN = ['#ff5ad8', '#c47bff', '#ff8ae6'];

export function createHelixBrain(THREE, { glowMap, withDust = true, lite = false }) {
  const root = new THREE.Group();
  const geos = [], mats = [];
  const R = rng(777001);
  const radiusAt = surfaceGrid(lite ? 64 : 112, lite ? 32 : 56, helixBrainSurface);
  const C = BRAIN_C, HUB = BRAIN_HUB;
  const col = new THREE.Color();
  const rgb = (hex, k) => { col.set(hex).multiplyScalar(k); return [col.r, col.g, col.b]; };
  const U = neuronUniforms(THREE);
  const ribMat = neuronRibbonMaterial(THREE, U, { farK: lite ? 700 : 640 }), lineMat = neuronLineMaterial(THREE, U), pointMat = neuronPointMaterial(THREE, U);
  mats.push(ribMat, lineMat, pointMat);
  const RB = ribbonBuffers({ position: 3, aC: 3, aN: 4 }, 'position', 'aO');
  const L = attrBuffers({ position: 3, aC: 3, aN: 4 }), P = attrBuffers({ position: 3, aC: 3, aQ: 4, aT: 2 });
  const V = (p) => [p.x, p.y, p.z];
  /** One ribbon piece a -> b, widths wa / wb, colours ca / cb, arcs qa / qb (signed: dendrites < 0). */
  const rib = (a, b, wa, wb, ca, cb, qa, qb, delay, lobe, seed, core = 0) => {
    if (Math.hypot(b.x - a.x, b.y - a.y, b.z - a.z) < 1e-3) return;
    RB.seg({ position: V(a), aC: ca, aN: [qa, delay, lobe, seed] }, { position: V(b), aC: cb, aN: [qb, delay, lobe, seed] }, wa, wb, core);
  };
  const line = (a, b, c, q0, q1, delay, lobe, seed) => {
    L.vertex({ position: V(a), aC: c, aN: [q0, delay, lobe, seed] }); L.vertex({ position: V(b), aC: c, aN: [q1, delay, lobe, seed] });
  };
  const pt = (p, c, size, shape, lobe, seed, q = 0, delay = 0) => P.vertex({ position: V(p), aC: c, aQ: [size, shape, lobe, seed], aT: [q, delay] });
  const scaleC = (c, k) => [c[0] * k, c[1] * k, c[2] * k];
  const addp = (a, d, k) => ({ x: a.x + d.x * k, y: a.y + d.y * k, z: a.z + d.z * k });
  const smooth01 = (x) => { const t = Math.min(1, Math.max(0, x)); return t * t * (3 - 2 * t); };

  // ---------------------------------------------------------------- neurons
  const N = lite ? 120 : 300, levels = lite ? 2 : 3;
  const somas = neuronSomas(R, N, radiusAt, brainInside, { cortex: 0.6, minGap: lite ? 19 : 13.5 });
  const roots = tractRoots(lite ? TRACT_FIBRES.lite : TRACT_FIBRES.full);
  const cells = somas.map((s, i) => {
    const kind = s.cortex ? 'pyramidal' : 'stellate';
    const room = radiusAt(s.d.x, s.d.y, s.d.z) * (0.99 - s.depth);
    const m = neuronMorph(R, s.p, s.d, { kind, levels, scale: kind === 'pyramidal' ? 0.95 + R() * 0.3 : 0.85 + R() * 0.3, apical: Math.max(9, room) });
    let target, proj = false;
    const local = (lo, hi, depth) => {
      for (let k = 0; k < 16; k++) {
        const d = randDir(R), q = addp(s.p, d, lo + R() * (hi - lo));
        const dq = { x: q.x - C.x, y: q.y - C.y, z: q.z - C.z }, rq = Math.hypot(dq.x, dq.y, dq.z) || 1;
        if (depth != null) { const rr = radiusAt(dq.x / rq, dq.y / rq, dq.z / rq) * depth; q.x = C.x + dq.x / rq * rr; q.y = C.y + dq.y / rq * rr; q.z = C.z + dq.z / rq * rr; }
        if (brainInside(q.x, q.y, q.z)) return q;
      }
      return addp(s.p, { x: C.x - s.p.x, y: C.y - s.p.y, z: C.z - s.p.z }, 0.3);
    };
    if (kind === 'pyramidal' && R() < 0.45) { proj = true; const r = roots[i % roots.length]; target = { x: r.x + (R() - 0.5) * 4, y: r.y + (R() - 0.5) * 3, z: r.z + (R() - 0.5) * 4 }; }
    else if (kind === 'pyramidal') target = local(26, 44, s.depth - 0.12);       // cortico-cortical: along the cortex
    else target = local(14, 24, null);
    const opt = proj ? { node: 5.5, gap: 1.6, initial: 3, bow: 0.25 } : kind === 'pyramidal' ? { node: 4.5, gap: 1.4, initial: 3, bow: 0.35 } : { node: 3.2, gap: 1.2, initial: 2, bow: 0.05 };
    const ax = axonRoute(R, s.p, target, opt);
    return { s, kind, m, ax, proj, node: opt.node, gap: opt.gap, initial: opt.initial, seed: R(), delay: fireDelay(s.p) + R() * 0.06, hex: DEND[(R() * DEND.length) | 0] };
  });
  for (const c of cells) c.m.tips = c.m.tips.filter((t) => brainInside(t.p.x, t.p.y, t.p.z));
  const syn = findSynapses(cells.map((c) => ({ axonPts: c.ax.pts, tips: c.m.tips })), { maxDist: lite ? 30 : 24, per: lite ? 1 : 2 });

  for (const c of cells) {
    const { s, kind, m, ax, seed, delay } = c, lobe = s.lobe, pyr = kind === 'pyramidal';
    const k0 = pyr ? 0.3 : 0.21;
    const base = rgb(c.hex, k0 * (0.85 + R() * 0.3));
    // dendrites: tapering ribbons, dimmer toward the tips, trimmed at the brain surface (a crisp silhouette)
    for (const b of m.branches) {
      const maxA = b.arc[b.arc.length - 1] + 1e-3;
      for (let i = 1; i < b.pts.length; i++) {
        const q = b.pts[i]; if (!brainInside(q.x, q.y, q.z)) break;
        const f0 = 1 - 0.6 * (b.level + b.arc[i - 1] / maxA) / levels, f1 = 1 - 0.6 * (b.level + b.arc[i] / maxA) / levels;
        const fine = b.level >= levels - 1 && levels > 2 ? 0.32 : b.level >= 1 ? 0.8 : 1;
        rib(b.pts[i - 1], b.pts[i], b.w[i - 1], b.w[i], scaleC(base, f0 * fine), scaleC(base, f1 * fine), -b.arc[i - 1], -b.arc[i], delay, lobe, seed, b.level === 0 ? 0.35 : 0.1);
      }
    }
    // the pyramidal soma: two soft dots up the apical trunk give the cell body its teardrop shape
    if (pyr) {
      const a = m.branches[0], d = { x: a.pts[1].x - s.p.x, y: a.pts[1].y - s.p.y, z: a.pts[1].z - s.p.z }, l = Math.hypot(d.x, d.y, d.z) || 1;
      const u = { x: d.x / l, y: d.y / l, z: d.z / l };
      pt(addp(s.p, u, m.somaR * 0.9), rgb('#8ff0ff', 0.45), m.somaR * 2.3, 2, lobe, seed, -1, delay);
      pt(addp(s.p, u, m.somaR * 1.9), rgb('#6fe0ff', 0.3), m.somaR * 1.5, 2, lobe, seed, -2, delay);
    }
    // the axon: bright myelin sheaths, thin dark gaps (nodes of Ranvier)
    // (projection axons fade as they converge on the tract roots: the tract takes over, no blow-out at the hub)
    // each myelin sheath swells and narrows at its ends (a bead, not a hard-cut bar)
    const sheath = rgb(pyr ? '#a8ecff' : '#8fd0ff', pyr ? 0.36 : 0.24), bare = rgb('#4f8fff', 0.09);
    const node = c.node, per = c.node + c.gap, ini = c.initial;
    const prof = (q) => { const m = q - ini; if (m < 0) return 0; const t = m % per; return t > node ? 0 : Math.sin(Math.PI * Math.min(1, t / node)) ** 0.6; };
    for (let i = 1; i < ax.pts.length; i++) {
      const p0 = prof(ax.arc[i - 1]), p1 = prof(ax.arc[i]), wMax = pyr ? 1.3 : 0.85;
      const f0 = c.proj ? 1 - 0.85 * smooth01(ax.arc[i - 1] / ax.length) : 1, f1 = c.proj ? 1 - 0.85 * smooth01(ax.arc[i] / ax.length) : 1;
      const k0 = [0, 1, 2].map((j) => bare[j] + (sheath[j] - bare[j]) * p0), k1 = [0, 1, 2].map((j) => bare[j] + (sheath[j] - bare[j]) * p1);
      rib(ax.pts[i - 1], ax.pts[i], 0.4 + (wMax - 0.4) * p0, 0.4 + (wMax - 0.4) * p1, scaleC(k0, f0), scaleC(k1, f1), ax.arc[i - 1], ax.arc[i], delay, lobe, seed, 0.25 + 0.3 * Math.max(p0, p1));
    }
    // the soma: hot core, membrane, halo
    pt(s.p, rgb(pyr ? (R() < 0.15 ? '#d8b0ff' : '#b8faff') : '#8fc8ff', pyr ? 0.95 : 0.7), pyr ? m.somaR * 3.2 : m.somaR * 3, 0, lobe, seed, 0, delay);
  }
  // synapses: a terminal twig from the axon to the other neuron's dendrite tip, a spark at the contact
  for (const y of syn) {
    const a = cells[y.from], b = cells[y.to], from = a.ax.pts[y.at], tip = b.m.tips[y.tip].p, q0 = a.ax.arc[y.at];
    const dl = Math.hypot(tip.x - from.x, tip.y - from.y, tip.z - from.z), mid = { x: (from.x + tip.x) / 2 + (R() - 0.5) * dl * 0.25, y: (from.y + tip.y) / 2 + (R() - 0.5) * dl * 0.25, z: (from.z + tip.z) / 2 + (R() - 0.5) * dl * 0.25 };
    const tc = rgb('#b67bff', 0.2);
    rib(from, mid, 0.5, 0.42, tc, tc, q0, q0 + dl / 2, a.delay, a.s.lobe, a.seed);
    rib(mid, tip, 0.42, 0.34, tc, tc, q0 + dl / 2, q0 + dl, a.delay, a.s.lobe, a.seed);
    pt(tip, rgb(SYN[(R() * SYN.length) | 0], 0.55 + R() * 0.2), 3.4 + R() * 1.4, 1, a.s.lobe, R(), q0 + dl, a.delay);
  }

  // ---------------------------------------------------------------- the fine secondary layer: neurites, glia, membrane
  for (let i = 0, n = lite ? 160 : 420; i < n; i++) {
    const d = randDir(R), r = radiusAt(d.x, d.y, d.z) * Math.pow(R(), 0.4) * 0.95;
    let p = { x: C.x + d.x * r, y: C.y + d.y * r, z: C.z + d.z * r };
    if (!brainInside(p.x, p.y, p.z)) continue;
    let dir = randDir(R), q = 0;
    const c = rgb(R() < 0.2 ? '#8a6bff' : R() < 0.5 ? '#1fa8c0' : '#2a7fd8', 0.05 + R() * 0.04), lobe = lobeOfDir(d), seed = R(), delay = fireDelay(p);
    for (let k = 0; k < 4; k++) {
      dir = { x: dir.x + (R() - 0.5) * 0.7, y: dir.y + (R() - 0.5) * 0.7, z: dir.z + (R() - 0.5) * 0.7 };
      const l = Math.hypot(dir.x, dir.y, dir.z) || 1, st = 2 + R() * 2.5, nq = addp(p, dir, st / l);
      line(p, nq, c, -30 - q, -30 - q - st, delay, lobe, seed); p = nq; q += st;
    }
  }
  for (let i = 0, n = lite ? 350 : 900; i < n; i++) {
    const d = randDir(R), r = radiusAt(d.x, d.y, d.z) * Math.pow(R(), 0.45) * 0.96, p = { x: C.x + d.x * r, y: C.y + d.y * r, z: C.z + d.z * r };
    if (!brainInside(p.x, p.y, p.z)) continue;
    pt(p, rgb(R() < 0.2 ? '#b06bff' : R() < 0.5 ? '#1aa3b8' : '#1f7fd0', 0.05 + R() * 0.05), 1.3 + R() * 1.4, 2, NONE, R());
  }
  // the pia: the folded surface drawn as fine strokes along the gyri (the sulci stay dark), so the hemispheres, the
  // fissures, the lobes and the cerebellum's folia read as a brain at overview distance; a few specks in between
  const onSurf = (p) => { const d = { x: p.x - C.x, y: p.y - C.y, z: p.z - C.z }, l = Math.hypot(d.x, d.y, d.z) || 1, r = radiusAt(d.x / l, d.y / l, d.z / l) * 0.985; return { x: C.x + d.x / l * r, y: C.y + d.y / l * r, z: C.z + d.z / l * r }; };
  const cerebAt = (p) => p.z < -50 && p.y < 26;
  const foldAt = (p) => (cerebAt(p) ? Math.sin(p.y * 0.95 + p.z * 0.12) : cortexFold(p.x, p.y, p.z) * 3);
  for (let i = 0, n = lite ? 2600 : 7000; i < n; i++) {
    const d = randDir(R); let p = onSurf({ x: C.x + d.x * 50, y: C.y + d.y * 50, z: C.z + d.z * 50 });
    const f = foldAt(p); if (f < 0.05) continue;
    const lobe = lobeOfDir(d), seed = R(), delay = fireDelay(p), k = (0.1 + R() * 0.07) * (0.6 + 0.4 * Math.min(1, f));
    const c = rgb(R() < 0.07 ? '#ff7ae6' : R() < 0.5 ? '#5fd8ff' : '#4fb8ff', k);
    let dir = randDir(R);
    for (let st = 0; st < 3; st++) {
      // along the crown: perpendicular to both the surface normal and the fold gradient
      const e = 0.8, gx = foldAt({ x: p.x + e, y: p.y, z: p.z }) - foldAt({ x: p.x - e, y: p.y, z: p.z }), gy = foldAt({ x: p.x, y: p.y + e, z: p.z }) - foldAt({ x: p.x, y: p.y - e, z: p.z }), gz = foldAt({ x: p.x, y: p.y, z: p.z + e }) - foldAt({ x: p.x, y: p.y, z: p.z - e });
      const nx = p.x - C.x, ny = p.y - C.y, nz = p.z - C.z;
      let t = { x: ny * gz - nz * gy, y: nz * gx - nx * gz, z: nx * gy - ny * gx };
      const tl = Math.hypot(t.x, t.y, t.z);
      t = tl > 1e-6 ? { x: t.x / tl, y: t.y / tl, z: t.z / tl } : dir;
      if (t.x * dir.x + t.y * dir.y + t.z * dir.z < 0) t = { x: -t.x, y: -t.y, z: -t.z };
      dir = t;
      const q = onSurf(addp(p, t, 2.4)); if (!brainInside(q.x, q.y, q.z) && !brainInside((q.x + C.x * 0.02) / 1.02, q.y, q.z)) break;
      line(p, q, c, 30, 30, delay, lobe, seed); p = q;
    }
  }
  for (let i = 0, n = lite ? 1200 : 3500; i < n; i++) {
    const d = randDir(R), r = radiusAt(d.x, d.y, d.z) * (0.975 + R() * 0.025), p = { x: C.x + d.x * r, y: C.y + d.y * r, z: C.z + d.z * r };
    if (foldAt(p) < -0.1) continue;
    pt(p, rgb(R() < 0.08 ? '#ff7ae6' : '#5fd8ff', 0.06 + R() * 0.05), 1.2 + R() * 1.0, 2, lobeOfDir(d), R(), 30, fireDelay(p));
  }
  // the nucleus at the hub (nucleolus, chromatin specks, envelope)
  for (let i = 0, n = lite ? 160 : 420; i < n; i++) {
    const d = randDir(R), shell = R() < 0.55, r = shell ? 6.5 + R() * 0.7 : Math.pow(R(), 0.6) * 5.5;
    pt({ x: HUB.x + d.x * r, y: HUB.y + d.y * r, z: HUB.z + d.z * r }, rgb(shell ? '#7ff6ff' : R() < 0.5 ? '#ff7ae6' : '#ffd27a', shell ? 0.07 : 0.1), shell ? 1.1 : 1.3 + R(), 2, NONE, R());
  }
  // plankton dust around
  if (withDust) for (let i = 0; i < 1200; i++) {
    const r = 300 + R() * 1200, t = R() * Math.PI * 2, y = (R() - 0.3) * 800;
    pt({ x: Math.cos(t) * r, y, z: Math.sin(t) * r }, rgb(R() < 0.2 ? '#ff4fd8' : R() < 0.5 ? '#20c8b0' : '#2a8fc6', 0.25), 1.6 + R() * 1.6, R() < 0.2 ? 1 : 2, NONE, R());
  }

  // ---------------------------------------------------------------- bake
  const counts = RB.count + L.count + P.count;
  const bake = (g, Ctor, mat, order = 0) => { if (!g) return; geos.push(g); const o = new Ctor(releaseAfterUpload(g), mat); o.frustumCulled = false; o.renderOrder = order; root.add(o); };
  bake(L.geometry(THREE), THREE.LineSegments, lineMat);
  bake(RB.geometry(THREE), THREE.Mesh, ribMat, 1);
  bake(P.geometry(THREE), THREE.Points, pointMat, 2);
  const sprite = (color, opacity, scale) => { const m = new THREE.SpriteMaterial({ map: glowMap, color, transparent: true, opacity, blending: THREE.AdditiveBlending, depthWrite: false }); mats.push(m); const s = new THREE.Sprite(m); s.scale.setScalar(scale); return s; };
  const aura = sprite('#0a5f7a', 0.03, 1); aura.position.set(C.x, C.y, C.z); aura.scale.set(560, 440, 1); root.add(aura);
  const nucleus = sprite(IDLE_MOOD, 0.08, 26); nucleus.position.set(HUB.x, HUB.y, HUB.z); root.add(nucleus);
  const hubGlow = sprite('#ff7ae6', 0, 20); hubGlow.position.copy(nucleus.position); root.add(hubGlow);

  // ---------------------------------------------------------------- live state
  let hubFlash = 0, moodFlash = 0, beatPh = 0;
  const fire = [-1, -1, -1, -1, -1];
  const hubCol = new THREE.Color('#ff7ae6'), moodIdle = new THREE.Color(IDLE_MOOD), moodCol = new THREE.Color(IDLE_MOOD), moodShown = new THREE.Color(IDLE_MOOD);
  const pink = new THREE.Color('#ff5ad8');
  const bump = (s, c, w) => Math.exp(-(((s - c) / w) ** 2));
  function flashHub(color, amount = 0.6) { hubFlash = Math.min(1, hubFlash + amount); if (color) hubCol.copy(color); }
  function mood(color) { if (color) { moodCol.copy(color); moodFlash = 1; } }
  /** Code activity: an action potential through the matching lobe, in the colour of the action. */
  function lobe(kind, color) {
    const i = lobeOfKind(kind); fire[i] = 0;
    if (color) { U.uFireCol.value[i].copy(color).lerp(pink, 0.2); mood(color); }
  }
  function setViewport(heightPx) { U.uScale.value = Math.max(1, heightPx) / 2; U.uMinPx.value = Math.max(1, heightPx / 900) * 1.15; }
  function update(dt, t, act) {
    U.uTime.value = t; U.uAct.value = act;
    for (let i = 0; i < 5; i++) { if (fire[i] >= 0) { fire[i] += dt; if (fire[i] > 2.6) fire[i] = -1; } U.uFire.value[i] = fire[i]; }
    hubFlash *= Math.exp(-dt * 2.5); if (hubFlash < 0.01) hubFlash = 0;
    moodFlash = Math.max(0, moodFlash - dt * 0.12);
    moodShown.copy(moodIdle).lerp(moodCol, Math.min(1, moodFlash * 1.6));
    beatPh += dt * (50 + act * 40) / 60;
    const p = beatPh % 1, beat = (bump(p, 0.06, 0.05) + 0.5 * bump(p, 0.26, 0.05)) * (0.2 + 0.8 * act);
    nucleus.material.color.copy(moodShown); nucleus.material.opacity = 0.04 + beat * 0.035 + hubFlash * 0.05; nucleus.scale.setScalar(22 + beat * 4);
    hubGlow.material.color.copy(hubCol); hubGlow.material.opacity = hubFlash * 0.22; hubGlow.scale.setScalar(16 + hubFlash * 12);
    return hubFlash > 0 || moodFlash > 0 || fire.some((x) => x >= 0);
  }
  function dispose() { for (const g of geos) g.dispose(); for (const m of mats) m.dispose(); }
  return { object3d: root, flashHub, lobe, mood, setViewport, update, dispose, vertexCount: () => counts, bloomK: 0.55, neuronCount: cells.length };
}

/** Helix has no eyes: a silent stub with the eyes contract (overview.js). */
export function createHelixEyes(THREE) {
  const root = new THREE.Group(), c = new THREE.Color('#3fe8ff');
  return { object3d: root, opticPaths: [], activity(color) { if (color) c.copy(color); }, pulse() {}, update() { return false; }, color: () => c, dispose() {} };
}
