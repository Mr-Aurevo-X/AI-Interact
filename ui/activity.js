// Readable live activity of the full window: one sentence per hook action, the mood shown above the
// visual, the end-of-session recap and the "today" log (files written, memories recalled).
// Pure logic, no DOM: tested by tests/js/activity.test.mjs. Sentences are string keys + one argument,
// turned into text by `sentence(action, t)` with the i18n table.

import { sessionKey } from './session-key.js';

const baseName = (p) => String(p ?? '').split(/[\\/]/).filter(Boolean).pop() ?? '';
const stem = (p) => baseName(p).replace(/\.md$/i, '');

export const ICON = {
  read: '◉', write: '✎', create: '✚', bash: '❯', think: '…', search: '⌕', web: '◎', agent: '◇',
  remember: '✦', mcreate: '✦', mwrite: '✎', forget: '✕', rules: '§', start: '▶', end: '■',
};

const COMMAND_MAX = 48;
/** First line of a command, at most 48 characters. */
export function shortCommand(cmd) {
  const line = String(cmd ?? '').split(/\r?\n/)[0].trim().replace(/\s+/g, ' ');
  return line.length > COMMAND_MAX ? line.slice(0, COMMAND_MAX - 1).trimEnd() + '…' : line;
}

const act = (kind, key, arg) => ({ kind, icon: ICON[kind], key, arg: arg ?? null });

// What a tool call is, by the name of its tool (lowercase). A tool that is not listed counts as nothing.
const TOOL_ROLE = {
  read: 'read', notebookread: 'read',
  grep: 'search', glob: 'search', ls: 'search',
  webfetch: 'web', websearch: 'web',
  write: 'edit', edit: 'edit', multiedit: 'edit', notebookedit: 'edit', apply_patch: 'edit',
  bash: 'command', powershell: 'command',
  bashoutput: 'follow', killshell: 'follow', monitor: 'follow',
  task: 'agent', agent: 'agent',
};
/** Older events carry no tool name: their kind is all there is. */
const KIND_ROLE = { read: 'read', write: 'edit', bash: 'command' };
const pick = (table, k) => (Object.hasOwn(table, k) ? table[k] : 'other');

/** `mem://code` -> 'read' | 'search' | 'web' | 'edit' | 'command' | 'follow' | 'agent' | 'other'. */
export function roleOf(c) {
  const tool = String(c?.tool ?? '').trim().toLowerCase();
  return tool ? pick(TOOL_ROLE, tool) : pick(KIND_ROLE, String(c?.kind ?? ''));
}

/** The file a call named, or ''. Never `c.id`: it is a node of the code tree, possibly just a parent folder. */
const fileOf = (c) => (typeof c?.file === 'string' ? c.file.trim() : '');
const fileKey = (p) => String(p ?? '').replace(/\\/g, '/').toLowerCase();

/** True when this call was already seen in `seen` for the same `scope`. A call without an id is always new. */
function isRepeat(seen, scope, c) {
  const id = c?.toolUseId;
  if (typeof id !== 'string' || !id) return false;
  const k = JSON.stringify([scope, id]);
  if (seen.has(k)) return true;
  seen.add(k);
  return false;
}

/** `mem://code` -> { kind, icon, key, arg }. */
export function codeAction(c) {
  const role = roleOf(c);
  const target = baseName(fileOf(c));
  const detail = c?.detail ? shortCommand(c.detail) : '';
  switch (role) {
    case 'read': return target ? act('read', 'act.read', target) : act('read', 'act.readSome');
    case 'edit': {
      const kind = /create/i.test(c?.detail ?? '') ? 'create' : 'write';
      if (target) return act(kind, kind === 'create' ? 'act.create' : 'act.edit', target);
      return act(kind, kind === 'create' ? 'act.writeSome' : 'act.editSome');
    }
    case 'command': return detail ? act('bash', 'act.run', detail) : act('bash', 'act.runSome');
    case 'follow': return act('bash', 'act.follow');
    // The backend gives a search without a path its working folder as `file`: never shown as a target.
    case 'search': return detail ? act('search', 'act.search', detail) : act('search', 'act.searchSome');
    case 'web': return detail ? act('web', 'act.web', detail) : act('web', 'act.webSome');
    case 'agent': return detail ? act('agent', 'act.agent', detail) : act('agent', 'act.agentSome');
    default: return act('think', 'act.think');
  }
}

