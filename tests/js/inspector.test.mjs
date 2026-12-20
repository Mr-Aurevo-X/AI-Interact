import test from 'node:test';
import assert from 'node:assert/strict';
import { problemsFor, markMap, timeAgo, historyLines, recallSummary } from '../../ui/inspector.js';

const item = (kind, id, other = null, detail = '') => ({ kind, id, name: id, project: 'p', detail, other });
const health = (items, notRecalledActive = true) => ({ items, notRecalledActive, coverageDays: 40, counts: {} });

test('markMap keeps the worst level and ignores notRecalled while inactive', () => {
  const h = health([item('notRecalled', 'C:\\a.md'), item('orphan', 'C:\\a.md'), item('brokenLink', 'C:\\a.md'), item('notRecalled', 'C:\\b.md')], false);
  const m = markMap(h);
  assert.equal(m.get('c:/a.md'), 'danger');
  assert.equal(m.has('c:/b.md'), false);
  assert.equal(markMap(health([item('notRecalled', 'C:\\b.md')], true)).get('c:/b.md'), 'stale');
  assert.equal(markMap(null).size, 0);
});
test('pairs mark both sides, contradiction beats duplicate', () => {
  const m = markMap(health([item('duplicate', 'C:\\a.md', 'C:\\b.md'), item('contradiction', 'C:\\b.md', 'C:\\c.md')]));
  assert.equal(m.get('c:/a.md'), 'warn');
  assert.equal(m.get('c:/b.md'), 'clash');
  assert.equal(m.get('c:/c.md'), 'clash');
});
test('problemsFor matches the subject and the other side, any slash style', () => {
  const h = health([item('duplicate', 'C:\\a.md', 'C:\\b.md'), item('orphan', 'C:\\z.md')]);
  assert.equal(problemsFor(h, 'c:/b.md').length, 1);
  assert.equal(problemsFor(h, 'C:\\a.md').length, 1);
  assert.equal(problemsFor(h, 'C:\\q.md').length, 0);
  assert.equal(problemsFor(null, 'x').length, 0);
});
test('timeAgo steps', () => {
  const now = 10 * 86_400_000;
  assert.equal(timeAgo(null, now), 'never');
  assert.equal(timeAgo(now - 5_000, now), 'just now');
  assert.equal(timeAgo(now - 5 * 60_000, now), '5 min ago');
  assert.equal(timeAgo(now - 3 * 3_600_000, now), '3 h ago');
  assert.equal(timeAgo(now - 5 * 86_400_000, now), '5 days ago');
});
test('historyLines: empty, then sessions and events in given order', () => {
  assert.equal(historyLines({ entries: [], sessions: [], lastUsedMs: null }, 0).summary, 'No recorded use yet.');
  const now = 100 * 60_000;
  const v = historyLines({
    lastUsedMs: now - 60_000 * 2,
    sessions: [{ session: 's2', reads: 2, writes: 1, lastMs: now - 120_000 }],
    entries: [{ kind: 'write', session: 's2', tsMs: now - 120_000 }, { kind: 'read', session: null, tsMs: now - 600_000 }],
  }, now);
  assert.equal(v.summary, 'Last used 2 min ago.');
  assert.equal(v.sessions[0].text, '2 reads, 1 write · 2 min ago');
  assert.equal(v.entries[0].text, 'Wrote · s2 · 2 min ago');
  assert.equal(v.entries[1].text, 'Read · unknown session · 10 min ago');
});
test('recallSummary: empty answer means a possibly missing memory', () => {
  assert.equal(recallSummary({ memories: [], rules: [] }).empty, true);
  assert.equal(recallSummary(null).empty, true);
  const r = recallSummary({ memories: [{ id: 'a', score: 1 }], rules: [{ path: 'P', line: 1, text: 't', score: 1 }, { path: 'P', line: 2, text: 'u', score: 1 }] });
  assert.deepEqual(r.memories, ['a']);
  assert.deepEqual(r.files, ['P']);
  assert.equal(r.empty, false);
});
