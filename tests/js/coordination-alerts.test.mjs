import test from 'node:test';
import assert from 'node:assert/strict';
import { ALERT_GROUPS, LISTS, alertSettings, alertsOf, cardOf, countAlerts, sentenceOf } from '../../ui/coordination/alerts-model.js';
import { cardsOf, figures, historyOf, messagesOf, pick } from '../../ui/coordination/board-model.js';
import { notifyCoordination } from '../../ui/faces/notify.js';
import { STRINGS, createT } from '../../ui/i18n.js';

const KINDS = ['clash', 'decision', 'blocked', 'report', 'touched', 'order', 'joining', 'builds', 'close', 'untaken', 'stalled', 'held', 'mismatch', 'unread', 'changes', 'done', 'cleanup'];
const al = (kind, over = {}) => ({ id: `${kind}1`, kind, sure: true, info: false, card: 'k1', mission: 'AB-1', also: null, project: 'p1', who: [], files: [], more: 0, doc: null, rev: null, lot: null, ms: 5, seen: false, ...over });
const mate = (name, state, over = {}) => ({ key: name.toUpperCase(), name, role: null, lead: false, reviewer: false, state, from: 'lots', done: 0, total: 0, mission: null, report: null, resume: null, replaces: null, reportState: null, reportMs: null, ...over });
const folder = (over = {}) => ({ key: 'k1', project: 'p1', base: 'project', sub: 'AI-Coordination\\AB-1', id: 'AB-1', title: 'T', projectName: null, level: 'standard', state: 'doing', updatedMs: 1, members: [], lots: [], progress: null, toClose: false, toCheck: 0, files: [], ...over });
const snap = (over = {}) => ({ config: { root: 'D:\\C', ownerName: 'Sam', projects: [{ id: 'p1', label: 'One', path: 'D:\\One', prefixes: [], private: false }] }, agents: [], folders: [folder()], missions: [], ...over });

test('every alert has its sentence, its advice and its notification in both languages, with nothing left to fill', () => {
  const shapes = (k) => [al(k), al(k, { who: ['A'] }), al(k, { who: ['A', 'B'], files: ['closed', 'doing'], lot: '2' }), al(k, { who: ['A', 'B'], sure: false, card: null, doc: 'RETOUR-A.md' }), al(k, { lot: '2' })];
  for (const lang of ['en', 'fr']) {
    const t = createT(lang);
    for (const a of KINDS.flatMap(shapes)) {
      const s = sentenceOf(a);
      for (const k of [s.key, s.advice, `coord.a.n.${a.kind}`]) assert.ok(STRINGS[lang][k], `${lang} ${k}`);
      assert.doesNotMatch(t(s.key, s.vars), /[{}]|undefined|null/, s.key);
    }
    for (const k of [...ALERT_GROUPS.map((g) => `g.${g}`), ...LISTS.flatMap((l) => [`list.${l}`, `hint.${l}`]), 'n.clashNear', 'many', 'sure', 'maybe', 'info']) assert.ok(STRINGS[lang][`coord.a.${k}`], k);
  }
});

test('a possible risk is never said as a certain one', () => {
  const key = (over) => sentenceOf(al('clash', { who: ['A', 'B'], ...over })).key;
  assert.equal(key({}), 'coord.a.k.clash');
  assert.equal(key({ sure: false }), 'coord.a.k.clashNear');
  assert.equal(sentenceOf(al('touched', { sure: false })).key, 'coord.a.k.touchedUnknown');
});

test('tasks and states are words of the sentence, not files', () => {
  const s = sentenceOf(al('order', { lot: '3', files: ['1', '2'] }));
  assert.deepEqual([s.vars.lot, s.vars.list, s.files], ['3', '1, 2', []]);
  const m = sentenceOf(al('mismatch', { files: ['closed', 'doing'] }), { state: (x) => x.toUpperCase() });
  assert.deepEqual([m.vars.x, m.vars.y, m.files], ['CLOSED', 'DOING', []]);
});

test('to look at, looked at, for information: each alert is in one list', () => {
  const s = snap({ alerts: [al('report'), al('close', { seen: true }), al('done', { info: true }), al('cleanup', { info: true, seen: true })] });
  assert.deepEqual(countAlerts(s), { todo: 1, seen: 2, info: 1 });
  assert.deepEqual(countAlerts({}), { todo: 0, seen: 0, info: 0 });
});

test('an alert opens the card it is about, and no other', () => {
  const cards = [{ key: 'f:k1' }, { key: 'm:AB-2' }, { key: 'm:' }];
  assert.equal(cardOf(al('report'), cards).key, 'f:k1');
  assert.equal(cardOf(al('stalled', { card: null, mission: 'AB-2' }), cards).key, 'm:AB-2');
  assert.equal(cardOf(al('touched', { card: null, mission: '' }), cards), null);
  assert.equal(alertsOf(cards[2], { alerts: [al('touched', { card: null, mission: '' })] }).length, 0);
});

