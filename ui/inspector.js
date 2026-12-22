// Memory inspector: usage history, problems per memory, CLAUDE.md coherence and recall summaries.
// Pure helpers first (tested), then small DOM builders. All dynamic text goes through textContent.
import { reasonOf } from './health-panel.js';
import { shortSession } from './session-key.js';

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

export function timeAgo(ts, now) {
  if (ts == null) return 'never';
  const s = Math.max(0, Math.round((now - ts) / 1000));
  if (s < 60) return 'just now';
  const m = Math.round(s / 60);
  if (m < 60) return `${m} min ago`;
  const h = Math.round(m / 60);
  if (h < 48) return `${h} h ago`;
  return `${Math.round(h / 24)} days ago`;
}

/** Text lines of a usage history: summary, one per session, then the latest events. */
export function historyLines(h, now) {
  if (!h || (!h.entries.length && h.lastUsedMs == null)) {
    return { summary: 'No recorded use yet.', sessions: [], entries: [] };
  }
  const plural = (n, w) => `${n} ${w}${n === 1 ? '' : 's'}`;
  return {
    summary: `Last used ${timeAgo(h.lastUsedMs, now)}.`,
    sessions: h.sessions.map((s) => ({
      session: shortSession(s.session),
      text: `${plural(s.reads, 'read')}, ${plural(s.writes, 'write')} · ${timeAgo(s.lastMs, now)}`,
    })),
    entries: h.entries.map((e) => ({
      kind: e.kind,
      text: `${e.kind === 'read' ? 'Read' : 'Wrote'} · ${e.session ? shortSession(e.session) : 'unknown session'} · ${timeAgo(e.tsMs, now)}`,
    })),
  };
}

/** What a recall answer lights: memory ids, rule files, and whether nothing matched. */
export function recallSummary(r) {
  const memories = (r?.memories ?? []).map((m) => m.id);
  const rules = r?.rules ?? [];
  return { memories, rules, files: [...new Set(rules.map((x) => x.path))], empty: !memories.length && !rules.length };
}

export const ruleIssueTitle = (i) => (i.kind === 'contradiction' ? 'Possible contradiction' : 'Duplicated rule');

// ------------------------------------------------------------------ DOM

function el(tag, cls, text) {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text != null) e.textContent = text;
  return e;
}

/** "Usage history" card section body. */
export function historyBody(h, now) {
  const v = historyLines(h, now);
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
    d.append(el('summary', null, `Latest events (${v.entries.length})`));
    const ul = el('ul', 'mc-hist-list');
    for (const e of v.entries) ul.append(el('li', `is-${e.kind}`, e.text));
    d.append(ul);
    box.append(d);
  }
  return box;
}

/** "Problems" card section body; null when the memory is healthy. */
export function problemsBody(items, nameOf, onOpen) {
  if (!items.length) return el('p', 'mc-muted', 'No problem found.');
  const ul = el('ul', 'mc-hist-list mc-problems');
  for (const it of items) {
    const li = el('li', `is-${it.kind}`);
    li.append(el('span', null, reasonOf(it)));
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
 * CLAUDE.md coherence block (Health pane). deps: { openFile(path), toast(text, isError) }.
 * update(dto) takes the claude_md_check answer; null shows "Analyzing…".
 */
export function createRulesPanel(root, deps) {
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
    if (!dto) { root.replaceChildren(el('p', 'mc-empty', 'Reading CLAUDE.md files…')); return; }
    const head = el('h3', 'mc-rules-head', `CLAUDE.md rules (${dto.files.length} file${dto.files.length === 1 ? '' : 's'})`);
    if (!dto.issues.length) {
      root.replaceChildren(head, el('p', 'mc-muted mc-h-note', dto.files.length > 1
        ? 'No duplicated or contradicting rule between your CLAUDE.md files.'
        : 'Nothing to compare yet: fewer than two CLAUDE.md files known.'));
      return;
    }
    const ul = el('ul', 'mc-h-list');
    for (const i of dto.issues) {
      const li = el('li', `mc-h-row is-${i.kind}`);
      li.append(el('p', 'mc-h-reason', ruleIssueTitle(i)), side(i.a), side(i.b));
      ul.append(li);
    }
    root.replaceChildren(head, ul);
  }
  render(null);
  return { update: render };
}
