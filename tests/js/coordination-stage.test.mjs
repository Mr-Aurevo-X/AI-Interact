import test from 'node:test';
import assert from 'node:assert/strict';
import { chipTarget, escapeStep, sideFor, stagePlan, validStage } from '../../ui/coordination/stage.js';

test('only the brain stage owns the WebGL engine', () => {
  assert.equal(stagePlan('brain').engine, true);
  assert.equal(stagePlan('faces').engine, false);
  assert.equal(stagePlan('coord').engine, false);
  assert.deepEqual(stagePlan('flat'), { engine: false, flat: true, faces: false, coordOpen: false });
  assert.equal(stagePlan('flat', { windowHidden: true }).flat, false);
});

test('a hidden window closes the faces board and the Coordination view', () => {
  assert.deepEqual(stagePlan('faces', { windowHidden: true }), { engine: false, flat: false, faces: false, coordOpen: false });
  assert.equal(stagePlan('coord', { windowHidden: true }).coordOpen, false);
  assert.equal(stagePlan('coord').coordOpen, true);
});

test('Zen closes the Coordination view but not the faces board', () => {
  assert.equal(stagePlan('coord', { zen: true }).coordOpen, false);
  assert.equal(stagePlan('faces', { zen: true }).faces, true);
});

test('Coordination is not offered in browser mode and unknown stages fall back to the brain', () => {
  assert.equal(validStage('coord', { browser: true }), 'brain');
  assert.equal(validStage('coord'), 'coord');
  assert.equal(validStage('faces', { browser: true }), 'faces');
  assert.equal(validStage('flat', { browser: true }), 'flat');
  assert.equal(validStage('nope'), 'brain');
  assert.equal(validStage(undefined), 'brain');
});

test('entering Coordination collapses the right column and remembers its state, leaving restores it', () => {
  assert.deepEqual(sideFor('brain', 'coord', { open: true, saved: null }), { saved: true, apply: false });
  assert.deepEqual(sideFor('coord', 'faces', { open: false, saved: true }), { saved: null, apply: true });
  assert.deepEqual(sideFor('faces', 'coord', { open: false, saved: null }), { saved: false, apply: false });
  assert.deepEqual(sideFor('coord', 'brain', { open: false, saved: false }), { saved: null, apply: false });
});

test('moving between the other stages or staying in Coordination leaves the column alone', () => {
  assert.deepEqual(sideFor('brain', 'faces', { open: true, saved: null }), { saved: null, apply: null });
  assert.deepEqual(sideFor('coord', 'coord', { open: true, saved: false }), { saved: false, apply: null });
});

test('a session chip selects an agent inside Coordination and opens Faces elsewhere', () => {
  assert.equal(chipTarget('coord'), 'agent');
  assert.equal(chipTarget('brain'), 'faces');
  assert.equal(chipTarget('faces'), 'faces');
});

test('Esc leaves Zen first, then the menu, then lets the view close its own dialog or detail', () => {
  assert.equal(escapeStep({ zen: true, menu: true, stage: 'coord', viewHandled: true }), 'zen');
  assert.equal(escapeStep({ zen: false, menu: true, stage: 'coord', viewHandled: true }), 'menu');
  assert.equal(escapeStep({ zen: false, menu: false, stage: 'coord', viewHandled: true }), 'view');
  assert.equal(escapeStep({ zen: false, menu: false, stage: 'coord', viewHandled: false }), 'none');
  assert.equal(escapeStep({ zen: false, menu: false, stage: 'faces' }), 'none');
  assert.equal(escapeStep({ zen: false, menu: false, stage: 'flat' }), 'flat');
  assert.equal(escapeStep({ zen: false, menu: false, stage: 'brain' }), 'map');
});
