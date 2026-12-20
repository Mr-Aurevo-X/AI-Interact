// "Helix" style body (the settings keep the name): no spine. The axons of the brain converge into a myelinated tract
// that pours down the brainstem and branches out like a peripheral nervous system, holding Claude's memory:
// - the tract: fine luminous fibres from the white matter under the hub, down the brainstem, into the trunk;
// - the nerve tree: a trunk, ~3 main nerves that split 2-3 times, thinner (fewer fibres) at every level, spread wide
//   in 3D (helix-layout.js nerveTree); myelin sheaths and beads on the thick bundles, small side twigs and
//   dendrite-like fibrils along every nerve, a faint glow around each bundle;
// - one ganglion per project folder (temporary session folders merged, as in Circuit) at the tip of a branch: a
//   cluster of neurons in a soft glowing capsule, as big as its memory count; big projects sit on short, thick branches;
// - each memory one neuron (soma, halo, short dendrites) in its ganglion, coloured by memory type; overview.js draws
//   the pickable bead on the soma;
// - the context collar under the tree with its badge, a shockwave at compaction; the CLAUDE.md halo on the hub;
// - project tags next to their ganglion with a short leader, never overlapping (placeTags), by priority (hovered,
//   recently worked on, then memory count); projects without memories are named only on hover or close up.
// The nerves follow the folder tree (tree-layout.js treeShape): the trunk is the main root (D:\Code), its own memories
// a ganglion at the first fork, its level-1 folders the main nerves, level 2 the next branches, projects the ganglia;
// outside the main root a lesser branch from the trunk top. Folder branches carry small dim uppercase names (their
// path on hover). Projects without memories: small dim ganglia, a soft sheath and no neurons.
// Signals only when Claude acts: a recall / write fires an action potential from the brain down the exact branches to
// its ganglion, whose neuron flares (memStart, memHit); code work fires one to the ganglion, which lights up
// (workStart, workOn). At rest: slow breathing and a gentle sway of the branches only.
// Same contract as body.js / circuit-cosmos.js plus the optional hooks overview.js looks for.
//
//   const B = createHelixBody(THREE, { glowMap, lite, camera, labelHost, viewport });
import { BRAIN_HUB, STEM, STEM_TOP } from './brain-layout.js';
import { constellationGroups, starIndex, MAX_CONSTELLATIONS } from './cosmos-layout.js';
import { rng } from './circuit-layout.js';
import {
  NERVE, nerveTree, edgeCurve, pathPoints, ganglionSoma, swayOffset, crossFrame, bundleOffset, bundleRadius,
  TRACT_FIBRES, tractFiber, placeTags,
} from './helix-layout.js';
import { nerveUniforms, nerveRibbonMaterial, nervePointMaterial, attrBuffers, ribbonBuffers, NG, NO_GENE } from './helix-mat.js';
import { releaseAfterUpload } from './body.js';
import { levelOf, contextText } from './context-meter.js';
import { treeShape } from './tree-layout.js';

const MAX_GANGLIA = Math.min(MAX_CONSTELLATIONS, NG - 1);
const HUES = ['#ffd27a', '#7fe8ff', '#ff8ad8', '#a98bff', '#6dffc0', '#ffb35a', '#8fd0ff'];
const SCRATCH_HUE = '#a8b4c8';
const LEVEL_COL = { ok: '#5fe8d8', warm: '#ffb347', full: '#ff5a3a' };
const NERVE_A = '#86f3ff', NERVE_B = '#b7a6ff';                    // trunk (cyan) -> fine branches (violet)
const TRACT_LEN = 150;                                              // path units of the tract (roots -> trunk top)
const PATH_TOP = -TRACT_LEN;
const HALO_SCALE = 90;
const strHash = (s) => { let h = 2166136261; for (const ch of String(s)) { h ^= ch.charCodeAt(0); h = Math.imul(h, 16777619); } return (h >>> 0) / 4294967296; };
const dist = (a, b) => Math.hypot(a.x - b.x, a.y - b.y, a.z - b.z);
const nrm = (v) => { const l = Math.hypot(v.x, v.y, v.z) || 1; return { x: v.x / l, y: v.y / l, z: v.z / l }; };
const crs = (a, b) => ({ x: a.y * b.z - a.z * b.y, y: a.z * b.x - a.x * b.z, z: a.x * b.y - a.y * b.x });
const dt3 = (a, b) => a.x * b.x + a.y * b.y + a.z * b.z;
const lerp3 = (a, b, f) => ({ x: a.x + (b.x - a.x) * f, y: a.y + (b.y - a.y) * f, z: a.z + (b.z - a.z) * f });

const COLLAR_VS = `uniform float uFill; uniform float uShock; uniform float uTime; uniform vec3 uCol; uniform float uScale;
  attribute vec3 aC; attribute vec2 aU; varying vec3 vC;
  void main(){ vec4 mv=modelViewMatrix*vec4(position,1.); vec3 c=aC;
    if(aU.x>=0.){ float lit=step(aU.x,uFill); float edge=exp(-pow((uFill-aU.x)*60.,2.));
      c=mix(aC*.4,uCol*(.7+.3*sin(uTime*.8+aU.x*40.)),lit)+uCol*edge; }
    c*=1.+uShock*2.;
    vC=c*clamp(900./-mv.z,.5,1.); gl_PointSize=max(1.,aU.y*(1.+uShock)*uScale/-mv.z); gl_Position=projectionMatrix*mv; }`;
const COLLAR_FS = 'varying vec3 vC; void main(){ float d=length(gl_PointCoord-.5)*2.; float a=exp(-d*d*6.)*.9+pow(max(0.,1.-d),2.)*.2; if(a<.01) discard; gl_FragColor=vec4(vC*a,1.); }';
const SVGNS = 'http://www.w3.org/2000/svg';
const COLLAR_R = 30;

