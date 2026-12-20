import test from 'node:test';
import assert from 'node:assert/strict';
import { folderRows } from '../../ui/faces-view.js';

const S = (o) => ({ id: 'x', folder: '', name: 'X', state: 'idle', detail: '', subagents: 0, lastMs: 0, ...o });

test('rows merge active and configured folders', () => {
  const rows = folderRows(
    [S({ id: 'a', folder: 'D:\\Code\\Web', name: 'Web' })],
    { defaultFace: 'blob', faces: { 'd:/code/web': 'robot', 'd:/code/old': 'cat' } });
  assert.deepEqual(rows, [
    { folder: 'd:/code/old', name: 'old', face: 'cat', custom: true, active: false },
    { folder: 'D:\\Code\\Web', name: 'Web', face: 'robot', custom: true, active: true },
  ]);
});

test('rows dedupe by normalized folder', () => {
  const rows = folderRows(
    [S({ id: 'a', folder: 'D:\\Code\\X', name: 'X' }), S({ id: 'b', folder: 'd:/code/x/', name: 'X' })],
    { defaultFace: 'ghost', faces: {} });
  assert.equal(rows.length, 1);
  assert.equal(rows[0].folder, 'D:\\Code\\X');
  assert.equal(rows[0].face, 'ghost');
  assert.equal(rows[0].active, true);
});

test('custom flag and default face', () => {
  const rows = folderRows(
    [S({ folder: 'D:\\A', name: 'a' }), S({ folder: 'D:\\B', name: 'b' })],
    { defaultFace: 'sphere', faces: { 'd:/b': 'minimal' } });
  assert.deepEqual(rows.map((r) => [r.name, r.face, r.custom]), [['a', 'sphere', false], ['b', 'minimal', true]]);
});

test('empty folder is left out, rows sorted by name', () => {
  const rows = folderRows(
    [S({ folder: '', name: 'Session abcd1234' }), S({ folder: 'D:\\z', name: 'zed' }), S({ folder: 'D:\\m', name: 'Mid' })],
    { defaultFace: 'blob', faces: {} });
  assert.deepEqual(rows.map((r) => r.name), ['Mid', 'zed']);
});

test('missing settings fall back to blob', () => {
  assert.deepEqual(folderRows([S({ folder: 'D:\\A', name: 'a' })], null).map((r) => r.face), ['blob']);
});
