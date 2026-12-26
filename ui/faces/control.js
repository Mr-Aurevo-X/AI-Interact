// Faces as a control post: pure helpers (no DOM). Card contents, wait timer, context warning, new-wait detection.
import { formatTokens } from '../engine/context-meter.js';
import { agentOf, rawId } from '../session-key.js';
import { createT } from '../i18n.js';

const EN = createT('en');

export const WARN_AT = 0.8;    // auto-compaction is near
export const CRIT_AT = 0.9;    // Claude Code compacts around 92 %

/** "12s", "3m", "1h 5m" since `sinceMs`; '' when the time is unknown. */
export function waitLabel(sinceMs, now) {
  if (!Number.isFinite(sinceMs) || !Number.isFinite(now)) return '';
  const s = Math.max(0, Math.floor((now - sinceMs) / 1000));
  if (s < 60) return `${s}s`;
  const m = Math.floor(s / 60);
  return m < 60 ? `${m}m` : `${Math.floor(m / 60)}h ${m % 60}m`;
}

// What the backend says in English (memcore-core faces.rs) -> the key of its translation.
const WORDS = {
  'Permission requested': 'why.permission', 'Question for you': 'why.question', 'Plan to approve': 'why.plan',
  'Waiting for you': 'why.waiting', 'Wants to run a command': 'why.run', 'Wants to edit a file': 'why.editSome',
  'Wants to read a file': 'why.readSome', Command: 'why.command', 'API error': 'why.apiError',
};
const WORDS_X = [['Wants to edit ', 'why.edit'], ['Wants to read ', 'why.read'], ['Wants to use ', 'why.use'], ['Failed: ', 'why.failed']];

/** The detail of a session in the user's language; a file or tool name comes back as it is. */
export function detailText(detail, t = EN) {
  const d = String(detail ?? '');
  if (Object.hasOwn(WORDS, d)) return t(WORDS[d]);
  const hit = WORDS_X.find(([start]) => d.startsWith(start));
  return hit ? t(hit[1], { x: d.slice(hit[0].length) }) : d;
}

/** Reading { tokens, limit } -> null or { level: 'warn'|'crit', pct, text }. Only an exact limit warns. */
export function ctxWarning(r, t = EN) {
  if (!r || !Number.isFinite(r.tokens) || !Number.isFinite(r.limit) || r.limit <= 0) return null;
  const fill = r.tokens / r.limit;
  if (fill < WARN_AT) return null;
  const pct = Math.min(100, Math.round(fill * 100));
  const level = fill >= CRIT_AT ? 'crit' : 'warn';
  return { level, pct, text: t('card.ctxWarn', { pct }) };
}

/** The files this session shares with others, one sentence each. `names` = displayNames(sessions). */
export function clashLines(s, names, t = EN) {
  return (s?.clashes ?? []).map((c) => t('card.clashText', { file: c.file, x: c.with.map((id) => names?.get(id) ?? rawId(id).slice(-8)).join(', ') }));
}

function contextLine(r) {
  if (!r || !Number.isFinite(r.tokens)) return null;
  if (Number.isFinite(r.limit) && r.limit > 0) {
    return `${Math.round(Math.min(1, r.tokens / r.limit) * 100)} % · ${formatTokens(r.tokens)} / ${formatTokens(r.limit)}`;
  }
  return formatTokens(r.tokens);
}

/** One session (+ its context reading) -> what the detail card shows. */
export function cardModel(s, ctx, now, t = EN, names) {
  return {
    title: s.name,
    folder: s.folder ?? '',
    canOpenFolder: !!s.folder,
    state: s.state,
    activity: detailText(s.detail, t),
    canGo: agentOf(s.id) === 'claude',   // the link opens the Claude app
    subagents: s.subagents ?? 0,
    waiting: s.state === 'wait' ? waitLabel(s.sinceMs, now) : null,
    context: contextLine(ctx),
    showContext: agentOf(s.id) === 'claude' || contextLine(ctx) != null,   // other agents: only a real reading
    warning: ctxWarning(ctx, t),
    clashes: clashLines(s, names, t),
    sessionId: s.id,          // full key, for the backend
    copyId: rawId(s.id),      // the agent's own id, for the user
  };
}

/** Sessions that are waiting now but were not before. `prev` null = first snapshot: nothing is new. */
export function newlyWaiting(prev, next) {
  if (!prev) return [];
  const was = new Map(prev.map((s) => [s.id, s.state]));
  return (next ?? []).filter((s) => s.state === 'wait' && was.get(s.id) !== 'wait');
}

/**
 * id -> { wait: '2m' | null, ctx: warning | null, issues: n, clashes: n } for the badges on the tiles.
 * `issues` is mem://tools `issues.sessions` (session id -> findings of its last tool runs).
 */
export function badges(sessions, ctxMap, now, issues, t = EN) {
  const out = new Map();
  for (const s of sessions ?? []) {
    const n = Number(issues?.[s.id]) || 0;
    out.set(s.id, { wait: s.state === 'wait' ? waitLabel(s.sinceMs, now) : null, ctx: ctxWarning(ctxMap?.get(s.id), t), issues: n, clashes: s.clashes?.length ?? 0 });
  }
  return out;
}
