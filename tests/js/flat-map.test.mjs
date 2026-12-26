import test from 'node:test';
import assert from 'node:assert/strict';
import { SMALL, firstDesc, groupBubbles, layoutBubbles, layoutZoom, linkPath, packCircles, radiusOf, sortRows, stateOf } from '../../ui/flat-map.js';
import { countLine } from '../../ui/engine/label-words.js';
import { createT, labelWords } from '../../ui/i18n.js';

const node = (id, project, recalls = 0) => ({ id, project, recalls, name: id });

const DAY = 86400000, NOW = 1_800_000_000_000;

test('a memory with a problem is to check, then what counts is its freshness', () => {
  const marks = new Map([['c:/a/bad.md', 'danger'], ['c:/a/old.md', 'stale'], ['c:/a/twin.md', 'warn']]);
  const s = (id, recalls, days) => stateOf({ id, recalls, lastRecall: days == null ? null : NOW - days * DAY }, marks, NOW);
  assert.equal(s('C:\\a\\Bad.md', 9, 1), 'check');
  assert.equal(s('C:\\a\\twin.md', 0), 'check');
  assert.equal(s('C:\\a\\old.md', 4, 80), 'past');
  assert.equal(s('C:\\a\\new.md', 1, 0), 'week');
  assert.equal(s('C:\\a\\new.md', 3, 6.9), 'week');
  assert.equal(s('C:\\a\\new.md', 3, 7), 'past');
  assert.equal(s('C:\\a\\new.md', 2), 'past');
  assert.equal(s('C:\\a\\new.md', 0), 'never');
  assert.equal(stateOf({ id: 'x', recalls: 0 }, undefined), 'never');
});

test('a circle grows with its reads, up to a limit', () => {
  assert.equal(radiusOf(0), 5);
  assert.ok(radiusOf(3) > radiusOf(1));
  assert.equal(radiusOf(1e6), 20);
  assert.equal(radiusOf(undefined), 5);
});

test('circles of a project never overlap and stay inside its radius', () => {
  const radii = Array.from({ length: 80 }, (_, i) => radiusOf(80 - i));
  const { spots, r } = packCircles(radii);
  for (let i = 0; i < spots.length; i++) {
    assert.ok(Math.hypot(spots[i].x, spots[i].y) + radii[i] <= r + 1e-9);
    for (let j = 0; j < i; j++) assert.ok(Math.hypot(spots[i].x - spots[j].x, spots[i].y - spots[j].y) >= radii[i] + radii[j]);
  }
  assert.deepEqual(packCircles([]), { spots: [], r: 0 });
});

// About 400 memories in 130 projects, most of them with one or two.
function invented() {
  const sizes = [62, 34, 27, 22, 18, 14, 11, 9, 8, 7, 6, 5, 4, 3, 3, ...Array.from({ length: 150 }, (_, i) => (i % 9 === 0 ? 2 : 1))];
  const nodes = [], projects = [];
  sizes.forEach((n, p) => {
    projects.push({ slug: `p${p}`, label: p % 7 === 0 ? `A project with a very long folder name ${p}` : `Project ${p}` });
    for (let j = 0; j < n; j++) nodes.push(node(`m${p}-${j}`, `p${p}`, (p * 3 + j * 5) % 23));
  });
  return { nodes, projects };
}
const apart = (list) => {
  for (let i = 0; i < list.length; i++) for (let j = 0; j < i; j++) {
    const a = list[i], b = list[j];
    assert.ok(Math.hypot(a.x - b.x, a.y - b.y) >= a.r + b.r, `circles ${i} and ${j} overlap`);
  }
};
const nameBox = (b) => ({ x0: b.x - b.labelW / 2, x1: b.x + b.labelW / 2, y0: b.y + b.r + 4, y1: b.y + b.r + 38 });

test('projects with few memories share one bubble', () => {
  const nodes = [node('a', 'big'), node('b', 'big'), node('c', 'big'), node('d', 'one'), node('e', 'two', 4), node('f', 'two')];
  const g = groupBubbles(nodes, [{ slug: 'big', label: 'Big' }]);
  assert.deepEqual(g.map((x) => [x.slug, x.small, x.list.length]), [['big', false, 3], [SMALL, true, 3]]);
  assert.equal(g[1].list[0].id, 'e');   // the most read first
  // One small project alone keeps its own bubble and name.
  assert.deepEqual(groupBubbles(nodes.slice(0, 4), []).map((x) => x.slug), ['big', 'one']);
  assert.deepEqual(groupBubbles([], []), []);
});

