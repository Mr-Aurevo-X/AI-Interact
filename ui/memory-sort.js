// "Sort the memory" (Memory tab): a few never-read memories at a time, with Keep / Merge / Forget / Later, then one
// message to paste into the AI of your choice. The application changes no memory file: the AI proposes, the user
// agrees. Only "Keep" is remembered (page storage). Pure helpers first (tested), then the DOM.
// All dynamic text goes through textContent.
import { createT } from './i18n.js';
import { agentName } from './session-key.js';
import { askedAgent, targetOf } from './health-panel.js';
import { problemsFor, twinsOf, timeAgo } from './inspector.js';
import { sizeText } from './memory-copy.js';

const EN = createT('en');
export const BATCH = 5;
export const KEEP_DAYS = 90;
export const KEEP_KEY = 'aiinteract.sortKeep.v1';
export const CHOICES = ['keep', 'merge', 'forget', 'later'];
/** Health kinds that bring a memory to the front. */
const FIRST = ['brokenLink', 'duplicate', 'missingPath'];
/** Below this many days of history, "never read" says little. */
const SHORT_DAYS = 30;
const DAY_MS = 86_400_000;

/** A change of the file changes this: a kept memory is then proposed again. */
export const stampOfNode = (n) => `${n.modifiedMs ?? ''}:${n.bytes ?? ''}`;

/** The stored "Keep" choices: id -> { at, stamp }. Anything unreadable counts as none. */
export function readKept(text) {
  try {
    const o = JSON.parse(text ?? '{}');
    if (!o || typeof o !== 'object' || Array.isArray(o)) return {};
    return Object.fromEntries(Object.entries(o).filter(([, v]) => Number.isFinite(v?.at) && typeof v.stamp === 'string'));
  } catch {
    return {};
  }
}

export const isKept = (kept, n, now) => {
  const k = Object.hasOwn(kept, n.id) ? kept[n.id] : null;
  return !!k && k.stamp === stampOfNode(n) && now - k.at < KEEP_DAYS * DAY_MS;
};

/** A new table with `node` kept (or no longer kept); expired entries are dropped on the way. */
export function withKept(kept, node, on, now) {
  const next = Object.fromEntries(Object.entries(kept).filter(([id, v]) => id !== node.id && now - v.at < KEEP_DAYS * DAY_MS));
  if (on) next[node.id] = { at: now, stamp: stampOfNode(node) };
  return next;
}

/**
 * The memories to look at, in order: never read since the application counts; indexes, missing links, kept ones and
 * those already handled are left out. Those with a problem found by memory health come first; then the oldest and
 * heaviest (rank by age plus rank by size).
 */
export function candidates(nodes, health, { kept = {}, skip = new Set(), now = Date.now() } = {}) {
  const list = nodes.filter((n) => !n.ghost && !n.isIndex && !n.recalls && !n.lastRecall && !skip.has(n.id) && !isKept(kept, n, now));
  const rank = (value) => new Map([...list].sort((a, b) => value(a) - value(b) || a.id.localeCompare(b.id)).map((n, i) => [n.id, i]));
  const age = rank((n) => n.modifiedMs ?? Number.MAX_SAFE_INTEGER), size = rank((n) => -(n.bytes ?? 0));
  const flagged = new Map(list.map((n) => [n.id, problemsFor(health, n.id).some((p) => FIRST.includes(p.kind)) ? 0 : 1]));
  return list.sort((a, b) => flagged.get(a.id) - flagged.get(b.id)
    || age.get(a.id) + size.get(a.id) - (age.get(b.id) + size.get(b.id))
    || age.get(a.id) - age.get(b.id));
}

/**
 * Why a memory is proposed, in plain words. `paths`: false while folder names are hidden.
 * `nameOf(id)`: the name of another memory.
 */
export function reasons(node, health, { nameOf = (id) => id, paths = true } = {}, t = EN) {
  const days = health?.coverageDays;
  const out = [days > 0 ? t('sort.why.never', { n: days }) : t('sort.why.neverNew')];
  const same = (a, b) => String(a).replace(/\\/g, '/').toLowerCase() === String(b).replace(/\\/g, '/').toLowerCase();
  for (const p of problemsFor(health, node.id)) {
    if (p.kind === 'brokenLink' && same(p.id, node.id)) out.push(t('sort.why.brokenLink', { x: p.detail }));
    else if (p.kind === 'duplicate') out.push(t('sort.why.duplicate', { x: nameOf(same(p.id, node.id) ? p.other : p.id) }));
    else if (p.kind === 'missingPath' && same(p.id, node.id)) out.push(paths ? t('sort.why.missingPath', { x: p.detail }) : t('sort.why.missingPathHidden'));
  }
  return [...new Set(out)];
}

