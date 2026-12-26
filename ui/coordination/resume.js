// "Go on or hand over": the text of a takeover document, and the checks before a mission is closed.
// Pure (no DOM), tested by tests/js/coordination-resume.test.mjs. The text only repeats what the documents say, with where it comes
// from; what they do not say is written as unknown. It is in French, like the documents (frame-fr.js).
import { RESUME_FR as F, SHORT_FR } from './frame-fr.js';
import { alertsOf } from './alerts-model.js';
import { LEVELS, historyOf, join, kindOf, presenceOf } from './board-model.js';
import { fileName } from './start.js';

const ENDED = new Set(['validated', 'closed', 'cancelled']);
const REPORTED = new Set(['delivered', 'review', 'waiting', 'decision', 'blocked', 'changes']);
const has = (card, name) => card.files.some((f) => f.name === name);
const two = (n) => String(n).padStart(2, '0');
const local = (ms) => { const d = new Date(ms); return `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())} ${two(d.getHours())}:${two(d.getMinutes())}`; };
const line = (s) => String(s ?? '').replace(/[\p{C}\s]+/gu, ' ').trim();
const text = (s) => String(s ?? '').replace(/\r\n?/g, '\n').replace(/[^\P{C}\n\t]/gu, '').replace(/<!--|-->/g, '').trim();

/** An empty form. `from`: the key of the AI that is replaced; '' = the coordination goes on with whoever comes. */
export const newResume = () => ({ from: '', to: '', stopped: null, level: '', notes: '' });

export const canResume = (card) => !!card.docs && !!card.folder && !card.closed;
/** The levels above the one of the mission. An unknown level has none: nothing says which is above. */
export const levelsAbove = (card) => (LEVELS.includes(card.level) ? LEVELS.slice(LEVELS.indexOf(card.level) + 1) : []);

/** Reservations of a mission, in its own `LOCKS.json` and in the central one; for one AI, only its own. A number is shared by every
 *  session of a kind: too much is told rather than too little. */
export function heldBy(card, snap, member = null) {
  const seen = new Set(), id = (r) => `${kindOf(r.owner)} ${r.include.join('|')}`.toLowerCase();
  return [...(card.held ?? []).map((r) => ({ ...r, state: 'ok' })), ...(snap?.reservations ?? []).filter((r) => r.mission && r.mission === card.id)]
    .filter((r) => (!member || kindOf(r.owner) === kindOf(member.name)) && !seen.has(id(r)) && seen.add(id(r)));
}
const mine = (card, m) => card.lots.filter((l) => l.owners.includes(m.key));

/** Why a replacement could make two AIs work on the same thing: `held` | `lots` | `here`. Empty when nothing says so. */
export function risksOf(card, snap, member) {
  if (!member || ENDED.has(member.state)) return [];
  const out = [];
  if (heldBy(card, snap, member).length || mine(card, member).some((l) => l.files && !ENDED.has(l.state))) out.push('held');
  if (mine(card, member).some((l) => !ENDED.has(l.state)) || !REPORTED.has(member.reportState)) out.push('lots');
  if (presenceOf(member.name, card.project, snap) === 'here') out.push('here');
  return out;
}

/** What is missing before the document can be created: `[{ field, key }]`. */
export function resumeProblems(draft, card, snap) {
  if (!draft.from) return [];
  const out = [], from = card.members.find((m) => m.key === draft.from), to = fileName(draft.to);
  if (!from) return [{ field: 'from', key: 'needFrom' }];
  if (!to || to.length > 24) out.push({ field: 'to', key: 'needTo' });
  else if (to === from.key) out.push({ field: 'to', key: 'sameTo' });
  if (risksOf(card, snap, from).length && draft.stopped === null) out.push({ field: 'stopped', key: 'needStopped' });
  return out;
}

/** The name of the document: a first one has none of a date, the next ones do, since a document is never replaced. */
export function resumeName(draft, card, now = Date.now(), taken = false) {
  const base = draft.from ? `REPRISE-${fileName(draft.to)}` : 'REPRISE';
  if (!taken && !has(card, `${base}.md`)) return `${base}.md`;
  return `${base}-${local(now).replace(/[-:]/g, '').replace(' ', '-')}.md`;
}

const bullets = (list, none = F.none) => (list.length ? list.map((x) => `- ${x}`) : [`- ${none}`]);
const nameIn = (card, key) => card.members.find((m) => m.key === key)?.name ?? key;