test('bubbles, circles and names never overlap and stay inside the map', () => {
  const { nodes, projects } = invented();
  for (const [w, h] of [[360, 500], [1000, 650], [1900, 900]]) {
    const L = layoutBubbles(nodes, projects, w, h);
    assert.equal(new Set(L.dots.map((d) => d.n.id)).size, nodes.length);
    assert.equal(L.bubbles.length, 16);
    apart(L.dots);
    apart(L.bubbles);
    for (const d of L.dots) {
      const b = L.bubbles.find((x) => x.slug === d.bubble);
      assert.ok(Math.hypot(d.x - b.x, d.y - b.y) + d.r <= b.r);
    }
    for (const [i, b] of L.bubbles.entries()) {
      const box = nameBox(b);
      assert.ok(b.x - b.r >= 0 && b.x + b.r <= L.width && b.y - b.r >= 0 && box.y1 <= L.height && box.x0 >= 0 && box.x1 <= L.width);
      for (const [j, o] of L.bubbles.entries()) {
        if (i === j) continue;
        const other = nameBox(o);
        assert.ok(box.x1 <= other.x0 || other.x1 <= box.x0 || box.y1 <= other.y0 || other.y1 <= box.y0, `names ${i} and ${j} overlap`);
        assert.ok(Math.hypot(o.x - Math.max(box.x0, Math.min(o.x, box.x1)), o.y - Math.max(box.y0, Math.min(o.y, box.y1))) >= o.r, `name ${i} on bubble ${j}`);
      }
    }
  }
  assert.deepEqual(layoutBubbles([], [], 500, 400).dots, []);
});

test('the map fits the window without scrolling, and is larger when there is little to show', () => {
  const { nodes, projects } = invented();
  const L = layoutBubbles(nodes, projects, 1040, 640);
  assert.deepEqual([L.width, L.height], [1040, 640]);
  const few = layoutBubbles([node('a', 'p'), node('b', 'q')], [], 1000, 600);
  assert.deepEqual([few.width, few.height], [1000, 600]);
  assert.ok(few.dots[0].r > radiusOf(0));
});

test('an open bubble gives each memory its own cell, so names never touch', () => {
  const { nodes, projects } = invented();
  for (const group of groupBubbles(nodes, projects)) for (const [w, h] of [[360, 500], [1040, 640]]) {
    const Z = layoutZoom(group, projects, w, h);
    assert.equal(Z.cells.length, group.list.length);
    for (const c of Z.cells) assert.ok(c.x - Z.cellW / 2 >= 0 && c.x + Z.cellW / 2 <= Z.width && c.y - c.r >= 0 && c.y + c.r < Z.height);
    for (let i = 0; i < Z.cells.length; i++) for (let j = 0; j < i; j++) {
      const a = Z.cells[i], b = Z.cells[j];
      assert.ok(Math.abs(a.x - b.x) >= Z.cellW - 1e-6 || Math.abs(a.y - b.y) >= Z.cellH - 2 * Z.r - 1e-6 + Math.abs(a.r - b.r));
    }
  }
});

test('in the open "small projects" bubble, the memories of a project follow each other', () => {
  const projects = [{ slug: 'a', label: 'Alpha' }, { slug: 'b', label: 'Beta' }];
  const list = [node('1', 'b', 9), node('2', 'a'), node('3', 'b'), node('4', 'a', 3)];
  const Z = layoutZoom({ slug: SMALL, small: true, list }, projects, 900, 600);
  assert.deepEqual(Z.cells.map((c) => c.n.id), ['4', '2', '1', '3']);
});

test('a link is a curve from one circle to the other', () => {
  assert.equal(linkPath({ x: 0, y: 0 }, { x: 100, y: 0 }), 'M0 0Q50 18 100 0');
});

test('the list sorts by any column; an unknown date is always last', () => {
  const rows = [{ name: 'b', lastRecall: 5, recalls: 1 }, { name: 'a', lastRecall: null, recalls: 1 }, { name: 'c', lastRecall: 9, recalls: 7 }];
  const names = (k, d) => sortRows(rows, k, d).map((r) => r.name).join('');
  assert.equal(names('lastRecall', true), 'cba');
  assert.equal(names('lastRecall', false), 'bca');
  assert.equal(names('recalls', true), 'cab');
  assert.equal(names('name', false), 'abc');
  assert.equal(names('name', true), 'cba');
  assert.deepEqual([firstDesc('name'), firstDesc('project'), firstDesc('bytes')], [false, false, true]);
});

test('the labels of the brain follow the language', () => {
  const fr = labelWords(createT('fr'));
  assert.equal(countLine({ count: 1 }), '1 memory');
  assert.equal(countLine({ count: 0, empty: true, missing: true }), 'no memories · folder gone');
  assert.equal(countLine({ count: 1 }, fr), '1 souvenir');
  assert.equal(countLine({ count: 3, missing: true }, fr), '3 souvenirs · dossier supprimé');
  assert.equal(countLine({ empty: true }, fr), 'aucun souvenir');
  assert.equal(fr.sessions(2), '2 sessions');
});
