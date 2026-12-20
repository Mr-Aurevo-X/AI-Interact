// Readable live activity of the full window: one sentence per hook action, the mood shown above the
// visual, the end-of-session recap and the "today" log (files written, memories recalled).
// Pure logic, no DOM: tested by tests/js/activity.test.mjs. Sentences are string keys + one argument,
// turned into text by `sentence(action, t)` with the i18n table.

const baseName = (p) => String(p ?? '').split(/[\\/]/).filter(Boolean).pop() ?? '';
const stem = (p) => baseName(p).replace(/\.md$/i, '');
/** Same key as the satellites: the brain sends 8 characters, the hooks the full id. */
const sessionKey = (s) => (s ? String(s).slice(0, 8) : null);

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

/** `mem://code` -> { kind, icon, key, arg }. */
export function codeAction(c) {
  const kind = ['read', 'write', 'bash', 'think'].includes(c?.kind) ? c.kind : 'think';
  const target = baseName(c?.file ?? c?.id ?? '');
  const detail = c?.detail ? shortCommand(c.detail) : '';
  if (kind === 'read') return target ? act('read', 'act.read', target) : act('read', 'act.readSome');
  if (kind === 'write') {
    if (/create/i.test(c?.detail ?? '')) return target ? act('create', 'act.create', target) : act('create', 'act.writeSome');
    return target ? act('write', 'act.edit', target) : act('write', 'act.writeSome');
  }
  if (kind === 'bash') return detail ? act('bash', 'act.run', detail) : act('bash', 'act.runSome');
  const tool = String(c?.tool ?? '');
  if (/^(grep|glob|ls)$/i.test(tool)) return detail ? act('search', 'act.search', detail) : act('search', 'act.searchSome');
  if (/^web/i.test(tool)) return detail ? act('web', 'act.web', detail) : act('web', 'act.webSome');
  if (/^(task|agent)$/i.test(tool)) return detail ? act('agent', 'act.agent', detail) : act('agent', 'act.agentSome');
  return act('think', 'act.think');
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
/** Counts per session: distinct files read and modified, commands, memories created and recalled. */
export function createRecap() {
  const by = new Map();
  const of = (s) => {
    const k = sessionKey(s);
    if (!k) return null;
    if (!by.has(k)) by.set(k, { read: new Set(), modified: new Set(), commands: 0, created: new Set(), recalled: new Set() });
    return by.get(k);
  };
  const key = (p) => String(p ?? '').replace(/\\/g, '/').toLowerCase();
  return {
    code(c) {
      const r = of(c?.session);
      if (!r) return;
      const f = c.file ?? c.id;
      if (c.kind === 'read' && f) r.read.add(key(f));
      else if (c.kind === 'write' && f) r.modified.add(key(f));
      else if (c.kind === 'bash') r.commands += 1;
    },
    memory(e) {
      const r = of(e?.session);
      if (!r || !e.path) return;
      if (e.kind === 'create') r.created.add(key(e.path));
      else if (e.kind === 'recall') r.recalled.add(key(e.path));
    },
    /** Counts of a session, once (then forgotten); null if nothing was seen. */
    take(s) {
      const k = sessionKey(s);
      const r = k ? by.get(k) : null;
      if (!r) return null;
      by.delete(k);
      return { read: r.read.size, modified: r.modified.size, commands: r.commands, created: r.created.size, recalled: r.recalled.size };
    },
  };
}

const RECAP_ORDER = ['read', 'modified', 'commands', 'created', 'recalled'];
/** "12 files read · 3 modified · 1 memory created"; '' when every count is zero. */
export function recapText(counts, t) {
  if (!counts) return '';
  return RECAP_ORDER.filter((k) => counts[k] > 0).map((k) => t(`recap.${k}`, { n: counts[k] })).join(' · ');
}

// ------------------------------------------------------------------ today
const DAY_KEY = 'aiinteract.today.v1';
const DAY_FILES_MAX = 50;
const dayOf = (ms) => { const d = new Date(ms); return `${d.getFullYear()}-${d.getMonth() + 1}-${d.getDate()}`; };

/**
 * Files written and memories recalled since local midnight, kept in `storage` (survives a restart the
 * same day). `view(now)` -> { files: [{ name, path, n, at }] latest first, recalls }.
 */
export function createDayLog(storage, storageKey = DAY_KEY) {
  let data = { day: '', files: [], recalls: 0 };
  try {
    const v = JSON.parse(storage?.getItem(storageKey) ?? 'null');
    if (v && typeof v.day === 'string' && Array.isArray(v.files)) {
      data = { day: v.day, files: v.files.filter((f) => f && typeof f.path === 'string'), recalls: Number(v.recalls) || 0 };
    }
  } catch (_) { /* broken or unavailable storage: start empty */ }
  const save = () => { try { storage?.setItem(storageKey, JSON.stringify(data)); } catch (_) { /* never mind */ } };
  const roll = (now) => { const d = dayOf(now); if (data.day !== d) data = { day: d, files: [], recalls: 0 }; };
  return {
    write(path, now) {
      roll(now);
      const k = String(path).replace(/\\/g, '/').toLowerCase();
      const i = data.files.findIndex((f) => f.key === k);
      const f = i >= 0 ? data.files.splice(i, 1)[0] : { key: k, path: String(path), n: 0 };
      f.n += 1; f.at = now;
      data.files.unshift(f);
      data.files.length = Math.min(data.files.length, DAY_FILES_MAX);
      save();
    },
    recall(now) { roll(now); data.recalls += 1; save(); },
    view(now) {
      if (data.day !== dayOf(now)) return { files: [], recalls: 0 };
      return { files: data.files.map((f) => ({ name: baseName(f.path), path: f.path, n: f.n, at: f.at })), recalls: data.recalls };
    },
  };
}

/** Live sessions that were in `before` and are gone from `now` (ended or forgotten): [{ id, name }]. */
export function departed(before, now) {
  const still = new Set((now ?? []).map((s) => s.id));
  return (before ?? []).filter((s) => s?.id && !still.has(s.id)).map((s) => ({ id: s.id, name: s.name }));
}
