// "Circuit" style brain decor: the same silhouette as the Neural brain, drawn as an electronic wireframe.
// Layers, outside in: holographic dust and a faint grid floor far below, a geodesic wireframe shell following the
// folded surface (plus a second, sparser one inside), dense PCB trace bundles routed over the surface and on three
// deeper shells (Manhattan paths with 45° chamfers, via rings at their ends), chip pads at the lobe centres with
// their pin fans, and the processor die at the hub (root of the code tree) with its pin fans and a rotating ring.
// Data packets run along the traces (shader), the active lobe lights up, the die beats like the Neural orb.
//
//   const B = createCircuitBrain(THREE, { glowMap, withDust, lite });  scene.add(B.object3d);
//   B.flashHub(color, amount) ; B.lobe(kind, color) ; B.setViewport(heightPx) ; B.update(dt, t, act) ; B.dispose()
import { BRAIN_C, BRAIN_HUB } from './brain-layout.js';
import { rng, surfaceGrid, traceBundle, resample, tangentFrame, onShell, lobeOfDir, lobeOfKind } from './circuit-layout.js';
import { circuitUniforms, traceMaterial, padMaterial, circuitBuffers } from './circuit-mat.js';
import { releaseAfterUpload } from './body.js';

const CH_HUB = 4, CH_NONE = 5, CH_CHIP = 6;
const LINE_PAL = ['#38d8ff', '#2f8dff', '#5fe6ff', '#6f9dff', '#9fe8ff'];
const COPPER = ['#ff9d4d', '#e8b062', '#ffbf7a'];
const IDLE_MOOD = '#3fe0ff';

// channels: 0..3 lobes (front, top, back, low), 4 hub fans, 5 neutral, 6 the AI chip (mood color)
// w carries the channel: chanTint adds the signal wave that leaves the chip through the active lobe's traces
const CHAN = `uniform float uCh[7]; uniform vec3 uChCol[7]; uniform float uBeat; uniform float uWave[5]; uniform vec3 uHubP;
  vec4 chanState(float ch){ int i=int(ch+.5); return vec4(i==4?1.+uBeat*.45:(i==6?.8+uBeat*.9:1.), uCh[i]*(i==4?.5:1.), 0., ch); }
  vec3 chanFlash(float ch){ return uChCol[int(ch+.5)]; }
  vec3 chanTint(vec3 c, vec3 p, float w){ int i=int(w+.5); if(i>4) return c; float t=uWave[i]; if(t<0.) return c;
    float d=length(p-uHubP), wv=exp(-pow((d-t*230.)/10.,2.))*max(0.,1.-t/.8);
    return c*(1.+wv*2.)+uChCol[i]*wv*.35; }`;

/** Geodesic sphere directions and edges (icosahedron subdivided `level` times). */
function geodesic(level) {
  const t = (1 + Math.sqrt(5)) / 2;
  let V = [[-1, t, 0], [1, t, 0], [-1, -t, 0], [1, -t, 0], [0, -1, t], [0, 1, t], [0, -1, -t], [0, 1, -t], [t, 0, -1], [t, 0, 1], [-t, 0, -1], [-t, 0, 1]]
    .map(([x, y, z]) => { const l = Math.hypot(x, y, z); return [x / l, y / l, z / l]; });
  let F = [[0, 11, 5], [0, 5, 1], [0, 1, 7], [0, 7, 10], [0, 10, 11], [1, 5, 9], [5, 11, 4], [11, 10, 2], [10, 7, 6], [7, 1, 8],
    [3, 9, 4], [3, 4, 2], [3, 2, 6], [3, 6, 8], [3, 8, 9], [4, 9, 5], [2, 4, 11], [6, 2, 10], [8, 6, 7], [9, 8, 1]];
  for (let l = 0; l < level; l++) {
    const mid = new Map(), F2 = [];
    const m = (a, b) => {
      const k = a < b ? a * 1e6 + b : b * 1e6 + a; if (mid.has(k)) return mid.get(k);
      const p = [V[a][0] + V[b][0], V[a][1] + V[b][1], V[a][2] + V[b][2]], n = Math.hypot(...p);
      V.push([p[0] / n, p[1] / n, p[2] / n]); mid.set(k, V.length - 1); return V.length - 1;
    };
    for (const [a, b, c] of F) { const ab = m(a, b), bc = m(b, c), ca = m(c, a); F2.push([a, ab, ca], [b, bc, ab], [c, ca, bc], [ab, bc, ca]); }
    F = F2;
  }
  const E = new Set(), edges = [];
  for (const f of F) for (let k = 0; k < 3; k++) {
    const a = f[k], b = f[(k + 1) % 3], key = a < b ? a * 1e6 + b : b * 1e6 + a;
    if (!E.has(key)) { E.add(key); edges.push([a, b]); }
  }
  return { V, edges };
}

