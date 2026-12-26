// Faces as a control post, DOM part: badges on the tiles and the session detail card.
// Pure data comes from control.js. All text goes through textContent.
import { cardModel } from './control.js';
import { displayNames, paintAgent } from './agent.js';
import { createT } from '../i18n.js';
import { verdictBlock } from '../verdict.js';
import { loopBlock } from '../looping.js';
import { dangerBlock } from '../danger.js';

const EN = createT('en');
const MAX_CLASHES = 3;   // shared files spelled out in the card

const node = (tag, cls, text) => { const n = document.createElement(tag); if (cls) n.className = cls; if (text != null) n.textContent = text; return n; };

/** Wait timer + context warning as small pills on a tile (`b` = one entry of control.badges, or undefined). */
export function paintBadges(cell, b, t = EN) {
  let box = cell.querySelector(':scope > .ctl-badges');
  if (!box) {
    box = node('div', 'ctl-badges');
    box.append(node('span', 'ctl-wait'), node('span', 'ctl-ctx'), node('span', 'ctl-issues'), node('span', 'ctl-clash'));
    cell.append(box);
  }
  const [wait, ctx, issues, clash] = box.children;
  const waiting = b?.wait != null;
  cell.classList.toggle('is-wait', waiting);
  wait.hidden = !waiting;
  wait.textContent = waiting ? (b.wait ? t('card.waitingFor', { x: b.wait }) : t('card.waiting')) : '';
  cell.classList.toggle('is-ctx-warn', b?.ctx?.level === 'warn');   // the face sweats
  cell.classList.toggle('is-ctx-crit', b?.ctx?.level === 'crit');
  ctx.hidden = !b?.ctx;
  ctx.className = `ctl-ctx${b?.ctx ? ` is-${b.ctx.level}` : ''}`;
  ctx.textContent = b?.ctx ? `${b.ctx.pct} %` : '';
  ctx.title = b?.ctx ? b.ctx.text : '';
  const n = b?.issues ?? 0;
  issues.hidden = n <= 0;
  issues.textContent = n > 0 ? t('card.issues', { n }) : '';
  issues.title = n > 0 ? t('card.issuesTitle') : '';
  clash.hidden = !b?.clashes;
  clash.textContent = b?.clashes ? t('card.clash') : '';
}

/**
 * The detail card. `host` is any positioned element; api: { openFolder(id), copy(text), goTo(id) } return promises;
 * without `goTo` there is no button for it, nor without `undo(id)`, which shows the files the session changed.
 * `seen(id, upto)`: see danger.js. `tools()` and `runTool(id, folder)`: see verdict.js. `handOver(session)`: see handover.js.
 * `rulesLine(session, note)`: see rules-panel.js. `opts.t()` gives the current language's strings.
 * show(id) opens it; update({ sessions, ctx }) refreshes it (closes it when the session has left).
 */
