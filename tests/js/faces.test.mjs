import test from 'node:test';
import assert from 'node:assert/strict';
import { STATES, FACES, faceFor } from '../../ui/faces/catalog.js';
import { CREATURES } from '../../ui/faces/creatures.js';
import { drawCreature } from '../../ui/faces/pixel.js';
import { SPHERE_STATES } from '../../ui/faces/sphere.js';
import { MINIMAL_STATES } from '../../ui/faces/minimal.js';

// Recording 2D context: no DOM needed.
function recCtx() {
  const ctx = {
    fills: [], strokes: 0, fillStyle: '', strokeStyle: '', globalAlpha: 1, globalCompositeOperation: 'source-over', lineWidth: 1,
    fillRect() { this.fills.push({ style: this.fillStyle }); },
    clearRect() {}, beginPath() {}, arc() {}, stroke() { this.strokes++; },
  };
  return ctx;
}

test('faceFor normalizes the folder', () => {
  const s = { defaultFace: 'ghost', faces: { 'd:/code/x': 'cat' } };
  assert.equal(faceFor('D:\\Code\\X\\', s), 'cat');
  assert.equal(faceFor('d:/code/x', s), 'cat');
  assert.equal(faceFor('D:\\Other', s), 'ghost');
  assert.equal(faceFor('', s), 'ghost');
});

test('unknown keys fall back to blob', () => {
  assert.equal(faceFor('x', { defaultFace: 'dragon', faces: {} }), 'blob');
  assert.equal(faceFor('d:/x', { defaultFace: 'cat', faces: { 'd:/x': 'nope' } }), 'blob');
  assert.equal(faceFor('x', {}), 'blob');
  assert.equal(faceFor('x', null), 'blob');
});

test('catalog lists the six faces in order', () => assert.deepEqual(Object.keys(FACES), ['blob', 'robot', 'ghost', 'cat', 'sphere', 'minimal']));

test('states are the nine keys in order', () => assert.deepEqual(STATES, ['idle', 'think', 'read', 'write', 'run', 'error', 'done', 'wait', 'sleep']));

test('every creature has 10 rows and 5 colours', () => {
  for (const d of Object.values(CREATURES)) { assert.equal(d.rows.length, 10); assert.equal(d.pal.length, 5); }
});

test('every creature draws every state', () => {
  for (const d of Object.values(CREATURES)) for (const s of STATES) {
    const ctx = recCtx(); drawCreature(ctx, d, s, 1.25);
    assert.ok(ctx.fills.length > 30, `${d.name} ${s}`);
  }
});

test('error draws in red, not in the creature colours', () => {
  const ctx = recCtx(); drawCreature(ctx, CREATURES.robot, 'error', 0.5);
  assert.ok(ctx.fills.some((f) => f.style === '#b8463a'));
  assert.ok(!ctx.fills.some((f) => f.style === CREATURES.robot.pal[2]));
});

test('sphere and minimal define all states', () => {
  for (const s of STATES) { assert.ok(SPHERE_STATES[s]); assert.ok(MINIMAL_STATES[s]); }
});
