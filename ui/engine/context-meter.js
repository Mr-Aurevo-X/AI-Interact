// Context window fill, per session (pure, tested by tests/js/context-meter.test.mjs).
// Exact path: the app reads each session's transcript (src-tauri/src/ctxwatch.rs) and sends `mem://context`
// readings { session, tokens, limit, limit_source } -> exact(); `limit` is null when the backend is not certain of
// it (Auto with an unknown model and nothing learned, or tokens already above the assumed limit): the label then
// shows tokens only and the fill is a neutral mid level (UNCERTAIN_FILL) for the gauges. A real compaction (PreCompact hook, or a compact boundary in
// the transcript) arrives as { compact: true } -> compact(). Once a session has exact data, its activity no
// longer moves the fill and the fake auto-compaction is off for it.
// Fallback (no transcript yet, hooks without PreCompact, demo pages): the fill is estimated from the session's
// activity: a base load at session start (system prompt, tools, CLAUDE.md), then a typical cost per event (a
// file read, a write, a command, a turn of thinking, a memory recall); at the auto-compaction threshold the
// estimate drops to the summary that Claude Code keeps.
//
//   const m = createContextMeter();  m.start(session, now);  m.add(session, 'read', now) -> { fill, compacted }
//   m.exact(session, tokens, limit, now);  m.compact(session, now)
//   m.current() -> { session, fill, level, compactions, exact, tokens, limit } of the most recently active session
//   contextText(m.current(), shownFill) -> 'CONTEXT · 43 % · 86k / 200k' (exact), 'CONTEXT · 211k' (exact, limit not
//   certain) or 'CONTEXT · ~43 %' (estimate)

/** Estimated tokens added to the context by one event of each kind. */
export const CONTEXT_COST = {
  read: 2600, write: 1800, bash: 1400, think: 900,
  recall: 1600, mem_write: 1200, create: 1200, delete: 300, claude_md_load: 2500,
};
const DEFAULT_COST = 500;

/** Fill drawn by the gauges when the limit is not certain: mid level, never alarming. */
export const UNCERTAIN_FILL = 0.5;

/** 'ok' below 70 %, 'warm' from 70 %, 'full' from 85 %. */
export const levelOf = (fill) => (fill >= 0.85 ? 'full' : fill >= 0.7 ? 'warm' : 'ok');

const trim1 = (x) => (Math.round(x * 10) / 10).toString();
/** 999 -> '999', 1200 -> '1.2k', 86400 -> '86k', 1000000 -> '1M', 1500000 -> '1.5M'. */
export function formatTokens(n) {
  n = Math.max(0, Math.round(Number(n) || 0));
  if (n < 1000) return String(n);
  if (n < 10000) return trim1(n / 1000) + 'k';
  if (n < 1e6) return Math.round(n / 1000) + 'k';
  return trim1(n / 1e6) + 'M';
}

/** The gauge label. `shown`: the fill being drawn (animated toward state.fill). Exact: '43 % · 86k / 200k';
 *  exact with no certain limit: '211k' (tokens only, no percentage); estimate (or an exact session just
 *  compacted, before its next reading): '~43 %'. `state.agent` (several agents live) names whose context it is;
 *  `state.hidden` (only sessions without a reliable reading) shows nothing. */
export function contextText(state, shown = state?.fill) {
  if (!state) return 'CONTEXT · no session';
  if (state.hidden) return '';
  const head = `${state.agent ? `${state.agent.toUpperCase()} ` : ''}CONTEXT`;
  const pct = Math.round((Number(shown) || 0) * 100);
  if (state.exact && state.tokens != null) {
    return state.limit
      ? `${head} · ${pct} % · ${formatTokens(state.tokens)} / ${formatTokens(state.limit)}`
      : `${head} · ${formatTokens(state.tokens)}`;
  }
  return `${head} · ~${pct} %`;
}

