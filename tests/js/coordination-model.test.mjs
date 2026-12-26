import test from 'node:test';
import assert from 'node:assert/strict';
import { ALERT_FOLD, activeText, agoOf, STALE_MS, agentCards, alertRows, badDocs, badProjects, changeText, frozenSince, groupMissions, groupOf, isAgent, isEmpty, personOf, projectOf, readAt, reservationScope, screenOf, signature, stripFigures, unnamedText, visibleAlerts } from '../../ui/coordination/model.js';
import { STRINGS, createT } from '../../ui/i18n.js';
import { F, change, docs, mission, reservation, snapshot } from './coordination-fixture.mjs';

const st = (id, status, over = {}) => mission(id, { status: F(status), ...over });

test('a mission waits for the owner when approval is asked or when the next actor is the owner', () => {
  assert.equal(groupOf(st('A-1', 'waiting_approval'), 'Sam'), 'owner');
  assert.equal(groupOf(st('A-2', 'in_progress', { next: F('sam') }), 'Sam'), 'owner');
  assert.equal(groupOf(st('A-3', 'in_progress', { next: F('Codex') }), 'Sam'), 'doing');
  assert.equal(groupOf(st('A-4', 'blocked', { next: F('Sam') }), ''), 'blocked');
  assert.equal(groupOf(st('A-5', 'in_progress', { next: F('owner') }), ''), 'owner', 'the reader already turned the name into "owner"');
});

test('a person is an agent, the owner by that word or by name, or nobody we know', () => {
  assert.equal(personOf('Claude', 'Sam'), 'claude');
  assert.equal(personOf('owner', ''), 'owner');
  assert.equal(personOf(' sam ', 'Sam'), 'owner');
  assert.equal(personOf('Lou', 'Sam'), null);
  assert.equal(personOf(null, ''), null);
});

test('a closed mission never asks for the owner, even when it names them', () => {
  assert.equal(groupOf(st('A-1', 'completed', { next: F('Sam') }), 'Sam'), 'done');
  assert.equal(groupOf(st('A-2', 'cancelled'), 'Sam'), 'done');
});

test('groups come in reading order, an unrecognised status has its own group and closed ones are folded', () => {
  const ms = [st('A-1', 'completed'), st('A-2', 'ready'), st('A-3', 'unknown'), st('A-4', 'waiting_review'), st('A-5', 'in_progress'), st('A-6', 'blocked'), st('A-7', 'waiting_approval'), st('A-8', 'planned')];
  const g = groupMissions(ms, { ownerName: 'Sam' });
  assert.deepEqual(g.map((x) => x.key), ['owner', 'blocked', 'doing', 'review', 'todo', 'unknown', 'done']);
  assert.equal(g.find((x) => x.key === 'todo').items.length, 2);
  assert.equal(g.find((x) => x.key === 'done').folded, true);
  assert.equal(g.find((x) => x.key === 'doing').folded, undefined);
});

test('empty groups are left out and a missing status counts as unrecognised', () => {
  const g = groupMissions([mission('A-1', { status: null })]);
  assert.deepEqual(g.map((x) => x.key), ['unknown']);
});

test('the project and agent filters narrow the missions', () => {
  const ms = [st('A-1', 'ready'), st('B-1', 'ready', { project: F('boussole'), owner: F('Codex') })];
  assert.deepEqual(groupMissions(ms, { project: 'boussole' })[0].items.map((m) => m.id), ['B-1']);
  assert.deepEqual(groupMissions(ms, { agent: 'claude' })[0].items.map((m) => m.id), ['A-1']);
  assert.deepEqual(groupMissions(ms, { project: 'atlas', agent: 'codex' }), []);
});

test('a name designates an agent only when it is that name, "other" being everything else', () => {
  assert.equal(isAgent(' Claude ', 'claude'), true);
  for (const who of ['Claude Code', 'Claudette', 'not claude', 'Claude et Codex']) { assert.equal(isAgent(who, 'claude'), false, who); assert.equal(isAgent(who, 'codex'), false, who); assert.equal(isAgent(who, 'other'), true, who); }
  assert.equal(isAgent('codex', 'claude'), false);
  assert.equal(isAgent('Sam', 'other'), true);
  assert.equal(isAgent('Codex', 'other'), false);
  assert.equal(isAgent('', 'other'), false);
});

