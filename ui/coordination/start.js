// "Start a coordination": the draft of a mission for several AIs, the suggested level and the first message for the lead AI.
// Pure (no DOM), tested by tests/js/coordination-start.test.mjs. Nothing here creates a file: the lead AI does, once the owner
// has pasted the message. The message is in French, like the hand-off text (frame-fr.js).
import { SIZE_WORDS, START_FR as F } from './frame-fr.js';

export const LEVELS = ['simple', 'standard', 'advanced'];
/** Offered by name; any other AI is typed in. None is tied to a vendor or needs to be installed. */
export const KNOWN_AIS = ['Claude', 'Codex', 'Gemini', 'Muse', 'ChatGPT', 'Copilot', 'Cursor'];
const LONG = 600, MEDIUM = 160;   // characters of a request

let lastId = 0;
const member = (base, name, custom = false) => ({ id: ++lastId, base, name, role: '', custom });

/** An empty form: Claude leads, Codex helps, the level follows the suggestion until one is chosen. */
export function newDraft() {
  const team = [member('Claude', 'Claude'), member('Codex', 'Codex')];
  return { name: '', path: '', what: '', level: null, team, lead: team[0].id, notes: '', limits: '', checks: '', text: null };
}

/** Adds an AI. The second one of a kind numbers both: "Claude" becomes "Claude 1" and "Claude 2". Without a name: a custom one. */
export function addMember(draft, base = null) {
  if (!base) { draft.team.push(member(null, '', true)); return; }
  const same = draft.team.filter((m) => m.base === base);
  if (same.length === 1) same[0].name = `${base} 1`;
  const top = Math.max(0, ...same.map((m) => Number(m.name.slice(base.length)) || 0));
  draft.team.push(member(base, same.length ? `${base} ${top + 1}` : base));
}

/** Removes an AI; the first one left leads when the lead goes, and the last of a kind loses its number. */
export function removeMember(draft, id) {
  const gone = draft.team.find((m) => m.id === id);
  if (!gone || draft.team.length < 2) return;
  draft.team = draft.team.filter((m) => m !== gone);
  if (draft.lead === id) draft.lead = draft.team[0].id;
  const same = gone.base ? draft.team.filter((m) => m.base === gone.base) : [];
  if (same.length === 1) same[0].name = gone.base;
}

const plain = (s) => String(s ?? '').normalize('NFD').replace(/\p{M}/gu, '').toLowerCase();
// Invisible and control characters never reach the message; a field of one line keeps one line.
const clean = (s) => String(s ?? '').replace(/\r\n?|[\u2028\u2029]/g, '\n').replace(/[^\P{C}\n\t]/gu, '').replace(/\n{3,}/g, '\n\n').trim();
const line = (s) => clean(s).replace(/\s+/g, ' ');

/** The name of an AI in a file name: capitals, digits and dashes only. */
export const fileName = (name) => plain(name).toUpperCase().replace(/[^A-Z0-9]+/g, '-').replace(/^-+|-+$/g, '');

/** A folder as typed, pasted ("Copy as path" adds quotes) or chosen. */
export function cleanPath(raw) {
  const p = line(raw).replace(/^"(.*)"$/, '$1').trim();
  return /^([a-z]:)?[\\/]$/i.test(p) ? p : p.replace(/[\\/]+$/, '');
}
export const isFullPath = (p) => /^[a-z]:[\\/]/i.test(p) || /^\\\\[^\\]+\\[^\\]+/.test(p) || /^\/[^/]/.test(p);
export const baseName = (p) => (/^[a-z]:[\\/]?$/i.test(p) ? '' : p.split(/[\\/]/).filter(Boolean).pop() ?? '');
const join = (folder, name) => `${folder}${/[\\/]$/.test(folder) ? '' : /^\//.test(folder) ? '/' : '\\'}${name}`;

/** The level that fits the request, and why: `{ level, why }` with `why` one of phases | team | long | short | parts. A suggestion only. */
export function suggestLevel(draft) {
  const words = plain([draft.what, draft.notes, draft.limits].join('\n')), size = clean(draft.what).length, n = draft.team.length;
  if (SIZE_WORDS.advanced.test(words)) return { level: 'advanced', why: 'phases' };
  if (n > 4) return { level: 'advanced', why: 'team' };
  if (size > LONG) return { level: 'advanced', why: 'long' };
  if (size > MEDIUM) return { level: 'standard', why: 'parts' };
  if (size && SIZE_WORDS.simple.test(words)) return { level: 'simple', why: 'short' };
  return { level: 'standard', why: 'parts' };
}
export const levelOf = (draft) => draft.level ?? suggestLevel(draft).level;