/** `mem://event` -> { kind, icon, key, arg }, or null for an unknown kind. `name` = memory name if known. */
export function memoryAction(e, name) {
  const what = name || stem(e?.path);
  switch (e?.kind) {
    case 'recall': return act('remember', 'act.remember', what);
    case 'create': return act('mcreate', 'act.mcreate', what);
    case 'write': return act('mwrite', 'act.mwrite', what);
    case 'delete': return act('forget', 'act.forget', what);
    case 'claude_md_load': {
      const parts = String(e.path ?? '').split(/[\\/]/).filter(Boolean);
      return act('rules', 'act.rules', parts.length > 1 ? parts[parts.length - 2] : 'CLAUDE.md');
    }
    case 'session_start': return act('start', 'act.start');
    case 'session_end': return act('end', 'act.end');
    default: return null;
  }
}

export const sentence = (a, t) => (a ? t(a.key, { x: a.arg ?? '' }) : '');

// ------------------------------------------------------------------ mood
export const MOOD_IDLE_MS = 8000;
const MOOD = {
  read: 'read', search: 'read', web: 'read', rules: 'read',
  write: 'write', create: 'write',
  bash: 'exec',
  think: 'think', agent: 'think',
  recall: 'remember', remember: 'remember', mcreate: 'remember', mwrite: 'remember', create_memory: 'remember',
};
/** Mood of an action kind (code kind, action kind or memory event kind); null = no mood of its own. */
export const moodOf = (kind) => MOOD[kind] ?? null;

/** Latest mood, back to `rest` after MOOD_IDLE_MS without activity. */
export function createMood({ idleMs = MOOD_IDLE_MS } = {}) {
  let mood = 'rest', at = -Infinity;
  return {
    hit(kind, now) { const m = moodOf(kind); if (m) { mood = m; at = now; } },
    current(now) { return now - at < idleMs ? mood : 'rest'; },
  };
}

// ------------------------------------------------------------------ end-of-session recap
/**
 * Counts per session: distinct files read and modified, edits that named no file, commands, memories created and
 * recalled. Calls are counted when announced, before they run. A repeated call (same session, category and
 * `toolUseId`) counts once. A session gets an entry only once something counts, and `take` drops all of it.
 */
export function createRecap() {
  const by = new Map();
  const of = (k) => {
    if (!by.has(k)) by.set(k, { read: new Set(), modified: new Set(), edits: 0, commands: 0, created: new Set(), recalled: new Set(), calls: new Set() });
    return by.get(k);
  };
  return {
    code(c) {
      const k = sessionKey(c?.session);
      if (!k) return;
      const role = roleOf(c), f = fileOf(c);
      if (role === 'read') { if (f) of(k).read.add(fileKey(f)); }
      else if (role === 'edit' && f) of(k).modified.add(fileKey(f));
      else if (role === 'edit') { if (!isRepeat(of(k).calls, 'edit', c)) of(k).edits += 1; }
      else if (role === 'command') { if (!isRepeat(of(k).calls, 'command', c)) of(k).commands += 1; }
    },
    memory(e) {
      const k = sessionKey(e?.session);
      if (!k || !e.path) return;
      if (e.kind === 'create') of(k).created.add(fileKey(e.path));
      else if (e.kind === 'recall') of(k).recalled.add(fileKey(e.path));
    },
    /** Counts of a session, once (then forgotten); null if nothing was counted. */
    take(s) {
      const k = sessionKey(s);
      const r = k ? by.get(k) : null;
      if (!r) return null;
      by.delete(k);
      return { read: r.read.size, modified: r.modified.size, edits: r.edits, commands: r.commands, created: r.created.size, recalled: r.recalled.size };
    },
  };
}

