// Identity of a live session, shared by every view. Pure (no DOM), tested by tests/js/session-key.test.mjs.
// The backend sends an opaque key: the full session id for Claude, `codex:<full id>` for Codex. Keys are always
// compared whole. Never by their first characters: Codex ids are UUIDv7, whose start is a clock, so two sessions
// opened within about a minute share it. The prefix is removed only to show or copy an id.
// Any other AI that names itself in the relay (`--agent <name>`) is keyed the same way: `<name>:<full id>`.
export const AGENTS = { claude: 'Claude', codex: 'Codex', gemini: 'Gemini', cursor: 'Cursor', copilot: 'Copilot', opencode: 'OpenCode' };
const PREFIX = /^([a-z][a-z0-9_-]{0,23}):/;

/** Key of a session (map key, comparison), or null without a session. */
export const sessionKey = (id) => (id ? String(id) : null);

/** 'claude', the name an AI gave itself ('codex', 'gemini'…) or 'unknown'; null without a session. */
export function agentOf(id) {
  if (!id) return null;
  const m = PREFIX.exec(String(id));
  if (!m) return 'claude';
  return m[1] === 'claude' ? 'unknown' : m[1];
}

/** Name to show for an agent: its own spelling when known, otherwise its word with a capital. */
export const agentName = (a) => (Object.hasOwn(AGENTS, a) ? AGENTS[a] : a.charAt(0).toUpperCase() + a.slice(1));

/** Name of the agent of a live session; '' without a session. */
export function agentLabel(id) {
  const a = agentOf(id);
  return a ? agentName(a) : '';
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

/** An AI without a color of its own gets one drawn from its name, always the same. */
function hueOf(a) {
  let h = 0;
  for (const ch of a) h = (Math.imul(h, 31) + ch.charCodeAt(0)) >>> 0;
  return h % 360;
}
/** Badge and dot color of an AI that has none in the style sheet; '' otherwise. */
export const badgeColor = (a) => (!a || a === 'unknown' || Object.hasOwn(HUE, a) ? '' : `hsl(${hueOf(a)}, 60%, 64%)`);

const HUE = { claude: [19, 65, 58], codex: [216, 100, 68] };
/** Color of a session's light around the brain: its agent's hue, a little lighter or darker per session.
 *  null for an unknown agent (the caller keeps its own color). */
export function agentColor(id) {
  const a = agentOf(id);
  if (!a || a === 'unknown') return null;
  const c = Object.hasOwn(HUE, a) ? HUE[a] : [hueOf(a), 60, 64];
  let h = 0;
  for (const ch of String(id)) h = (Math.imul(h, 31) + ch.charCodeAt(0)) >>> 0;
  return `hsl(${c[0]}, ${c[1]}%, ${c[2] - 6 + (h % 13)}%)`;
}

const SEEN_KEY = 'aiinteract.agents.v1';
const SEEN_DAYS = 30;
/**
 * The AIs connected to the app: those whose sessions were seen in the last 30 days, latest first, and Claude while its
 * hooks are installed. Only names and dates are kept.
 */
export function createAgentsSeen(storage) {
  let seen = new Map();
  try {
    const v = JSON.parse(storage?.getItem(SEEN_KEY) ?? '{}');
    seen = new Map(Object.entries(v ?? {}).filter(([a, at]) => Number.isFinite(at) && (a === 'claude' || agentOf(`${a}:x`) === a) && a !== 'unknown'));
  } catch { /* storage unavailable or unreadable: start again */ }
  return {
    note(id, now) {
      const a = agentOf(id);
      if (!a || a === 'unknown' || now - (seen.get(a) ?? -Infinity) < 60_000) return;
      seen.set(a, now);
      try { storage?.setItem(SEEN_KEY, JSON.stringify(Object.fromEntries(seen))); } catch { /* not kept */ }
    },
    list(now, claudeHooked = false) {
      const out = [...seen].filter(([, at]) => now - at <= SEEN_DAYS * 86_400_000).sort((x, y) => y[1] - x[1]).map(([a]) => a);
      if (claudeHooked && !out.includes('claude')) out.push('claude');
      return out;
    },
  };
}
