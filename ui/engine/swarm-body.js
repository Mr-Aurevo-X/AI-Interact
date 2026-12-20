// "Swarm" style body: no spine. Claude's memory is a set of hives orbiting the swarm (swarm-brain.js): one hive per
// project folder (temporary session folders merged, as in Circuit), a cluster of particles turning around its own
// axis, its memories brighter queen motes inside it, coloured by memory type (the beads drawn by overview.js).
// - streams: when Claude reads or writes in a project, or recalls / writes a memory, a stream of particles peels off
//   the swarm and flies along an arc to the hive (or to the queen mote), swirls there, then comes back (memStart,
//   workStart); the queen flares when the pulse reaches it (memHit), the hive lights up (workOn, flash);
// - each live session is a leader light with its own small flock next to its hive (sessionSeat);
// - the context: the fill adds particles and light to the swarm (swarmBus), a thin ring under it is the gauge;
//   at compaction the whole swarm and its hives contract to a point and bloom back with a shockwave;
// - a faint dust band along the orbit of the hives, the CLAUDE.md halo on the hub.
// Same contract as body.js / circuit-cosmos.js plus the optional hooks overview.js looks for.
//
//   const B = createSwarmBody(THREE, { glowMap, lite, camera, labelHost, viewport });
import { BRAIN_C, BRAIN_HUB, brainSurface } from './brain-layout.js';
import { constellationGroups, starIndex, MAX_CONSTELLATIONS, nameShown } from './cosmos-layout.js';
import { rng, surfaceGrid, lobeOfDir } from './circuit-layout.js';
import { SWARM, HIVE_SLOTS, hiveSeats, groupedHiveSeats, groupAnchor, hiveRadius, EMPTY_HIVE_R, orbitY, queenOffset, swarmHomes, streamPoint, compactCurve } from './swarm-layout.js';
import { swarmUniforms, swarmLineMaterial, swarmPointMaterial, hiveUniforms, hiveLineMaterial, hivePointMaterial, swarmBus, swarmDensity, NS, NH, NF, NQ } from './swarm-mat.js';
import { attrBuffers } from './helix-mat.js';
import { releaseAfterUpload } from './body.js';
import { levelOf, contextText } from './context-meter.js';

const MAX_HIVES = Math.min(MAX_CONSTELLATIONS, HIVE_SLOTS, NH - 1);          // scattered seats (no folder tree)
const MAX_GROUPED = Math.min(MAX_CONSTELLATIONS, NH - 1);                    // seats grouped by folder
const HUES = ['#f4f1ff', '#9fe6ff', '#c9b6ff', '#ffe2a8', '#b8fff0', '#ffc9e8', '#a9c8ff'];
const SCRATCH_HUE = '#a8b4c8';
const PALETTE = [['#f4f1ff', 0.42], ['#9fe6ff', 0.3], ['#c3a8ff', 0.22], ['#ffd99a', 0.06]];
const LEVEL_COL = { ok: '#9fe6ff', warm: '#ffd08a', full: '#ff8a7a' };
const RING = { y: BRAIN_C.y - 108, r: 150 };
const HALO_SCALE = 90;
const STREAM_KINDS = new Set(['read', 'write']);
const HIVE_CROWD = 300;    // swirl particles of a hive at full brightness; past it each mote dims (sum ~ sqrt(n))
const QUEEN_CROWD = 6;     // queen motes of a hive whose glows keep full brightness
const strHash = (s) => { let h = 2166136261; for (const ch of String(s)) { h ^= ch.charCodeAt(0); h = Math.imul(h, 16777619); } return (h >>> 0) / 4294967296; };

const RING_VS = `uniform float uFill; uniform float uShock; uniform float uTime; uniform vec3 uCol; uniform float uScale; uniform float uContract;
  attribute vec3 aC; attribute vec2 aU; varying vec3 vC;
  const vec3 C = vec3(${BRAIN_C.x.toFixed(3)}, ${BRAIN_C.y.toFixed(3)}, ${BRAIN_C.z.toFixed(3)});
  void main(){ vec3 p = mix(position, C, uContract * .96); vec4 mv=modelViewMatrix*vec4(p,1.); vec3 c=aC;
    if(aU.x>=0.){ float lit=step(aU.x,uFill); float edge=exp(-pow((uFill-aU.x)*60.,2.));
      c=mix(aC*.35,uCol*(.45+.2*sin(uTime*.8+aU.x*40.)),lit)+uCol*edge*.8; }
    c*=1.+uShock*1.5;
    vC=c*clamp(900./-mv.z,.5,1.); gl_PointSize=max(1.,aU.y*(1.+uShock*.6)*uScale/-mv.z); gl_Position=projectionMatrix*mv; }`;