function lotLine(card, l) {
  const more = [l.owners.length ? l.owners.map((k) => nameIn(card, k)).join(', ') : F.nobody, F.states[l.state] ?? F.states.unknown, l.files && `${F.files} : ${l.files}`, l.depends && `${F.after} : ${l.depends}`, l.check && `${F.check} : ${l.check}`];
  return `${F.lot} ${l.id}${l.result ? `, ${l.result}` : ''} (${more.filter(Boolean).join(' ; ')})`;
}
/** The reader gives `codex` for a known AI: the document shows the name it has in the mission. */
function holder(card, owner) {
  const same = card.members.filter((m) => kindOf(m.name) === kindOf(owner));
  return card.members.find((m) => m.key === fileName(owner))?.name ?? (same.length === 1 ? same[0].name : owner);
}
const heldLine = (card, r) => `${holder(card, r.owner)} : ${r.include.join(', ')}${r.exclude?.length ? `, ${F.except} ${r.exclude.join(', ')}` : ''}${r.state === 'ok' ? '' : ` (${F.unclear})`}`;

/** The whole document. Facts first, then what to do, then the documents to read. */
export function composeResume(draft, card, snap, { now = Date.now(), ownerName = '', root = '' } = {}) {
  const from = draft.from ? card.members.find((m) => m.key === draft.from) ?? null : null, to = line(draft.to) || F.other;
  const lead = card.members.find((m) => m.lead) ?? null, takesLead = !!from?.lead, owner = line(ownerName) || F.owner;
  const lots = from && !takesLead ? mine(card, from) : card.lots;
  const ended = lots.filter((l) => ENDED.has(l.state)), left = lots.filter((l) => !ENDED.has(l.state));
  const people = from && !takesLead ? [from] : card.members;
  const last = historyOf(card, now, snap?.history ?? [])[0] ?? null;
  const held = heldBy(card, snap, from && !takesLead ? from : null).map((r) => heldLine(card, r));
  const doc = (n) => join(card.folder, n);
  const key = from ? fileName(to) : null, back = `RETOUR-${key}.md`, back0 = key && has(card, back);
  const main = ['REGLES.md', 'TASKS.md', 'MISSION.md', 'DECISIONS.md', 'ARCHITECTURE.md', 'LOCKS.json'].filter((n) => has(card, n));
  const own = people.flatMap((m) => [m.mission, m.report]).filter((n) => n && has(card, n));
  const stops = people.filter((m) => m.state === 'blocked' || m.state === 'decision').map((m) => `${m.name}, ${F.states[m.state]} : ${m.note ?? F.seeReport(m.report ?? 'TASKS.md')}`)
    .concat(lots.filter((l) => !l.owners.length && (l.state === 'blocked' || l.state === 'decision')).map((l) => lotLine(card, l)));
  const reports = people.filter((m) => m.report).map((m) => `${m.name} : ${F.states[m.reportState] ?? F.states.unknown}${m.reportMs ? `, ${local(m.reportMs)}` : ''}, ${F.inDoc} ${m.report}`);
  const event = (e) => (e.kind === 'file' ? F.fileChanged(e.name) : `${e.who ?? F.mission} : ${F.states[e.state] ?? F.states.unknown}${e.kind === 'seen' ? F.noticed : ''}`);
  const level = levelsAbove(card).includes(draft.level) ? draft.level : null;
  const steps = !from ? F.stepsResume : takesLead ? F.stepsLead(from.name) : F.stepsTakeover(from.name, lead?.name ?? F.theLead);
  return [
    `# ${card.id || F.noId} | ${from ? F.titleFor(to, from.name) : F.title}`, '',
    from ? F.introFor(to, from.name, takesLead) : F.intro,
    F.madeBy(local(now)), '',
    `- ${F.goal} : ${line(card.title) || F.unknown}${main.includes('REGLES.md') || main.includes('MISSION.md') ? `. ${F.goalIn(main.includes('REGLES.md') ? 'REGLES.md' : 'MISSION.md')}` : ''}`,
    `- ${F.place} : ${card.projectName ? `${line(card.projectName)}, ` : ''}\`${card.folder}\``,
    `- ${F.lead} : ${takesLead ? to : lead?.name ?? F.unknown}`,
    `- ${F.level} : ${F.levels[card.level] ?? F.unknown}`,
    `- ${F.state} : ${F.states[card.state] ?? F.states.unknown}${card.progress ? `, ${F.count(card.progress.done, card.progress.total)}` : `, ${F.noCount}`}`,
    `- ${F.last} : ${last ? `${local(last.ms)}, ${event(last)}` : F.unknown}`,
    '', `## ${F.ended}`, ...bullets(ended.map((l) => lotLine(card, l)), lots.length ? F.none : F.noTable),
    '', `## ${F.left}`, ...bullets(left.map((l) => lotLine(card, l)), lots.length ? F.none : F.noTable),
    '', `## ${F.reports}`, ...bullets(reports), F.reportsHint,
    '', `## ${F.decisions}`, `- ${has(card, 'DECISIONS.md') ? F.decisionsIn('DECISIONS.md') : F.decisionsIn(main.includes('TASKS.md') ? 'TASKS.md' : 'MISSION.md')}`,
    '', `## ${F.stops}`, ...bullets(stops, F.noneSaid),
    '', `## ${F.held}`, ...(held.length || card.heldSure !== false ? bullets(held, F.noneSaid) : []), ...(card.heldSure === false ? [`- ${F.heldUnsure}`] : []),
    ...(from ? [draft.stopped === true ? F.free(owner, from.name) : F.notFree(owner, from.name)] : [F.heldHint(owner)]),
    ...(level ? ['', `## ${F.up}`, F.upTo(owner, F.levels[level]), ...bullets(F.upSteps[level])] : []),
    ...(text(draft.notes) ? ['', `## ${F.notes(owner)}`, text(draft.notes)] : []),
    '', `## ${F.next}`, ...steps.map((s, i) => `${i + 1}. ${s}`),
    '', `## ${F.read}`, ...bullets([...new Set([...main, ...own])].map(doc)), ...(root ? [`- ${F.commonRules(join(root, 'BINOME.md'))}`] : []),
    ...(from && !takesLead ? ['', back0 ? F.backAgain(doc(back)) : F.back(doc(back), card.id, key.toLowerCase())] : []), '',
  ].join('\n');
}

