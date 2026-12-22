import test from 'node:test';
import assert from 'node:assert/strict';
import { boardLayout, createFacesBoard, isDrag, toFraction, tileKey } from '../../ui/faces-board.js';

const S = (o) => ({ id: 'x', folder: '', name: 'X', state: 'idle', detail: '', subagents: 0, lastMs: 0, ...o });
const SIZE = { w: 800, h: 600 };
const TILE = { w: 128, h: 150 };
const cfg = (o) => ({ defaultFace: 'blob', faces: {}, faceTiles: {}, ...o });
const overlap = (a, b) => a.x < b.x + TILE.w && b.x < a.x + TILE.w && a.y < b.y + TILE.h && b.y < a.y + TILE.h;

test('toFraction maps px to 0..1 of the free range and clamps', () => {
  assert.deepEqual(toFraction({ x: 0, y: 0 }, SIZE, TILE), { x: 0, y: 0 });
  assert.deepEqual(toFraction({ x: 800 - 128, y: 600 - 150 }, SIZE, TILE), { x: 1, y: 1 });
  assert.deepEqual(toFraction({ x: 336, y: 225 }, SIZE, TILE), { x: 0.5, y: 0.5 });
  assert.deepEqual(toFraction({ x: -50, y: 9999 }, SIZE, TILE), { x: 0, y: 1 });
});

test('a click that trembles is not a drag', () => {
  for (const [dx, dy] of [[0, 0], [1, 0], [-2, 2], [0, -3]]) assert.equal(isDrag(dx, dy), false, `${dx},${dy}`);
  for (const [dx, dy] of [[4, 0], [0, -4], [-3, 3], [50, 10]]) assert.equal(isDrag(dx, dy), true, `${dx},${dy}`);
});

/** Just enough DOM for createFacesBoard with the "minimal" face; events reach attached elements only. */
class FakeEl {
  constructor() {
    this.children = []; this.parent = null; this.style = { setProperty() {} }; this.dataset = {}; this.on = new Map();
    this.className = ''; this.clientWidth = 800; this.clientHeight = 600; this.textContent = '';
    this.classList = { add() {}, remove() {}, toggle() {} };
  }
  get offsetLeft() { return parseFloat(this.style.left) || 0; }
  get offsetTop() { return parseFloat(this.style.top) || 0; }
  getBoundingClientRect() { return { left: 0, top: 0 }; }
  append(...els) { for (const e of els) { this.children.push(e); if (e instanceof FakeEl) e.parent = this; } }
  insertBefore(el) { this.append(el); }
  replaceChildren(...els) { this.children = []; this.append(...els); }
  remove() { if (this.parent) this.parent.children = this.parent.children.filter((c) => c !== this); this.parent = null; }
  setAttribute() {}
  removeAttribute() {}
  /** `:scope > .x`: a direct child or null, as in a page. Anything else: parts of an SVG drawing, never checked here. */
  querySelector(q) {
    if (q.startsWith(':scope > .')) return this.children.find((c) => c.className.split(' ').includes(q.slice(10))) ?? null;
    return new FakeEl();
  }
  querySelectorAll() { return []; }
  addEventListener(name, fn) { this.on.set(name, fn); }
  removeEventListener(name, fn) { if (this.on.get(name) === fn) this.on.delete(name); }
  fire(type, x = 0, y = 0) {
    if (this.parent) this.on.get(type)?.({ type, button: 0, pointerId: 1, clientX: x, clientY: y, preventDefault() {} });
  }
}

function board(t, ids) {
  const before = globalThis.document;
  globalThis.document = { createElement: () => new FakeEl(), createElementNS: () => new FakeEl() };
  t.after(() => { globalThis.document = before; });
  const box = new FakeEl(), picked = [], moved = [];
  const b = createFacesBoard(box, { pick: (id) => picked.push(id), moveTile: (folder, f) => moved.push([folder, f]), clearTiles() {} });
  const sessions = (list) => list.map((id) => S({ id, folder: 'C:/' + id, name: id }));
  const show = (list, face = 'minimal') => b.update({ sessions: sessions(list), settings: cfg({ defaultFace: face }) });
  b.show(true); show(ids);
  const tile = (name) => box.children.find((el) => el.className === 'fb-tile' && el.children.some((c) => c.className === 'fb-name' && c.textContent === name));
  return { show, tile, picked, moved, visible: (on) => b.show(on) };
}