test('the text key of a change follows its kind and names the holder and the agents', () => {
  const name = (id) => id.toUpperCase();
  const c = change('x', { kind: 'other_announced', holder: 'claude', by: ['codex'], unnamedBy: ['codex'] });
  assert.deepEqual(changeText(c, name), { key: 'coord.c.other_announced', vars: { holder: 'CLAUDE', by: 'CODEX' } });
  assert.deepEqual(unnamedText(c, name), { key: 'coord.c.unnamed', vars: { by: 'CODEX' } });
  assert.equal(unnamedText(change('y')), null);
  assert.equal(changeText(change('y', { kind: 'conflict', holder: null })).vars.holder, '');
});

test('the other agents at work there are named as information, and the indirect activity has its sentence', () => {
  const name = (id) => id.toUpperCase();
  assert.deepEqual(activeText(change('x', { active: ['codex'] }), name), { key: 'coord.c.active', vars: { by: 'CODEX' } });
  assert.equal(activeText(change('x')), null);
  assert.equal(activeText({ id: 'old' }), null);
  const fr = createT('fr');
  assert.match(fr('coord.c.holder_indirect', { holder: 'Claude' }), /^Activité indirecte détectée.*Claude.*Auteur à vérifier\.$/);
  assert.match(fr('coord.c.active', { by: 'Codex' }), /Codex.*ne dit pas qui a écrit/);
  assert.match(fr('coord.lost', { n: 3 }), /3 événements/);
  assert.match(createT('en')('coord.lost', { n: 1 }), /^1 event /);
  assert.match(fr('coord.settledEarly', { n: 1 }), /1 changement des .* n’a pas pu être revérifié/);
  assert.match(createT('en')('coord.settledEarly', { n: 30 }), /30 changes /);
});

test('the reservations of a mission are sorted by where they are, the same way for the page and for the text', () => {
  const list = [reservation('a'), reservation('b', { mission: 'ATL-9' }), docs('TASKS.md'), reservation('c', { project: 'boussole', mission: 'ATL-1' }), reservation('d', { project: 'boussole' }), reservation('e', { state: 'ambiguous' }), reservation('f', { base: null })];
  const scope = (over) => { const s = reservationScope(mission('ATL-1', over), snapshot({ reservations: list })); return [s.project?.id ?? null, ...['here', 'docs', 'elsewhere', 'idle'].map((k) => s[k].map((r) => r.id).join()), s.others]; };
  assert.deepEqual(scope(), ['atlas', 'a,b', 'TASKS.md', 'c', 'e,f', 1]);
  assert.deepEqual(scope({ project: F('Boussole') }), ['boussole', 'c,d', 'TASKS.md', '', 'e,f', 2]);
  assert.deepEqual(scope({ project: null }), [null, '', 'TASKS.md', 'c', 'e,f', 3]);
  assert.deepEqual(reservationScope(mission('ATL-1'), null).here, []);
});

test('a mission names its project by its id or its label, exactly, and an ambiguous name is no project', () => {
  const config = { projects: [{ id: 'atlas', label: 'Atlas' }, { id: 'x1', label: 'Map' }, { id: 'map', label: 'Other' }, { id: 'x2', label: 'Twin' }, { id: 'x3', label: 'twin' }] };
  const of = (name) => projectOf({ project: name && F(name) }, { config })?.id ?? null;
  assert.deepEqual(['atlas', 'ATLAS ', 'Atla', 'Atlas 2', '', null, 'map', 'Map', 'Twin', 'x2'].map(of), ['atlas', 'atlas', null, null, null, null, 'map', null, null, 'x2']);
});

test('a project git could not read is told, and the read time is the one of the documents', () => {
  const snap = snapshot({ atMs: 99_000, docs: [{ name: 'TASKS.md', state: 'ok', readMs: 5_000 }, { name: 'REVIEW.md', state: 'missing', readMs: 0 }], projects: [{ id: 'a', state: 'ok' }, { id: 'b', state: 'error' }] });
  assert.deepEqual(badProjects(snap).map((p) => p.id), ['b']);
  assert.equal(readAt(snap), 5_000);
  assert.equal(readAt(null), 0);
  for (const s of ['missing', 'refused', 'not_a_repository', 'busy', 'error', 'too_many', 'partial']) assert.ok(STRINGS.en[`coord.proj.${s}`] && STRINGS.fr[`coord.proj.${s}`], s);
});

