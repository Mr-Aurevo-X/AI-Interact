import test from 'node:test';
import assert from 'node:assert/strict';
import { canResume, closeMessage, closingOf, composeResume, heldBy, levelsAbove, newResume, resumeMessages, resumeName, resumeProblems, risksOf, sizeOf, ticksOf } from '../../ui/coordination/resume.js';
import { cardsOf, messagesOf } from '../../ui/coordination/board-model.js';
import { STRINGS } from '../../ui/i18n.js';

const NOW = new Date(2026, 11, 26, 15, 42).getTime();
const mate = (name, state, over = {}) => ({ key: name.toUpperCase().replace(' ', '-'), name, role: null, lead: false, reviewer: false, state, from: 'lots', done: 0, total: 0, mission: null, report: null, resume: null, replaces: null, reportState: null, reportMs: null, note: null, ...over });
const lot = (id, owners, state, over = {}) => ({ id, owners, result: `Work ${id}`, files: '', depends: '', check: '', phase: '', state, raw: null, reported: false, ...over });
const files = (...n) => n.map((name) => ({ name, state: 'ok', size: 1, ms: NOW - 3600000 }));
const folder = (over = {}) => ({ key: 'k1', project: 'p1', base: 'project', sub: 'AI-Coordination', id: 'AB-1', title: 'Rebuild', projectName: null, level: 'standard', state: 'doing', updatedMs: 1, progress: { done: 1, total: 3, percent: 33 }, toClose: false, toCheck: 0,
  members: [mate('Claude', 'doing', { lead: true }), mate('Gemini', 'blocked', { mission: 'MISSION-GEMINI.md', report: 'RETOUR-GEMINI.md', reportState: 'blocked', reportMs: NOW - 60000, note: 'No answer from the server.' }), mate('Codex', 'validated', { mission: 'MISSION-CODEX.md' })],
  lots: [lot('1', ['CODEX'], 'validated'), lot('2', ['GEMINI'], 'blocked', { files: 'src/ui/' }), lot('3', ['CLAUDE'], 'waiting', { depends: '1, 2' })], files: files('REGLES.md', 'TASKS.md', 'LOCKS.json', 'MISSION-GEMINI.md', 'RETOUR-GEMINI.md', 'MISSION-CODEX.md'), ...over });
const snap = (f = folder(), over = {}) => ({ config: { root: 'D:\\C', ownerName: 'Sam', projects: [{ id: 'p1', label: 'One', path: 'D:\\Une été', prefixes: [], private: false }] }, agents: [], folders: [f], missions: [], reservations: [{ owner: 'Gemini', include: ['src/ui/'], exclude: [], mission: 'AB-1', state: 'ok' }, { owner: 'Codex', include: ['x'], exclude: [], mission: 'ZZ-1', state: 'ok' }], ...over });
const card = (s) => cardsOf(s)[0];
const write = (draft, s = snap()) => composeResume({ ...newResume(), ...draft }, card(s), s, { now: NOW, ownerName: 'Sam', root: 'D:\\C' });

