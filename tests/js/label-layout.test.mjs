import test from 'node:test';
import assert from 'node:assert/strict';
import { layoutLabels } from '../../ui/engine/label-layout.js';
const rng = (a) => () => { a |= 0; a = (a + 0x6d2b79f5) | 0; let t = Math.imul(a ^ (a >>> 15), 1 | a); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; };

test('labels: never overlap, stay in the column, priority first, nearest to their anchors', () => {
  const R = rng(11), items = [];
  for (let i = 0; i < 30; i++) items.push({ id: 'g' + i, y: 100 + R() * 300, side: i % 2 ? -1 : 1, priority: i === 17 ? 1000 : 30 - i });
  const out = layoutLabels(items, { top: 80, bottom: 420, minGap: 22 });
  for (const side of [-1, 1]) {
    const col = out.filter((o) => o.side === side).sort((a, b) => a.y - b.y);
    assert.ok(col.length <= Math.floor((420 - 80) / 22) + 1);
    for (let i = 1; i < col.length; i++) assert.ok(col[i].y - col[i - 1].y >= 22 - 1e-9, 'no overlap');
    for (const o of col) assert.ok(o.y >= 80 - 1e-9 && o.y <= 420 + 1e-9);
  }
  assert.ok(out.some((o) => o.id === 'g17'), 'the hovered one is always shown');
  const few = layoutLabels([{ id: 'a', y: 100, side: 1, priority: 1 }, { id: 'b', y: 300, side: 1, priority: 1 }], { top: 0, bottom: 600, minGap: 20 });
  assert.deepEqual(few.map((o) => o.y), [100, 300]);
  const many = Array.from({ length: 40 }, (_, i) => ({ id: i, y: 200, side: 1, priority: i }));
  const kept = layoutLabels(many, { top: 100, bottom: 300, minGap: 20 });
  assert.equal(kept.length, 11);
  assert.ok(kept.every((o) => o.id >= 29));
  assert.equal(layoutLabels([{ id: 'x', y: -500, side: 1, priority: 9 }], { top: 0, bottom: 500 }).length, 0);
  assert.deepEqual(layoutLabels(items, { top: 80, bottom: 420, minGap: 22 }), out);
});
