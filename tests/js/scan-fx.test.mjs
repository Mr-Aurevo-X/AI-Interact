import test from 'node:test';
import assert from 'node:assert/strict';
import { routeScanRoot, createScanTimeline, SCAN_TIMING as T } from '../../ui/engine/scan-fx.js';

const PROJECTS = [
  { slug: 'D--Code', path: 'D:\\Code' },
  { slug: 'D--Code-Work-Space', path: 'D:\\Code\\Work Space' },
  { slug: 'D--Code-Work-Space-03-Standalones-AI-Interact', path: 'D:\\Code\\Work Space\\03_Standalones\\AI-Interact' },
  { slug: 'D--Code-Work-Space-03-Standalones-AI', path: 'D:\\Code\\Work Space\\03_Standalones\\AI' },
  { slug: 'D--Cube', path: 'D:\\Cube' },
  { slug: 'E--Work-a', path: 'E:\\Work\\a' },
  { slug: 'E--Work-b', path: 'E:\\Work\\b' },
  { slug: 'E--Work-deep-c', path: 'E:\\Work\\deep\\c' },
];
const route = (r) => routeScanRoot(r, PROJECTS);

test('a scanned folder goes to the deepest project holding it', () => {
  assert.equal(route('D:\\Code\\Work Space\\03_Standalones\\AI-Interact'), 'd--code-work-space-03-standalones-ai-interact');
  assert.equal(route('d:/code/work space/03_standalones/ai-interact/src-tauri/'), 'd--code-work-space-03-standalones-ai-interact');
  // a sibling sharing a prefix is not inside
  assert.equal(route('D:\\Code\\Work Space\\03_Standalones\\AI'), 'd--code-work-space-03-standalones-ai');
  // a folder of groups without a project of its own: its nearest project above
  assert.equal(route('D:\\Code\\Work Space\\01_Hubs'), 'd--code-work-space');
  assert.equal(route('D:\\Code'), 'd--code', 'the root above every Dev project is the Dev node');
});

test('a folder above projects but held by none goes to the head project inside it; unknown roots: null', () => {
  assert.equal(route('E:\\Work'), 'e--work-a', 'shallowest inside, first on a tie');
  assert.equal(route('E:\\'), 'e--work-a');
  assert.equal(route('C:\\Elsewhere'), null);
  assert.equal(route(''), null);
  assert.equal(route(null), null);
  assert.equal(routeScanRoot('D:\\Code', null), null);
});

test('files route like folders (open findings dot)', () => {
  assert.equal(route('D:\\Cube\\src\\main.rs'), 'd--cube');
  assert.equal(route('D:\\Code\\notes.md'), 'd--code');
});

const dto = (scanning = [], reports = [], files = []) => ({ running: scanning.length, scanning, reports, issues: { sessions: {}, files } });
const run = (toolName, root) => ({ toolId: toolName, toolName, root, scope: 'project' });
const rep = (id, toolName, root, findings, failed = false) => ({ id, toolId: toolName, toolName, root, findings, failed, scope: 'project', startedMs: 1 });
const CUBE = 'd--cube';

test('first update learns old reports without flashing; a running scan sweeps in then out', () => {
  const tl = createScanTimeline();
  const ev0 = tl.update(dto([], [rep('old', 'ruff', 'D:\\Cube', 4)]), route, 0);
  assert.deepEqual(ev0, []);
  assert.equal(tl.busy(0), false, 'nothing moves at rest');
  const ev1 = tl.update(dto([run('gitleaks', 'D:\\Cube')], [rep('old', 'ruff', 'D:\\Cube', 4)]), route, 1000);
  assert.deepEqual(ev1, [{ type: 'scan', key: CUBE, tools: ['gitleaks'] }]);
  let s = tl.sample(CUBE, 1000 + T.sweepIn / 2);
  assert.ok(Math.abs(s.sweep - 0.5) < 1e-9, 'fading in');
  s = tl.sample(CUBE, 1000 + T.turn / 4);
  assert.ok(Math.abs(s.angle - Math.PI / 2) < 1e-9, 'a quarter turn');
  assert.equal(s.sweep, 1);
  assert.ok(tl.busy(5000));
  // the run ends clean
  const ev2 = tl.update(dto([], [rep('n1', 'gitleaks', 'D:\\Cube', 0), rep('old', 'ruff', 'D:\\Cube', 4)]), route, 5000);
  assert.deepEqual(ev2, [{ type: 'done', key: CUBE, tone: 'ok', count: 0, tools: ['gitleaks'] }]);
  s = tl.sample(CUBE, 5000);
  assert.equal(s.flash, 1); assert.equal(s.tone, 'ok'); assert.equal(s.sweep, 1);
  s = tl.sample(CUBE, 5000 + T.sweepOut / 2);
  assert.ok(s.sweep > 0.49 && s.sweep < 0.51, 'fading out');
  const end = 5000 + Math.max(T.sweepOut, T.flash) + 1;
  assert.equal(tl.sample(CUBE, end).sweep, 0);
  assert.equal(tl.sample(CUBE, end).flash, 0);
  assert.equal(tl.busy(end), false, 'still again after the fade');
  tl.prune(end);
  assert.equal(tl.size(), 0);
});

