import test from 'node:test';
import assert from 'node:assert/strict';
import {
  codeAction, memoryAction, sentence, shortCommand, moodOf, createMood, createRecap, recapText, createDayLog, MOOD_IDLE_MS, departed,
  roleOf, recapNotes,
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
  assert.equal(say(codeAction({ kind: 'read', id: 'ui' })), 'Reads a file', 'id may be a parent folder');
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
  r.code({ kind: 'read', file: 'b.js', session: S });
  r.code({ kind: 'write', file: 'b.js', session: S, detail: 'edit' });
  r.code({ kind: 'bash', detail: 'ls', session: S });
  r.code({ kind: 'read', file: 'other.js', session: 'zzzzzzzz-other' });
  r.code({ kind: 'read', file: 'nobody.js' });
  r.memory({ kind: 'create', path: 'm1.md', session: S });
  r.memory({ kind: 'recall', path: 'm2.md', session: S });
  r.memory({ kind: 'recall', path: 'm2.md', session: S });
  assert.deepEqual(r.take(S), { read: 2, modified: 1, edits: 0, commands: 1, created: 1, recalled: 1 });
  assert.equal(r.take(S), null, 'taken once');
  assert.equal(r.take('unknown'), null);
  assert.equal(r.take(null), null);
});

test('recap text skips zero counts', () => {
  assert.equal(recapText({ read: 12, modified: 3, commands: 0, created: 1, recalled: 0 }, t), '12 files read · 3 files modified · 1 memory created');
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
  assert.deepEqual(again.view(day2), { files: [], recalls: 0, edits: 0 });
  again.recall(day2);
  assert.equal(createDayLog(st).view(day2).recalls, 1);
});

