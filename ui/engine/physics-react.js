// How the three physics styles answer the AI's work, shared by their cores (physics-core.js):
// - zones: each kind of action has its side of the picture, whatever the camera does: reading on the left, writing on
//   the right, commands at the bottom, thinking at the top; a memory starts from the centre;
// - a shock wave leaves that side at each action and crosses the look;
// - a strike runs from the centre to the file, then from the file to its project.
// Colours only replace colours (`react` keeps the light of what it paints), so nothing piles up to white.
import { BRAIN_C } from './brain-layout.js';

export const ZONES = ['read', 'write', 'bash', 'think', 'memory'];
export const ZONE_DIR = [[-1, 0.1], [1, 0.1], [0, -1], [0, 1], [0, 0]];
const THINK = '#8c7dff';                        // the thinking colour is nearly white: here it needs a hue
const FADE = 0.24, WAVE_GAP = 0.8, OLD = 9;     // zone light lost per second; at most one wave per kind every 0.8 s
/** Light of a zone from its level 0..1: stays full while actions follow each other, then goes out softly. */
export const zoneLight = (v) => { const k = Math.min(1, Math.max(0, v) * 1.5); return k * k * (3 - 2 * k); };

export const reactUniforms = (THREE) => ({
  uZ: { value: new Array(ZONES.length).fill(0) }, uAge: { value: new Array(ZONES.length).fill(OLD) },
  uZC: { value: ZONES.map(() => new THREE.Color('#7f9cff')) },
});
/** wash(p, R): rgb = colour, a = how much of it; `wave` is set to the part of the shock wave. R: radius of what is painted. */
export const REACT_GLSL = `uniform float uZ[5], uAge[5]; uniform vec3 uZC[5]; float wave=0.;
  vec4 wash(vec3 p, float R){ vec3 q=mat3(modelViewMatrix)*p/R, s=vec3(0.); float a=0., b=0.; wave=0.;
    for(int k=0;k<5;k++){ vec2 d=k==0?vec2(-1.,.1):k==1?vec2(1.,.1):k==2?vec2(0.,-1.):k==3?vec2(0.,1.):vec2(0.);
      float z=k<4?smoothstep(.08,.7,dot(q.xy,d))*uZ[k]*.85:0., f=length(q-vec3(d,0.))-uAge[k]*2.1, w=exp(-f*f*26.)*exp(-uAge[k]*1.1);
      float t=z+w, h=t*t*t*t; s+=uZC[k]*h; b+=h; a+=t; wave+=w; }      // the strongest colour wins: cyan and orange mixed are grey
    wave=min(1.,wave); return vec4(s/max(b,1e-9),min(1.,a)); }
  vec3 react(vec3 c, vec3 p, float R){ vec4 r=wash(p,R); float l=max(max(c.r,c.g),c.b); return mix(c*(1.-.45*uAct),r.rgb*l*1.35,r.a)*(1.+1.2*wave+.35*r.a); }\n`;

/** State of the zones. hit(kind, color): an action; step(dt): one frame. */
export function createZones(THREE, U) {
  const level = ZONES.map(() => 0), think = new THREE.Color(THINK);
  return {
    hit(kind, color) {
      const k = Math.max(0, ZONES.indexOf(kind)); level[k] = 1;
      U.uZC.value[k].copy(kind === 'think' || !color ? think : color);
      if (U.uAge.value[k] > WAVE_GAP) U.uAge.value[k] = 0;
      return U.uZC.value[k];
    },
    step(dt) {
      let busy = false;
      for (let k = 0; k < level.length; k++) {
        if (level[k] > 0) { level[k] = Math.max(0, level[k] - dt * FADE); busy = true; }
        U.uZ.value[k] = zoneLight(level[k]); U.uAge.value[k] = Math.min(OLD, U.uAge.value[k] + dt);
      }
      return busy;
    },
    /** The newest wave, 1 at its start. */
    kick: () => Math.exp(-Math.min(...U.uAge.value) * 2.6),
  };
}

