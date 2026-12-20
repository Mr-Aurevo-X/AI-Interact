// "Circuit" style body: no spine, no hippocampus. Claude's memory lives in constellations around the circuit-board
// brain, one per project folder (cosmos-layout.js), and the context window is a ring below the brain.
// - global layers: a deep star field, holographic dust, three dashed orbit rings around the brain;
// - per constellation: its stars are the memory beads (drawn by overview.js as stars), faint links between them
//   (spanning tree), a holographic frame (ring, ticks, a partial arc, corner brackets), a nebula of faint dust and a
//   PCB bus (three lanes with packets) from the brain surface out to it; its name as a label that scales and fades
//   with distance (full view only);
// - the context ring: a track, 96 cells lit up to the context fill (cyan, then amber, then red-orange near full), a
//   rotating tick ring, spokes to the brainstem cable; at a compaction it empties with a shockwave;
// - the CLAUDE.md halo on the hub, the live sessions on their folder's constellation.
// With a folder tree (overview.js passes each project's `tree`), the constellations cluster by sector, one per level-1
// folder (sub-folders contiguous inside it) under a faint group name (its path on hover); the main root's own
// constellation sits closest to the brain; a project without memories is an empty dashed frame, no stars.
// Same contract as body.js (build, flash, hover, beadPosition...) plus the optional hooks overview.js looks for.
//
//   const B = createCircuitCosmos(THREE, { glowMap, lite, camera, labelHost, viewport });
import { BRAIN_C, BRAIN_HUB, STEM, STEM_TOP } from './brain-layout.js';
import {
  constellationGroups, constellationCenter, constellationSpread, constellationFrame, starPosition, starIndex,
  constellationLinks, busPath, RING, MAX_CONSTELLATIONS, sectorLayout, EMPTY_SPREAD, nameShown,
} from './cosmos-layout.js';
import { rng } from './circuit-layout.js';
import { circuitUniforms, traceMaterial, padMaterial, circuitBuffers } from './circuit-mat.js';
import { releaseAfterUpload } from './body.js';
import { levelOf, contextText } from './context-meter.js';

const NG = 52, CH_ORBIT = 48, CH_FIELD = 49, CH_RING = 50;
const HALO_SCALE = 90;
const HUES = ['#3fe0ff', '#5f9dff', '#38f0c8', '#b48cff', '#7fd8ff', '#ff9ad8', '#ffc46b'];
const SCRATCH_HUE = '#9fb0c8';
const LEVEL_COL = { ok: '#3fd8ff', warm: '#ffb347', full: '#ff5a3a' };
const strHash = (s) => { let h = 2166136261; for (const ch of String(s)) { h ^= ch.charCodeAt(0); h = Math.imul(h, 16777619); } return (h >>> 0) / 4294967296; };

// context ring cells: aR.x = place around the ring (0..1) or -1, lit up to uFill
const RING_VS = `uniform float uFill; uniform float uShock; uniform float uTime; uniform vec3 uCol;
  attribute vec3 aC; attribute float aU; varying vec3 vC;
  void main(){ vec4 mv=modelViewMatrix*vec4(position,1.); vec3 c=aC;
    if(aU>=0.){ float lit=step(aU,uFill); float edge=exp(-pow((uFill-aU)*70.,2.));
      float run=.75+.25*sin(aU*60.-uTime*3.);
      c=mix(aC*.45,uCol*(.55+.25*run),lit)+uCol*edge*1.2; }
    c*=1.+uShock*2.5;
    vC=c*clamp(900./-mv.z,.5,1.); gl_Position=projectionMatrix*mv; }`;
const RING_FS = 'varying vec3 vC; void main(){ gl_FragColor=vec4(vC,1.); }';

