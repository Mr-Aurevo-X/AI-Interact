import test from 'node:test';
import assert from 'node:assert/strict';
import { brainDepthGLSL, roundHalos, roundKernel, shadeByDepth } from '../../ui/engine/depth-shade.js';

test('roundKernel: starts at 1, falls steadily and is almost zero at its edge (no box-shaped halo)', () => {
  for (const r of [6, 10, 14, 18, 22]) {
    const k = roundKernel(r);
    assert.equal(k.length, r); assert.equal(k[0], 1);
    for (let i = 1; i < r; i++) assert.ok(k[i] < k[i - 1]);
    assert.ok(k[r - 1] < 0.12, `radius ${r}: ${k[r - 1]}`);
  }
});

test('roundHalos: every blur keeps its own kernel size', () => {
  const m = (r) => ({ defines: { KERNEL_RADIUS: r }, uniforms: { gaussianCoefficients: { value: [] } } });
  const bloom = { separableBlurMaterials: [m(6), m(10)] };
  roundHalos(bloom);
  assert.deepEqual(bloom.separableBlurMaterials.map((x) => x.uniforms.gaussianCoefficients.value.length), [6, 10]);
});

test('shadeByDepth: both hooks are inserted in the built-in vertex shader', () => {
  const s = { vertexShader: '#include <common>\nvoid main(){\n#include <project_vertex>\n}' };
  shadeByDepth({}).onBeforeCompile(s);
  assert.ok(s.vertexShader.includes(brainDepthGLSL()));
  assert.match(s.vertexShader, /vColor\.rgb\*=brainDepth\(mvPosition\.xyz\)/);
});