test('every kind of change and every problem has a sentence, and the unexplained one says what was agreed', () => {
  for (const k of ['known_before', 'announced_by_holder', 'holder_active', 'holder_indirect', 'unexplained', 'unreserved', 'other_announced', 'two_agents', 'conflict']) assert.ok(STRINGS.en[`coord.c.${k}`], k);
  for (const k of ['not_configured', 'denied_missing', 'root_missing', 'root_refused', 'killed', 'panics', 'settings_invalid']) assert.ok(STRINGS.en[`coord.p.${k}`], k);
  assert.equal(createT('fr')('coord.c.unexplained', { holder: 'Claude' }), 'Un fichier réservé à Claude a été modifié. Auteur non déterminé. Vérification recommandée.');
});

test('"I checked it" hides an alert until it changes again', () => {
  const c = change('a', { alertMs: 1000 });
  assert.equal(visibleAlerts([c], {}).length, 1);
  assert.equal(visibleAlerts([c], { a: 1000 }).length, 0);
  assert.equal(visibleAlerts([c], { a: 2000 }).length, 0);
  assert.equal(visibleAlerts([{ ...c, alertMs: 3000 }], { a: 2000 }).length, 1);
});

test('only alerting changes are alerts', () => {
  const list = [change('a'), change('b', { alert: false, kind: 'known_before' })];
  assert.deepEqual(visibleAlerts(list, {}).map((c) => c.id), ['a']);
});

test('twenty alerts stay one row each and more than twenty fold into one row', () => {
  const many = (n) => Array.from({ length: n }, (_, i) => change(`c${i}`));
  assert.equal(alertRows(many(ALERT_FOLD), {}).length, ALERT_FOLD);
  const rows = alertRows(many(ALERT_FOLD + 1), {});
  assert.equal(rows.length, 1);
  assert.equal(rows[0].group, true);
  assert.equal(rows[0].count, ALERT_FOLD + 1);
});

test('checked alerts do not count toward folding', () => {
  const list = Array.from({ length: 25 }, (_, i) => change(`c${i}`));
  const seen = Object.fromEntries(list.slice(0, 6).map((c) => [c.id, c.alertMs]));
  assert.equal(alertRows(list, seen).length, 19);
});

test('the strip counts owner, to check, blocked, in progress and active agents', () => {
  const snap = snapshot({
    missions: [st('A-1', 'waiting_approval'), st('A-2', 'blocked'), st('A-3', 'in_progress'), st('A-4', 'in_progress'), st('A-5', 'ready', { disagreements: [{ kind: 'status', a: { text: 'x', source: 'TASKS.md:1' }, b: { text: 'y', source: 'HANDOFF.md:2' } }] })],
    changes: [change('a'), change('b', { alert: false })],
  });
  assert.deepEqual(stripFigures(snap, {}), { owner: 1, check: 2, blocked: 1, doing: 2, on: 1, total: 2 });
  assert.equal(stripFigures(snap, { a: 1000 }).check, 1);
});

test('the strip of a missing snapshot is all zeros', () => {
  assert.deepEqual(stripFigures(null, {}), { owner: 0, check: 0, blocked: 0, doing: 0, on: 0, total: 0 });
});

test('an agent card holds its declared missions in progress, its reservations and its alerts', () => {
  const snap = snapshot({
    missions: [st('A-1', 'in_progress'), st('A-2', 'in_progress', { owner: F('Codex') }), st('A-3', 'ready')],
    reservations: [{ id: 'r1', owner: 'Claude' }, { id: 'r2', owner: 'Codex' }, { id: 'r3', owner: 'claude' }],
    changes: [change('a', { holder: 'claude' }), change('b', { holder: 'codex', by: ['claude'] })],
  });
  const [claude, codex] = agentCards(snap, {});
  assert.deepEqual(claude.missions.map((m) => m.id), ['A-1']);
  assert.equal(claude.reservations, 2);
  assert.equal(claude.alerts, 2);
  assert.equal(codex.offline, true);
  assert.equal(codex.alerts, 1);
});

