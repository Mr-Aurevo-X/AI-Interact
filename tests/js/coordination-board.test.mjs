import test from 'node:test';
import assert from 'node:assert/strict';
import { FILTERS, LEVELS, STATES, aisOf, cardsOf, figures, folderPath, foundIn, historyOf, messagesOf, newProject, outsideDocs, outsideText, pick, presenceOf } from '../../ui/coordination/board-model.js';
import { STRINGS } from '../../ui/i18n.js';

const mate = (name, state, over = {}) => { const key = name.toUpperCase().replace(' ', '-'); return { key, name, role: null, lead: false, reviewer: false, state, from: 'lots', done: 0, total: 0, mission: `MISSION-${key}.md`, report: null, resume: null, replaces: null, reportState: null, reportMs: null, ...over }; };
const folder = (id, over = {}) => ({ key: `k-${id}`, project: 'p1', base: 'project', sub: `AI-Coordination\\${id}`, id, title: 'T', projectName: null, level: 'standard', state: 'doing', updatedMs: 1000, members: [], lots: [], progress: null, toClose: false, toCheck: 0, files: [], ...over });
const files = (...names) => names.map((name) => ({ name, state: 'ok', size: 1, ms: 5 }));
const field = (value) => ({ value, origin: 'declared', source: 'TASKS.md:1' });
const mission = (id, status, over = {}) => ({ id, title: field(`About ${id}`), owner: field('claude'), next: null, project: field('p1'), status: field(status), updated: null, disagreements: [], ...over });
const snap = (over = {}) => ({ config: { root: 'D:\\Coord\\', ownerName: 'Sam', projects: [{ id: 'p1', label: 'Projet été', path: 'D:\\Projet été\\', prefixes: ['AB'], private: false }, { id: 'p2', label: 'Hidden', path: 'D:\\Hidden', prefixes: [], private: true }] }, agents: [], folders: [], missions: [], ...over });
const card = (f, s = {}) => cardsOf(snap({ folders: [f], ...s }))[0];

test('a mission with its own folder is shown once, an older one from its line only, with nothing made up', () => {
  const cards = cardsOf(snap({ folders: [folder('AB-1', { progress: { done: 1, total: 2, percent: 50, weighted: false } })], missions: [mission('ab-1', 'in_progress'), mission('AB-2', 'in_progress'), mission('AB-3', 'completed')] }));
  assert.deepEqual(cards.map((c) => [c.id, c.state, c.progress?.percent ?? null]), [['AB-1', 'doing', 50], ['AB-2', 'doing', null], ['AB-3', 'closed', null]]);
  assert.deepEqual(messagesOf(cards[1]), [], 'no folder, no message');
});

test('the same number in two different projects stays two missions', () => {
  assert.equal(cardsOf(snap({ folders: [folder('AB-1', { project: 'p2' })], missions: [mission('AB-1', 'ready')] })).length, 2);
});

test('what waits for the owner comes first, closed missions last', () => {
  const cards = cardsOf(snap({ folders: [folder('AB-1', { updatedMs: 9 }), folder('AB-2', { state: 'closed', updatedMs: 99 }), folder('AB-3', { members: [mate('Codex', 'decision')] }), folder('AB-4', { state: 'blocked' })] }));
  assert.deepEqual(cards.map((c) => c.id), ['AB-3', 'AB-4', 'AB-1', 'AB-2']);
  assert.deepEqual(figures(cards), { decision: 1, reports: 0, check: 0, blocked: 1, open: 3 });
});

test('an approval asked, or the owner named next, waits for the owner; the owner is not an AI of the team', () => {
  const [a, b] = cardsOf(snap({ missions: [mission('AB-1', 'waiting_approval', { owner: field('Sam') }), mission('AB-2', 'in_progress', { next: field('owner') })] }));
  assert.ok(a.waits && b.waits);
  assert.deepEqual([a.members.length, b.members[0].name], [0, 'Claude']);
});