/** `estimates(session)`: whether the estimate applies. Its costs and threshold are Claude Code's, so a session of
 *  another agent stays out of the meter until it has an exact reading. */
export function createContextMeter({ budget = 200000, base = 18000, compactAt = 0.92, keep = 0.16, estimates = () => true } = {}) {
  const S = new Map();                 // session key -> { fill, compactions, at, exact, tokens, limit, source }
  const keyOf = (s) => (s == null ? null : String(s));
  const get = (s, now) => {
    const k = keyOf(s);
    let e = S.get(k);
    if (!e) {
      e = { session: k, fill: Math.min(compactAt, base / budget), compactions: 0, at: now, exact: false, tokens: null, limit: null, source: null };
      S.set(k, e);
    }
    return e;
  };
  const touch = (e, now) => { e.at = Number.isFinite(now) ? now : e.at + 1; S.delete(e.session); S.set(e.session, e); };   // Map order = recency
  const out = (e, compacted = false) => ({ fill: e.fill, compacted });
  const unmeasured = (s) => !estimates(s) && !S.get(keyOf(s))?.exact;
  const NOTHING = { fill: 0, compacted: false };
  function start(s, now) {
    if (unmeasured(s)) return NOTHING;
    const e = get(s, now);
    if (!e.exact) { e.fill = Math.min(compactAt, base / budget); e.compactions = 0; }   // exact: the reading stays
    touch(e, now);
    return out(e);
  }
  function add(s, kind, now) {
    if (unmeasured(s)) return NOTHING;
    const e = get(s, now);
    let compacted = false;
    if (!e.exact) {                    // estimate only: exact sessions move with their readings
      const next = e.fill + (CONTEXT_COST[kind] ?? DEFAULT_COST) / budget;
      if (next > compactAt) { e.fill = keep; e.compactions++; compacted = true; } else e.fill = next;
    }
    touch(e, now);
    return out(e, compacted);
  }
  function compact(s, now) {
    const e = S.get(keyOf(s)); if (!e) return NOTHING;
    if (!estimates(s)) { S.delete(keyOf(s)); return { fill: 0, compacted: true }; }   // no estimate to fall back on
    e.fill = keep; e.compactions++; e.tokens = null; touch(e, now);   // the next reading gives the real size
    return out(e, true);
  }
  /** Explicit fill (0..1), without token figures. */
  function set(s, fill, now) {
    const e = get(s, now); e.fill = Math.max(0, Math.min(1, Number(fill) || 0)); touch(e, now);
    return out(e);
  }
  /** Exact reading from the transcript: `tokens` in the context out of `limit` (null / missing: limit not
   *  certain, the fill is UNCERTAIN_FILL). `source`: 'model' | 'learned' | 'setting'. null when not a valid reading. */
  function exact(s, tokens, limit, now, source = null) {
    tokens = Number(tokens);
    if (!Number.isFinite(tokens) || tokens < 0) return null;
    if (limit != null) {
      limit = Number(limit);
      if (!Number.isFinite(limit) || limit <= 0) return null;   // a limit was given, but not a valid one
    }
    const certain = limit != null && tokens <= limit;
    const e = get(s, now);
    e.exact = true; e.tokens = tokens;
    e.limit = certain ? limit : null; e.source = certain ? (source ?? null) : null;
    e.fill = certain ? Math.min(1, tokens / e.limit) : UNCERTAIN_FILL;
    touch(e, now);
    return out(e);
  }
  function end(s) { S.delete(keyOf(s)); }
  function current() {
    let last = null; for (const e of S.values()) last = e;
    return last ? {
      session: last.session, fill: last.fill, level: levelOf(last.fill), compactions: last.compactions,
      exact: last.exact, tokens: last.tokens, limit: last.limit, source: last.source,
      certain: !last.exact || last.limit != null,
    } : null;
  }
  return { start, add, compact, set, exact, end, current };
}
