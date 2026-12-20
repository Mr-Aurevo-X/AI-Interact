// "Circuit" style eyes: two camera lenses (wire barrel, focus ring with ticks, concentric glass rings, an aperture
// of six blades that opens and closes, a reticle), and the optic nerves as data cables with packets running to the
// hub. Same placement, gaze, colors and API as eyes.js (the optic paths are the same, for the pulses).
//
//   const E = createCircuitEyes(THREE, { hub, lite });  same methods as createEyes
import { EYE_R, EYE_X, EYE_Y, EYE_Z } from './eyes.js';

const EYE_IDLE = '#a01010';
const EYE_ACTIVE_DIM = 0.08;
const OPTIC_BRIGHT = 0.4;
const ORB_COLOR = '#c45cff';
const BLEND_S = 0.1;
const BACK_TO_IDLE_MS = 4000;

function rng(a) { return () => { a |= 0; a = (a + 0x6d2b79f5) | 0; let t = Math.imul(a ^ (a >>> 15), 1 | a); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; }; }

/** Lens geometry (radius 1, looks toward +z). aB = (kind, brightness): 0 aperture blade, 1 glass, 2 housing, 3 reticle. */
function lensGeometry(THREE, lite) {
  const P = [], B = [];
  const seg = (a, b, kind, br) => { P.push(a[0], a[1], a[2], b[0], b[1], b[2]); B.push(kind, br, kind, br); };
  const circle = (r, z, n, kind, br) => { for (let k = 0; k < n; k++) { const a0 = k / n * Math.PI * 2, a1 = (k + 1) / n * Math.PI * 2; seg([Math.cos(a0) * r, Math.sin(a0) * r, z], [Math.cos(a1) * r, Math.sin(a1) * r, z], kind, br); } };
  const dome = (r) => 0.5 + Math.sqrt(Math.max(0, 1 - r * r)) * 0.38;
  // housing: front and back octagons of the barrel, struts, focus ring ticks
  const oct = (r, z) => Array.from({ length: 8 }, (_, k) => { const a = k / 8 * Math.PI * 2 + Math.PI / 8; return [Math.cos(a) * r, Math.sin(a) * r, z]; });
  const f = oct(1.12, 0.45), b = oct(0.9, -0.55), m = oct(1.05, -0.05);
  for (let k = 0; k < 8; k++) { seg(f[k], f[(k + 1) % 8], 2, 0.5); seg(b[k], b[(k + 1) % 8], 2, 0.25); seg(m[k], m[(k + 1) % 8], 2, 0.2); seg(f[k], m[k], 2, 0.25); seg(m[k], b[k], 2, 0.18); }
  circle(1.0, 0.5, 64, 2, 0.45);
  for (let k = 0; k < (lite ? 36 : 72); k++) { const a = k / (lite ? 36 : 72) * Math.PI * 2, L = k % 6 ? 1.07 : 1.13; seg([Math.cos(a), Math.sin(a), 0.48], [Math.cos(a) * L, Math.sin(a) * L, 0.48], 2, k % 6 ? 0.3 : 0.6); }
  // glass: concentric rings on the dome
  for (const r of lite ? [0.9, 0.7, 0.5] : [0.92, 0.82, 0.72, 0.62, 0.52, 0.42]) circle(r, dome(r), lite ? 40 : 64, 1, 0.22 + (0.92 - r) * 0.3);
  // aperture: six blades, each from a hexagon vertex around the opening, curving out to the rim
  for (let k = 0; k < 6; k++) {
    const a = k / 6 * Math.PI * 2, pts = [];
    for (let s = 0; s <= 8; s++) { const t = s / 8, r = 0.2 + 0.46 * t, ang = a + t * 1.1; pts.push([Math.cos(ang) * r, Math.sin(ang) * r, dome(r) + 0.01]); }
    for (let s = 1; s < pts.length; s++) seg(pts[s - 1], pts[s], 0, 0.55);
    const h0 = [Math.cos(a) * 0.2, Math.sin(a) * 0.2, dome(0.2) + 0.01], h1 = [Math.cos(a + Math.PI / 3) * 0.2, Math.sin(a + Math.PI / 3) * 0.2, dome(0.2) + 0.01];
    seg(h0, h1, 0, 0.8);
  }
  // reticle: four corner brackets
  for (let q = 0; q < 4; q++) {
    const sx = q & 1 ? 1 : -1, sy = q & 2 ? 1 : -1, z = dome(0.4) + 0.02;
    seg([sx * 0.3, sy * 0.3, z], [sx * 0.18, sy * 0.3, z], 3, 0.5); seg([sx * 0.3, sy * 0.3, z], [sx * 0.3, sy * 0.18, z], 3, 0.5);
  }
  const g = new THREE.BufferGeometry();
  g.setAttribute('position', new THREE.Float32BufferAttribute(P, 3));
  g.setAttribute('aB', new THREE.Float32BufferAttribute(B, 2));
  return { geo: g, pupilZ: dome(0) + 0.02, IR0: 0.2 };
}

