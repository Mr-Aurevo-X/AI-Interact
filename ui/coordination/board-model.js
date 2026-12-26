// The cards of the Coordination view: one per mission, from the coordination folders and from the missions declared in the root.
// Pure (no DOM), tested by tests/js/coordination-board.test.mjs. What the documents do not say stays unknown: no percentage, no
// presence and no reading is ever supposed. A message is proposed only when the document it names was in the last listing.
import { OUTSIDE_FR, SHORT_FR } from './frame-fr.js';
import { groupOf, personOf, projectOf, topicOf, val } from './model.js';
import { baseName, fileName } from './start.js';
import { alertsOf } from './alerts-model.js';

export const STATES = ['decision', 'blocked', 'changes', 'doing', 'accepted', 'review', 'delivered', 'assigned', 'waiting', 'unknown', 'validated', 'closed', 'cancelled'];
export const FILTERS = ['open', 'decision', 'reports', 'check', 'blocked', 'closed', 'all'];
export const LEVELS = ['simple', 'standard', 'advanced'];
const CLOSED = new Set(['closed', 'cancelled']);
const FINISHED = new Set(['validated', 'closed', 'cancelled']);
const HANDED = new Set(['delivered', 'review', 'validated', 'closed']);
const OF_STATUS = { in_progress: 'doing', blocked: 'blocked', waiting_review: 'review', waiting_approval: 'decision', ready: 'assigned', planned: 'waiting', completed: 'closed', cancelled: 'cancelled' };
export const TONE = { decision: 'own', blocked: 'bad', changes: 'warn', review: 'warn', delivered: 'ok', validated: 'ok', closed: 'ok', unknown: 'warn' };

const norm = (s) => String(s ?? '').trim().toLowerCase();
export const join = (...parts) => parts.filter(Boolean).map((p, i) => (i ? String(p).replace(/^[\\/]+/, '') : String(p)).replace(/[\\/]+$/, '')).join('\\');

/** Which kind of AI a name is: `Claude 2` is a Claude. */
export const kindOf = (name) => norm(name).split(/[\s-]+/)[0];

/** Is a session of this kind of AI open in the project? It says nothing of which session, nor of what it read.
 *  here | elsewhere | none (the app follows this kind, and sees no session) | unknown (it cannot see this kind of AI) */
export function presenceOf(name, project, snap) {
  const kind = kindOf(name);
  const a = kind === 'claude' || kind === 'codex' ? (snap?.agents ?? []).find((x) => x.id === kind) : null;
  if (!a) return 'unknown';
  if (a.state === 'offline' || !a.sessions) return 'none';
  return project && (a.projects ?? []).includes(project) ? 'here' : 'elsewhere';
}

/** The folder of a coordination, in full: put together from the settings, the snapshot gives no path. */
export function folderPath(f, snap) {
  const from = f.base === 'project' ? (snap?.config?.projects ?? []).find((p) => p.id === f.project)?.path : snap?.config?.root;
  return from ? join(from, f.sub) : null;
}

function ofFolder(f, snap) {
  const p = (snap?.config?.projects ?? []).find((x) => x.id === f.project) ?? null;
  return {
    key: `f:${f.key}`, docs: f.key, id: f.id, project: p?.id ?? null, private: !!p?.private, projectName: p ? p.label : f.projectName ?? null, title: f.title, level: f.level, state: f.state, updatedMs: f.updatedMs ?? null,
    members: f.members ?? [], lots: f.lots ?? [], progress: f.progress ?? null, toClose: !!f.toClose, toCheck: f.toCheck ?? 0, files: f.files ?? [], held: f.held ?? [], heldSure: f.heldSure !== false, folder: folderPath(f, snap), mission: null,
  };
}

/** A mission declared in the root with no folder of its own: what one line says, nothing more. */
function ofMission(m, snap) {
  const own = snap?.config?.ownerName ?? '', p = projectOf(m, snap), who = val(m.owner);
  const state = groupOf(m, own) === 'owner' ? 'decision' : OF_STATUS[val(m.status)] ?? 'unknown';
  const at = Date.parse(val(m.updated) ?? '');
  const isAI = who && personOf(who, own) !== 'owner';
  const name = personOf(who, own) === 'claude' ? 'Claude' : personOf(who, own) === 'codex' ? 'Codex' : who;
  return {
    key: `m:${m.id}`, docs: null, id: m.id, project: p?.id ?? null, private: !!p?.private, projectName: p ? p.label : val(m.project), title: val(topicOf(m)), level: null, state, updatedMs: Number.isNaN(at) ? null : at,
    members: isAI ? [{ key: fileName(name), name, role: null, lead: false, reviewer: false, state, from: 'mission', done: 0, total: 0, mission: null, report: null, resume: null, replaces: null, reportState: null, reportMs: null, rev: null, note: null }] : [],
    lots: [], progress: null, toClose: false, toCheck: 0, files: [], folder: null, mission: m.id,
  };
}

