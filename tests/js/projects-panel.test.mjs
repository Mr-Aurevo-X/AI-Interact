import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { ageLine, ageText, changeFrom, firstFilter, freshness, madeAt, repoLine, rowsFor, runLine, unfinished } from '../../ui/projects-panel.js';
import { STRINGS } from '../../ui/i18n.js';

const t = (k, v = {}) => `${k}${Object.keys(v).length ? `:${Object.values(v).join(',')}` : ''}`;
const NOW = new Date('2026-02-01T18:00:00').getTime();
const snap = (generatedAt, extra = {}) => ({ config: { staleHours: 24 }, modifiedMs: 0, report: { generatedAt }, ...extra });
const row = (name, state, checks = []) => ({ name, state, checks, ok: 1, skipped: 0 });

test('a report is fresh, outdated, or of unknown age', () => {
  assert.equal(freshness(snap('2026-02-01T10:00:00'), NOW), 'fresh');
  assert.equal(freshness(snap('2026-01-31T18:00:00'), NOW), 'fresh', 'exactly on the limit');
  assert.equal(freshness(snap('2026-01-31T17:59:00'), NOW), 'stale');
  assert.equal(freshness(snap('2026-02-01T10:00:00', { config: { staleHours: 2 } }), NOW), 'stale');
  assert.equal(freshness(snap('2026-02-01T18:04:00'), NOW), 'fresh', 'a clock slightly ahead');
  assert.equal(freshness(snap('2027-01-01T00:00:00'), NOW), 'unknown', 'a date in the future is never up to date');
  assert.equal(freshness(snap(''), NOW), 'unknown');
  assert.equal(freshness(null, NOW), 'unknown');
});

test('without a date in the report, the date of the file is used', () => {
  assert.equal(madeAt(snap('', { modifiedMs: NOW - 5 })), NOW - 5);
  assert.equal(madeAt(snap('')), null);
  assert.equal(madeAt(snap('2026-02-01T18:00:00', { modifiedMs: 1 })), NOW);
});

test('ages read naturally', () => {
  const m = 60_000;
  assert.deepEqual([0, 59_000, m, 59 * m, 60 * m, 47 * 60 * m, 48 * 60 * m, 72 * 60 * m, -5].map((x) => ageText(x, t)),
    ['proj.now', 'proj.now', 'proj.min:1', 'proj.min:59', 'proj.hours:1', 'proj.hours:47', 'proj.days:2', 'proj.days:3', 'proj.now']);
});

test('the age is only told when it can be trusted', () => {
  assert.match(ageLine(snap('2026-02-01T17:48:00'), NOW, t, 'en'), /^Feb 1, 2026.* · proj\.min:12$/);
  assert.match(ageLine(snap('2026-02-01T17:48:00'), NOW + 3 * 3_600_000, t, 'fr'), /^1 févr\. 2026.* · proj\.hours:3$/);
  assert.ok(!ageLine(snap('2027-01-01T00:00:00'), NOW, t, 'en').includes('·'), 'a date in the future has no age');
  assert.equal(ageLine(snap(''), NOW, t, 'en'), 'proj.noDate');
});

test('filters keep the order of the report; a finding does not hide an unfinished check', () => {
  const report = { repos: [
    row('Atlas', 'issue', [{ state: 'issue' }, { state: 'error' }]), row('Boussole', 'issue', [{ state: 'issue' }]),
    row('Compas', 'incomplete', [{ state: 'unavailable' }]), row('Dune', 'ok'), row('Later', 'skipped')] };
  const names = (f) => rowsFor(report, f).map((r) => r.name);
  assert.deepEqual(names('issue'), ['Atlas', 'Boussole']);
  assert.deepEqual(names('incomplete'), ['Atlas', 'Compas']);
  assert.equal(names('all').length, 5);
  assert.equal(firstFilter(report), 'issue');
  assert.equal(firstFilter({ repos: [row('Dune', 'ok')] }), 'all');
  assert.equal(firstFilter({ repos: [row('Compas', 'incomplete')] }), 'incomplete');
  assert.deepEqual([rowsFor(null, 'issue'), firstFilter(null)], [[], 'all']);
  assert.deepEqual([unfinished({ unavailable: 2, error: 1 }), unfinished(null)], [3, 0]);
});

