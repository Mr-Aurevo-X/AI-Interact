// Shared shaders of the "Circuit" overview style: PCB traces (LineSegments with data packets running along them,
// a holographic scan line moving up the body) and pads (Points drawn as via rings, square LEDs or soft dots).
// Static geometry, animation by uniforms only (same frugality contract as the Neural style).
//
// Each module supplies a "channel" GLSL chunk that defines:
//   vec4 chanState(float ch)                 x gain, y flash 0..1, z hover, w warmth
//   vec3 chanFlash(float ch)                 flash color of the channel
//   vec3 chanTint(vec3 c, vec3 p, float w)   base color of a vertex (c = its aC attribute, p = its position)
// Attributes, lines:  position, aC (vec3), aP (vec4: arc length, seed 0..1, channel, packet speed; 0 = no packets)
// Attributes, points: position, aC (vec3), aQ (vec4: size in world units, shape 0 via / 1 LED / 2 dot, channel, seed)

/** Packet colors: most are cyan-white, a few magenta or amber (activity accents). */
export const PACKET = { main: '#bff6ff', a: '#ff4fd8', b: '#ffb347' };

export function circuitUniforms(THREE, extra = {}) {
  return {
    uTime: { value: 0 }, uAct: { value: 0 }, uScale: { value: 400 },
    uPk: { value: new THREE.Color(PACKET.main) }, uPkA: { value: new THREE.Color(PACKET.a) }, uPkB: { value: new THREE.Color(PACKET.b) },
    ...extra,
  };
}

const additive = (THREE) => ({ transparent: true, depthWrite: false, blending: THREE.AdditiveBlending });

/**
 * farK: distance at which lines start to fade (1 px lines do not shrink: dense parts are dimmed from afar).
 * scan: strength of the scan line.
 */
export function traceMaterial(THREE, uniforms, chan, { farK = 520, scan = 0.8 } = {}) {
  return new THREE.ShaderMaterial({ uniforms, ...additive(THREE),
    vertexShader: `uniform float uTime; uniform float uAct; ${chan}
      attribute vec3 aC; attribute vec4 aP;
      varying vec3 vC; varying vec3 vK; varying float vS; varying float vSeed; varying float vSpd; varying float vY; varying float vF;
      void main(){ vec4 st=chanState(aP.z); vec4 mv=modelViewMatrix*vec4(position,1.);
        vC=chanTint(aC,position,st.w)*st.x*(1.+st.z*.9)*clamp(${farK.toFixed(1)}/-mv.z,.4,1.);
        vF=clamp(st.y,0.,1.); vK=chanFlash(aP.z); vS=aP.x; vSeed=aP.y; vSpd=aP.w; vY=position.y;
        gl_Position=projectionMatrix*mv; }`,
    fragmentShader: `uniform float uTime; uniform float uAct; uniform vec3 uPk; uniform vec3 uPkA; uniform vec3 uPkB;
      varying vec3 vC; varying vec3 vK; varying float vS; varying float vSeed; varying float vSpd; varying float vY; varying float vF;
      void main(){ float lum=max(vC.r,max(vC.g,vC.b));
        vec3 c=mix(vC,vK*lum*1.2,vF*.7)*(1.+vF*.3);   // dense layers add up under bloom: a flash recolors, it barely brightens
        float pk=0.;
        // packets only run while their channel is lit by an action (the lobe of the action, the bus of the project
        // being worked on): at rest the circuit is still, so the traffic shows where the AI is acting
        float on=smoothstep(.03,.3,vF);
        if(vSpd>0.&&on>0.){
          float sp=vSpd*(1.+vF*1.5);
          float x=fract(vS*.011-uTime*sp*.45+vSeed); pk=smoothstep(0.,.012,x)*smoothstep(.07,.012,x);
          float x2=fract(vS*.023-uTime*sp*.8+vSeed*7.); pk+=(.3+vF*.5)*smoothstep(0.,.006,x2)*smoothstep(.03,.006,x2);
          pk*=on*(1.+vF);
        }
        vec3 pc=vSeed<.1?uPkA:(vSeed<.17?uPkB:uPk); pc=mix(pc,vK,vF*.8);
        float sc=exp(-pow((fract(vY*.0032-uTime*.055)-.5)*30.,2.))*${scan.toFixed(2)};
        c=c*(1.+sc)+pc*pk*(.2+lum*1.6)+vec3(.25,.85,1.)*sc*lum*.6;
        gl_FragColor=vec4(c,1.); }` });
}

