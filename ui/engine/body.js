// Body of the overview, drawn in the brain's own material (glowing point shell + neural web + twisted
// strands, same blues): the spinal column (one distinct vertebra per project, discs between them),
// the spinal cord (a fiber bundle that climbs the brainstem and fans out inside the brain), the two
// hippocampi = Claude's memory (warmer, the beads sit on them, the fornix joins them to the hub), and the
// mascot slot at the base of the brain.
// The pure layouts live in spine-layout.js (vertebrae, cord) and hippo-layout.js (hippocampus, bead slots).
//
//   const B = createBody(THREE, { pxRatio, glowMap, lite });  scene.add(B.object3d);
//   B.build(skeleton(n))   // rebuilds the column (only if the number of lumbar vertebrae changes)
//   B.setParts(sk)         // lit / unlit per vertebra (uniforms, no buffer touched)
//   B.flash(part, color) ; B.hover(parts) ; B.flashHalo(color) ; B.hop() ; B.setViewport(heightPx)
//   B.beadPosition(run, slot, out) ; B.beadPath(run, slot) ; B.pickPoints(anchor) ; B.labelAnchor(anchor)
//   B.setLabels([{ part, vert, label, count }]) ; B.setContext(state, compacted)   // full view: project tags, context
//   B.update(dt, t, act) ; B.dispose()
// All animation (fiber shimmer, sparks, twinkle) goes through uniforms.
import { vertebraShape, cordPoints, tailEnd, tiltPoint, untiltPoint, PARTS, PART_CORD, PART_HIPPO, spineLabelBudget, topByPriority } from './spine-layout.js';
import { layoutLabels } from './label-layout.js';
import { contextText, levelOf } from './context-meter.js';
import { hippoPoints, fornixPoints, hippoRadius, beadSlot } from './hippo-layout.js';
import { BRAIN_C, BRAIN_HUB, brainSurface } from './brain-layout.js';
import { createMascot } from './mascot.js';

const VERT_OFF = 0.42;               // vertebra without a project
const CERVICAL = 0.75;
const HIPPO_BRIGHT = 0.5;            // the two hippocampi overlap in the 3/4 view: dimmer, so they stay warm, not white
const CLAUDE_SCALE = 100;            // reference width of the mascot (the sprite is 72% of it) and of its halo
const MASCOT_GLOW = '#e8825f';      // warm glow behind the mascot
const COOL = ['#2f7dff', '#4fb8ff', '#8fd8ff', '#ffffff', '#3a6bff'];   // the brain's shell palette
const WARM = ['#ff9a5c', '#ffc08a', '#ffe2c4', '#ffffff', '#ff8050'];   // hippocampus: the same, warmer
const HIPPO_WARM = ['#ff9a5c', '#ffc08a', '#ffc89a', '#ffb888', '#ff8050'];   // its dense dots: no white (they blew out)

function rng(a) { return () => { a |= 0; a = (a + 0x6d2b79f5) | 0; let t = Math.imul(a ^ (a >>> 15), 1 | a); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; }; }
const bump = (s, c, w) => Math.exp(-(((s - c) / w) ** 2));

/** Growing float buffer (avoids large JS double arrays during construction). */
function floats() {
  let a = new Float32Array(1 << 14), n = 0;
  const grow = (k) => { if (n + k > a.length) { const b = new Float32Array(Math.max(a.length * 2, n + k)); b.set(a); a = b; } };
  return {
    p2(x, y) { grow(2); a[n++] = x; a[n++] = y; },
    p3(x, y, z) { grow(3); a[n++] = x; a[n++] = y; a[n++] = z; },
    p4(x, y, z, w) { grow(4); a[n++] = x; a[n++] = y; a[n++] = z; a[n++] = w; },
    get length() { return n; },
    done() { return a.slice(0, n); },
  };
}

/**
 * Frees the JS copy of a static geometry's buffers as soon as they are uploaded to the GPU (RAM budget).
 * The geometry must never be modified or read on the JS side again; the object must have frustumCulled = false.
 */
export function releaseAfterUpload(geo) {
  geo.computeBoundingSphere();                 // transparent-object sorting reads it every frame
  const free = function () { this.array = null; };
  for (const a of Object.values(geo.attributes)) a.onUpload(free);
  if (geo.index) geo.index.onUpload(free);
  return geo;
}

