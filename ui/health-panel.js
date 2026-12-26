// "Health" tab: one problem per line, grouped by kind, with a message to paste into the AI of your choice.
// The message fits the AI: Claude knows how its own memory files work, any other one is told.
// All dynamic text goes through textContent. The clipboard is only touched in the click handlers.
import { createT } from './i18n.js';
import { agentName } from './session-key.js';

const EN = createT('en');
export const KINDS = ['notRecalled', 'brokenLink', 'orphan', 'notInIndex', 'duplicate', 'missingPath', 'contradiction'].map((kind) => ({ kind }));
/** Order of the cleanup message: what misleads an AI first, what only takes room last. */
const CLEAN_ORDER = ['contradiction', 'missingPath', 'brokenLink', 'duplicate', 'notInIndex', 'orphan', 'notRecalled'];
/** Points in one cleanup message: enough to be worth it, few enough to be read one by one. */
export const CLEAN_MAX = 40;
const PICK_KEY = 'aiinteract.healthAgent.v1';
let asked = null;
/** The AI the user picked for the messages, shared by the health page and the memory card (kept over a restart). */
export const askedAgent = {
  get() { try { return localStorage.getItem(PICK_KEY) ?? asked; } catch { return asked; } },
  set(a) { asked = a; try { localStorage.setItem(PICK_KEY, a); } catch { /* not kept */ } },
};
const DEFAULT_OPEN = new Set(['brokenLink', 'missingPath', 'contradiction']);
const STALE_DAYS = 30;

const baseName = (p) => String(p ?? '').split(/[\\/]/).pop();
const stemOf = (p) => baseName(p).replace(/\.md$/i, '');

/** Badge total: all kinds, except "never recalled" while the history is too short. */
export function badgeCount(h) {
  if (!h) return 0;
  return KINDS.reduce((n, { kind }) => n + (kind === 'notRecalled' && !h.notRecalledActive ? 0 : (h.counts?.[kind] ?? 0)), 0);
}

/** The rows shown for a kind (none for "never recalled" if the history is too short). */
export function itemsOf(h, kind) {
  if (!h || (kind === 'notRecalled' && !h.notRecalledActive)) return [];
  return h.items.filter((i) => i.kind === kind);
}

const known = (it) => KINDS.some((k) => k.kind === it.kind);
const detailOf = (it) => (it.kind === 'notRecalled' ? STALE_DAYS : it.detail || (it.kind === 'notInIndex' ? baseName(it.id) : ''));

/** Short reason shown under the memory name. */
export const reasonOf = (it, t = EN) => (known(it) ? t(`health.r.${it.kind}`, { x: detailOf(it) }) : it.detail ?? '');

/** Message about one point, for the AI `agent` (null: any). */
export function consigne(it, t = EN, agent = 'claude') {
  const vars = { name: it.name || stemOf(it.id), path: it.id, x: detailOf(it), other: it.other ? ` (${it.other})` : '' };
  const text = known(it) ? t(`health.one.${it.kind}`, vars) : `${vars.name} (${vars.path}): ${it.detail ?? ''}`;
  return agent === 'claude' ? text : `${text}\n\n${t('clean.format')}`;
}

/** The whole cleanup in one message: { text, shown, total }. The AI is asked to propose, never to change right away. */
export function cleanupPrompt(h, agent = 'claude', t = EN) {
  const all = CLEAN_ORDER.flatMap((kind) => itemsOf(h, kind)), items = all.slice(0, CLEAN_MAX);
  const lines = [t('clean.intro', { n: items.length }), ''];
  if (agent !== 'claude') lines.push(t('clean.format'), '');
  lines.push(...[1, 2, 3].map((i) => `${i}. ${t(`clean.rule${i}`)}`));
  for (const kind of CLEAN_ORDER) {
    const of = items.filter((it) => it.kind === kind);
    if (!of.length) continue;
    lines.push('', `## ${t('clean.head', { x: t(`health.k.${kind}`), y: t(`health.do.${kind}`) })}`);
    for (const it of of) lines.push(`- \`${it.name || stemOf(it.id)}\` (${it.id}) — ${reasonOf(it, t)}${it.other ? ` (${it.other})` : ''}`);
  }
  if (all.length > items.length) lines.push('', t('clean.more', { n: all.length - items.length }));
  return { text: lines.join('\n'), shown: items.length, total: all.length };
}

/** The AI the messages are for: the one picked, while it is still connected, otherwise the first; null without any. */
export const targetOf = (agents, picked) => (agents.includes(picked) ? picked : agents[0] ?? null);

/**
 * Builds the tab in `root`.
 * deps : { onOpen(id), t, toast(text, isError), setBadge(n), agents() -> connected AIs, latest first }
 */