const RING_FS = 'varying vec3 vC; void main(){ float d=length(gl_PointCoord-.5)*2.; float a=exp(-d*d*6.)*.9+pow(max(0.,1.-d),2.)*.15; if(a<.01) discard; gl_FragColor=vec4(vC*a,1.); }';

export function createSwarmBody(THREE, { glowMap, lite = false, camera = null, labelHost = null, viewport = null } = {}) {
  const root = new THREE.Group();
  const SU = swarmUniforms(THREE), HU = hiveUniforms(THREE);
  HU.uScale = SU.uScale; HU.uTime = SU.uTime; HU.uFill = SU.uFill; HU.uContract = SU.uContract; HU.uBloom = SU.uBloom;
  const sLine = swarmLineMaterial(THREE, SU), sPoint = swarmPointMaterial(THREE, SU);
  const hLine = hiveLineMaterial(THREE, HU), hPoint = hivePointMaterial(THREE, HU);
  const mats = [sLine, sPoint, hLine, hPoint];
  const col = new THREE.Color();
  const rgb = (hex, k) => { col.set(hex).multiplyScalar(k); return [col.r, col.g, col.b]; };
  const V3 = (p) => new THREE.Vector3(p.x, p.y, p.z);
  const tmp = new THREE.Vector3();
  const C = BRAIN_C;
  let orb = 0, now = 0;

  function bake(L, P, lineMat, pointMat, into = root) {
    const group = new THREE.Group(), geos = [], gl = L.geometry(THREE), gp = P.geometry(THREE);
    if (gl) { geos.push(gl); const o = new THREE.LineSegments(releaseAfterUpload(gl), lineMat); o.frustumCulled = false; group.add(o); }
    if (gp) { geos.push(gp); const o = new THREE.Points(releaseAfterUpload(gp), pointMat); o.frustumCulled = false; o.renderOrder = 1; group.add(o); }
    into.add(group);
    return { count: L.count + P.count, dispose() { into.remove(group); for (const g of geos) g.dispose(); } };
  }
  const hiveBufs = () => ({ L: attrBuffers({ position: 3, aC: 3, aO: 3, aK: 4 }), P: attrBuffers({ position: 3, aC: 3, aO: 3, aK: 4, aZ: 2 }) });

  // ---------------------------------------------------------------- stream particles (part of the swarm at rest)
  const streams = (() => {
    const R = rng(90210), L = attrBuffers({ position: 3, aC: 3, aP: 4 }), P = attrBuffers({ position: 3, aC: 3, aP: 4, aZ: 1 });
    const n = lite ? 2600 : 9000, homes = swarmHomes(R, n, surfaceGrid(48, 24), { shell: 0.3 });
    const pick = () => { let x = R(); for (const [h, w] of PALETTE) { if ((x -= w) <= 0) return h; } return PALETTE[0][0]; };
    for (let i = 0; i < n; i++) {
      const x = homes[i * 3], y = homes[i * 3 + 1], z = homes[i * 3 + 2], l = Math.hypot(x - C.x, y - C.y, z - C.z) || 1;
      const lobe = lobeOfDir({ x: (x - C.x) / l, y: (y - C.y) / l, z: (z - C.z) / l }), s = R(), slot = i % NS, c = rgb(pick(), 0.026 + R() * 0.03);
      L.vertex({ position: [x, y, z], aC: c, aP: [s, lobe, 0, slot] }); L.vertex({ position: [x, y, z], aC: c, aP: [s, lobe, 1, slot] });
      if (i % 3 === 0) P.vertex({ position: [x, y, z], aC: c.map((v) => v * 1.6), aP: [s, lobe, 0, slot], aZ: [1.6 + R() * 2] });
    }
    return bake(L, P, sLine, sPoint);
  })();

  // ---------------------------------------------------------------- statics: dust band, session flocks
  const statics = (() => {
    const R = rng(31337), { L, P } = hiveBufs();
    for (let i = 0, n = lite ? 1600 : 6000; i < n; i++) {
      const a = R() * Math.PI * 2, e = SWARM.lo + (SWARM.hi - SWARM.lo) * R(), d = SWARM.shell * (0.8 + R() * 0.45);
      const p = [C.x + Math.cos(e) * Math.sin(a) * d, C.y + Math.sin(e) * d * SWARM.squashY, C.z + Math.cos(e) * Math.cos(a) * d * SWARM.squashZ];
      P.vertex({ position: p, aC: rgb(R() < 0.15 ? '#ffd99a' : R() < 0.5 ? '#c3a8ff' : '#9fe6ff', 0.05 + R() * 0.08), aO: [0, 0, 0], aK: [0, 4, R(), 0], aZ: [1.2 + R() * 1.6, -1] });
    }
    for (let f = 0; f < NF; f++) for (let i = 0, n = lite ? 70 : 240; i < n; i++) {
      const o = [R() - 0.5, R() - 0.5, R() - 0.5], c = rgb(R() < 0.25 ? '#ffd99a' : '#f4f1ff', 0.12 + R() * 0.12), s = R();
      P.vertex({ position: [0, 0, 0], aC: c, aO: o, aK: [f, 3, s, 0], aZ: [1.4 + R() * 1.6, -1] });
    }
    return bake(L, P, hLine, hPoint);
  })();

  // ---------------------------------------------------------------- context ring (the gauge) and the shockwave
  const ringU = { uFill: { value: 0 }, uShock: { value: 0 }, uTime: SU.uTime, uCol: { value: new THREE.Color(LEVEL_COL.ok) }, uScale: SU.uScale, uContract: SU.uContract };
  const ringMat = new THREE.ShaderMaterial({ uniforms: ringU, vertexShader: RING_VS, fragmentShader: RING_FS, transparent: true, depthWrite: false, blending: THREE.AdditiveBlending });
  mats.push(ringMat);
  const ring = (() => {
    const pos = [], c = [], u = [], NC = 120, P = (a, r) => [C.x + Math.sin(a) * r, RING.y, C.z + Math.cos(a) * r];
    for (let i = 0; i < NC; i++) { const a = (i + 0.5) / NC * Math.PI * 2; pos.push(...P(a, RING.r)); c.push(...rgb('#6f8fb0', 0.35)); u.push((i + 0.5) / NC, 2.2); }
    for (let i = 0; i < 480; i++) { const a = i / 480 * Math.PI * 2; pos.push(...P(a, RING.r + 4)); c.push(...rgb('#7f9fd0', 0.07)); u.push(-1, 0.9); }
    const g = new THREE.BufferGeometry(); g.setAttribute('position', new THREE.Float32BufferAttribute(pos, 3)); g.setAttribute('aC', new THREE.Float32BufferAttribute(c, 3)); g.setAttribute('aU', new THREE.Float32BufferAttribute(u, 2));
    const o = new THREE.Points(releaseAfterUpload(g), ringMat); o.frustumCulled = false; root.add(o);
    return { geo: g, count: pos.length / 3 };
  })();
  const shockGeo = new THREE.BufferGeometry().setFromPoints(Array.from({ length: 161 }, (_, k) => new THREE.Vector3(Math.sin(k / 160 * Math.PI * 2), 0, Math.cos(k / 160 * Math.PI * 2))));
  const shocks = [0, 1, 2].map((i) => {
    const m = new THREE.LineBasicMaterial({ color: '#ffffff', transparent: true, opacity: 0, blending: THREE.AdditiveBlending, depthWrite: false }); mats.push(m);
    const o = new THREE.Line(shockGeo, m); o.position.set(C.x, C.y, C.z); o.rotation.x = [0, 0.5, -0.4][i]; o.rotation.z = [0, 0.3, -0.6][i]; o.visible = false; o.frustumCulled = false; root.add(o); return o;
  });
  let compT = -1, shownFill = 0, targetFill = 0, ctxState = null;
  const ctxCol = new THREE.Color(LEVEL_COL.ok), ctxTarget = new THREE.Color(LEVEL_COL.ok);

  // ---------------------------------------------------------------- CLAUDE.md halo on the hub
  const halo = new THREE.Sprite(new THREE.SpriteMaterial({ map: glowMap, color: '#ffd99a', transparent: true, opacity: 0, blending: THREE.AdditiveBlending, depthWrite: false }));
  mats.push(halo.material);
  halo.scale.setScalar(HALO_SCALE); halo.position.set(BRAIN_HUB.x, BRAIN_HUB.y, BRAIN_HUB.z); halo.visible = false; root.add(halo);
  let haloFlash = 0;
  const haloBase = new THREE.Color('#ffd99a'), haloCol = new THREE.Color();
  function flashHalo(color) { haloFlash = 1; haloCol.copy(color || haloBase); }

  // ---------------------------------------------------------------- hives
  let hives = [], partHive = new Map(), deco = null;
  const labels = [], groupLabels = [];  // per hive: { el, name, count }; per folder group: { el }
  let swarmGroups = [];                 // [{ key, name, path, members, anchor }]
  const withLabels = !lite && !!labelHost && !!camera;
  function ensureGroupLabels() {
    if (!withLabels) return;
    while (groupLabels.length < swarmGroups.length) { const el = document.createElement('div'); el.className = 'mc-lbl mc-branch'; el.style.display = 'none'; labelHost.appendChild(el); groupLabels.push({ el }); }
    while (groupLabels.length > swarmGroups.length) groupLabels.pop().el.remove();
    swarmGroups.forEach((G, i) => { groupLabels[i].el.textContent = G.name; groupLabels[i].el.title = G.path; });
  }
  function ensureLabels(n) {
    if (!withLabels) return;
    while (labels.length < n) {
      const el = document.createElement('div'); el.className = 'mc-lbl mc-const';
      const name = document.createElement('b'), count = document.createElement('i'); el.append(name, count);
      labelHost.appendChild(el); labels.push({ el, name, count });
    }
    while (labels.length > n) labels.pop().el.remove();
  }
  const live = [];                     // vectors handed to overview.js that follow the orbit: { v, hive, off }
  const follow = (h, off) => { const v = new THREE.Vector3(); live.push({ v, h, off }); placeLive(live[live.length - 1]); return v; };
  const placeLive = (e) => { const p = orbitY({ x: e.h.x + e.off.x, y: e.h.y + e.off.y, z: e.h.z + e.off.z }, orb); e.v.set(p.x, p.y, p.z); };
  /** Hive seats of the projects (overview.js: P.run). list: [{ slug, label, count, beads, part }]. */
  function projectRuns(list) {
    const { groups: gs, of } = constellationGroups(list);
    // folder tree: the hives of one level-1 folder orbit side by side; else the scattered seats
    const treeOf = (g) => list[g.primary]?.tree;
    const grouped = gs.some((g) => treeOf(g)?.chain?.length);
    const kept = gs.slice(0, grouped ? MAX_GROUPED : MAX_HIVES);
    const stars = kept.map((g) => g.members.reduce((s, i) => s + (list[i].beads || 0), 0));
    const groupKey = (g) => { const t = treeOf(g); return t?.own ? `own:${g.key}` : t?.group?.key ?? g.key; };
    let seats;
    if (grouped) {
      const L = groupedHiveSeats(kept.map((g, k) => ({ group: groupKey(g), r: stars[k] > 0 ? hiveRadius(stars[k]) : EMPTY_HIVE_R })));
      seats = L.seats;
      // group names for groups of 2+ hives (a lone project is named by its own label)
      swarmGroups = L.groups.filter((G) => G.members.length > 1).map((G) => {
        const t = treeOf(kept[G.members[0]]);
        return { ...G, name: t?.group?.label ?? '', path: t?.group?.path || t?.group?.label || '', anchor: groupAnchor(G) };
      });
    } else { seats = hiveSeats(stars.map((n) => Math.max(1, n))); swarmGroups = []; }
    ensureGroupLabels();
    hives = kept.map((g, k) => {
      const empty = !(stars[k] > 0);
      return { ...g, k, stars: stars[k], ...seats[k], empty, missing: g.members.every((i) => list[i].missing), hue: g.scratch || empty ? SCRATCH_HUE : HUES[Math.floor(strHash(grouped ? groupKey(g) : g.key) * HUES.length)] };
    });
    partHive = new Map();
    list.forEach((p, i) => { if (of[i].group < hives.length) partHive.set(p.part, of[i].group); });
    live.length = 0;
    ensureLabels(hives.length);
    hives.forEach((h, k) => { if (labels[k]) {
      labels[k].name.textContent = h.label;
      labels[k].count.textContent = h.countText = (h.empty ? 'no memories' : `${h.count} ${h.count === 1 ? 'memory' : 'memories'}`) + (h.missing ? ' · folder gone' : '');
      labels[k].el.style.color = h.hue; labels[k].el.classList.toggle('mc-empty', h.empty); labels[k].el.classList.toggle('mc-missing', !!h.missing);
    } });
    return list.map((p, i) => { const o = of[i], hk = Math.min(o.group, hives.length - 1); return { index: i, group: hk, sub: o.sub, subs: o.subs, primary: hives[hk]?.primary === i }; });
  }
  const HV = (run) => hives[run?.group] || null;
  const queenOff = (h, run, slot) => queenOffset(starIndex(slot, run.sub, run.subs) % Math.max(1, h.stars), Math.max(1, h.stars), h.r);
  const hivePos = (h, out = new THREE.Vector3()) => { const p = orbitY(h, orb); return out.set(p.x, p.y, p.z); };
  function beadPosition(run, slot, out) {
    const h = HV(run); if (!h) return out.set(BRAIN_HUB.x, BRAIN_HUB.y, BRAIN_HUB.z);
    const o = queenOff(h, run, slot), p = orbitY({ x: h.x + o.x, y: h.y + o.y, z: h.z + o.z }, orb);
    return out.set(p.x, p.y, p.z);
  }
  const projectNode = (run, out = new THREE.Vector3()) => { const h = HV(run); return h ? hivePos(h, out) : out.set(BRAIN_HUB.x, BRAIN_HUB.y, BRAIN_HUB.z); };
  /** Path of a pulse: from the hub along the arc of the streams to the hive. */
  function projectPath(run) {
    const h = HV(run), Hb = V3(BRAIN_HUB); if (!h) return [Hb, Hb.clone().add(new THREE.Vector3(0, 10, 0))];
    const b = orbitY(h, orb), pts = [];
    for (let k = 0; k <= 10; k++) pts.push(V3(streamPoint(BRAIN_HUB, b, k / 10)));
    return pts;
  }
  function pickPoints(anchor, run) {
    const h = HV(run); if (!h || !run.primary) return [];
    return [[0, 0, 0], [h.r, 0, 0], [-h.r, 0, 0], [0, h.r, 0], [0, -h.r, 0], [0, 0, h.r], [0, 0, -h.r]].map(([x, y, z]) => follow(h, { x, y, z }));
  }
  const labelAnchor = (anchor, run) => { const h = HV(run); return h ? follow(h, { x: 0, y: h.r + 6, z: 0 }) : V3(BRAIN_HUB); };
  const projectRadius = (run) => { const h = HV(run); return h ? h.r * 1.35 : 14; };   // tool scan ring (overview.js)
  const projectInfo = (run) => { const h = HV(run); return h ? { label: h.label, count: h.count } : null; };
  const focus = (run) => {
    const h = HV(run); if (!h) return null;
    const c = hivePos(h), d = new THREE.Vector3(c.x - C.x, 0, c.z - C.z).normalize();
    return { c: { x: c.x, y: c.y, z: c.z }, halfH: h.r * 2.6 + 24, halfW: h.r * 2.6 + 24, dir: { x: d.x * 0.9, y: 0.3, z: d.z * 0.9 } };
  };
  const frame = () => ({ c: { x: C.x, y: C.y - 20, z: C.z }, halfH: SWARM.shell * SWARM.squashY + 70, halfW: SWARM.shell + 40 });
  // session flocks: a leader light (drawn by overview.js) and its flock next to the hive
  const flockOf = new Map(), flockSeen = new Float32Array(NF), flockAlive = new Float32Array(NF);
  function sessionSeat(run, id, t, out) {
    const h = HV(run); if (!h) return false;
    const a = strHash(id) * Math.PI * 2 + t * 0.35, r = h.r + 16;
    const p = orbitY({ x: h.x + Math.cos(a) * r, y: h.y + Math.sin(t * 0.5 + a) * 7 + 4, z: h.z + Math.sin(a) * r }, orb);
    out.set(p.x, p.y, p.z);
    let f = flockOf.get(id);
    if (f == null) { for (let k = 0; k < NF; k++) if (![...flockOf.values()].includes(k)) { f = k; break; } if (f != null) flockOf.set(id, f); }
    if (f != null) { flockSeen[f] = now; const F = HU.uF.value[f]; F.x = p.x; F.y = p.y; F.z = p.z; }
    return true;
  }

  /** Draws the hives: swirl particles, core, queen motes (memories), ring. list: [{ run, beads }]. */
  let queenIds = new Map();
  function setStars(list) {
    if (deco) { deco.dispose(); deco = null; }
    const R = rng(8191), { L, P } = hiveBufs();
    queenIds = new Map();
    let qid = 0;
    for (const e of list) {
      const h = HV(e.run); if (!h) continue;
      // a crowded hive: the soft glows of its queens overlap, so each is dimmer (their sum grows like sqrt(n))
      const halo = Math.min(1, Math.sqrt(QUEEN_CROWD / Math.max(1, h.stars)));
      for (const b of e.beads) {
        const o = queenOff(h, e.run, b.slot), c = [b.base.r, b.base.g, b.base.b], id = qid++;
        queenIds.set(`${e.run.group}:${e.run.sub}:${b.slot}`, id);
        P.vertex({ position: [h.x, h.y, h.z], aC: c.map((x) => x * 0.22 * halo), aO: [o.x, o.y, o.z], aK: [h.k, 1, R(), 0], aZ: [16, id] });
        P.vertex({ position: [h.x, h.y, h.z], aC: c.map((x) => x * 0.5 + 0.12), aO: [o.x, o.y, o.z], aK: [h.k, 1, R(), 0], aZ: [5, id] });
      }
    }
    for (const h of hives) {
      const hc = [h.x, h.y, h.z];
      // swirl: a shell of particles turning around the hive's axis, denser for bigger hives
      const n = h.empty ? (lite ? 40 : 120) : Math.min(lite ? 420 : 1500, (lite ? 90 : 300) + h.stars * (lite ? 10 : 36));
      // a project without memories: a small pale hive, no queen motes; a dense hive: dimmer motes, so a big hive
      // (Dev's own, in front of the swarm) does not pile up into a white blob over the swarm's centre
      const dim = (h.empty ? 0.55 : 1) * Math.min(1, Math.sqrt((lite ? 90 : HIVE_CROWD) / n));
      for (let i = 0; i < n; i++) {
        let d; for (;;) { d = [R() * 2 - 1, R() * 2 - 1, R() * 2 - 1]; const l = Math.hypot(...d); if (l <= 1 && l > 0.1) { d = d.map((x) => x / l); break; } }
        const rr = h.r * (R() < 0.6 ? 0.85 + R() * 0.35 : 0.3 + R() * 0.55), o = [d[0] * rr, d[1] * rr * 0.7, d[2] * rr];
        const hue = h.empty || R() < 0.55 ? h.hue : PALETTE[(R() * 3) | 0][0], c = rgb(hue, (0.11 + R() * 0.1) * dim), s = R();
        L.vertex({ position: hc, aC: c, aO: o, aK: [h.k, 0, s, 0] }); L.vertex({ position: hc, aC: c, aO: o, aK: [h.k, 0, s, 1] });
        if (i % 4 === 0) P.vertex({ position: hc, aC: c.map((x) => x * 1.4), aO: o, aK: [h.k, 0, s, 0], aZ: [1.8 + R() * 1.6, -1] });
      }
      // core and a thin equator ring
      P.vertex({ position: hc, aC: rgb(h.hue, 0.1), aO: [0, 0, 0], aK: [h.k, 2, R(), 0], aZ: [h.r * 2.2, -1] });
      let prev = null;
      for (let a = 0; a <= 72; a++) {
        const t = a / 72 * Math.PI * 2, p = [Math.cos(t) * h.r * 1.35, Math.sin(t * 2) * 0.8, Math.sin(t) * h.r * 1.35];
        if (prev && a % 3) { L.vertex({ position: hc, aC: rgb(h.hue, 0.1), aO: prev, aK: [h.k, 2, 0, 0] }); L.vertex({ position: hc, aC: rgb(h.hue, 0.1), aO: p, aK: [h.k, 2, 0, 0] }); }
        prev = p;
      }
    }
    deco = bake(L, P, hLine, hPoint);
  }

  // ---------------------------------------------------------------- live state
  const hFlash = new Float32Array(NH);
  function flash(part, color, amount = 1) { const k = partHive.get(part); if (k == null) return; hFlash[k] = Math.max(hFlash[k], amount); if (color) HU.uHCol.value.copy(color); }
  let hovered = -1;
  function hover(list) {
    for (let k = 0; k < NH; k++) HU.uH.value[k].z = 0;
    hovered = -1;
    for (const p of list || []) { const k = partHive.get(p); if (k != null) { HU.uH.value[k].z = 0.8; hovered = k; } }
  }
  let qK = 0;
  /** A recall / write reached a memory: its queen mote flares. */
  function memHit(run, slot, color) {
    const id = queenIds.get(`${run?.group}:${run?.sub}:${slot}`); if (id == null) return;
    const q = HU.uQ.value[qK]; q.x = id; q.y = 1; HU.uQCol.value[qK].copy(color || col.set('#ffffff')); qK = (qK + 1) % NQ;
  }
  // streams: a slot flies to a target that follows the orbit
  const sTarget = Array.from({ length: NS }, () => null);
  let sK = 0;
  function stream(target, color, travel) {
    const i = sK; sK = (sK + 1) % NS;
    sTarget[i] = { ...target, t0: now, travel: Math.max(0.5, travel * 0.92) };
    SU.uST.value[i] = sTarget[i].travel; SU.uSCol.value[i].copy(color).lerp(col.set('#ffffff'), 0.25);
    placeStream(i);
  }
  function placeStream(i) {
    const s = sTarget[i], v = SU.uS.value[i];
    if (!s) { v.w = -1; return; }
    if (s.slot != null) beadPosition(s.run, s.slot, tmp); else projectNode(s.run, tmp);
    v.set(tmp.x, tmp.y, tmp.z, s.t0);
  }
  /** A memory event leaves the brain (overview.js memPulse): a stream flies to its queen mote. */
  function memStart(run, slot, color, kind, travel) { if (HV(run)) stream({ run, slot }, color, travel); }
  /** Claude reads / writes in a project: a stream flies to its hive (think / exec stay in the swarm: brain.lobe). */
  function workStart(run, kind, color, travel) { if (HV(run) && STREAM_KINDS.has(kind)) stream({ run, slot: null }, color, travel); }
  /** The pulse reached the hive: it lights up in the colour of the action. */
  function workOn(run, kind, color) { const h = HV(run); if (!h) return; hFlash[h.k] = Math.max(hFlash[h.k], 0.8); if (color) HU.uHCol.value.copy(color); }
  function setContext(state, compacted) {
    ctxState = state; targetFill = state ? state.fill : 0;
    ctxTarget.set(LEVEL_COL[levelOf(targetFill)]);
    if (compacted) compT = 0;
  }
  let ctxEl = null, lastCtxText = '';
  if (withLabels) { ctxEl = document.createElement('div'); ctxEl.className = 'mc-lbl mc-ctx'; labelHost.appendChild(ctxEl); }
  const right = new THREE.Vector3();
  const project = (p) => { tmp.set(p.x, p.y, p.z).project(camera); return tmp.z > 1 ? null : tmp; };
  function placeLabels() {
    if (!withLabels) return;
    const { W, Hh } = viewport ? { W: viewport().W, Hh: viewport().H } : { W: 1, Hh: 1 }, cam = camera.position;
    const camD = tmp.set(C.x, C.y, C.z).distanceTo(cam);
    const rects = [], order = hives.map((h) => { const p = hivePos(h); return { h, p, d: p.distanceTo(cam) }; }).sort((a, b) => (a.h.empty - b.h.empty) || a.d - b.d);   // projects with memories first
    swarmGroups.forEach((G, i) => {                              // folder group names first: faint, above their hives
      const L = groupLabels[i]; if (!L) return;
      const a = orbitY(G.anchor, orb), d = Math.hypot(a.x - cam.x, a.y - cam.y, a.z - cam.z), s = project(a);
      if (!s || d > camD + SWARM.shell * 0.35 || swarmBus.contract > 0.05) { L.el.style.display = 'none'; return; }   // the far side: hidden
      const fs = Math.max(8, Math.min(11, 10 * 760 / d)), x = (s.x + 1) / 2 * W, y = (1 - s.y) / 2 * Hh, w = G.name.length * fs * 0.85 + 8;
      const r = { x0: x - w / 2, x1: x + w / 2, y0: y - fs, y1: y + fs };
      if (rects.some((o) => o.x0 < r.x1 && r.x0 < o.x1 && o.y0 < r.y1 && r.y0 < o.y1)) { L.el.style.display = 'none'; return; }
      rects.push(r);
      L.el.style.display = 'block'; L.el.style.left = x + 'px'; L.el.style.top = y + 'px'; L.el.style.transform = 'translate(-50%,-50%)'; L.el.style.fontSize = fs.toFixed(1) + 'px';
    });
    for (const { h, p, d } of order) {
      const L = labels[h.k]; if (!L) continue;
      if (!nameShown({ empty: h.empty, hovered: h.k === hovered, worked: hFlash[h.k] > 0.05, d, dCentre: camD })) { L.el.style.display = 'none'; continue; }
      const s = project({ x: p.x, y: p.y + h.r + 8, z: p.z });
      if (!s) { L.el.style.display = 'none'; continue; }
      const x = (s.x + 1) / 2 * W, y = (1 - s.y) / 2 * Hh;
      const fs = Math.max(9, Math.min(13, 12 * 760 / d)) * (h.empty ? 0.8 : 1);
      let op = Math.max(0.25, Math.min(1, (1500 - d) / 700)) * (h.empty ? 0.6 : 1);   // projects without memories: quieter
      const w = Math.max(h.label.length, (h.countText?.length ?? 0) * 0.8) * fs * 0.62 + 10, r = { x0: x - w / 2, x1: x + w / 2, y0: y - fs * 2.6, y1: y };
      // behind the swarm: hidden while the line of sight to the hive crosses the swarm's volume, back once it comes round
      if (d > camD - h.r) {
        const ax = p.x - cam.x, ay = p.y - cam.y, az = p.z - cam.z, t = ((C.x - cam.x) * ax + (C.y - cam.y) * ay + (C.z - cam.z) * az) / (d * d);
        const vx = cam.x + ax * t - C.x, vy = cam.y + ay * t - C.y, vz = cam.z + az * t - C.z, l = Math.hypot(vx, vy, vz);
        if (t > 0 && t < 1 && (l < 1 || l < brainSurface(vx / l, vy / l, vz / l) * 0.95)) op = 0;
      }
      if (op > 0) { if (rects.some((o) => o.x0 < r.x1 && r.x0 < o.x1 && o.y0 < r.y1 && r.y0 < o.y1)) op = 0; else rects.push(r); }   // covered: on hover only
      if (h.k === hovered) op = 1;
      op *= 1 - swarmBus.contract;
      L.el.style.display = 'block'; L.el.style.left = x + 'px'; L.el.style.top = y + 'px';
      L.el.style.transform = 'translate(-50%,-100%)'; L.el.style.textAlign = 'center'; L.el.style.transition = 'opacity .35s';
      L.el.style.fontSize = fs.toFixed(1) + 'px'; L.el.style.opacity = op.toFixed(2);
    }
    if (ctxEl) {
      right.setFromMatrixColumn(camera.matrixWorld, 0);
      const o = -(RING.r + 12), s = project({ x: C.x + right.x * o, y: RING.y, z: C.z + right.z * o });
      if (!s) ctxEl.style.display = 'none';
      else {
        ctxEl.style.display = 'block'; ctxEl.style.left = ((s.x + 1) / 2 * W) + 'px'; ctxEl.style.top = ((1 - s.y) / 2 * Hh) + 'px';
        const text = contextText(ctxState, shownFill) + (ctxState && compT >= 0 ? ' · COMPACTED' : '');
        if (text !== lastCtxText) { ctxEl.textContent = text; lastCtxText = text; }
        ctxEl.style.color = '#' + ctxCol.getHexString(); ctxEl.style.transform = 'translate(-100%,-50%)';
      }
    }
  }

  function update(dt, t, activity) {
    const act = Math.min(1, activity);
    now = t; SU.uTime.value = t;
    orb += dt * SWARM.orbit * (1 + act * 0.6); HU.uOrb.value = orb;
    for (const e of live) placeLive(e);
    let busy = false;
    for (let k = 0; k < NH; k++) { if (hFlash[k] > 0) { hFlash[k] = Math.max(0, hFlash[k] - dt * 0.8); busy = true; } HU.uH.value[k].y = hFlash[k]; }
    for (const q of HU.uQ.value) if (q.y > 0) { q.y = Math.max(0, q.y - dt * 0.5); busy = true; }
    for (let i = 0; i < NS; i++) {
      const s = sTarget[i]; if (!s) continue;
      if (t - s.t0 > s.travel * (1 + SWARM.backK) + SWARM.hold + 0.6) { sTarget[i] = null; placeStream(i); continue; }
      placeStream(i); busy = true;
    }
    for (let f = 0; f < NF; f++) {
      const seen = flockSeen[f] > 0 && t - flockSeen[f] < 0.6;
      flockAlive[f] += ((seen ? 1 : 0) - flockAlive[f]) * (1 - Math.exp(-dt * 2));
      if (!seen && flockAlive[f] < 0.01) { flockAlive[f] = 0; for (const [id, k] of flockOf) if (k === f) flockOf.delete(id); }
      HU.uF.value[f].w = flockAlive[f];
    }
    const k = 1 - Math.exp(-dt * (targetFill < shownFill ? 2.2 : 3.5));
    if (Math.abs(targetFill - shownFill) > 1e-4) { shownFill += (targetFill - shownFill) * k; busy = true; } else shownFill = targetFill;
    ringU.uFill.value = shownFill; ctxCol.lerp(ctxTarget, k); ringU.uCol.value.copy(ctxCol);
    swarmBus.fill = shownFill; SU.uFill.value = shownFill; SU.uDense.value = swarmDensity(shownFill);
    let cc = { contract: 0, bloom: 0 };
    if (compT >= 0) {
      compT += dt; busy = true; cc = compactCurve(compT);
      shocks.forEach((o, i) => { const s = Math.max(0, compT - 1.05 - i * 0.18) / 1.6; o.visible = s > 0 && s < 1; o.scale.setScalar(20 + s * 420); o.material.opacity = (1 - s) * 0.55; o.material.color.copy(ctxCol).lerp(col.set('#ffffff'), 0.6); });
      ringU.uShock.value = cc.bloom;
      if (compT > SWARM.compactLen) { compT = -1; for (const o of shocks) o.visible = false; ringU.uShock.value = 0; }
    }
    swarmBus.contract = cc.contract; swarmBus.bloom = cc.bloom; SU.uContract.value = cc.contract; SU.uBloom.value = cc.bloom;
    halo.visible = haloFlash > 0.01;
    haloFlash = Math.max(0, haloFlash - dt * 0.8);
    halo.scale.setScalar(HALO_SCALE * (0.75 + haloFlash * 0.6)); halo.material.opacity = haloFlash * 0.3;
    halo.material.color.copy(haloBase).lerp(haloCol, haloFlash);
    placeLabels();
    return busy || haloFlash > 0;
  }
  function setViewport(heightPx) { SU.uScale.value = Math.max(1, heightPx) / 2; }
  function dispose() {
    if (deco) deco.dispose();
    streams.dispose(); statics.dispose(); ring.geo.dispose(); shockGeo.dispose();
    for (const m of mats) m.dispose();
    for (const L of labels) L.el.remove(); labels.length = 0;
    for (const L of groupLabels) L.el.remove(); groupLabels.length = 0;
    if (ctxEl) ctxEl.remove();
    swarmBus.fill = 0; swarmBus.contract = 0; swarmBus.bloom = 0;
  }
  return {
    object3d: root, cosmos: true, beadShape: 0, beadScale: lite ? 0.8 : 0.75, beadsMove: true, nodeScale: 0.6, beamK: 0.45,
    hop() {}, setMascot() {}, build() { return false; }, setParts() {}, flash, hover, hippoPart: () => -1, flashHalo,
    projectRuns, beadPosition, beadPath: () => [], projectNode, projectPath, pickPoints, labelAnchor, projectInfo, projectRadius, focus, frame, sessionSeat,
    setStars, setContext, memHit, memStart, workStart, workOn, update, setViewport, dispose,
    get constellationCount() { return hives.length; },
    get vertexCount() { return streams.count + statics.count + ring.count + (deco ? deco.count : 0); },
  };
}
