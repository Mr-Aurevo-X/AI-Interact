import test from 'node:test';
import assert from 'node:assert/strict';
import {
  codeAction, memoryAction, sentence, shortCommand, moodOf, createMood, createRecap, recapText, createDayLog, MOOD_IDLE_MS, departed,
} from '../../ui/activity.js';
import { createT } from '../../ui/i18n.js';

const t = createT('en');
const say = (a) => sentence(a, t);

test('code actions read like sentences', () => {
  assert.equal(say(codeAction({ kind: 'read', tool: 'Read', file: 'D:\\x\\ui\\faces-board.js' })), 'Reads faces-board.js');
  assert.equal(say(codeAction({ kind: 'write', tool: 'Edit', file: 'D:/x/ui/engine/body.js', detail: 'edit' })), 'Edits body.js');
  assert.equal(say(codeAction({ kind: 'write', tool: 'Write', file: 'D:/x/new.rs', detail: 'create/overwrite' })), 'Creates new.rs');
  assert.equal(say(codeAction({ kind: 'bash', tool: 'Bash', detail: 'cargo test --workspace' })), 'Runs cargo test --workspace');
  assert.equal(say(codeAction({ kind: 'bash', tool: 'Bash' })), 'Runs a command');
  assert.equal(say(codeAction({ kind: 'think', tool: 'Grep', detail: 'createHud' })), 'Searches for createHud');
  assert.equal(say(codeAction({ kind: 'think', tool: 'WebFetch', detail: 'https://example.invalid' })), 'Looks up https://example.invalid');
  assert.equal(say(codeAction({ kind: 'think', tool: 'Agent', detail: 'Explore the engine' })), 'Hands off: Explore the engine');
  assert.equal(say(codeAction({ kind: 'think', tool: 'TodoWrite' })), 'Thinking');
  assert.equal(say(codeAction({ kind: 'read', id: 'ui/hud.js' })), 'Reads hud.js');
  assert.equal(say(codeAction(null)), 'Thinking');
});

test('code action kinds and icons', () => {
  assert.equal(codeAction({ kind: 'read', file: 'a' }).kind, 'read');
  assert.equal(codeAction({ kind: 'write', file: 'a', detail: 'create' }).kind, 'create');
  assert.equal(codeAction({ kind: 'bash' }).kind, 'bash');
  assert.equal(codeAction({ kind: 'weird' }).kind, 'think');
  for (const k of ['read', 'write', 'bash', 'think']) assert.ok(codeAction({ kind: k }).icon);
});

test('long commands are cut to one short line', () => {
  assert.equal(shortCommand('git status\n--short'), 'git status');
  const long = 'node --test ' + 'tests/js/a.test.mjs '.repeat(10);
  const s = shortCommand(long);
  assert.ok(s.length <= 48, s);
  assert.ok(s.endsWith('…'));
  assert.equal(shortCommand('  ls  '), 'ls');
});

test('memory actions', () => {
  assert.equal(say(memoryAction({ kind: 'recall', path: 'C:/m/memory/answer-style.md' })), 'Remembers answer-style');
  assert.equal(say(memoryAction({ kind: 'recall', path: 'C:/m/memory/x.md' }, 'Short answers')), 'Remembers Short answers');
  assert.equal(say(memoryAction({ kind: 'create', path: 'C:/m/memory/new-rule.md' })), 'Saves a new memory: new-rule');
  assert.equal(say(memoryAction({ kind: 'write', path: 'C:/m/memory/rule.md' })), 'Updates the memory rule');
  assert.equal(say(memoryAction({ kind: 'delete', path: 'C:/m/memory/old.md' })), 'Forgets old');
  assert.equal(say(memoryAction({ kind: 'claude_md_load', path: 'D:/Code/proj/CLAUDE.md' })), 'Loads the rules of proj');
  assert.equal(say(memoryAction({ kind: 'session_start' })), 'A session starts');
  assert.equal(say(memoryAction({ kind: 'session_end' })), 'A session ends');
  assert.equal(memoryAction({ kind: 'nope' }), null);
  assert.equal(memoryAction(null), null);
});

test('mood follows the latest action, then rests', () => {
  assert.equal(moodOf('read'), 'read');
  assert.equal(moodOf('create'), 'write');
  assert.equal(moodOf('bash'), 'exec');
  assert.equal(moodOf('recall'), 'remember');
  assert.equal(moodOf('think'), 'think');
  assert.equal(moodOf('session_end'), null);
  const m = createMood();
  assert.equal(m.current(0), 'rest');
  m.hit('read', 1000);
  assert.equal(m.current(1500), 'read');
  m.hit('session_start', 1600);   // no mood of its own: keeps the previous one
  assert.equal(m.current(1700), 'read');
  m.hit('bash', 2000);
  assert.equal(m.current(2000 + MOOD_IDLE_MS - 1), 'exec');
  assert.equal(m.current(2000 + MOOD_IDLE_MS), 'rest');
});