const waits = (c) => !CLOSED.has(c.state) && (c.state === 'decision' || c.members.some((m) => m.state === 'decision') || c.lots.some((l) => l.state === 'decision'));
const stuck = (c) => !CLOSED.has(c.state) && (c.state === 'blocked' || c.members.some((m) => m.state === 'blocked') || c.lots.some((l) => l.state === 'blocked'));
const odd = (c) => !CLOSED.has(c.state) && (c.toClose || c.state === 'unknown');
const RANK = (c) => (waits(c) ? 0 : stuck(c) ? 1 : CLOSED.has(c.state) ? 4 : c.state === 'waiting' ? 3 : 2);

/** Every card, what waits for the owner first, then the newest. A mission that has its own folder is shown once, from there. */
export function cardsOf(snap) {
  const folders = (snap?.folders ?? []).map((f) => ofFolder(f, snap));
  const missions = (snap?.missions ?? []).map((m) => ofMission(m, snap))
    .filter((c) => !folders.some((f) => norm(f.id) === norm(c.id) && (!c.project || !f.project || f.project === c.project)));
  // A report the owner said they looked at is no longer counted. Without alerts in the snapshot, the documents alone tell.
  const toCheck = (c) => (snap?.alerts && c.docs ? alertsOf(c, snap).filter((a) => a.kind === 'report' && !a.seen).length : c.toCheck);
  return [...folders, ...missions].map((c) => ({ ...c, toCheck: toCheck(c) })).map((c) => ({ ...c, waits: waits(c), stuck: stuck(c), odd: odd(c), closed: CLOSED.has(c.state) }))
    .sort((a, b) => RANK(a) - RANK(b) || (b.updatedMs ?? 0) - (a.updatedMs ?? 0) || String(a.id).localeCompare(String(b.id), 'en', { numeric: true }));
}

const PASS = { open: (c) => !c.closed, decision: (c) => c.waits, reports: (c) => !c.closed && c.toCheck > 0, check: (c) => c.odd, blocked: (c) => c.stuck, closed: (c) => c.closed, all: () => true };

/** `project`: an id, or `?` for the projects that are not in the settings. `ai`: a kind of AI. */
export const pick = (cards, { state = 'open', project = '', ai = '', level = '' } = {}) => cards.filter((c) => (PASS[state] ?? PASS.open)(c)
  && (!project || (project === '?' ? !c.project : c.project === project)) && (!ai || c.members.some((m) => kindOf(m.name) === ai)) && (!level || c.level === level));

export const figures = (cards) => ({
  decision: cards.filter(PASS.decision).length, reports: cards.filter((c) => !c.closed).reduce((n, c) => n + c.toCheck, 0), check: cards.filter(PASS.check).length,
  blocked: cards.filter(PASS.blocked).length, open: cards.filter(PASS.open).length,
});

/** The kinds of AI named in the cards, for the filter: `[kind, name]`. */
export function aisOf(cards) {
  const out = new Map();
  for (const m of cards.flatMap((c) => c.members)) if (kindOf(m.name) && !out.has(kindOf(m.name))) out.set(kindOf(m.name), m.name.trim().split(/[\s-]+/)[0]);
  return [...out].sort((a, b) => a[1].localeCompare(b[1]));
}

const has = (card, name) => !!name && card.files.some((f) => f.name === name);

/** The short messages of a card: `{ kind, to, doc, text, now }`. `to` is null when it is up to the owner to choose who takes over.
 *  `now`: the documents say this one is due; the others stay available. Closed missions only keep their result. */
