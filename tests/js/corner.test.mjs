import test from 'node:test';
import assert from 'node:assert/strict';
import { cornerModel } from '../../ui/faces/corner.js';

const S = (o) => ({ id: 'x', folder: '', name: 'X', state: 'idle', detail: '', subagents: 0, lastMs: 0, ...o });

test('keeps the given order and flags urgent', () => {
  const m = cornerModel([
    S({ id: 'b1', folder: 'D:\\B', name: 'B', state: 'wait' }),
    S({ id: 'a1', folder: 'D:\\A', name: 'A', state: 'error' }),
    S({ id: 'c1', folder: 'D:\\C', name: 'C', state: 'run', detail: 'Bash', subagents: 2 }),
  ], { defaultFace: 'blob', faces: {} });
  assert.deepEqual(m.map((e) => e.id), ['b1', 'a1', 'c1']);
  assert.deepEqual(m.map((e) => e.urgent), [true, true, false]);
  assert.equal(m[2].detail, 'Bash');
  assert.equal(m[2].subagents, 2);
});

test('same_folder_sessions_get_distinct_names', () => {
  const m = cornerModel([
    S({ id: 'a1b2c3d4-0000', folder: 'D:\\Q', name: 'Q' }),
    S({ id: 'ffee0011-0000', folder: 'd:/q/', name: 'Q' }),
    S({ id: 'zz990000', folder: 'D:\\Other', name: 'Other' }),
  ], { defaultFace: 'blob', faces: {} });
  assert.deepEqual(m.map((e) => e.name), ['Q · a1b2', 'Q · ffee', 'Other']);
});

test('empty list shows one sleeping default face', () => {
  const m = cornerModel([], { defaultFace: 'ghost', faces: {} });
  assert.deepEqual(m, [{ id: '', face: 'ghost', name: 'No session', state: 'sleep', detail: '', subagents: 0, urgent: false }]);
});

test('face follows the folder setting', () => {
  const list = [S({ id: 'a1b2', folder: 'D:\\Code\\X', name: 'X' })];
  assert.equal(cornerModel(list, { defaultFace: 'blob', faces: {} })[0].face, 'blob');
  assert.equal(cornerModel(list, { defaultFace: 'blob', faces: { 'd:/code/x': 'cat' } })[0].face, 'cat');
});

test('sessions without a folder keep their names (already unique)', () => {
  const m = cornerModel([S({ id: 'aaaa1111', folder: '', name: 'Session aaaa1111' }), S({ id: 'bbbb2222', folder: '', name: 'Session bbbb2222' })], { defaultFace: 'blob', faces: {} });
  assert.deepEqual(m.map((e) => e.name), ['Session aaaa1111', 'Session bbbb2222']);
});
