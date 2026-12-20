// Shaders of the "Swarm" style. Geometry is static: every particle keeps a home position and the vertex shader moves
// it (a smooth flow field plus a small eddy per particle, evaluated at time t), so no feedback buffer is needed.
// A streak is a line segment from the particle at t to the particle at t - trail: it follows the velocity.
// - swarmUniforms: time, mood, context fill, compaction (contract / bloom), lobe regions (think / exec densify),
//   streams (a share of the particles peels off and flies along an arc to a target, holds, comes back);
// - swarmLineMaterial / swarmPointMaterial: the swarm (brain volume) and its streams;
// - hiveLineMaterial / hivePointMaterial: the hives orbiting the brain (uOrb), their queen motes, the mini-flocks;
// - swarmBus: compaction and fill shared by the body (which owns the context) and the brain (the swarm).
// The GLSL of streamPoint / streamPhase is the twin of swarm-layout.js.
import { SWARM } from './swarm-layout.js';
import { BRAIN_C } from './brain-layout.js';

export const NS = 6;          // stream slots
export const NH = 49;         // hive slots of the uniforms (uH): up to 48 project hives
export const NF = 8;          // session flocks
export const NQ = 6;          // queen flare slots

/** Shared between the swarm body (writer) and the swarm brain (reader) of the same overview. */
export const swarmBus = { fill: 0, contract: 0, bloom: 0 };

/** Swarm motes shown at a context fill (0..1), relative to the swarm at rest (the fill adds motes, see SWARM_VS). */
export const visibleMotes = (fill) => (0.6 + 0.4 * Math.min(1, Math.max(0, fill))) / 0.6;
/** How crowded the swarm is (0 at rest .. 1 with every mote shown): the shader dims each mote, more in the core,
 *  so additive light does not pile up into a white blob at the centre (uDense). */
export const swarmDensity = (fill) => Math.min(1, Math.max(0, (visibleMotes(fill) - 1) / (visibleMotes(1) - 1)));

const additive = (THREE) => ({ transparent: true, depthWrite: false, depthTest: true, blending: THREE.AdditiveBlending });
const f = (x) => x.toFixed(4);

const COMMON = `
  uniform float uTime; uniform float uScale; uniform vec3 uMood; uniform float uFill; uniform float uContract; uniform float uBloom;
  const vec3 C = vec3(${f(BRAIN_C.x)}, ${f(BRAIN_C.y)}, ${f(BRAIN_C.z)});
  float h1(float s, float k){ return fract(sin(s * k) * 43758.5453); }
  // coherent flow (neighbours move together, a flock) + an eddy of the particle itself
  vec3 flow(vec3 h, float t, float s){
    vec3 q = h * 0.021;
    vec3 d = vec3(sin(q.y * 1.7 + t * 0.23 + s * 0.7) + 0.6 * sin(q.z * 2.9 - t * 0.31),
                  sin(q.z * 1.9 + t * 0.19) + 0.6 * sin(q.x * 2.3 + t * 0.27 + s),
                  sin(q.x * 1.6 - t * 0.21) + 0.6 * sin(q.y * 2.6 + t * 0.29));
    vec3 ax = normalize(vec3(h1(s, 31.1) - .5, h1(s, 57.3) - .5, h1(s, 93.7) - .5) + 1e-3);
    vec3 u = normalize(cross(ax, vec3(0.01, 1., 0.02))), v = cross(ax, u);
    float th = s * 6.283 + t * (0.45 + h1(s, 13.7) * 0.9), er = 2.5 + h1(s, 71.9) * 7.;
    return h + d * 7. + (u * cos(th) + v * sin(th)) * er;
  }
  vec3 compactP(vec3 p, float s){
    p = mix(p, C + (p - C) * 0.02, uContract * (0.88 + 0.12 * h1(s, 3.3)));
    return C + (p - C) * (1. + uBloom * (0.2 + 0.4 * h1(s, 17.1)));
  }
  vec3 orbitY(vec3 p, float a){ float sa = sin(a), ca = cos(a); vec3 q = p - C; return C + vec3(q.x * ca + q.z * sa, q.y, -q.x * sa + q.z * ca); }
  vec3 arcP(vec3 a, vec3 b, float t){
    vec3 m = (a + b) * .5; vec3 o = m - C; float ol = max(length(o), 1e-3); o = o / ol + vec3(0., .35, 0.);
    vec3 c = m + o * length(b - a) * ${f(SWARM.lift)}; float u = 1. - t;
    return u * u * a + 2. * u * t * c + t * t * b;
  }
  vec2 phase(float t, float t0, float travel, float st){
    float dt = t - t0 - st; if (dt <= 0. || t0 < 0.) return vec2(0.);
    return vec2(smoothstep(0., 1., dt / travel), smoothstep(0., 1., (dt - travel - ${f(SWARM.hold)}) / (travel * ${f(SWARM.backK)})));
  }`;

