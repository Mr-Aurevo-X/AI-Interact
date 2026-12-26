import test from 'node:test';
import assert from 'node:assert/strict';
import { agentColor, agentLabel, agentOf, rawId, sessionKey, shortSession, suffixes, badgeColor, createAgentsSeen } from '../../ui/session-key.js';
import { displayNames, paintAgent, withAgent } from '../../ui/faces/agent.js';
import { createRecap, departed } from '../../ui/activity.js';
import { badges, cardModel } from '../../ui/faces/control.js';
import { createContextMeter, contextText } from '../../ui/engine/context-meter.js';
import { createSessionBar } from '../../ui/sessions-bar.js';
import { boardLayout } from '../../ui/faces-board.js';

// B and C: Codex sessions opened 30 s apart (UUIDv7: same first 8 characters). A and A2: one id on two agents.
const A = '3f2b8c1e-5d47-4a90-9c11-000000000001';
const A2 = `codex:${A}`;
const B = 'codex:01a29d9f-03e8-7aaa-8000-000000000001';
const C = 'codex:01a29d9f-7918-7bbb-8000-000000000002';
const S = (id, o) => ({ id, folder: 'D:\\Code', name: 'Code', state: 'think', detail: '', subagents: 0, ...o });

test('agent: read from the prefix only', () => {
  assert.deepEqual([A, B, 'gemini:x', 'some-ai_2:x', 'claude:x', '', null].map(agentOf), ['claude', 'codex', 'gemini', 'some-ai_2', 'unknown', null, null]);
  assert.deepEqual([A, B, 'gemini:x', 'some-ai_2:x', 'claude:x', ''].map(agentLabel), ['Claude', 'Codex', 'Gemini', 'Some-ai_2', 'Unknown', '']);
  assert.equal(rawId(B), '01a29d9f-03e8-7aaa-8000-000000000001');
  assert.equal(rawId(A), A);
});

test('key: the whole id; same start or same id on two agents stay apart', () => {
  assert.equal(sessionKey(B), B);
  assert.equal(sessionKey(''), null);
  assert.equal(new Set([A, A2, B, C].map(sessionKey)).size, 4);
});

test('recorded sessions: an id without a prefix names no agent', () => {
  assert.equal(shortSession(A), '3f2b8c1e');
  assert.equal(shortSession(B), 'Codex …00000001');
  assert.equal(shortSession(null), '—');
});

test('suffixes: the end of the id, longer only when needed', () => {
  const s = suffixes([B, C]);
  assert.deepEqual([s.get(B), s.get(C)], ['0001', '0002']);
  const t = suffixes(['codex:aa-10001', 'codex:aa-20001']);
  assert.deepEqual([...t.values()], ['10001', '20001']);
  assert.deepEqual([...suffixes(['ab', 'cab']).values()], ['ab', 'cab'], 'one id ends another: whole ids');
});

test('names: distinct in one folder, plain when alone, distinct without a folder too', () => {
  const n = displayNames([S(B), S(C), S(A, { folder: 'D:\\Other', name: 'Other' })]);
  assert.deepEqual([n.get(B), n.get(C), n.get(A)], ['Code · 0001', 'Code · 0002', 'Other']);
  const f = displayNames([S(B, { folder: '', name: 'Session 01a29d9f' }), S(C, { folder: '', name: 'Session 01a29d9f' })]);
  assert.notEqual(f.get(B), f.get(C));
  assert.equal(withAgent(B, 'webapp'), 'Codex · webapp');
});

test('badge: always written, hidden without a session', () => {
  const el = {};
  assert.deepEqual({ ...paintAgent(el, B) }, { className: 'agent-badge is-codex', textContent: 'Codex', hidden: false });
  assert.deepEqual({ ...paintAgent(el, '') }, { className: 'agent-badge', textContent: '', hidden: true });
});