export function createCircuitBrain(THREE, { glowMap, withDust = true, lite = false }) {
  const root = new THREE.Group();
  const geos = [], mats = [];
  const R = rng(4242421);
  const radiusAt = surfaceGrid(lite ? 72 : 128, lite ? 36 : 64);
  const C = BRAIN_C, HUB = BRAIN_HUB;
  const col = new THREE.Color();
  const GAIN = 0.3;                 // all the brain's lines and pads: thousands of them add up (additive blending)
  const rgb = (hex, k) => { col.set(hex).multiplyScalar(k * GAIN); return [col.r, col.g, col.b]; };
  const dens = lite ? 0.3 : 1;

  const U = circuitUniforms(THREE, {
    uCh: { value: [0, 0, 0, 0, 0, 0, 0.5] }, uChCol: { value: Array.from({ length: 7 }, () => new THREE.Color('#00e5ff')) }, uBeat: { value: 0 },
    uWave: { value: [-1, -1, -1, -1, -1] }, uHubP: { value: new THREE.Vector3(BRAIN_HUB.x, BRAIN_HUB.y, BRAIN_HUB.z) },
  });
  U.uChCol.value[CH_CHIP].set(IDLE_MOOD);
  const traceMat = traceMaterial(THREE, U, CHAN, { farK: lite ? 700 : 560 }), padMat = padMaterial(THREE, U, CHAN);
  mats.push(traceMat, padMat);
  const B = circuitBuffers();
  const surf = (d, depth) => { const r = radiusAt(d.x, d.y, d.z) * depth; return { x: C.x + d.x * r, y: C.y + d.y * r, z: C.z + d.z * r }; };
  const randDir = () => { let d; do { d = { x: R() * 2 - 1, y: R() * 2 - 1, z: R() * 2 - 1 }; } while (Math.hypot(d.x, d.y, d.z) > 1 || Math.hypot(d.x, d.y, d.z) < 0.1); const l = Math.hypot(d.x, d.y, d.z); return { x: d.x / l, y: d.y / l, z: d.z / l }; };

  // ---------------------------------------------------------------- geodesic wireframe shells
  {
    const shells = lite ? [[3, 1.0, 0.07]] : [[4, 1.0, 0.075], [3, 0.9, 0.04]];
    for (const [level, depth, k] of shells) {
      const { V, edges } = geodesic(level), P = V.map(([x, y, z]) => ({ d: { x, y, z }, p: surf({ x, y, z }, depth) }));
      for (const [a, b] of edges) {
        const pa = P[a], pb = P[b];
        if (Math.hypot(pa.p.x - pb.p.x, pa.p.y - pb.p.y, pa.p.z - pb.p.z) > (level >= 4 ? 16 : 30)) continue;   // across the fissure: no long struts
        B.seg(pa.p, pb.p, rgb(LINE_PAL[(R() * 2) | 0], k * (0.7 + R() * 0.6)), 0, 0, 0, lobeOfDir(pa.d), 0);
      }
      for (const v of P) if (R() < (depth === 1 ? 0.5 : 0.25)) B.pad(v.p, rgb('#8fdcff', (depth === 1 ? 0.35 : 0.2) * (0.6 + R() * 0.6)), 1.3, 2, CH_NONE, R());
    }
  }

  // ---------------------------------------------------------------- substrate: solder-mask dots, darker in the folds
  {
    const rot = (d, ax, a) => { const c = Math.cos(a), s = Math.sin(a); return ax ? { x: d.x * c - d.y * s, y: d.x * s + d.y * c, z: d.z } : { x: d.x, y: d.y * c - d.z * s, z: d.y * s + d.z * c }; };
    for (let i = 0, n = lite ? 1800 : 7000; i < n; i++) {
      const d = randDir(), r = radiusAt(d.x, d.y, d.z);
      let avg = 0; for (const [ax, a] of [[0, 0.07], [0, -0.07], [1, 0.07], [1, -0.07]]) { const q = rot(d, ax, a), l = Math.hypot(q.x, q.y, q.z); avg += radiusAt(q.x / l, q.y / l, q.z / l) / 4; }
      const crest = Math.max(0, Math.min(1, 0.5 + (r - avg) / 4));       // 0 deep in a fold, 1 on a crest
      const p = { x: C.x + d.x * r * 0.995, y: C.y + d.y * r * 0.995, z: C.z + d.z * r * 0.995 };
      B.pad(p, rgb(crest > 0.55 ? '#2fd6a6' : '#167a6a', 0.025 + crest * crest * 0.08), 1.3 + crest * 0.8, 2, lobeOfDir(d), R());
    }
  }

  // ---------------------------------------------------------------- PCB trace bundles: surface and three deeper shells
  const vias = (pts3, c, ch, size = 2.0) => { B.pad(pts3[0], c, size, 0, ch, R()); B.pad(pts3[pts3.length - 1], c, size, 0, ch, R()); };
  function bundle(d0, depth, opts) {
    const r0 = radiusAt(d0.x, d0.y, d0.z) * depth; if (r0 < 18) return 0;
    const F = tangentFrame(d0, R() * Math.PI), lobe = lobeOfDir(d0);
    const lanes = traceBundle(R, [0, 0], opts);
    const surface = depth > 0.95;
    // printed circuit: on the surface a third of the bundles are copper, with a dim relief line just under them
    const copper = surface && R() < 0.34;
    const hex = copper ? COPPER[(R() * COPPER.length) | 0] : R() < 0.08 ? '#ff4fd8' : R() < 0.06 ? '#ffb347' : LINE_PAL[(R() * LINE_PAL.length) | 0];
    const k = (surface ? (copper ? 0.13 : 0.16) + R() * 0.14 : 0.07 + R() * 0.07) * (lite ? 1.5 : 1);
    const spd = R() < 0.65 ? 0.6 + R() * 1.1 : 0;
    let n = 0;
    lanes.forEach((lane, li) => {
      const pl = resample(lane, 3), pts = pl.map(([u, v]) => onShell(radiusAt, d0, F, u, v, depth, r0));
      B.line(pts, rgb(hex, k * (0.8 + R() * 0.4)), R(), lobe, spd);
      if (copper && !lite) B.line(pl.map(([u, v]) => onShell(radiusAt, d0, F, u, v, depth * 0.985, r0)), rgb('#7a3a10', k * 0.9), 0, lobe, 0);
      // via rings at the lane ends (staggered: every other lane a bit bigger), a solder dot on some corners
      vias(pts, rgb(hex, k * 2.2), lobe, (li % 2 ? 1.6 : 2.2) * (surface ? 1 : 0.8));
      n += pts.length;
    });
    return n;
  }
  {
    const nSurf = Math.round(330 * dens), nIn = Math.round(260 * dens);
    for (let i = 0; i < nSurf; i++) {
      const d0 = randDir(); if (d0.y < -0.7) { i--; continue; }
      bundle(d0, 0.985, { lanes: 2 + ((R() * 7) | 0), pitch: 1.3 + R() * 0.7, turns: 2 + ((R() * 5) | 0), minLen: 6, maxLen: 26, chamferR: 3.5, dir: (R() * 4) | 0 });
    }
    for (let i = 0; i < nIn; i++) {
      const d0 = randDir(), depth = [0.88, 0.76, 0.62][(R() * 3) | 0];
      bundle(d0, depth, { lanes: 2 + ((R() * 5) | 0), pitch: 1.4 + R() * 0.8, turns: 2 + ((R() * 4) | 0), minLen: 6, maxLen: 22, chamferR: 3, dir: (R() * 4) | 0 });
    }
  }

  // ---------------------------------------------------------------- chip pads at the lobe centres, with pin fans
  const CHIPS = [[0.38, 0.3, 0.87], [0.42, 0.86, 0.1], [0.36, 0.34, -0.87], [0.97, -0.08, 0.22]];
  for (const [ax, ay, az] of CHIPS) for (const s of [-1, 1]) {
    const dd = { x: ax * s, y: ay, z: az }, l = Math.hypot(dd.x, dd.y, dd.z), d0 = { x: dd.x / l, y: dd.y / l, z: dd.z / l };
    const lobe = lobeOfDir(d0), F = tangentFrame(d0, 0.3 * s), r0 = radiusAt(d0.x, d0.y, d0.z) * 1.0;
    const at = (u, v, depth = 1.0) => onShell(radiusAt, d0, F, u, v, depth, r0);
    const H = lite ? 6.5 : 7.5, cc = rgb('#7ff0ff', 0.5), dim = rgb('#38d8ff', 0.22);
    const square = (h, c, depth = 1.0) => { const q = [[-h, -h], [h, -h], [h, h], [-h, h], [-h, -h]].map(([u, v]) => at(u, v, depth)); B.line(q, c, R(), lobe, 0); };
    square(H, cc); square(H * 0.62, cc); square(H * 0.3, rgb('#ffffff', 0.35));
    for (let a = -1; a <= 1; a += 0.5) for (let b = -1; b <= 1; b += 0.5) B.pad(at(a * H * 0.45, b * H * 0.45), rgb('#9ff4ff', 0.55), 1.4, 1, lobe, R());
    // pins on the four sides, each leading into a short trace that leaves the chip (pin fan)
    const PINS = lite ? 4 : 7;
    for (let side = 0; side < 4; side++) for (let k = 0; k < PINS; k++) {
      const t = (k + 0.5) / PINS * 2 - 1, out = [[1, 0], [0, 1], [-1, 0], [0, -1]][side], tan = [-out[1], out[0]];
      const base = [out[0] * H + tan[0] * t * H * 0.85, out[1] * H + tan[1] * t * H * 0.85];
      const pin = [base[0] + out[0] * 2.5, base[1] + out[1] * 2.5];
      B.line([at(...base), at(...pin)], cc, R(), lobe, 0);
      const L1 = 4 + R() * 10, L2 = 6 + R() * 16, turn = R() < 0.5 ? 1 : -1;
      const knee = [pin[0] + out[0] * L1, pin[1] + out[1] * L1];
      const end = [knee[0] + (out[0] + tan[0] * turn) * L2 * 0.7, knee[1] + (out[1] + tan[1] * turn) * L2 * 0.7];
      const pts = resample([pin, knee, end], 3).map(([u, v]) => at(u, v));
      B.line(pts, dim, R(), lobe, 1.2 + R());
      B.pad(pts[pts.length - 1], rgb('#7ff0ff', 0.45), 1.8, 0, lobe, R());
    }
  }

  // ---------------------------------------------------------------- processor die at the hub, pin fans into the volume
  const ringGroup = new THREE.Group(); ringGroup.position.set(HUB.x, HUB.y, HUB.z);
  {
    const H = 8.5, y = HUB.y, P = (x, z, dy = 0) => ({ x: HUB.x + x, y: y + dy, z: HUB.z + z });
    // the socket under the AI chip: a flat frame (the chip itself stands up and faces the camera, below)
    B.line([P(-H, -H), P(H, -H), P(H, H), P(-H, H), P(-H, -H)], rgb('#7ff0ff', 0.35), R(), CH_HUB, 0);
    // pins: 4 sides x N; each pin leaves horizontally, then climbs at 45° toward a point of the inner shells
    const N = lite ? 6 : 12;
    for (let side = 0; side < 4; side++) for (let k = 0; k < N; k++) {
      const t = ((k + 0.5) / N * 2 - 1) * H * 0.9, out = [[1, 0], [0, 1], [-1, 0], [0, -1]][side], tan = [-out[1], out[0]];
      const base = P(out[0] * H + tan[0] * t, out[1] * H + tan[1] * t), tip = P(out[0] * (H + 3) + tan[0] * t, out[1] * (H + 3) + tan[1] * t);
      B.seg(base, tip, rgb('#7ff0ff', 0.55), 0, 3, R(), CH_HUB, 0);
      B.pad(tip, rgb('#9ff4ff', 0.5), 1.1, 1, CH_HUB, R());
      for (let f = 0; f < (lite ? 1 : 2); f++) {
        const dir = { x: out[0] + tan[0] * t / H * 0.6 + (R() - 0.5) * 0.4, y: (R() - 0.35) * 1.4, z: out[1] + tan[1] * t / H * 0.6 + (R() - 0.5) * 0.4 };
        const l = Math.hypot(dir.x, dir.y, dir.z), d = { x: dir.x / l, y: dir.y / l, z: dir.z / l };
        const target = surf(d, 0.45 + R() * 0.4);
        const run = 6 + R() * 10, knee = { x: tip.x + out[0] * run, y: tip.y, z: tip.z + out[1] * run };
        const dy = target.y - knee.y, h = Math.hypot(target.x - knee.x, target.z - knee.z), k45 = Math.min(1, Math.abs(dy) / Math.max(1e-3, h));
        const knee2 = { x: knee.x + (target.x - knee.x) * k45, y: target.y, z: knee.z + (target.z - knee.z) * k45 };
        const pts = [tip, knee, knee2, target];
        B.line(pts, rgb(f ? '#5fa8ff' : '#38d8ff', 0.2 + R() * 0.12), R(), CH_HUB, 1.4 + R() * 1.2, 3);
        B.pad(target, rgb('#7ff0ff', 0.5), 1.9, 0, lobeOfDir(d), R());
      }
    }
    // rotating ring around the die: octagon with tick marks (separate object, its own rotation)
    const rg = circuitBuffers(), O = (r, a) => ({ x: Math.cos(a) * r, y: 0, z: Math.sin(a) * r });
    for (const r of [15, 17.5]) for (let k = 0; k < 8; k++) rg.seg(O(r, k / 8 * Math.PI * 2 + Math.PI / 8), O(r, (k + 1) / 8 * Math.PI * 2 + Math.PI / 8), rgb('#7ff0ff', r < 16 ? 0.35 : 0.2), 0, 0, 0, CH_HUB, 0);
    for (let k = 0; k < 48; k++) { const a = k / 48 * Math.PI * 2; rg.seg(O(17.8, a), O(k % 6 ? 19 : 21, a), rgb('#9ff4ff', k % 6 ? 0.25 : 0.5), 0, 0, 0, CH_HUB, 0); }
    const g = rg.geometries(THREE);
    geos.push(g.lines); const ring = new THREE.LineSegments(g.lines, traceMat); ring.frustumCulled = false; ringGroup.add(ring);
    ringGroup.rotation.x = 0.35;
  }
  root.add(ringGroup);

  // ---------------------------------------------------------------- the AI chip (the model): faces the camera, pulses in the mood color
  const chip = new THREE.Group(); chip.position.set(HUB.x, HUB.y + 2, HUB.z);
  let chipCount = 0;
  {
    const S = lite ? 18 : 22, cb = circuitBuffers(), Q = (x, y, z = 0) => ({ x, y, z });
    const box = (h, z, c, ch = 0.18) => { const k = h * ch; cb.line([Q(-h + k, -h, z), Q(h - k, -h, z), Q(h, -h + k, z), Q(h, h - k, z), Q(h - k, h, z), Q(-h + k, h, z), Q(-h, h - k, z), Q(-h, -h + k, z), Q(-h + k, -h, z)], c, R(), CH_CHIP, 0); };
    box(S, 0, rgb('#bff6ff', 1.4)); box(S * 0.94, 0.4, rgb('#7ff0ff', 0.8)); box(S, -2.5, rgb('#7ff0ff', 0.5));
    box(S * 0.7, 0.6, rgb('#ffffff', 0.9), 0.06); box(S * 0.64, 0.6, rgb('#7ff0ff', 0.5), 0.06);
    for (const [x, y] of [[-1, -1], [1, -1], [1, 1], [-1, 1]]) cb.seg(Q(x * S * 0.82, y * S * 0.82, 0), Q(x * S * 0.82, y * S * 0.82, -2.5), rgb('#7ff0ff', 0.3), 0, 0, 0, CH_CHIP, 0);
    // pins on the four sides with a pad at each tip
    const N = lite ? 7 : 11;
    for (let side = 0; side < 4; side++) for (let k = 0; k < N; k++) {
      const t = ((k + 0.5) / N * 2 - 1) * S * 0.78, o = [[1, 0], [0, 1], [-1, 0], [0, -1]][side], tn = [-o[1], o[0]];
      const a = Q(o[0] * S + tn[0] * t, o[1] * S + tn[1] * t), b = Q(o[0] * (S + 4.5) + tn[0] * t, o[1] * (S + 4.5) + tn[1] * t);
      cb.seg(a, b, rgb('#9ff4ff', 0.7), 0, 4.5, R(), CH_CHIP, 0); cb.pad(b, rgb('#bff6ff', 0.6), 1.6, 1, CH_CHIP, R());
    }
    // the letters "AI", in bold strokes (three parallel lines each)
    const h = S * 0.46, strokes = [
      [[-h * 1.05, -h], [-h * 0.45, h]], [[-h * 0.45, h], [h * 0.15, -h]], [[-h * 0.8, -h * 0.2], [-h * 0.1, -h * 0.2]],
      [[h * 0.7, -h], [h * 0.7, h]], [[h * 0.42, h], [h * 0.98, h]], [[h * 0.42, -h], [h * 0.98, -h]],
    ];
    for (const [[x0, y0], [x1, y1]] of strokes) {
      const dx = x1 - x0, dy = y1 - y0, l = Math.hypot(dx, dy), nx = -dy / l, ny = dx / l;
      for (const o of [-0.9, -0.45, 0, 0.45, 0.9]) cb.seg(Q(x0 + nx * o, y0 + ny * o, 0.9), Q(x1 + nx * o, y1 + ny * o, 0.9), rgb('#e8fcff', 1.25), 0, l, R(), CH_CHIP, 0);
    }
    cb.pad(Q(-S * 0.72, S * 0.72, 0.8), rgb('#ffffff', 0.9), 2.2, 0, CH_CHIP, R());   // pin-1 marker
    for (let a = 0; a < 6; a++) for (let b = 0; b < 6; b++) cb.pad(Q((a / 5 - 0.5) * S * 1.1, (b / 5 - 0.5) * S * 1.1, 0.5), rgb('#7ff0ff', 0.12), 0.9, 2, CH_CHIP, R());
    const g = cb.geometries(THREE);
    // billboard around the vertical axis: turned toward the camera just before it is drawn
    const face = (renderer, scene, camera) => { const y = Math.atan2(camera.position.x - chip.position.x, camera.position.z - chip.position.z); if (y !== chip.rotation.y) { chip.rotation.y = y; chip.updateMatrixWorld(true); } };
    for (const [geo, Obj, mat] of [[g.lines, THREE.LineSegments, traceMat], [g.pads, THREE.Points, padMat]]) {
      geos.push(geo); const o = new Obj(releaseAfterUpload(geo), mat); o.frustumCulled = false; o.renderOrder = 4; o.onBeforeRender = face; chip.add(o);
    }
    // a dark opaque die behind the strokes: hides the brain's traces behind the chip so 'AI' reads against black
    const plateGeo = new THREE.PlaneGeometry(S * 2.1, S * 2.1), plateMat = new THREE.MeshBasicMaterial({ color: '#01040a' });
    geos.push(plateGeo); mats.push(plateMat);
    const plate = new THREE.Mesh(plateGeo, plateMat); plate.position.z = -1.2; plate.renderOrder = -1; plate.onBeforeRender = face; chip.add(plate);
    chipCount = cb.lineVerts + cb.padCount;
  }
  root.add(chip);

  // ---------------------------------------------------------------- holographic dust, grid floor far below
  if (withDust) {
    for (let i = 0; i < 1400; i++) {
      const r = 300 + R() * 1200, t = R() * Math.PI * 2, y = (R() - 0.3) * 700;
      B.pad({ x: Math.cos(t) * r, y, z: Math.sin(t) * r }, rgb(R() < 0.15 ? '#ff4fd8' : '#2a8fc6', 0.35), 1.6 + R() * 1.4, R() < 0.3 ? 1 : 2, CH_NONE, R());
    }
    const GY = -640, ring = (r, k) => { const pts = []; for (let a = 0; a <= 96; a++) pts.push({ x: Math.cos(a / 96 * Math.PI * 2) * r, y: GY, z: Math.sin(a / 96 * Math.PI * 2) * r }); B.line(pts, rgb('#1d6fa8', k), R(), CH_NONE, 0); };
    for (let r = 120; r <= 1200; r += 120) ring(r, 0.09 * (1 - r / 1500));
    for (let k = 0; k < 36; k++) { const a = k / 36 * Math.PI * 2; B.seg({ x: Math.cos(a) * 120, y: GY, z: Math.sin(a) * 120 }, { x: Math.cos(a) * 1200, y: GY, z: Math.sin(a) * 1200 }, rgb('#1d6fa8', 0.05), 0, 1080, R(), CH_NONE, k % 3 ? 0 : 0.5); }
  }

  // ---------------------------------------------------------------- bake
  const lineCount = B.lineVerts, padCount = B.padCount;
  {
    const g = B.geometries(THREE);
    if (g.lines) { geos.push(g.lines); const o = new THREE.LineSegments(releaseAfterUpload(g.lines), traceMat); o.frustumCulled = false; root.add(o); }
    if (g.pads) { geos.push(g.pads); const o = new THREE.Points(releaseAfterUpload(g.pads), padMat); o.frustumCulled = false; root.add(o); }
  }
  const sprite = (color, opacity, scale) => { const m = new THREE.SpriteMaterial({ map: glowMap, color, transparent: true, opacity, blending: THREE.AdditiveBlending, depthWrite: false }); mats.push(m); const s = new THREE.Sprite(m); s.scale.setScalar(scale); return s; };
  const aura = sprite('#0d6cff', 0.02, 1); aura.position.copy(C); aura.scale.set(680, 520, 1); root.add(aura);
  const hubGlow = sprite('#7fd0ff', 0.15, 22); hubGlow.position.set(HUB.x, HUB.y, HUB.z); root.add(hubGlow);

  // ---------------------------------------------------------------- live state
  let hubFlash = 0, beatPh = 0, moodFlash = 0;
  const lobeFlash = [0, 0, 0, 0], wave = [-1, -1, -1, -1, -1];
  const hubBase = new THREE.Color('#7fd0ff'), hubCol = new THREE.Color('#7fd0ff');
  const moodIdle = new THREE.Color(IDLE_MOOD), moodCol = new THREE.Color(IDLE_MOOD), moodShown = new THREE.Color(IDLE_MOOD);
  const chipGlow = sprite(IDLE_MOOD, 0.1, 44); chipGlow.position.copy(chip.position); root.add(chipGlow);
  const bump = (s, c, w) => Math.exp(-(((s - c) / w) ** 2));
  function flashHub(color, amount = 0.6) { hubFlash = Math.min(1, hubFlash + amount); hubCol.copy(color); U.uChCol.value[CH_HUB].copy(color); }
  /** The AI chip takes the color of what Claude is doing (think, read, write, exec, recall), then cools down. */
  function mood(color) { if (color) { moodCol.copy(color); moodFlash = 1; } }
  /**
   * Code activity: the matching lobe lights up (think front, read top, write back, bash low) and a wave of light
   * leaves the chip through that lobe's traces.
   */
  function lobe(kind, color) {
    const i = lobeOfKind(kind); lobeFlash[i] = 1; wave[i] = 0; wave[CH_HUB] = 0;
    if (color) { U.uChCol.value[i].copy(color); mood(color); }
  }
  function setViewport(heightPx) { U.uScale.value = Math.max(1, heightPx) / 2; }
  function update(dt, t, act) {
    U.uTime.value = t; U.uAct.value = act;
    hubFlash *= Math.exp(-dt * 3); if (hubFlash < 0.01) hubFlash = 0;
    beatPh += dt * (60 + act * 50) / 60;
    const p = beatPh % 1, beat = (bump(p, 0.06, 0.035) + 0.6 * bump(p, 0.24, 0.035)) * (0.25 + 0.75 * act);
    for (let i = 0; i < 4; i++) { lobeFlash[i] = Math.max(0, lobeFlash[i] - dt * 0.7); U.uCh.value[i] = lobeFlash[i] * 0.55; }
    for (let i = 0; i < 5; i++) { if (wave[i] >= 0) { wave[i] += dt; if (wave[i] > 0.8) wave[i] = -1; } U.uWave.value[i] = wave[i]; }
    U.uCh.value[CH_HUB] = hubFlash; U.uBeat.value = beat;
    moodFlash = Math.max(0, moodFlash - dt * 0.12);
    moodShown.copy(moodIdle).lerp(moodCol, Math.min(1, moodFlash * 1.6));
    U.uChCol.value[CH_CHIP].copy(moodShown); U.uCh.value[CH_CHIP] = 0.55 + 0.45 * Math.min(1, moodFlash * 1.6);
    chipGlow.material.color.copy(moodShown);
    chipGlow.material.opacity = 0.025 + beat * 0.035 + hubFlash * 0.05; chipGlow.scale.setScalar(34 + beat * 6 + hubFlash * 8);
    ringGroup.rotation.y += dt * (0.25 + act * 0.6);
    hubGlow.material.color.copy(hubBase).lerp(hubCol, Math.min(1, hubFlash));
    hubGlow.material.opacity = 0.025 + hubFlash * 0.18 + beat * 0.05; hubGlow.scale.setScalar(14 + hubFlash * 8 + beat * 4);
    return hubFlash > 0 || moodFlash > 0 || lobeFlash.some((x) => x > 0) || wave.some((x) => x >= 0);
  }
  function dispose() { for (const g of geos) g.dispose(); for (const m of mats) m.dispose(); }
  const vertexCount = () => lineCount + padCount + chipCount;
  // glowCap: the dense centre keeps its colours instead of piling up to white (overview.js, GlowCapShader)
  return { object3d: root, flashHub, lobe, mood, setViewport, update, dispose, vertexCount, glowCap: { knee: 0.7, cap: 1 } };
}