export function swarmUniforms(THREE) {
  return {
    uTime: { value: 0 }, uScale: { value: 400 }, uMood: { value: new THREE.Color('#bfe9ff') }, uFill: { value: 0 },
    uContract: { value: 0 }, uBloom: { value: 0 }, uHub: { value: 0 }, uDense: { value: 0 },
    uReg: { value: [0, 0, 0, 0] }, uRegC: { value: Array.from({ length: 4 }, () => new THREE.Vector3()) },
    uRegCol: { value: Array.from({ length: 4 }, () => new THREE.Color('#ffffff')) },
    uS: { value: Array.from({ length: NS }, () => new THREE.Vector4(0, 0, 0, -1)) },   // target xyz, start time
    uST: { value: Array.from({ length: NS }, () => 1) },                               // travel (s)
    uSCol: { value: Array.from({ length: NS }, () => new THREE.Color('#ffffff')) },
  };
}

// the swarm particle: home (position), aP = (seed, lobe, end 0 head / 1 tail, stream slot or -1), aC colour
const SWARM_VS = (points) => `${COMMON}
  uniform float uReg[4]; uniform vec3 uRegC[4]; uniform vec3 uRegCol[4]; uniform float uHub; uniform float uDense;
  uniform vec4 uS[${NS}]; uniform float uST[${NS}]; uniform vec3 uSCol[${NS}];
  attribute vec3 aC; attribute vec4 aP; ${points ? 'attribute float aZ;' : ''} varying vec3 vC;
  void main(){
    float s = aP.x; int L = int(aP.y + .5); float g = uReg[L], end = aP.z;
    float tt = uTime * (1. + g * .5) - end * (0.55 + g * 0.3);
    vec3 p = flow(position, tt, s);
    p = mix(p, uRegC[L] + (p - uRegC[L]) * .55, g * h1(s, 13.1));        // the active region densifies
    float w = 0., held = 1.;
    vec3 sc = vec3(0.);
    int k = int(aP.w + .5);
    if (aP.w > -.5) for (int i = 0; i < ${NS}; i++) if (i == k) {
      vec2 ph = phase(uTime - end * 0.07, uS[i].w, uST[i], h1(s, 41.3) * 0.5);
      float r = 4. + h1(s, 7.7) * 13.;
      vec3 tg = uS[i].xyz + normalize(vec3(h1(s, 3.9) - .5, h1(s, 5.1) - .5, h1(s, 8.3) - .5) + 1e-3) * r;
      tg += vec3(cos(uTime * 2.1 + s * 30.), sin(uTime * 1.7 + s * 20.), sin(uTime * 2.4 + s * 10.)) * r * .4;
      w = ph.x * (1. - ph.y);
      // arrived: a short flash in the stream's colour that fades while the particles hold (no white knot)
      float since = uTime - end * 0.07 - uS[i].w - h1(s, 41.3) * 0.5 - uST[i];
      held = since > 0. ? mix(.28, 1., exp(-since * 2.2)) : 1.;
      p = mix(p, arcP(p, tg, ph.x), 1. - ph.y);
      sc = uSCol[i];
    }
    p = compactP(p, s);
    float vis = smoothstep(0., .06, 0.6 + uFill * 0.4 - h1(s, 23.7));
    float br = (.62 + .38 * sin(uTime * .45 + s * 40.)) * (1. - end * .9);
    vec3 c = mix(aC, uMood, .16) * br * (.75 + .45 * uFill) * (1. + uHub * .5);
    // crowded swarm (more motes shown): each mote dimmer, the core (where lines of sight cross the most motes) more so
    float core = smoothstep(.15, .8, length(position - C) / 120.);
    c *= mix(1. - .22 - .5 * uDense, 1., core) / (1. + .5 * uDense);
    c = c * (1. + g * .6) + uRegCol[L] * g * .1 * (1. - end) * h1(s, 2.9);
    c = mix(c, sc * .32 * (1. - end * .75), w * .85) + sc * w * .06;
    c *= mix(1., held, w);
    c *= vis * (1. + uBloom * 1.4) * (1. - uContract * .35);
    vec4 mv = modelViewMatrix * vec4(p, 1.);
    // far: dimmer with distance; near (zoomed into the swarm): dimmer too, as more of it piles up on each pixel
    vC = c * clamp(${points ? '760.' : '680.'} / -mv.z, .45, 1.) * clamp(-mv.z / ${points ? '560.' : '520.'}, .4, 1.);
    ${points ? 'gl_PointSize = clamp(aZ * (1. + w * .5 + g * .3) * uScale / -mv.z, 1., 24.);' : ''}
    gl_Position = projectionMatrix * mv;
  }`;
const LINE_FS = 'varying vec3 vC; void main(){ gl_FragColor = vec4(vC, 1.); }';
const POINT_FS = `varying vec3 vC; void main(){ float d = length(gl_PointCoord - .5) * 2.; float a = exp(-d * d * 5.) * .9 + pow(max(0., 1. - d), 3.) * .12; if (a < .01) discard; gl_FragColor = vec4(vC * a, 1.); }`;

export const swarmLineMaterial = (THREE, U) => new THREE.ShaderMaterial({ uniforms: U, ...additive(THREE), vertexShader: SWARM_VS(false), fragmentShader: LINE_FS });
export const swarmPointMaterial = (THREE, U) => new THREE.ShaderMaterial({ uniforms: U, ...additive(THREE), vertexShader: SWARM_VS(true), fragmentShader: POINT_FS });

