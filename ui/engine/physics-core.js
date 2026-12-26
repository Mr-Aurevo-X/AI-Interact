// What the cores of the three physics styles share: the uniforms, the reaction to the AI's work, the fixed stars, the
// contract overview.js expects from a "brain". Each look adds its drawing, and tells where the files of the code tree
// sit (placeTree, nodeAt). No eyes in these styles: createNoEyes only answers the calls.
import { BRAIN_C } from './brain-layout.js';
import { rng, TAU } from './physics-layout.js';
import { physicsUniforms, cloud, linear, pxOf, disposeTree, HEAD } from './physics-kit.js';
import { createZones, createStrikes } from './physics-react.js';

const IDLE_MOOD = '#7f9cff';
/** Cap of the light, on its strongest channel only: a pile of blue stays blue, it can never turn white. */
export const PHYSICS_CAP = { knee: 0, cap: 0.92 };

/** strike: shape of the light that runs to the file and the project; flare: size of the burst at the centre. */
export function createCore(THREE, { withStars = true, strike = 'arc', flare = 200 } = {}) {
  const root = new THREE.Group(), core = new THREE.Group(), U = physicsUniforms(THREE); root.add(core); core.position.set(BRAIN_C.x, BRAIN_C.y, BRAIN_C.z);
  const idle = new THREE.Color(IDLE_MOOD), want = new THREE.Color(IDLE_MOOD), hsl = {};
  const zones = createZones(THREE, U), strikes = createStrikes(THREE, U, HEAD, strike), burst = { uHub: { value: 0 } }; core.add(strikes.object3d);
  core.add(cloud(THREE, U, 'points', { position: [3, [0, 0, 0]] }, `c=uMood*uHub*.42; z=${flare.toFixed(1)}*(.55+.45*uHub);`, { uniforms: burst, soft: 3 }));
  let work = 0, hub = 0;
  if (withStars) {                                     // fixed stars far behind; nothing floats
    const R = rng(4242), lin = linear(THREE), p = [], c = [], z = [];
    for (let i = 0; i < 1300; i++) { const y = R() * 2 - 1, t = R() * TAU, q = Math.sqrt(1 - y * y), b = R() < 0.05; p.push(Math.cos(t) * q * 3000, y * 3000, Math.sin(t) * q * 3000); c.push(...lin(R() < 0.5 ? '#ffffff' : '#bcd8ff', b ? 0.7 : 0.1 + R() * R() * 0.4)); z.push(b ? 11 : 7); }
    const o = cloud(THREE, U, 'points', { position: [3, p], aC: [3, c], aZ: [1, z] }, 'c=aC; z=aZ;');
    o.material.vertexShader = o.material.vertexShader.replace('p*=1.-.96*uContract;', '');     // the sky stays when the core shrinks
    core.add(o);
  }
  /** Colour of the work. A nearly white colour (thinking) would wash the whole look out: it becomes the resting blue. */
  function mood(color) {
    if (!color) return;
    color.getHSL(hsl); want.copy(hsl.s < 0.25 || hsl.l > 0.88 ? idle : color); work = 1;
  }
  /** An action: its zone lights up, a wave leaves it, the centre bursts. */
  function hit(kind, color) { mood(zones.hit(kind, color)); hub = Math.min(1, hub + 0.7); }
  return {
    core, U,
    brain: (own) => ({
      object3d: root, uniforms: U, glowCap: PHYSICS_CAP, bloom: { strength: 0.34, radius: 0.35, threshold: 0.42 }, hub: BRAIN_C, plainPath: true,
      flashHub(color, amount = 0.6) { hub = Math.min(1, hub + amount); }, mood: (color) => hit('memory', color), lobe: hit,
      /** Light from the centre to the file (when known), then on to its project. */
      strike(kind, file, project) {
        const c = U.uMood.value.clone().copy(want), hubAt = (v) => v.set(BRAIN_C.x, BRAIN_C.y, BRAIN_C.z);
        if (file) strikes.fire(hubAt, file, c); if (project) strikes.fire(file || hubAt, project, c, file ? 0.28 : 0);
      },
      setViewport: (h) => { U.uPx.value = pxOf(h); },
      vertexCount: () => { let n = 0; root.traverse((o) => { n += (o.isInstancedMesh ? o.count : 1) * (o.geometry?.attributes?.position?.count || 0); }); return n; },
      dispose: () => disposeTree(root),
      ...own,
      update(dt, t, act) {
        work = Math.max(0, work - dt * 0.15); hub *= Math.exp(-dt * 2.2); if (hub < 0.01) hub = 0;
        const k = Math.min(1, work * 1.4), a = U.uAct;
        a.value += (k - a.value) * (1 - Math.exp(-dt * 4)); if (a.value < 0.002) a.value = 0;
        U.uMood.value.lerp(want, 1 - Math.exp(-dt * 4)); U.uT.value = t; burst.uHub.value = hub;
        const lively = zones.step(dt), flying = strikes.step(dt), kick = zones.kick();
        U.uFlow.value += dt * (0.55 + 2.4 * a.value + 3.5 * kick * a.value);
        own.tick?.(dt, t, hub, act, kick);
        return a.value > 0 || hub > 0 || lively || flying;
      },
    }),
  };
}

/** These styles have no eyes: the calls of overview.js are answered, nothing is drawn. */
export function createNoEyes(THREE) {
  const root = new THREE.Group(), cur = new THREE.Color(IDLE_MOOD);
  return { object3d: root, opticPaths: [], activity(c) { if (c) cur.copy(c); }, pulse() {}, update: () => false, color: () => cur, dispose() {} };
}
