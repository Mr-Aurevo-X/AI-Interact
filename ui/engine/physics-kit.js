// Drawing kit of the three physics styles: shared uniforms and one additive material for points and lines whose
// positions are computed in the vertex shader (static buffers, no per-frame upload).
import { TORUS } from './physics-layout.js';
import { reactUniforms, REACT_GLSL } from './physics-react.js';

export const MAX_SEATS = 256;                 // projects lit one by one: four per vec4 of uLit
const DEG = Math.PI / 180, FOV = 55;          // vertical field of view of the overview camera
/** uT: seconds; uOrb: how far the projects turned; uFlow: how far the core flowed; uAct / uMood: work and its colour;
 *  uFill: context; uContract / uBloom: compaction; uPx: pixels per unit at distance 1; uLit: light of each project. */
export const physicsUniforms = (THREE) => ({
  uT: { value: 0 }, uOrb: { value: 0 }, uFlow: { value: 0 }, uAct: { value: 0 }, uMood: { value: new THREE.Color('#7f9cff') },
  uFill: { value: 0 }, uContract: { value: 0 }, uBloom: { value: 0 }, uPx: { value: 500 },
  uLit: { value: Array.from({ length: MAX_SEATS / 4 }, () => new THREE.Vector4()) }, uLitCol: { value: new THREE.Color('#ffffff') }, uHover: { value: -1 }, uLeap: { value: 0 },
  ...reactUniforms(THREE),
});
export const pxOf = (heightPx) => Math.max(1, heightPx) / (2 * Math.tan(FOV / 2 * DEG));
export const HEAD = `uniform float uT, uOrb, uFlow, uAct, uFill, uContract, uBloom, uPx, uHover, uLeap; uniform vec3 uMood, uLitCol; uniform vec4 uLit[${MAX_SEATS / 4}]; varying vec3 vC;
  vec3 rotY(vec3 p, float a){ float c=cos(a), s=sin(a); return vec3(p.x*c+p.z*s, p.y, p.z*c-p.x*s); }
  float litOf(float i){ int k=int(i+.5); return uLit[k/4][k-(k/4)*4]; }
  vec3 lit(vec3 c, float i){ float k=litOf(i), h=abs(uHover-i)<.5?1.:0.; float l=max(max(c.r,c.g),c.b); return mix(c,uLitCol*max(l,.5),min(1.,k)*.8)*(1.+k*1.6+h*.9); }\n` + REACT_GLSL;
/** A project's place; attributes aA, aB (the plane) and aS (radius, speed, phase, height). Needs aI, its number: at work an electron
 *  leaves its orbit (uLeap) and comes back. Twin of seatAt and leapOf. */
export const SEAT_GLSL = 'float st=aS.z+uOrb*aS.y, sr=aS.x*(1.-uLeap*smoothstep(0.,.8,litOf(aI))); p=vec3(0.,aS.w,0.)+sr*(aA*cos(st)+aB*sin(st));';
/** Vibrating string around p; aL = (angle, radius, mode, seed), kk = plucked. Twin of loopPoint. */
export const LOOP_GLSL = 'float am=.16+.62*kk; float lw=aL.y*(1.+am*sin(aL.x*aL.z)*cos(uT*3.+aL.w)); p+=rotY(vec3(cos(aL.x)*lw,sin(aL.x)*lw,am*aL.y*sin(aL.x*aL.z+uT*2.)),aL.w+uT*.3);';
/** Plasma; position.x = distance from its axis, aP = (ring angle, plasma angle, winding, speed). Twin of torusPoint. */
export const TORUS_GLSL = `float ph=aP.x+uFlow*aP.w, th=aP.y+uFlow*aP.w*aP.z; float tr=position.x; float te=${TORUS.R.toFixed(1)}+tr*cos(th+.32*sin(th)); p=vec3(cos(ph)*te,tr*${TORUS.tall.toFixed(2)}*sin(th),sin(ph)*te);`;

/** attrs: { name: [size, array] }; body: GLSL setting p, c and (points) z. `soft`: how tight the halo of a point is. */
export function cloud(THREE, U, kind, attrs, body, { uniforms = {}, soft = 2.2 } = {}) {
  const g = new THREE.BufferGeometry(), pts = kind === 'points'; let decl = '';
  for (const [k, [n, a]] of Object.entries(attrs)) {
    g.setAttribute(k, new THREE.BufferAttribute(a instanceof Float32Array ? a : new Float32Array(a), n));
    if (k !== 'position') decl += `attribute ${n === 1 ? 'float' : 'vec' + n} ${k};`;
  }
  const own = Object.keys(uniforms).map((k) => `uniform float ${k};`).join('');
  const m = new THREE.ShaderMaterial({ uniforms: { ...U, ...uniforms }, transparent: true, depthWrite: false, blending: THREE.AdditiveBlending,
    vertexShader: `${HEAD}${own}${decl} void main(){ vec3 p=position; vec3 c=vec3(1.); float z=1.; ${body}
      p*=1.-.96*uContract; vC=c*(1.+.8*uBloom); vec4 v=modelViewMatrix*vec4(p,1.); gl_Position=projectionMatrix*v;
      ${pts ? 'float s=z*uPx/max(-v.z,1.); gl_PointSize=max(s,1.4); vC*=min(1.,s*s/1.96);' : ''} }`,
    fragmentShader: pts ? `varying vec3 vC; void main(){ float d=length(gl_PointCoord-.5)*2.; if(d>1.) discard; gl_FragColor=vec4(vC*(.38*pow(1.-d,${soft.toFixed(1)})+1.9*smoothstep(.42,.2,d)),1.); }`
      : 'varying vec3 vC; void main(){ gl_FragColor=vec4(vC,1.); }' });
  const o = pts ? new THREE.Points(g, m) : new THREE.LineSegments(g, m); o.frustumCulled = false;
  o.userData.count = g.attributes.position.count;
  return o;
}
/** Colour as [r, g, b] in linear light, times k. */
export const linear = (THREE) => (hex, k = 1) => { const c = new THREE.Color(hex); return [c.r * k, c.g * k, c.b * k]; };
export const mixRgb = (a, b, t) => a.map((v, i) => v + (b[i] - v) * t);
/** Segments of the curve f(u), u in 0..1. */
export const curve = (f, n) => { const a = []; for (let i = 0; i < n; i++) a.push(...f(i / n), ...f((i + 1) / n)); return a; };
export const repeat = (rgb, n) => { const a = []; for (let i = 0; i < n; i++) a.push(...rgb); return a; };
/** Frees the geometries and materials of a group. */
export function disposeTree(root) { root.traverse((o) => { if (o.isInstancedMesh) o.dispose(); o.geometry?.dispose(); o.material?.dispose?.(); }); root.clear(); }