test('a report looked at is no longer counted, and the card stays', () => {
  const s = (seen) => snap({ folders: [folder({ toCheck: 1, members: [mate('Codex', 'delivered')] })], alerts: [al('report', { seen })] });
  const n = (x) => [figures(cardsOf(x)).reports, pick(cardsOf(x), { state: 'reports' }).length, cardsOf(x).length];
  assert.deepEqual(n(s(false)), [1, 1, 1]);
  assert.deepEqual(n(s(true)), [0, 0, 1]);
});

test('review case 1: a report that waits is not passed on as finished', () => {
  const kinds = (reportState, state = reportState) => messagesOf(cardsOf(snap({ folders: [folder({ files: [{ name: 'RETOUR-CODEX.md', state: 'ok' }], members: [mate('Claude', 'doing', { lead: true }), mate('Codex', state, { report: 'RETOUR-CODEX.md', reportState })] })] }))[0]).map((m) => [m.kind, m.now]);
  for (const s of ['waiting', 'assigned', 'changes', 'cancelled', 'unknown', 'doing']) assert.deepEqual(kinds(s), [['progress', false]], s);
  for (const s of ['delivered', 'review']) assert.deepEqual(kinds(s), [['done', true]], s);
});

test('review case 2: a task that waits for the owner counts as a decision, the owner is not an AI', () => {
  const lot = (state) => ({ id: '1', owners: [], result: '', files: '', depends: '', check: '', phase: '', state, raw: null, reported: false });
  const [c] = cardsOf(snap({ folders: [folder({ lots: [lot('decision')] })] }));
  assert.deepEqual([c.waits, c.members.length, figures([c]).decision], [true, 0, 1]);
  assert.ok(cardsOf(snap({ folders: [folder({ lots: [lot('blocked')] })] }))[0].stuck);
  assert.ok(!cardsOf(snap({ folders: [folder({ state: 'closed', lots: [lot('decision')] })] }))[0].waits);
});

test('history: what is declared and what was only noticed are kept apart, the same fact is said once', () => {
  const s = snap({ folders: [folder({ members: [mate('Codex', 'delivered', { report: 'RETOUR-CODEX.md', reportState: 'delivered', reportMs: 50 })] })] });
  const ev = (over) => ({ ms: 50, declared: true, card: 'k1', mission: 'AB-1', who: 'Codex', state: 'delivered', doc: null, ...over });
  const list = historyOf(cardsOf(s)[0], 100, [ev({}), ev({ ms: 20, state: 'doing' }), ev({ ms: 60, declared: false, who: null, state: 'review' }), ev({ card: 'k2', ms: 70 })]);
  assert.deepEqual(list.map((e) => [e.kind, e.ms]), [['seen', 60], ['report', 50], ['told', 20]]);
});

test('the settings keep what is not wanted, and a sane number of days', () => {
  assert.deepEqual(alertSettings(true, ALERT_GROUPS.slice(1), '5'), { enabled: true, muted: ['report'], days: 5 });
  assert.deepEqual([alertSettings(false, [], '').days, alertSettings(false, [], '900').days, alertSettings(false, [], '-4').days], [3, 90, 1]);
});

test('notifications: one each, one for all when there are many, nothing of a private project, none in the window in use', () => {
  const run = (list, env = {}) => { const shown = []; class N { static permission = env.permission ?? 'granted'; constructor(title, o) { shown.push({ title, ...o }); } } const n = notifyCoordination(list, { Notification: N, focused: env.focused ?? false }); return [n, shown]; };
  const item = (id, over = {}) => ({ id, kind: 'report', sure: true, private: false, mission: 'AB-1', project: 'One', who: ['Codex'], ...over });
  const [n, shown] = run([item('x'), item('y', { private: true, mission: '', project: null, who: [] }), item('z', { kind: 'clash', sure: false })]);
  assert.equal(n, 3);
  assert.deepEqual(shown.map((s) => [s.title, s.body]), [['New report', 'One · AB-1 · Codex'], ['New report', STRINGS.en['coord.privateProject']], ['Possible conflict between two AIs', 'One · AB-1 · Codex']]);
  assert.equal(new Set(shown.map((s) => s.tag)).size, 3);
  assert.deepEqual([run(Array.from({ length: 9 }, (_, i) => item(`i${i}`)))[1].length, run([item('x')], { focused: true })[0], run([item('x')], { permission: 'denied' })[0], run([])[0], run(undefined)[0]], [1, 0, 0, 0, 0]);
});
