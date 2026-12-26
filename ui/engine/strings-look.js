// "Strings" style: string theory. The code lies on a Calabi-Yau shape, the way the hidden dimensions of space would be
// folded (a real section, z1^5 + z2^5 = 1, turning slowly in its fourth dimension); a folder is a few of its patches.
// Each project is a small string that vibrates around it, its memories are beads on the string; at work it is plucked.
import { BRAIN_C as C } from './brain-layout.js';
import { stringSeats, calabiPoint, calabiSeats, loopPoint, hash01, CALABI, TAU } from './physics-layout.js';
import { cloud, linear, HEAD, SEAT_GLSL, LOOP_GLSL } from './physics-kit.js';
import { createCore } from './physics-core.js';
import { createPhysicsBody } from './physics-body.js';

const MORPH = 0.09;                            // rad/s in the fourth dimension
const POS = `p=vec3(position.xy,cos(uMorph)*aW.x+sin(uMorph)*aW.y)*${CALABI.K.toFixed(1)}; vec4 zr=wash(p,95.); p*=1.+.2*wave;`;      // the wave lifts the surface as it passes

export function createStringsBrain(THREE, { withDust = true, lite = false } = {}) {
  const K = createCore(THREE, { withStars: withDust, strike: 'string', flare: 190 }), { core, U } = K, own = { uMorph: { value: 0.6 } }, n = CALABI.n, N = lite ? 14 : 22;
  const A = [], B = [], c = [], idx = [], lA = [], lB = [], lC = []; let base = 0;
  for (let k1 = 0; k1 < n; k1++) for (let k2 = 0; k2 < n; k2++) {
    const h = ((k1 * 2 + k2) % 5) / 5, col = new THREE.Color().setHSL(0.5 + 0.36 * h, 0.95, 0.55), rgb = [col.r, col.g, col.b];
    const at = (i, j) => calabiPoint(k1, k2, (i / N * 2 - 1) * 1.05, j / N * Math.PI / 2);
    for (let i = 0; i <= N; i++) for (let j = 0; j <= N; j++) { const v = at(i, j); A.push(v[0], v[1], 0); B.push(v[2], v[3]); c.push(...rgb); if (i < N && j < N) { const q = base + i * (N + 1) + j; idx.push(q, q + 1, q + N + 1, q + 1, q + N + 2, q + N + 1); } }
    base += (N + 1) ** 2;
    const push = (i, j, l) => { const v = at(i, j); lA.push(v[0], v[1], 0); lB.push(v[2], v[3]); lC.push(...rgb.map((x) => x * l)); };
    for (let i = 0; i <= N; i += 2) for (let j = 0; j < N; j++) { const l = i === 0 || i === N ? 0.6 : 0.14; push(i, j, l); push(i, j + 1, l); push(j, i, l); push(j + 1, i, l); }
  }
  const g = new THREE.BufferGeometry(); g.setAttribute('position', new THREE.Float32BufferAttribute(A, 3)); g.setAttribute('aW', new THREE.Float32BufferAttribute(B, 2)); g.setAttribute('aC', new THREE.Float32BufferAttribute(c, 3)); g.setIndex(idx);
  // a soap film: nearly clear when faced, bright where it curves away
  const m = new THREE.ShaderMaterial({ uniforms: { ...U, ...own }, transparent: true, depthWrite: false, side: THREE.DoubleSide, blending: THREE.AdditiveBlending,
    vertexShader: `${HEAD} uniform float uMorph; attribute vec2 aW; attribute vec3 aC; varying vec3 vP; void main(){ vec3 p; ${POS} p*=1.-.96*uContract; vC=mix(aC*(1.-.45*uAct),zr.rgb*1.3,zr.a)*(1.+1.8*wave); vec4 v=modelViewMatrix*vec4(p,1.); vP=v.xyz; gl_Position=projectionMatrix*v; }`,
    fragmentShader: 'uniform float uFill, uBloom; varying vec3 vC, vP; void main(){ vec3 q=normalize(cross(dFdx(vP),dFdy(vP))); float f=1.-abs(dot(q,normalize(-vP))); gl_FragColor=vec4(vC*(.02+.03*uFill+(.42+.2*uFill)*pow(f,2.6))*(1.+uBloom),1.); }' });
  const film = new THREE.Mesh(g, m); film.frustumCulled = false; core.add(film);
  // at work the net takes the colour of the action on its side, and the wave runs along it
  core.add(cloud(THREE, U, 'lines', { position: [3, lA], aW: [2, lB], aC: [3, lC] }, POS + 'c=mix(aC*(1.-.45*uAct),zr.rgb*max(aC.r,max(aC.g,aC.b))*1.5,zr.a)*(1.+3.*wave);', { uniforms: own }));
  return K.brain({
    treeMoves: true, nodeRest: 0.5, nodeHot: 2.4, placeTree: calabiSeats, nodeSize: (d) => (d.isDir ? 16 : 9), tick: (dt) => { own.uMorph.value += dt * MORPH; },
    nodeAt(d, out) { const s = d.seat; if (!s) return out.set(C.x, C.y, C.z); const a = own.uMorph.value; return out.set(C.x + s[0] * CALABI.K, C.y + s[1] * CALABI.K, C.z + (Math.cos(a) * s[2] + Math.sin(a) * s[3]) * CALABI.K); },
  });
}

const HUES = ['#7ff0ff', '#9db4ff', '#d9a2ff', '#ffc37a', '#7dffc8', '#ff9ec7', '#8fd0ff'];
const modeOf = (h) => 2 + Math.floor(hash01(h.key, 11) * 4), seedOf = (h) => hash01(h.key, 12) * TAU, radiusOf = (h) => h.size * 1.15 + 1;
const LOOK = {
  seats: stringSeats, hue: (seat, h) => HUES[Math.floor(h * HUES.length)], heads: false,
  ring: { r: 214, y: -40 }, frame: { h: 204, w: 236, elev: 0.24 }, core: { r: 92 }, satR: 40, arc: 40, sectors: { r: 224, y: 0 }, beadK: 1.05,
  memory: (h, k, n, t, kick) => loopPoint(k / n, radiusOf(h) * (1 + 0.5 * kick), modeOf(h), seedOf(h), t, kick),
  draw({ THREE, U, items, group, lin, lite }) {
    const pos = [], aA = [], aB = [], aS = [], aL = [], aC = [], aI = [], M = lite ? 32 : 64;
    for (const h of items) { const s = h.seat, c = lin(h.hue, h.empty ? 0.4 : 1.05), r = radiusOf(h), mode = modeOf(h), seed = seedOf(h);
      for (let k = 0; k < M; k++) for (const u of [k / M, (k + 1) / M]) { pos.push(0, 0, 0); aA.push(...s.a); aB.push(...s.b); aS.push(s.r, s.w, s.ph, s.y); aL.push(u * TAU, r, mode, seed); aC.push(...c); aI.push(h.k); } }
    if (pos.length) group.add(cloud(THREE, U, 'lines', { position: [3, pos], aA: [3, aA], aB: [3, aB], aS: [4, aS], aL: [4, aL], aC: [3, aC], aI: [1, aI] }, SEAT_GLSL + 'float kk=min(1.,litOf(aI));' + LOOP_GLSL.replace('aL.y*(1.','aL.y*(1.+.5*kk)*(1.') + 'c=lit(aC,aI);'));
  },
};
export const createStringsBody = (THREE, opts) => createPhysicsBody(THREE, LOOK, opts);
