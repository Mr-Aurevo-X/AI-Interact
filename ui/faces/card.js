// Faces as a control post, DOM part: badges on the tiles and the session detail card.
// Pure data comes from control.js. All text goes through textContent.
import { cardModel } from './control.js';
import { displayNames, paintAgent } from './agent.js';

const node = (tag, cls, text) => { const n = document.createElement(tag); if (cls) n.className = cls; if (text != null) n.textContent = text; return n; };

/** Wait timer + context warning as small pills on a tile (`b` = one entry of control.badges, or undefined). */
export function paintBadges(cell, b) {
  let box = cell.querySelector(':scope > .ctl-badges');
  if (!box) {
    box = node('div', 'ctl-badges');
    box.append(node('span', 'ctl-wait'), node('span', 'ctl-ctx'), node('span', 'ctl-issues'));
    cell.append(box);
  }
  const [wait, ctx, issues] = box.children;
  const waiting = b?.wait != null;
  cell.classList.toggle('is-wait', waiting);
  wait.hidden = !waiting;
  wait.textContent = waiting ? (b.wait ? `Waiting ${b.wait}` : 'Waiting') : '';
  ctx.hidden = !b?.ctx;
  ctx.className = `ctl-ctx${b?.ctx ? ` is-${b.ctx.level}` : ''}`;
  ctx.textContent = b?.ctx ? `${b.ctx.pct} %` : '';
  ctx.title = b?.ctx ? b.ctx.text : '';
  const n = b?.issues ?? 0;
  issues.hidden = n <= 0;
  issues.textContent = n > 0 ? `${n} issue${n === 1 ? '' : 's'}` : '';
  issues.title = n > 0 ? 'Findings from the last tool runs on this session (Tools page)' : '';
}

/**
 * The detail card. `host` is any positioned element; api: { openFolder(id), copy(text) } return promises.
 * show(id) opens it; update({ sessions, ctx }) refreshes it (closes it when the session has left).
 */
export function createCard(host, api) {
  const el = node('div', 'ctl-card'); el.hidden = true;
  el.setAttribute('role', 'dialog'); el.setAttribute('aria-label', 'Session details');
  host.append(el);
  let id = null, sessions = [], ctx = new Map(), msg = '';
  let lastFocus = null;

  const row = (label, value) => { const r = node('div', 'ctl-row'); r.append(node('span', 'ctl-k', label), node('span', 'ctl-v', value)); return r; };

  function render(now = Date.now()) {
    if (id == null) { el.hidden = true; return; }
    const s = sessions.find((x) => x.id === id);
    if (!s) { hide(); return; }
    const m = cardModel({ ...s, name: displayNames(sessions).get(id) }, ctx.get(id), now);
    el.replaceChildren();
    const head = node('div', 'ctl-head');
    const title = node('div', 'ctl-title', m.title); title.title = m.title;
    const close = node('button', 'ctl-x', '×'); close.type = 'button'; close.setAttribute('aria-label', 'Close'); close.addEventListener('click', hide);
    head.append(title, paintAgent(node('span'), id), close);
    const state = node('div', `ctl-state is-${m.state}`, m.waiting != null ? `waiting for you${m.waiting ? ` · ${m.waiting}` : ''}` : m.state);
    el.append(head, state);
    if (m.warning) el.append(node('div', `ctl-warn is-${m.warning.level}`, m.warning.text));
    const folder = row('Folder', m.folder || 'unknown'); folder.querySelector('.ctl-v').title = m.folder;
    el.append(folder, row('Last tool', m.activity || 'none yet'), row('Sub-agents', String(m.subagents)));
    if (m.showContext) el.append(row('Context', m.context ?? 'no reading yet'));
    const acts = node('div', 'ctl-actions');
    const open = node('button', 'mc-btn', 'Open folder'); open.type = 'button'; open.disabled = !m.canOpenFolder;
    open.title = m.canOpenFolder ? 'Open the project folder in Explorer' : 'This session has no project folder';
    open.addEventListener('click', () => api.openFolder(m.sessionId).then(() => note('Folder opened'), (e) => note(`Cannot open: ${e?.message ?? e}`)));
    const copy = node('button', 'mc-btn', 'Copy session id'); copy.type = 'button'; copy.title = m.copyId;
    copy.addEventListener('click', () => api.copy(m.copyId).then(() => note('Session id copied'), () => note('Cannot copy')));
    acts.append(open, copy);
    el.append(acts);
    const status = node('div', 'ctl-msg', msg); status.setAttribute('role', 'status'); el.append(status);
    el.hidden = false;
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