test('filters by state, project, AI and level', () => {
  const cards = cardsOf(snap({ folders: [folder('AB-1', { members: [mate('Claude 2', 'doing'), mate('Gemini', 'doing')], toCheck: 2 }), folder('AB-2', { level: 'simple', project: 'p2', toClose: true }), folder('AB-3', { state: 'closed' }), folder('AB-4', { project: null, state: 'unknown' })] }));
  const ids = (f) => pick(cards, f).map((c) => c.id).sort();
  assert.deepEqual(ids(), ['AB-1', 'AB-2', 'AB-4']);
  assert.deepEqual(ids({ state: 'all' }).length, 4);
  assert.deepEqual(ids({ state: 'closed' }), ['AB-3']);
  assert.deepEqual(ids({ state: 'reports' }), ['AB-1']);
  assert.deepEqual(ids({ state: 'check' }), ['AB-2', 'AB-4']);
  assert.deepEqual(ids({ project: '?' }), ['AB-4']);
  assert.deepEqual(ids({ project: 'p2' }), ['AB-2']);
  assert.deepEqual(ids({ ai: 'claude' }), ['AB-1']);
  assert.deepEqual(ids({ level: 'simple' }), ['AB-2']);
  assert.deepEqual(aisOf(cards), [['claude', 'Claude'], ['gemini', 'Gemini']]);
});

test('full paths come from the settings, with spaces and accents, and never double a separator', () => {
  assert.equal(folderPath(folder('AB-1'), snap()), 'D:\\Projet été\\AI-Coordination\\AB-1');
  assert.equal(folderPath(folder('AB-1', { base: 'coordination', sub: 'AB-1' }), snap()), 'D:\\Coord\\AB-1');
  assert.equal(folderPath(folder('AB-1', { project: 'gone' }), snap()), null);
});

test('a message is proposed only when its document exists', () => {
  const team = [mate('Claude', 'doing', { lead: true, mission: null }), mate('Codex', 'assigned')];
  assert.deepEqual(messagesOf(card(folder('AB-1', { members: team }))), []);
  const [m] = messagesOf(card(folder('AB-1', { members: team, files: files('MISSION-CODEX.md') })));
  assert.equal(m.text, 'Mission attribuée. Lis et applique les consignes de :\nD:\\Projet été\\AI-Coordination\\AB-1\\MISSION-CODEX.md');
  assert.deepEqual([m.to, m.now], ['Codex', true]);
});

test('each state gives its own sentence, to the right AI', () => {
  const say = (state, over = {}, extra = {}) => messagesOf(card(folder('AB-1', { members: [mate('Claude', 'doing', { lead: true, mission: null }), mate('Codex', state, over)], files: files('MISSION-CODEX.md', 'RETOUR-CODEX.md', 'REPRISE-CODEX.md', 'REPRISE.md', 'BILAN.md'), ...extra }))).filter((m) => m.now).map((m) => [m.kind, m.to, m.doc]);
  const back = (reportState) => ({ report: 'RETOUR-CODEX.md', reportState });
  assert.deepEqual(say('delivered', back('delivered')), [['done', 'Claude', 'RETOUR-CODEX.md']]);
  assert.deepEqual(say('blocked', back('blocked')), [['blocked', 'Claude', 'RETOUR-CODEX.md']]);
  assert.deepEqual(say('decision', back('decision')), [['decision', 'Claude', 'RETOUR-CODEX.md']]);
  assert.deepEqual(say('changes', back('delivered')), [['changes', 'Codex', 'MISSION-CODEX.md']]);
  assert.deepEqual(say('assigned', { reviewer: true }), [['review', 'Codex', 'MISSION-CODEX.md']]);
  assert.deepEqual(say('assigned', { resume: 'REPRISE-CODEX.md', replaces: 'Gemini' }).map((x) => x[0]).sort(), ['mission', 'takeover']);
  assert.deepEqual(say('doing', { report: 'RETOUR-CODEX.md' }), [['progress', 'Claude', 'RETOUR-CODEX.md']], 'a report without a state is never called finished');
  assert.deepEqual(say('doing'), [], 'at work: nothing to pass on');
  assert.deepEqual(say('closed', back('delivered'), { state: 'closed' }), [['validated', 'Claude', 'BILAN.md']]);
  assert.deepEqual(say('cancelled', {}, { state: 'cancelled' }), []);
});

test('a takeover names the AI replaced only when it is written', () => {
  const text = (replaces) => messagesOf(card(folder('AB-1', { members: [mate('Codex', 'assigned', { resume: 'REPRISE-CODEX.md', replaces })], files: files('REPRISE-CODEX.md') })))[0].text;
  assert.match(text('Gemini'), /^Tu reprends la mission de Gemini\. Lis :\n/);
  assert.match(text(null), /^Tu reprends la mission de l’IA précédente\. Lis :\n/);
});