/** The messages to pass on once the document exists: one for the AI that takes over, one for the lead who has to know. */
export function resumeMessages(draft, card, name) {
  const path = join(card.folder, name), from = card.members.find((m) => m.key === draft.from), lead = card.members.find((m) => m.lead);
  if (!from) return [{ kind: 'resume', to: null, text: `${SHORT_FR.resume}\n${path}` }];
  const out = [{ kind: 'takeover', to: line(draft.to), text: `${SHORT_FR.takeover(from.name)}\n${path}` }];
  if (!from.lead && lead) out.push({ kind: 'replaced', to: lead.name, text: `${SHORT_FR.replaced(from.name, line(draft.to))}\n${path}` });
  return out;
}

/** What the lead has to check before a mission is closed: `[{ key, ok, list }]`. `ok` is null when the documents do not tell.
 *  It is a help, never a decision: only the lead closes, and only the documents say that it was done. */
export function closingOf(card, snap) {
  const alerts = alertsOf(card, snap), of = (...k) => alerts.filter((a) => k.includes(a.kind));
  const open = card.lots.filter((l) => !ENDED.has(l.state)), late = card.members.filter((m) => !m.lead && (m.mission || m.report) && !ENDED.has(m.state));
  const held = heldBy(card, snap);
  const waiting = [...card.members.filter((m) => m.state === 'decision').map((m) => m.name), ...card.lots.filter((l) => !l.owners.length && l.state === 'decision').map((l) => l.id)];
  const stuck = [...card.members.filter((m) => m.state === 'blocked').map((m) => m.name), ...card.lots.filter((l) => !l.owners.length && l.state === 'blocked').map((l) => l.id)];
  const odd = of('mismatch', 'unread');
  const sum = has(card, 'BILAN.md') ? true : card.level === 'simple' ? null : false;
  return [
    { key: 'lots', ok: card.lots.length ? !open.length : null, list: open.map((l) => l.id) },
    { key: 'reports', ok: !late.length, list: late.map((m) => m.name) },
    { key: 'stuck', ok: !stuck.length && card.state !== 'blocked', list: stuck },
    { key: 'owner', ok: !waiting.length && card.state !== 'decision', list: waiting },
    { key: 'held', ok: held.length ? false : card.heldSure === false ? null : true, list: held.flatMap((r) => r.include).slice(0, 6) },
    { key: 'agree', ok: !odd.length && card.state !== 'unknown', list: [...new Set(odd.map((a) => a.doc).filter(Boolean))] },
    { key: 'sum', ok: sum, list: [] },
  ];
}
/** The message that asks the lead to check and close. */
export function closeMessage(card, snap) {
  const doc = ['TASKS.md', 'MISSION.md'].find((n) => has(card, n));
  return doc && card.folder && !card.closed ? { kind: 'close', to: card.members.find((m) => m.lead)?.name ?? null, doc, now: closingOf(card, snap).every((x) => x.ok !== false), text: `${SHORT_FR.close}\n${join(card.folder, doc)}` } : null;
}

/** The names ticked by each choice of the cleaning window. Locked documents never are. */
export function ticksOf(choice, list) {
  return choice === 'useful' ? list.filter((p) => !p.keep && !p.locked).map((p) => p.name) : [];
}
export function sizeOf(bytes, lang = 'en') {
  const u = lang === 'fr' ? ['o', 'Ko', 'Mo'] : ['B', 'KB', 'MB'];
  const [n, k] = bytes < 1024 ? [bytes, 0] : bytes < 1048576 ? [bytes / 1024, 1] : [bytes / 1048576, 2];
  return `${n.toLocaleString(lang, { maximumFractionDigits: k ? 1 : 0 })} ${u[k]}`;
}
