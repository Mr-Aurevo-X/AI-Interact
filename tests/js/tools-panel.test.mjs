import test from 'node:test';
import assert from 'node:assert/strict';
import { scopeChoices, badgeCount, flagIds, findingRows, summaryLine, parseArgs, toolFromForm, isPreset } from '../../ui/tools-panel.js';

const t = (k, v = {}) => (v.n != null ? `${k}:${v.n}` : k);

test('scopes keep their display order and only what the tool allows', () => {
  assert.deepEqual(scopeChoices({ scopes: ['all', 'files'] }), ['files', 'all']);
  assert.deepEqual(scopeChoices(null), []);
});
test('badge sums the file counts; flags are unique node ids', () => {
  const dto = { issues: { files: [{ nodeId: 'a/x', count: 2 }, { nodeId: 'a/x', count: 1 }, { nodeId: null, count: 4 }] } };
  assert.equal(badgeCount(dto), 7);
  assert.deepEqual(flagIds(dto), ['a/x']);
  assert.equal(badgeCount(null), 0);
});
test('finding rows are sorted by file then line and capped', () => {
  const findings = [{ file: 'b.py', line: 2, rule: 'r', message: 'm' }, { file: 'a.py', line: 9, rule: 'r', message: 'm' }, { file: 'a.py', line: 1, rule: 'r', message: 'm' }];
  const { rows, more } = findingRows({ findings });
  assert.deepEqual(rows.map((r) => r.label), ['a.py:1', 'a.py:9', 'b.py:2']);
  assert.equal(more, 0);
  const many = Array.from({ length: 250 }, (_, i) => ({ file: 'f.py', line: i, rule: 'r', message: 'm' }));
  const r = findingRows({ findings: many });
  assert.equal(r.rows.length, 200);
  assert.equal(r.more, 50);
});
test('summary line names the result', () => {
  const s = { toolName: 'ruff', scope: 'project', root: 'D:\\x\\api', findings: 3, failed: false };
  assert.equal(summaryLine(s, t), 'ruff · tools.scope.project · api · tools.findings:3');
  assert.match(summaryLine({ ...s, findings: 0 }, t), /tools\.clean$/);
  assert.match(summaryLine({ ...s, failed: true }, t), /tools\.failed$/);
  assert.match(summaryLine({ ...s, failed: true, timedOut: true }, t), /tools\.timedOutShort$/);
});
test('arguments are one per line, blanks dropped, no shell parsing', () => {
  assert.deepEqual(parseArgs('check\n\n  --x "y z" \r\n{target}'), ['check', '--x "y z"', '{target}']);
});
test('the form builds a tool or names the missing field', () => {
  assert.equal(toolFromForm({ name: ' ', command: 'x', scopes: ['all'] }).error, 'tools.errName');
  assert.equal(toolFromForm({ name: 'a', command: '', scopes: ['all'] }).error, 'tools.errCommand');
  assert.equal(toolFromForm({ name: 'a', command: 'x', scopes: [] }).error, 'tools.errScope');
  const { tool } = toolFromForm({ name: 'a', command: 'x', args: 'one\ntwo', format: 'nope', timeoutSecs: '99999', scopes: ['all', 'files'] });
  assert.equal(tool.format, 'raw');
  assert.equal(tool.timeoutSecs, 1800);
  assert.deepEqual(tool.scopes, ['files', 'all']);
  assert.deepEqual(tool.args, ['one', 'two']);
  assert.equal(tool.autoRun, false);
});
test('presets are recognised', () => {
  assert.ok(isPreset({ id: 'ruff' }));
  assert.ok(!isPreset({ id: 'custom-1' }));
});

test('once is a scope a tool can offer', async () => {
  const m = await import('../../ui/tools-panel.js');
  assert.ok(m.SCOPES.includes('once'));
  assert.deepEqual(m.scopeChoices({ scopes: ['once', 'project'] }), ['project', 'once']);
});

test('a stopped run reads stopped in the list, not run failed', () => {
  const s = { toolName: 'gitleaks', scope: 'all', root: 'D:\\Code', findings: 0, failed: false, stopped: true };
  assert.match(summaryLine(s, t), /tools\.stopped$/);
});

test('clock: m:ss, then h:mm:ss', async () => {
  const { formatClock } = await import('../../ui/tools-panel.js');
  assert.equal(formatClock(0), '0:00');
  assert.equal(formatClock(104_400), '1:44');
  assert.equal(formatClock(600_000), '10:00');
  assert.equal(formatClock(3_725_000), '1:02:05');
  assert.equal(formatClock(-5), '0:00');
  assert.equal(formatClock(undefined), '0:00');
});