const STRANDS = 9, STEPS = 56, POOL = 6, LIFE = 1.5;
// how a strike looks: an electric arc, a light wave, a plucked string
const SHAPE = {
  arc: 'float s=floor(uT*14.)+aK*7.; o=(vec2(vn(u*15.+s),vn(u*15.+s+91.))-.5)*22.*(.35+.65*aK)*e+(vec2(vn(u*48.+s*3.),vn(u*48.+s*3.+37.))-.5)*7.*e;',
  photon: 'float a=u*58.-uT*24.; o=vec2(sin(a),cos(a))*(3.+4.5*aK)*e;',
  string: 'float a=sin(u*15.708)*cos(uT*17.)*(aK*2.-1.)*15.*e; o=vec2(a,a*.35);',
};
/** Strikes: lines between two moving points. fire(from, to, color, delay): `from` and `to` fill a vector each frame. */
export function createStrikes(THREE, U, head, shape) {
  const root = new THREE.Group(), pos = [], aU = [], aK = [];
  for (let k = 0; k < STRANDS; k++) for (let i = 0; i < STEPS; i++) for (const j of [i, i + 1]) { pos.push(0, 0, 0); aU.push(j / STEPS); aK.push(k / (STRANDS - 1)); }
  const g = new THREE.BufferGeometry();
  g.setAttribute('position', new THREE.Float32BufferAttribute(pos, 3)); g.setAttribute('aU', new THREE.Float32BufferAttribute(aU, 1)); g.setAttribute('aK', new THREE.Float32BufferAttribute(aK, 1));
  const pool = Array.from({ length: POOL }, () => {
    const own = { uA: { value: new THREE.Vector3() }, uB: { value: new THREE.Vector3() }, uCol: { value: new THREE.Color() }, uLife: { value: 0 } };
    const m = new THREE.ShaderMaterial({ uniforms: { ...U, ...own }, transparent: true, depthWrite: false, depthTest: false, blending: THREE.AdditiveBlending,
      vertexShader: `${head} uniform vec3 uA, uB, uCol; uniform float uLife; attribute float aU, aK;
        float h1(float n){ return fract(sin(n*12.9898)*43758.5453); } float vn(float x){ float i=floor(x); return mix(h1(i),h1(i+1.),x-i); }
        void main(){ float u=aU, e=sin(u*3.14159); vec3 d=uB-uA; float L=length(d); d/=max(L,1e-3); vec3 n=normalize(cross(d,vec3(.13,.97,.2))), b=cross(d,n); vec2 o=vec2(0.); ${SHAPE[shape]}
        vec3 p=mix(uA,uB,u)+(n*o.x+b*o.y)*min(1.,L/70.); float at=uLife*3.4, on=step(u,at), tip=exp(-pow((u-at)*7.,2.));
        vC=uCol*on*(.75*exp(-uLife*2.4)+1.5*tip)*(1.-smoothstep(${(LIFE - 0.4).toFixed(1)},${LIFE.toFixed(1)},uLife)); gl_Position=projectionMatrix*modelViewMatrix*vec4(p*(1.-.96*uContract),1.); }`,
      fragmentShader: 'varying vec3 vC; void main(){ gl_FragColor=vec4(vC,1.); }' });
    const o = new THREE.LineSegments(g, m); o.visible = false; o.frustumCulled = false; o.renderOrder = 4; root.add(o);
    return { o, own, age: LIFE, from: null, to: null };
  });
  let next = 0;
  return {
    object3d: root,
    fire(from, to, color, delay = 0) { const s = pool[next++ % POOL]; s.age = -delay; s.from = from; s.to = to; s.own.uCol.value.copy(color); },
    step(dt) {
      let busy = false;
      for (const s of pool) {
        if (s.age >= LIFE) continue;
        s.age += dt; s.o.visible = s.age > 0 && s.age < LIFE; busy = true;
        if (s.age >= LIFE) { s.from = s.to = null; continue; }
        if (s.o.visible) { s.own.uLife.value = s.age; for (const [f, v] of [[s.from, s.own.uA.value], [s.to, s.own.uB.value]]) { f(v); v.x -= BRAIN_C.x; v.y -= BRAIN_C.y; v.z -= BRAIN_C.z; } }
      }
      return busy;
    },
  };
}