export function createHelixBody(THREE, { glowMap, lite = false, camera = null, labelHost = null, viewport = null } = {}) {
  const root = new THREE.Group();
  const U = nerveUniforms(THREE);
  const ribMat = nerveRibbonMaterial(THREE, U), pointMat = nervePointMaterial(THREE, U);
  const mats = [ribMat, pointMat];
  const col = new THREE.Color();
  const rgb = (hex, k) => { col.set(hex).multiplyScalar(k); return [col.r, col.g, col.b]; };
  const mix = (a, b, f, k = 1) => { const A = new THREE.Color(a), B = new THREE.Color(b); A.lerp(B, f).multiplyScalar(k); return [A.r, A.g, A.b]; };
  const V3 = (p) => new THREE.Vector3(p.x, p.y, p.z);
  const tmp = new THREE.Vector3();
  const NF = lite ? TRACT_FIBRES.lite : TRACT_FIBRES.full;
  const LK = lite ? 1.9 : 1;                                         // lite view (small, over the desktop): brighter
  let tNow = 0;

  /** World buffers: ribbons rib(a, b, ...) and points, baked into one group. B = [path, rank lo, rank hi]. */
  function wbuf() {
    const RB = ribbonBuffers({ position: 3, aC: 3, aB: 3, aK: 3 }, 'position', 'aO');
    const P = attrBuffers({ position: 3, aC: 3, aB: 3, aQ: 4 });
    const V = (p) => [p.x, p.y, p.z];
    return {
      rib(a, b, wa, wb, ca, cb, Ba, Bb, ch, seed, core = 0, pk = 0.3) {
        if (dist(a, b) < 1e-4) return;
        RB.seg({ position: V(a), aC: ca, aB: Ba, aK: [ch, seed, pk] }, { position: V(b), aC: cb, aB: Bb, aK: [ch, seed, pk] }, wa, wb, core);
      },
      point(a, c, size, shape, B, ch, seed) { P.vertex({ position: V(a), aC: c, aB: B, aQ: [size, shape, ch, seed] }); },
      bake(into = root) {
        const group = new THREE.Group(), geos = [], gr = RB.geometry(THREE), gp = P.geometry(THREE);
        if (gr) { geos.push(gr); const o = new THREE.Mesh(releaseAfterUpload(gr), ribMat); o.frustumCulled = false; group.add(o); }
        if (gp) { geos.push(gp); const o = new THREE.Points(releaseAfterUpload(gp), pointMat); o.frustumCulled = false; o.renderOrder = 1; group.add(o); }
        into.add(group);
        return { count: RB.count + P.count, dispose() { into.remove(group); for (const g of geos) g.dispose(); } };
      },
    };
  }

  // ---------------------------------------------------------------- the tract: white matter -> brainstem -> trunk top
  const tract = (() => {
    const R = rng(1871), B = wbuf();
    for (let j = 0; j < NF; j++) {
      const pts = tractFiber(j, NF, R), arc = [0];
      for (let i = 1; i < pts.length; i++) arc.push(arc[i - 1] + dist(pts[i], pts[i - 1]));
      const L = arc[arc.length - 1] || 1, seed = R(), off = R() * 6;
      const all = [0, MAX_GANGLIA];
      for (let i = 1; i < pts.length; i++) {
        const f0 = arc[i - 1] / L, f1 = arc[i] / L, mid = (arc[i - 1] + arc[i]) / 2 + off;
        const sheath = (mid % 7) < 5.4;                       // myelinated fibres: bright sheaths, short gaps
        const k = sheath ? 0.27 : 0.09, w = sheath ? 1.3 : 0.6;
        B.rib(pts[i - 1], pts[i], w, w, rgb('#7fe8ff', k * (0.6 + 0.4 * f0)), rgb('#7fe8ff', k * (0.6 + 0.4 * f1)),
          [PATH_TOP + TRACT_LEN * f0, ...all], [PATH_TOP + TRACT_LEN * f1, ...all], NO_GENE, seed, sheath ? 0.45 : 0, 0.9);
      }
    }
    return B.bake();
  })();

  // ---------------------------------------------------------------- context collar under the tree
  const collarU = { uFill: { value: 0 }, uShock: { value: 0 }, uTime: { value: 0 }, uCol: { value: new THREE.Color(LEVEL_COL.ok) }, uScale: U.uScale };
  const collarMat = new THREE.ShaderMaterial({ uniforms: collarU, vertexShader: COLLAR_VS, fragmentShader: COLLAR_FS, transparent: true, depthWrite: false, blending: THREE.AdditiveBlending });
  mats.push(collarMat);
  const collar = (() => {
    const pos = [], c = [], u = [], NC = 72, P = (a, r) => [Math.sin(a) * r, 0, Math.cos(a) * r];
    for (let i = 0; i < NC; i++) { const a = (i + 0.5) / NC * Math.PI * 2; pos.push(...P(a, COLLAR_R)); c.push(...rgb('#2a9fb0', 0.5)); u.push((i + 0.5) / NC, 3.4); }
    for (let i = 0; i < 300; i++) { const a = i / 300 * Math.PI * 2; for (const r of [COLLAR_R - 5, COLLAR_R + 5]) { pos.push(...P(a, r)); c.push(...rgb('#1d8fa8', 0.12)); u.push(-1, 1.1); } }
    const g = new THREE.BufferGeometry(); g.setAttribute('position', new THREE.Float32BufferAttribute(pos, 3)); g.setAttribute('aC', new THREE.Float32BufferAttribute(c, 3)); g.setAttribute('aU', new THREE.Float32BufferAttribute(u, 2));
    const o = new THREE.Points(releaseAfterUpload(g), collarMat); o.frustumCulled = false; root.add(o);
    return { geo: g, obj: o, count: pos.length / 3 };
  })();
  const shockGeo = new THREE.BufferGeometry().setFromPoints(Array.from({ length: 129 }, (_, k) => new THREE.Vector3(Math.sin(k / 128 * Math.PI * 2), 0, Math.cos(k / 128 * Math.PI * 2))));
  const shocks = [0, 1].map(() => { const m = new THREE.LineBasicMaterial({ color: '#ffffff', transparent: true, opacity: 0, blending: THREE.AdditiveBlending, depthWrite: false }); mats.push(m); const o = new THREE.Line(shockGeo, m); o.visible = false; o.frustumCulled = false; root.add(o); return o; });
  let shockT = -1, shownFill = 0, targetFill = 0, ctxState = null;
  const ctxCol = new THREE.Color(LEVEL_COL.ok), ctxTarget = new THREE.Color(LEVEL_COL.ok);
  const COLLAR = { x: 0, y: -260, z: -40 };
  function placeCollar() {
    collar.obj.position.set(COLLAR.x, COLLAR.y, COLLAR.z);
    for (const o of shocks) o.position.set(COLLAR.x, COLLAR.y, COLLAR.z);
  }

  // ---------------------------------------------------------------- CLAUDE.md halo on the hub
  const halo = new THREE.Sprite(new THREE.SpriteMaterial({ map: glowMap, color: '#ffb35a', transparent: true, opacity: 0, blending: THREE.AdditiveBlending, depthWrite: false }));
  mats.push(halo.material);
  halo.scale.setScalar(HALO_SCALE); halo.position.set(BRAIN_HUB.x, BRAIN_HUB.y, BRAIN_HUB.z); halo.visible = false; root.add(halo);
  let haloFlash = 0;
  const haloBase = new THREE.Color('#ffb35a'), haloCol = new THREE.Color();
  function flashHalo(color) { haloFlash = 1; haloCol.copy(color || haloBase); }

  // ---------------------------------------------------------------- ganglia (one per project) and the nerve tree
  let gang = [], partGang = new Map(), deco = null, tree = nerveTree([]), branches = [];
  const labels = [], branchLabels = [];
  const withLabels = !lite && !!labelHost && !!camera;
  let svg = null;
  if (withLabels) {
    svg = document.createElementNS(SVGNS, 'svg');
    Object.assign(svg.style, { position: 'absolute', left: '0', top: '0', width: '100%', height: '100%', overflow: 'visible', pointerEvents: 'none' });
    labelHost.appendChild(svg);
  }
  function ensureLabels(n) {
    if (!withLabels) return;
    while (labels.length < n) {
      const el = document.createElement('div'); el.className = 'mc-lbl mc-const';
      Object.assign(el.style, { transform: 'translate(0,-50%)', textAlign: 'left', whiteSpace: 'nowrap', lineHeight: '1', display: 'none' });
      const name = document.createElement('b'), count = document.createElement('i');
      name.style.display = 'inline'; count.style.display = 'inline'; count.style.marginLeft = '0.6em';
      el.append(name, count);
      const lead = document.createElementNS(SVGNS, 'polyline');
      lead.setAttribute('fill', 'none'); lead.setAttribute('stroke-width', '1'); lead.style.display = 'none';
      labelHost.appendChild(el); svg.appendChild(lead);
      labels.push({ el, name, count, lead });
    }
    while (labels.length > n) { const L = labels.pop(); L.el.remove(); L.lead.remove(); }
  }
  /** Names of the folder branches (one per branch node carrying a folder); the path shows on hover. */
  function ensureBranchLabels() {
    if (!withLabels) return;
    while (branchLabels.length < branches.length) {
      const el = document.createElement('div'); el.className = 'mc-lbl mc-branch'; el.style.display = 'none';
      labelHost.appendChild(el); branchLabels.push({ el, shown: false });
    }
    while (branchLabels.length > branches.length) branchLabels.pop().el.remove();
    branches.forEach((o, i) => { const L = branchLabels[i]; L.el.textContent = o.folder.label; L.el.title = o.folder.path || o.folder.label; L.shown = false; });
  }
  const FRAME = { c: { x: 0, y: 0, z: -30 }, halfH: 260, halfW: 200 };
  function computeFrame() {
    let x0 = -110, x1 = 110, z0 = -110, z1 = 80, y0 = COLLAR.y - 40;
    for (const g of gang) { const c = g.G.c; x0 = Math.min(x0, c.x - g.G.r); x1 = Math.max(x1, c.x + g.G.r); z0 = Math.min(z0, c.z - g.G.r); z1 = Math.max(z1, c.z + g.G.r); }
    const top = 152;
    FRAME.c = { x: (x0 + x1) / 2, y: (top + y0) / 2, z: (z0 + z1) / 2 };
    FRAME.halfH = (top - y0) / 2;
    FRAME.halfW = Math.max(170, Math.hypot(x1 - x0, z1 - z0) / 2 + 20);
  }
  /** Ganglion seats of the projects (overview.js: P.run). list: [{ slug, label, count, beads, part }]. */
  function projectRuns(list) {
    const { groups: gs, of } = constellationGroups(list);
    const kept = gs.slice(0, MAX_GANGLIA);
    const stars = kept.map((g) => g.members.reduce((s, i) => s + (list[i].beads || 0), 0));
    tree = nerveTree(stars, treeShape(list.map((p) => p.tree || { chain: [] }), (i) => (of[i].group < kept.length ? of[i].group : -1)));
    gang = kept.map((g, k) => {
      const leaf = tree.nodes[tree.leafNode[k]], empty = !(stars[k] > 0);
      return { ...g, k, stars: stars[k], G: tree.ganglia[k], leaf, rank: tree.rank[k], idx: null, empty,
        hue: g.scratch || empty ? SCRATCH_HUE : HUES[Math.floor(strHash(g.key) * HUES.length)], worked: -1e9 };
    });
    branches = tree.nodes.filter((o) => o.folder);
    partGang = new Map();
    list.forEach((p, i) => { if (of[i].group < gang.length) partGang.set(p.part, of[i].group); });
    for (let k = 0; k < NO_GENE; k++) U.uG.value[k].x = 1;
    // the collar under the lowest ganglion, centred under the tree
    let lo = NERVE.junction.y, cx = 0, cz = 0;
    for (const g of gang) { lo = Math.min(lo, g.G.c.y - g.G.r); cx += g.G.c.x; cz += g.G.c.z; }
    COLLAR.x = gang.length ? cx / gang.length * 0.5 : 0; COLLAR.z = gang.length ? cz / gang.length * 0.5 + NERVE.junction.z * 0.5 : NERVE.junction.z;
    COLLAR.y = lo - 95; placeCollar(); computeFrame();
    ensureLabels(gang.length);
    ensureBranchLabels();
    gang.forEach((g, k) => { if (labels[k]) {
      labels[k].name.textContent = g.label; labels[k].count.textContent = g.empty ? '' : String(g.count);
      labels[k].el.classList.toggle('mc-empty', g.empty); labels[k].el.classList.toggle('mc-missing', g.members.every((i) => list[i].missing));
      labels[k].el.style.color = g.hue; labels[k].lead.setAttribute('stroke', g.hue); labels[k].shown = false;
    } });
    return list.map((p, i) => { const o = of[i], gk = Math.min(o.group, gang.length - 1); return { index: i, group: gk, sub: o.sub, subs: o.subs, primary: gang[gk]?.primary === i }; });
  }
  const GN = (run) => gang[run?.group] || null;
  /** Rest position (no sway) and path coordinate of the soma of a memory. */
  function somaOf(g, run, slot) {
    const si = starIndex(slot, run.sub, run.subs), n = Math.max(1, g.stars), idx = g.idx?.get(si) ?? si;
    const p = ganglionSoma(g.G, idx, Math.max(n, g.idx ? g.idx.size : n));
    return { p, q: g.leaf.path0 + dist(g.leaf.pos, p) };
  }
  const swayed = (p, q, out) => { const s = swayOffset(p, q, tNow); return out.set(p.x + s.x, p.y + s.y, p.z + s.z); };
  const gq = (g) => g.leaf.path0 + g.G.r;
  function beadPosition(run, slot, out) {
    const g = GN(run); if (!g) return out.set(BRAIN_HUB.x, BRAIN_HUB.y, BRAIN_HUB.z);
    const { p, q } = somaOf(g, run, slot);
    return swayed(p, q, out);
  }
  const projectNode = (run, out = new THREE.Vector3()) => { const g = GN(run); if (!g) return out.set(BRAIN_HUB.x, BRAIN_HUB.y, BRAIN_HUB.z); return swayed(g.G.c, gq(g), out); };
  /** Path of a signal: hub -> down the tract and the brainstem -> the trunk -> the exact branches to the ganglion. */
  function projectPath(run) {
    const g = GN(run), Hb = V3(BRAIN_HUB); if (!g) return [Hb, Hb.clone().add(new THREE.Vector3(0, 10, 0))];
    return [Hb, V3(STEM_TOP), V3(STEM), ...pathPoints(tree, g.k, 6).map(V3)];
  }
  function pickPoints(anchor, run) {
    const g = GN(run); if (!g || !run.primary) return [];
    const c = g.G.c, r = g.G.r * 0.8, out = [V3(c)];
    for (const [x, y, z] of [[1, 0, 0], [-1, 0, 0], [0, 1, 0], [0, -1, 0], [0, 0, 1], [0, 0, -1]]) out.push(new THREE.Vector3(c.x + x * r, c.y + y * r, c.z + z * r));
    return out;
  }
  const labelAnchor = (anchor, run) => { const g = GN(run); return g ? V3({ x: g.G.c.x, y: g.G.c.y + g.G.r + 8, z: g.G.c.z }) : V3(BRAIN_HUB); };
  const projectRadius = (run) => GN(run)?.G.r ?? 12;      // tool scan ring (overview.js)
  const projectInfo = (run) => { const g = GN(run); return g ? { label: g.label, count: g.count } : null; };
  const focus = (run) => { const g = GN(run); if (!g) return null;
    return { c: { ...g.G.c }, halfH: g.G.r + 34, halfW: g.G.r + 44, dir: { x: 0.81, y: 0.25, z: 0.53 } }; };
  const frame = () => FRAME;
  function sessionSeat(run, id, t, out) {
    const g = GN(run); if (!g) return false;
    const a = strHash(id) * Math.PI * 2 + t * 0.5, r = g.G.r + 10, c = g.G.c;
    swayed({ x: c.x + Math.cos(a) * r, y: c.y + Math.sin(t * 0.3 + a) * 4, z: c.z + Math.sin(a) * r }, gq(g), out); return true;
  }

  /** Draws the nerves, ganglia and memory neurons for the current projects. list: [{ run, beads: [{ slot, base }] }]. */
  function setStars(list) {
    if (deco) { deco.dispose(); deco = null; }
    const R = rng(8191), B = wbuf(), nodes = tree.nodes;
    const total = nodes[0].weight || 1;
    const fibresOf = (o) => (o.id <= 1 ? NF : Math.max(2, Math.min(NF, Math.round(NF * o.weight / total))));
    const leafG = new Map(gang.map((g) => [g.leaf.id, g]));
    // the memories of each ganglion: soma positions in a stable order (rank of each star index)
    const members = new Map();
    for (const e of list) {
      const g = GN(e.run); if (!g) continue;
      const m = members.get(g.k) || []; members.set(g.k, m);
      for (const b of e.beads) m.push({ si: starIndex(b.slot, e.run.sub, e.run.subs), b, run: e.run });
    }
    for (const g of gang) {
      const m = (members.get(g.k) || []).sort((a, b) => a.si - b.si);
      g.idx = new Map(m.map((x, i) => [x.si, i]));
      g.somas = m.map((x, i) => { const p = ganglionSoma(g.G, i, Math.max(1, m.length)); return { p, q: g.leaf.path0 + dist(g.leaf.pos, p), c: x.b.base }; });
    }
    // ---- nerves: every edge a bundle of fibres following its curve, the fibres twisting slowly around its axis
    const fibreEnds = new Map();                                 // leaf node id -> end points of its fibres
    for (const o of nodes) {
      if (o.parent < 0) continue;
      const P = nodes[o.parent], g = leafG.get(o.id), ch = g ? g.k : NO_GENE;
      const nf = fibresOf(o), Rb = bundleRadius(nf) * (o.id <= 1 ? 1 : 0.85), thick = nf >= 6;
      const L0 = dist(P.pos, o.pos), samples = Math.max(6, Math.round(L0 / (thick ? 2.6 : lite ? 7 : 4.5)));
      const { pts, arc } = edgeCurve(nodes, o.id, samples), L = arc[arc.length - 1] || 1;
      const Bq = (i) => [P.path0 + arc[i], o.range[0], o.range[1]];
      const fDepth = Math.min(1, (o.depth - 1) / 4);
      const tint = (f) => g ? mix(mix(NERVE_A, NERVE_B, fDepth), g.hue, 0.15 + 0.5 * f) : mix(NERVE_A, NERVE_B, fDepth);
      // transported frame along the curve
      const tan = pts.map((p, i) => nrm({ x: pts[Math.min(i + 1, pts.length - 1)].x - pts[Math.max(i - 1, 0)].x, y: pts[Math.min(i + 1, pts.length - 1)].y - pts[Math.max(i - 1, 0)].y, z: pts[Math.min(i + 1, pts.length - 1)].z - pts[Math.max(i - 1, 0)].z }));
      let [p1] = o.id === 1 ? crossFrame(nrm({ x: NERVE.junction.x - NERVE.top.x, y: NERVE.junction.y - NERVE.top.y, z: NERVE.junction.z - NERVE.top.z })) : crossFrame(tan[0]);
      const frames = tan.map((t) => { p1 = nrm({ x: p1.x - t.x * dt3(p1, t), y: p1.y - t.y * dt3(p1, t), z: p1.z - t.z * dt3(p1, t) }); return [p1, crs(t, p1)]; });
      const ends = [];
      for (let j = 0; j < nf; j++) {
        const seed = R(), off = R() * 7, tw = (R() - 0.5) * 0.05;
        const fp = pts.map((p, i) => {
          const f = arc[i] / L, pinch = o.id <= 1 ? 1 : 0.55 + 0.45 * Math.sin(Math.PI * Math.min(1, f * 1.4 + 0.15));
          const [a, b] = frames[i], ang = arc[i] * tw;
          const ca = Math.cos(ang), sa = Math.sin(ang);
          const ra = { x: a.x * ca + b.x * sa, y: a.y * ca + b.y * sa, z: a.z * ca + b.z * sa }, rb = { x: b.x * ca - a.x * sa, y: b.y * ca - a.y * sa, z: b.z * ca - a.z * sa };
          const d = bundleOffset(j, nf, Rb * pinch, ra, rb);
          return { x: p.x + d.x, y: p.y + d.y, z: p.z + d.z };
        });
        for (let i = 1; i < fp.length; i++) {
          const f0 = arc[i - 1] / L, f1 = arc[i] / L, mid = (arc[i - 1] + arc[i]) / 2 + off;
          const sheath = thick && (mid % 7) < 5.2;
          const k = (thick ? (sheath ? 0.25 : 0.08) : 0.15) * LK, w = thick ? (sheath ? 1.2 : 0.55) : (lite ? 1 : 0.75);
          const c0 = tint(f0), c1 = tint(f1);
          B.rib(fp[i - 1], fp[i], w, w, c0.map((x) => x * k), c1.map((x) => x * k), Bq(i - 1), Bq(i), ch, seed, sheath ? 0.45 : 0.2, thick ? 0.9 : 1.6);
        }
        if (thick && j % 3 === 0) for (let s = off % 7 + 2.6; s < L; s += 7 * (lite ? 2 : 1)) {    // myelin beads
          let i = 1; while (i < arc.length - 1 && arc[i] < s) i++;
          const f = (s - arc[i - 1]) / ((arc[i] - arc[i - 1]) || 1), p = lerp3(fp[i - 1], fp[i], f);
          B.point(p, tint(s / L).map((x) => x * 0.32), 2.1, 1, [P.path0 + s, o.range[0], o.range[1]], ch, R());
        }
        ends.push(fp[fp.length - 1]);
      }
      fibreEnds.set(o.id, ends);
      // a faint glow around the bundle
      for (let i = 1; i < pts.length; i++) { const c = tint(arc[i] / L).map((x) => x * 0.035); B.rib(pts[i - 1], pts[i], Rb * 2.6 + 3, Rb * 2.6 + 3, c, c, Bq(i - 1), Bq(i), ch, R(), 0, thick ? 0.22 : 0.5); }
      // side twigs and dendrite-like fibrils along the nerve
      if (o.id > 1) for (let t = 0, n = Math.round(L / (lite ? 30 : 14)); t < n; t++) {
        const s = (0.12 + 0.76 * R()) * L; let i = 1; while (i < arc.length - 1 && arc[i] < s) i++;
        const base = lerp3(pts[i - 1], pts[i], 0.5), [a, b] = frames[i], ang = R() * Math.PI * 2;
        const out = { x: a.x * Math.cos(ang) + b.x * Math.sin(ang), y: a.y * Math.cos(ang) + b.y * Math.sin(ang) - 0.25, z: a.z * Math.cos(ang) + b.z * Math.sin(ang) };
        twig(B, base, nrm({ x: out.x + tan[i].x * 0.6, y: out.y + tan[i].y * 0.6, z: out.z + tan[i].z * 0.6 }), 5 + R() * 10, Rb * 0.6, tint(s / L), [P.path0 + s, o.range[0], o.range[1]], ch, R, 2);
      }
    }
    // ---- ganglia: capsule, glow, memory neurons with dendrites, the leaf fibres plunging to them
    for (const g of gang) {
      const { c, r } = g.G, Bg = (q) => [q, g.rank, g.rank], qc = gq(g), hue = g.hue;
      if (g.empty) {                                             // no memories: a small dim ganglion, a soft sheath only
        B.point(c, rgb(hue, 0.06 * LK), r * 3.2, 3, Bg(qc), g.k, R());
        for (let i = 0, n = lite ? 10 : 22; i < n; i++) {
          const y = 1 - 2 * (i + 0.5) / n, q = Math.sqrt(1 - y * y), a = i * 2.399963, rr = r * (1 + R() * 0.12);
          B.point({ x: c.x + Math.cos(a) * q * rr, y: c.y + y * rr, z: c.z + Math.sin(a) * q * rr }, rgb(hue, (0.08 + R() * 0.06) * LK), 1.6 + R(), 2, Bg(qc + y * r * 0.3), g.k, R());
        }
        for (const e of fibreEnds.get(g.leaf.id) || []) { const cc = rgb(hue, 0.08 * LK); B.rib(e, c, 0.5, 0.3, cc, cc.map((x) => x * 0.4), Bg(g.leaf.path0), Bg(qc), g.k, R(), 0.1, 1.4); }
        continue;
      }
      const somas = g.somas.length ? g.somas : [{ p: { ...c }, q: qc, c: new THREE.Color('#3a5060'), ghost: true }];
      B.point(c, rgb(hue, 0.13 * LK), r * 3.6, 3, Bg(qc), g.k, R());                       // the soft glow of the ganglion
      for (let i = 0, n = Math.round((lite ? 18 : 40) + r * (lite ? 3 : 7)); i < n; i++) {   // capsule: a thin glowing sheath
        const y = 1 - 2 * (i + 0.5) / n, q = Math.sqrt(1 - y * y), a = i * 2.399963, rr = r * (1.02 + R() * 0.1);
        const p = { x: c.x + Math.cos(a) * q * rr, y: c.y + y * rr, z: c.z + Math.sin(a) * q * rr };
        B.point(p, rgb(hue, (0.15 + R() * 0.1) * LK), (1.8 + R() * 1.6) * (lite ? 1.4 : 1), 2, Bg(qc + y * r * 0.3), g.k, R());
      }
      for (let i = 0, n = lite ? 2 : 4; i < n; i++) {                                 // fibrous rings of the capsule
        const ax = nrm({ x: R() - 0.5, y: R() - 0.5, z: R() - 0.5 }), [u, v] = crossFrame(ax), rr = r * (1.04 + R() * 0.06);
        let prev = null;
        for (let a = 0; a <= 48; a++) {
          const t = a / 48 * Math.PI * 2, p = { x: c.x + (u.x * Math.cos(t) + v.x * Math.sin(t)) * rr, y: c.y + (u.y * Math.cos(t) + v.y * Math.sin(t)) * rr, z: c.z + (u.z * Math.cos(t) + v.z * Math.sin(t)) * rr };
          if (prev) { const cc = rgb(hue, (0.08 + 0.05 * Math.sin(t * 3 + i)) * LK); B.rib(prev, p, 0.45, 0.45, cc, cc, Bg(qc), Bg(qc), g.k, R(), 0, 0.5); }
          prev = p;
        }
      }
      const tipSize = lite ? 10 : 8.5;
      // satellite cells: small dim neurons that make the ganglion a dense cluster (not memories)
      for (let i = 0, n = Math.round((lite ? 4 : 8) + r * (lite ? 0.5 : 1.1)); i < n; i++) {
        const d = nrm({ x: R() - 0.5, y: R() - 0.5, z: R() - 0.5 }), rr = r * (0.25 + 0.65 * Math.cbrt(R()));
        const p = { x: c.x + d.x * rr, y: c.y + d.y * rr, z: c.z + d.z * rr }, cc = mix(hue, '#ffffff', 0.25, 0.22 * LK);
        B.point(p, cc, 3.2 + R() * 1.6, 0, Bg(g.leaf.path0 + dist(g.leaf.pos, p)), g.k, R());
        for (let k = 0; k < 2; k++) twig(B, p, nrm({ x: R() - 0.5, y: R() - 0.5, z: R() - 0.5 }), 2 + R() * 2.5, 0.4, cc.map((x) => x * 2), Bg(qc), g.k, R, 1, 0.35);
      }
      somas.forEach((s, i) => {
        const cc = s.c, base = [cc.r, cc.g, cc.b];
        B.point(s.p, base.map((x) => x * (s.ghost ? 0.25 : Math.min(1.2, 0.75 * LK))), tipSize * (s.ghost ? 0.7 : 1), 0, Bg(s.q), g.k, R());
        for (let d = 0, n = lite ? 3 : 4 + ((R() * 3) | 0); d < n; d++) {              // short dendrites
          const dir = nrm({ x: R() - 0.5, y: R() - 0.5, z: R() - 0.5 });
          twig(B, s.p, dir, 2.5 + R() * 3.5 + r * 0.06, 0.6, base.map((x) => x * 0.9), Bg(s.q), g.k, R, 1, 0.3);
        }
      });
      // neighbouring neurons linked by fine fibres
      if (somas.length > 1) somas.forEach((s, i) => {
        let best = null, bd = Infinity;
        for (let j = 0; j < somas.length; j++) if (j !== i) { const d = dist(s.p, somas[j].p); if (d < bd) { bd = d; best = somas[j]; } }
        if (best) { const cc = rgb(hue, 0.09); B.rib(s.p, best.p, 0.35, 0.35, cc, cc, Bg(s.q), Bg(best.q), g.k, R(), 0, 0.8); }
      });
      // the leaf's fibres plunge into the ganglion, each to a neuron
      const ends = fibreEnds.get(g.leaf.id) || [];
      ends.forEach((e, j) => {
        const s = somas[j % somas.length], q0 = g.leaf.path0, cc = rgb(hue, 0.14 * LK), mid = lerp3(lerp3(e, s.p, 0.5), c, 0.25);
        B.rib(e, mid, 0.6, 0.45, cc, cc.map((x) => x * 0.8), Bg(q0), Bg((q0 + s.q) / 2), g.k, R(), 0.2, 1.4);
        B.rib(mid, s.p, 0.45, 0.3, cc.map((x) => x * 0.8), cc.map((x) => x * 0.5), Bg((q0 + s.q) / 2), Bg(s.q), g.k, R(), 0.2, 1.4);
      });
    }
    // ---- glia: a faint dust along the nerves
    for (const o of nodes) {
      if (o.parent < 0) continue;
      const P = nodes[o.parent], n = Math.round(dist(P.pos, o.pos) / (lite ? 18 : 6));
      for (let i = 0; i < n; i++) {
        const f = R(), p = lerp3(P.pos, o.pos, f), d = nrm({ x: R() - 0.5, y: R() - 0.5, z: R() - 0.5 }), rr = 6 + R() * 20;
        B.point({ x: p.x + d.x * rr, y: p.y + d.y * rr, z: p.z + d.z * rr }, rgb(R() < 0.5 ? NERVE_A : NERVE_B, 0.04 + R() * 0.06), 1.4 + R() * 1.6, 2, [P.path0 + f * dist(P.pos, o.pos), -1, -1], NO_GENE, R());
      }
    }
    deco = B.bake();
  }
  /** A small curving twig from p along dir (len), forking once at its middle when `forks` > 1, a dot at each tip. */
  function twig(B, p, dir, len, w0, c, Bq, ch, R, forks = 1, k = 0.16) {
    const seg = 3, cc = c.map((x) => x * k);
    let a = p, d = dir;
    for (let i = 1; i <= seg; i++) {
      d = nrm({ x: d.x + (R() - 0.5) * 0.5, y: d.y + (R() - 0.5) * 0.5 - 0.06, z: d.z + (R() - 0.5) * 0.5 });
      const b = { x: a.x + d.x * len / seg, y: a.y + d.y * len / seg, z: a.z + d.z * len / seg }, f0 = (i - 1) / seg, f1 = i / seg;
      B.rib(a, b, Math.max(0.15, w0 * (1 - f0 * 0.75)), Math.max(0.12, w0 * (1 - f1 * 0.75)), cc.map((x) => x * (1 - f0 * 0.5)), cc.map((x) => x * (1 - f1 * 0.5)), Bq, Bq, ch, R(), 0, 0.7);
      if (forks > 1 && i === 2) twig(B, b, nrm({ x: d.x + (R() - 0.5) * 1.4, y: d.y + (R() - 0.5) * 1.4, z: d.z + (R() - 0.5) * 1.4 }), len * 0.5, w0 * 0.5, c, Bq, ch, R, 1, k * 0.8);
      a = b;
    }
    B.point(a, c.map((x) => x * k * 1.6), 1.6, 2, Bq, ch, R());
  }

  // ---------------------------------------------------------------- live state
  const gFlash = new Float32Array(NG);
  let clock = 0;
  function flash(part, color, amount = 1) { const k = partGang.get(part); if (k == null) return; gFlash[k] = Math.max(gFlash[k], amount); if (color) U.uGCol.value.copy(color); }
  let hovered = -1;
  function hover(list) {
    for (let k = 0; k < NG; k++) U.uG.value[k].z = 0;
    hovered = -1;
    for (const p of list || []) { const k = partGang.get(p); if (k != null) { U.uG.value[k].z = 0.8; hovered = k; } }
  }
  let hitK = 0;
  /** A recall / write reached a memory: its neuron flares. */
  function memHit(run, slot, color) {
    const g = GN(run); if (!g) return;
    const { p } = somaOf(g, run, slot), h = U.uHit.value[hitK];
    h.set(p.x, p.y, p.z, 1); U.uHitCol.value[hitK].copy(color || col.set('#ffffff')); hitK = (hitK + 1) % 4;
    gFlash[g.k] = Math.max(gFlash[g.k], 0.35); if (color) U.uGCol.value.copy(color);
  }
  // action potentials along one branch path (path coordinate: PATH_TOP at the tract roots)
  const pulses = Array.from({ length: 4 }, () => ({ t0: -1, to: 0, travel: 1, g: null, arrived: true }));
  let pulseK = 0;
  function startPulse(g, to, color, travel) {
    const p = pulses[pulseK], i = pulseK; pulseK = (pulseK + 1) % 4;
    p.t0 = clock; p.to = to; p.travel = Math.max(0.3, travel || 1.2);
    U.uPulse.value[i].set(PATH_TOP, g.rank, 1, 14); p.g = g; p.arrived = false; U.uPulseCol.value[i].copy(color || col.set('#ffffff')).multiplyScalar(0.9);
  }
  /** A recall / write leaves the brain: an action potential runs down the branches to the memory's neuron. */
  function memStart(run, slot, color, kind, travel) { const g = GN(run); if (!g) return; startPulse(g, somaOf(g, run, slot).q + 2, color, travel); }
  /** Code work in a project: an action potential runs down the branches to its ganglion. */
  function workStart(run, kind, color, travel) { const g = GN(run); if (!g) return; g.worked = clock; startPulse(g, gq(g) + g.G.r, color, travel); }
  /** Code activity reached the project: its ganglion lights up in the colour of the action. */
  function workOn(run, kind, color) { const g = GN(run); if (!g) return; g.worked = clock; gFlash[g.k] = Math.max(gFlash[g.k], 0.8); if (color) U.uGCol.value.copy(color); }
  function setContext(state, compacted) {
    ctxState = state; targetFill = state ? state.fill : 0;
    ctxTarget.set(LEVEL_COL[levelOf(targetFill)]);
    if (compacted) { shockT = 0; collarU.uShock.value = 1; }
  }

  // ---------------------------------------------------------------- tags next to the ganglia, never overlapping
  let ctxEl = null, lastCtxText = '';
  if (withLabels) { ctxEl = document.createElement('div'); ctxEl.className = 'mc-lbl mc-ctx'; labelHost.appendChild(ctxEl); }
  const project = (p) => { tmp.set(p.x, p.y, p.z).project(camera); return tmp.z > 1 ? null : { x: tmp.x, y: tmp.y }; };
  const right = new THREE.Vector3(), sw = new THREE.Vector3();
  function placeLabels() {
    if (!withLabels) return;
    const { W, H } = viewport ? viewport() : { W: 1, H: 1 }, cam = camera.position;
    right.setFromMatrixColumn(camera.matrixWorld, 0);
    const scr = (p) => { const s = project(p); return s ? { x: (s.x + 1) / 2 * W, y: (1 - s.y) / 2 * H } : null; };
    const mid = NERVE.junction, dAx = Math.hypot(cam.x - mid.x, cam.y - mid.y, cam.z - mid.z);
    const fs = Math.max(9.5, Math.min(12.5, 12 * 760 / dAx));
    const op = Math.max(0.4, Math.min(1, (1900 - dAx) / 900));
    const items = [], disc = [], near = dAx < 620;
    for (const g of gang) {
      swayed(g.G.c, gq(g), sw);
      const c = scr(sw); if (!c) continue;
      const e = scr({ x: sw.x + right.x * g.G.r, y: sw.y + right.y * g.G.r, z: sw.z + right.z * g.G.r }), r = e ? Math.hypot(e.x - c.x, e.y - c.y) : 4;
      disc[g.k] = { ...c, r };
      const recent = clock - g.worked < 90 ? 1e4 + g.worked : 0, txt = g.label.length + (g.empty ? 0 : String(g.count).length + 1.5);
      // projects without memories: named on hover, when worked on, or close up (else a disc only, labels stay clear)
      if (g.empty && g.k !== hovered && !recent && !near) { items.push({ id: g.k, x: c.x, y: c.y, r: r + 2, w: 0, h: 0, priority: -1e9 }); continue; }
      items.push({ id: g.k, x: c.x, y: c.y, r: r * 1.2 + 3, w: txt * fs * 0.66 + 6, h: fs * 1.35, priority: (g.k === hovered ? 1e7 : 0) + recent + g.stars * 10 + (MAX_GANGLIA - g.k) * 0.01 });
    }
    const bfs = fs * 0.78;
    branches.forEach((o, i) => {                                 // folder names: beside their branch node
      const c = scr(o.pos); if (!c) return;
      items.push({ id: 'b' + i, x: c.x, y: c.y, r: 3, w: o.folder.label.length * bfs * 0.78 + 6, h: bfs * 1.4, priority: o.depth <= 2 ? 25 : 12 });
    });
    const placed = new Map(placeTags(items.filter((it) => it.priority > -1e9), { W, H, gap: 10 }).map((o) => [o.id, o]));
    branches.forEach((o, i) => {
      const L = branchLabels[i], at = placed.get('b' + i); if (!L) return;
      if (!at) { if (L.shown) { L.el.style.display = 'none'; L.shown = false; } return; }
      L.el.style.display = 'block'; L.el.style.left = at.x + 'px'; L.el.style.top = at.y + 'px'; L.el.style.fontSize = bfs.toFixed(1) + 'px';
      L.el.style.transform = at.side > 0 ? 'translate(0,-50%)' : 'translate(-100%,-50%)';
      L.shown = true;
    });
    for (const g of gang) {
      const L = labels[g.k]; if (!L) continue;
      const o = placed.get(g.k), D = disc[g.k];
      if (!o || !D) { if (L.shown) { L.el.style.display = 'none'; L.lead.style.display = 'none'; L.shown = false; } continue; }
      L.el.style.display = 'block'; L.lead.style.display = '';
      L.el.style.left = o.x + 'px'; L.el.style.top = o.y + 'px';
      L.el.style.transform = o.side > 0 ? 'translate(0,-50%)' : 'translate(-100%,-50%)';
      L.el.style.fontSize = fs.toFixed(1) + 'px';
      const hot = g.k === hovered || clock - g.worked < 6;
      L.el.style.opacity = (hot ? 1 : op).toFixed(2);
      const xe = o.x - o.side * 3, ang = Math.atan2(o.y - D.y, xe - D.x), ax = D.x + Math.cos(ang) * (D.r + 1), ay = D.y + Math.sin(ang) * (D.r + 1);
      L.lead.setAttribute('points', `${xe.toFixed(1)},${o.y.toFixed(1)} ${ax.toFixed(1)},${ay.toFixed(1)}`);
      L.lead.setAttribute('stroke-opacity', (hot ? 0.8 : 0.35 * op).toFixed(2));
      L.shown = true;
    }
    if (ctxEl) {
      const s = scr({ x: COLLAR.x, y: COLLAR.y - 16, z: COLLAR.z });
      if (!s) ctxEl.style.display = 'none';
      else {
        ctxEl.style.display = 'block'; ctxEl.style.left = s.x + 'px'; ctxEl.style.top = s.y + 'px';
        const text = contextText(ctxState, shownFill) + (ctxState && shockT >= 0 && shockT < 2.5 ? ' · COMPACTED' : '');
        if (text !== lastCtxText) { ctxEl.textContent = text; lastCtxText = text; }
        ctxEl.style.color = '#' + ctxCol.getHexString();
      }
    }
  }

  function update(dt, t, activity) {
    const act = Math.min(1, activity);
    clock += dt; tNow = t;
    U.uTime.value = t; U.uAct.value = act; collarU.uTime.value = t;
    let busy = false;
    for (let k = 0; k < NG; k++) { if (gFlash[k] > 0) { gFlash[k] = Math.max(0, gFlash[k] - dt * 0.6); busy = true; } U.uG.value[k].y = gFlash[k]; }
    for (const h of U.uHit.value) if (h.w > 0) { h.w = Math.max(0, h.w - dt * 0.4); busy = true; }
    pulses.forEach((p, i) => {
      const u = U.uPulse.value[i]; if (p.t0 < 0) { u.z = 0; return; }
      const el = clock - p.t0, f = Math.min(1, el / p.travel);
      u.x = PATH_TOP + (p.to - PATH_TOP) * f;
      if (f >= 1 && !p.arrived && p.g) {                     // arrival: the ganglion flashes in the pulse colour
        p.arrived = true; gFlash[p.g.k] = 1; U.uGCol.value.copy(U.uPulseCol.value[i]);
      }
      u.z = el <= p.travel ? 1 : Math.max(0, 1 - (el - p.travel) / 0.8);
      if (u.z <= 0) p.t0 = -1; busy = true;
    });
    const k = 1 - Math.exp(-dt * (targetFill < shownFill ? 2.2 : 3.5));
    if (Math.abs(targetFill - shownFill) > 1e-4) { shownFill += (targetFill - shownFill) * k; busy = true; } else shownFill = targetFill;
    collarU.uFill.value = shownFill; ctxCol.lerp(ctxTarget, k); collarU.uCol.value.copy(ctxCol);
    if (shockT >= 0) {
      shockT += dt; busy = true;
      shocks.forEach((o, i) => { const s = Math.max(0, shockT - i * 0.3) / 1.8; o.visible = s > 0 && s < 1; o.scale.setScalar(COLLAR_R * (1 + s * 3.5)); o.material.opacity = (1 - s) * 0.8; o.material.color.copy(ctxCol).lerp(new THREE.Color('#ffffff'), 0.5); });
      collarU.uShock.value = Math.max(0, 1 - shockT / 1.2);
      if (shockT > 2.6) { shockT = -1; for (const o of shocks) o.visible = false; }
    }
    halo.visible = haloFlash > 0.01;
    haloFlash = Math.max(0, haloFlash - dt * 0.8);
    halo.scale.setScalar(HALO_SCALE * (0.75 + haloFlash * 0.6)); halo.material.opacity = haloFlash * 0.35;
    halo.material.color.copy(haloBase).lerp(haloCol, haloFlash);
    placeLabels();
    return busy || haloFlash > 0;
  }
  function setViewport(heightPx) { U.uScale.value = Math.max(1, heightPx) / 2; U.uMinPx.value = Math.max(1, heightPx / 900) * 1.15; }
  function dispose() {
    if (deco) deco.dispose();
    tract.dispose(); collar.geo.dispose(); shockGeo.dispose();
    for (const m of mats) m.dispose();
    for (const L of labels) { L.el.remove(); L.lead.remove(); } labels.length = 0;
    for (const L of branchLabels) L.el.remove(); branchLabels.length = 0;
    if (svg) svg.remove();
    if (ctxEl) ctxEl.remove();
  }
  placeCollar();
  return {
    object3d: root, cosmos: true, beadShape: 0, beadScale: lite ? 0.7 : 0.6, beadsMove: true, nodeScale: 0.3, beamK: 0.3,
    hop() {}, setMascot() {}, build() { return false; }, setParts() {}, flash, hover, hippoPart: () => -1, flashHalo,
    projectRuns, beadPosition, beadPath: () => [], projectNode, projectPath, pickPoints, labelAnchor, projectInfo, projectRadius, focus, frame, sessionSeat,
    setStars, setContext, memHit, memStart, workStart, workOn, update, setViewport, dispose,
    get constellationCount() { return gang.length; },
    get vertexCount() { return tract.count + collar.count + (deco ? deco.count : 0); },
  };
}
