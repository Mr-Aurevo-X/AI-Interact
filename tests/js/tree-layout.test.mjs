import test from 'node:test';
import assert from 'node:assert/strict';
import { projectHierarchy, capProjects, projectCounts, treeShape } from '../../ui/engine/tree-layout.js';
import { nerveTree, NERVE, ganglionRadius } from '../../ui/engine/helix-layout.js';

// Dev (own memories) > Work Space > 03_Standalones > { AI-Interact, GamingView }; Dev > Games > Decomp;
// Dev > Triade; Outside Dev > Desktop > { Decomp, Script }; Outside Dev > Cube; Sessions without folder.
const F = (label, path, parent, depth, project = null) => ({ label, path, parent, depth, project });
const GRAPH = {
  folders: [
    F('Dev', 'D:\\Code', -1, 0, 'D--Code'),
    F('Work Space', 'D:\\Code\\Work Space', 0, 1),
    F('03_Standalones', 'D:\\Code\\Work Space\\03_Standalones', 1, 2),
    F('AI-Interact', 'D:\\Code\\Work Space\\03_Standalones\\AI-Interact', 2, 3, 'ai'),
    F('GamingView', 'D:\\Code\\Work Space\\03_Standalones\\GamingView', 2, 3, 'gv'),
    F('Work Space Games', 'D:\\Code\\Work Space Games', 0, 1),
    F('Decomp', 'D:\\Code\\Work Space Games\\Decomp', 5, 2, 'decomp'),
    F('Triade', 'D:\\Code\\Triade', 0, 1, 'triade'),
    F('Outside Dev', '', -1, 0),
    F('Desktop', 'C:\\Users\\me\\Desktop', 8, 1),
    F('Decomp', 'C:\\Users\\me\\Desktop\\Decomp', 9, 2, 'desk-decomp'),
    F('Script', 'C:\\Users\\me\\Desktop\\Script', 9, 2, 'desk-script'),
    F('Cube', 'D:\\Cube', 8, 1, 'cube'),
    F('Sessions without folder', 'C:\\x\\scratch-workspaces', -1, 0, 'C--x-scratch-workspaces-1'),
  ],
  projects: [
    { slug: 'D--Code', label: 'Dev', count: 33, node: 0, usage: 9 },
    { slug: 'ai', label: 'AI-Interact', count: 2, node: 3, aliases: ['ai-wt1', 'AI-WT2'], usage: 4 },
    { slug: 'gv', label: 'GamingView', count: 3, node: 4 },
    { slug: 'decomp', label: 'Decomp · Work Space Games', count: 16, node: 6 },
    { slug: 'triade', label: 'Triade', count: 0, node: 7, lastSession: 5 },
    { slug: 'desk-decomp', label: 'Decomp · Desktop', count: 0, node: 10, lastSession: 9 },
    { slug: 'desk-script', label: 'Script', count: 0, node: 11, lastSession: 1 },
    { slug: 'cube', label: 'Cube', count: 0, node: 12, lastSession: 3 },
    { slug: 'C--x-scratch-workspaces-1', label: 'Sessions without folder', count: 0, node: 13, lastSession: 7 },
  ],
};

test('hierarchy: level-1 groups under the main root, level-2 sub-groups, one Outside group, scratch apart', () => {
  const { info, groups, aliases } = projectHierarchy(GRAPH);
  assert.deepEqual(groups.map((g) => [g.label, g.kind, g.members]), [
    ['Dev', 'own', [0]], ['Work Space', 'main', [1, 2]], ['Work Space Games', 'main', [3]], ['Triade', 'main', [4]],
    ['Outside Dev', 'outside', [5, 6, 7]], ['Sessions without folder', 'scratch', [8]],
  ]);
  assert.deepEqual(groups[1].subs.map((s) => [s.label, s.members]), [['03_Standalones', [1, 2]]]);
  assert.deepEqual(groups[4].subs.map((s) => [s.label, s.members]), [['Desktop', [5, 6]]]);
  const ai = info.get('ai');
  assert.deepEqual(ai.chain.map((c) => c.label), ['Dev', 'Work Space', '03_Standalones', 'AI-Interact']);
  assert.equal(ai.group.label, 'Work Space'); assert.equal(ai.sub.label, '03_Standalones'); assert.equal(ai.depth, 3);
  assert.equal(info.get('decomp').sub, null, 'right under its group');
  assert.equal(info.get('d--code').own, true);
  assert.equal(info.get('triade').empty, true); assert.equal(info.get('gv').empty, false);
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
  assert.deepEqual(capProjects(GRAPH.projects, 6), ['D--Code', 'ai', 'gv', 'decomp', 'desk-decomp', 'C--x-scratch-workspaces-1']);
  assert.deepEqual(capProjects(GRAPH.projects, 2), ['D--Code', 'ai']);
  assert.deepEqual(capProjects(null, 3), []);
});