test('recap counts one session: distinct files, commands, memories', () => {
  const r = createRecap();
  const S = 'abcdef12-3456-7890';
  r.code({ kind: 'read', file: 'a.js', session: S });
  r.code({ kind: 'read', file: 'a.js', session: S });
  r.code({ kind: 'read', file: 'b.js', session: S.slice(0, 8) });   // the brain sends the short id
  r.code({ kind: 'write', file: 'b.js', session: S, detail: 'edit' });
  r.code({ kind: 'bash', detail: 'ls', session: S });
  r.code({ kind: 'read', file: 'other.js', session: 'zzzzzzzz-other' });
  r.code({ kind: 'read', file: 'nobody.js' });
  r.memory({ kind: 'create', path: 'm1.md', session: S });
  r.memory({ kind: 'recall', path: 'm2.md', session: S });
  r.memory({ kind: 'recall', path: 'm2.md', session: S });
  assert.deepEqual(r.take(S), { read: 2, modified: 1, commands: 1, created: 1, recalled: 1 });
  assert.equal(r.take(S), null, 'taken once');
  assert.equal(r.take('unknown'), null);
  assert.equal(r.take(null), null);
});

test('recap text skips zero counts', () => {
  assert.equal(recapText({ read: 12, modified: 3, commands: 0, created: 1, recalled: 0 }, t), '12 files read · 3 modified · 1 memory created');
  assert.equal(recapText({ read: 0, modified: 0, commands: 2, created: 0, recalled: 1 }, t), '2 commands · 1 memory recalled');
  assert.equal(recapText({ read: 0, modified: 0, commands: 0, created: 0, recalled: 0 }, t), '');
  assert.equal(recapText(null, t), '');
});

function memStorage() {
  const m = new Map();
  return { getItem: (k) => (m.has(k) ? m.get(k) : null), setItem: (k, v) => m.set(k, String(v)), m };
}

test('day log: files written and recalls of the day, persisted, reset the next day', () => {
  const st = memStorage();
  const day1 = new Date(2026, 11, 19, 10).getTime();
  const log = createDayLog(st);
  log.write('D:/x/ui/full.js', day1);
  log.write('D:\\x\\ui\\full.js', day1 + 1000);
  log.write('D:/x/ui/full.css', day1 + 2000);
  log.recall(day1);
  log.recall(day1);
  const v = log.view(day1 + 3000);
  assert.equal(v.recalls, 2);
  assert.deepEqual(v.files.map((f) => [f.name, f.n]), [['full.css', 1], ['full.js', 2]]);   // latest first
  const again = createDayLog(st);   // next launch, same day
  assert.equal(again.view(day1 + 5000).recalls, 2);
  assert.equal(again.view(day1 + 5000).files.length, 2);
  const day2 = new Date(2026, 11, 20, 9).getTime();
  assert.deepEqual(again.view(day2), { files: [], recalls: 0 });
  again.recall(day2);
  assert.equal(createDayLog(st).view(day2).recalls, 1);
});

test('day log survives a broken or missing storage', () => {
  const st = memStorage();
  st.setItem('aiinteract.today.v1', '{not json');
  const now = Date.now();
  assert.deepEqual(createDayLog(st).view(now), { files: [], recalls: 0 });
  const bare = createDayLog(null);
  bare.write('a.js', now);
  assert.equal(bare.view(now).files.length, 1);
  const throwing = { getItem() { throw new Error('denied'); }, setItem() { throw new Error('denied'); } };
  const log = createDayLog(throwing);
  log.recall(now);
  assert.equal(log.view(now).recalls, 1);
});

test('day log keeps at most 50 files', () => {
  const log = createDayLog(null);
  const now = Date.now();
  for (let i = 0; i < 70; i++) log.write(`f${i}.js`, now + i);
  const files = log.view(now + 100).files;
  assert.equal(files.length, 50);
  assert.equal(files[0].name, 'f69.js');
});

test('departed: sessions present before and gone now, with their name', () => {
  const a = { id: 'a1', name: 'webapp' }, b = { id: 'b2', name: 'api' }, c = { id: 'c3', name: 'docs' };
  assert.deepEqual(departed([a, b], [b, c]), [{ id: 'a1', name: 'webapp' }]);
  assert.deepEqual(departed([], [a]), []);
  assert.deepEqual(departed(null, undefined), []);
  assert.deepEqual(departed([a, b], []).map((s) => s.id), ['a1', 'b2']);
});
