// Made-up coordination snapshot for the tests (projects Atlas and Boussole). Not a test file: the runner only takes *.test.mjs.
export const F = (value, source = 'TASKS.md:3', origin = 'declared') => ({ value, origin, source });

export function mission(id, over = {}) {
  return {
    id, title: F(`Mission ${id}`), owner: F('claude'), next: null, project: F('atlas'), priority: null, needs: null, updated: null,
    report: null, depends: null, status: F('in_progress'), statusText: null, installed: null, disagreements: [], ...over,
  };
}

/** A reservation as the backend gives it once it found the files: in the project Atlas, unless told otherwise. */
export function reservation(id, over = {}) {
  return { id, owner: 'claude', base: 'project', project: 'atlas', include: [`${id}/`], exclude: [], unseen: [], mission: null, since: null, state: 'ok', reason: null, raw: `${id}/`, ...over };
}
/** The same in the coordination folder. */
export const docs = (id, over = {}) => reservation(id, { base: 'coordination', project: null, include: [id], raw: id, ...over });

export function change(id, over = {}) {
  return { id, project: 'atlas', path: `src/${id}.rs`, holder: 'claude', by: [], unnamedBy: [], active: [], kind: 'unexplained', level: 2, alert: true, atMs: 1000, alertMs: 1000, gitMoved: false, ...over };
}

export function snapshot(over = {}) {
  return {
    revision: 1, atMs: 5000, fresh: true, status: 'ready', problem: null, heartbeatMs: 5000, skipped: 0,
    config: { enabled: true, root: 'D:\\Demo\\Coord', ownerName: 'Sam', denied: [], projects: [{ id: 'atlas', label: 'Atlas', path: 'D:\\Demo\\Atlas', prefixes: ['ATL'], private: false }, { id: 'boussole', label: 'Boussole', path: 'D:\\Demo\\Boussole', prefixes: ['BOU'], private: true }] },
    docs: [{ name: 'TASKS.md', state: 'ok', readMs: 5000 }, { name: 'LOCKS.json', state: 'ok', readMs: 5000 }],
    agents: [{ id: 'claude', state: 'write', lastMs: 4000, sessions: 1, folders: ['D:\\Demo\\Atlas'], project: 'atlas' }, { id: 'codex', state: 'offline', lastMs: 0, sessions: 0, folders: [], project: null }],
    projects: [{ id: 'atlas', label: 'Atlas', private: false, state: 'ok', branch: 'main', changed: 2, checkedMs: 5000 }],
    missions: [], reservations: [], changes: [], changesTotal: 0, lost: 0, settledEarly: 0, ...over,
  };
}