test('the line of a project says only what is known', () => {
  assert.equal(repoLine({ group: 'App', version: '1.2.3', branch: 'main', dirty: 2, sync: 'ahead', ok: 5, skipped: 1 }, t),
    'App · 1.2.3 · main · proj.dirty:2 · proj.ahead · proj.okCount:5 · proj.skippedCount:1');
  assert.equal(repoLine({ group: '', version: null, branch: null, dirty: 0, sync: 'synced', ok: 0, skipped: 0 }, t), 'proj.okCount:0');
});

test('every end of a run is told, a failure with its reason', () => {
  assert.equal(runLine({ state: 'idle' }, t), null);
  assert.equal(runLine({ state: 'running' }, t), null);
  assert.deepEqual(runLine({ state: 'done', startedMs: 0, endedMs: 7000 }, t), { text: 'proj.run.done:0:07', bad: false });
  assert.equal(runLine({ state: 'stopped' }, t).bad, false);
  assert.equal(runLine({ state: 'timed_out' }, t).bad, true);
  assert.deepEqual(runLine({ state: 'failed', error: 'exit_code', detail: 'git is missing' }, (k) => (k === 'proj.err.exit_code' ? 'It failed.' : k)), { text: 'proj.run.failed It failed. (git is missing)', bad: true });
  const unknown = (k) => (k === 'proj.err.other' ? 'Unexpected.' : k);
  assert.equal(runLine({ state: 'failed', error: 'brand_new', detail: null }, unknown).text, 'proj.run.failed Unexpected.');
});

test('the form becomes a change, one hidden folder per line', () => {
  assert.deepEqual(changeFrom({ script: ' D:\\x\\Doctor.ps1 ', reports: '', hidden: 'Quiet\r\n\n  Den ', staleHours: '48' }),
    { change: { script: 'D:\\x\\Doctor.ps1', reports: '', staleHours: 48, hidden: ['Quiet', 'Den'] } });
  for (const staleHours of ['', '0', '1.5', 'x', '-3', '2161']) assert.equal(changeFrom({ staleHours }).error, 'proj.err.hours', staleHours);
});

// The backend sends codes; the page must have words for each of them, in both languages.
test('every code of the backend has a text', () => {
  const rust = readFileSync(new URL('../../src-tauri/src/projects.rs', import.meta.url), 'utf8').split('#[cfg(test)]')[0];
  const core = readFileSync(new URL('../../crates/memcore-core/src/doctor.rs', import.meta.url), 'utf8');
  const errors = ['settings_invalid', 'reports_missing', 'reports_refused', 'script_none', 'script_missing', 'script_refused', 'unsupported', 'already_running', 'bad_value',
    'not_started', 'exit_code', 'no_report', 'not_saved', 'empty', 'invalid', 'other_version', 'other_kind', 'too_big', 'unreadable'];
  const gaps = [...core.matchAll(/gap\([^;]*?"([a-z_]+)"\);/g)].map((m) => m[1]);
  assert.ok(new Set(gaps).size >= 8, String(gaps));
  for (const lang of ['en', 'fr']) {
    for (const e of errors) {
      assert.ok(STRINGS[lang][`proj.err.${e}`], `${lang} ${e}`);
      assert.ok(rust.includes(`"${e}"`) || core.includes(`"${e}"`), `${e} is no longer sent`);
    }
    for (const g of gaps) assert.ok(STRINGS[lang][`proj.gap.${g}`], `${lang} gap ${g}`);
  }
});

test('every text of the page exists', () => {
  const src = readFileSync(new URL('../../ui/projects-panel.js', import.meta.url), 'utf8');
  for (const [, k] of src.matchAll(/'(proj\.[A-Za-z_.]+)'/g)) assert.ok(STRINGS.en[k], k);
  for (const k of ['fresh', 'stale', 'unknown', 'high', 'medium', 'low', 'unfinished', 'filter.issue', 'filter.incomplete', 'filter.all', 'opt.ci', 'opt.audit', 'sev.none', 'sev.high', 'sev.medium', 'sev.low',
    'state.ok', 'state.incomplete', 'state.skipped', 'check.unavailable', 'check.error', 'set.script', 'set.reports', 'set.hidden', 'set.staleHours']) assert.ok(STRINGS.en[`proj.${k}`], k);
});

test('a suggestion can only be read: the page calls four commands and never builds markup', () => {
  const src = readFileSync(new URL('../../ui/projects-panel.js', import.meta.url), 'utf8');
  assert.deepEqual([...new Set([...src.matchAll(/invoke\('([a-z_]+)'/g)].map((m) => m[1]))].sort(), ['get_projects', 'run_projects', 'set_projects', 'stop_projects']);
  assert.ok(!/innerHTML|insertAdjacentHTML|eval\(/.test(src));
});