export function hiveUniforms(THREE) {
  return {
    uTime: { value: 0 }, uScale: { value: 400 }, uMood: { value: new THREE.Color('#bfe9ff') }, uFill: { value: 0 },
    uContract: { value: 0 }, uBloom: { value: 0 }, uOrb: { value: 0 },
    uH: { value: Array.from({ length: NH }, () => new THREE.Vector4(1, 0, 0, 0)) },   // gain, flash, hover, -
    uHCol: { value: new THREE.Color('#ffffff') },
    uQ: { value: Array.from({ length: NQ }, () => new THREE.Vector2(-1, 0)) },        // queen id, amount
    uQCol: { value: Array.from({ length: NQ }, () => new THREE.Color('#ffffff')) },
    uF: { value: Array.from({ length: NF }, () => new THREE.Vector4(0, 0, 0, 0)) },   // flock seat xyz, alive
  };
}

// hive element: position = centre (unrotated), aO = offset, aK = (hive, kind, seed, end), kind: 0 swirl particle,
// 1 queen glow (aO.w-less: id in aZ.y), 2 static (ring, core), 3 flock particle (hive = flock index), 4 band dust
const HIVE_VS = (points) => `${COMMON}
  uniform float uOrb; uniform vec4 uH[${NH}]; uniform vec3 uHCol; uniform vec2 uQ[${NQ}]; uniform vec3 uQCol[${NQ}]; uniform vec4 uF[${NF}];
  attribute vec3 aC; attribute vec3 aO; attribute vec4 aK; ${points ? 'attribute vec2 aZ;' : ''} varying vec3 vC;
  void main(){
    int H = int(aK.x + .5); float kind = aK.y, s = aK.z, end = aK.w;
    vec4 st = vec4(1., 0., 0., 0.);
    for (int i = 0; i < ${NH}; i++) if (i == H) st = uH[i];
    float t = uTime - end * 0.5;
    vec3 c = aC, p;
    if (kind > 3.5) {                                         // band dust: drifts with the orbit, at its own pace
      p = orbitY(position, uOrb * (0.6 + h1(s, 9.1) * 0.8) + sin(t * .05 + s * 9.) * .02);
      p.y += sin(t * .3 + s * 20.) * 3.;
    } else if (kind > 2.5) {                                  // session flock: around its leader light
      vec4 F = vec4(0.); for (int i = 0; i < ${NF}; i++) if (i == H) F = uF[i];
      float th = s * 6.283 + t * (1.1 + h1(s, 3.1)), r = 5. + h1(s, 5.3) * 10.;
      vec3 ax = normalize(aO + 1e-3), u = normalize(cross(ax, vec3(0.01, 1., 0.02))), v = cross(ax, u);
      p = F.xyz + (u * cos(th) + v * sin(th)) * r + ax * sin(t * 1.3 + s * 8.) * 3.;
      c *= F.w;
    } else {
      vec3 hc = orbitY(position, uOrb), o = aO;
      if (kind < .5) {                                        // swirl: turns around the hive's own tilted axis
        vec3 ax = normalize(vec3(.25, 1., .15 * sin(aK.x)));
        float a = t * (0.5 + h1(s, 2.2) * .7) / (0.4 + length(o) * .05);
        float ca = cos(a), sa = sin(a);
        o = o * ca + cross(ax, o) * sa + ax * dot(ax, o) * (1. - ca);
        o *= 1. + .08 * sin(t * .7 + s * 30.);
      }
      p = hc + o;
    }
    p = compactP(p, s);
    float lit = st.x * (1. + st.z * 1.2) + st.y * 1.6;
    if (kind < 2.5) c = c * lit + uHCol * st.y * .35;
    if (kind < .5) c *= (1. - end * .85) * (.75 + .25 * sin(uTime * .6 + s * 50.));
    float size = 1.;
    ${points ? `if (kind > .5 && kind < 1.5) {
      for (int i = 0; i < ${NQ}; i++) if (abs(uQ[i].x - aZ.y) < .5 && uQ[i].y > 0.) { c += uQCol[i] * uQ[i].y * 1.1; size += uQ[i].y * 1.6; }
    }` : ''}
    c *= (1. + uBloom * 1.2) * (.8 + .3 * uFill);
    vec4 mv = modelViewMatrix * vec4(p, 1.);
    vC = c * clamp(820. / -mv.z, .45, 1.);
    ${points ? 'gl_PointSize = clamp(aZ.x * size * uScale / -mv.z, 1., 64.);' : ''}
    gl_Position = projectionMatrix * mv;
  }`;
export const hiveLineMaterial = (THREE, U) => new THREE.ShaderMaterial({ uniforms: U, ...additive(THREE), vertexShader: HIVE_VS(false), fragmentShader: LINE_FS });
export const hivePointMaterial = (THREE, U) => new THREE.ShaderMaterial({ uniforms: U, ...additive(THREE), vertexShader: HIVE_VS(true), fragmentShader: POINT_FS });
