// "Swarm" style head: Claude as a distributed intelligence, no organ but a swarm of particles that holds the shape of
// a brain. Each particle drifts in a smooth flow field (neighbours move together, like a flock) and turns in its own
// small eddy; it is drawn as a streak along its motion, a share of them with a soft head. At rest the swarm only
// breathes and drifts. Activity (swarm-mat.js):
// - think / exec / read / write: the matching region of the swarm (circuit-layout.js lobes) densifies and brightens;
// - the context fill (swarmBus, written by swarm-body.js) adds particles and light, compaction pulls the whole swarm
//   to a point and lets it bloom back;
// - flashHub / mood: the swarm takes on the colour of what happens.
// The streams that fly to the hives, the hives and the context ring are in swarm-body.js.
//
//   const B = createSwarmBrain(THREE, { glowMap, withDust, lite });  scene.add(B.object3d);
//   const E = createSwarmEyes(THREE, { hub, lite });                 // two sensor vortices at the front
import { BRAIN_C, BRAIN_HUB } from './brain-layout.js';
import { rng, surfaceGrid, lobeOfDir, lobeOfKind } from './circuit-layout.js';
import { swarmHomes } from './swarm-layout.js';
import { swarmUniforms, swarmLineMaterial, swarmPointMaterial, swarmBus, swarmDensity } from './swarm-mat.js';
import { attrBuffers } from './helix-mat.js';
import { releaseAfterUpload } from './body.js';
import { EYE_X, EYE_Y, EYE_Z } from './eyes.js';

const PALETTE = [['#f4f1ff', 0.42], ['#9fe6ff', 0.3], ['#c3a8ff', 0.22], ['#ffd99a', 0.06]];   // pearl, cyan, lilac, gold
const IDLE_MOOD = '#bfe9ff';