test('press and release opens the card, even with a small move; a real drag saves the place', (t) => {
  const b = board(t, ['a', 'b']);
  b.tile('a').fire('pointerdown', 20, 20); b.tile('a').fire('pointermove', 21, 22); b.tile('a').fire('pointerup', 21, 22);
  assert.deepEqual(b.picked, ['a']);
  assert.deepEqual(b.moved, []);
  b.tile('b').fire('pointerdown', 200, 20); b.tile('b').fire('pointermove', 400, 300); b.tile('b').fire('pointerup', 400, 300);
  assert.deepEqual(b.picked, ['a']);
  assert.equal(b.moved.length, 1);
  assert.equal(b.moved[0][0], 'C:/b');
});

test('a tile removed or replaced while pressed does not block the next clicks', (t) => {
  const b = board(t, ['a', 'b']);
  const click = (name) => { b.tile(name).fire('pointerdown', 20, 20); b.tile(name).fire('pointerup', 20, 20); };
  const ended = b.tile('a');
  ended.fire('pointerdown', 20, 20);
  b.show(['b']);                       // the session ends under the pointer
  ended.fire('pointerup', 20, 20);     // never delivered: the tile is gone
  click('b');
  assert.deepEqual(b.picked, ['b']);
  b.tile('b').fire('pointerdown', 20, 20);
  b.show(['b'], 'sphere');             // another face: the tile is rebuilt
  click('b');
  assert.deepEqual(b.picked, ['b', 'b']);
});

test('a slow drag counts from the press, a cancelled one does nothing, a hidden board forgets the press', (t) => {
  const b = board(t, ['a']);
  b.tile('a').fire('pointerdown', 20, 20);
  for (const x of [22, 24, 26]) b.tile('a').fire('pointermove', x, 20);
  b.tile('a').fire('pointerup', 26, 20);
  assert.deepEqual([b.picked.length, b.moved.length], [0, 1]);
  b.tile('a').fire('pointerdown', 20, 20); b.tile('a').fire('pointercancel', 20, 20);
  b.tile('a').fire('pointerdown', 20, 20); b.tile('a').fire('pointermove', 200, 200); b.tile('a').fire('pointercancel', 200, 200);
  assert.deepEqual([b.picked.length, b.moved.length], [0, 1]);
  b.tile('a').fire('pointerdown', 20, 20);
  b.visible(false); b.visible(true);
  b.tile('a').fire('pointerdown', 20, 20); b.tile('a').fire('pointerup', 20, 20);
  assert.deepEqual(b.picked, ['a']);
});

test('another tile leaving does not end the current drag', (t) => {
  const b = board(t, ['a', 'b']);
  b.tile('b').fire('pointerdown', 200, 20); b.tile('b').fire('pointermove', 300, 200);
  b.show(['b']);
  b.tile('b').fire('pointermove', 400, 300); b.tile('b').fire('pointerup', 400, 300);
  assert.equal(b.moved.length, 1);
});

test('toFraction survives a board smaller than a tile', () => {
  assert.deepEqual(toFraction({ x: 10, y: 10 }, { w: 50, h: 50 }, TILE), { x: 0, y: 0 });
});

test('tileKey is the normalized folder', () => {
  assert.equal(tileKey('D:\\Code\\X\\'), 'd:/code/x');
  assert.equal(tileKey(''), '');
});

test('saved fraction becomes px, back through toFraction', () => {
  const l = boardLayout([S({ id: 'a1', folder: 'D:\\Code\\X' })], cfg({ faceTiles: { 'd:/code/x': { x: 0.5, y: 0.5 } } }), SIZE, TILE);
  assert.equal(l.length, 1);
  assert.deepEqual([l[0].x, l[0].y], [336, 225]);
  assert.equal(l[0].key, 'd:/code/x');
  assert.equal(l[0].placed, true);
});