export function createCircuitEyes(THREE, { hub, lite = false }) {
  const root = new THREE.Group();
  const geos = [], mats = [];
  const keep = (x, list) => { list.push(x); return x; };
  const R = rng(3 * 97 + 5);
  const G = lensGeometry(THREE, lite); geos.push(G.geo);
  const U = { uTime: { value: 0 }, uCol: { value: new THREE.Color(EYE_IDLE) }, uGlow: { value: 0 }, uDil: { value: 1 }, uHousing: { value: new THREE.Color('#38d8ff') } };
  const lensMat = keep(new THREE.ShaderMaterial({ uniforms: U, transparent: true, depthWrite: false, blending: THREE.AdditiveBlending,
    vertexShader: `uniform float uDil; uniform float uTime; attribute vec2 aB; varying vec2 vB;
      void main(){ vec3 p=position; vB=aB;
        if(aB.x<.5){ float a=(uDil-1.)*1.6; float c=cos(a), s=sin(a); p.xy=mat2(c,s,-s,c)*p.xy*(1.+(uDil-1.)*.6); }
        else if(aB.x<2.5 && aB.x>1.5){ float a=uTime*.15; float c=cos(a), s=sin(a); p.xy=mat2(c,s,-s,c)*p.xy; }
        gl_Position=projectionMatrix*modelViewMatrix*vec4(p,1.); }`,
    fragmentShader: `uniform vec3 uCol; uniform vec3 uHousing; uniform float uGlow; varying vec2 vB;
      void main(){ float k=vB.x; vec3 c=k<.5||k>2.5 ? uCol*2.2 : (k<1.5 ? mix(uHousing,uCol*2.,.35) : uHousing*.55);
        gl_FragColor=vec4(c*vB.y*(1.+uGlow*.6),1.); }` }), mats);
  const pupilGeo = keep(new THREE.CircleGeometry(G.IR0 * 0.98, 6), geos), glintGeo = keep(new THREE.CircleGeometry(0.035, 4), geos);
  const pupilMat = keep(new THREE.MeshBasicMaterial({ color: '#000000' }), mats);
  const glintMat = keep(new THREE.MeshBasicMaterial({ color: new THREE.Color(1, 1, 1).multiplyScalar(0.6) }), mats);

  // wandering gaze, as eyes.js
  let tx = 0, ty = 0, next = 0;
  const lookAround = (look, dt) => {
    next -= dt;
    if (next <= 0) { tx = (R() - 0.5) * 0.5; ty = (R() - 0.5) * 0.52; next = 1.2 + R() * 3; }
    const k = 1 - Math.exp(-dt * 3.5);
    look.rotation.x += (tx - look.rotation.x) * k; look.rotation.y += (ty - look.rotation.y) * k;
  };
  const eyes = [];
  for (const sx of [-1, 1]) {
    const eye = new THREE.Group(), look = new THREE.Group(); eye.add(look);
    look.add(new THREE.LineSegments(G.geo, lensMat));
    const pupil = new THREE.Mesh(pupilGeo, pupilMat); pupil.position.z = G.pupilZ; look.add(pupil);
    const glint = new THREE.Mesh(glintGeo, glintMat); glint.position.set(-0.06, 0.07, G.pupilZ + 0.01); glint.renderOrder = 2; look.add(glint);
    eye.position.set(sx * EYE_X, EYE_Y, EYE_Z); eye.scale.setScalar(EYE_R);
    eye.traverse((o) => { o.frustumCulled = false; });
    root.add(eye); eyes.push({ eye, look, pupil });
  }

  // optic nerves: same fibers as eyes.js (same seed), drawn as data cables with packets toward the hub
  const opticPaths = [];
  const opticU = { uEye: { value: U.uCol.value }, uOrb: { value: new THREE.Color(ORB_COLOR) }, uTime: U.uTime };
  {
    const CHI = new THREE.Vector3(0, 2, 44), HUB = new THREE.Vector3(hub.x, hub.y, hub.z), fp = [], fc = [];
    const ORB_R = 16 * 0.55, rnd = rng(77);
    for (const sx of [-1, 1]) for (let f = 0; f < (lite ? 8 : 22); f++) {
      const side = f % 2 ? -sx : sx, jj = (k) => () => (rnd() - 0.5) * 3.2 * k, j = jj(1), jt = jj(0.5);
      const plug = new THREE.Vector3(side * 0.55 + (rnd() - 0.5) * 0.12, -0.35 + (rnd() - 0.5) * 0.12, 0.75).normalize().multiplyScalar(ORB_R * 0.98).add(HUB);
      const pts = [new THREE.Vector3(sx * EYE_X * 0.97, EYE_Y - 2, EYE_Z - EYE_R * 0.99), new THREE.Vector3(sx * EYE_X * 0.72 + j(), EYE_Y - 10 + j(), EYE_Z - EYE_R - 12 + j()),
        new THREE.Vector3(sx * 9 + j(), 4 + j(), 56 + j()), CHI.clone().add(new THREE.Vector3(j() * 0.6, j() * 0.5, j())),
        new THREE.Vector3(side * 12 + j(), 8 + j(), 30 + j()), new THREE.Vector3(side * 14 + jt(), 20 + jt(), 14 + jt()),
        new THREE.Vector3(side * 9 + jt(), 30 + jt(), 4 + jt()), plug];
      const curve = new THREE.CatmullRomCurve3(pts, false, 'centripetal'), P = curve.getSpacedPoints(70), br = OPTIC_BRIGHT * (0.6 + rnd() * 0.5), ph = rnd();
      for (let k = 1; k < P.length; k++) for (const q of [k - 1, k]) { fp.push(P[q].x, P[q].y, P[q].z); fc.push(q / (P.length - 1), br, ph); }
      if (f < 3) opticPaths.push(P.filter((_, k) => k % 3 === 0 || k === P.length - 1));
    }
    const og = keep(new THREE.BufferGeometry(), geos);
    og.setAttribute('position', new THREE.Float32BufferAttribute(fp, 3)); og.setAttribute('aD', new THREE.Float32BufferAttribute(fc, 3));
    const m = keep(new THREE.ShaderMaterial({ uniforms: opticU, transparent: true, depthWrite: false, blending: THREE.AdditiveBlending,
      vertexShader: `attribute vec3 aD; varying vec3 vD; void main(){ vD=aD; gl_Position=projectionMatrix*modelViewMatrix*vec4(position,1.); }`,
      fragmentShader: `uniform vec3 uEye; uniform vec3 uOrb; uniform float uTime; varying vec3 vD;
        void main(){ float u=vD.x; float x=fract(u*3.-uTime*.5+vD.z); float pk=smoothstep(0.,.02,x)*smoothstep(.08,.02,x);
          vec3 c=mix(uEye,uOrb,smoothstep(.35,.95,u))*vD.y*(.6+.4*smoothstep(.8,1.,u))+vec3(.75,.95,1.)*pk*vD.y*.8; gl_FragColor=vec4(c,1.); }` }), mats);
    const lines = new THREE.LineSegments(og, m); lines.frustumCulled = false; root.add(lines);
  }

  const idle = new THREE.Color(EYE_IDLE), target = idle.clone(), col = U.uCol.value, tint = idle.clone();
  let actAt = -1e9, glow = 0;
  function activity(c) { tint.copy(c); target.copy(c).multiplyScalar(EYE_ACTIVE_DIM * 2); actAt = performance.now(); }
  function pulse() { glow = 1; }
  function update(dt, t) {
    if (performance.now() - actAt > BACK_TO_IDLE_MS) { target.copy(idle); tint.copy(idle); }
    col.lerp(target, 1 - Math.exp(-dt / BLEND_S));
    const A = eyes[0];
    lookAround(A.look, dt);
    glow = Math.max(0, glow - dt * 1.4);
    const s = 1 + 0.22 * Math.sin(t * 0.45 + 3) + glow * 0.07;
    for (const E of eyes) { E.pupil.scale.set(s, s, 1); if (E !== A) E.look.rotation.copy(A.look.rotation); }
    U.uTime.value = t; U.uGlow.value = glow; U.uDil.value = s;
    return glow > 0 || col.r !== target.r || col.g !== target.g || col.b !== target.b;
  }
  const color = () => tint;
  function dispose() { for (const g of geos) g.dispose(); for (const m of mats) m.dispose(); }
  return { object3d: root, opticPaths, activity, pulse, update, color, dispose };
}