test('data is frozen only when the backend heartbeat is older than three rounds', () => {
  const snap = snapshot({ heartbeatMs: 100000 });
  assert.equal(frozenSince(snap, 100000 + STALE_MS), null);
  assert.equal(frozenSince(snap, 100000 + STALE_MS + 1), 100000);
  assert.equal(frozenSince(snapshot({ status: 'off', heartbeatMs: 1 }), 999999), null);
  assert.equal(frozenSince(null, 1), null);
});

test('the screen is loading until the first documents are read, off when disabled, data otherwise', () => {
  assert.equal(screenOf(null), 'loading');
  assert.equal(screenOf(snapshot({ status: 'off' })), 'off');
  assert.equal(screenOf(snapshot({ status: 'starting', docs: [{ name: 'TASKS.md', state: 'waiting', readMs: 0 }] })), 'loading');
  assert.equal(screenOf(snapshot({ status: 'starting' })), 'data');
  assert.equal(screenOf(snapshot({ status: 'stopped', problem: 'killed' })), 'problem', 'nothing was read: no figure is shown');
  assert.equal(screenOf(snapshot({ status: 'ready', problem: 'root_missing' })), 'problem');
  assert.equal(isEmpty(snapshot({ status: 'ready', problem: 'root_missing', missions: [], reservations: [] })), false);
});

test('documents in error are listed, waiting ones are not, and nothing declared is detected', () => {
  const snap = snapshot({ docs: [{ name: 'TASKS.md', state: 'invalid', readMs: 1 }, { name: 'LOCKS.json', state: 'waiting', readMs: 0 }, { name: 'HANDOFF.md', state: 'too_big', readMs: 0 }] });
  assert.deepEqual(badDocs(snap).map((d) => d.name), ['TASKS.md', 'HANDOFF.md']);
  assert.equal(isEmpty(snapshot()), true);
  assert.equal(isEmpty(snapshot({ missions: [mission('A-1')] })), false);
  assert.equal(isEmpty(snapshot({ status: 'off' })), false);
});

test('the signature changes with the data or with what was checked, not with the revision alone', () => {
  const a = snapshot();
  assert.equal(signature(a, {}), signature({ ...a, revision: 2 }, {}));
  assert.notEqual(signature(a, {}), signature({ ...a, missions: [mission('ATL-1')] }, {}));
  assert.notEqual(signature(a, {}), signature(a, { x: 1 }));
});

test('the signature ignores the clock-driven fields but sees an agent change state', () => {
  const a = snapshot();
  const later = { ...a, atMs: 99999, fresh: false, heartbeatMs: 1, docs: a.docs.map((d) => ({ ...d, readMs: 7 })), agents: a.agents.map((x) => ({ ...x, lastMs: 9 })) };
  assert.equal(signature(a, {}), signature(later, {}));
  assert.notEqual(signature(a, {}), signature({ ...a, agents: [{ ...a.agents[0], state: 'read' }, a.agents[1]] }, {}));
});

test('an age is given in seconds, then minutes, then hours, and is unknown without a moment', () => {
  assert.deepEqual(agoOf(1000, 13000), { key: 'coord.agoS', n: 12 });
  assert.deepEqual(agoOf(1000, 1000 + 125000), { key: 'coord.agoM', n: 2 });
  assert.deepEqual(agoOf(1000, 1000 + 7300000), { key: 'coord.agoH', n: 2 });
  assert.equal(agoOf(0, 5000), null);
  assert.deepEqual(agoOf(9000, 1000), { key: 'coord.agoS', n: 0 });
});

test('another AI has its own card: its alerts are not those of Claude', () => {
  const c = { kind: 'other_announced', alert: true, holder: 'claude', by: ['gemini'], path: 'a.txt', atMs: 1 };
  const snap = { agents: ['claude', 'codex', 'other'].map((id) => ({ id, state: 'write' })), changes: [c], missions: [], reservations: [] };
  assert.deepEqual(agentCards(snap, {}).map((a) => a.alerts), [1, 0, 1]);
});
