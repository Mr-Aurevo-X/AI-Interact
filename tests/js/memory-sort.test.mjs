import test from 'node:test';
import assert from 'node:assert/strict';
import { createT } from '../../ui/i18n.js';
import { BATCH, candidates, isKept, readKept, reasons, sortMessage, withKept } from '../../ui/memory-sort.js';

const DAY = 86_400_000, NOW = 1_800_000_000_000;
const node = (name, days, bytes = 500, more = {}) => ({ id: `C:\\p\\memory\\${name}.md`, name, isIndex: false, ghost: null, recalls: 0, lastRecall: null, modifiedMs: NOW - days * DAY, bytes, ...more });
const names = (list) => list.map((n) => n.name);
const health = (items = [], coverageDays = 45) => ({ items, coverageDays, notRecalledActive: coverageDays >= 30 });

test('only never-read memories: indexes, missing links and read ones are left out', () => {
  const nodes = [
    node('a', 10), node('read', 90, 500, { recalls: 2 }), node('readOnce', 90, 500, { lastRecall: NOW }),
    node('MEMORY', 99, 9000, { isIndex: true }), node('gone', 99, 0, { ghost: 'missing' }),
  ];
  assert.deepEqual(names(candidates(nodes, null, { now: NOW })), ['a']);
  assert.deepEqual(candidates(nodes, null, { now: NOW, skip: new Set([nodes[0].id]) }), []);
});

test('health problems first, then the oldest and heaviest', () => {
  const nodes = [node('new-small', 1, 100), node('old-heavy', 300, 9000), node('old-small', 200, 200),
    node('broken', 2, 100), node('twin-a', 3, 100), node('twin-b', 4, 100), node('lost', 5, 100), node('lonely', 400, 100)];
  const id = (n) => nodes.find((x) => x.name === n).id;
  const h = health([
    { kind: 'brokenLink', id: id('broken'), detail: 'zz' },
    { kind: 'duplicate', id: id('twin-a'), other: id('twin-b').replace(/\\/g, '/') },
    { kind: 'missingPath', id: id('lost'), detail: 'C:\\old' },
    { kind: 'orphan', id: id('lonely') },   // not one of the three kinds that come first
  ]);
  const order = names(candidates(nodes, h, { now: NOW }));
  assert.deepEqual(new Set(order.slice(0, 4)), new Set(['broken', 'twin-a', 'twin-b', 'lost']));
  assert.equal(order[4], 'old-heavy');
  assert.equal(order.at(-1), 'new-small');
  assert.equal(order.slice(0, BATCH).length, 5);
});

test('0, 3 and 200 candidates', () => {
  assert.deepEqual(candidates([], null), []);
  assert.equal(candidates([node('a', 1), node('b', 2), node('c', 3)], null, { now: NOW }).slice(0, BATCH).length, 3);
  const many = Array.from({ length: 200 }, (_, i) => node(`m${i}`, i, 100 + i));
  const list = candidates(many, null, { now: NOW });
  assert.equal(list.length, 200);
  assert.equal(list[0].name, 'm199');
});

test('a kept memory comes back after 90 days, or when its file changes', () => {
  const n = node('a', 10);
  const kept = withKept({}, n, true, NOW);
  assert.ok(isKept(kept, n, NOW + 89 * DAY));
  assert.ok(!isKept(kept, n, NOW + 90 * DAY));
  assert.ok(!isKept(kept, { ...n, modifiedMs: n.modifiedMs + 1 }, NOW + DAY));
  assert.ok(!isKept(kept, { ...n, bytes: n.bytes + 1 }, NOW + DAY));
  assert.deepEqual(candidates([n], null, { kept, now: NOW }), []);
  assert.equal(candidates([n], null, { kept, now: NOW + 91 * DAY }).length, 1);
  assert.deepEqual(withKept(kept, n, false, NOW), {});
  assert.deepEqual(Object.keys(withKept(kept, node('b', 1), true, NOW + 100 * DAY)), [node('b', 1).id]);   // expired ones dropped
});

test('what is stored is read back, and nonsense counts as nothing', () => {
  const kept = withKept({}, node('a', 1), true, NOW);
  assert.deepEqual(readKept(JSON.stringify(kept)), kept);
  for (const bad of [null, '', '{', '[1]', '"x"', 'null', '{"a":1}', '{"a":{"at":"x","stamp":"s"}}']) assert.deepEqual(readKept(bad), {}, String(bad));
});

test('reasons are plain words, and hide paths while folder names are hidden', () => {
  const n = node('a', 1), other = node('b', 1);
  const h = health([
    { kind: 'brokenLink', id: n.id, detail: 'zz' },
    { kind: 'duplicate', id: other.id, other: n.id },
    { kind: 'missingPath', id: n.id, detail: 'C:\\Secretfolder\\old' },
  ]);
  for (const lang of ['en', 'fr']) {
    const t = createT(lang);
    const shown = reasons(n, h, { nameOf: () => 'b' }, t).join('\n');
    assert.ok(shown.includes('45') && shown.includes('[[zz]]') && shown.includes('b') && shown.includes('Secretfolder'), lang);
    const hidden = reasons(n, h, { nameOf: () => 'b', paths: false }, t).join('\n');
    assert.ok(!hidden.includes('Secretfolder') && hidden.includes(t('sort.why.missingPathHidden')), lang);
    assert.doesNotMatch(shown + hidden, /\{\w+\}/);
  }
  assert.deepEqual(reasons(n, null), [createT('en')('sort.why.neverNew')]);
});

test('one message with every choice, in both languages', () => {
  const items = [
    { choice: 'merge', name: 'alpha', path: 'C:/m/alpha.md', twins: ['C:/m/beta.md'] },
    { choice: 'forget', name: 'gamma', path: 'C:/m/gamma.md', twins: [] },
    { choice: 'keep', name: 'delta', path: 'C:/m/delta.md' },
    { choice: 'later', name: 'epsilon', path: 'C:/m/epsilon.md' },
    { choice: undefined, name: 'zeta', path: 'C:/m/zeta.md' },
  ];
  for (const lang of ['en', 'fr']) {
    const t = createT(lang), m = sortMessage(items, {}, t);
    for (const x of ['`alpha` (C:/m/alpha.md)', 'C:/m/beta.md', '`gamma`', '`delta`', t('sort.msg.rule'), 'MEMORY.md']) assert.ok(m.includes(x), `${lang} ${x}`);
    assert.ok(!m.includes('epsilon') && !m.includes('zeta') && !m.includes(t('clean.format')), lang);
    assert.doesNotMatch(m, /\{\w+\}/);
    assert.ok(sortMessage(items, { agent: 'codex' }, t).includes(t('clean.format')));
    assert.ok(sortMessage([{ choice: 'merge', name: 'a', path: 'p', twins: [] }], {}, t).includes(t('act.noTwins')));
    assert.equal(sortMessage([items[2], items[3]], {}, t), '', 'nothing to change, no message');
  }
});
