// Body shared by the three physics styles (no spine): the projects around the core, each with its memories, their
// names, the live sessions next to them and the context ring. What differs per look comes from `look`:
//   seats(n)          where the projects are (physics-layout.js)
//   draw(api)         the look's own drawing of the projects (orbits and trails, plain orbits, vibrating strings)
//   memory(...)       where a memory sits (default: a small cluster around its project)
//   ring, frame, core, satR, sectors
// Same contract as body.js, plus the optional hooks overview.js looks for (projectRuns, projectPath, focus...).
import { countLine } from './label-words.js';
import { BRAIN_C } from './brain-layout.js';
import { constellationGroups, starIndex, nameShown } from './cosmos-layout.js';
import { seatAt, seatOrder, projectSize, clusterOffset, compactCurve, hash01, leapOf, COMPACT_S, TAU } from './physics-layout.js';
import { cloud, pxOf, linear, curve, repeat, disposeTree, MAX_SEATS, SEAT_GLSL } from './physics-kit.js';
import { levelOf, contextText } from './context-meter.js';

const LEVEL_COL = { ok: '#7fd8ff', warm: '#ffd08a', full: '#ff8a7a' };
const SCRATCH_HUE = '#8f9bb0';
const C = BRAIN_C;

export function createPhysicsBody(THREE, look, { U, glowMap, lite = false, camera = null, labelHost = null, viewport = null, words } = {}) {
  const root = new THREE.Group(), core = new THREE.Group(); root.add(core); core.position.set(C.x, C.y, C.z);
  const lin = linear(THREE), col = new THREE.Color(), tmp = new THREE.Vector3(), at = {};
  const mats = [], geos = [];
  let orb = 0, shrink = 1, clock = 0;
  const lit = new Float32Array(MAX_SEATS), leap = U.uLeap.value = look.leap || 0;   // light of each project at work

  // ---------------------------------------------------------------- projects
  let items = [], partItem = new Map(), sectors = [], deco = null;
  const labels = [], sectorLabels = [], follows = [];
  const withLabels = !lite && !!labelHost && !!camera;
  const makeLabel = (cls) => { const el = document.createElement('div'); el.className = 'mc-lbl ' + cls; el.style.display = 'none'; labelHost.appendChild(el); return el; };
  function fitLabels() {
    if (!withLabels) return;
    while (labels.length < items.length) { const el = makeLabel('mc-const'), name = document.createElement('b'), count = document.createElement('i'); el.append(name, count); labels.push({ el, name, count }); }
    while (labels.length > items.length) labels.pop().el.remove();
    while (sectorLabels.length < sectors.length) sectorLabels.push({ el: makeLabel('mc-branch') });
    while (sectorLabels.length > sectors.length) sectorLabels.pop().el.remove();
    items.forEach((h, k) => {
      const L = labels[k]; L.name.textContent = h.label; L.count.textContent = h.countText = countLine(h, words?.());
      L.el.style.color = h.hue; L.el.classList.toggle('mc-empty', h.empty); L.el.classList.toggle('mc-missing', !!h.missing);
    });
    sectors.forEach((S, i) => { sectorLabels[i].el.textContent = S.name; sectorLabels[i].el.title = S.path; });
  }
  const local = (h, out = at) => { seatAt(leap && lit[h.k] > 0 ? { ...h.seat, r: h.seat.r * leapOf(lit[h.k], leap) } : h.seat, orb, out); out.x *= shrink; out.y *= shrink; out.z *= shrink; return out; };
  const itemPos = (h, out = new THREE.Vector3()) => { const p = local(h); return out.set(p.x + C.x, p.y + C.y, p.z + C.z); };
  const follow = (h, dy) => { const v = new THREE.Vector3(); follows.push({ v, h, dy }); itemPos(h, v).y += dy; return v; };

  /** Places of the projects (overview.js: P.run). list: [{ slug, label, count, beads, part, tree, missing }]. */
  function projectRuns(list) {
    const { groups, of } = constellationGroups(list), kept = groups.slice(0, MAX_SEATS);
    const treeOf = (g) => list[g.primary]?.tree;
    const folderOf = (g) => { const t = treeOf(g); return t?.own ? `own:${g.key}` : t?.group?.key ?? `own:${g.key}`; };
    const keys = kept.map(folderOf), order = seatOrder(keys), seats = look.seats(kept.length), seatOf = new Array(kept.length);
    order.forEach((g, s) => { seatOf[g] = s; });
    items = kept.map((g, k) => {
      const stars = g.members.reduce((s, i) => s + (list[i].beads || 0), 0), empty = !(stars > 0), seat = seats[seatOf[k]];
      return { ...g, k, stars, empty, seat, size: projectSize(stars), folder: keys[k], missing: g.members.every((i) => list[i].missing),
        hue: g.scratch || empty ? SCRATCH_HUE : look.hue(seat, hash01(keys[k], 3)) };
    });
    // names of the folders that hold several projects, where each folder is one sector around the core
    sectors = [];
    if (look.sectors) {
      const by = new Map(); order.forEach((g) => { const l = by.get(keys[g]); if (l) l.push(g); else by.set(keys[g], [g]); });
      for (const [key, m] of by) {
        const t = treeOf(kept[m[0]]); if (m.length < 2 || key.startsWith('own:') || !t?.group?.label) continue;
        const ph = m.map((g) => items[g].seat.ph), mid = (Math.min(...ph) + Math.max(...ph)) / 2;
        sectors.push({ name: t.group.label, path: t.group.path || t.group.label, seat: { ...items[m[0]].seat, r: look.sectors.r, y: look.sectors.y, ph: mid } });
      }
    }
    partItem = new Map(); list.forEach((p, i) => { if (of[i].group < items.length) partItem.set(p.part, of[i].group); });
    follows.length = 0; fitLabels();
    return list.map((p, i) => { const o = of[i], g = Math.min(o.group, items.length - 1); return { index: i, group: g, sub: o.sub, subs: o.subs, primary: items[g]?.primary === i }; });
  }
  const IT = (run) => items[run?.group] || null;
  function beadPosition(run, slot, out) {
    const h = IT(run); if (!h) return out.set(C.x, C.y, C.z);
    const n = Math.max(1, h.stars), k = starIndex(slot, run.sub, run.subs) % n;
    const o = look.memory ? look.memory(h, k, n, clock, Math.min(1, lit[h.k])) : clusterOffset(k, n, h.size), p = local(h);
    return out.set(p.x + C.x + o.x * shrink, p.y + C.y + o.y * shrink, p.z + C.z + o.z * shrink);
  }
  const projectNode = (run, out = new THREE.Vector3()) => { const h = IT(run); return h ? itemPos(h, out) : out.set(C.x, C.y, C.z); };
  /** Path of a signal: from the centre, bowed upwards, to where the project will be when it arrives. */
  function projectPath(run) {
    const h = IT(run), a = new THREE.Vector3(C.x, C.y, C.z); if (!h) return [a, a.clone().setY(C.y + 10)];
    const p = seatAt(h.seat, orb + 0.8, {}), b = new THREE.Vector3(p.x + C.x, p.y + C.y, p.z + C.z);
    const m = a.clone().lerp(b, 0.5); m.y += look.arc ?? 26;
    return Array.from({ length: 11 }, (_, k) => { const f = k / 10, g = 1 - f; return new THREE.Vector3().addScaledVector(a, g * g).addScaledVector(m, 2 * f * g).addScaledVector(b, f * f); });
  }
  const pickPoints = (anchor, run) => { const h = IT(run); return h && run.primary ? [follow(h, 0)] : []; };
  const labelAnchor = (anchor, run) => { const h = IT(run); return h ? follow(h, h.size + 5) : new THREE.Vector3(C.x, C.y, C.z); };
  const projectRadius = (run) => { const h = IT(run); return h ? h.size * 1.3 : 12; };
  const projectInfo = (run) => { const h = IT(run); return h ? { label: h.label, count: h.count } : null; };
  function focus(run) {
    const h = IT(run); if (!h) return null;
    const c = itemPos(h), d = c.clone().sub(core.position).normalize(), half = h.size * 2.4 + 26;
    return { c: { x: c.x, y: c.y, z: c.z }, halfH: half, halfW: half, dir: { x: d.x * 0.9, y: d.y * 0.5 + 0.3, z: d.z * 0.9 } };
  }
  const frame = () => ({ c: { x: C.x, y: C.y + (look.frame.dy || 0), z: C.z }, halfH: look.frame.h, halfW: look.frame.w, elev: look.frame.elev });
  /** A live session: a light circling its project; without a known project, around the core. */
  function sessionSeat(run, id, t, out) {
    const h = IT(run), a = hash01(id, 21) * TAU + t * 0.5;
    if (!h) { out.set(C.x + Math.cos(a) * look.satR, C.y + Math.sin(a * 1.3) * 10, C.z + Math.sin(a) * look.satR); return true; }
    const p = local(h), r = h.size + 9;
    out.set(p.x + C.x + Math.cos(a) * r, p.y + C.y + Math.sin(a * 0.7) * 5, p.z + C.z + Math.sin(a) * r); return true;
  }

  /** Draws the projects. list: [{ run, beads }] (the memories themselves are drawn by overview.js). */
  function setStars() {
    if (deco) { core.remove(deco); disposeTree(deco); }
    deco = new THREE.Group(); core.add(deco);
    const pos = [], aA = [], aB = [], aS = [], aC = [], aZ = [], aI = [];
    const put = (h, c, z) => { pos.push(0, 0, 0); aA.push(...h.seat.a); aB.push(...h.seat.b); aS.push(h.seat.r, h.seat.w, h.seat.ph, h.seat.y); aC.push(...c); aZ.push(z); aI.push(h.k); };
    if (look.heads !== false) for (const h of items) put(h, lin(h.hue, h.empty ? 0.5 : 1.25), h.empty ? 4.6 : 5.5 + h.size * 0.55);
    if (pos.length) deco.add(cloud(THREE, U, 'points', { position: [3, pos], aA: [3, aA], aB: [3, aB], aS: [4, aS], aC: [3, aC], aZ: [1, aZ], aI: [1, aI] }, SEAT_GLSL + 'c=lit(aC,aI); z=aZ*(1.+1.3*litOf(aI));', { soft: 1.7 }));
    look.draw?.({ THREE, U, items, group: deco, lin, lite });
  }

  // ---------------------------------------------------------------- context ring, compaction, CLAUDE.md halo
  const ringU = { uRing: { value: 0 } }, ringCol = new THREE.Color(LEVEL_COL.ok), ringTarget = new THREE.Color(LEVEL_COL.ok);
  {
    const R = look.ring, n = 144, P = (u, r) => [Math.sin(u * TAU) * r, R.y, Math.cos(u * TAU) * r], pos = [], u = [];
    for (let i = 0; i < n; i++) for (const r of [R.r, R.r + 4]) for (const k of [i + 0.18, i + 0.82]) { pos.push(...P(k / n, r)); u.push((i + 0.5) / n); }
    for (let i = 0; i < n; i++) for (const r of [R.r, R.r + 4]) { pos.push(...P((i + (r > R.r ? 0.82 : 0.18)) / n, R.r), ...P((i + (r > R.r ? 0.82 : 0.18)) / n, R.r + 4)); u.push((i + 0.5) / n, (i + 0.5) / n); }
    const o = cloud(THREE, U, 'lines', { position: [3, pos], aU: [1, u] }, 'float on=step(aU,uRing), e=exp(-pow((uRing-aU)*50.,2.))*step(.001,uRing); c=mix(vec3(.05,.07,.12),uRingCol*.55,on)+uRingCol*e*.9;', { uniforms: ringU });
    o.material.uniforms.uRingCol = { value: ringCol }; o.material.vertexShader = 'uniform vec3 uRingCol;\n' + o.material.vertexShader;
    core.add(o);
  }
  const shockGeo = new THREE.BufferGeometry().setFromPoints(Array.from({ length: 161 }, (_, k) => new THREE.Vector3(Math.sin(k / 160 * TAU), 0, Math.cos(k / 160 * TAU)))); geos.push(shockGeo);
  const shocks = [0, 1, 2].map((i) => {
    const m = new THREE.LineBasicMaterial({ transparent: true, opacity: 0, blending: THREE.AdditiveBlending, depthWrite: false }); mats.push(m);
    const o = new THREE.Line(shockGeo, m); o.rotation.set([0, 0.5, -0.4][i], 0, [0, 0.3, -0.6][i]); o.visible = false; o.frustumCulled = false; core.add(o); return o;
  });
  let compT = -1, shown = 0, target = 0, ctx = null;
  const halo = new THREE.Sprite(new THREE.SpriteMaterial({ map: glowMap, transparent: true, opacity: 0, blending: THREE.AdditiveBlending, depthWrite: false })); mats.push(halo.material);
  halo.visible = false; core.add(halo);
  let haloK = 0;
  function flashHalo(color) { haloK = 1; halo.material.color.copy(color || col.set('#ffd99a')); }
  function setContext(state, compacted) { ctx = state; target = state ? state.fill : 0; ringTarget.set(LEVEL_COL[levelOf(target)]); if (compacted) compT = 0; }

  // ---------------------------------------------------------------- live state
  const light = (k, amount, color) => { if (k == null || k < 0) return; lit[k] = Math.max(lit[k], amount); if (color) U.uLitCol.value.copy(color); };
  const flash = (part, color, amount = 1) => light(partItem.get(part), amount, color);
  let hovered = -1;
  function hover(parts) { hovered = -1; for (const p of parts || []) { const k = partItem.get(p); if (k != null) hovered = k; } U.uHover.value = hovered; }
  const workOn = (run, kind, color) => light(IT(run)?.k, 0.9, color);
  const memHit = (run, slot, color) => light(IT(run)?.k, 1, color);

  // ---------------------------------------------------------------- names on screen
  const ctxEl = withLabels ? makeLabel('mc-ctx') : null, right = new THREE.Vector3(), cam = new THREE.Vector3();
  let ctxText = '', ctxW = 120;
  const hits = (rects, r) => rects.some((o) => o.x0 < r.x1 && r.x0 < o.x1 && o.y0 < r.y1 && r.y0 < o.y1);
  function placeLabels() {
    if (!withLabels) return;
    const { W, H } = viewport ? viewport() : { W: 1, H: 1 }; cam.copy(camera.position);
    const camD = cam.distanceTo(core.position), rects = [];
    const project = (x, y, z) => { tmp.set(x, y, z).project(camera); return tmp.z > 1 ? null : { x: (tmp.x + 1) / 2 * W, y: (1 - tmp.y) / 2 * H }; };
    // is the line of sight to p cut by the core?
    const behind = (p, d) => {
      if (d < camD) return false;
      const ax = p.x - cam.x, ay = p.y - cam.y, az = p.z - cam.z, t = ((C.x - cam.x) * ax + (C.y - cam.y) * ay + (C.z - cam.z) * az) / (d * d);
      return Math.hypot(cam.x + ax * t - C.x, (cam.y + ay * t - C.y) * (look.core.flat || 1), cam.z + az * t - C.z) < look.core.r;
    };
    sectors.forEach((S, i) => {
      const el = sectorLabels[i].el, a = seatAt(S.seat, orb, {}), p = { x: a.x + C.x, y: a.y + C.y, z: a.z + C.z }, d = Math.hypot(p.x - cam.x, p.y - cam.y, p.z - cam.z), s = project(p.x, p.y, p.z);
      const fs = Math.max(8, Math.min(11, 10 * 700 / d)), w = S.name.length * fs * 0.85 + 8, r = s && { x0: s.x - w / 2, x1: s.x + w / 2, y0: s.y - fs, y1: s.y + fs };
      if (!s || d > camD + 90 || shrink < 0.95 || hits(rects, r)) { el.style.display = 'none'; return; }
      rects.push(r); el.style.display = 'block'; el.style.left = s.x + 'px'; el.style.top = s.y + 'px'; el.style.transform = 'translate(-50%,-50%)'; el.style.fontSize = fs.toFixed(1) + 'px';
    });
    const order = items.map((h) => { const p = itemPos(h); return { h, p, d: p.distanceTo(cam) }; }).sort((a, b) => (b.h.k === hovered) - (a.h.k === hovered) || a.h.empty - b.h.empty || a.d - b.d);
    for (const { h, p, d } of order) {
      const L = labels[h.k]; if (!L) continue;
      const s = nameShown({ empty: h.empty, hovered: h.k === hovered, worked: lit[h.k] > 0.05, d, dCentre: camD }) ? project(p.x, p.y + h.size + 5, p.z) : null;
      if (!s) { L.el.style.display = 'none'; continue; }
      const fs = Math.max(9, Math.min(13, 12 * 640 / d)) * (h.empty ? 0.8 : 1), w = Math.max(h.label.length, (h.countText?.length ?? 0) * 0.8) * fs * 0.62 + 10;
      const r = { x0: s.x - w / 2, x1: s.x + w / 2, y0: s.y - fs * 2.6, y1: s.y };
      let op = Math.max(0.3, Math.min(1, 1 - (d - camD) / 420)) * (h.empty ? 0.6 : 1);
      if (h.k === hovered) op = 1; else if (behind(p, d) || hits(rects, r)) op = 0;
      if (op > 0) rects.push(r);
      const st = L.el.style; st.display = 'block'; st.left = s.x + 'px'; st.top = s.y + 'px'; st.transform = 'translate(-50%,-100%)'; st.textAlign = 'center'; st.transition = 'opacity .35s';
      st.fontSize = fs.toFixed(1) + 'px'; st.opacity = (op * (shrink < 0.95 ? 0 : 1)).toFixed(2);
    }
    right.setFromMatrixColumn(camera.matrixWorld, 0); right.y = 0; right.normalize();
    const o = -(look.ring.r + 12), s = project(C.x + right.x * o, C.y + look.ring.y, C.z + right.z * o);
    if (!s) { ctxEl.style.display = 'none'; return; }
    ctxEl.style.display = 'block'; ctxEl.style.top = s.y + 'px'; ctxEl.style.transform = 'translate(-100%,-50%)'; ctxEl.style.color = '#' + ringCol.getHexString();
    const text = contextText(ctx, shown) + (ctx && compT >= 0 ? ' · COMPACTED' : '');
    if (text !== ctxText) { ctxEl.textContent = text; ctxText = text; ctxW = ctxEl.offsetWidth; }
    ctxEl.style.left = Math.max(ctxW + 8, s.x) + 'px';            // never cut by the edge of a narrow view
  }

  function update(dt, t, activity) {
    clock = t; orb += dt * (1 + Math.min(1, activity) * 0.6); U.uOrb.value = orb;
    let busy = false;
    for (let k = 0; k < items.length; k++) if (lit[k] > 0) { lit[k] = Math.max(0, lit[k] - dt * 0.45); busy = true; }
    for (let k = 0; k < MAX_SEATS; k += 4) U.uLit.value[k / 4].set(lit[k], lit[k + 1], lit[k + 2], lit[k + 3]);
    const f = 1 - Math.exp(-dt * (target < shown ? 2.2 : 3.5));
    if (Math.abs(target - shown) > 1e-4) { shown += (target - shown) * f; busy = true; } else shown = target;
    ringCol.lerp(ringTarget, f); ringU.uRing.value = shown; U.uFill.value = shown;
    let cc = { contract: 0, bloom: 0 };
    if (compT >= 0) {
      compT += dt; busy = true; cc = compactCurve(compT);
      shocks.forEach((o, i) => { const s = Math.max(0, compT - 1.05 - i * 0.18) / 1.6; o.visible = s > 0 && s < 1; o.scale.setScalar(20 + s * 380); o.material.opacity = Math.max(0, 1 - s) * 0.5; o.material.color.copy(ringCol); });
      if (compT > COMPACT_S) { compT = -1; for (const o of shocks) o.visible = false; }
    }
    U.uContract.value = cc.contract; U.uBloom.value = cc.bloom; shrink = 1 - 0.96 * cc.contract;
    for (const e of follows) itemPos(e.h, e.v).y += e.dy;
    haloK = Math.max(0, haloK - dt * 0.8); halo.visible = haloK > 0.01; halo.scale.setScalar(70 + haloK * 60); halo.material.opacity = haloK * 0.3;
    placeLabels();
    return busy || haloK > 0;
  }
  const none = () => {};
  function dispose() {
    disposeTree(root); for (const g of geos) g.dispose(); for (const m of mats) m.dispose();
    for (const L of [...labels, ...sectorLabels]) L.el.remove(); ctxEl?.remove(); labels.length = sectorLabels.length = 0;
  }
  return {
    object3d: root, cosmos: true, beadScale: (lite ? 0.7 : 0.62) * (look.beadK || 1), beadsMove: true, nodeScale: 0, beamK: 0.7,
    hop: none, setMascot: none, build: () => false, setParts: none, flash, hover, hippoPart: () => -1, flashHalo,
    projectRuns, beadPosition, beadPath: () => [], projectNode, projectPath, pickPoints, labelAnchor, projectInfo, projectRadius, focus, frame, sessionSeat,
    setStars, setContext, memHit, workOn, update, setViewport: (h) => { U.uPx.value = pxOf(h); }, dispose,
    get constellationCount() { return items.length; },
    get vertexCount() { let n = 0; root.traverse((o) => { n += o.geometry?.attributes?.position?.count || 0; }); return n; },
  };
}
