import test from 'node:test';
import assert from 'node:assert/strict';
import { createT } from '../../ui/i18n.js';
import { badgeCount, cleanupPrompt, CLEAN_MAX, itemsOf, consigne, reasonOf, targetOf, KINDS } from '../../ui/health-panel.js';

const h = (active) => ({
  items: [
    { kind: 'notRecalled', id: 'C:\\x\\a.md', name: 'a', project: 'p', detail: '', other: null },
    { kind: 'brokenLink', id: 'C:\\x\\b.md', name: 'b', project: 'p', detail: 'zz', other: null },
  ],
  coverageDays: active ? 45 : 12, notRecalledActive: active,
  counts: { notRecalled: 1, brokenLink: 1, orphan: 0, notInIndex: 0, duplicate: 0, missingPath: 0, contradiction: 0 },
});

test('the badge excludes "never recalled" when the history is too short', () => {
  assert.equal(badgeCount(h(false)), 1);
  assert.equal(badgeCount(h(true)), 2);
  assert.equal(badgeCount(null), 0);
});
test('notRecalled rows are hidden when inactive', () => {
  assert.equal(itemsOf(h(false), 'notRecalled').length, 0);
  assert.equal(itemsOf(h(true), 'notRecalled').length, 1);
});
test('one prompt per kind, with name and path', () => {
  for (const { kind } of KINDS) {
    const it = { kind, id: 'C:\\x\\a.md', name: 'a', project: 'p', detail: 'd', other: 'C:\\x\\o.md' };
    const c = consigne(it);
    assert.ok(c.includes('`a`') && c.includes('C:\\x\\a.md'), kind);
    assert.ok(reasonOf(it).length > 0);
  }
  assert.match(consigne({ kind: 'brokenLink', id: 'i', name: 'a', detail: 'zz' }), /\[\[zz\]\]/);
});

const many = (n, kind = 'orphan') => ({ items: Array.from({ length: n }, (_, i) => ({ kind, id: `C:/m/${kind}${i}.md`, name: `${kind}${i}`, detail: 'x' })), notRecalledActive: true, coverageDays: 40 });

test('cleanup message: what misleads first, agreement asked before any change, limited size', () => {
  const h = { ...many(1), items: [...many(1).items, ...many(1, 'contradiction').items] };
  for (const lang of ['en', 'fr']) {
    const t = createT(lang), p = cleanupPrompt(h, 'claude', t);
    assert.ok(p.text.indexOf('contradiction0') < p.text.indexOf('orphan0'));
    assert.ok(p.text.includes(t('clean.rule2')) && p.text.includes('C:/m/orphan0.md'));
    assert.deepEqual([p.shown, p.total], [2, 2]);
    assert.doesNotMatch(p.text, /\{\w+\}/);
  }
  const big = cleanupPrompt(many(CLEAN_MAX + 3), 'claude');
  assert.deepEqual([big.shown, big.total], [CLEAN_MAX, CLEAN_MAX + 3]);
  assert.match(big.text, /3 other points/);
  assert.doesNotMatch(cleanupPrompt({ ...many(2, 'notRecalled'), notRecalledActive: false }).text, /notRecalled0/);
});

test('messages fit the AI: only an AI other than Claude is told what the files are', () => {
  const format = createT('en')('clean.format'), it = many(1).items[0];
  assert.ok(!cleanupPrompt(many(1), 'claude').text.includes(format) && !consigne(it).includes(format));
  for (const a of ['codex', 'gemini', null]) {
    assert.ok(cleanupPrompt(many(1), a).text.includes(format) && consigne(it, undefined, a).includes(format));
  }
});

test('target: the AI picked while it is connected, else the latest, else none', () => {
  assert.equal(targetOf(['codex', 'claude'], 'claude'), 'claude');
  assert.equal(targetOf(['codex', 'claude'], 'gemini'), 'codex');
  assert.equal(targetOf([], 'claude'), null);
});