export function createCard(host, api, opts = {}) {
  const t = (key, vars) => (opts.t?.() ?? EN)(key, vars);
  const el = node('div', 'ctl-card'); el.hidden = true;
  el.setAttribute('role', 'dialog');
  host.append(el);
  let id = null, sessions = [], ctx = new Map(), msg = '';
  let lastFocus = null;

  const row = (label, value) => { const r = node('div', 'ctl-row'); r.append(node('span', 'ctl-k', label), node('span', 'ctl-v', value)); return r; };

  function render(now = Date.now()) {
    if (id == null) { el.hidden = true; return; }
    const s = sessions.find((x) => x.id === id);
    if (!s) { hide(); return; }
    const names = displayNames(sessions);
    const m = cardModel({ ...s, name: names.get(id) }, ctx.get(id), now, t, names);
    el.setAttribute('aria-label', t('card.title'));
    const focused = el.contains(document.activeElement) ? document.activeElement.dataset.act : null;   // the redraw replaces the buttons
    const scrolled = el.scrollTop;
    el.replaceChildren();
    const head = node('div', 'ctl-head');
    const title = node('div', 'ctl-title', m.title); title.title = m.title;
    const close = node('button', 'ctl-x', '×'); close.type = 'button'; close.dataset.act = 'close'; close.setAttribute('aria-label', t('recap.close')); close.addEventListener('click', hide);
    head.append(title, paintAgent(node('span'), id), close);
    const state = node('div', `ctl-state is-${m.state}`, `${t(`state.${m.state}`)}${m.waiting ? ` · ${m.waiting}` : ''}`);
    el.append(head, state);
    const danger = dangerBlock(s, api, note, t, now);
    if (danger) el.append(danger);
    const loop = loopBlock(s, api, note, t);
    if (loop) el.append(loop);
    const verdict = verdictBlock(s, api, note, t);
    if (verdict) el.append(verdict);
    const rules = api.rulesLine?.(s, note);
    if (rules) el.append(rules);
    const hand = api.handOver ? node('button', 'mc-btn ho-open', t('handover.open')) : null;
    if (hand) { hand.type = 'button'; hand.dataset.act = 'handover'; hand.title = t('handover.openTitle'); hand.addEventListener('click', () => api.handOver(s)); }
    if (m.warning) el.append(node('div', `ctl-warn is-${m.warning.level}`, m.warning.text));
    if (hand && m.warning) { hand.classList.add('is-urgent', `is-${m.warning.level}`); el.append(hand); }   // the context is nearly full: now is the time
    for (const text of m.clashes.slice(0, MAX_CLASHES)) el.append(node('div', 'ctl-warn is-warn', text));
    if (m.clashes.length > MAX_CLASHES) el.append(node('div', 'ctl-warn is-warn', t('card.clashMore', { n: m.clashes.length - MAX_CLASHES })));
    const folder = row(t('card.folder'), m.folder || t('card.unknown')); folder.querySelector('.ctl-v').title = m.folder;
    if (m.waiting != null && m.activity) el.append(node('div', 'ctl-why', m.activity));
    el.append(folder);
    if (m.waiting == null) el.append(row(t('card.lastTool'), m.activity || t('card.none')));
    el.append(row(t('card.subagents'), String(m.subagents)));
    if (m.showContext) el.append(row(t('card.context'), m.context ?? t('card.noReading')));
    const acts = node('div', 'ctl-actions');
    const open = node('button', 'mc-btn', t('card.openFolder')); open.type = 'button'; open.dataset.act = 'folder'; open.disabled = !m.canOpenFolder;
    open.title = t(m.canOpenFolder ? 'card.openFolderTitle' : 'card.noFolder');
    open.addEventListener('click', () => api.openFolder(m.sessionId).then(() => note(t('card.opened')), (e) => note(t('card.cannotOpen', { x: e?.message ?? e }))));
    const copy = node('button', 'mc-btn', t('card.copyId')); copy.type = 'button'; copy.dataset.act = 'copy'; copy.title = m.copyId;
    copy.addEventListener('click', () => api.copy(m.copyId).then(() => note(t('card.copied')), () => note(t('card.cannotCopy'))));
    if (api.goTo && m.canGo) {
      const go = node('button', 'mc-btn ctl-go', t('card.go')); go.type = 'button'; go.dataset.act = 'go'; go.title = t('card.goTitle');
      go.addEventListener('click', () => api.goTo(m.sessionId).then(() => note(t('card.went')), (e) => {
        const why = String(e?.message ?? e);
        note(why === 'not_in_app' ? t('card.notInApp') : t('card.cannotOpen', { x: why }));
      }));
      acts.append(go);
    }
    if (hand && !m.warning) acts.append(hand);
    acts.append(open, copy);
    if (api.undo) {
      const undo = node('button', 'mc-btn', t('card.undo')); undo.type = 'button'; undo.dataset.act = 'undo'; undo.title = t('card.undoTitle');
      undo.addEventListener('click', () => api.undo(m.sessionId));
      acts.append(undo);
    }
    el.append(acts);
    const status = node('div', 'ctl-msg', msg); status.setAttribute('role', 'status'); el.append(status);
    el.hidden = false;
    el.scrollTop = scrolled;
    if (focused) el.querySelector(`[data-act="${focused}"]`)?.focus();
  }
  function note(text) { msg = text; const n = el.querySelector('.ctl-msg'); if (n) n.textContent = text; }
  function hide() { id = null; msg = ''; el.hidden = true; el.replaceChildren(); lastFocus?.focus?.(); lastFocus = null; }

  document.addEventListener('keydown', (e) => { if (e.key === 'Escape' && id != null) hide(); });

  return {
    get isOpen() { return id != null; },
    show(next) { lastFocus = document.activeElement; id = next; msg = ''; render(); el.querySelector('.ctl-x')?.focus(); },
    hide,
    update(next, now) {
      if (next.sessions) sessions = next.sessions;
      if (next.ctx) ctx = next.ctx;
      if (id != null) render(now);
    },
  };
}

/** Clipboard write that also works where the async API is refused. */
export async function copyText(text) {
  try { await navigator.clipboard.writeText(text); return; } catch { /* fall through */ }
  const t = document.createElement('textarea'); t.value = text; t.style.position = 'fixed'; t.style.opacity = '0';
  document.body.append(t); t.select();
  const ok = document.execCommand('copy'); t.remove();
  if (!ok) throw new Error('clipboard refused');
}