export function createHealthPanel(root, deps) {
  const open = new Set(DEFAULT_OPEN);
  let health = null;
  let fallbackFor = null;   // key of the row whose textarea fallback is shown
  const t = (k, v) => deps.t(k, v);
  const target = () => targetOf(deps.agents(), askedAgent.get());
  const nameOf = (a) => (a ? agentName(a) : t('health.anyAi'));

  const el = (tag, cls, text) => {
    const e = document.createElement(tag);
    if (cls) e.className = cls;
    if (text != null) e.textContent = text;
    return e;
  };

  async function copy(text, key, agent) {
    try {
      await navigator.clipboard.writeText(text);
      fallbackFor = null;
      deps.toast(t('msg.copied', { x: nameOf(agent) }));
    } catch (_) {
      fallbackFor = key;
      render();
      const ta = root.querySelector('textarea.mc-h-fallback');
      if (ta) { ta.focus(); ta.select(); }
    }
  }

  function button(cls, text, onClick, title) {
    const b = el('button', cls, text);
    b.type = 'button';
    if (title) b.title = title;
    b.addEventListener('click', onClick);
    return b;
  }

  function fallback(text) {
    const ta = el('textarea', 'mc-h-fallback');
    ta.readOnly = true;
    ta.rows = 4;
    ta.value = text;
    return [el('p', 'mc-h-warn', t('health.copyFailed')), ta];
  }

  /** Which AI the messages are for (a choice only when several are connected), and the cleanup button. */
  function renderClean() {
    const box = el('div', 'mc-h-clean');
    const agents = deps.agents(), now = target();
    if (agents.length > 1) {
      const row = el('div', 'mc-h-for');
      row.setAttribute('role', 'group');
      row.setAttribute('aria-label', t('health.for'));
      row.append(el('span', 'mc-muted', t('health.for')), ...agents.map((a) => {
        const b = button(`mc-btn mc-h-ai${a === now ? ' is-on' : ''}`, agentName(a), () => {
          askedAgent.set(a);
          fallbackFor = null;
          render();
        });
        b.setAttribute('aria-pressed', String(a === now));
        return b;
      }));
      box.append(row);
    }
    const p = cleanupPrompt(health, now, t);
    box.append(button('mc-btn is-accent mc-h-go', t('health.clean'), () => copy(p.text, 'all', now)), el('p', 'mc-muted mc-h-hint', t('health.cleanHint', { x: nameOf(now) })));
    if (p.total > p.shown) box.append(el('p', 'mc-muted mc-h-hint', t('health.cleanPart', { m: p.shown, n: p.total })));
    if (fallbackFor === 'all') box.append(...fallback(p.text));
    return box;
  }

  function renderRow(it, i) {
    const key = `${it.kind}:${it.id}:${it.detail}:${i}`;
    const agent = target(), text = consigne(it, t, agent);
    const li = el('li', 'mc-h-row');
    li.append(button('mc-h-name', it.name || stemOf(it.id), () => deps.onOpen(it.id), it.id), el('p', 'mc-h-reason', reasonOf(it, t)),
      button('mc-btn mc-h-copy', t('health.copyOne'), () => copy(text, key, agent), t('health.copyTitle', { x: nameOf(agent) })));
    if (fallbackFor === key) li.append(...fallback(text));
    return li;
  }

  function renderSection({ kind }) {
    const active = kind !== 'notRecalled' || health.notRecalledActive;
    const items = itemsOf(health, kind);
    const det = el('details', 'mc-h-sec');
    det.open = open.has(kind) && active && items.length > 0;
    const sum = el('summary');
    sum.append(el('span', null, t(`health.k.${kind}`)), el('b', 'mc-h-count', active ? String(items.length) : '—'));
    det.append(sum);
    if (!active) {
      det.append(el('p', 'mc-muted mc-h-note', t('health.short', { n: health.coverageDays, x: STALE_DAYS })));
    } else if (!items.length) {
      det.append(el('p', 'mc-muted mc-h-note', t('health.nothing')));
    } else {
      const ul = el('ul', 'mc-h-list');
      items.forEach((it, i) => ul.append(renderRow(it, i)));
      det.append(ul);
    }
    det.addEventListener('toggle', () => { if (det.open) open.add(kind); else open.delete(kind); });
    return det;
  }

  function render() {
    if (!health) { root.replaceChildren(el('p', 'mc-empty', t('health.loading'))); return; }
    const n = badgeCount(health);
    deps.setBadge(n);
    const head = el('p', n ? 'mc-h-head' : 'mc-h-head is-ok', n ? t('health.todo', { n }) : t('health.clear'));
    root.replaceChildren(head, ...(n ? [renderClean()] : []), ...KINDS.map(renderSection));
  }

  render();
  return {
    update(h) { health = h; render(); },
    refresh() { render(); },   // language or connected AIs changed
  };
}