export function createSwarmBrain(THREE, { glowMap, withDust = true, lite = false }) {
  const root = new THREE.Group();
  const geos = [], mats = [];
  const R = rng(424242);
  const radiusAt = surfaceGrid(lite ? 64 : 112, lite ? 32 : 56);
  const C = BRAIN_C;
  const col = new THREE.Color();
  const rgb = (hex, k) => { col.set(hex).multiplyScalar(k); return [col.r, col.g, col.b]; };
  const pick = () => { let x = R(); for (const [h, w] of PALETTE) { if ((x -= w) <= 0) return h; } return PALETTE[0][0]; };
  const U = swarmUniforms(THREE);
  const lineMat = swarmLineMaterial(THREE, U), pointMat = swarmPointMaterial(THREE, U);
  mats.push(lineMat, pointMat);
  const L = attrBuffers({ position: 3, aC: 3, aP: 4 }), P = attrBuffers({ position: 3, aC: 3, aP: 4, aZ: 1 });

  // ---------------------------------------------------------------- the swarm
  const N = lite ? 20000 : 88000, heads = lite ? 4000 : 16000;
  const homes = swarmHomes(R, N, radiusAt, { shell: 0.62 });
  const regSum = Array.from({ length: 4 }, () => [0, 0, 0, 0]);
  for (let i = 0; i < N; i++) {
    const x = homes[i * 3], y = homes[i * 3 + 1], z = homes[i * 3 + 2];
    const dx = x - C.x, dy = y - C.y, dz = z - C.z, l = Math.hypot(dx, dy, dz) || 1;
    const lobe = lobeOfDir({ x: dx / l, y: dy / l, z: dz / l }), s = R();
    const r = regSum[lobe]; r[0] += x; r[1] += y; r[2] += z; r[3]++;
    const c = rgb(pick(), 0.026 + R() * 0.03);
    L.vertex({ position: [x, y, z], aC: c, aP: [s, lobe, 0, -1] });
    L.vertex({ position: [x, y, z], aC: c, aP: [s, lobe, 1, -1] });
    if (i < heads) P.vertex({ position: [x, y, z], aC: c.map((v) => v * 1.6), aP: [s, lobe, 0, -1], aZ: [1.3 + R() * 1.8] });
  }
  regSum.forEach((r, k) => { if (r[3]) U.uRegC.value[k].set(r[0] / r[3], r[1] / r[3], r[2] / r[3]); });
  // a few brighter "scouts" through the volume, and pollen-like gold motes
  for (let i = 0; i < (lite ? 120 : 420); i++) {
    const k = (R() * N) | 0, x = homes[k * 3], y = homes[k * 3 + 1], z = homes[k * 3 + 2];
    P.vertex({ position: [x, y, z], aC: rgb(R() < 0.3 ? '#ffd99a' : '#ffffff', 0.16 + R() * 0.14), aP: [R(), 0, 0, -1], aZ: [2.6 + R() * 2.4] });
  }
  // ---------------------------------------------------------------- far dust (drifts with the same field)
  if (withDust) for (let i = 0; i < 2200; i++) {
    const r = 320 + R() * 1100, t = R() * Math.PI * 2, y = (R() - 0.35) * 700;
    P.vertex({ position: [Math.cos(t) * r, y, Math.sin(t) * r], aC: rgb(R() < 0.3 ? '#c3a8ff' : '#9fe6ff', 0.18 + R() * 0.12), aP: [R(), 0, 0, -1], aZ: [1.5 + R() * 1.5] });
  }

  const counts = L.count + P.count;
  {
    const gl = L.geometry(THREE), gp = P.geometry(THREE);
    if (gl) { geos.push(gl); const o = new THREE.LineSegments(releaseAfterUpload(gl), lineMat); o.frustumCulled = false; root.add(o); }
    if (gp) { geos.push(gp); const o = new THREE.Points(releaseAfterUpload(gp), pointMat); o.frustumCulled = false; root.add(o); }
  }
  const sprite = (color, opacity, scale) => { const m = new THREE.SpriteMaterial({ map: glowMap, color, transparent: true, opacity, blending: THREE.AdditiveBlending, depthWrite: false }); mats.push(m); const s = new THREE.Sprite(m); s.scale.setScalar(scale); return s; };
  const aura = sprite('#5a7cff', 0.02, 1); aura.position.set(C.x, C.y, C.z); aura.scale.set(560, 440, 1); root.add(aura);
  const hubGlow = sprite('#ffffff', 0, 26); hubGlow.position.set(BRAIN_HUB.x, BRAIN_HUB.y, BRAIN_HUB.z); root.add(hubGlow);

  // ---------------------------------------------------------------- live state
  let hubFlash = 0, moodFlash = 0;
  const reg = [0, 0, 0, 0];
  const hubCol = new THREE.Color('#ffffff'), moodIdle = new THREE.Color(IDLE_MOOD), moodCol = new THREE.Color(IDLE_MOOD);
  function flashHub(color, amount = 0.6) { hubFlash = Math.min(1, hubFlash + amount); if (color) hubCol.copy(color); }
  function mood(color) { if (color) { moodCol.copy(color); moodFlash = 1; } }
  /** Code activity: the matching region of the swarm densifies and brightens, in the colour of the action. */
  function lobe(kind, color) {
    const i = lobeOfKind(kind); reg[i] = 1;
    if (color) { U.uRegCol.value[i].copy(color).lerp(new THREE.Color('#ffffff'), 0.3); mood(color); }
  }
  function setViewport(heightPx) { U.uScale.value = Math.max(1, heightPx) / 2; }
  function update(dt, t, act) {
    U.uTime.value = t;
    let busy = false;
    for (let i = 0; i < 4; i++) { if (reg[i] > 0) { reg[i] = Math.max(0, reg[i] - dt * 0.45); busy = true; } U.uReg.value[i] = reg[i] * reg[i] * (3 - 2 * reg[i]); }
    hubFlash *= Math.exp(-dt * 2.2); if (hubFlash < 0.01) hubFlash = 0;
    moodFlash = Math.max(0, moodFlash - dt * 0.15);
    U.uMood.value.copy(moodIdle).lerp(moodCol, Math.min(1, moodFlash * 1.4));
    U.uHub.value = hubFlash;
    U.uFill.value = swarmBus.fill; U.uDense.value = swarmDensity(swarmBus.fill); U.uContract.value = swarmBus.contract; U.uBloom.value = swarmBus.bloom;
    hubGlow.material.color.copy(hubCol); hubGlow.material.opacity = hubFlash * 0.18; hubGlow.scale.setScalar(20 + hubFlash * 16);
    aura.material.opacity = 0.018 + swarmBus.fill * 0.014 + swarmBus.bloom * 0.04;
    return busy || hubFlash > 0 || moodFlash > 0 || swarmBus.contract > 0 || swarmBus.bloom > 0.001;
  }
  function dispose() { for (const g of geos) g.dispose(); for (const m of mats) m.dispose(); }
  // glowCap: a dense centre keeps its colours instead of piling up to white (overview.js, GlowCapShader)
  return { object3d: root, flashHub, lobe, mood, setViewport, update, dispose, vertexCount: () => counts, bloomK: 0.8, glowCap: { knee: 0.62, cap: 0.92 } };
}