/** What is missing before the message can be copied, in the order of the form: `[{ field, key }]`. */
export function problems(draft) {
  const out = [], path = cleanPath(draft.path);
  if (!line(draft.name)) out.push({ field: 'name', key: 'needName' });
  if (!isFullPath(path)) out.push({ field: 'path', key: path ? 'badPath' : 'needPath' });
  if (!clean(draft.what)) out.push({ field: 'what', key: 'needWhat' });
  if (draft.team.length < 2) out.push({ field: 'team', key: 'needTeam' });
  const seen = new Set();
  for (const m of draft.team) {
    const f = fileName(m.name);
    if (!f) out.push({ field: `ai-${m.id}`, key: 'needAi' });
    else if (seen.has(f)) out.push({ field: `ai-${m.id}`, key: 'sameAi' });
    seen.add(f);
  }
  return out;
}

const listed = (names) => (names.length < 2 ? names.join('') : `${names.slice(0, -1).join(', ')} ${F.and} ${names.at(-1)}`);

function documents(level, others) {
  const each = others.flatMap((m) => { const f = fileName(m.name) || 'IA', n = line(m.name) || F.other; return [[`MISSION-${f}.md`, F.brief(n)], [`RETOUR-${f}.md`, F.back(n)]]; });
  const own = level === 'simple' ? [['MISSION.md', F.mission]] : [['REGLES.md', F.rules], ['TASKS.md', F.tasks], ['LOCKS.json', F.locks]];
  return [...own, ...each, ...(level === 'simple' ? [] : [['BILAN.md', F.report]])].map(([n, what]) => `- ${n} : ${what}`)
    .concat(level === 'advanced' ? [`- ${F.extra}`] : []);
}

/** The whole first message. `root`: the folder of the central follow-up, when one is set up. A missing field shows as such. */
export function composeStart(draft, { ownerName = '', root = '' } = {}) {
  const lead = draft.team.find((m) => m.id === draft.lead) ?? draft.team[0], others = draft.team.filter((m) => m !== lead);
  const nameOf = (m) => line(m.name) || F.other, level = levelOf(draft), path = cleanPath(draft.path) || F.todo;
  const folder = join(path, 'AI-Coordination'), central = cleanPath(root), owner = line(ownerName);
  const bullets = (list) => list.map((x) => `- ${x}`), block = (title, text) => (clean(text) ? ['', title, clean(text)] : []);
  const steps = F.steps({ folder, sub: join(folder, '[identifiant]'), central: central && join(central, 'TASKS.md') });
  return [
    F.you(nameOf(lead)),
    '', F.project, line(draft.name) || F.todo, path,
    '', `${F.request}${owner ? ` (${owner})` : ''}`, clean(draft.what) || F.todo,
    '', F.team, ...[lead, ...others].map((m) => `- ${nameOf(m)} : ${m === lead ? `${F.lead}${line(m.role) ? `, ${line(m.role)}` : ''}` : line(m.role) || F.free}`),
    ...block(F.notes, draft.notes), ...block(F.limits, draft.limits), ...block(F.checks, draft.checks),
    '', `${F.level} : ${F.levels[level][0]}`, F.levels[level][1], F.docs, ...documents(level, others),
    '', F.before, ...steps.map((s, i) => `${i + 1}. ${s}`),
    ...others.map((m) => `   ${F.short}\n   ${join(folder, `MISSION-${fileName(m.name) || 'IA'}.md`)}`),
    '', F.during, ...bullets(F.duringLines), '', F.safety, ...bullets(F.safetyLines), '', F.end, ...bullets(F.endLines),
    ...(central ? ['', F.full(join(central, 'BINOME.md'))] : []),
    // The team comes last, on purpose: it is what the AI has read most recently when it starts.
    '', F.start, F.you(nameOf(lead)), ...(others.length ? [F.withWhom(listed(others.map(nameOf)))] : []),
  ].join('\n');
}