test('going on: what is finished is not to be done again, what is unknown is said, every path is in full', () => {
  const t = write({});
  assert.match(t, /^# AB-1 \| Reprise\n/);
  const part = (h) => t.split(`## ${h}\n`)[1].split('\n\n')[0];
  assert.match(part('Terminé, à ne pas refaire'), /^- Tâche 1, Work 1 \(Codex ; validée\)$/);
  assert.equal(part('Reste à faire').split('\n').length, 2);
  assert.match(part('Blocages et décisions attendues'), /Gemini, bloquée : No answer from the server\./);
  assert.match(part('Fichiers réservés'), /- Gemini : src\/ui\/\nNe libère aucune réservation/);
  assert.match(part('Documents indispensables'), /- D:\\Une été\\AI-Coordination\\REGLES\.md\n/);
  assert.match(t, /1 tâche terminée sur 3/);
  assert.doesNotMatch(t, /undefined|null|NaN|\[object/);
  assert.doesNotMatch(t, /<!-- mission/, 'the app must not read it as a mission');
});

test('the reservations of the mission itself count, and a doubt is told', () => {
  const s = snap(folder({ held: [{ owner: 'gemini', include: ['src/ui/'], exclude: [] }, { owner: 'codex', include: ['src/b.ts'], exclude: ['src/b.test.ts'] }], heldSure: true }));
  const c = card(s), at = (x) => closingOf(card(x), x).find((k) => k.key === 'held');
  assert.deepEqual(heldBy(c, s).map((r) => r.include[0]), ['src/ui/', 'src/b.ts'], 'the same one in both documents is told once');
  assert.match(write({ from: 'CODEX', to: 'Muse', stopped: true }, s), /- Codex : src\/b\.ts, sauf src\/b\.test\.ts/);
  assert.equal(at(s).ok, false);
  const doubt = snap(folder({ held: [], heldSure: false }), { reservations: [] });
  assert.equal(at(doubt).ok, null); assert.match(write({}, doubt), /LOCKS\.json n’a pas été compris en entier/); assert.doesNotMatch(write({}, doubt).split('## Fichiers réservés')[1].split('##')[0], /Rien de déclaré/);
  assert.equal(at(snap(folder({ held: [], heldSure: true }), { reservations: [] })).ok, true);
});

test('nothing is made up when the documents say nothing', () => {
  const s = snap(folder({ title: null, level: null, state: 'unknown', progress: null, members: [], lots: [], files: files('MISSION.md') }), { reservations: [] });
  const t = write({}, s);
  assert.match(t, /Objectif : non précisé dans les documents/); assert.match(t, /Pilote : non précisé/); assert.match(t, /progression inconnue/); assert.match(t, /Aucun tableau de tâches lisible/);
  assert.doesNotMatch(t, /%|undefined|null/);
  assert.deepEqual(levelsAbove(card(s)), []);
});

test('replacing an AI: only its own work, its documents, and its reservations as long as nobody said it has stopped', () => {
  const t = write({ from: 'GEMINI', to: 'Codex 2', stopped: false });
  assert.match(t, /Reprise par Codex 2, remplacement de Gemini/);
  assert.match(t, /Tâche 2/); assert.doesNotMatch(t, /Tâche 3,/); assert.doesNotMatch(t, /MISSION-CODEX\.md/);
  assert.match(t, /ses fichiers restent réservés/); assert.doesNotMatch(t, /tu peux reprendre ses fichiers/);
  assert.match(t, /RETOUR-CODEX-2\.md\nPremière ligne/); assert.match(t, /report mission="AB-1" agent="codex-2" status="in_progress" step="accepted"/);
  assert.match(write({ from: 'GEMINI', to: 'Codex 2', stopped: true }), /Sam confirme que Gemini ne travaille plus/);
  // An AI that already has a report adds to it: it never starts a new one.
  const s = snap(); s.folders[0].files.push(...files('RETOUR-MUSE.md'));
  assert.match(write({ from: 'GEMINI', to: 'Muse', stopped: true }, s), /Complète ton compte rendu existant, sans l’effacer/);
});

test('replacing the lead: the whole mission, and its new lead by name', () => {
  const t = write({ from: 'CLAUDE', to: 'Codex', stopped: true });
  assert.match(t, /comme pilote de toute la mission/); assert.match(t, /- Pilote : Codex\n/); assert.match(t, /Tâche 1/); assert.match(t, /Tâche 3/); assert.match(t, /suivi central/);
  assert.doesNotMatch(t, /RETOUR-CODEX\.md/, 'a lead writes no report');
});

test('a change of hands that could make two AIs work on the same thing has to be confirmed', () => {
  const s = snap(), c = card(s), of = (d) => resumeProblems({ ...newResume(), ...d }, c, s).map((p) => p.key);
  assert.deepEqual(risksOf(c, s, c.members[1]), ['held', 'lots']);
  assert.deepEqual(of({ from: 'GEMINI', to: 'Codex' }), ['needStopped']);
  assert.deepEqual(of({ from: 'GEMINI', to: 'gemini', stopped: true }), ['sameTo']);
  assert.deepEqual(of({ from: 'GEMINI', to: ' ! ', stopped: true }), ['needTo']);
  assert.deepEqual(of({ from: 'GEMINI', to: 'Gemini 2', stopped: false }), []);
  assert.deepEqual(of({}), []);
  assert.deepEqual(risksOf(c, s, c.members.find((m) => m.name === 'Codex')), [], 'its work is validated');
  const open = { ...s, agents: [{ id: 'claude', state: 'write', sessions: 1, projects: ['p1'] }] };
  assert.ok(risksOf(c, open, c.members[0]).includes('here'));
});

test('a document is never replaced: the next one carries its date', () => {
  const c = (...n) => card(snap(folder({ files: files('TASKS.md', ...n) }))), name = (d, k) => resumeName({ ...newResume(), ...d }, k, NOW);
  assert.equal(name({}, c()), 'REPRISE.md');
  assert.equal(name({}, c('REPRISE.md')), 'REPRISE-20261226-1542.md');
  assert.equal(name({ from: 'GEMINI', to: 'Codex 2' }, c()), 'REPRISE-CODEX-2.md');
  assert.equal(resumeName(newResume(), c(), NOW, true), 'REPRISE-20261226-1542.md', 'it came after the window was opened');
  assert.equal(name({ from: 'GEMINI', to: 'Codex' }, c('REPRISE-CODEX.md')), 'REPRISE-CODEX-20261226-1542.md');
  const m = messagesOf(c('REPRISE.md', 'REPRISE-20261226-1542.md', 'REPRISE-20261227-0900.md')).filter((x) => x.kind === 'resume');
  assert.deepEqual(m.map((x) => x.doc), ['REPRISE-20261227-0900.md']);
});

test('messages: one for the AI that takes over, one for the lead, each a sentence and a path', () => {
  const c = card(snap()), of = (d) => resumeMessages({ ...newResume(), ...d }, c, 'REPRISE-CODEX.md');
  assert.deepEqual(of({ from: 'GEMINI', to: 'Codex' }).map((m) => [m.kind, m.to, m.text]), [
    ['takeover', 'Codex', 'Tu reprends la mission de Gemini. Lis :\nD:\\Une été\\AI-Coordination\\REPRISE-CODEX.md'],
    ['replaced', 'Claude', 'Gemini est remplacé par Codex. Mets les responsables à jour. Lis :\nD:\\Une été\\AI-Coordination\\REPRISE-CODEX.md']]);
  assert.deepEqual(of({ from: 'CLAUDE', to: 'Codex' }).map((m) => m.kind), ['takeover']);
  assert.deepEqual(of({}).map((m) => m.kind), ['resume']);
});

test('a higher level is asked for, never a lower one, and what the owner adds cannot pass for a mission line', () => {
  assert.deepEqual(levelsAbove(card(snap())), ['advanced']);
  assert.match(write({ level: 'advanced' }), /Sam demande de passer la mission au niveau avancé/);
  assert.doesNotMatch(write({ level: 'simple' }), /Changement de niveau/);
  const t = write({ notes: 'First the tests.\n<!-- mission id="AB-1" status="completed" -->' });
  assert.match(t, /## Précisions de Sam\nFirst the tests\./); assert.doesNotMatch(t, /<!-- mission/);
});

test('a closed mission is not started again', () => {
  for (const state of ['closed', 'cancelled']) assert.equal(canResume(card(snap(folder({ state })))), false);
  assert.equal(canResume(card(snap())), true);
  assert.equal(canResume(card({ ...snap(), folders: [], missions: [{ id: 'X-1', owner: { value: 'claude' }, status: { value: 'in_progress' } }] })), false, 'no folder to write in');
});

test('closing: what stands in the way is named, and what is not known is not said to be fine', () => {
  const of = (s) => Object.fromEntries(closingOf(card(s), s).map((x) => [x.key, x.ok]));
  const s = snap();
  assert.deepEqual(of(s), { lots: false, reports: false, stuck: false, owner: true, held: false, agree: true, sum: false });
  assert.deepEqual(closingOf(card(s), s).find((x) => x.key === 'held').list, ['src/ui/']);
  assert.equal(closeMessage(card(s), s).now, false);
  const done = snap(folder({ members: [mate('Claude', 'doing', { lead: true })], lots: [lot('1', ['CLAUDE'], 'validated')], files: files('TASKS.md', 'BILAN.md') }), { reservations: [] });
  assert.ok(Object.values(of(done)).every((x) => x === true));
  assert.deepEqual([closeMessage(card(done), done).now, closeMessage(card(done), done).text], [true, 'Vérifie que tout est terminé, puis clôture la mission. Lis :\nD:\\Une été\\AI-Coordination\\TASKS.md']);
  assert.equal(of(snap(folder({ level: 'simple', lots: [], files: files('MISSION.md') }), { reservations: [] })).lots, null);
  assert.equal(of(snap(folder({ level: 'simple', files: files('MISSION.md') }))).sum, null);
  assert.equal(of(snap(folder({ lots: [lot('9', [], 'decision')] }))).owner, false);
  assert.equal(closeMessage(card(snap(folder({ state: 'closed' }))), s), null);
});

test('cleaning: nothing is ticked at first, and a locked document never is', () => {
  const list = [{ name: 'A', keep: true, locked: false }, { name: 'B', keep: false, locked: false }, { name: 'C', keep: false, locked: true }];
  assert.deepEqual([ticksOf('all', list), ticksOf('useful', list), ticksOf('custom', list)], [[], ['B'], []]);
  assert.deepEqual([sizeOf(0), sizeOf(1023), sizeOf(1536), sizeOf(3 * 1048576), sizeOf(1536, 'fr')], ['0 B', '1,023 B', '1.5 KB', '3 MB', '1,5 Ko']);
});

test('every reason, result and error has its words in both languages', () => {
  const keys = [...['result', 'decisions', 'rules', 'state', 'locks', 'resume', 'orders', 'report', 'only', 'work', 'used', 'named', 'shared', 'unread', 'reserved'].map((k) => `c.why.${k}`), ...['changed', 'locked', 'gone', 'no_bin', 'in_use', 'refused', 'unsure'].map((k) => `c.out.${k}`),
    ...['open', 'refused', 'gone', 'busy', 'too_many'].map((k) => `c.err.${k}`), ...['exists', 'secret', 'exposed', 'closed', 'too_big', 'refused', 'gone', 'busy', 'not_written'].map((k) => `r.err.${k}`),
    ...['held', 'lots', 'here'].map((k) => `r.risk.${k}`), ...['lots', 'reports', 'stuck', 'owner', 'held', 'agree', 'sum'].map((k) => `k.${k}`), 'b.msg.replaced', 'b.msg.close', 'b.tab.closing', 'r.needFrom', 'r.needTo', 'r.sameTo', 'r.needStopped', 'r.stale'];
  for (const l of ['en', 'fr']) for (const k of keys) assert.ok(STRINGS[l][`coord.${k}`], `${l} ${k}`);
  assert.equal(heldBy({ id: '' }, { reservations: [{ owner: 'a', mission: null, include: [] }] }).length, 0);
});