test('counts: projects and projects with memories', () => {
  assert.deepEqual(projectCounts(GRAPH), { projects: 9, withMemories: 4 });
  assert.deepEqual(projectCounts({}), { projects: 0, withMemories: 0 });
});

test('shape: the main root branches at the first fork, its own memories first, the rest on side branches', () => {
  const { info } = projectHierarchy(GRAPH);
  const list = GRAPH.projects.map((p) => info.get(p.slug.toLowerCase()));
  const shape = treeShape(list);
  const show = (it) => (it.children ? { [it.label]: it.children.map(show) } : it.own ? `own:${it.leaf}` : it.leaf);
  assert.deepEqual(shape.main.map(show), ['own:0', { 'Work Space': [{ '03_Standalones': [1, 2] }] }, { 'Work Space Games': [3] }, 4]);
  assert.deepEqual(shape.side.map(show), [{ 'Outside Dev': [{ Desktop: [5, 6] }, 7] }, 8]);
  assert.equal(treeShape(list.map(() => ({ chain: [] }))), null);
  // merged leaves (same ganglion) appear once
  const merged = treeShape(list, (i) => (i === 2 ? 1 : i));
  assert.deepEqual(merged.main.map(show)[1], { 'Work Space': [{ '03_Standalones': [1] }] });
});

test('nerve tree with a folder shape: folder branches, own ganglion near the fork, side branches from the trunk top', () => {
  const { info } = projectHierarchy(GRAPH);
  const list = GRAPH.projects.map((p) => info.get(p.slug.toLowerCase()));
  const counts = GRAPH.projects.map((p) => p.count);
  const T = nerveTree(counts, treeShape(list));
  assert.deepEqual(T.leafNode.map((id) => id >= 0), counts.map(() => true), 'one ganglion per project');
  const node = (i) => T.nodes[T.leafNode[i]];
  assert.equal(node(0).parent, 1, 'Dev\'s own memories hang from the first junction');
  assert.ok(node(0).len < Math.min(...[4].map((i) => node(i).len)), 'on a short branch');
  const folderOf = (label) => T.nodes.find((o) => o.folder?.label === label);
  for (const l of ['Work Space \u203a 03_Standalones', 'Work Space Games', 'Outside Dev', 'Desktop']) assert.ok(folderOf(l), l);
  assert.equal(folderOf('Work Space \u203a 03_Standalones').parent, 1, 'a folder holding one folder: one branch');
  assert.equal(folderOf('Outside Dev').parent, 0, 'Outside Dev leaves the trunk top');
  assert.equal(node(8).parent, 0, 'temporary sessions too');
  const under = (id, anc) => { for (let x = id; x >= 0; x = T.nodes[x].parent) if (x === anc) return true; return false; };
  assert.ok(under(T.leafNode[1], folderOf('Work Space \u203a 03_Standalones').id) && under(T.leafNode[2], folderOf('Work Space \u203a 03_Standalones').id));
  assert.ok(under(T.leafNode[5], folderOf('Desktop').id) && !under(T.leafNode[7], folderOf('Desktop').id));
  assert.equal(T.ganglia[4].r, NERVE.gEmpty, 'no memories: a small empty ganglion');
  assert.equal(T.ganglia[3].r, ganglionRadius(16));
  for (let a = 0; a < counts.length; a++) for (let b = a + 1; b < counts.length; b++) {
    const A = T.ganglia[a], B = T.ganglia[b];
    assert.ok(Math.hypot(A.c.x - B.c.x, A.c.y - B.c.y, A.c.z - B.c.z) >= A.r + B.r, `ganglia ${a} and ${b} overlap`);
  }
  assert.deepEqual(nerveTree(counts, treeShape(list)), T, 'deterministic');
});
