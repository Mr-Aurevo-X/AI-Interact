// "Atom" style. The nucleus is the code: one ball per file or folder (blue: code; red: folders, documents, settings),
// a folder is one side of it, and the file being read or written lights up and comes out of the nucleus. The projects are
// the electrons, on the shells of the element that has as many: 118 projects = element 118. Their memories surround them.
import { BRAIN_C as C } from './brain-layout.js';
import { atomSeats, packNucleus, folderOrder, isNeutron, ATOM_R, NUCLEUS_R, rng, seatAt } from './physics-layout.js';
import { cloud, linear, curve, repeat, HEAD, SEAT_GLSL } from './physics-kit.js';
import { createCore } from './physics-core.js';
import { createPhysicsBody } from './physics-body.js';

const SHELL_HUE = ['#ffd38a', '#ffb45c', '#7ff0ff', '#4fc3ff', '#6d9bff', '#9a86ff', '#c98bff', '#ff8fd0', '#ffa7a0'];
const PROTON = '#ff6236', NEUTRON = '#3a78ff';
const IDLE_BALLS = 294;                        // nucleus shown while no code folder is open: that of oganesson-294

export function createAtomBrain(THREE, { withDust = true, lite = false } = {}) {
  const K = createCore(THREE, { withStars: withDust, strike: 'photon', flare: 260 }), { core, U } = K, lin = linear(THREE), M = new THREE.Matrix4();
  let mesh = null, pack = packNucleus(IDLE_BALLS), filled = false;
  const material = () => new THREE.ShaderMaterial({ uniforms: U,
    vertexShader: HEAD + `attribute vec3 aC; attribute vec4 aHot; varying vec3 vN, vV; varying vec4 vHot; varying float vD; varying vec4 vR; uniform float uShake;
      void main(){ vC=aC; vHot=aHot; vec4 w=instanceMatrix*vec4(position,1.); float s=float(gl_InstanceID); w.xyz+=.45*vec3(sin(uT*1.7+s),sin(uT*1.3+s*2.),cos(uT*1.5+s*3.)); vR=wash(w.xyz,54.); w.xyz+=uShake*vec3(sin(uT*31.+s*1.7),sin(uT*37.+s*2.9),cos(uT*34.+s*4.1)); w.xyz*=1.+.16*wave; vR.a=min(1.,vR.a+.4*wave); vD=length(w.xyz); w.xyz*=1.-.96*uContract;
      vec4 v=modelViewMatrix*w; vN=normalize(mat3(modelViewMatrix)*normal); vV=normalize(-v.xyz); gl_Position=projectionMatrix*v; }`,
    fragmentShader: `varying vec3 vC; uniform float uAct; varying vec3 vN, vV; varying vec4 vHot; varying float vD; varying vec4 vR; uniform float uHub;
      void main(){ vec3 n=normalize(vN), l=normalize(vec3(-.5,.75,.6)); float f=pow(1.-max(0.,dot(n,vV)),2.4), d=max(0.,dot(n,l)), s=pow(max(0.,dot(reflect(-l,n),vV)),34.);
      vec3 c=vC*(.06+.38*d+1.5*f)+vec3(.75,.86,1.)*s*.6; c=mix(c*(1.-.4*uAct),vR.rgb*(.1+.5*d+1.9*f),vR.a*.85); c*=mix(.45,1.,smoothstep(.25,.95,vD/${NUCLEUS_R.toFixed(1)}))*(1.+.5*uHub);
      c=mix(c,vHot.rgb*(.5+.5*d+1.6*f),min(1.,vHot.a)); gl_FragColor=vec4(c,1.); }` });
  function build(count) {
    if (mesh) { core.remove(mesh); mesh.geometry.dispose(); mesh.material.dispose(); mesh.dispose(); }
    const g = new THREE.IcosahedronGeometry(1, lite || count > 900 ? 2 : 3);
    g.setAttribute('aC', new THREE.InstancedBufferAttribute(new Float32Array(count * 3), 3));
    g.setAttribute('aHot', new THREE.InstancedBufferAttribute(new Float32Array(count * 4), 4).setUsage(THREE.DynamicDrawUsage));
    const m = material(); m.uniforms = { ...U, uHub, uShake };
    mesh = new THREE.InstancedMesh(g, m, count); mesh.frustumCulled = false; mesh.instanceMatrix.setUsage(THREE.DynamicDrawUsage); core.add(mesh);
  }
  const uHub = { value: 0 }, uShake = { value: 0 };
  function idle() {
    pack = packNucleus(IDLE_BALLS); build(IDLE_BALLS); filled = false;
    const R = rng(9); pack.pts.forEach((p, i) => { mesh.setMatrixAt(i, M.makeScale(pack.r, pack.r, pack.r).setPosition(...p)); mesh.geometry.attributes.aC.array.set(lin(R() < 0.4 ? PROTON : NEUTRON), i * 3); });
  }
  idle();
  /** One place per file and folder; the root has none. */
  function placeTree(nodes) {
    const order = folderOrder(nodes), out = new Array(nodes.length).fill(null);
    if (order.length < 2) { if (filled) idle(); return out; }
    pack = packNucleus(order.length); build(order.length); filled = true;
    order.forEach((i, k) => { const p = pack.pts[k]; out[i] = { k, p, l: Math.hypot(...p) || 1 }; mesh.geometry.attributes.aC.array.set(lin(isNeutron(nodes[i]) ? NEUTRON : PROTON), k * 3); });
    return out;
  }
  const heatOf = (n) => Math.min(1, n.pulse * 1.4 + (1 - Math.exp(-n.heat / 2.5)) * 1.3);
  /** A file at work comes out to the surface, where it can be seen. */
  function nodeAt(n, out) {
    const s = n.seat; if (!s) return out.set(C.x, C.y, C.z);
    const h = heatOf(n), e = h * h * (3 - 2 * h), k = 1 + e * Math.max(0, (pack.R * 1.12) / s.l - 1);
    return out.set(C.x + s.p[0] * k, C.y + s.p[1] * k, C.z + s.p[2] * k);
  }
  function paintTree(tree, colors, flagged) {
    if (!filled) return;
    const hot = mesh.geometry.attributes.aHot, now = performance.now();
    tree.forEach((n, i) => {
      if (!n.seat) return;
      const f = flagged.has(n.id), h = f ? 0.9 : heatOf(n), r = pack.r * Math.min(1, 0.05 + (now - n.born) / 800) * (1 + 0.25 * h);
      mesh.setMatrixAt(n.seat.k, M.makeScale(r, r, r).setPosition(n.pos.x - C.x, n.pos.y - C.y, n.pos.z - C.z));
      hot.setXYZW(n.seat.k, colors[i * 3], colors[i * 3 + 1], colors[i * 3 + 2], h);
    });
    mesh.instanceMatrix.needsUpdate = true; hot.needsUpdate = true;
  }
  // faint cloud of probability around the shells; the context makes it denser
  {
    const R = rng(515), gauss = () => (R() + R() + R() + R() - 2) * 0.87, p = [], c = [], a = [], n = lite ? 7000 : 30000;
    for (let i = 0; i < n; i++) { const s = Math.floor(R() * 7), v = [gauss(), gauss(), gauss()], l = Math.hypot(...v) || 1, r = ATOM_R.inner + (ATOM_R.outer - ATOM_R.inner) * s / 6 + gauss() * 6; p.push(...v.map((x) => x / l * r)); c.push(...lin(SHELL_HUE[s], (lite ? 0.05 : 0.022) + R() * 0.03)); a.push(R()); }
    core.add(cloud(THREE, U, 'points', { position: [3, p], aC: [3, c], aR: [1, a] }, 'p=rotY(p,uT*.04); c=react(aC,p,150.)*(1.+3.*wave+.9*uAct)*step(aR,.45+.55*uFill)*1.4; z=1.6;'));
  }
  return K.brain({ solid: true, nodeR: () => pack.r, placeTree, nodeAt, paintTree, tick: (dt, t, hub, act, kick) => { uHub.value = hub; uShake.value = kick * 1.5; } });
}