test('day log survives a broken or missing storage', () => {
  const st = memStorage();
  st.setItem('aiinteract.today.v1', '{not json');
  const now = Date.now();
  assert.deepEqual(createDayLog(st).view(now), { files: [], recalls: 0, edits: 0 });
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

// ------------------------------------------------------------------ what is counted, per agent
// Fixtures as the backend sends them: `toolUseId` is optional (absent or null in older events), `apply_patch` comes
// as a write without a file, and a search without a path carries the working folder as `file`.
const CL = 'aaaaaaaa-1111-4111-8111-000000000001';
const CX = 'codex:aaaaaaaa-1111-7111-8111-000000000001';
const DIR = 'C:\\Projects\\demo';
const KIND = { Read: 'read', NotebookRead: 'read', Grep: 'read', Glob: 'read', LS: 'read', WebFetch: 'read', WebSearch: 'read',
  Write: 'write', Edit: 'write', MultiEdit: 'write', NotebookEdit: 'write', apply_patch: 'write',
  Bash: 'bash', PowerShell: 'bash', BashOutput: 'bash', KillShell: 'bash', Monitor: 'bash' };
const ev = (tool, over = {}) => ({ id: null, kind: KIND[tool] ?? 'think', session: CL, tool, file: null, detail: null, project: null, ...over });
const NONE = { read: 0, modified: 0, edits: 0, commands: 0, created: 0, recalled: 0 };
const countOf = (events, session = CL) => {
  const r = createRecap();
  for (const e of events) r.code(e);
  return r.take(session);
};
const counts = (events, over, session) => assert.deepEqual(countOf(events, session), { ...NONE, ...over });

test('recap: only a read tool with a file counts as a file read', () => {
  counts([ev('Read', { file: DIR + '\\a.js' })], { read: 1 });
  counts([ev('NotebookRead', { file: DIR + '\\a.ipynb' })], { read: 1 });
  counts([ev('Read', { file: 'C:\\Projects\\demo\\A.js' }), ev('Read', { file: 'c:/projects/demo/a.js' })], { read: 1 });
  counts([ev('Read', { file: DIR + '\\a.js' }), ev('Edit', { file: DIR + '\\a.js', detail: 'edit' })], { read: 1, modified: 1 });
});

test('recap: searches, web lookups, shell follow-ups and unknown tools count nothing', () => {
  for (const tool of ['Grep', 'Glob', 'LS', 'WebFetch', 'WebSearch', 'BashOutput', 'KillShell', 'Monitor', 'mcp__x__do', 'Agent']) {
    assert.equal(countOf([ev(tool, { file: DIR, id: 'demo' })]), null, tool);
  }
  counts([ev('Bash'), ev('BashOutput'), ev('KillShell')], { commands: 1 });
  assert.equal(countOf([ev('some_new_tool', { kind: 'bash' })]), null, 'the tool name wins over the kind');
});

test('recap: the tree node of an event never stands for a file', () => {
  assert.equal(countOf([ev('Read', { id: 'demo/src' })]), null);
  assert.equal(countOf([ev('Read', { id: 'demo/src', file: '  ' })]), null);
  counts([ev('Edit', { id: 'demo/src', detail: 'edit' })], { edits: 1 });
});

test('recap: a change without a path is an edit, not a file', () => {
  counts([ev('apply_patch', { session: CX, toolUseId: 'p1' })], { edits: 1 }, CX);
  counts([ev('apply_patch', { session: CX, toolUseId: 'p1' }), ev('apply_patch', { session: CX, toolUseId: 'p2' })], { edits: 2 }, CX);
  counts([ev('apply_patch', { session: CX, file: DIR + '\\a.js' })], { modified: 1 }, CX);
  counts([ev('Bash', { session: CX, toolUseId: 'c1' }), ev('apply_patch', { session: CX, toolUseId: 'p1' })], { commands: 1, edits: 1 }, CX);
  counts([ev('apply_patch', { session: CX, kind: 'think' })], { edits: 1 }, CX);   // a backend older than the contract
});

test('recap: a repeated call counts once, by its whole id and per category', () => {
  counts([ev('Bash', { toolUseId: 'c1' }), ev('Bash', { toolUseId: 'c1' })], { commands: 1 });
  counts([ev('Bash', { toolUseId: 'c1' }), ev('PowerShell', { toolUseId: 'c2' })], { commands: 2 });
  counts([ev('apply_patch', { toolUseId: 'p1' }), ev('apply_patch', { toolUseId: 'p1' })], { edits: 1 });
  counts([ev('Bash', { toolUseId: 'x' }), ev('apply_patch', { toolUseId: 'x' })], { commands: 1, edits: 1 });
  const long = 'call_' + '0'.repeat(60);
  counts([ev('Bash', { toolUseId: long + 'a' }), ev('Bash', { toolUseId: long + 'b' })], { commands: 2 });
  // one call may touch several files
  counts([ev('Edit', { toolUseId: 'e1', file: 'a.js' }), ev('Edit', { toolUseId: 'e1', file: 'b.js' })], { modified: 2 });
});

test('recap: without a call id every call counts', () => {
  for (const toolUseId of [undefined, null, '']) {
    counts([ev('Bash', { toolUseId }), ev('Bash', { toolUseId })], { commands: 2 });
    counts([ev('apply_patch', { toolUseId }), ev('apply_patch', { toolUseId })], { edits: 2 });
  }
});

test('recap: old events without a tool name are counted by their kind', () => {
  const old = (kind, over) => ({ kind, session: CL, ...over });
  counts([old('read', { file: 'a.js' }), old('write', { file: 'b.js' }), old('bash')], { read: 1, modified: 1, commands: 1 });
  counts([old('write')], { edits: 1 });
  assert.equal(countOf([old('read', { id: 'src' }), old('think')]), null);
  assert.equal(roleOf({ kind: 'constructor' }), 'other');
  assert.equal(roleOf({ tool: 'constructor', kind: 'bash' }), 'other');
  assert.equal(roleOf(null), 'other');
});

test('recap: Claude and Codex stay apart, even with the same raw ids', () => {
  const r = createRecap();
  r.code(ev('Bash', { toolUseId: 'same' }));
  r.code(ev('Bash', { toolUseId: 'same', session: CX }));
  r.code(ev('Read', { file: 'a.js' }));
  r.code(ev('apply_patch', { toolUseId: 'p', session: CX }));
  assert.deepEqual(r.take(CX), { ...NONE, commands: 1, edits: 1 });
  r.code(ev('Bash', { toolUseId: 'other' }));   // the end of one leaves the other counting
  r.code(ev('Bash', { toolUseId: 'same' }));    // ...and still knowing its calls
  assert.deepEqual(r.take(CL), { ...NONE, read: 1, commands: 2 });
});

test('recap: a session that did nothing leaves nothing behind', () => {
  const r = createRecap();
  r.memory({ kind: 'session_start', path: DIR, session: CX });
  r.memory({ kind: 'session_end', path: DIR, session: CX });
  r.code(ev('Grep', { file: DIR, session: CX }));
  assert.equal(r.take(CX), null);
  r.code(ev('Bash', { toolUseId: 'c1' }));
  assert.equal(r.take(CL).commands, 1);
  r.memory({ kind: 'session_end', session: CL });
  assert.equal(r.take(CL), null, 'the second end signal shows no second card');
  r.code(ev('Bash', { toolUseId: 'c1' }));      // resumed: call ids were forgotten with the session
  assert.equal(r.take(CL).commands, 1);
});

test('recap text and notes: files, edits and what the numbers leave out', () => {
  const fr = createT('fr');
  assert.equal(recapText({ ...NONE, modified: 1, edits: 2, commands: 1 }, t), '1 file modified · 2 edits · 1 command');
  assert.equal(recapText({ ...NONE, modified: 2, edits: 1 }, fr), '2 fichiers modifiés · 1 modification');
  assert.equal(recapText(NONE, t), '');
  assert.deepEqual(recapNotes({ ...NONE, commands: 1 }, 'codex'), ['recap.noteCodex']);
  assert.deepEqual(recapNotes({ ...NONE, commands: 1 }, 'claude'), []);
  assert.deepEqual(recapNotes({ ...NONE, read: 1 }, 'codex'), []);
  assert.deepEqual(recapNotes({ ...NONE, commands: 1, edits: 1 }, 'codex'), ['recap.noteCodex', 'recap.noteEdits']);
  assert.deepEqual(recapNotes(null, 'codex'), []);
  for (const k of ['recap.noteCodex', 'recap.noteEdits', 'recap.announced']) assert.notEqual(t(k), k);
});

test('feed sentences: searches, web, shell follow-ups and edits without a file', () => {
  assert.equal(say(codeAction(ev('Grep', { file: DIR }))), 'Searches the code');
  assert.equal(say(codeAction(ev('WebSearch', { file: DIR }))), 'Looks something up online');
  assert.equal(say(codeAction(ev('BashOutput'))), 'Follows a command');
  assert.equal(say(codeAction(ev('apply_patch', { id: 'demo/src' }))), 'Makes an edit');
  assert.equal(say(codeAction(ev('apply_patch', { file: DIR + '\\a.js' }))), 'Edits a.js');
  assert.equal(say(codeAction(ev('Read', { id: 'demo/src' }))), 'Reads a file');
  assert.equal(codeAction(ev('apply_patch')).kind, 'write');
});

test('day log: files by name, other edits as a number, never a call id or a folder', () => {
  const st = memStorage(), now = new Date(2026, 11, 22, 10).getTime();
  const log = createDayLog(st);
  assert.equal(log.code(ev('Edit', { file: DIR + '\\a.js', toolUseId: 'SECRET-1' }), now), true);
  assert.equal(log.code(ev('Edit', { file: DIR + '\\a.js', toolUseId: 'SECRET-1' }), now), false, 'same call');
  log.code(ev('Edit', { file: DIR + '\\a.js', toolUseId: 'SECRET-2' }), now);
  log.code(ev('Edit', { file: DIR + '\\b.js', toolUseId: 'SECRET-2' }), now);
  log.code(ev('apply_patch', { session: CX, id: 'demo/src', toolUseId: 'SECRET-3' }), now);
  log.code(ev('apply_patch', { session: CX, id: 'demo/src', toolUseId: 'SECRET-3' }), now);
  log.code(ev('apply_patch', { session: CL, toolUseId: 'SECRET-3' }), now);
  assert.equal(log.code(ev('Read', { file: DIR + '\\c.js' }), now), false);
  assert.equal(log.code(ev('Bash'), now), false);
  assert.equal(log.code(null, now), false);
  const v = log.view(now);
  assert.deepEqual(v.files.map((f) => [f.name, f.n]), [['b.js', 1], ['a.js', 2]]);
  assert.equal(v.edits, 2);
  const saved = [...st.m.values()].join('');
  for (const s of ['SECRET', 'aaaaaaaa', 'codex:']) assert.ok(!saved.includes(s), s);
  assert.equal(createDayLog(st).view(now).edits, 2, 'kept for the day');
  assert.equal(createDayLog(st).view(now + 86400000).edits, 0);
  log.end(CX);
  assert.equal(log.code(ev('apply_patch', { session: CX, toolUseId: 'SECRET-3' }), now), true, 'call ids are freed with their session');
});

test('day log: data saved before edits were counted still loads', () => {
  const st = memStorage(), now = new Date(2026, 11, 22, 10).getTime();
  st.setItem('aiinteract.today.v1', JSON.stringify({ day: '2026-12-22', files: [{ key: 'a.js', path: 'a.js', n: 1, at: now }], recalls: 3 }));
  const v = createDayLog(st).view(now);
  assert.deepEqual([v.files.length, v.recalls, v.edits], [1, 3, 0]);
});

test('command text is never read, even if a backend sent some', () => {
  const secret = ev('Bash', { session: CX, detail: 'cat C:\\Projects\\demo\\SECRET.txt > out.txt' });
  counts([secret], { commands: 1 }, CX);
  assert.ok(!recapText(countOf([secret], CX), t).includes('SECRET'));
  const st = memStorage();
  createDayLog(st).code(secret, Date.now());
  assert.equal(st.m.size, 0);
});
