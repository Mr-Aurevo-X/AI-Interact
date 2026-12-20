// Shared shaders of the "Helix" overview style. Static geometry, animation by uniforms only.
//
// Ribbons: every branch, axon, backbone or base pair is a chain of camera-facing quads with a width in world units
// (tapering from one end to the other), widened to at least uMinPx pixels and dimmed in proportion when thinner, so
// far-away fibres fade instead of aliasing. Each quad: 4 vertices (two per end, sides -1 / +1), 6 indices.
//   aS (vec4: side, width, direction sign, core): the vertex shader expands the quad across the segment's direction.
//
// Neurons (world positions):
//   ribbons position, aO (other end), aS, aC (vec3), aN (vec4: q = signed arc from the soma (dendrites < 0, axon > 0),
//           fire delay, lobe, seed)
//   points  position, aC (vec3), aQ (vec4: size in world units, shape, lobe, seed), aT (vec2: q, fire delay)
//   point shapes: 0 soma (hot core, membrane, halo), 1 synapse spark (core and four spikes), 2 soft dot
//   An action potential (uFire[lobe] = seconds since it fired, < 0 = none) travels dendrites -> soma -> axon in every
//   neuron of the lobe, each neuron later the farther it is from the hub. At rest: slow breathing only.
// Nerves (world positions, a slow sway that grows with the distance from the trunk top, helix-layout.js NERVE_GLSL):
//   ribbons position, aO, aS, aC, aB (vec3: path coordinate, first and last leaf rank of the branch), aK (vec3: channel,
//           seed, pulse gain)
//   points  position, aC, aB, aQ (vec4: size, shape, channel, seed)
//   uG[ch] = (gain, flash, hover, -) per ganglion; uHit[k] = (rest position, strength) flares a soma;
//   uPulse[k] = (front, leaf rank, strength, width): an action potential running only the branches to that leaf.
import { NERVE_GLSL } from './helix-layout.js';

export const NG = 50;             // gene channels (the last one: no gene)
export const NO_GENE = NG - 1;
const additive = (THREE) => ({ transparent: true, depthWrite: false, blending: THREE.AdditiveBlending });
const twoSided = (THREE) => ({ ...additive(THREE), side: THREE.DoubleSide });

// camera-facing quad across the segment P -> O (view space), at least uMinPx wide; out: fade (< 1 when sub-pixel)
const RIBBON = `uniform float uScale; uniform float uMinPx;
  vec4 ribbon(vec4 mv, vec3 o, vec4 S, out float fade){
    vec3 dir=(o-mv.xyz)*S.z; vec3 pp=cross(dir, mv.xyz); float pl=length(pp);
    vec3 perp=pl>1e-6 ? pp/pl : vec3(1.,0.,0.);
    float px=S.y*uScale/max(1.,-mv.z); fade=clamp(px/uMinPx,0.,1.);
    float w=S.y*max(1.,uMinPx/max(px,1e-3));
    mv.xyz+=perp*S.x*w*.5; return mv; }`;
// tube profile across the ribbon: a bright core, soft edges
const RIBBON_FS = `varying vec3 vC; varying float vS; varying float vCore;
  void main(){ float s=abs(vS); float a=(1.-s*s)*(.5+.5*exp(-s*s*5.))+vCore*exp(-s*s*14.);
    gl_FragColor=vec4(vC*a,1.); }`;

export function neuronUniforms(THREE) {
  return {
    uTime: { value: 0 }, uScale: { value: 400 }, uMinPx: { value: 1.25 }, uAct: { value: 0 }, uMood: { value: new THREE.Color('#38e8ff') },
    uFire: { value: [-1, -1, -1, -1, -1] }, uFireCol: { value: Array.from({ length: 5 }, () => new THREE.Color('#ff5ad8')) },
  };
}
// wave of a neuron: brightness at signed arc q; the front starts at the dendrite tips, crosses the soma, runs the axon
const WAVE = `uniform float uFire[5]; uniform vec3 uFireCol[5];
  float wave(float q, float delay, float lobe, out vec3 col){ int L=int(lobe+.5); col=uFireCol[L]; if(L>3) return 0.; float f=uFire[L];
    if(f<0.) return 0.; float tn=f-delay; if(tn<0.) return 0.;
    float front=-34.+tn*90.; float k=exp(-pow((q-front)/5.,2.))+.3*exp(-pow((q-front+11.)/9.,2.));
    return k*(1.-smoothstep(1.7,2.5,f)); }`;

