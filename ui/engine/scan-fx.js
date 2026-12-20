// Tool scans on the map (pure: no three.js, no DOM), tested by tests/js/scan-fx.test.mjs.
// `mem://tools` carries `scanning` (the runs executing now: { toolId, toolName, root, scope }), `reports` (newest first:
// { id, toolName, root, findings, failed }) and `issues.files` ({ path, count }). This module turns them into, per
// project key: a radar sweep while a tool scans it, a short flash when a run ends (green: nothing found, amber: findings)
// and a steady amber dot while the project has open findings. overview.js draws it in each style's idiom.
import { normPath } from './overview-route.js';

/** Timing of the effects (ms). Nothing moves at rest: only a sweep, a flash or a dot fading in or out is "busy". */
export const SCAN_TIMING = {
  sweepIn: 400, sweepOut: 700,     // the sweep fades in when a run starts, out when the last run on the project ends
  turn: 2400,                      // one turn of the rotating arc
  ring: 1800,                      // one faint expanding ring
  flash: 1300,                     // flash at the end of a run
  dotIn: 500, dotOut: 500,         // the open-findings dot
  resultLabel: 4500,               // "gitleaks: 3 findings" stays this long
  cleanLabel: 2200,                // "ruff: clean"
};

const trimSlash = (p) => normPath(p).replace(/\/+$/, '');
const inside = (p, dir) => p === dir || p.startsWith(dir + '/');

/**
 * Project key (lowercase slug) of a scanned folder or a file: the deepest project whose folder holds it (the routing of
 * code activity). A folder above projects but held by none (a drive, a folder of groups) goes to the shallowest project
 * inside it (first in order on a tie), the head of that group on the map. Unknown: null.
 * `projects`: [{ slug, path }].
 */
export function routeScanRoot(root, projects) {
  const r = trimSlash(root);
  if (!r) return null;
  let best = null, bestLen = -1;
  const list = Array.isArray(projects) ? projects : [];
  for (const p of list) {
    const d = trimSlash(p?.path);
    if (d && inside(r, d) && d.length > bestLen) { best = p; bestLen = d.length; }
  }
  if (best) return String(best.slug).toLowerCase();
  let head = null, headLen = Infinity;
  for (const p of list) {
    const d = trimSlash(p?.path);
    if (d && inside(d, r) && d.length < headLen) { head = p; headLen = d.length; }
  }
  return head ? String(head.slug).toLowerCase() : null;
}

/**
 * Scan state per project key. `update(dto, route, now)` returns what changed:
 *   [{ type: 'scan', key, tools }]        a sweep starts, or its tool list changed
 *   [{ type: 'done', key, tone, count, tools }]  a run ended (tone 'ok' | 'warn'); failed runs give 'idle'
 *   [{ type: 'idle', key }]               the last run on the project ended without a usable result (failed, or no
 *                                         report at all: a crashed runner)
 * The first update only learns the reports already there (no flash for old runs).
 * `sample(key, now, out)` fills { sweep, angle, ring, flash, tone, dot } (0..1, angle in radians).
 */