test('middle ellipsis keeps both ends and the length', async () => {
  const { middleEllipsis } = await import('../../ui/tools-panel.js');
  assert.equal(middleEllipsis('short.js', 20), 'short.js');
  const s = 'crates\\memcore-core\\src\\very\\deep\\folder\\toolrun.rs';
  const out = middleEllipsis(s, 21);
  assert.equal(out.length, 21);
  assert.ok(out.startsWith('crates\\mem') && out.endsWith('toolrun.rs') && out.includes('…'), out);
  assert.equal(middleEllipsis(null, 5), '');
});

test('paths are shown relative to the run root when inside it', async () => {
  const { relativeTo } = await import('../../ui/tools-panel.js');
  assert.equal(relativeTo('D:\\Code', 'd:/code/ui/column.js'), 'ui/column.js');
  assert.equal(relativeTo('D:\\Code\\', 'D:\\Code\\ui\\column.js'), 'ui\\column.js');
  assert.equal(relativeTo('D:\\Code', 'ui\\column.js'), 'ui\\column.js', 'already relative');
  assert.equal(relativeTo('D:\\Code', 'D:\\Dev2\\x.js'), 'D:\\Dev2\\x.js', 'a sibling is not inside');
  assert.equal(relativeTo('', 'x'), 'x');
});

test('scanning diff by token; the report of an ended run is matched', async () => {
  const { scanningDiff, matchReport } = await import('../../ui/tools-panel.js');
  const a = { token: 1, toolId: 'gitleaks', root: 'D:\\Code', scope: 'all', startedMs: 1000 };
  const b = { token: 2, toolId: 'ruff', root: 'D:\\Code', scope: 'project', startedMs: 2000 };
  const d = scanningDiff([a], [{ ...a, progress: { filesRead: 3 } }, b]);
  assert.deepEqual(d.started.map((r) => r.token), [2]);
  assert.deepEqual(d.ended, []);
  assert.deepEqual(scanningDiff([a, b], []).ended.map((r) => r.token), [1, 2]);
  assert.deepEqual(scanningDiff(undefined, [a]).started.map((r) => r.token), [1]);
  const reports = [
    { id: 'new', toolId: 'gitleaks', root: 'D:\\Code', scope: 'all', startedMs: 5000, path: 'C:\\r\\new.json' },
    { id: 'mine', toolId: 'gitleaks', root: 'D:\\Code', scope: 'all', startedMs: 1000, path: 'C:\\r\\mine.json' },
    { id: 'old', toolId: 'gitleaks', root: 'D:\\Code', scope: 'all', startedMs: 500, path: 'C:\\r\\old.json' },
    { id: 'other', toolId: 'ruff', root: 'D:\\Code', scope: 'all', startedMs: 1000 },
  ];
  assert.equal(matchReport(a, reports).id, 'mine');
  assert.equal(matchReport({ ...a, root: 'D:\\X' }, reports), null);
});

test('end line of a run from its report', async () => {
  const { runEndLine, runTitle } = await import('../../ui/tools-panel.js');
  const tt = (k, v = {}) => `${k}${Object.keys(v).length ? `(${Object.values(v).join(',')})` : ''}`;
  const base = { durationMs: 104_000, findings: [], error: null, timedOut: false, stopped: false };
  assert.equal(runEndLine({ ...base, findings: [{}, {}] }, tt), 'tools.con.done(1:44) · tools.findings(2)');
  assert.equal(runEndLine(base, tt), 'tools.con.done(1:44) · tools.con.nothing');
  assert.equal(runEndLine({ ...base, timedOut: true, durationMs: 600_000 }, tt), 'tools.con.timedOut(10:00)');
  assert.equal(runEndLine({ ...base, stopped: true }, tt), 'tools.con.stopped');
  assert.equal(runEndLine({ ...base, error: 'cannot start gitleaks' }, tt), 'tools.con.failed(cannot start gitleaks)');
  const run = { toolName: 'gitleaks', scope: 'files', root: 'D:\\Code\\app', progress: { step: 2, steps: 5 } };
  assert.equal(runTitle(run, tt), 'gitleaks · tools.scope.files · app · tools.con.step(2,5)');
  assert.equal(runTitle({ ...run, progress: { step: 1, steps: 1 } }, tt), 'gitleaks · tools.scope.files · app');
});
