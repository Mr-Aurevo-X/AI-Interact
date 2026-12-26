// What the Coordination view shows, computed from a snapshot of the backend. Pure (no DOM), tested by
// tests/js/coordination-model.test.mjs. A snapshot field of a mission is `{ value, origin, source }` or null.
export const val = (f) => (f && typeof f === 'object' && 'value' in f ? f.value : f ?? null);
export const srcOf = (f) => (f && typeof f === 'object' ? f.source ?? null : null);
export const originOf = (f) => (f && typeof f === 'object' ? f.origin ?? null : null);

/** The view counts as frozen when the backend heartbeat is older than three rounds (a round is about 5 s). */
export const STALE_MS = 15000;
/** More alerts than this in one round fold into a single row. */
export const ALERT_FOLD = 20;

/** Groups of the mission list, in reading order. `folded`: closed by default. */
export const GROUPS = [
  { key: 'owner', icon: 'hand' }, { key: 'blocked', icon: 'stop' }, { key: 'doing', icon: 'play' }, { key: 'review', icon: 'eye' },
  { key: 'todo', icon: 'circle' }, { key: 'unknown', icon: 'help' }, { key: 'done', icon: 'check', folded: true },
];
const BY_STATUS = { blocked: 'blocked', in_progress: 'doing', waiting_review: 'review', ready: 'todo', planned: 'todo', completed: 'done', cancelled: 'done' };
const CLOSED = new Set(['completed', 'cancelled']);

const norm = (s) => String(s ?? '').trim().toLowerCase();

/** What a mission is about: its title, or the sentence its status was read from (a plain task line has no title). */
export const topicOf = (m) => (val(m?.title) ? m.title : m?.statusText ? { value: m.statusText, origin: 'deduced', source: srcOf(m.status) } : null);

/** Who a name stands for: `claude`, `codex`, `owner` (that word, or the name given in the settings), null otherwise. */
export function personOf(who, ownerName) {
  const w = norm(who);
  if (w === 'claude' || w === 'codex' || w === 'owner') return w;
  return w && w === norm(ownerName) ? 'owner' : null;
}

/** Group key of a mission: waits for the owner (approval asked, or next actor is the owner) comes before its status. */
export function groupOf(m, ownerName) {
  const status = val(m.status);
  if (CLOSED.has(status)) return 'done';
  if (status === 'waiting_approval' || personOf(val(m.next), ownerName) === 'owner') return 'owner';
  return BY_STATUS[status] ?? 'unknown';
}

/** True when `who` (a name written in a document) is the agent `id` (claude | codex | other). Exactly: "not Codex" is not Codex. */
export function isAgent(who, id) {
  const w = norm(who);
  if (!w) return false;
  return id === 'other' ? w !== 'claude' && w !== 'codex' : w === id;
}

/** The configured project a mission names, by its id or its label, exactly. Null when none or several answer to that name. */
export function projectOf(m, snap) {
  const name = val(m?.project), w = norm(name), list = snap?.config?.projects ?? [];
  if (!w) return null;
  const byId = list.filter((p) => p.id === name);
  const found = byId.length ? byId : list.filter((p) => norm(p.id) === w || norm(p.label) === w);
  return found.length === 1 ? found[0] : null;
}

/** True when a mission is about a private project, or may be: what a document says of it must not leave the app then. Nobody can
 *  tell a path in a sentence for sure, so this is decided for the whole mission: its project, the project whose prefix its
 *  number has, or files of a private project reserved for it. A project that is not recognised may be the private one. */
export function mayBePrivate(m, snap) {
  const secret = (snap?.config?.projects ?? []).filter((p) => p.private);
  if (!secret.length) return false;
  const project = projectOf(m, snap), prefix = norm(String(m?.id ?? '').split('-')[0]);
  return !project || project.private || secret.some((p) => (p.prefixes ?? []).some((x) => norm(x) === prefix)
    || (snap.reservations ?? []).some((r) => r.project === p.id && r.mission && norm(r.mission) === norm(m.id)));
}

/** The reservations that matter for a mission, by where they are. The mission page and the hand-off text both read this.
 *  `here`: its project, every holder. `docs`: the coordination documents. `elsewhere`: reserved for this very mission in another
 *  project. `idle`: without effect. `others`: how many more there are in other projects (their paths would be misread here). */
export function reservationScope(m, snap) {
  const project = projectOf(m, snap);
  const out = { project, here: [], docs: [], elsewhere: [], idle: [], others: 0 };
  for (const r of snap?.reservations ?? []) {
    const placed = r.base === 'coordination' || (r.base === 'project' && r.project);
    if (r.state !== 'ok' || !placed || !r.include?.length) out.idle.push(r);
    else if (r.base === 'coordination') out.docs.push(r);
    else if (project && r.project === project.id) out.here.push(r);
    else if (r.mission && r.mission === m.id) out.elsewhere.push(r);
    else out.others += 1;
  }
  return out;
}

/** Missions as `[{ key, icon, folded, items }]` in reading order, empty groups left out. */
export function groupMissions(missions, { ownerName = '', project = null, agent = null } = {}) {
  const keep = (missions ?? []).filter((m) => (!project || val(m.project) === project) && (!agent || isAgent(val(m.owner), agent)));
  return GROUPS.map((g) => ({ ...g, items: keep.filter((m) => groupOf(m, ownerName) === g.key) })).filter((g) => g.items.length);
}

/** "I checked it" lives in the page: an alert stays hidden while the stored time is not older than the alert. */
export const isSeen = (c, seen) => (seen?.[c.id] ?? -1) >= (c.alertMs ?? c.atMs ?? 0);

