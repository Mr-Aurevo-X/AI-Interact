import test from 'node:test';
import assert from 'node:assert/strict';
import { handoverModel, summaryMessage, nextMessage } from '../../ui/handover.js';
import { createT, STRINGS } from '../../ui/i18n.js';

const D = (o) => ({ agent: 'claude', files: ['src/ui/App.js', 'README.md'], more: 0, outside: 0, test: 'ok', build: null, verdict: null, working: false, whole: true, ...o });
const S = { id: 'codex:abc', folder: 'D:\\Work\\App' };
const V = { state: 'toCheck', reasons: [{ kind: 'testsNotSeen', count: 0, files: [], kinds: [] }], files: 1, docs: 0, test: null, build: null, lint: null, partial: false };

test('the facts: files, what is not named, results and what is left', () => {
  const m = handoverModel(D({ more: 2, outside: 1, build: 'failed', verdict: V }), S.folder);
  assert.deepEqual(m.files, ['src/ui/App.js', 'README.md', 'and 2 more files', '1 file changed outside the project folder']);
  assert.deepEqual(m.tests, ['Last tests: passed', 'Last build: failed']);
  assert.deepEqual(m.left, ['No test was seen in this session']);
});

test('nothing seen is said as such, and never as "no" when the beginning is missing', () => {
  const all = handoverModel(D({ files: [], test: null }), '');
  assert.deepEqual([all.folder, all.files, all.tests], ['not known', ['No file was changed with an editing tool'], ['No test was run']]);
  const late = handoverModel(D({ files: [], test: null, whole: false }), '');
  assert.deepEqual([late.files, late.tests], [['No file change was seen'], ['No test was seen']]);
  assert.match(nextMessage(D({ whole: false }), S), /beginning of the session was not seen/);
  assert.doesNotMatch(nextMessage(D(), S), /beginning of the session was not seen/);
});

test('left to check: working, not assessed, nothing found', () => {
  assert.match(handoverModel(D({ working: true, verdict: V }), '').left[0], /had not finished/);
  assert.match(handoverModel(D(), '').left[0], /Not assessed/);
  assert.match(handoverModel(D({ verdict: { ...V, state: 'checked', reasons: [] } }), '').left[0], /Nothing was found/);
});

test('the message for the next AI: any AI, project folder, instructions, checks, a place for the summary', () => {
  const text = nextMessage(D(), S);
  for (const part of ['(Codex)', 'D:\\Work\\App', 'instruction files', 'Check the facts below yourself', '- src/ui/App.js', 'does not know the goal', '[PASTE THE SUMMARY HERE']) assert.ok(text.includes(part), part);
});

test('hidden folder names: not on screen, kept in the copy', () => {
  const shown = nextMessage(D(), S, createT('en'), { hide: true });
  assert.ok(!shown.includes('D:\\Work') && !shown.includes('src/ui'));
  assert.ok(shown.includes('…/App.js') && shown.includes('README.md'));
  assert.ok(nextMessage(D(), S).includes('D:\\Work\\App'));
});

test('both languages have every text with the same placeholders, and none leaves a key or a hole', () => {
  const keys = Object.keys(STRINGS.en).filter((k) => k.startsWith('handover.'));
  assert.ok(keys.length > 30);
  assert.deepEqual(Object.keys(STRINGS.fr).filter((k) => k.startsWith('handover.')), keys);
  const holes = (s) => [...new Set(s.match(/\{\w+\}/g) ?? [])].sort().join();
  for (const k of keys) assert.equal(holes(STRINGS.fr[k]), holes(STRINGS.en[k]), k);
  for (const lang of ['en', 'fr']) {
    const t = createT(lang);
    for (const data of [D({ more: 3, outside: 2, test: 'unknown', build: 'unknown', verdict: V, whole: false }), D({ files: [], test: 'failed', build: 'ok', working: true })]) {
      assert.doesNotMatch(`${nextMessage(data, S, t)}\n${summaryMessage(t)}`, /handover\.|verdict\.|\{\w+\}|undefined/);
    }
  }
});