const LOOK = {
  seats: atomSeats, hue: (seat) => SHELL_HUE[Math.min(SHELL_HUE.length - 1, seat.shell)],
  ring: { r: 214, y: 0 }, frame: { h: 208, w: 222, elev: 0.26 }, core: { r: NUCLEUS_R }, satR: 66, arc: 18, leap: 0.2,
  /** Orbits, and the trail of light behind each electron. */
  draw({ THREE, U, items, group, lin, lite }) {
    const lp = [], lc = [], seen = new Set(), pos = [], aA = [], aB = [], aS = [], aC = [], aZ = [], aI = [], n = lite ? 12 : 26;
    for (const h of items) {
      const s = h.seat;
      if (!seen.has(s.plane)) { seen.add(s.plane); const v = curve((u) => { const p = seatAt({ ...s, w: 0, ph: u * Math.PI * 2 }, 0); return [p.x, p.y, p.z]; }, lite ? 90 : 160); lp.push(...v); lc.push(...repeat(lin(LOOK.hue(s), 0.12), v.length / 3)); }
      for (let k = 1; k < n; k++) { pos.push(0, 0, 0); aA.push(...s.a); aB.push(...s.b); aS.push(s.r, s.w, s.ph - Math.sign(s.w) * k * (lite ? 0.036 : 0.017), s.y); aC.push(...lin(h.hue, (h.empty ? 0.22 : 0.5) * (1 - k / n) ** 2)); aZ.push((3 + h.size * 0.3) * (1 - k / (n * 1.3))); aI.push(h.k); }
    }
    if (!lp.length) return;
    group.add(cloud(THREE, U, 'lines', { position: [3, lp], aC: [3, lc] }, 'c=react(aC,p,190.)*(1.+2.6*wave+.8*uAct);'), cloud(THREE, U, 'points', { position: [3, pos], aA: [3, aA], aB: [3, aB], aS: [4, aS], aC: [3, aC], aZ: [1, aZ], aI: [1, aI] }, SEAT_GLSL + 'c=lit(aC,aI); z=aZ*(1.+.9*litOf(aI));'));
  },
};
export const createAtomBody = (THREE, opts) => createPhysicsBody(THREE, LOOK, opts);