export function padMaterial(THREE, uniforms, chan, { farK = 600 } = {}) {
  return new THREE.ShaderMaterial({ uniforms, ...additive(THREE),
    vertexShader: `uniform float uTime; uniform float uAct; uniform float uScale; ${chan}
      attribute vec3 aC; attribute vec4 aQ; varying vec3 vC; varying float vShape;
      void main(){ vec4 st=chanState(aQ.z); vec4 mv=modelViewMatrix*vec4(position,1.);
        float blink=aQ.y>.5&&aQ.y<1.5 ? .65+.35*sin(uTime*(.7+aQ.w*2.5)+aQ.w*40.) : 1.;
        vec3 k=chanFlash(aQ.z); float f=clamp(st.y,0.,1.);
        vC=(chanTint(aC,position,st.w)*st.x*(1.+st.z*.9)*blink*(1.+f*.5)+k*f*.08)*clamp(${farK.toFixed(1)}/-mv.z,.5,1.);
        vShape=aQ.y; gl_PointSize=max(1.,aQ.x*uScale/-mv.z); gl_Position=projectionMatrix*mv; }`,
    fragmentShader: `varying vec3 vC; varying float vShape;
      void main(){ vec2 q=gl_PointCoord-.5; float d=length(q)*2., a;
        if(vShape<.5){ a=smoothstep(.5,.66,d)*smoothstep(1.,.84,d)+.18*smoothstep(.35,.0,d); }
        else if(vShape<1.5){ float m=max(abs(q.x),abs(q.y))*2.; a=smoothstep(1.,.86,m)*(.35+.65*smoothstep(.62,.5,m))+.5*smoothstep(.3,0.,m); }
        else { a=pow(max(0.,1.-d),2.); }
        if(a<.01) discard; gl_FragColor=vec4(vC*a,1.); }` });
}

/** Growing float buffers for building geometry (lines: 2 vertices per segment). */
export function circuitBuffers() {
  const mk = (k) => { let a = new Float32Array(1 << 15), n = 0; return {
    push(...v) { if (n + v.length > a.length) { const b = new Float32Array(Math.max(a.length * 2, n + v.length)); b.set(a); a = b; } for (const x of v) a[n++] = x; },
    get n() { return n / k; }, done() { return a.slice(0, n); } }; };
  const L = { p: mk(3), c: mk(3), a: mk(4) }, P = { p: mk(3), c: mk(3), q: mk(4) };
  return {
    /** Segment a-b; s0/s1 = arc length at each end. */
    seg(a, b, col, s0, s1, seed, ch, spd) { L.p.push(a.x, a.y, a.z, b.x, b.y, b.z); L.c.push(col[0], col[1], col[2], col[0], col[1], col[2]); L.a.push(s0, seed, ch, spd, s1, seed, ch, spd); },
    /** Polyline of points [{x,y,z}], arc length accumulated from s0; returns the end arc length. */
    line(pts, col, seed, ch, spd, s0 = 0) {
      let s = s0;
      for (let i = 1; i < pts.length; i++) {
        const a = pts[i - 1], b = pts[i], d = Math.hypot(b.x - a.x, b.y - a.y, b.z - a.z);
        this.seg(a, b, col, s, s + d, seed, ch, spd); s += d;
      }
      return s;
    },
    pad(p, col, size, shape, ch, seed) { P.p.push(p.x, p.y, p.z); P.c.push(col[0], col[1], col[2]); P.q.push(size, shape, ch, seed); },
    get lineVerts() { return L.p.n; },
    get padCount() { return P.p.n; },
    /** BufferGeometries (null when empty). */
    geometries(THREE) {
      const g = (attrs) => { const geo = new THREE.BufferGeometry(); for (const [k, arr, n] of attrs) geo.setAttribute(k, new THREE.BufferAttribute(arr, n)); return geo; };
      return {
        lines: L.p.n ? g([['position', L.p.done(), 3], ['aC', L.c.done(), 3], ['aP', L.a.done(), 4]]) : null,
        pads: P.p.n ? g([['position', P.p.done(), 3], ['aC', P.c.done(), 3], ['aQ', P.q.done(), 4]]) : null,
      };
    },
  };
}