/** Two sensor vortices at the front of the swarm (where the eyes are in Neural): they take on the colour of the action. */
export function createSwarmEyes(THREE, { lite = false } = {}) {
  const root = new THREE.Group();
  const geos = [], mats = [];
  const idle = new THREE.Color('#bfe9ff'), cur = new THREE.Color('#bfe9ff'), target = new THREE.Color('#bfe9ff');
  const glows = [], rings = [];
  const glow = (() => { const c = document.createElement('canvas'); c.width = c.height = 64; const g = c.getContext('2d'), gr = g.createRadialGradient(32, 32, 0, 32, 32, 32); gr.addColorStop(0, 'rgba(255,255,255,1)'); gr.addColorStop(0.3, 'rgba(255,255,255,0.35)'); gr.addColorStop(1, 'rgba(255,255,255,0)'); g.fillStyle = gr; g.fillRect(0, 0, 64, 64); const t = new THREE.CanvasTexture(c); return t; })();
  for (const side of [-1, 1]) {
    const m = new THREE.SpriteMaterial({ map: glow, color: idle, transparent: true, opacity: 0.25, blending: THREE.AdditiveBlending, depthWrite: false }); mats.push(m);
    const s = new THREE.Sprite(m); s.scale.setScalar(16); s.position.set(side * EYE_X, EYE_Y, EYE_Z - 8); root.add(s); glows.push(s);
    for (const r of [9, 13]) {
      const pts = [], n = lite ? 36 : 72, at = (k) => { const a = k / n * Math.PI * 2; return new THREE.Vector3(Math.cos(a) * r, Math.sin(a) * r, 0); };
      for (let k = 0; k < n; k++) if (k % 6 < 4) pts.push(at(k), at(k + 1));   // dashed: the spin shows
      const g = new THREE.BufferGeometry().setFromPoints(pts); geos.push(g);
      const lm = new THREE.LineBasicMaterial({ color: idle, transparent: true, opacity: r === 9 ? 0.3 : 0.14, blending: THREE.AdditiveBlending, depthWrite: false }); mats.push(lm);
      const o = new THREE.LineSegments(g, lm); o.position.copy(s.position); o.userData.base = lm.opacity; o.userData.spin = (r === 9 ? 0.4 : -0.25) * side; root.add(o); rings.push(o);
    }
  }
  let act = 0;
  return {
    object3d: root, opticPaths: [],
    activity(c) { if (c) target.copy(c); act = 1; },
    pulse() { act = Math.max(act, 0.4); },
    update(dt) {
      act = Math.max(0, act - dt * 0.5);
      cur.lerp(act > 0 ? target : idle, 1 - Math.exp(-dt * 3));
      for (const s of glows) { s.material.color.copy(cur); s.material.opacity = 0.2 + act * 0.3; s.scale.setScalar(14 + act * 6); }
      for (const o of rings) { o.material.color.copy(cur); o.material.opacity = o.userData.base * (1 + act * 1.5); o.rotation.z += dt * o.userData.spin * (1 + act * 3); }
      return act > 0;
    },
    color: () => cur,
    dispose() { for (const g of geos) g.dispose(); for (const m of mats) m.dispose(); glow.dispose(); },
  };
}