export function messagesOf(card) {
  if (!card.folder) return [];
  const out = [], S = SHORT_FR;
  const add = (kind, to, doc, now, text = S[kind]) => { if (has(card, doc)) out.push({ kind, to, doc, now, text: `${text}\n${join(card.folder, doc)}` }); };
  const lead = card.members.find((m) => m.lead)?.name ?? null;
  const ended = card.closed || card.state === 'validated';
  if (ended && card.state !== 'cancelled') add('validated', lead, has(card, 'BILAN.md') ? 'BILAN.md' : 'MISSION.md', true);
  if (card.closed) return out;
  for (const m of card.members) {
    const finished = FINISHED.has(m.state), reported = m.reportState;
    if (!m.lead && m.report) {
      // Only a report that says so is passed on as finished work.
      const kind = reported === 'blocked' || reported === 'decision' ? reported : HANDED.has(reported) ? 'done' : 'progress';
      add(kind, lead, m.report, !finished && (!reported || (m.state === reported && kind !== 'progress')));
    }
    if (m.resume) add('takeover', m.name, m.resume, !finished && !reported, S.takeover(m.replaces ?? S.anAI));
    if (m.resume && !m.lead && m.replaces) add('replaced', lead, m.resume, false, S.replaced(m.replaces, m.name));
    if (!m.lead && m.mission && !finished) {
      if (m.state === 'changes') add('changes', m.name, m.mission, true);
      else add(m.reviewer ? 'review' : 'mission', m.name, m.mission, m.state === 'assigned');
    }
  }
  // The newest of the documents that say how to go on: a later one has its date in its name.
  add('resume', null, card.files.map((f) => f.name).filter((n) => /^REPRISE-\d{8}-\d{4}\.md$/.test(n)).sort().at(-1) ?? 'REPRISE.md', false);
  return out.sort((a, b) => Number(b.now) - Number(a.now));
}

/** What the documents tell, newest first: `{ ms, kind: 'report' | 'file' | 'told' | 'seen', who, state, name }`. `events`: the changes of
 *  state the app kept, `told` with the date of the document, `seen` with the moment it noticed them. A date written in a report is what
 *  the AI declared; the date of a file only says when it was last written, not by whom. */
export function historyOf(card, now = Date.now(), events = []) {
  const told = card.members.filter((m) => m.reportMs && m.reportState).map((m) => ({ ms: m.reportMs, kind: 'report', who: m.name, state: m.reportState, name: m.report }));
  const kept = events.filter((e) => `f:${e.card}` === card.key && !told.some((x) => e.declared && x.ms === e.ms && x.who === e.who && x.state === e.state))
    .map((e) => ({ ms: e.ms, kind: e.declared ? 'told' : 'seen', who: e.who ?? null, state: e.state, name: e.doc ?? null }));
  return [...told, ...kept, ...card.files.filter((f) => f.ms && f.ms <= now + 60000).map((f) => ({ ms: f.ms, kind: 'file', name: f.name }))].sort((a, b) => b.ms - a.ms).slice(0, 60);
}

/** The documents an AI without access to the disk needs: its mission, its takeover when there is one, and the common rules. */
export const outsideDocs = (card, member) => [member.resume, member.mission, 'REGLES.md', 'MISSION.md', 'TASKS.md'].filter((n, i, all) => has(card, n) && all.indexOf(n) === i);

/** One text with those documents in full. `docs`: `[{ name, text }]`. */
export function outsideText(member, docs) {
  const F = OUTSIDE_FR;
  return [F.intro(member.name), F.rules.map((r) => `- ${r}`).join('\n'), F.back(`RETOUR-${member.key}.md`),
    ...docs.map((d) => `===== ${F.doc(d.name)} =====\n${d.text.trim()}\n===== ${F.end(d.name)} =====`)].join('\n\n');
}

/** The sensitive things found in several documents: `[{ kind, count, where: [{ name, lines }] }]`. */
export function foundIn(docs) {
  const out = new Map();
  for (const d of docs) for (const f of d.found ?? []) {
    const o = out.get(f.kind) ?? { kind: f.kind, count: 0, where: [] };
    o.count += f.count; o.where.push({ name: d.name, lines: f.lines ?? [] });
    out.set(f.kind, o);
  }
  return ['secret', 'private', 'email', 'path'].filter((k) => out.has(k)).map((k) => out.get(k));
}

/** A new line for the settings from a folder the owner picked, or null when it is already there. */
export function newProject(path, card, config) {
  const clean = norm(String(path).replace(/[\\/]+$/, '').replace(/\//g, '\\'));
  if ((config?.projects ?? []).some((p) => norm(String(p.path).replace(/[\\/]+$/, '').replace(/\//g, '\\')) === clean)) return null;
  const prefix = /^([A-Z]{2,6})-\d/.exec(card?.id ?? '')?.[1];
  const taken = (config?.projects ?? []).some((p) => (p.prefixes ?? []).includes(prefix));
  return { label: card?.projectName && card.projectName.length <= 60 ? card.projectName : baseName(path) || path, path, prefixes: prefix && !taken ? [prefix] : [], private: false };
}