test('saved fractions out of range or not finite are clamped / ignored', () => {
  const l = boardLayout([S({ id: 'a', folder: 'C:/a' }), S({ id: 'b', folder: 'C:/b' })],
    cfg({ faceTiles: { 'c:/a': { x: 9, y: -9 }, 'c:/b': { x: NaN, y: 0.5 } } }), SIZE, TILE);
  assert.deepEqual([l[0].x, l[0].y], [800 - 128, 0]);
  assert.equal(l[1].placed, false);
});

test('unsaved sessions take grid slots from the top-left in order', () => {
  const l = boardLayout([S({ id: 'a', folder: 'C:/a' }), S({ id: 'b', folder: 'C:/b' })], cfg(), SIZE, TILE);
  assert.equal(l[0].x < l[1].x, true);
  assert.equal(l[0].y, l[1].y);
  assert.equal(l[0].placed, false);
  assert.equal(overlap(l[0], l[1]), false);
});

test('grid wraps to a new row when the row is full', () => {
  const sessions = Array.from({ length: 12 }, (_, i) => S({ id: 'id' + i, folder: 'C:/p' + i }));
  const l = boardLayout(sessions, cfg(), SIZE, TILE);
  assert.equal(Math.max(...l.map((e) => e.x)) + TILE.w <= SIZE.w, true);
  assert.equal(new Set(l.map((e) => e.y)).size > 1, true);
});

test('grid never covers a placed tile', () => {
  const sessions = [S({ id: 'a', folder: 'C:/a' }), S({ id: 'b', folder: 'C:/b' }), S({ id: 'c', folder: 'C:/c' })];
  // the placed one sits right on the first grid slot
  const l = boardLayout(sessions, cfg({ faceTiles: { 'c:/b': { x: 0, y: 0 } } }), SIZE, TILE);
  for (let i = 0; i < l.length; i++) for (let j = i + 1; j < l.length; j++) assert.equal(overlap(l[i], l[j]), false, `${i}/${j}`);
  assert.deepEqual([l[1].x, l[1].y], [0, 0]);
});

test('same-folder sessions: one takes the saved spot, the other the grid; an override wins', () => {
  const sessions = [S({ id: 'a1b2', folder: 'D:\\Q', name: 'Q' }), S({ id: 'ffee', folder: 'd:/q/', name: 'Q' })];
  const st = cfg({ faceTiles: { 'd:/q': { x: 1, y: 1 } } });
  const l = boardLayout(sessions, st, SIZE, TILE);
  assert.deepEqual([l[0].x, l[0].y], [672, 450]);
  assert.equal(l[1].placed, false);
  assert.deepEqual(l.map((e) => e.name), ['Q · a1b2', 'Q · ffee']);
  const o = boardLayout(sessions, st, SIZE, TILE, { ffee: { x: 0.5, y: 0 } });
  assert.deepEqual([o[1].x, o[1].y], [336, 0]);
  assert.equal(o[0].placed, false, 'the saved spot belongs to the dragged sibling now');
});

test('model fields come from cornerModel', () => {
  const l = boardLayout([S({ id: 'a', folder: 'C:/a', name: 'A', state: 'wait', detail: 'Bash', subagents: 2 })], cfg({ faces: { 'c:/a': 'cat' } }), SIZE, TILE);
  assert.equal(l[0].face, 'cat');
  assert.equal(l[0].urgent, true);
  assert.equal(l[0].detail, 'Bash');
  assert.equal(l[0].subagents, 2);
});

test('no session: one sleeping default face with "No active session"', () => {
  const l = boardLayout([], cfg({ defaultFace: 'ghost' }), SIZE, TILE);
  assert.equal(l.length, 1);
  assert.equal(l[0].id, '');
  assert.equal(l[0].face, 'ghost');
  assert.equal(l[0].state, 'sleep');
  assert.equal(l[0].name, 'No active session');
});

test('empty folder sessions are never saved-placed but can be overridden by id', () => {
  const l = boardLayout([S({ id: 'zz', folder: '' })], cfg({ faceTiles: { '': { x: 1, y: 1 } } }), SIZE, TILE, { zz: { x: 0, y: 1 } });
  assert.deepEqual([l[0].x, l[0].y], [0, 450]);
  assert.equal(boardLayout([S({ id: 'zz', folder: '' })], cfg({ faceTiles: { '': { x: 1, y: 1 } } }), SIZE, TILE)[0].placed, false);
});