export function neuronRibbonMaterial(THREE, U, { farK = 650 } = {}) {
  return new THREE.ShaderMaterial({ uniforms: U, ...twoSided(THREE),
    vertexShader: `uniform float uTime; ${RIBBON} ${WAVE}
      attribute vec3 aO; attribute vec4 aS; attribute vec3 aC; attribute vec4 aN; varying vec3 vC; varying float vS; varying float vCore;
      void main(){ vec4 mv=modelViewMatrix*vec4(position,1.); vec3 o=(modelViewMatrix*vec4(aO,1.)).xyz; float fade;
        mv=ribbon(mv,o,aS,fade); vec3 fc; float w=wave(aN.x,aN.y,aN.z,fc);
        float br=.86+.14*sin(uTime*.45+aN.w*6.283);
        vC=(aC*br*(1.+w*.8)+fc*w*.55)*fade*clamp(${farK.toFixed(1)}/-mv.z,.5,1.); vS=aS.x; vCore=aS.w;
        gl_Position=projectionMatrix*mv; }`,
    fragmentShader: RIBBON_FS });
}
export function neuronLineMaterial(THREE, U, { farK = 600 } = {}) {
  return new THREE.ShaderMaterial({ uniforms: U, ...additive(THREE),
    vertexShader: `uniform float uTime; ${WAVE}
      attribute vec3 aC; attribute vec4 aN; varying vec3 vC;
      void main(){ vec4 mv=modelViewMatrix*vec4(position,1.); vec3 fc; float w=wave(aN.x,aN.y,aN.z,fc);
        vC=(aC*(1.+w*.6)+fc*w*.12)*clamp(${farK.toFixed(1)}/-mv.z,.45,1.);
        gl_Position=projectionMatrix*mv; }`,
    fragmentShader: 'varying vec3 vC; void main(){ gl_FragColor=vec4(vC,1.); }' });
}
export function neuronPointMaterial(THREE, U, { farK = 700 } = {}) {
  return new THREE.ShaderMaterial({ uniforms: U, ...additive(THREE),
    vertexShader: `uniform float uTime; uniform float uScale; ${WAVE}
      attribute vec3 aC; attribute vec4 aQ; attribute vec2 aT; varying vec3 vC; varying float vShape;
      void main(){ vec4 mv=modelViewMatrix*vec4(position,1.); vec3 fc; float w=wave(aT.x,aT.y,aQ.z,fc);
        float br=.8+.2*sin(uTime*(.3+aQ.w*.35)+aQ.w*40.);
        float sp=aQ.y>.5&&aQ.y<1.5 ? 1.+w*1.4 : 1.+w*.35;
        vC=(aC*br*(1.+w*.6)+fc*w*(aQ.y<.5?.5:.8))*clamp(${farK.toFixed(1)}/-mv.z,.5,1.); vShape=aQ.y;
        gl_PointSize=max(1.,aQ.x*sp*uScale/-mv.z); gl_Position=projectionMatrix*mv; }`,
    fragmentShader: `varying vec3 vC; varying float vShape;
      void main(){ vec2 q=gl_PointCoord-.5; float d=length(q)*2., a;
        if(vShape<.5){ a=exp(-d*d*22.)*1.3+smoothstep(.5,.36,d)*.35+exp(-d*d*3.5)*.16; }
        else if(vShape<1.5){ vec2 r=abs(q)*2.; a=exp(-d*d*30.)+(exp(-r.x*18.)*exp(-r.y*2.6)+exp(-r.y*18.)*exp(-r.x*2.6))*.45*(1.-d); }
        else { a=pow(max(0.,1.-d),2.2); }
        if(a<.01) discard; gl_FragColor=vec4(vC*a,1.); }` });
}