export function createScanTimeline(T = SCAN_TIMING) {
  const st = new Map();          // key -> { tools, since, endAt, flashAt, tone, open, dotAt, dotOn }
  let seen = null;               // report ids already known
  const entry = (key) => {
    let e = st.get(key);
    if (!e) { e = { tools: [], since: -Infinity, endAt: -Infinity, flashAt: -Infinity, tone: 'ok', open: 0, dotAt: -Infinity, dotOn: false }; st.set(key, e); }
    return e;
  };

  function update(dto, route, now) {
    const out = [];
    const running = new Map();   // key -> tool names (unique, in order)
    for (const r of Array.isArray(dto?.scanning) ? dto.scanning : []) {
      const key = route(r?.root); if (!key) continue;
      const name = String(r.toolName || r.toolId || '?');
      const list = running.get(key) || []; if (!list.includes(name)) list.push(name);
      running.set(key, list);
    }
    // finished runs (new report ids), oldest first
    const reports = Array.isArray(dto?.reports) ? dto.reports : [];
    const fresh = [];
    if (seen) for (const r of reports) if (r && !seen.has(r.id)) fresh.unshift(r);
    seen = new Set(reports.map((r) => r?.id));
    // open findings per key
    const open = new Map();
    for (const f of Array.isArray(dto?.issues?.files) ? dto.issues.files : []) {
      const key = route(f?.path); if (!key) continue;
      open.set(key, (open.get(key) || 0) + (Number(f.count) || 0));
    }
    for (const [key, tools] of running) {
      const e = entry(key), was = e.tools.length > 0;
      if (!was) e.since = sweepLevel(e, now) > 0 ? e.since : now;   // a sweep fading out comes back without a jump
      e.endAt = Infinity;
      if (!was || tools.join('\u0000') !== e.tools.join('\u0000')) out.push({ type: 'scan', key, tools: tools.slice() });
      e.tools = tools;
    }
    const ended = new Set();
    for (const [key, e] of st) {
      if (e.tools.length && !running.has(key)) { e.tools = []; e.endAt = now; ended.add(key); }
    }
    const done = new Map();
    for (const r of fresh) {
      const key = route(r.root); if (!key) continue;
      const d = done.get(key) || { count: 0, tools: [], failed: 0, ok: 0 };
      const name = String(r.toolName || r.toolId || '?');
      if (r.failed) d.failed++;
      else { d.ok++; d.count += Number(r.findings) || 0; if (!d.tools.includes(name)) d.tools.push(name); }
      done.set(key, d);
    }
    for (const [key, d] of done) {
      const e = entry(key);
      if (!d.ok) { if (!e.tools.length) { out.push({ type: 'idle', key }); ended.delete(key); } continue; }
      e.flashAt = now; e.tone = d.count > 0 ? 'warn' : 'ok';
      out.push({ type: 'done', key, tone: e.tone, count: d.count, tools: d.tools });
      ended.delete(key);
    }
    for (const key of ended) out.push({ type: 'idle', key });   // ended without a report (the runner crashed)
    for (const [key, e] of st) {
      const n = open.get(key) || 0, on = n > 0;
      if (on !== e.dotOn) { e.dotOn = on; e.dotAt = now; }
      e.open = n;
    }
    for (const key of open.keys()) if (!st.has(key)) { const e = entry(key); e.dotOn = true; e.dotAt = now; e.open = open.get(key); }
    prune(now);
    return out;
  }

  function sweepLevel(e, now) {
    if (e.endAt === Infinity) return Math.min(1, (now - e.since) / T.sweepIn);
    const up = Math.min(1, (e.endAt - e.since) / T.sweepIn);
    return Math.max(0, up * (1 - (now - e.endAt) / T.sweepOut));
  }
  function dotLevel(e, now) {
    const k = (now - e.dotAt) / (e.dotOn ? T.dotIn : T.dotOut);
    return e.dotOn ? Math.min(1, Math.max(0, k)) : Math.max(0, 1 - Math.max(0, k));
  }
  function sample(key, now, out = {}) {
    const e = st.get(key);
    if (!e) { out.sweep = out.flash = out.dot = out.angle = out.ring = 0; out.tone = 'ok'; return out; }
    const run = Math.max(0, now - e.since);
    out.sweep = sweepLevel(e, now);
    out.angle = (run / T.turn % 1) * Math.PI * 2;
    out.ring = run / T.ring % 1;
    out.flash = Math.max(0, 1 - (now - e.flashAt) / T.flash);
    out.tone = e.tone;
    out.dot = dotLevel(e, now);
    out.open = e.open;
    return out;
  }
  /** Something still moves (sweep, flash, dot fading): the page keeps its active frame rate. */
  function busy(now) {
    for (const e of st.values()) {
      if (e.tools.length || sweepLevel(e, now) > 0 || now - e.flashAt < T.flash) return true;
      const k = now - e.dotAt; if (k < (e.dotOn ? T.dotIn : T.dotOut)) return true;
    }
    return false;
  }
  /** Drops the keys with nothing left to show. */
  function prune(now) {
    for (const [key, e] of st) if (!e.tools.length && !e.dotOn && !busy1(e, now)) st.delete(key);
  }
  const busy1 = (e, now) => sweepLevel(e, now) > 0 || now - e.flashAt < T.flash || now - e.dotAt < T.dotOut;
  /** Calls fn(key) for every key with a state (no iterator object: safe in the frame loop). */
  const each = (fn) => st.forEach((_, k) => fn(k));
  return { update, sample, busy, prune, each, keys: () => st.keys(), has: (k) => st.has(k), size: () => st.size, scanning: (k) => st.get(k)?.tools.slice() ?? [] };
}