const RECAP_ORDER = ['read', 'modified', 'edits', 'commands', 'created', 'recalled'];
/** "12 files read · 3 files modified · 1 memory created"; '' when every count is zero. */
export function recapText(counts, t) {
  if (!counts) return '';
  return RECAP_ORDER.filter((k) => counts[k] > 0).map((k) => t(`recap.${k}`, { n: counts[k] })).join(' · ');
}

/** String keys of what the numbers leave out, for the agent of the session ('claude' | 'codex' | …). */
export function recapNotes(counts, agent) {
  const out = [];
  if (agent === 'codex' && counts?.commands > 0) out.push('recap.noteCodex');
  if (counts?.edits > 0) out.push('recap.noteEdits');
  return out;
}

// ------------------------------------------------------------------ today
const DAY_KEY = 'aiinteract.today.v1';
const DAY_FILES_MAX = 50;
const dayOf = (ms) => { const d = new Date(ms); return `${d.getFullYear()}-${d.getMonth() + 1}-${d.getDate()}`; };

/**
 * Files written, edits that named no file and memories recalled since local midnight, kept in `storage` (survives
 * a restart the same day). `view(now)` -> { files: [{ name, path, n, at }] latest first, recalls, edits }.
 * Call ids stay in memory, until their session ends or the day changes: never stored.
 */
export function createDayLog(storage, storageKey = DAY_KEY) {
  const empty = (day) => ({ day, files: [], recalls: 0, edits: 0 });
  let data = empty('');
  const calls = new Map();   // session key -> calls already counted
  try {
    const v = JSON.parse(storage?.getItem(storageKey) ?? 'null');
    if (v && typeof v.day === 'string' && Array.isArray(v.files)) {
      data = { day: v.day, files: v.files.filter((f) => f && typeof f.path === 'string'), recalls: Number(v.recalls) || 0, edits: Number(v.edits) || 0 };
    }
  } catch (_) { /* broken or unavailable storage: start empty */ }
  const save = () => { try { storage?.setItem(storageKey, JSON.stringify(data)); } catch (_) { /* never mind */ } };
  const roll = (now) => { const d = dayOf(now); if (data.day !== d) { data = empty(d); calls.clear(); } };
  const seenBy = (session) => {
    const k = sessionKey(session) ?? '';
    if (!calls.has(k)) calls.set(k, new Set());
    return calls.get(k);
  };
  return {
    /** `mem://code`: true when it changed the log (a new edit, with or without a file). */
    code(c, now) {
      if (roleOf(c) !== 'edit') return false;
      roll(now);
      const f = fileOf(c);
      if (isRepeat(seenBy(c.session), f ? `file:${fileKey(f)}` : 'edit', c)) return false;
      if (f) this.write(f, now);
      else { data.edits += 1; save(); }
      return true;
    },
    /** A session ended: its call ids are not needed any more. */
    end(session) { calls.delete(sessionKey(session) ?? ''); },
    write(path, now) {
      roll(now);
      const k = fileKey(path);
      const i = data.files.findIndex((f) => f.key === k);
      const f = i >= 0 ? data.files.splice(i, 1)[0] : { key: k, path: String(path), n: 0 };
      f.n += 1; f.at = now;
      data.files.unshift(f);
      data.files.length = Math.min(data.files.length, DAY_FILES_MAX);
      save();
    },
    recall(now) { roll(now); data.recalls += 1; save(); },
    view(now) {
      if (data.day !== dayOf(now)) return { files: [], recalls: 0, edits: 0 };
      return { files: data.files.map((f) => ({ name: baseName(f.path), path: f.path, n: f.n, at: f.at })), recalls: data.recalls, edits: data.edits };
    },
  };
}

/** Live sessions that were in `before` and are gone from `now` (ended or forgotten): [{ id, name }]. */
export function departed(before, now) {
  const still = new Set((now ?? []).map((s) => s.id));
  return (before ?? []).filter((s) => s?.id && !still.has(s.id)).map((s) => ({ id: s.id, name: s.name }));
}