export function createCircuitCosmos(THREE, { glowMap, lite = false, camera = null, labelHost = null, viewport = null } = {}) {
  const root = new THREE.Group();
  const G = Array.from({ length: NG }, () => new THREE.Vector4(1, 0, 0, 0));
  const flashA = new Float32Array(NG);
  const U = circuitUniforms(THREE, { uG: { value: G }, uFlash: { value: new THREE.Color('#00e5ff') } });
  const CH = `uniform vec4 uG[${NG}]; uniform vec3 uFlash;
    vec4 chanState(float ch){ return uG[int(ch+.5)]; } vec3 chanFlash(float ch){ return uFlash; } vec3 chanTint(vec3 c, vec3 p, float w){ return c; }`;
  const traceMat = traceMaterial(THREE, U, CH, { farK: 1100, scan: 0.25 }), padMat = padMaterial(THREE, U, CH, { farK: 1400 });
  const mats = [traceMat, padMat];
  const col = new THREE.Color();
  const rgb = (hex, k) => { col.set(hex).multiplyScalar(k); return [col.r, col.g, col.b]; };
  const V3 = (p) => new THREE.Vector3(p.x, p.y, p.z);
  const add = (a, b, k = 1) => ({ x: a.x + b.x * k, y: a.y + b.y * k, z: a.z + b.z * k });
  const tmp = new THREE.Vector3();

  function bake(B, into = root) {
    const g = B.geometries(THREE), group = new THREE.Group(), geos = [];
    if (g.lines) { geos.push(g.lines); const o = new THREE.LineSegments(releaseAfterUpload(g.lines), traceMat); o.frustumCulled = false; group.add(o); }
    if (g.pads) { geos.push(g.pads); const o = new THREE.Points(releaseAfterUpload(g.pads), padMat); o.frustumCulled = false; group.add(o); }
    into.add(group);
    return { group, count: B.lineVerts + B.padCount, dispose() { into.remove(group); for (const x of geos) x.dispose(); } };
  }
  const circle = (c, u, v, r, n, a0 = 0, a1 = Math.PI * 2) => {
    const pts = []; for (let k = 0; k <= n; k++) { const a = a0 + (a1 - a0) * k / n; pts.push(add(add(c, u, Math.cos(a) * r), v, Math.sin(a) * r)); } return pts;
  };
  const X = { x: 1, y: 0, z: 0 }, Z = { x: 0, y: 0, z: 1 };

  // ---------------------------------------------------------------- static layers: star field, dust, orbits
  const statics = (() => {
    const R = rng(90210), B = circuitBuffers();
    const dir = () => { let d; do { d = { x: R() * 2 - 1, y: R() * 2 - 1, z: R() * 2 - 1 }; } while (Math.hypot(d.x, d.y, d.z) > 1 || Math.hypot(d.x, d.y, d.z) < 0.1); const l = Math.hypot(d.x, d.y, d.z); return { x: d.x / l, y: d.y / l, z: d.z / l }; };
    for (let i = 0, n = lite ? 1400 : 6500; i < n; i++) {
      const d = dir(), r = 900 + R() * 2200, big = R() < 0.04;
      const hex = R() < 0.12 ? '#ffd9a8' : R() < 0.2 ? '#c9b6ff' : '#cfe6ff';
      B.pad({ x: d.x * r, y: BRAIN_C.y + d.y * r * 0.8, z: d.z * r }, rgb(hex, (big ? 0.7 : 0.18 + R() * 0.35)), big ? 14 + R() * 10 : 5 + R() * 7, R() < 0.1 ? 1 : 2, CH_FIELD, R());
    }
    for (let i = 0, n = lite ? 500 : 2600; i < n; i++) {
      const d = dir(), r = 170 + R() * 560;
      B.pad({ x: d.x * r, y: BRAIN_C.y + d.y * r * 0.7, z: d.z * r }, rgb(R() < 0.15 ? '#ff4fd8' : R() < 0.4 ? '#38f0c8' : '#2a8fc6', 0.1 + R() * 0.12), 1.2 + R() * 1.6, 2, CH_FIELD, R());
    }
    // orbit rings around the brain: dashed, slightly tilted, ticks on the middle one
    for (const [r, tx, tz, k] of [[250, 0.08, -0.05, 0.2], [345, -0.05, 0.07, 0.16], [470, 0.03, 0.03, 0.11]]) {
      const n = lite ? 120 : 240, P = (a, rr = r) => { const x = Math.cos(a) * rr, z = Math.sin(a) * rr; return { x, y: BRAIN_C.y + x * tz + z * tx - 30, z }; };
      for (let s = 0; s < n; s++) if (s % 3 !== 2) B.seg(P(s / n * Math.PI * 2), P((s + 1) / n * Math.PI * 2), rgb('#2f8dff', k), s * 2 * Math.PI * r / n, (s + 1) * 2 * Math.PI * r / n, R(), CH_ORBIT, s % 5 ? 0 : 0.5);
      if (r === 345) for (let s = 0; s < 120; s++) { const a = s / 120 * Math.PI * 2; B.seg(P(a), P(a, r + (s % 10 ? 4 : 10)), rgb('#5fb8ff', s % 10 ? 0.1 : 0.22), 0, 0, 0, CH_ORBIT, 0); }
    }
    return bake(B);
  })();

  // ---------------------------------------------------------------- context ring (below the brain), brainstem cable
  const ringU = { uFill: { value: 0 }, uShock: { value: 0 }, uTime: { value: 0 }, uCol: { value: new THREE.Color(LEVEL_COL.ok) } };
  const ringMat = new THREE.ShaderMaterial({ uniforms: ringU, vertexShader: RING_VS, fragmentShader: RING_FS, transparent: true, depthWrite: false, blending: THREE.AdditiveBlending });
  mats.push(ringMat);
  const ring = (() => {
    const pos = [], c = [], u = [], Y = RING.y, NC = 96;
    const seg = (a, b, k, uu) => { pos.push(a.x, a.y, a.z, b.x, b.y, b.z); c.push(...k, ...k); u.push(uu, uu); };
    const P = (a, r) => ({ x: Math.sin(a) * r, y: Y, z: Math.cos(a) * r });   // u = 0 at the front (+z), clockwise from above
    const n = lite ? 128 : 256;
    for (const [r, k] of [[143, 0.4], [161, 0.4], [139.5, 0.14]]) for (let s = 0; s < n; s++) seg(P(s / n * Math.PI * 2, r), P((s + 1) / n * Math.PI * 2, r), rgb('#1d6fa8', k), -1);
    for (let i = 0; i < NC; i++) {
      const a0 = (i + 0.14) / NC * Math.PI * 2, a1 = (i + 0.86) / NC * Math.PI * 2, uu = (i + 0.5) / NC, k = rgb('#2a7fb0', 0.55);
      const q = [P(a0, 147), P(a1, 147), P(a1, 157), P(a0, 157)];
      for (let e = 0; e < 4; e++) seg(q[e], q[(e + 1) % 4], k, uu);
      for (const f of [0.33, 0.66]) { const a = a0 + (a1 - a0) * f; seg(P(a, 148.5), P(a, 155.5), k, uu); }
    }
    const g = new THREE.BufferGeometry();
    g.setAttribute('position', new THREE.Float32BufferAttribute(pos, 3)); g.setAttribute('aC', new THREE.Float32BufferAttribute(c, 3)); g.setAttribute('aU', new THREE.Float32BufferAttribute(u, 1));
    const o = new THREE.LineSegments(releaseAfterUpload(g), ringMat); o.frustumCulled = false; root.add(o);
    return { geo: g, count: pos.length / 3 };
  })();
  const ticks = new THREE.Group(); ticks.position.set(0, RING.y, 0); root.add(ticks);
  const ringDeco = (() => {
    const R = rng(31337), B = circuitBuffers(), T = circuitBuffers(), Y = RING.y;
    for (let s = 0; s < 180; s++) { const a = s / 180 * Math.PI * 2, l = s % 15 ? 4 : s % 45 ? 8 : 12; T.seg({ x: Math.sin(a) * 166, y: 0, z: Math.cos(a) * 166 }, { x: Math.sin(a) * (166 + l), y: 0, z: Math.cos(a) * (166 + l) }, rgb('#5fd0ff', s % 15 ? 0.2 : 0.45), 0, 0, 0, CH_RING, 0); }
    for (let s = 0; s < 6; s++) { const a0 = s / 6 * Math.PI * 2 + 0.1; T.line(circle({ x: 0, y: 0, z: 0 }, Z, X, 184, 24, a0, a0 + 0.62), rgb('#3fa8ff', 0.3), R(), CH_RING, 0.8); }
    const tk = bake(T, ticks);
    // inner dashed ring with packets, spokes to the brainstem hub, the hub rings
    for (let s = 0; s < 96; s++) if (s % 4 !== 3) { const a = s / 96 * Math.PI * 2, b = (s + 1) / 96 * Math.PI * 2; B.seg({ x: Math.sin(a) * 128, y: Y, z: Math.cos(a) * 128 }, { x: Math.sin(b) * 128, y: Y, z: Math.cos(b) * 128 }, rgb('#2f8dff', 0.3), s * 8.4, (s + 1) * 8.4, R(), CH_RING, 0.6); }
    for (let s = 0; s < 24; s++) { const a = s / 24 * Math.PI * 2, pts = [{ x: Math.sin(a) * 30, y: Y, z: Math.cos(a) * 30 }, { x: Math.sin(a) * 60, y: Y, z: Math.cos(a) * 60 }, { x: Math.sin(a + 0.05) * 90, y: Y, z: Math.cos(a + 0.05) * 90 }, { x: Math.sin(a + 0.05) * 126, y: Y, z: Math.cos(a + 0.05) * 126 }]; B.line(pts, rgb('#2a8fc6', s % 3 ? 0.08 : 0.18), R(), CH_RING, s % 3 ? 0 : 1.2); B.pad(pts[3], rgb('#7fd8ff', 0.35), 2.2, 0, CH_RING, R()); }
    for (const r of [24, 30]) B.line(circle({ x: 0, y: Y, z: 0 }, X, Z, r, 48), rgb('#5fd0ff', 0.35), R(), CH_RING, 0);
    // brainstem cable: hub -> brainstem -> the centre of the ring, a ribbon of lanes with packets
    const cable = new THREE.CatmullRomCurve3([V3({ x: BRAIN_HUB.x, y: BRAIN_HUB.y - 4, z: BRAIN_HUB.z - 2 }), V3(STEM_TOP), V3({ x: STEM.x, y: STEM.y, z: STEM.z * 0.7 }), V3({ x: 0, y: Y + 2, z: 0 })], false, 'centripetal');
    const LN = lite ? 4 : 8, steps = 60, p = new THREE.Vector3();
    for (let k = 0; k < LN; k++) {
      const off = (k / (LN - 1) - 0.5) * 9, pts = [];
      for (let s = 0; s <= steps; s++) { cable.getPointAt(s / steps, p); pts.push({ x: p.x + off, y: p.y, z: p.z }); }
      B.line(pts, rgb('#38d8ff', k === 0 || k === LN - 1 ? 0.4 : 0.2), R(), CH_RING, k % 2 ? 1.1 + R() : 0);
    }
    for (let s = 0; s <= steps; s += 4) { cable.getPointAt(s / steps, p); B.seg({ x: p.x - 4.5, y: p.y, z: p.z }, { x: p.x + 4.5, y: p.y, z: p.z }, rgb('#38d8ff', 0.1), 0, 0, 0, CH_RING, 0); }
    const b = bake(B);
    return { count: tk.count + b.count, dispose() { tk.dispose(); b.dispose(); } };
  })();
  // compaction shockwave: two expanding rings in the plane of the context ring
  const shockGeo = new THREE.BufferGeometry().setFromPoints(circle({ x: 0, y: 0, z: 0 }, X, Z, 1, 128).map(V3));
  const shocks = [0, 1].map(() => { const m = new THREE.LineBasicMaterial({ color: '#ffffff', transparent: true, opacity: 0, blending: THREE.AdditiveBlending, depthWrite: false }); mats.push(m); const o = new THREE.Line(shockGeo, m); o.position.set(0, RING.y, 0); o.visible = false; o.frustumCulled = false; root.add(o); return o; });
  let shockT = -1, shownFill = 0, targetFill = 0, ctxLevel = 'ok', ctxState = null;
  const ctxCol = new THREE.Color(LEVEL_COL.ok), ctxTarget = new THREE.Color(LEVEL_COL.ok);

  // ---------------------------------------------------------------- CLAUDE.md halo on the hub
  const halo = new THREE.Sprite(new THREE.SpriteMaterial({ map: glowMap, color: '#ff6a4a', transparent: true, opacity: 0, blending: THREE.AdditiveBlending, depthWrite: false }));
  mats.push(halo.material);
  halo.scale.setScalar(HALO_SCALE); halo.renderOrder = 2; halo.position.set(BRAIN_HUB.x, BRAIN_HUB.y, BRAIN_HUB.z); halo.visible = false; root.add(halo);
  let haloFlash = 0;
  const haloBase = new THREE.Color('#ff6a4a'), haloCol = new THREE.Color();
  function flashHalo(color) { haloFlash = 1; haloCol.copy(color || haloBase); }

  // ---------------------------------------------------------------- constellations
  let groups = [], partGroup = new Map(), deco = null, sectors = [];
  const labels = [], sectorLabels = [];  // per group: { el, name, count }; per sector: { el }
  const withLabels = !lite && !!labelHost && !!camera;
  function ensureLabels(n) {
    if (!withLabels) return;
    while (labels.length < n) {
      const el = document.createElement('div'); el.className = 'mc-lbl mc-const';
      const name = document.createElement('b'), count = document.createElement('i'); el.append(name, count);
      labelHost.appendChild(el); labels.push({ el, name, count });
    }
    while (labels.length > n) labels.pop().el.remove();
  }
  function ensureSectorLabels() {
    if (!withLabels) return;
    while (sectorLabels.length < sectors.length) { const el = document.createElement('div'); el.className = 'mc-lbl mc-branch'; el.style.display = 'none'; labelHost.appendChild(el); sectorLabels.push({ el }); }
    while (sectorLabels.length > sectors.length) sectorLabels.pop().el.remove();
    sectors.forEach((S, i) => { sectorLabels[i].el.textContent = S.name; sectorLabels[i].el.title = S.path; });
  }
  /** Constellation seats of the projects (overview.js: P.run). list: [{ slug, label, count, beads, part }]. */
  function projectRuns(list) {
    const { groups: gs, of } = constellationGroups(list);
    partGroup = new Map();
    const kept = gs.slice(0, MAX_CONSTELLATIONS);
    const starsOf = (g) => g.members.reduce((s, i) => s + (list[i].beads || 0), 0);
    const spreadOf = (n) => (n > 0 ? constellationSpread(n) : EMPTY_SPREAD);
    // folder tree: sectors per level-1 group; else the farthest-point slots
    const treeOf = (g) => list[g.primary]?.tree;
    const sectored = kept.some((g) => treeOf(g)?.chain?.length);
    const L = sectored ? sectorLayout(kept.map((g) => { const t = treeOf(g); return { sector: t?.group?.key ?? g.key, own: !!t?.own, spread: spreadOf(starsOf(g)) }; })) : null;
    groups = kept.map((g, k) => {
      const stars = starsOf(g), center = L ? L.centers[k] : constellationCenter(k), empty = !(stars > 0);
      const hue = g.scratch || empty ? SCRATCH_HUE : HUES[Math.floor(strHash(treeOf(g)?.group?.key ?? g.key) * HUES.length)];
      return { ...g, k, stars, center, spread: spreadOf(stars), frame: constellationFrame(center), hue, empty, missing: g.members.every((i) => list[i].missing) };
    });
    // group names for sectors of 2+ constellations (a lone project is named by its own label)
    sectors = L ? L.sectors.filter((S) => S.members.length > 1 && !treeOf(kept[S.members[0]])?.own).map((S) => {
      const t = treeOf(kept[S.members[0]]);
      return { ...S, name: t?.group?.label ?? '', path: t?.group?.path || t?.group?.label || '' };
    }) : [];
    ensureSectorLabels();
    for (const G2 of groups) G2.bus = busPath(add(G2.center, G2.frame.n, -G2.spread * 0.55));
    list.forEach((p, i) => { if (of[i].group < groups.length) partGroup.set(p.part, of[i].group); });
    for (let k = 0; k < CH_ORBIT; k++) G[k].x = k < groups.length ? 1 : 0;
    ensureLabels(groups.length);
    groups.forEach((g, k) => { if (labels[k]) {
      labels[k].name.textContent = g.label;
      labels[k].count.textContent = g.countText = (g.empty ? 'no memories' : `${g.count} ${g.count === 1 ? 'memory' : 'memories'}`) + (g.missing ? ' · folder gone' : '');
      labels[k].el.style.color = g.hue; labels[k].el.classList.toggle('mc-empty', g.empty); labels[k].el.classList.toggle('mc-missing', !!g.missing);
    } });
    return list.map((p, i) => {
      const o = of[i], gk = Math.min(o.group, groups.length - 1);
      return { index: i, group: gk, sub: o.sub, subs: o.subs, primary: groups[gk]?.primary === i };
    });
  }
  const GR = (run) => groups[run?.group] || null;
  function beadPosition(run, slot, out) {
    const g = GR(run); if (!g) return out.set(BRAIN_HUB.x, BRAIN_HUB.y, BRAIN_HUB.z);
    const p = starPosition(g.center, g.spread, starIndex(slot, run.sub, run.subs));
    return out.set(p.x, p.y, p.z);
  }
  const projectNode = (run, out = new THREE.Vector3()) => { const g = GR(run); return g ? out.set(g.center.x, g.center.y, g.center.z) : out.set(BRAIN_HUB.x, BRAIN_HUB.y, BRAIN_HUB.z); };
  /** Path of a pulse: hub (the AI chip) -> brain surface -> the PCB bus -> the constellation core. */
  function projectPath(run) {
    const g = GR(run), H = V3(BRAIN_HUB); if (!g) return [H, H.clone().add(new THREE.Vector3(0, 10, 0))];
    return [H, ...g.bus.map(V3), V3(g.center)];
  }
  function pickPoints(anchor, run) {
    const g = GR(run); if (!g || !run.primary) return [];
    const { u, v } = g.frame, out = [V3(g.center)];
    for (let k = 0; k < 8; k++) { const a = k / 8 * Math.PI * 2; out.push(V3(add(add(g.center, u, Math.cos(a) * g.spread * 0.7), v, Math.sin(a) * g.spread * 0.7))); }
    return out;
  }
  const labelAnchor = (anchor, run) => { const g = GR(run); return g ? V3({ x: g.center.x, y: g.center.y + g.spread * 1.2, z: g.center.z }) : V3(BRAIN_HUB); };
  const projectRadius = (run) => GR(run)?.spread ?? 20;   // tool scan ring (overview.js)
  const projectInfo = (run) => { const g = GR(run); return g ? { label: g.label, count: g.count } : null; };
  // seen from outside and from the side, so the brain stands beside the constellation and not right behind it
  const focus = (run) => { const g = GR(run); if (!g) return null;
    const c = g.center, rl = Math.hypot(c.x, c.z) || 1, side = { x: -c.z / rl, z: c.x / rl }, out = { x: c.x / rl, z: c.z / rl };
    const d = { x: out.x + side.x * 0.75, y: 0.3, z: out.z + side.z * 0.75 }, l = Math.hypot(d.x, d.y, d.z);
    return { c, halfH: g.spread * 1.8 + 20, halfW: g.spread * 2.2 + 30, dir: { x: d.x / l, y: d.y / l, z: d.z / l } }; };
  const frame = () => {
    let r = 0; for (const g of groups) r = Math.max(r, Math.hypot(g.center.x, g.center.z) + g.spread * 1.7);
    return { c: { x: 0, y: 35, z: 0 }, halfH: 250, halfW: Math.max(420, r * 0.95) };
  };
  function sessionSeat(run, id, t, out) {
    const g = GR(run); if (!g) return false;
    const a = strHash(id) * Math.PI * 2 + t * 0.45, r = g.spread * 1.35, { u, v } = g.frame;
    const p = add(add(g.center, u, Math.cos(a) * r), v, Math.sin(a) * r * 0.85);
    out.set(p.x, p.y, p.z); return true;
  }

  /** Draws the constellations: links between the stars, frames, nebulae and buses. list: [{ run, beads }]. */
  function setStars(list) {
    if (deco) { deco.dispose(); deco = null; }
    const R = rng(5150), B = circuitBuffers(), dens = lite ? 0.35 : 1;
    const members = groups.map(() => []);
    for (const e of list) { const g = GR(e.run); if (g) for (const b of e.beads) members[g.k].push({ x: b.pos.x, y: b.pos.y, z: b.pos.z }); }
    for (const g of groups) {
      const ch = g.k, c = g.center, { n, u, v } = g.frame, sp = g.spread, hue = g.hue, S = members[g.k];
      if (g.empty) {                                           // no memories: an empty dashed frame, a faint bus
        const Rr = sp * 1.18;
        for (let k = 0; k < 24; k += 2) B.line(circle(c, u, v, Rr, 6, k / 24 * Math.PI * 2, (k + 1) / 24 * Math.PI * 2), rgb(hue, 0.22), R(), ch, 0);
        const h = Rr * 1.3, bl = Math.max(3, sp * 0.25);
        for (const [su, sv] of [[1, 1], [-1, 1], [-1, -1], [1, -1]]) { const k0 = add(add(c, u, su * h), v, sv * h); B.line([add(k0, u, -su * bl), k0, add(k0, v, -sv * bl)], rgb(hue, 0.2), R(), ch, 0); }
        B.line(g.bus, rgb(hue, 0.07), R(), ch, 0.6);
        B.line([g.bus[g.bus.length - 1], c], rgb(hue, 0.05), R(), ch, 0);
        continue;
      }
      // links between the stars, and from the core to the nearest ones
      for (const [i, j] of constellationLinks(S)) B.line([S[i], S[j]], rgb(hue, 0.3), R(), ch, 0.35);
      [...S].sort((a, b) => Math.hypot(a.x - c.x, a.y - c.y, a.z - c.z) - Math.hypot(b.x - c.x, b.y - c.y, b.z - c.z)).slice(0, 2).forEach((s) => B.line([c, s], rgb(hue, 0.14), R(), ch, 0));
      // holographic frame: ring, ticks, partial arc with packets, corner brackets, core via
      const Rr = sp * 1.18;
      B.line(circle(c, u, v, Rr, 96), rgb(hue, 0.13), R(), ch, 0);
      for (let k = 0; k < 48; k++) { const a = k / 48 * Math.PI * 2, l = k % 6 ? 2.5 : 6; B.seg(add(add(c, u, Math.cos(a) * Rr), v, Math.sin(a) * Rr), add(add(c, u, Math.cos(a) * (Rr + l)), v, Math.sin(a) * (Rr + l)), rgb(hue, k % 6 ? 0.12 : 0.3), 0, 0, 0, ch, 0); }
      const a0 = R() * Math.PI * 2;
      B.line(circle(c, u, v, Rr * 1.16, 64, a0, a0 + Math.PI * 1.1), rgb(hue, 0.24), R(), ch, 0.7);
      B.line(circle(c, u, v, Rr * 0.55, 48, a0 + 2, a0 + 2 + Math.PI * 0.6), rgb(hue, 0.12), R(), ch, 0);
      const h = Rr * 1.42, bl = Math.max(5, sp * 0.22);
      for (const [su, sv] of [[1, 1], [-1, 1], [-1, -1], [1, -1]]) {
        const k0 = add(add(c, u, su * h), v, sv * h);
        B.line([add(k0, u, -su * bl), k0, add(k0, v, -sv * bl)], rgb(hue, 0.35), R(), ch, 0);
        B.pad(k0, rgb(hue, 0.5), 2.2, 1, ch, R());
      }
      B.pad(c, rgb(hue, 0.6), 7, 0, ch, R());
      // nebula: faint dust in the constellation's disc, a few twinkling specks
      const gauss = () => (R() + R() + R() - 1.5) / 1.5;
      for (let k = 0, N = Math.min(700, Math.round((90 + S.length * 16) * dens)); k < N; k++) {
        const p = add(add(add(c, u, gauss() * sp * 1.05), v, gauss() * sp * 0.85), n, gauss() * sp * 0.3);
        B.pad(p, rgb(R() < 0.2 ? '#ffffff' : hue, 0.05 + R() * 0.09), 1.4 + R() * 3.2, 2, ch, R());
      }
      for (let k = 0, N = Math.round((8 + S.length * 2) * dens); k < N; k++) B.pad(add(add(c, u, gauss() * sp * 1.4), v, gauss() * sp * 1.1), rgb(hue, 0.35), 1.6, 1, ch, R());
      // PCB bus from the brain surface: lanes side by side, packets running out; vias at both ends
      const L = g.bus, hx = c.x - BRAIN_C.x, hz = c.z - BRAIN_C.z, hl = Math.hypot(hx, hz) || 1, side = { x: -hz / hl, y: 0, z: hx / hl };
      const LN = lite ? 2 : 3;
      for (let k = 0; k < LN; k++) {
        const off = (k - (LN - 1) / 2) * 2.4, pts = L.map((p) => add(p, side, off));
        B.line(pts, rgb(hue, k === 1 ? 0.2 : 0.13), R(), ch, 0.8 + R() * 0.8);
        B.pad(pts[0], rgb(hue, 0.45), 2.2, 0, ch, R()); B.pad(pts[pts.length - 1], rgb(hue, 0.35), 1.8, 0, ch, R());
      }
      B.line([L[L.length - 1], c], rgb(hue, 0.1), R(), ch, 0);
    }
    deco = bake(B);
  }

  // ---------------------------------------------------------------- live state
  function flash(part, color, amount = 1) {
    const k = partGroup.get(part); if (k == null) return;
    flashA[k] = Math.max(flashA[k], amount); if (color) U.uFlash.value.copy(color);
  }
  let hovered = -1;
  function hover(list) {
    for (let k = 0; k < CH_ORBIT; k++) G[k].z = 0;
    hovered = -1;
    for (const p of list || []) { const k = partGroup.get(p); if (k != null) { G[k].z = 0.8; hovered = k; } }
  }
  /** Context window (context-meter.js state, or null): the ring fills; compacted = empties with a shockwave. */
  function setContext(state, compacted) {
    ctxState = state; targetFill = state ? state.fill : 0;
    ctxLevel = levelOf(targetFill); ctxTarget.set(LEVEL_COL[ctxLevel]);
    if (compacted) { shockT = 0; ringU.uShock.value = 1; }
  }
  // context label (full view), at the front of the ring
  let ctxEl = null;
  if (withLabels) { ctxEl = document.createElement('div'); ctxEl.className = 'mc-lbl mc-ctx'; labelHost.appendChild(ctxEl); }
  let lastCtxText = '';

  const project = (p) => { tmp.set(p.x, p.y, p.z).project(camera); return tmp.z > 1 ? null : tmp; };
  function placeLabels() {
    if (!withLabels) return;
    const { W, H } = viewport ? viewport() : { W: 1, H: 1 }, cam = camera.position;
    const dB = cam.distanceTo(tmp.set(BRAIN_C.x, BRAIN_C.y, BRAIN_C.z));
    const bs = project(BRAIN_C), brainS = bs ? { x: (bs.x + 1) / 2 * W, y: (1 - bs.y) / 2 * H } : null;
    const brainR = brainS ? 95 / dB * (H / 2) / Math.tan((camera.fov || 50) * Math.PI / 360) : 0;
    // labels by priority (hovered, then the biggest, then the nearest): above the constellation, else below it;
    // one that would overlap a label already placed or the brain is not drawn (it shows on hover)
    const rects = [], order = groups.map((g) => ({ g, d: Math.hypot(cam.x - g.center.x, cam.y - g.center.y, cam.z - g.center.z) }))
      .sort((a, b) => ((b.g.k === hovered) - (a.g.k === hovered)) || (b.g.count - a.g.count) || (a.d - b.d));
    const hit = (r) => rects.some((o) => o.x0 < r.x1 && r.x0 < o.x1 && o.y0 < r.y1 && r.y0 < o.y1);
    const onBrain = (r, d) => brainR && d > dB * 0.6 && Math.hypot(Math.max(r.x0 - brainS.x, 0, brainS.x - r.x1), Math.max(r.y0 - brainS.y, 0, brainS.y - r.y1)) < brainR;
    sectors.forEach((S, i) => {                                 // group names first: faint, above their sector
      const L = sectorLabels[i]; if (!L) return;
      // over the sector's constellation nearest to the camera (a wide sector wraps round the brain), at the sector's top
      let near = null, nd = Infinity;
      for (const k of S.members) { const c = groups[k]?.center; if (!c) continue; const dk = Math.hypot(cam.x - c.x, cam.z - c.z); if (dk < nd) { nd = dk; near = c; } }
      const A = near ? { x: near.x, y: S.label.y, z: near.z } : S.label;
      const s = project(A), d = Math.hypot(cam.x - A.x, cam.y - A.y, cam.z - A.z);
      if (!s || d > dB * 1.2) { L.el.style.display = 'none'; return; }   // the far side: hidden
      const fs = Math.max(8, Math.min(11, 10 * 720 / d)), x = (s.x + 1) / 2 * W, y = (1 - s.y) / 2 * H, w = S.name.length * fs * 0.85 + 8;
      const r = { x0: x - w / 2, x1: x + w / 2, y0: y - fs, y1: y + fs };
      if (hit(r)) { L.el.style.display = 'none'; return; }
      rects.push(r);
      L.el.style.display = 'block'; L.el.style.left = x + 'px'; L.el.style.top = y + 'px'; L.el.style.transform = 'translate(-50%,-50%)'; L.el.style.fontSize = fs.toFixed(1) + 'px';
    });
    for (const { g, d } of order) {
      const L = labels[g.k]; if (!L) continue;
      if (!nameShown({ empty: g.empty, hovered: g.k === hovered, worked: flashA[g.k] > 0.05, d, dCentre: dB })) { L.el.style.display = 'none'; continue; }
      const fs = Math.max(9, Math.min(13, 12.5 * 720 / d)) * (g.empty ? 0.8 : 1), w = Math.max(g.label.length, 11, (g.countText?.length ?? 0) * 0.8) * fs * 0.62 + 10, h = fs * 2.6;
      let op = Math.max(0.35, Math.min(1, (1700 - d) / 800)) * (g.empty ? 0.6 : 1);   // projects without memories: quieter
      // behind the brain: the line of sight passes close to its centre
      if (d > dB) {
        const ax = g.center.x - cam.x, ay = g.center.y - cam.y, az = g.center.z - cam.z, t = ((BRAIN_C.x - cam.x) * ax + (BRAIN_C.y - cam.y) * ay + (BRAIN_C.z - cam.z) * az) / (d * d);
        const px = cam.x + ax * t - BRAIN_C.x, py = cam.y + ay * t - BRAIN_C.y, pz = cam.z + az * t - BRAIN_C.z;
        if (t > 0 && t < 1 && Math.hypot(px, py, pz) < 115) op *= 0.3;
      }
      let spot = null;
      for (const below of [false, true]) {
        const s = project({ x: g.center.x, y: g.center.y + (below ? -1 : 1) * (g.spread * 1.25 + 8), z: g.center.z });
        if (!s) continue;
        const x = (s.x + 1) / 2 * W, y = (1 - s.y) / 2 * H, r = below ? { x0: x - w / 2, x1: x + w / 2, y0: y, y1: y + h } : { x0: x - w / 2, x1: x + w / 2, y0: y - h, y1: y };
        if (g.k === hovered || (!hit(r) && !onBrain(r, d))) { spot = { x, y, r, below }; break; }
      }
      if (!spot) { L.el.style.display = 'none'; continue; }
      rects.push(spot.r);
      if (g.k === hovered) op = 1;
      L.el.style.display = 'block'; L.el.style.left = spot.x + 'px'; L.el.style.top = spot.y + 'px';
      L.el.style.transform = spot.below ? 'translate(-50%,0)' : '';
      L.el.style.fontSize = fs.toFixed(1) + 'px'; L.el.style.opacity = op.toFixed(2);
    }
    if (ctxEl) {
      const a = Math.atan2(cam.x, cam.z), s = project({ x: Math.sin(a) * 196, y: RING.y - 6, z: Math.cos(a) * 196 });
      if (!s) ctxEl.style.display = 'none';
      else {
        ctxEl.style.display = 'block'; ctxEl.style.left = ((s.x + 1) / 2 * W) + 'px'; ctxEl.style.top = ((1 - s.y) / 2 * H) + 'px';
        const text = contextText(ctxState, shownFill) + (ctxState && shockT >= 0 && shockT < 2.5 ? ' · COMPACTED' : '');
        if (text !== lastCtxText) { ctxEl.textContent = text; lastCtxText = text; }
        ctxEl.style.color = '#' + ctxCol.getHexString();
      }
    }
  }

  function update(dt, t, activity) {
    U.uTime.value = t; U.uAct.value = Math.min(1, activity); ringU.uTime.value = t;
    let busy = false;
    for (let k = 0; k < CH_ORBIT; k++) { if (flashA[k] > 0) { flashA[k] = Math.max(0, flashA[k] - dt * 0.9); busy = true; } G[k].y = flashA[k]; }
    G[CH_ORBIT].x = 1 + Math.min(1, activity) * 0.5;
    ticks.rotation.y += dt * (0.05 + Math.min(1, activity) * 0.2);
    // ring fill eases to its target (fast when it empties), color follows the level
    const k = 1 - Math.exp(-dt * (targetFill < shownFill ? 2.2 : 3.5));
    if (Math.abs(targetFill - shownFill) > 1e-4) { shownFill += (targetFill - shownFill) * k; busy = true; } else shownFill = targetFill;
    ringU.uFill.value = shownFill; ctxCol.lerp(ctxTarget, k); ringU.uCol.value.copy(ctxCol);
    if (shockT >= 0) {
      shockT += dt; busy = true;
      shocks.forEach((o, i) => { const s = Math.max(0, shockT - i * 0.3) / 1.8; o.visible = s > 0 && s < 1; o.scale.setScalar(RING.r * (1 + s * 3.2)); o.material.opacity = (1 - s) * 0.9; o.material.color.copy(ctxCol).lerp(new THREE.Color('#ffffff'), 0.5); });
      ringU.uShock.value = Math.max(0, 1 - shockT / 1.2);
      if (shockT > 2.6) { shockT = -1; for (const o of shocks) o.visible = false; }
    }
    halo.visible = haloFlash > 0.01;
    haloFlash = Math.max(0, haloFlash - dt * 0.8);
    halo.scale.setScalar(HALO_SCALE * (0.75 + haloFlash * 0.6)); halo.material.opacity = haloFlash * 0.4;
    halo.material.color.copy(haloBase).lerp(haloCol, haloFlash);
    placeLabels();
    return busy || haloFlash > 0;
  }
  function setViewport(heightPx) { U.uScale.value = Math.max(1, heightPx) / 2; }
  function dispose() {
    if (deco) deco.dispose();
    statics.dispose(); ringDeco.dispose(); ring.geo.dispose(); shockGeo.dispose();
    for (const m of mats) m.dispose();
    for (const L of labels) L.el.remove(); labels.length = 0;
    for (const L of sectorLabels) L.el.remove(); sectorLabels.length = 0;
    if (ctxEl) ctxEl.remove();
  }
  return {
    object3d: root, cosmos: true, beadShape: 2, beadScale: lite ? 1.5 : 1.75,
    hop() {}, setMascot() {}, build() { return false; }, setParts() {}, flash, hover, hippoPart: () => -1, flashHalo,
    projectRuns, beadPosition, beadPath: () => [], projectNode, projectPath, pickPoints, labelAnchor, projectInfo, projectRadius, focus, frame, sessionSeat,
    setStars, setContext, update, setViewport, dispose,
    get constellationCount() { return groups.length; },
    get vertexCount() { return statics.count + ringDeco.count + ring.count + (deco ? deco.count : 0); },
  };
}
