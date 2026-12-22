// Identity of a live session, shared by every view. Pure (no DOM), tested by tests/js/session-key.test.mjs.
// The backend sends an opaque key: the full session id for Claude, `codex:<full id>` for Codex. Keys are always
// compared whole. Never by their first characters: Codex ids are UUIDv7, whose start is a clock, so two sessions
// opened within about a minute share it. The prefix is removed only to show or copy an id.
export const AGENTS = { claude: 'Claude', codex: 'Codex' };
const PREFIX = /^([a-z][a-z0-9_-]*):/;

/** Key of a session (map key, comparison), or null without a session. */
export const sessionKey = (id) => (id ? String(id) : null);

/** 'claude' | 'codex' | 'unknown' of a live session; null without a session. */
export function agentOf(id) {
  if (!id) return null;
  const m = PREFIX.exec(String(id));
  if (!m) return 'claude';
  return m[1] !== 'claude' && Object.hasOwn(AGENTS, m[1]) ? m[1] : 'unknown';
}

/** Name of the agent of a live session; '' without a session. */
export function agentLabel(id) {
  const a = agentOf(id);
  return a ? AGENTS[a] ?? 'Unknown' : '';
}

/** The id the agent itself uses (to copy). */
export const rawId = (id) => String(id ?? '').replace(PREFIX, '');

/** Short text for a recorded session. An id without a prefix may come from any agent (the old relay did not say
 *  which), so none is named; a marked one shows its agent and the end of its id. */
export function shortSession(id) {
  if (!id) return '—';
  const a = agentOf(id);
  return a === 'claude' ? String(id).slice(0, 8) : `${agentLabel(id)} …${rawId(id).slice(-8)}`;
}

/** Shortest ending (at least `min` characters) that tells each id from the others of the same agent.
 *  Returns Map(id -> ending). Same id on two agents: same ending, the agent badge tells them apart. */
export function suffixes(ids, min = 4) {
  const out = new Map();
  const list = [...new Set(ids)];
  for (const id of list) {
    const raw = rawId(id);
    const others = list.filter((x) => x !== id && agentOf(x) === agentOf(id)).map(rawId);
    let n = Math.min(min, raw.length);
    while (n < raw.length && others.some((o) => o.endsWith(raw.slice(-n)))) n++;
    out.set(id, raw.slice(-n));
  }
  return out;
}

const HUE = { claude: [19, 65, 58], codex: [216, 100, 68] };
/** Color of a session's light around the brain: its agent's hue, a little lighter or darker per session.
 *  null for an unknown agent (the caller keeps its own color). */
export function agentColor(id) {
  const c = HUE[agentOf(id)];
  if (!c) return null;
  let h = 0;
  for (const ch of String(id)) h = (Math.imul(h, 31) + ch.charCodeAt(0)) >>> 0;
  return `hsl(${c[0]}, ${c[1]}%, ${c[2] - 6 + (h % 13)}%)`;
}