export function createBody(THREE, { pxRatio = 1, glowMap, lite = false, mascot: initialMascot = null, camera = null, labelHost = null, viewport = null }) {   // lite: compact view, about a third of the strands
  const root = new THREE.Group();
  const V3 = (p) => new THREE.Vector3(p.x, p.y, p.z);

  // ------------------------------------------------------------------ shared uniforms
  // per part: x = brightness, y = flash, z = hover, w = warmth (0 = the brain's blues, 1 = hippocampus)
  const parts = Array.from({ length: PARTS }, () => new THREE.Vector4(1, 0, 0, 0));
  for (const i of PART_HIPPO) parts[i].w = 1;
  const partFlash = new Float32Array(PARTS);
  const fiberU = {
    uTime: { value: 0 }, uPart: { value: parts }, uPx: { value: pxRatio }, uScale: { value: 400 },
    uCoolA: { value: new THREE.Color('#79cfff') }, uCoolB: { value: new THREE.Color('#2f62ff') }, uTeal: { value: new THREE.Color('#4ff0b8') }, uViolet: { value: new THREE.Color('#9a5cff') },
    uWarmA: { value: new THREE.Color('#ffb27a') }, uWarmB: { value: new THREE.Color('#ff7a4a') },
    uFlash: { value: new THREE.Color('#00e5ff') }, uCBot: { value: -110 }, uSpan: { value: 480 }, uMap: { value: glowMap },
  };
  const PART_GLSL = `uniform vec4 uPart[${PARTS}]; uniform vec3 uCoolA; uniform vec3 uCoolB; uniform vec3 uWarmA; uniform vec3 uWarmB; uniform vec3 uTeal; uniform vec3 uViolet;
    uniform vec3 uFlash; uniform float uCBot; uniform float uSpan;
    // down the spine: light cyan at the neck, teal-green along the back, deep blue low, violet in the tail
    vec3 grad(vec3 p, float warm){ float t=clamp((uCBot-p.y)/uSpan,0.,1.3);
      vec3 c=mix(uCoolA,uTeal,smoothstep(0.,.3,t)); c=mix(c,uCoolB,smoothstep(.3,.75,t)); c=mix(c,uViolet,smoothstep(.75,1.15,t));
      c=mix(c,uCoolA,.18+.14*sin(p.y*.06+p.x*.09));
      vec3 w=mix(uWarmA,uWarmB,.5+.5*sin(p.z*.08+p.y*.07)); return mix(c,w,warm); }
    float far(vec4 P, vec4 mv){ return mix(clamp(520./-mv.z,.55,1.),clamp(440./-mv.z,.42,1.),P.w); }   // lines do not shrink with distance: fade dense parts from afar
    vec3 lit(vec3 c, float br, vec4 P){ c*=P.x*(1.+P.z*.9); float f=clamp(P.y,0.,1.); return mix(c,uFlash*br*2.6,f*.7)*(1.+f*1.2); }`;
  const additive = { transparent: true, depthWrite: false, blending: THREE.AdditiveBlending };
  // twisted strands (each bone is a rope of glowing strands)
  const fiberMat = new THREE.ShaderMaterial({ uniforms: fiberU, ...additive,
    vertexShader: `uniform float uTime; ${PART_GLSL} attribute vec3 aDir; attribute vec4 aA; varying vec3 vC;
      void main(){ vec4 P=uPart[int(aA.w+.5)]; vec3 p=position+aDir*sin(aA.x*.07-uTime*.8+aA.y)*.5;
        vec4 mv=modelViewMatrix*vec4(p,1.);
        vC=lit(grad(position,P.w)*aA.z*(.65+.35*sin(aA.x*.11-uTime*1.4+aA.y*2.)), aA.z, P)*far(P,mv);
        gl_Position=projectionMatrix*mv; }`,
    fragmentShader: `varying vec3 vC; void main(){ gl_FragColor=vec4(vC,1.); }` });
  // twinkling sparks along the strands
  const sparkMat = new THREE.ShaderMaterial({ uniforms: fiberU, ...additive,
    vertexShader: `uniform float uTime; uniform float uPx; ${PART_GLSL} attribute vec3 aS; varying vec3 vC;
      void main(){ vec4 P=uPart[int(aS.z+.5)]; float tw=pow(.5+.5*sin(uTime*1.7+aS.x*3.),3.);
        vec4 mv=modelViewMatrix*vec4(position,1.); vC=lit(grad(position,P.w)*aS.y*2.2, aS.y, P)*(.25+tw)*far(P,mv);
        gl_PointSize=uPx*(1.5+2.5*tw)*(700./-mv.z); gl_Position=projectionMatrix*mv; }`,
    fragmentShader: `varying vec3 vC; void main(){ float d=length(gl_PointCoord-.5)*2.; if(d>1.) discard; gl_FragColor=vec4(vC*pow(1.-d,2.),1.); }` });
  // point shell, like the brain's (glow texture, size attenuated like a PointsMaterial)
  const dotMat = new THREE.ShaderMaterial({ uniforms: fiberU, ...additive,
    vertexShader: `uniform float uTime; uniform float uScale; ${PART_GLSL} attribute vec3 aCol; attribute vec2 aD; varying vec3 vC;
      void main(){ vec4 P=uPart[int(aD.x+.5)]; float tw=.8+.2*sin(uTime*1.3+aD.y*6.283);
        vec4 mv=modelViewMatrix*vec4(position,1.); vC=lit(aCol*tw, max(aCol.r,max(aCol.g,aCol.b)), P)*mix(1.,far(P,mv),P.w);
        gl_PointSize=${lite ? '4.2' : '3.2'}*uScale/-mv.z; gl_Position=projectionMatrix*mv; }`,
    fragmentShader: `uniform sampler2D uMap; varying vec3 vC; void main(){ vec4 t=texture2D(uMap,gl_PointCoord); gl_FragColor=vec4(vC*t.rgb,t.a*.85); }` });
  // neural web between neighbouring dots
  const webMat = new THREE.ShaderMaterial({ uniforms: fiberU, ...additive,
    vertexShader: `${PART_GLSL} attribute vec3 aCol; attribute float aP; varying vec3 vC;
      void main(){ vec4 P=uPart[int(aP+.5)]; vec4 mv=modelViewMatrix*vec4(position,1.); vC=lit(aCol, .25, P)*far(P,mv); gl_Position=projectionMatrix*mv; }`,
    fragmentShader: `varying vec3 vC; void main(){ gl_FragColor=vec4(vC,1.); }` });

  // ------------------------------------------------------------------ geometry kit
  const up = new THREE.Vector3(0, 1, 0), perp = new THREE.Vector3();
  const perpOf = (t) => { perp.crossVectors(t, up); if (perp.lengthSq() < 0.01) perp.set(1, 0, 0); return perp.normalize(); };
  const tmpP = new THREE.Vector3(), tmpT = new THREE.Vector3(), tmpN1 = new THREE.Vector3(), tmpN2 = new THREE.Vector3();
  /** Point at angle `ang` and distance `rad` around a curve at u (frame: tangent x up). */
  function around(curve, u, ang, rad, out) {
    curve.getPointAt(u, out); curve.getTangentAt(u, tmpT);
    tmpN1.copy(perpOf(tmpT)); tmpN2.crossVectors(tmpT, tmpN1);
    return out.addScaledVector(tmpN1, Math.cos(ang) * rad).addScaledVector(tmpN2, Math.sin(ang) * rad);
  }
  const curveOf = (pts, closed = false) => {
    const P = pts.map(V3);
    return P.length > 2 || closed ? new THREE.CatmullRomCurve3(P, closed, 'centripetal') : new THREE.LineCurve3(P[0], P[1]);
  };

  /**
   * Bakes a set of shapes into 4 draw calls (strands, sparks, dots, web).
   * tubes: { curve, r, part, w, rf?(u), crisp?, shell?, closed?, K? }; dots: groups { pts: [[x,y,z,r,g,b]], part, web: [dmin, dmax, count] }.
   */
  function bake(seed, tubes, dotGroups) {
    const R = rng(seed);
    const P = floats(), D = floats(), A = floats(), SP = floats(), SA = floats();
    const p = new THREE.Vector3(), tan = new THREE.Vector3(), d = new THREE.Vector3(), prev = new THREE.Vector3(), prevD = new THREE.Vector3();
    const n1 = new THREE.Vector3(), n2 = new THREE.Vector3();
    const push = (q, s, ph, br, part, dir) => { P.p3(q.x, q.y, q.z); D.p3(dir.x, dir.y, dir.z); A.p4(s, ph, br, part); };
    const strand = (t, r0, a0, tw, ph, br, u0, u1, drift) => {
      const S = Math.max(6, Math.ceil(t.len * (u1 - u0) / (lite ? 6 : 3)));   // compact: step twice as long
      let has = false, prevS = 0, prevB = 0;
      for (let s = 0; s <= S; s++) {
        const u = u0 + (u1 - u0) * s / S, uc = t.closed ? ((u % 1) + 1) % 1 : Math.min(1, Math.max(0, u));
        t.curve.getPointAt(uc, p); t.curve.getTangentAt(uc, tan);
        if (!t.closed) p.addScaledVector(tan, (u - uc) * t.len);
        n1.copy(perpOf(tan)); n2.crossVectors(tan, n1);
        const fray = t.closed ? 0 : Math.max(0, 1 - u / 0.12) ** 2 + Math.max(0, (u - 0.88) / 0.12) ** 2;
        const ang = a0 + tw * u * t.len, rad = (r0 + drift.a * bump(u, drift.c, drift.w)) * (t.rf ? t.rf(uc) : 1) + fray * drift.f;
        d.copy(n1).multiplyScalar(Math.cos(ang)).addScaledVector(n2, Math.sin(ang));
        p.addScaledVector(d, rad);
        const b = br * (1 - 0.65 * Math.min(1, fray));
        if (has) { push(prev, prevS, ph, prevB, t.part, prevD); push(p, u * t.len, ph, b, t.part, d); }
        if (R() < (lite ? 0.07 : 0.035)) { SP.p3(p.x, p.y, p.z); SA.p3(R() * 6.28, b, t.part); }
        prev.copy(p); prevD.copy(d); prevS = u * t.len; prevB = b; has = true;
      }
    };
    for (const t of tubes) {
      t.len = t.curve.getLength();
      const K0 = t.K ?? (t.r < 2.5 ? 6 : Math.round(Math.min(30, Math.max(12, t.r * 3.4)))), K = lite ? Math.ceil(K0 / 3) : K0;
      for (let k = 0; k < K; k++) {
        const r0 = t.shell ? t.r * (0.86 + R() * 0.14) : t.r * Math.sqrt(R()) * 0.85, core = t.shell ? 0.6 : 1 - r0 / t.r;
        const ext = t.crisp || t.closed ? 0 : 0.06;
        strand(t, r0, R() * 6.28, (R() < 0.5 ? -1 : 1) * (t.shell ? 0.004 + R() * 0.01 : 0.015 + R() * 0.03), R() * 6.28,
          (0.12 + core * 0.3) * (0.6 + R() * 0.4) * (t.w ?? 1) * (lite ? 2 : 1), -R() * ext, 1 + R() * ext,
          t.crisp ? { a: 0, c: 0, w: 1, f: t.r * 0.25 } : { a: R() < 0.3 ? t.r * (0.8 + R() * 1.4) : 0, c: R(), w: 0.05 + R() * 0.08, f: t.r * (1.2 + R() * 2.8) });
      }
    }
    // dots and their neural web
    const DP = floats(), DC = floats(), DA = floats(), WP = floats(), WC = floats(), WA = floats();
    for (const g of dotGroups) {
      const pts = g.pts, n = pts.length;
      for (const q of pts) { DP.p3(q[0], q[1], q[2]); DC.p3(q[3], q[4], q[5]); DA.p2(g.part, R()); }
      if (!g.web || n < 2) continue;
      const [dmin, dmax, count] = g.web, wc = g.webColor;
      for (let m = 0, M = Math.round(count * (lite ? 0.35 : 1)); m < M; m++) {
        const a = pts[(R() * n) | 0];
        for (let k = 0; k < 16; k++) {
          const b = pts[(R() * n) | 0], dd = Math.hypot(a[0] - b[0], a[1] - b[1], a[2] - b[2]);
          if (dd > dmin && dd < dmax) {
            const s = 0.35 + R() * 0.65;
            WP.p3(a[0], a[1], a[2]); WP.p3(b[0], b[1], b[2]);
            WC.p3(wc.r * s, wc.g * s, wc.b * s); WC.p3(wc.r * s, wc.g * s, wc.b * s); WA.p2(g.part, g.part);
            break;
          }
        }
      }
    }
    const group = new THREE.Group(), geos = [];
    const mk = (attrs, mat, Kind) => {
      const g = new THREE.BufferGeometry();
      for (const [k, a, n] of attrs) g.setAttribute(k, new THREE.BufferAttribute(a, n));
      if (!g.attributes.position.count) { g.dispose(); return; }
      geos.push(g); const o = new Kind(releaseAfterUpload(g), mat); o.frustumCulled = false; group.add(o);
    };
    mk([['position', P.done(), 3], ['aDir', D.done(), 3], ['aA', A.done(), 4]], fiberMat, THREE.LineSegments);
    mk([['position', SP.done(), 3], ['aS', SA.done(), 3]], sparkMat, THREE.Points);
    mk([['position', WP.done(), 3], ['aCol', WC.done(), 3], ['aP', WA.done(), 1]], webMat, THREE.LineSegments);
    mk([['position', DP.done(), 3], ['aCol', DC.done(), 3], ['aD', DA.done(), 2]], dotMat, THREE.Points);
    const count = geos.reduce((s, g) => s + g.attributes.position.count, 0);
    return { group, count, dispose() { for (const g of geos) g.dispose(); } };
  }

  /** Dot sampler: palette color scaled like the brain's shell (0.14..0.5), times `gain`. */
  const dotColor = (R, pal, gain) => { const c = pal[(R() * pal.length) | 0], k = (0.14 + R() * 0.36) * gain; return [c.r * k, c.g * k, c.b * k]; };
  const COOL_C = COOL.map((c) => new THREE.Color(c)), WARM_C = WARM.map((c) => new THREE.Color(c)), HIPPO_C = HIPPO_WARM.map((c) => new THREE.Color(c));
  const WEB_COOL = new THREE.Color('#5aa8ff').multiplyScalar(0.2), WEB_WARM = new THREE.Color('#ffa070').multiplyScalar(0.24);
  const q = new THREE.Vector3();

  // ------------------------------------------------------------------ spinal column (rebuilt if the number of lumbar vertebrae changes)
  let column = null, builtNL = -1, lastSk = null;

  function build(sk) {
    fiberU.uCBot.value = sk.C_BOT; fiberU.uSpan.value = sk.T_LEN + sk.L_LEN; lastSk = sk;
    if (builtNL === sk.nL) return false;
    builtNL = sk.nL;
    if (column) { root.remove(column.group); column.dispose(); }
    const R = rng(20261219), tubes = [], groups = [];
    const dens = lite ? 0.35 : 1;
    sk.verts.forEach((v, i) => {
      const S = vertebraShape(v), part = v.part, { c, rb, h } = S.body, pts = [];
      const dot = (x, y, z, gain = 1.25) => pts.push([x, y, z, ...dotColor(R, COOL_C, gain)]);
      // body: wider than deep, with a waist; s in -1..1 from the lower to the upper end plate, k = 0..1 from the axis
      // (drawn in the vertebra's own frame, then tilted to follow the curve of the spine)
      const cL = untiltPoint(v, c), P0 = {}, onBody = (a, sy, k, out) => {
        const waist = 1 - 0.1 * (1 - sy * sy);
        return Object.assign(out, tiltPoint(v, { x: cL.x + Math.cos(a) * rb * 1.12 * waist * k, y: cL.y + sy * h, z: cL.z + Math.sin(a) * rb * 0.86 * waist * k }));
      };
      // body: a drum drawn by its rims (bright end plates, two faint contour rings), filled with the brain's grain
      for (const [dy, rw, K, w] of [[h, 0.09, 5, 1.6], [-h, 0.09, 5, 1.6], [h * 0.35, 0.05, 3, 0.35], [-h * 0.35, 0.05, 3, 0.35]]) {
        const ring = []; for (let k = 0; k < 12; k++) ring.push(onBody(k / 12 * Math.PI * 2, dy / h, 1, {}));
        tubes.push({ curve: curveOf(ring, true), r: Math.max(0.7, rb * rw), part, closed: true, K, w });
      }
      // arch around the cord, pedicles, processes
      const rr = Math.max(1.3, v.r * 0.17);
      tubes.push({ curve: curveOf(S.arch), r: rr, part, crisp: true, K: 10, w: 1.1 });
      for (const pd of S.pedicles) tubes.push({ curve: curveOf(pd), r: rr * 0.9, part, crisp: true, K: 6 });
      for (const tp of S.transverse) tubes.push({ curve: curveOf(tp), r: rr, part, crisp: true, K: 9, rf: (u) => 1 - 0.45 * u });
      tubes.push({ curve: curveOf(S.spinous), r: rr * 1.15, part, crisp: true, K: 10, rf: (u) => 1 - 0.5 * u });
      // the brain's grain on every surface: dots on the body (wall, end plates, a few inside) and along the processes
      const nb = Math.round((60 + rb * rb * 2.6) * dens);
      for (let k = 0; k < nb; k++) {
        const a = R() * Math.PI * 2, t = R();
        const o = t < 0.55 ? onBody(a, R() * 2 - 1, 1, P0) : t < 0.9 ? onBody(a, R() < 0.5 ? -1 : 1, Math.sqrt(0.2 + 0.8 * R()), P0) : onBody(a, (R() * 2 - 1) * 0.9, Math.sqrt(R()) * 0.9, P0);
        dot(o.x, o.y, o.z, t < 0.9 ? 1.5 : 0.8);
      }
      for (const pl of [S.arch, ...S.pedicles, ...S.transverse, S.spinous]) {
        const cv = curveOf(pl), m = Math.round(cv.getLength() * 2 * dens);
        for (let k = 0; k < m; k++) { const u = R(); around(cv, u, R() * 6.283, rr * (1 - 0.4 * u) * (0.5 + R() * 0.6), q); dot(q.x, q.y, q.z, 1.15); }
      }
      groups.push({ pts, part, web: [1.5, Math.max(5, v.r * 0.6), pts.length * 0.6], webColor: WEB_COOL });
      // disc above (between this body and the previous one): a thin, faint ring in the middle of the dark gap
      if (i) {
        const upB = vertebraShape(sk.verts[i - 1]).body, ym = cL.y + h + Math.max(1, v.sp - 2 * h) / 2, rd = (rb + upB.rb) / 2 * 0.9, disc = [];
        for (let k = 0, m = Math.round((10 + rd * 2) * dens); k < m; k++) {
          const a = R() * Math.PI * 2, rad = rd * (0.85 + 0.15 * R());
          const o = tiltPoint(v, { x: Math.cos(a) * rad, y: ym + (R() - 0.5) * 1.2, z: cL.z + Math.sin(a) * rad });
          disc.push([o.x, o.y, o.z, ...dotColor(R, COOL_C, 0.6)]);
        }
        groups.push({ pts: disc, part });
      }
    });
    // spinal cord: one bundle from the top of the brainstem down to the bottom of the canal
    const cord = curveOf(cordPoints(sk)), cpts = [];
    tubes.push({ curve: cord, r: 4.4, part: PART_CORD, K: 30, w: 0.85, rf: (u) => (u > 0.8 ? 1 - 0.8 * ((u - 0.8) / 0.2) ** 0.8 : 1) });   // thins out as its fibers become the filaments
    for (let k = 0, m = Math.round(cord.getLength() * 1.1 * dens); k < m; k++) { around(cord, R(), R() * 6.283, 2.5 + R() * 2.5, q); cpts.push([q.x, q.y, q.z, ...dotColor(R, COOL_C, 1)]); }
    groups.push({ pts: cpts, part: PART_CORD, web: [2, 10, cpts.length * 0.4], webColor: WEB_COOL });
    // tail end: like the cauda equina, the cord thins out and its fibers peel off one by one into a sheaf of
    // fiber-optic filaments that flare out, each with a glowing tip
    const T = tailEnd(sk), Dn = V3(T.dir), fd = new THREE.Vector3(), st = new THREE.Vector3(), tg = new THREE.Vector3(), tips = [];
    for (let i = 0, n = lite ? 40 : 150; i < n; i++) {
      const u0 = 0.8 + 0.2 * Math.sqrt(R());                    // where it leaves the cord (more near the end)
      around(cord, u0, R() * 6.283, 1 + R() * 2.5, st); cord.getTangentAt(u0, tg);
      do { fd.set(R() * 2 - 1, R() * 2 - 1, R() * 2 - 1); } while (fd.lengthSq() > 1);
      fd.multiplyScalar(0.55 + (u0 - 0.8) * 2).add(Dn).normalize();
      const L = 50 + R() * 120, pts = [st.clone()];
      for (const u of [0.25, 0.6, 1]) {
        const o = st.clone().addScaledVector(tg, L * 0.3 * Math.min(u, 0.4)).addScaledVector(fd, L * u * 0.85);
        o.y -= L * 0.2 * u * u;    // the long ones droop a little
        pts.push(o);
      }
      tubes.push({ curve: new THREE.CatmullRomCurve3(pts, false, 'centripetal'), r: 0.4, part: PART_CORD, K: 1, crisp: true, w: 2.2 + R() * 1.6 });
      const tip = pts[3], warm = R() < 0.25;
      tips.push([tip.x, tip.y, tip.z, ...dotColor(R, warm ? WARM_C : COOL_C, 6)]);
      for (let k = 0; k < 2; k++) { const u = 0.5 + R() * 0.45; tips.push([st.x + (tip.x - st.x) * u, st.y + (tip.y - st.y) * u, st.z + (tip.z - st.z) * u, ...dotColor(R, COOL_C, 1.1)]); }
    }
    groups.push({ pts: tips, part: PART_CORD });
    column = bake(4242, tubes, groups);
    root.add(column.group);
    return true;
  }

  // ------------------------------------------------------------------ static: the cord fanning out in the brain, the two hippocampi and their fornix
  const hippo = [-1, 1].map((s) => ({ side: s, curve: curveOf(hippoPoints(s)), fornix: curveOf(fornixPoints(s)), part: PART_HIPPO[s < 0 ? 0 : 1] }));
  const RMAX = 9.6;
  const hippoR = (u) => hippoRadius(u) * (1 + (u < 0.32 ? 0.13 * Math.sin(u * 70) * (1 - u / 0.32) : 0));   // digitations on the head
  const brainStuff = (() => {
    const R = rng(777), tubes = [], groups = [], dens = lite ? 0.3 : 1;
    // fan: fibers of the cord climb the brainstem, pass by the hub and spread inside the brain
    const STEM_B = { x: 0, y: -52, z: -40 }, d = new THREE.Vector3();
    for (let i = 0, n = lite ? 16 : 44; i < n; i++) {
      do { d.set(R() * 2 - 1, R() * 1.4 - 0.25, R() * 2 - 1); } while (d.lengthSq() > 1 || d.lengthSq() < 0.05);
      d.normalize();
      const s = brainSurface(d.x, d.y, d.z) * (0.5 + R() * 0.35), j = () => (R() - 0.5) * 6;
      const end = { x: BRAIN_C.x + d.x * s, y: BRAIN_C.y + d.y * s, z: BRAIN_C.z + d.z * s };
      const mid = { x: BRAIN_HUB.x + d.x * 30 + j(), y: BRAIN_HUB.y - 10 + d.y * 16, z: BRAIN_HUB.z + d.z * 26 + j() };
      tubes.push({ curve: curveOf([{ x: STEM_B.x + j() * 0.4, y: STEM_B.y, z: STEM_B.z + j() * 0.4 }, { x: j() * 0.8, y: -10, z: -34 + j() * 0.5 }, { x: j(), y: 14, z: -26 + j() }, mid, end]),
        r: 1.6, part: PART_CORD, K: 2, w: 0.25 + R() * 0.2 });
    }
    // hippocampus: thick rope of warm strands (swollen, digitated head, thin tail), dense warm dots, web
    for (const H of hippo) {
      tubes.push({ curve: H.curve, r: RMAX, part: H.part, K: 22, rf: (u) => hippoR(u) / RMAX, crisp: true, w: 0.7 });
      tubes.push({ curve: H.curve, r: RMAX, part: H.part, K: 12, rf: (u) => hippoR(u) / RMAX, shell: true, crisp: true, w: 0.75 });
      tubes.push({ curve: H.fornix, r: 2.4, part: H.part, K: 8, rf: (u) => 1 - 0.4 * u, crisp: true, w: 0.6 });
      const pts = [];
      for (let k = 0, m = Math.round(1500 * dens); k < m; k++) {
        const u = R(), shell = R() < 0.8, rad = hippoR(u) * (shell ? 0.92 + R() * 0.14 : Math.sqrt(R()) * 0.9);
        around(H.curve, u, R() * 6.283, rad, q); pts.push([q.x, q.y, q.z, ...dotColor(R, HIPPO_C, shell ? 1.15 : 0.55)]);
      }
      for (let k = 0, m = Math.round(320 * dens); k < m; k++) {
        const u = R(); around(H.fornix, u, R() * 6.283, 2.4 * (1 - 0.4 * u) * (0.7 + R() * 0.5), q); pts.push([q.x, q.y, q.z, ...dotColor(R, HIPPO_C, 1.3)]);
      }
      groups.push({ pts, part: H.part, web: [2, 12, 600], webColor: WEB_WARM });
    }
    const baked = bake(99, tubes, groups); root.add(baked.group);
    return baked;
  })();

  /** Brightness of each part according to the number of projects (vertebrae without a project: unlit). */
  function setParts(sk) {
    for (let i = 0; i < PART_CORD; i++) parts[i].x = 0;
    for (const v of sk.verts) parts[v.part].x = v.kind === 'C' ? CERVICAL : v.project >= 0 ? 1 : VERT_OFF;
    parts[PART_CORD].x = 1; for (const i of PART_HIPPO) parts[i].x = HIPPO_BRIGHT;
  }
  /** Flash of a part (vertebra, cord, hippocampus) in the event's color. */
  function flash(part, color, amount = 1) {
    if (!(part >= 0 && part < PARTS)) return;
    partFlash[part] = Math.max(partFlash[part], amount);
    if (color) fiberU.uFlash.value.copy(color);
    partWorked[part] = clock;
  }
  /** Hover: a project's parts slightly brighter. */
  function hover(list) {
    for (const P of parts) P.z = 0; hoveredPart = -1;
    for (const i of list || []) if (i >= 0 && i < PARTS) { parts[i].z = 1; hoveredPart = i; }
  }
  /** Part of the hippocampus that carries a run. */
  const hippoPart = (run) => PART_HIPPO[run.side < 0 ? 0 : 1];

  // ------------------------------------------------------------------ memory beads on the hippocampus
  const H_OF = (run) => hippo[run.side < 0 ? 0 : 1];
  /** Position of the bead in slot `slot` of a project's run (on the surface of the hippocampus). */
  function beadPosition(run, slot, out) {
    const { u, ang } = beadSlot(run, slot);
    return around(H_OF(run).curve, u, ang, hippoR(u) + 1.8, out);
  }
  /** Path from the hub to a bead: down the fornix, then along the hippocampus from its tail. */
  function beadPath(run, slot) {
    const H = H_OF(run), { u } = beadSlot(run, slot), pts = [];
    for (let k = 1; k >= 0; k -= 0.125) pts.push(H.fornix.getPointAt(k));
    for (let k = 0.97; k > u; k -= 0.06) pts.push(H.curve.getPointAt(k));
    return pts;
  }
  /** Hover points of a project: its vertebra (body, arch, processes). */
  function pickPoints(anchor) {
    const S = vertebraShape(anchor.vert), out = [], c = S.body.c;
    for (let k = 0; k < 8; k++) { const a = k / 8 * Math.PI * 2; out.push(new THREE.Vector3(c.x + Math.cos(a) * S.body.rb, c.y, c.z + Math.sin(a) * S.body.rb)); }
    for (const pl of [S.arch, ...S.transverse, S.spinous]) for (const p of pl) out.push(V3(p));
    return out;
  }
  const labelAnchor = (anchor) => V3(vertebraShape(anchor.vert).transverse[1][1]);

  // ------------------------------------------------------------------ Claude's spot: the mascot (if any), at the base of the brain, with its halo (CLAUDE.md loaded)
  const CLAUDE_BASE = new THREE.Vector3(0, -70, -28);
  const glowSprite = (color, opacity, scale) => { const s = new THREE.Sprite(new THREE.SpriteMaterial({ map: glowMap, color, transparent: true, opacity, blending: THREE.AdditiveBlending, depthWrite: false })); s.scale.setScalar(scale); return s; };
  // The pixel mascot is no longer drawn on the neck (it clashed with the fiber style and read as the pivot):
  // the faces live in the Faces tab. The spec is ignored; the CLAUDE.md halo now flashes on the brain hub.
  void initialMascot;
  let mascot = createMascot(THREE, null, { scale: CLAUDE_SCALE * 0.72 }); mascot.object3d.position.copy(CLAUDE_BASE); root.add(mascot.object3d);
  /** Swaps the mascot live (MascotDto or null = nothing drawn). */
  function setMascot(spec) { void spec; }
  const halo = glowSprite('#ff6a4a', 0, CLAUDE_SCALE * 0.9); halo.renderOrder = 2; halo.position.copy(BRAIN_HUB); root.add(halo);
  const claudeGlow = glowSprite(MASCOT_GLOW, 0.08, CLAUDE_SCALE * 1.4); claudeGlow.position.copy(CLAUDE_BASE); root.add(claudeGlow);
  claudeGlow.visible = false;
  let pulsePh = 0, haloFlash = 0;
  const haloBase = new THREE.Color('#ff6a4a'), haloCol = new THREE.Color();
  /** Glow of Claude's halo (CLAUDE.md loaded: semantics of the former collar). */
  function flashHalo(color) { haloFlash = 1; haloCol.copy(color || haloBase); }

  // ------------------------------------------------------------------ project tags beside the vertebrae, context under the tail
  // Full view only. Tags never overlap (layoutLabels, one column per side); a budget that grows with the spine's
  // size on screen keeps the busiest / most recently active projects at the overview distance, the hovered one
  // always; the others show on hover.
  const withLabels = !lite && !!labelHost && !!camera;
  const SVGNS = 'http://www.w3.org/2000/svg', CTX_COL = { ok: '#5fe8d8', warm: '#ffb347', full: '#ff5a3a' };
  let tagList = [], tags = [], groupList = [], groupTags = [], svg = null, ctxEl = null, lastCtxText = '', ctxState = null, ctxShockT = -1, hoveredPart = -1, clock = 0;
  const partWorked = new Float64Array(PARTS).fill(-1e9);
  if (withLabels) {
    svg = document.createElementNS(SVGNS, 'svg');
    Object.assign(svg.style, { position: 'absolute', left: '0', top: '0', width: '100%', height: '100%', overflow: 'visible', pointerEvents: 'none' });
    labelHost.appendChild(svg);
    ctxEl = document.createElement('div'); ctxEl.className = 'mc-lbl mc-ctx'; labelHost.appendChild(ctxEl);
  }
  /** Projects of the column (overview.js, after each layout). list: [{ part, vert, label, count }]. */
  function setLabels(list) {
    tagList = (list || []).filter((p) => p && p.vert && p.label);
    if (!withLabels) return;
    while (tags.length < tagList.length) {
      const el = document.createElement('div'); el.className = 'mc-lbl mc-const';
      Object.assign(el.style, { textAlign: 'left', whiteSpace: 'nowrap', lineHeight: '1', display: 'none' });
      const name = document.createElement('b'), count = document.createElement('i');
      name.style.display = 'inline'; count.style.display = 'inline'; count.style.marginLeft = '0.6em';
      el.append(name, count);
      const lead = document.createElementNS(SVGNS, 'polyline');
      lead.setAttribute('fill', 'none'); lead.setAttribute('stroke', '#7fb5d8'); lead.setAttribute('stroke-width', '1'); lead.style.display = 'none';
      labelHost.appendChild(el); svg.appendChild(lead);
      tags.push({ el, name, count, lead, shown: false });
    }
    while (tags.length > tagList.length) { const T = tags.pop(); T.el.remove(); T.lead.remove(); }
    tagList.forEach((p, i) => { tags[i].name.textContent = p.label; tags[i].count.textContent = Number(p.count) > 0 ? String(p.count) : ''; });
    // folder groups (level 1 of the tree): runs of 2+ consecutive vertebrae with the same group get a marker on the
    // left, a thin bracket along the run and the group's name where it starts
    groupList = [];
    tagList.forEach((p, i) => {
      const g = p.tree && !p.tree.own ? p.tree.group : null, last = groupList[groupList.length - 1];
      if (g && last && last.key === g.key && last.to === i - 1) last.to = i;
      else if (g) groupList.push({ key: g.key, label: g.label, path: g.path || g.label, from: i, to: i });
    });
    groupList = groupList.filter((G) => G.to > G.from);
    while (groupTags.length < groupList.length) {
      const el = document.createElement('div'); el.className = 'mc-lbl mc-branch';
      Object.assign(el.style, { whiteSpace: 'nowrap', display: 'none' });
      const line = document.createElementNS(SVGNS, 'polyline');
      line.setAttribute('class', 'mc-branch-line'); line.setAttribute('fill', 'none'); line.setAttribute('stroke', '#8fa6bf'); line.setAttribute('stroke-width', '1'); line.setAttribute('stroke-opacity', '0.35'); line.style.display = 'none';
      labelHost.appendChild(el); svg.appendChild(line);
      groupTags.push({ el, line });
    }
    while (groupTags.length > groupList.length) { const T = groupTags.pop(); T.el.remove(); T.line.remove(); }
    groupList.forEach((G, k) => { groupTags[k].el.textContent = G.label; groupTags[k].el.title = G.path; });
  }
  /** Context window (context-meter.js state, or null): a line of text under the tail. */
  function setContext(state, compacted) { ctxState = state; if (compacted) ctxShockT = 0; }
  const scrP = new THREE.Vector3();
  const toScreen = (p, W, H) => { scrP.set(p.x, p.y, p.z).project(camera); return scrP.z > 1 ? null : { x: (scrP.x + 1) / 2 * W, y: (1 - scrP.y) / 2 * H }; };
  const hideTag = (T) => { if (T.shown) { T.el.style.display = 'none'; T.lead.style.display = 'none'; T.shown = false; } };
  function placeLabels() {
    if (!withLabels) return;
    const { W, H } = viewport ? viewport() : { W: 1, H: 1 };
    const items = [], at = [];
    let y0 = Infinity, y1 = -Infinity;
    tagList.forEach((p, i) => {
      const S = vertebraShape(p.vert), c = toScreen(S.body.c, W, H);
      if (!c) return;
      const tips = S.transverse.map((pl) => toScreen(pl[pl.length - 1], W, H));
      at[i] = { c, tips }; y0 = Math.min(y0, c.y); y1 = Math.max(y1, c.y);
    });
    const budget = spineLabelBudget(y1 - y0, tagList.length);
    tagList.forEach((p, i) => {
      const A = at[i]; if (!A) return;
      const hot = p.part === hoveredPart ? 1e7 : 0, recent = clock - partWorked[p.part] < 90 ? 1e4 + partWorked[p.part] : 0;
      items.push({ id: i, y: A.c.y, side: i % 2 ? 1 : -1, priority: hot + recent + (Number(p.count) || 0) * 10 - i * 0.01 });
    });
    const shown = topByPriority(items, budget);
    // group names: in the left column, above the tags, at the first vertebra of their run
    const gItems = groupList.map((G, k) => (at[G.from] ? { id: `g${k}`, y: at[G.from].c.y, side: -1, priority: 1e8 } : null)).filter(Boolean);
    const fs = Math.max(9.5, Math.min(12, 10 + (y1 - y0) / 300));
    const placed = new Map(layoutLabels([...gItems, ...shown], { top: 12, bottom: H - 12, minGap: fs * 1.45, margin: 0 }).map((o) => [o.id, o]));
    const tipOf = (A, side) => Math.max(6, ...A.tips.filter(Boolean).map((t) => side * (t.x - A.c.x)));
    groupTags.forEach((T, k) => {
      const G = groupList[k], o = placed.get(`g${k}`), run = at.slice(G.from, G.to + 1).filter(Boolean);
      if (!o || !run.length) { T.el.style.display = 'none'; T.line.style.display = 'none'; return; }
      // the bracket: just outside the left transverse processes, from the first to the last vertebra of the run
      // (neighbouring brackets alternate their offset and stop short of each other, so each run reads on its own)
      const bx = Math.min(...run.map((A) => A.c.x - tipOf(A, -1))) - 12 - (k % 2) * 5, ya = run[0].c.y - 3, yb = run[run.length - 1].c.y + 3;
      T.line.style.display = '';
      T.line.setAttribute('points', `${(bx + 7).toFixed(1)},${ya.toFixed(1)} ${bx.toFixed(1)},${ya.toFixed(1)} ${bx.toFixed(1)},${yb.toFixed(1)} ${(bx + 7).toFixed(1)},${yb.toFixed(1)}`);
      const x = run[0].c.x - tipOf(run[0], -1) - 26;
      T.el.style.display = 'block'; T.el.style.left = x + 'px'; T.el.style.top = o.y + 'px';
      T.el.style.transform = 'translate(-100%,-50%)'; T.el.style.fontSize = (fs * 0.85).toFixed(1) + 'px';
    });
    tags.forEach((T, i) => {
      const o = placed.get(i), A = at[i];
      if (!o || !A) { hideTag(T); return; }
      // x: beyond the vertebra's transverse process on that side; the leader ends at its tip
      const tipX = tipOf(A, o.side);
      const ax = A.c.x + o.side * tipX, x = A.c.x + o.side * (tipX + 26);
      T.el.style.display = 'block'; T.lead.style.display = ''; T.shown = true;
      T.el.style.left = x + 'px'; T.el.style.top = o.y + 'px';
      T.el.style.transform = o.side > 0 ? 'translate(0,-50%)' : 'translate(-100%,-50%)';
      T.el.style.fontSize = fs.toFixed(1) + 'px';
      const p = tagList[i], hot = p.part === hoveredPart || clock - partWorked[p.part] < 6;
      T.el.style.opacity = hot ? '1' : '0.72';
      const xe = x - o.side * 3;
      T.lead.setAttribute('points', `${xe.toFixed(1)},${o.y.toFixed(1)} ${(ax + o.side * 3).toFixed(1)},${o.anchor.toFixed(1)}`);
      T.lead.setAttribute('stroke-opacity', hot ? '0.75' : '0.3');
    });
    if (ctxEl) {
      const T = lastSk ? tailEnd(lastSk) : null;
      const s = T ? toScreen({ x: T.p.x + T.dir.x * 40, y: T.p.y + T.dir.y * 40, z: T.p.z + T.dir.z * 40 }, W, H) : null;
      if (!s) ctxEl.style.display = 'none';
      else {
        ctxEl.style.display = 'block'; ctxEl.style.left = s.x + 'px'; ctxEl.style.top = s.y + 'px';
        const text = contextText(ctxState) + (ctxState && ctxShockT >= 0 && ctxShockT < 2.5 ? ' · COMPACTED' : '');
        if (text !== lastCtxText) { ctxEl.textContent = text; lastCtxText = text; }
        ctxEl.style.color = ctxState && ctxState.certain !== false ? CTX_COL[levelOf(ctxState.fill)] : '#8fa6bf';
      }
    }
  }

  // ------------------------------------------------------------------ loop
  function update(dt, t, activity) {
    fiberU.uTime.value = t; clock += dt;
    if (ctxShockT >= 0) { ctxShockT += dt; if (ctxShockT > 2.6) ctxShockT = -1; }
    let busy = false;
    for (let i = 0; i < PARTS; i++) {
      if (partFlash[i] > 0) { partFlash[i] = Math.max(0, partFlash[i] - dt * 1.1); busy = true; }
      parts[i].y = partFlash[i];
    }
    // slow double pulse of the mascot's halo, a little faster after activity
    pulsePh += dt * (64 + Math.min(1.5, activity) * 50) / 60;
    const p = pulsePh % 1, b = bump(p, 0.06, 0.035) + 0.6 * bump(p, 0.24, 0.035), act = Math.min(1, activity);
    mascot.update(dt, act);
    halo.visible = haloFlash > 0.01;   // only while CLAUDE.md flashes
    haloFlash = Math.max(0, haloFlash - dt * 0.8);
    halo.scale.setScalar(CLAUDE_SCALE * (0.75 + 0.35 * b + haloFlash * 0.6)); halo.material.opacity = 0.03 + 0.06 * b + act * 0.05 + haloFlash * 0.4;
    halo.material.color.copy(haloBase).lerp(haloCol, haloFlash);
    claudeGlow.material.opacity = 0.05 + 0.06 * b + act * 0.08;
    placeLabels();
    return busy || haloFlash > 0 || ctxShockT >= 0;
  }
  /** Drawing-buffer height in pixels: point sizes follow it, like the brain's PointsMaterial. */
  function setViewport(heightPx) { fiberU.uScale.value = Math.max(1, heightPx) / 2; }

  function dispose() {
    if (column) column.dispose();
    brainStuff.dispose();
    for (const m of [fiberMat, sparkMat, dotMat, webMat, halo.material, claudeGlow.material]) m.dispose();
    mascot.dispose();
    for (const T of tags) { T.el.remove(); T.lead.remove(); } tags = [];
    for (const T of groupTags) { T.el.remove(); T.line.remove(); } groupTags = [];
    if (svg) svg.remove();
    if (ctxEl) ctxEl.remove();
  }

  return {
    object3d: root, tags: withLabels, hop: () => mascot.hop(), setMascot, build, setParts, flash, hover, hippoPart, flashHalo,
    beadPosition, beadPath, pickPoints, labelAnchor, setLabels, setContext, update, setViewport, dispose,
    get vertexCount() { return (column ? column.count : 0) + brainStuff.count; },
  };
}