test('presence is what the app sees, never a guess', () => {
  const s = snap({ agents: [{ id: 'claude', state: 'write', sessions: 2, projects: ['p1'] }, { id: 'codex', state: 'offline', sessions: 0, projects: [] }, { id: 'other', state: 'write', sessions: 1, projects: ['p1'] }] });
  assert.equal(presenceOf('Claude 2', 'p1', s), 'here');
  assert.equal(presenceOf('Claude', 'p2', s), 'elsewhere');
  assert.equal(presenceOf('Claude', null, s), 'elsewhere');
  assert.equal(presenceOf('Codex', 'p1', s), 'none');
  assert.equal(presenceOf('Gemini', 'p1', s), 'unknown', 'another session is not taken for Gemini');
});

test('the text for an AI without access to the disk holds its documents in full and says what it cannot claim', () => {
  const c = card(folder('AB-1', { members: [mate('Gemini', 'assigned')], files: files('MISSION-GEMINI.md', 'MISSION-CODEX.md', 'REGLES.md', 'LOCKS.json') }));
  assert.deepEqual(outsideDocs(c, c.members[0]), ['MISSION-GEMINI.md', 'REGLES.md']);
  const text = outsideText(c.members[0], [{ name: 'MISSION-GEMINI.md', text: 'Do this\n' }, { name: 'REGLES.md', text: 'Rules' }]);
  for (const x of ['Tu es Gemini.', 'n’affirme jamais les avoir ouverts', 'RETOUR-GEMINI.md', '===== DOCUMENT : MISSION-GEMINI.md =====\nDo this\n===== FIN', 'Rules']) assert.ok(text.includes(x), x);
});

test('sensitive things of several documents are added up, secrets first', () => {
  const f = foundIn([{ name: 'A', found: [{ kind: 'path', count: 2, lines: [1, 4] }] }, { name: 'B', found: [{ kind: 'secret', count: 1, lines: [3] }, { kind: 'path', count: 1, lines: [2] }] }]);
  assert.deepEqual(f.map((x) => [x.kind, x.count, x.where.length]), [['secret', 1, 1], ['path', 3, 2]]);
});

test('history: what a report declares and when a file changed, newest first, nothing from the future', () => {
  const c = card(folder('AB-1', { members: [mate('Codex', 'delivered', { report: 'RETOUR-CODEX.md', reportState: 'delivered', reportMs: 50 })], files: [{ name: 'TASKS.md', ms: 80, state: 'ok' }, { name: 'BILAN.md', ms: 9e15, state: 'ok' }] }));
  assert.deepEqual(historyOf(c, 100).map((e) => [e.kind, e.name]), [['file', 'TASKS.md'], ['report', 'RETOUR-CODEX.md']]);
});

test('a folder picked becomes a line of the settings, once', () => {
  const s = snap(), c = { id: 'HUB-3', projectName: 'Hub' };
  assert.deepEqual(newProject('D:\\Demo\\Hub Two', c, s.config), { label: 'Hub', path: 'D:\\Demo\\Hub Two', prefixes: ['HUB'], private: false });
  assert.equal(newProject('d:/projet été/', c, s.config), null);
  assert.deepEqual(newProject('D:\\Other', { id: 'AB-9', projectName: null }, s.config), { label: 'Other', path: 'D:\\Other', prefixes: [], private: false });
});

test('every state, filter and level has its words in both languages', () => {
  const keys = [...STATES.map((s) => `st.${s}`), ...FILTERS.map((f) => `flt.${f}`), ...LEVELS.map((l) => `lv.${l}`), ...['here', 'elsewhere', 'none', 'unknown'].map((p) => `pr.${p}`), ...['too_big', 'unreadable', 'invalid', 'waiting'].map((f) => `file.${f}`),
    ...['mission', 'done', 'progress', 'blocked', 'decision', 'review', 'changes', 'validated', 'resume', 'takeover'].map((m) => `msg.${m}`), ...['gone', 'too_big', 'busy', 'refused', 'failed'].map((e) => `err.${e}`), ...['secret', 'private', 'email', 'path'].map((f) => `found.${f}`)];
  for (const k of keys) for (const l of ['en', 'fr']) assert.ok(STRINGS[l][`coord.b.${k}`], `${l} ${k}`);
});