export function nerveUniforms(THREE) {
  return {
    uTime: { value: 0 }, uScale: { value: 400 }, uMinPx: { value: 1.25 }, uAct: { value: 0 },
    uG: { value: Array.from({ length: NG }, () => new THREE.Vector4(1, 0, 0, 0)) }, uGCol: { value: new THREE.Color('#ffd27a') },
    uHit: { value: Array.from({ length: 4 }, () => new THREE.Vector4(0, 0, 0, 0)) }, uHitCol: { value: Array.from({ length: 4 }, () => new THREE.Color('#ffffff')) },
    uPulse: { value: Array.from({ length: 4 }, () => new THREE.Vector4(0, -1, 0, 7)) }, uPulseCol: { value: Array.from({ length: 4 }, () => new THREE.Color('#ffffff')) },
  };
}
// channel light (gain, flash, hover), soma flare (uHit: rest position + strength), action potentials along one path
const NCH = `uniform vec4 uG[${NG}]; uniform vec3 uGCol; uniform vec4 uHit[4]; uniform vec3 uHitCol[4]; uniform vec4 uPulse[4]; uniform vec3 uPulseCol[4];
  vec3 nvLight(vec3 c, float ch){ vec4 g=uG[int(ch+.5)]; float f=clamp(g.y,0.,1.); float lum=max(c.r,max(c.g,c.b));
    return c*g.x*(1.+g.z*1.3)*(1.+f*1.1)+uGCol*lum*f*.9; }
  vec3 nvHit(vec3 p, out float near){ vec3 o=vec3(0.); near=0.;
    for(int k=0;k<4;k++){ float h=uHit[k].w; if(h<=0.) continue; float d=length(p-uHit[k].xyz);
      float e=exp(-d*d*.5)*h; near=max(near,e); o+=uHitCol[k]*(e*1.6+exp(-d*d*.012)*h*.25); }
    return o; }
  // B = (path coordinate, first, last leaf rank under this vertex): a pulse only runs the branches leading to its leaf
  vec3 nvPulse(vec3 B, out float on){ vec3 o=vec3(0.); on=0.;
    for(int k=0;k<4;k++){ vec4 P=uPulse[k]; if(P.z<=0.) continue; if(P.y<B.y-.5||P.y>B.z+.5) continue;
      float e=exp(-pow((B.x-P.x)/P.w,2.))+.35*exp(-pow((B.x-P.x+P.w*2.5)/(P.w*3.),2.))*step(B.x,P.x);
      on=max(on,e*P.z); o+=uPulseCol[k]*e*P.z; }
    return o; }`;

/** Nerve fibres, twigs, dendrites (world positions, swaying): position, aO, aS, aC, aB (path, rank lo, hi), aK (channel, seed, core gain). */
export function nerveRibbonMaterial(THREE, U, { farK = 900 } = {}) {
  return new THREE.ShaderMaterial({ uniforms: U, ...twoSided(THREE),
    vertexShader: `uniform float uTime; ${NERVE_GLSL} ${NCH} ${RIBBON}
      attribute vec3 aO; attribute vec4 aS; attribute vec3 aC; attribute vec3 aB; attribute vec3 aK; varying vec3 vC; varying float vS; varying float vCore;
      void main(){ vec3 sw=nvSway(position,aB.x,uTime);
        vec4 mv=modelViewMatrix*vec4(position+sw,1.); vec3 o=(modelViewMatrix*vec4(aO+nvSway(aO,aB.x,uTime),1.)).xyz; float fade;
        float on; vec3 pu=nvPulse(aB,on);
        vec4 S=aS; S.y*=1.+on*(aK.z>1.?2.6:aK.z>.6?1.2:.3);           // the action potential swells thin fibres
        mv=ribbon(mv,o,S,fade); fade=max(fade,min(1.,on*1.5));
        float br=.86+.14*sin(uTime*.42+aK.y*6.283);
        vC=(nvLight(aC*br,aK.x)*(1.+on*1.5)+pu*aK.z)*fade*clamp(${farK.toFixed(1)}/-mv.z,.45,1.); vS=aS.x; vCore=aS.w;
        gl_Position=projectionMatrix*mv; }`,
    fragmentShader: RIBBON_FS });
}
/**
 * Somas, capsule motes, myelin beads, glia (world positions, swaying): position, aC, aB, aQ (size, shape, channel, seed).
 * shapes: 0 soma (hot core, membrane, halo), 1 myelin bead (lit sphere), 2 soft dot, 3 ganglion glow (wide, faint).
 */