/** One message for all the choices, or '' when nothing is to be changed. items: { choice, name, path, twins }. */
export function sortMessage(items, { agent = 'claude' } = {}, t = EN) {
  if (!items.some((i) => i.choice === 'merge' || i.choice === 'forget')) return '';
  const lines = [t('sort.msg.intro')];
  for (const choice of ['merge', 'forget', 'keep']) {
    const of = items.filter((i) => i.choice === choice);
    if (!of.length) continue;
    lines.push('', `## ${t(`sort.msg.${choice}`)}`);
    for (const i of of) {
      lines.push(`- \`${i.name}\` (${i.path})`);
      if (choice === 'merge') lines.push(`  ${i.twins?.length ? t('act.twins', { x: i.twins.join(', ') }) : t('act.noTwins')}`);
    }
  }
  if (agent !== 'claude') lines.push('', t('clean.format'));
  lines.push('', t('sort.msg.rule'));
  return lines.join('\n');
}

/**
 * The block of the Memory tab, built in `root`.
 * deps: { t, lang(), names() -> 'all'|'projects'|'none', data() -> { nodes, projects, health } | null, agents(),
 *         store: { get(k), set(k, v) }, copy(text) -> promise, toast(text), onOpen(id) }
 */
export function createMemorySort(root, deps) {
  const t = (k, v) => deps.t(k, v);
  const el = (tag, cls, text) => { const e = document.createElement(tag); if (cls) e.className = cls; if (text != null) e.textContent = text; return e; };
  const handled = new Set();   // looked at since the application started: not shown twice
  let batch = null;            // ids on screen; null: closed
  const choices = new Map();   // id -> choice, for the batch on screen
  let manual = '';             // the message, when the clipboard refused it
  let shown = null, foot = null;

  const kept = () => readKept(deps.store.get(KEEP_KEY));
  const waiting = (d) => candidates(d.nodes, d.health, { kept: kept(), skip: new Set([...handled, ...(batch ?? [])]) });
  const items = (d) => (batch ?? []).map((id) => d.nodes.find((n) => n.id === id)).filter(Boolean);
  const nodeName = (d, id) => { const n = d.nodes.find((x) => x.id === id); return n?.name || String(id).split(/[\\/]/).pop().replace(/\.md$/i, ''); };

  function button(cls, text, key, onClick) {
    const b = el('button', cls, text);
    b.type = 'button';
    b.dataset.k = key;
    b.addEventListener('click', onClick);
    return b;
  }

  function start() {
    const d = deps.data();
    if (!d) return;
    for (const id of batch ?? []) handled.add(id);
    batch = null;
    batch = waiting(d).slice(0, BATCH).map((n) => n.id);
    choices.clear();
    manual = '';
    render();
    root.querySelector('.ms-title')?.focus();
    root.scrollIntoView?.({ block: 'start' });
  }
  function close() {
    // what was decided is not shown again; the rest comes back next time
    for (const id of choices.keys()) handled.add(id);
    batch = null;
    choices.clear();
    manual = '';
    render();
    root.querySelector('button')?.focus();
  }
  function choose(node, choice) {
    const now = Date.now();
    if (choice === 'keep' || choices.get(node.id) === 'keep') {
      deps.store.set(KEEP_KEY, JSON.stringify(withKept(kept(), node, choice === 'keep', now)));
    }
    choices.set(node.id, choice);
    manual = '';
    for (const b of root.querySelectorAll('.ms-choice')) {
      if (b.dataset.id !== node.id) continue;
      const on = b.dataset.choice === choice;
      b.classList.toggle('is-on', on);
      b.setAttribute('aria-pressed', String(on));
    }
    renderFoot();
  }

  async function prepare(agent) {
    const d = deps.data();
    const list = items(d).map((n) => ({ choice: choices.get(n.id), name: n.name || nodeName(d, n.id), path: n.id, twins: twinsOf(d.health, n.id) }));
    const text = sortMessage(list, { agent }, t);
    try {
      await deps.copy(text);
      manual = '';
      deps.toast(t('msg.copied', { x: agent ? agentName(agent) : t('health.anyAi') }));
    } catch {
      manual = text;
    }
    renderFoot();
    const ta = foot.querySelector('textarea');
    if (ta) { ta.focus(); ta.select(); }
  }

  /** What changes with each choice: the message button and the progress line. */
  function renderFoot() {
    const d = deps.data();
    if (!d || !foot) return;
    const held = foot.contains(document.activeElement) ? document.activeElement.dataset.k : null;
    const list = items(d), agents = deps.agents(), agent = targetOf(agents, askedAgent.get());
    const changes = list.some((n) => ['merge', 'forget'].includes(choices.get(n.id)));
    const decided = list.filter((n) => choices.has(n.id)).length;
    const more = waiting(d).length;
    const out = [];
    const line = el('p', 'ms-progress', `${t('sort.decided', { n: decided, x: list.length })} ${more ? t('sort.more', { n: more }) : t('sort.noMore')}`);
    line.setAttribute('role', 'status');
    out.push(line);
    if (changes) {
      if (agents.length > 1) {
        const who = el('div', 'ms-row');
        who.append(el('span', 'mc-muted', t('health.for')), ...agents.map((a) => {
          const b = button(`mc-btn${a === agent ? ' is-on' : ''}`, agentName(a), `ai:${a}`, () => { askedAgent.set(a); manual = ''; renderFoot(); });
          b.setAttribute('aria-pressed', String(a === agent));
          return b;
        }));
        out.push(who);
      }
      out.push(button('mc-btn is-accent ms-go', t('sort.prepare'), 'prepare', () => prepare(agent)),
        el('p', 'mc-muted ms-hint', t('act.hint', { x: agent ? agentName(agent) : t('health.anyAi') })));
    } else if (decided) {
      out.push(el('p', 'mc-muted ms-hint', t('sort.nothingToAsk')));
    }
    if (manual) {
      const ta = el('textarea', 'ms-fallback');
      ta.readOnly = true;
      ta.rows = 8;
      ta.value = manual;
      out.push(el('p', 'ms-warn', t('health.copyFailed')), ta);
    }
    const row = el('div', 'ms-row');
    if (more) row.append(button('mc-btn', t('sort.next', { n: Math.min(BATCH, more) }), 'next', start));
    row.append(button('mc-btn', t('sort.close'), 'close', close));
    out.push(row);
    foot.replaceChildren(...out);
    if (held) foot.querySelector(`[data-k="${CSS.escape(held)}"]`)?.focus({ preventScroll: true });
  }

  function card(d, node) {
    const li = el('li', 'ms-card');
    li.style.setProperty('--dot', `var(--${node.colorKey})`);
    const names = deps.names();
    const project = names === 'none' ? null : d.projects.find((p) => p.slug === node.project)?.label ?? node.project;
    const name = button('ms-name', node.name || nodeName(d, node.id), `name:${node.id}`, () => deps.onOpen(node.id));
    name.title = t('sort.open');
    const age = node.modifiedMs == null ? t('sort.ageUnknown') : t('sort.age', { x: timeAgo(node.modifiedMs, Date.now(), t) });
    const why = el('ul', 'ms-why');
    why.append(...reasons(node, d.health, { nameOf: (id) => nodeName(d, id), paths: names === 'all' }, t).map((r) => el('li', null, r)));
    const row = el('div', 'ms-row');
    row.setAttribute('role', 'group');
    row.setAttribute('aria-label', node.name || nodeName(d, node.id));
    row.append(...CHOICES.map((c) => {
      const on = choices.get(node.id) === c;
      const b = button(`mc-btn ms-choice${on ? ' is-on' : ''}`, t(`sort.${c}`), `${c}:${node.id}`, () => choose(node, c));
      b.title = t(`sort.${c}Title`);
      b.dataset.id = node.id;
      b.dataset.choice = c;
      b.setAttribute('aria-pressed', String(on));
      return b;
    }));
    li.append(name, el('p', 'ms-meta', [project, sizeText(node.bytes ?? 0, deps.lang()), age].filter(Boolean).join(' · ')),
      el('p', 'ms-desc', node.description || t('sort.noDesc')), why, row);
    return li;
  }

  function render() {
    const d = deps.data();
    if (!d) return;
    const list = items(d), more = waiting(d);
    // drawn again only when something visible changed: focus and reading place stay
    const key = JSON.stringify([deps.lang(), deps.names(), deps.agents(), !!batch, list.map((n) => [n.id, n.name, n.description, n.bytes, n.modifiedMs, n.project, reasons(n, d.health)]), more.length]);
    if (key === shown) return;
    shown = key;
    const held = root.contains(document.activeElement) ? document.activeElement.dataset.k : null;
    foot = null;
    if (!batch) {
      root.replaceChildren(more.length
        ? button('mc-btn ms-entry', t('sort.start', { n: Math.min(BATCH, more.length) }), 'start', start)
        : el('p', 'mc-muted ms-empty', t('sort.empty')));
    } else {
      const title = el('h2', 'ms-title', t('sort.title'));
      title.tabIndex = -1;
      title.dataset.k = 'title';
      const box = el('div', 'ms-box');
      box.append(title);
      if (list.length) {
        box.append(el('p', 'mc-muted ms-hint', t('sort.honest')));
        if (d.health && d.health.coverageDays < SHORT_DAYS) box.append(el('p', 'ms-warn', t('sort.short', { n: d.health.coverageDays })));
        const ul = el('ul', 'ms-list');
        ul.append(...list.map((n) => card(d, n)));
        foot = el('div', 'ms-foot');
        box.append(ul, foot);
      } else {
        box.append(el('p', 'mc-muted ms-empty', t('sort.empty')), button('mc-btn', t('sort.close'), 'close', close));
      }
      root.replaceChildren(box);
      renderFoot();
    }
    if (held) root.querySelector(`[data-k="${CSS.escape(held)}"]`)?.focus({ preventScroll: true });
  }

  // Esc closes the sorting and nothing else (the window's own Esc would leave the view).
  root.addEventListener('keydown', (e) => {
    if (e.key !== 'Escape' || !batch) return;
    e.preventDefault();
    e.stopPropagation();
    close();
  });

  return { refresh: render };
}