test('satellite color: the hue of the agent; none for an unknown one', () => {
  assert.match(agentColor(A), /^hsl\(19, /);
  assert.match(agentColor(B), /^hsl\(216, /);
  assert.equal(agentColor(B), agentColor(B));
  assert.equal(agentColor('claude:x'), null);
});

test('any other named AI: its own color, always the same, on the badge as on the satellite', () => {
  assert.match(agentColor('gemini:x'), /^hsl\(\d+, /);
  assert.equal(agentColor('gemini:x'), agentColor('gemini:x'));
  assert.match(badgeColor('gemini'), /^hsl\(/);
  assert.notEqual(badgeColor('gemini'), badgeColor('mistral'));
  assert.deepEqual(['claude', 'codex', 'unknown', null].map(badgeColor), ['', '', '', '']);
});

test('connected AIs: latest first, 30 days, Claude while its hooks are there, kept over a restart', () => {
  const mem = new Map(), storage = { getItem: (k) => mem.get(k) ?? null, setItem: (k, v) => mem.set(k, v) };
  const DAY = 86_400_000, seen = createAgentsSeen(storage);
  assert.deepEqual(seen.list(0), []);
  assert.deepEqual(seen.list(0, true), ['claude']);
  seen.note(B, 1 * DAY); seen.note('gemini:x', 20 * DAY); seen.note('claude:x', 20 * DAY); seen.note('', 20 * DAY);
  assert.deepEqual(seen.list(21 * DAY, true), ['gemini', 'codex', 'claude']);
  assert.deepEqual(createAgentsSeen(storage).list(40 * DAY), ['gemini']);
  assert.ok(![...mem.values()].join().includes('01a29d9f'), 'no session id is kept');
  for (const bad of ['{', 'null', '[]', '{"Bad name":1,"unknown":1,"codex":"x"}']) {
    assert.deepEqual(createAgentsSeen({ getItem: () => bad, setItem() {} }).list(0), []);
  }
  const closed = createAgentsSeen({ getItem() { throw new Error('no'); }, setItem() { throw new Error('no'); } });
  closed.note(A, 5);
  assert.deepEqual(closed.list(5), ['claude']);
});

test('recap: sessions with the same start keep their own counts', () => {
  const r = createRecap();
  r.code({ session: B, kind: 'write', file: 'b.js' });
  r.code({ session: C, kind: 'write', file: 'c.js' });
  assert.equal(r.take(B).modified, 1);
  assert.equal(r.take(C).modified, 1, 'ending one leaves the other');
});

test('one session of two ends: the other keeps its tile, badges and context', () => {
  assert.deepEqual(departed([S(B), S(C)], [S(C)]).map((s) => s.id), [B]);
  assert.equal(boardLayout([S(A), S(A2)], { faces: {} }, { w: 800, h: 600 }).length, 2);
  const b = badges([S(A), S(A2)], new Map([[A, { tokens: 190, limit: 200 }]]), 0, { [A2]: 3 });
  assert.equal(b.get(A).ctx.pct, 95);
  assert.equal(b.get(A2).ctx, null);
  assert.deepEqual([b.get(A).issues, b.get(A2).issues], [0, 3]);
});

test('session bar: names by full id', () => {
  const bar = createSessionBar({ replaceChildren() {} }, { t: (k) => k });
  bar.show(false);
  bar.update({ sessions: [S(B, { folder: 'D:\\X', name: 'X' }), S(C, { folder: 'D:\\Y', name: 'Y' })] });
  assert.deepEqual([bar.nameOf(B), bar.nameOf(C), bar.nameOf(B.slice(0, 14)), bar.nameOf(null)], ['X', 'Y', null, null]);
});

test('card: the backend gets the key, the user copies the raw id; no context row for Codex without a reading', () => {
  const m = cardModel(S(B), undefined, 0);
  assert.equal(m.sessionId, B);
  assert.equal(m.copyId, rawId(B));
  assert.equal(m.showContext, false);
  assert.equal(cardModel(S(B), { tokens: 5000, limit: null }, 0).showContext, true);
  assert.equal(cardModel(S(A), undefined, 0).showContext, true);
});

test('context meter: no estimate for Codex, an exact reading counts', () => {
  const m = createContextMeter({ estimates: (s) => agentOf(s) === 'claude' });
  m.start(B, 1); m.add(B, 'read', 2);
  assert.equal(m.current(), null);
  m.start(A, 3); m.add(B, 'read', 4);
  assert.equal(m.current().session, A, 'Codex activity never takes the gauge');
  m.exact(B, 50000, 100000, 5); m.add(B, 'read', 6);
  assert.deepEqual([m.current().session, m.current().fill], [B, 0.5]);
  m.compact(B, 7);
  assert.equal(m.current().session, A, 'compacted: no estimate to show until the next reading');
});

test('context label: names the agent when asked, empty when hidden', () => {
  assert.equal(contextText({ fill: 0.43, exact: false, agent: 'Claude' }), 'CLAUDE CONTEXT · ~43 %');
  assert.equal(contextText({ hidden: true, fill: 0 }), '');
});
