// Memory inspector: usage history, problems per memory, CLAUDE.md coherence and recall summaries.
// Pure helpers first (tested), then small DOM builders. All dynamic text goes through textContent.
import { reasonOf } from './health-panel.js';
import { createT } from './i18n.js';
import { shortSession } from './session-key.js';

const EN = createT('en');
const norm = (p) => String(p ?? '').replace(/\\/g, '/').toLowerCase();
const baseName = (p) => String(p ?? '').split(/[\\/]/).pop();

/** Overview tint level per health kind, worst first. */
const LEVEL = {
  brokenLink: 'danger', missingPath: 'danger', contradiction: 'clash',
  duplicate: 'warn', orphan: 'warn', notInIndex: 'warn', notRecalled: 'stale',
};
const RANK = ['danger', 'clash', 'warn', 'stale'];

const active = (h, it) => it.kind !== 'notRecalled' || h.notRecalledActive;

/** The health items that concern a memory (as the subject or as the other side of a pair). */
export function problemsFor(health, id) {
  if (!health || !id) return [];
  const n = norm(id);
  return health.items.filter((it) => active(health, it) && (norm(it.id) === n || (it.other && norm(it.other) === n)));
}

/** Memories the health check pairs with this one (possible duplicates or contradictions), without itself. */
export function twinsOf(health, id) {
  const n = norm(id);
  const all = problemsFor(health, id).filter((it) => it.other && (it.kind === 'duplicate' || it.kind === 'contradiction'));
  return [...new Set(all.flatMap((it) => [it.id, it.other]).filter((p) => norm(p) !== n))];
}

/** Map normalized id -> overview tint level (worst wins) for every unhealthy memory. */
export function markMap(health) {
  const out = new Map();
  if (!health) return out;
  const put = (id, lv) => {
    const k = norm(id);
    const cur = out.get(k);
    if (!cur || RANK.indexOf(lv) < RANK.indexOf(cur)) out.set(k, lv);
  };
  for (const it of health.items) {
    if (!active(health, it)) continue;
    const lv = LEVEL[it.kind] ?? 'warn';
    put(it.id, lv);
    if (it.other && (it.kind === 'duplicate' || it.kind === 'contradiction')) put(it.other, lv);
  }
  return out;
}

export function timeAgo(ts, now, t = EN) {
  if (ts == null) return t('ago.never');
  const s = Math.max(0, Math.round((now - ts) / 1000));
  if (s < 60) return t('ago.now');
  const m = Math.round(s / 60);
  if (m < 60) return t('ago.min', { x: m });
  const h = Math.round(m / 60);
  return h < 48 ? t('ago.hours', { x: h }) : t('ago.days', { x: Math.round(h / 24) });
}

/** Text lines of a usage history: summary, one per session, then the latest events. */
export function historyLines(h, now, t = EN) {
  if (!h || (!h.entries.length && h.lastUsedMs == null)) return { summary: t('hist.none'), sessions: [], entries: [] };
  return {
    summary: t('hist.last', { x: timeAgo(h.lastUsedMs, now, t) }),
    sessions: h.sessions.map((s) => ({
      session: shortSession(s.session),
      text: `${t('hist.reads', { n: s.reads })}, ${t('hist.writes', { n: s.writes })} · ${timeAgo(s.lastMs, now, t)}`,
    })),
    entries: h.entries.map((e) => ({
      kind: e.kind,
      text: `${t(e.kind === 'read' ? 'hist.read' : 'hist.wrote')} · ${e.session ? shortSession(e.session) : t('hist.unknown')} · ${timeAgo(e.tsMs, now, t)}`,
    })),
  };
}

/** What a recall answer lights: memory ids, rule files, and whether nothing matched. */
export function recallSummary(r) {
  const memories = (r?.memories ?? []).map((m) => m.id);
  const rules = r?.rules ?? [];
  return { memories, rules, files: [...new Set(rules.map((x) => x.path))], empty: !memories.length && !rules.length };
}

export const ruleIssueTitle = (i, t = EN) => t(i.kind === 'contradiction' ? 'rules.contradiction' : 'rules.duplicate');

// ------------------------------------------------------------------ DOM

function el(tag, cls, text) {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text != null) e.textContent = text;
  return e;
}

/** "Usage history" card section body. */
export function historyBody(h, now, t = EN) {
  const v = historyLines(h, now, t);
  const box = el('div', 'mc-hist');
  box.append(el('p', 'mc-muted', v.summary));
  if (v.sessions.length) {
    const ul = el('ul', 'mc-hist-list');
    for (const s of v.sessions) {
      const li = el('li');
      li.append(el('code', null, s.session), el('span', null, ` ${s.text}`));
      ul.append(li);
    }
    box.append(ul);
  }
  if (v.entries.length) {
    const d = el('details', 'mc-hist-more');
    d.append(el('summary', null, t('hist.latest', { x: v.entries.length })));
    const ul = el('ul', 'mc-hist-list');
    for (const e of v.entries) ul.append(el('li', `is-${e.kind}`, e.text));
    d.append(ul);
    box.append(d);
  }
  return box;
}

/** "Problems" card section body; null when the memory is healthy. */
export function problemsBody(items, nameOf, onOpen, t = EN) {
  if (!items.length) return el('p', 'mc-muted', t('prob.none'));
  const ul = el('ul', 'mc-hist-list mc-problems');
  for (const it of items) {
    const li = el('li', `is-${it.kind}`);
    li.append(el('span', null, reasonOf(it, t)));
    if (it.other) {
      const b = el('button', 'mc-h-name', nameOf(it.other) || baseName(it.other));
      b.type = 'button';
      b.addEventListener('click', () => onOpen(it.other));
      li.append(document.createTextNode(' '), b);
    }
    ul.append(li);
  }
  return ul;
}

/**
 * CLAUDE.md coherence block (Health pane). deps: { openFile(path), t }.
 * update(dto) takes the claude_md_check answer; null shows that it is reading; refresh() redraws in the current language.
 */
export function createRulesPanel(root, deps) {
  const t = (k, v) => deps.t(k, v);
  let last = null;
  const side = (r) => {
    const row = el('div', 'mc-rule-side');
    const b = el('button', 'mc-h-name', `${baseName(r.path)}:${r.line}`);
    b.type = 'button';
    b.title = r.path;
    b.addEventListener('click', () => deps.openFile(r.path));
    row.append(b, el('span', 'mc-rule-text', r.text));
    return row;
  };
  function render(dto) {
    last = dto;
    if (!dto) { root.replaceChildren(el('p', 'mc-empty', t('rules.loading'))); return; }
    const head = el('h3', 'mc-rules-head', t('rules.head', { n: dto.files.length }));
    if (!dto.issues.length) {
      root.replaceChildren(head, el('p', 'mc-muted mc-h-note', t(dto.files.length > 1 ? 'rules.ok' : 'rules.few')));
      return;
    }
    const ul = el('ul', 'mc-h-list');
    for (const i of dto.issues) {
      const li = el('li', `mc-h-row is-${i.kind}`);
      li.append(el('p', 'mc-h-reason', ruleIssueTitle(i, t)), side(i.a), side(i.b));
      ul.append(li);
    }
    root.replaceChildren(head, ul);
  }
  render(null);
  return { update: render, refresh: () => render(last) };
}
