// Shared finish of the four looks (no three.js import): volume for the additive brains, and a smooth halo.
import { BRAIN_C } from './brain-layout.js';

const f = (x) => x.toFixed(3);

/**
 * GLSL (vertex shader): brightness of a brain vertex by its depth, `v` = its view-space position. Additive layers have
 * no occlusion, so the far side of the brain shows through at full strength and flattens it: the far side is dimmed,
 * the near side slightly raised. Things away from the brain (dust) are left as they are.
 */
export const brainDepthGLSL = ({ back = 0.4, front = 1.2 } = {}) => `
  float brainDepth(vec3 v){ vec3 c=(viewMatrix*vec4(${f(BRAIN_C.x)},${f(BRAIN_C.y)},${f(BRAIN_C.z)},1.)).xyz; vec3 r=v-c;
    float k=mix(${f(back)},${f(front)},smoothstep(-.85,.85,dot(r,-c)/max(length(c),1.)/100.));
    return mix(k,1.,smoothstep(150.,230.,length(r))); }`;

/** Adds the depth shading to a built-in material with vertex colours (PointsMaterial, LineBasicMaterial). */
export function shadeByDepth(material, opts) {
  material.onBeforeCompile = (s) => {
    s.vertexShader = s.vertexShader.replace('#include <common>', '#include <common>\n' + brainDepthGLSL(opts))
      .replace('#include <project_vertex>', '#include <project_vertex>\n vColor.rgb*=brainDepth(mvPosition.xyz);');
  };
  return material;
}

/**
 * UnrealBloomPass cuts its Gaussians at one sigma, which leaves box-shaped halos (straight edges in the dark
 * background). Same kernel sizes, narrower Gaussians that reach ~0 at the edge: round halos at the same cost.
 */
export const roundKernel = (radius) => Array.from({ length: radius }, (_, i) => Math.exp(-0.5 * (i / (radius / 2.5)) ** 2));
export function roundHalos(bloom) {
  for (const m of bloom.separableBlurMaterials) m.uniforms.gaussianCoefficients.value = roundKernel(m.defines.KERNEL_RADIUS);
}