export function nervePointMaterial(THREE, U, { farK = 900 } = {}) {
  return new THREE.ShaderMaterial({ uniforms: U, ...additive(THREE),
    vertexShader: `uniform float uTime; uniform float uScale; ${NERVE_GLSL} ${NCH}
      attribute vec3 aC; attribute vec3 aB; attribute vec4 aQ; varying vec3 vC; varying float vShape;
      void main(){ vec4 mv=modelViewMatrix*vec4(position+nvSway(position,aB.x,uTime),1.);
        float br=.8+.2*sin(uTime*(.3+aQ.w*.4)+aQ.w*40.);
        float near, on; vec3 hi=nvHit(position,near); vec3 pu=nvPulse(aB,on);
        vec4 G=uG[int(aQ.z+.5)]; float fl=clamp(G.y,0.,1.);
        float sz=aQ.x*(1.+near*(aQ.y<.5?1.2:.3)+on*(aQ.y<.5?.5:.15)+(aQ.y>2.5?fl*.35:0.));
        vec3 gl=aQ.y>2.5 ? uGCol*fl*.3+aC*G.z*1.5 : vec3(0.);
        vC=(nvLight(aC*br,aQ.z)*(1.+on*1.2)+gl+hi*(aQ.y>2.5?.15:1.)+pu*(aQ.y>2.5?.1:.8))*clamp(${farK.toFixed(1)}/-mv.z,.5,1.); vShape=aQ.y;
        gl_PointSize=max(1.,sz*uScale/-mv.z); gl_Position=projectionMatrix*mv; }`,
    fragmentShader: `varying vec3 vC; varying float vShape;
      void main(){ vec2 q=gl_PointCoord-.5; float d=length(q)*2., a;
        if(vShape<.5){ a=exp(-d*d*22.)*1.3+smoothstep(.5,.36,d)*.35+exp(-d*d*3.5)*.16; }
        else if(vShape<1.5){ float z=sqrt(max(0.,1.-d*d)); a=smoothstep(1.,.85,d)*(.35+.65*z)*(.7+.3*smoothstep(.2,-.6,q.x+q.y)); }
        else if(vShape<2.5){ a=pow(max(0.,1.-d),2.2); }
        else { a=pow(max(0.,1.-d),1.6)*.5+smoothstep(1.,.9,d)*smoothstep(.7,.92,d)*.35; }
        if(a<.01) discard; gl_FragColor=vec4(vC*a,1.); }` });
}

/** Growing float buffers: named attributes, `line` pushes 2 vertices, `point` one. */
export function attrBuffers(spec) {
  const mk = () => { let a = new Float32Array(1 << 14), n = 0; return {
    push(v) { if (n + v.length > a.length) { const b = new Float32Array(Math.max(a.length * 2, n + v.length)); b.set(a); a = b; } for (let i = 0; i < v.length; i++) a[n++] = v[i]; },
    get length() { return n; }, done() { return a.slice(0, n); } }; };
  const A = {}; for (const k of Object.keys(spec)) A[k] = mk();
  let count = 0;
  return {
    /** values: { attr: [..] } for one vertex. */
    vertex(values) { for (const k in spec) A[k].push(values[k]); count++; },
    get count() { return count; },
    geometry(THREE) {
      if (!count) return null;
      const g = new THREE.BufferGeometry();
      for (const [k, n] of Object.entries(spec)) g.setAttribute(k, new THREE.BufferAttribute(A[k].done(), n));
      return g;
    },
  };
}

/**
 * Ribbon buffers: spec = per-end attributes (without aS), own -> other: the attribute that holds the end's position
 * and the one that receives the other end's (e.g. position -> aO, aH -> aHO; the other one takes the first
 * `size(other)` components). seg(a, b, wa, wb, core) adds one quad between ends a and b ({ attr: [..] } each).
 */
export function ribbonBuffers(spec, own, other, otherSize = 3) {
  const B = attrBuffers({ ...spec, [other]: otherSize, aS: 4 });
  let idx = new Uint32Array(1 << 14), ni = 0;
  const pushI = (...v) => { if (ni + v.length > idx.length) { const b = new Uint32Array(idx.length * 2); b.set(idx); idx = b; } for (const x of v) idx[ni++] = x; };
  return {
    seg(a, b, wa, wb, core = 0) {
      const base = B.count;
      for (const [v, o, w, sg] of [[a, b, wa, 1], [b, a, wb, -1]]) for (const side of [-1, 1]) {
        B.vertex({ ...v, [other]: o[own].slice(0, otherSize), aS: [side, w, sg, core] });
      }
      pushI(base, base + 1, base + 2, base + 2, base + 1, base + 3);
    },
    get count() { return B.count; },
    geometry(THREE) {
      const g = B.geometry(THREE); if (!g) return null;
      g.setIndex(new THREE.BufferAttribute(idx.slice(0, ni), 1));
      return g;
    },
  };
}
