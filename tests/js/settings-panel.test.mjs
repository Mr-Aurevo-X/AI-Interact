import test from 'node:test';
import assert from 'node:assert/strict';
import { rootsView, cleanPathInput, mascotChoice, mascotValueFor } from '../../ui/settings-view.js';
import { STRINGS } from '../../ui/i18n.js';
import { readFileSync } from 'node:fs';

test('rootsView: no roots means empty state with the hint', () => {
  assert.deepEqual(rootsView({ codeRoots: [] }), { roots: [], empty: true });
  assert.deepEqual(rootsView({}), { roots: [], empty: true });
  assert.deepEqual(rootsView(null), { roots: [], empty: true });
});

test('rootsView: keeps the roots in order, ignores blanks and non-strings', () => {
  const v = rootsView({ codeRoots: ['C:\\a', '', '  ', 5, 'D:\\b'] });
  assert.deepEqual(v, { roots: ['C:\\a', 'D:\\b'], empty: false });
});

test('cleanPathInput trims and strips pasted quotes', () => {
  assert.equal(cleanPathInput('  "C:\\My Code"  '), 'C:\\My Code');
  assert.equal(cleanPathInput("'/home/me/code'"), '/home/me/code');
  assert.equal(cleanPathInput('   '), '');
  assert.equal(cleanPathInput(null), '');
});

test('mascotChoice: null is None, builtin is selected by name, a path is custom', () => {
  const names = ['robot'];
  assert.deepEqual(mascotChoice(null, names), { select: 'none', path: '' });
  assert.deepEqual(mascotChoice('builtin:robot', names), { select: 'builtin:robot', path: '' });
  assert.deepEqual(mascotChoice('C:\\pics\\me.png', names), { select: 'custom', path: 'C:\\pics\\me.png' });
  // a built-in that this build does not ship still shows up as custom, never as a blank select
  assert.equal(mascotChoice('builtin:claude', names).select, 'custom');
});

test('mascotValueFor maps the select to the set_mascot argument', () => {
  assert.equal(mascotValueFor('none', ''), null);
  assert.equal(mascotValueFor('builtin:robot', ''), 'builtin:robot');
  assert.equal(mascotValueFor('custom', '  "D:\\m.gif" '), 'D:\\m.gif');
  assert.equal(mascotValueFor('custom', '  '), undefined);   // nothing to apply yet
});

test('empty-state wording', () => {
  assert.equal(STRINGS.en['hint.empty'], 'Add a code folder in Settings to grow the brain.');
  assert.equal(STRINGS.en['code.addFolder'], 'Add a code folder');
});

test('every translation key named in index.html exists, and no Settings heading is left untranslated', () => {
  const html = readFileSync(new URL('../../ui/index.html', import.meta.url), 'utf8');
  for (const [, key] of html.matchAll(/data-i18n(?:-title|-aria|-ph)?="([^"]+)"/g)) assert.ok(Object.hasOwn(STRINGS.en, key), key);
  const pane = html.slice(html.indexOf('id="paneSettings"'), html.indexOf('</aside>'));
  assert.deepEqual(pane.match(/<(?:h2|h3|p class="mc-hint")>[^<]+/g), null);
});