test('findings: amber flash with the count, then a steady dot until a clean run', () => {
  const tl = createScanTimeline();
  tl.update(dto(), route, 0);
  tl.update(dto([run('gitleaks', 'D:\\Cube')]), route, 100);
  const files = [{ path: 'D:\\Cube\\.env', count: 2 }, { path: 'D:\\Cube\\a.py', count: 1 }];
  const ev = tl.update(dto([], [rep('r1', 'gitleaks', 'D:\\Cube', 3)], files), route, 2000);
  assert.deepEqual(ev, [{ type: 'done', key: CUBE, tone: 'warn', count: 3, tools: ['gitleaks'] }]);
  const late = 2000 + 10000;
  let s = tl.sample(CUBE, late);
  assert.equal(s.dot, 1); assert.equal(s.open, 3); assert.equal(s.sweep, 0); assert.equal(s.flash, 0);
  assert.equal(tl.busy(late), false, 'the dot does not move');
  // a later run finds nothing: the issues are gone, the dot fades out
  tl.update(dto([run('gitleaks', 'D:\\Cube')], [rep('r1', 'gitleaks', 'D:\\Cube', 3)], files), route, late);
  tl.update(dto([], [rep('r2', 'gitleaks', 'D:\\Cube', 0), rep('r1', 'gitleaks', 'D:\\Cube', 3)], []), route, late + 3000);
  s = tl.sample(CUBE, late + 3000 + T.dotOut / 2);
  assert.ok(s.dot > 0.49 && s.dot < 0.51);
  assert.equal(tl.sample(CUBE, late + 3000 + T.dotOut).dot, 0);
});

test('several tools on one project: one sweep listing them; a failed run ends idle', () => {
  const tl = createScanTimeline();
  tl.update(dto(), route, 0);
  const ev = tl.update(dto([run('gitleaks', 'D:\\Cube'), run('ruff', 'D:\\Cube\\src'), run('ruff', 'D:\\Cube')]), route, 10);
  assert.deepEqual(ev, [{ type: 'scan', key: CUBE, tools: ['gitleaks', 'ruff'] }]);
  assert.deepEqual(tl.scanning(CUBE), ['gitleaks', 'ruff']);
  const ev2 = tl.update(dto([run('ruff', 'D:\\Cube')], [rep('f', 'gitleaks', 'D:\\Cube', 0, true)]), route, 20);
  assert.deepEqual(ev2, [{ type: 'scan', key: CUBE, tools: ['ruff'] }], 'the list shrinks; a failed run while another runs says nothing');
  const ev3 = tl.update(dto([], [rep('f2', 'ruff', 'D:\\Cube', 0, true), rep('f', 'gitleaks', 'D:\\Cube', 0, true)]), route, 30);
  assert.deepEqual(ev3, [{ type: 'idle', key: CUBE }]);
  assert.equal(tl.sample(CUBE, 30).flash, 0, 'no flash for a failed run');
});

test('"All code folders": the sweep moves from project to project as the jobs proceed', () => {
  const tl = createScanTimeline();
  tl.update(dto(), route, 0);
  tl.update(dto([run('gitleaks', 'E:\\Work\\a')]), route, 100);
  const ev = tl.update(dto([run('gitleaks', 'E:\\Work\\b')], [rep('a', 'gitleaks', 'E:\\Work\\a', 1)]), route, 900);
  assert.deepEqual(ev, [
    { type: 'scan', key: 'e--work-b', tools: ['gitleaks'] },
    { type: 'done', key: 'e--work-a', tone: 'warn', count: 1, tools: ['gitleaks'] },
  ]);
  assert.equal(tl.sample('e--work-a', 900).sweep, 1, 'still visible, fading from now');
  assert.ok(tl.sample('e--work-a', 900 + T.sweepOut).sweep === 0);
  assert.ok(tl.sample('e--work-b', 900 + T.sweepIn).sweep === 1);
  // unknown roots have no effect
  assert.deepEqual(tl.update(dto([run('gitleaks', 'Z:\\nowhere')], [rep('a', 'gitleaks', 'E:\\Work\\a', 1)]), route, 1000).filter((e) => e.type === 'scan'), []);
});

test('a run that leaves the list without any report (crashed runner) ends idle', () => {
  const tl = createScanTimeline();
  tl.update(dto(), route, 0);
  tl.update(dto([run('gitleaks', 'D:\\Cube')]), route, 10);
  assert.deepEqual(tl.update(dto(), route, 500), [{ type: 'idle', key: CUBE }]);
  assert.equal(tl.sample(CUBE, 500 + T.sweepOut).sweep, 0);
});