/** Alerting changes that were not checked yet. */
export const visibleAlerts = (changes, seen) => (changes ?? []).filter((c) => c.alert && !isSeen(c, seen));

/** Rows of the alert list: each alert, or one single row when there are more than ALERT_FOLD of them. */
export function alertRows(changes, seen) {
  const list = visibleAlerts(changes, seen);
  if (list.length > ALERT_FOLD) return [{ id: 'group', group: true, count: list.length, changes: list }];
  return list.map((c) => ({ id: c.id, group: false, change: c }));
}

/** Sentence of a change: i18n key and its variables, from the kind the backend decided. `name` turns an id into a name. */
export const changeText = (c, name = (id) => id) =>
  ({ key: `coord.c.${c.kind}`, vars: { holder: c.holder ? name(c.holder) : '', by: (c.by ?? []).map(name).join(', ') } });

/** Agents that wrote around that time without naming a file (null when there is none): information, never an accusation. */
export const unnamedText = (c, name = (id) => id) =>
  ((c.unnamedBy ?? []).length ? { key: 'coord.c.unnamed', vars: { by: c.unnamedBy.map(name).join(', ') } } : null);

/** Other agents at work right there at that time (null when there is none): information, never a proof of who wrote. */
export const activeText = (c, name = (id) => id) =>
  ((c.active ?? []).length ? { key: 'coord.c.active', vars: { by: c.active.map(name).join(', ') } } : null);

/** The five figures of the strip. */
export function stripFigures(snap, seen) {
  const missions = snap?.missions ?? [];
  const own = snap?.config?.ownerName ?? '';
  const count = (key) => missions.filter((m) => groupOf(m, own) === key).length;
  const agents = snap?.agents ?? [];
  return {
    owner: count('owner'),
    check: visibleAlerts(snap?.changes, seen).length + missions.filter((m) => (m.disagreements ?? []).length).length,
    blocked: count('blocked'),
    doing: count('doing'),
    on: agents.filter((a) => a.state !== 'offline').length,
    total: agents.length,
  };
}

/** One card per agent: declared missions in progress, reservations, alerts. */
export function agentCards(snap, seen) {
  const own = snap?.config?.ownerName ?? '';
  const alerts = visibleAlerts(snap?.changes, seen);
  return (snap?.agents ?? []).map((a) => ({
    ...a,
    offline: a.state === 'offline',
    missions: (snap.missions ?? []).filter((m) => val(m.status) === 'in_progress' && isAgent(val(m.owner), a.id) && groupOf(m, own) !== 'owner'),
    reservations: (snap.reservations ?? []).filter((r) => isAgent(r.owner, a.id)).length,
    alerts: alerts.filter((c) => [c.holder, ...(c.by ?? [])].some((who) => isAgent(who, a.id))).length,
  }));
}

/** Time since which the data is frozen, or null while the backend still beats. */
export function frozenSince(snap, now) {
  if (!snap || snap.status !== 'ready') return null;
  return now - (snap.heartbeatMs ?? 0) > STALE_MS ? snap.heartbeatMs || null : null;
}

/** Which screen: loading (no answer yet, or the first read is running), off, problem (nothing was read: no figure may be
 *  shown, not even a zero), or the data. */
export function screenOf(snap) {
  if (!snap) return 'loading';
  if (snap.status === 'off') return 'off';
  if (snap.problem || snap.status === 'stopped') return 'problem';
  if (snap.status === 'starting' && !(snap.docs ?? []).some((d) => d.state === 'ok')) return 'loading';
  return 'data';
}

/** Documents that could not be read or understood (shown as a banner with their last valid time). */
export const badDocs = (snap) => (snap?.docs ?? []).filter((d) => d.state !== 'ok' && d.state !== 'waiting');

/** Projects git could not tell about: their files are unknown, not unchanged. */
export const badProjects = (snap) => (snap?.projects ?? []).filter((p) => p.state !== 'ok');

/** When the documents were last looked at (the snapshot itself is built at every request, read or not). */
export const readAt = (snap) => Math.max(0, ...(snap?.docs ?? []).map((d) => d.readMs ?? 0));

/** Nothing declared: documents read, but no mission and no reservation. */
export const isEmpty = (snap) => screenOf(snap) === 'data' && !(snap.missions ?? []).length && !(snap.reservations ?? []).length;

/** Project filter choices: the configured projects that appear somewhere. */
export const projectChoices = (snap) => (snap?.config?.projects ?? []).map((p) => ({ id: p.id, label: p.label, private: !!p.private }));

/** Reservations and changes of one project (null = all). */
export const forProject = (list, project) => (project ? (list ?? []).filter((x) => x.project === project) : list ?? []);

/** Age of a moment as an i18n key and a count, or null when it is unknown. */
export function agoOf(ms, now) {
  if (!ms) return null;
  const s = Math.max(0, Math.round((now - ms) / 1000));
  if (s < 60) return { key: 'coord.agoS', n: s };
  if (s < 3600) return { key: 'coord.agoM', n: Math.floor(s / 60) };
  return { key: 'coord.agoH', n: Math.floor(s / 3600) };
}

/** Moved by the clock alone, or by the revision counter: shown in place by the view, never a reason to redraw. */
const CLOCK = new Set(['revision', 'atMs', 'fresh', 'heartbeatMs', 'readMs', 'checkedMs', 'lastMs']);
/** The part of a snapshot that decides what is drawn: equal signatures mean the DOM stays as it is. */
export const signature = (snap, seen) => JSON.stringify([snap ?? null, seen], (k, v) => (CLOCK.has(k) ? undefined : v));
