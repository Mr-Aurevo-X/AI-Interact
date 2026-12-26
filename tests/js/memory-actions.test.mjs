import test from 'node:test';
import assert from 'node:assert/strict';
import { createT } from '../../ui/i18n.js';
import { ACTIONS, actionMessage, actionsFor } from '../../ui/memory-actions.js';
import { twinsOf } from '../../ui/inspector.js';

const M = { name: 'alpha', path: 'C:\\p\\memory\\alpha.md' };

test('each action names the memory and asks for agreement, in both languages', () => {
  for (const lang of ['en', 'fr']) {
    const t = createT(lang);
    for (const a of ACTIONS) {
      const m = actionMessage(a, M, {}, t);
      assert.ok(m.includes('`alpha`') && m.includes(M.path) && m.includes(t('act.rule')), `${lang} ${a}`);
      assert.doesNotMatch(m, /\{\w+\}/);
    }
  }
});

test('the note is added, braces and all; an AI other than Claude is told what the file is', () => {
  const t = createT('en');
  assert.ok(actionMessage('fix', M, { note: '  the port is {x} now ' }, t).includes('What I know about it: the port is {x} now'));
  assert.ok(!actionMessage('fix', M, { note: '   ' }, t).includes('What I know'));
  assert.ok(!actionMessage('fix', M, { agent: 'claude' }, t).includes(t('clean.format')));
  for (const agent of ['codex', null]) assert.ok(actionMessage('fix', M, { agent }, t).includes(t('clean.format')));
});

test('merging names the close memories found by the health check', () => {
  const health = { notRecalledActive: true, items: [
    { kind: 'duplicate', id: 'C:/p/memory/beta.md', other: 'C:/p/memory/alpha.md' },
    { kind: 'contradiction', id: M.path, other: 'C:/p/memory/gamma.md' },
    { kind: 'brokenLink', id: M.path, detail: 'zz' },
  ] };
  const twins = twinsOf(health, M.path);
  assert.deepEqual(twins, ['C:/p/memory/beta.md', 'C:/p/memory/gamma.md']);
  assert.match(actionMessage('merge', M, { twins }), /beta\.md, C:\/p\/memory\/gamma\.md/);
  assert.match(actionMessage('merge', M, {}), /found no close memory/);
  assert.deepEqual(twinsOf(null, M.path), []);
});

test('an index can only be corrected; a missing memory offers nothing', () => {
  assert.deepEqual(actionsFor({ isIndex: true }), ['fix']);
  assert.ok(actionMessage('fix', { ...M, isIndex: true }).endsWith(createT('en')('act.ruleIndex')));
  assert.deepEqual(actionsFor({ ghost: 'missing' }), []);
  assert.deepEqual(actionsFor({}), ACTIONS);
});
