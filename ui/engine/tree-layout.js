// Pure reading of the project folder tree (no three.js or DOM), tested by tests/js/tree-layout.test.mjs.
// The graph carries `folders` (depth-first nodes: { label, path, parent (-1 at the top), depth, project }) and every
// project ({ slug, label, count, path, sessions, lastSession, aliases, node, usage }) in the same order. The styles
// group projects by the level-1 folder under the main root ("Dev" -> its workspaces, Tracker...), sub-group them
// by level 2 (01_Hubs, 03_Standalones...); projects outside the main root form one "Outside" group, sub-grouped by
// their first folder (Desktop, a drive folder); the temporary session folders are a group of their own.

/** Kind of a top-level node: the main root, the "Outside" node, or the temporary sessions project. */
function topKind(f) {
  if (f.project && /scratch-workspaces/i.test(String(f.project))) return 'scratch';
  return f.path ? 'main' : 'outside';
}

/**
 * Hierarchy of the projects of a graph (only those in `graph.projects`, in that order). Returns
 *   info:   Map(slug lowercase -> { slug, index, node, depth, chain: [{ key, label, path }, top first], kind, group, sub,
 *           own, empty })
 *           group / sub: { key, label, path } (sub null when the project sits right under its group);
 *           own: the project is its group's own folder (Dev's own memories); empty: no memories.
 *   groups: [{ key, label, path, kind ('main' | 'outside' | 'scratch' | 'own'), members: [project index],
 *              subs: [{ key, label, path, members }] }] in tree order.
 *   aliases: Map(merged slug lowercase -> slug).
 * Without `folders` (older payloads, demo data), every project is its own group.
 */
export function projectHierarchy(graph) {
  const folders = Array.isArray(graph?.folders) ? graph.folders : [];
  const list = Array.isArray(graph?.projects) ? graph.projects : [];
  const info = new Map(), aliases = new Map(), groups = [], byKey = new Map();
  const node = (i) => (Number.isInteger(i) && i >= 0 && i < folders.length ? folders[i] : null);
  const ref = (i) => { const f = node(i); return f ? { key: 'n' + i, label: String(f.label ?? ''), path: String(f.path ?? '') } : null; };
  list.forEach((p, index) => {
    const slug = String(p.slug);
    for (const a of p.aliases || []) aliases.set(String(a).toLowerCase(), slug);
    let chainIds = [];
    for (let i = p.node, guard = 0; node(i) && guard < 64; i = node(i).parent, guard++) chainIds.unshift(i);
    let group, sub = null, kind, own = false;
    if (!chainIds.length) {                                   // no tree: a group per project
      group = { key: 'p:' + slug, label: String(p.label ?? slug), path: String(p.path ?? '') }; kind = 'own';
    } else {
      const top = node(chainIds[0]); kind = topKind(top);
      if (kind === 'main') {
        if (chainIds.length === 1) { group = { ...ref(chainIds[0]), key: 'own:' + chainIds[0] }; kind = 'own'; own = true; }
        else { group = ref(chainIds[1]); if (chainIds.length >= 4) sub = ref(chainIds[2]); }
      } else if (kind === 'outside') {
        group = ref(chainIds[0]); if (chainIds.length >= 3) sub = ref(chainIds[1]);
      } else group = ref(chainIds[0]);
    }
    let g = byKey.get(group.key);
    if (!g) { g = { ...group, kind, members: [], subs: [] }; byKey.set(group.key, g); groups.push(g); }
    g.members.push(index);
    if (sub) {
      let s = g.subs.find((x) => x.key === sub.key);
      if (!s) { s = { ...sub, members: [] }; g.subs.push(s); }
      s.members.push(index);
    }
    info.set(slug.toLowerCase(), {
      slug, index, node: chainIds.length ? chainIds[chainIds.length - 1] : -1, depth: chainIds.length - 1,
      chain: chainIds.map(ref), kind, group, sub, own, empty: !(Number(p.count) > 0),
    });
  });
  return { info, groups, aliases };
}

/**
 * At most `max` projects, in their order: when there are more, the ones dropped first are those without memories,
 * then the least used (30-day usage), then the oldest session. Returns the kept slugs.
 */
export function capProjects(projects, max) {
  const list = Array.isArray(projects) ? projects : [];
  if (list.length <= max) return list.map((p) => String(p.slug));
  const score = (p) => (Number(p.count) > 0 ? 1e15 : 0) + (Number(p.usage) || 0) * 1e13 + (Number(p.lastSession) || 0) / 1e3;
  const keep = new Set(list.map((p, i) => ({ i, s: score(p) })).sort((a, b) => (b.s - a.s) || (a.i - b.i)).slice(0, Math.max(0, max)).map((o) => o.i));
  return list.filter((_, i) => keep.has(i)).map((p) => String(p.slug));
}

/** Counter of the map: memories, projects, projects with memories. */
export function projectCounts(graph) {
  const list = Array.isArray(graph?.projects) ? graph.projects : [];
  return { projects: list.length, withMemories: list.filter((p) => Number(p.count) > 0).length };
}

/**
 * Nerve-tree shape (helix-layout.js nerveTree) of projects given in order with their `chain` and `kind` (from
 * projectHierarchy), `leafOf(i)` = leaf index of project i (its ganglion). The main root's content branches from the
 * first junction (its own project marked `own`), every other top-level node is a lesser side branch. Returns null
 * when no project has a chain (no folder tree).
 */
export function treeShape(list, leafOf = (i) => i) {
  const entries = Array.isArray(list) ? list : [];
  if (!entries.some((e) => e?.chain?.length)) return null;
  const tops = [], loose = [];
  const child = (map, ref) => { let n = map.get(ref.key); if (!n) { n = { ...ref, children: new Map(), leaves: [] }; map.set(ref.key, n); } return n; };
  const topMap = new Map(), kindOf = new Map();
  entries.forEach((e, i) => {
    const leaf = leafOf(i);
    if (!Number.isInteger(leaf) || leaf < 0) return;
    const chain = e?.chain || [];
    if (!chain.length) { if (!loose.includes(leaf)) loose.push(leaf); return; }
    if (!topMap.has(chain[0].key)) { tops.push(chain[0].key); kindOf.set(chain[0].key, e.kind === 'own' ? 'main' : e.kind); }
    let n = child(topMap, chain[0]);
    for (const ref of chain.slice(1)) n = child(n.children, ref);
    if (!n.leaves.includes(leaf)) n.leaves.push(leaf);
  });
  const placed = new Set(loose);                               // a merged ganglion is placed once
  const own = (n) => n.leaves.filter((l) => !placed.has(l) && placed.add(l)).map((l) => ({ leaf: l, own: true }));
  const item = (n) => {
    const mine = own(n), kids = [...n.children.values()].map(item).filter(Boolean);
    if (!kids.length) return mine.length === 1 ? { leaf: mine[0].leaf } : mine.length ? { key: n.key, label: n.label, path: n.path, children: mine } : null;
    return { key: n.key, label: n.label, path: n.path, children: [...mine, ...kids] };
  };
  const shape = { main: loose.map((l) => ({ leaf: l })), side: [] };
  for (const key of tops) {
    const n = topMap.get(key);
    if (kindOf.get(key) === 'main') shape.main.unshift(...own(n), ...[...n.children.values()].map(item).filter(Boolean));
    else { const it = item(n); if (it) shape.side.push(it); }
  }
  return shape;
}
