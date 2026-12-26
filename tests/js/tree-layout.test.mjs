import test from 'node:test';
import assert from 'node:assert/strict';
import { projectHierarchy, capProjects, projectCounts } from '../../ui/engine/tree-layout.js';

// Dev (own memories) > Work Space > 03_Standalones > { AI-Interact, GamingView }; Dev > Games > Demos;
// Dev > Tracker; Outside Dev > Desktop > { Demos, Script }; Outside Dev > Cube; Sessions without folder.
const F = (label, path, parent, depth, project = null) => ({ label, path, parent, depth, project });
const GRAPH = {
  folders: [
    F('Dev', 'D:\\Code', -1, 0, 'D--Code'),
    F('Work Space', 'D:\\Code\\Work Space', 0, 1),
    F('03_Standalones', 'D:\\Code\\Work Space\\03_Standalones', 1, 2),
    F('AI-Interact', 'D:\\Code\\Work Space\\03_Standalones\\AI-Interact', 2, 3, 'ai'),
    F('GamingView', 'D:\\Code\\Work Space\\03_Standalones\\GamingView', 2, 3, 'gv'),
    F('Work Space Games', 'D:\\Code\\Work Space Games', 0, 1),
    F('Demos', 'D:\\Code\\Work Space Games\\Demos', 5, 2, 'demos'),
    F('Tracker', 'D:\\Code\\Tracker', 0, 1, 'tracker'),
    F('Outside Dev', '', -1, 0),
    F('Desktop', 'C:\\Users\\me\\Desktop', 8, 1),
    F('Demos', 'C:\\Users\\me\\Desktop\\Demos', 9, 2, 'desk-demos'),
    F('Script', 'C:\\Users\\me\\Desktop\\Script', 9, 2, 'desk-script'),
    F('Cube', 'D:\\Cube', 8, 1, 'cube'),
    F('Sessions without folder', 'C:\\x\\scratch-workspaces', -1, 0, 'C--x-scratch-workspaces-1'),
  ],
  projects: [
    { slug: 'D--Code', label: 'Dev', count: 33, node: 0, usage: 9 },
    { slug: 'ai', label: 'AI-Interact', count: 2, node: 3, aliases: ['ai-wt1', 'AI-WT2'], usage: 4 },
    { slug: 'gv', label: 'GamingView', count: 3, node: 4 },
    { slug: 'demos', label: 'Demos · Work Space Games', count: 16, node: 6 },
    { slug: 'tracker', label: 'Tracker', count: 0, node: 7, lastSession: 5 },
    { slug: 'desk-demos', label: 'Demos · Desktop', count: 0, node: 10, lastSession: 9 },
    { slug: 'desk-script', label: 'Script', count: 0, node: 11, lastSession: 1 },
    { slug: 'cube', label: 'Cube', count: 0, node: 12, lastSession: 3 },
    { slug: 'C--x-scratch-workspaces-1', label: 'Sessions without folder', count: 0, node: 13, lastSession: 7 },
  ],
};

test('hierarchy: level-1 groups under the main root, level-2 sub-groups, one Outside group, scratch apart', () => {
  const { info, groups, aliases } = projectHierarchy(GRAPH);
  assert.deepEqual(groups.map((g) => [g.label, g.kind, g.members]), [
    ['Dev', 'own', [0]], ['Work Space', 'main', [1, 2]], ['Work Space Games', 'main', [3]], ['Tracker', 'main', [4]],
    ['Outside Dev', 'outside', [5, 6, 7]], ['Sessions without folder', 'scratch', [8]],
  ]);
  assert.deepEqual(groups[1].subs.map((s) => [s.label, s.members]), [['03_Standalones', [1, 2]]]);
  assert.deepEqual(groups[4].subs.map((s) => [s.label, s.members]), [['Desktop', [5, 6]]]);
  const ai = info.get('ai');
  assert.deepEqual(ai.chain.map((c) => c.label), ['Dev', 'Work Space', '03_Standalones', 'AI-Interact']);
  assert.equal(ai.group.label, 'Work Space'); assert.equal(ai.sub.label, '03_Standalones'); assert.equal(ai.depth, 3);
  assert.equal(info.get('demos').sub, null, 'right under its group');
  assert.equal(info.get('d--code').own, true);
  assert.equal(info.get('tracker').empty, true); assert.equal(info.get('gv').empty, false);
  assert.equal(info.get('cube').sub, null);
  assert.equal(aliases.get('ai-wt2'), 'ai');
  assert.equal(groups[4].path, '', 'Outside has no folder of its own');
});

test('hierarchy: without folders every project is its own group', () => {
  const { groups, info } = projectHierarchy({ projects: [{ slug: 'a', label: 'A', count: 1 }, { slug: 'b', label: 'B', count: 0 }] });
  assert.deepEqual(groups.map((g) => [g.label, g.kind]), [['A', 'own'], ['B', 'own']]);
  assert.deepEqual(info.get('b').chain, []);
  assert.deepEqual(projectHierarchy(null).groups, []);
});

test('cap: drops projects without memories first, then the least used, then the oldest; keeps order', () => {
  assert.deepEqual(capProjects(GRAPH.projects, 20), GRAPH.projects.map((p) => p.slug));
  assert.deepEqual(capProjects(GRAPH.projects, 6), ['D--Code', 'ai', 'gv', 'demos', 'desk-demos', 'C--x-scratch-workspaces-1']);
  assert.deepEqual(capProjects(GRAPH.projects, 2), ['D--Code', 'ai']);
  assert.deepEqual(capProjects(null, 3), []);
});

test('counts: projects and projects with memories', () => {
  assert.deepEqual(projectCounts(GRAPH), { projects: 9, withMemories: 4 });
  assert.deepEqual(projectCounts({}), { projects: 0, withMemories: 0 });
});
