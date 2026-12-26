// Faces board of the full window: one draggable tile per live session, positions saved per project folder.
// boardLayout / toFraction / tileKey are pure (tested); createFacesBoard is the DOM part.
// Positions are fractions (0..1) of the board's free range (board size minus tile size), so they survive
// window resizes and a tile can always reach every edge. All text goes through textContent.
import { mountFace, normFolder } from './faces/catalog.js';
import { cornerModel } from './faces/corner.js';
import { paintBadges } from './faces/card.js';
import { detailText } from './faces/control.js';
import { createT } from './i18n.js';
import { paintAgent } from './faces/agent.js';
import { paintVerdict } from './verdict.js';
import { paintLoop } from './looping.js';
import { paintDanger } from './danger.js';

export const TILE = { w: 128, h: 150 };
const GAP = 12;
const clamp01 = (v) => Math.min(1, Math.max(0, v));
const maxPx = (size, tile) => ({ x: Math.max(0, size.w - tile.w), y: Math.max(0, size.h - tile.h) });
const validFrac = (p) => !!p && Number.isFinite(p.x) && Number.isFinite(p.y);

/** Settings key of a project folder (same normalization as the faces setting). */
export const tileKey = normFolder;

/** Pixel position (top-left of the tile) -> fraction of the free range, clamped to 0..1. */
export function toFraction(px, size, tile = TILE) {
  const m = maxPx(size, tile);
  return { x: m.x ? clamp01(px.x / m.x) : 0, y: m.y ? clamp01(px.y / m.y) : 0 };
}

const toPx = (f, size, tile) => {
  const m = maxPx(size, tile);
  return { x: Math.round(clamp01(f.x) * m.x), y: Math.round(clamp01(f.y) * m.y) };
};
const hit = (a, b, tile) => a.x < b.x + tile.w && b.x < a.x + tile.w && a.y < b.y + tile.h && b.y < a.y + tile.h;

/**
 * Sessions + settings + board size -> one entry per tile: cornerModel fields plus
 * { key, x, y, placed } (px). `overrides` (session id -> fraction) are this window's own drags and win over
 * the saved position. A saved position belongs to one session per folder (the first, or the dragged one);
 * the others, and every session without one, take the first free grid slot from the top-left.
 */
export function boardLayout(sessions, settings, size, tile = TILE, overrides = {}) {
  const list = sessions ?? [];
  const model = cornerModel(list, settings);
  if (!list.length) return [{ ...model[0], name: 'No active session', key: '', x: GAP, y: GAP, placed: false }];
  const saved = settings?.faceTiles ?? {};
  const out = model.map((e, i) => ({ ...e, key: tileKey(list[i].folder), x: 0, y: 0, placed: false }));
  const claimed = new Set();
  const put = (e, frac) => { Object.assign(e, toPx(frac, size, tile), { placed: true }); };
  for (const e of out) {   // own drags first: they own their folder's saved spot
    if (validFrac(overrides[e.id])) { put(e, overrides[e.id]); if (e.key) claimed.add(e.key); }
  }
  for (const e of out) {
    if (e.placed || !e.key || claimed.has(e.key) || !Object.hasOwn(saved, e.key) || !validFrac(saved[e.key])) continue;
    put(e, saved[e.key]); claimed.add(e.key);
  }
  const m = maxPx(size, tile);
  const cols = Math.max(1, Math.floor((size.w - GAP) / (tile.w + GAP)));
  const placed = out.filter((e) => e.placed);
  for (const e of out) {
    if (e.placed) continue;
    for (let slot = 0; ; slot++) {
      const at = { x: GAP + (slot % cols) * (tile.w + GAP), y: GAP + Math.floor(slot / cols) * (tile.h + GAP) };
      const cand = { x: Math.min(at.x, m.x), y: Math.min(at.y, m.y) };
      if (!placed.some((p) => hit(cand, p, tile)) || slot > 400) { e.x = cand.x; e.y = cand.y; break; }
    }
    placed.push(e);
  }
  return out;
}

const DRAG_PX = 4;
/** Pointer travel since the press, in px: a shorter one is a click made by an unsteady hand. */
export const isDrag = (dx, dy) => Math.hypot(dx, dy) >= DRAG_PX;

const node = (tag, cls) => { const n = document.createElement(tag); if (cls) n.className = cls; return n; };

/**
 * `box` is the (empty) board element. api: { moveTile(folder, frac), clearTiles() } return promises; saved
 * positions come back through update({ settings }). show(false) disposes every face (nothing animates).
 */
export function createFacesBoard(box, api) {
  let sessions = [], settings = null, visible = false, badges = null;
  const tiles = new Map();      // session id -> { key (face), el, handle, name, detail }
  const overrides = {};         // session id -> fraction dropped in this window
  let drag = null;
  const tr = api.t ?? createT('en');
  const arrange = node('button', 'mc-btn fb-arrange');
  arrange.type = 'button';
  arrange.addEventListener('click', () => {
    for (const k of Object.keys(overrides)) delete overrides[k];
    api.clearTiles();
    render();
  });

  const size = () => ({ w: box.clientWidth, h: box.clientHeight });
  /** The pressed tile can go away under the pointer: its pointerup never comes, so the press ends here. */
  const dropTile = (id, t) => {
    t.handle.dispose(); t.el.remove(); tiles.delete(id);
    if (drag?.el === t.el) drag = null;
  };
  const clearTiles = () => { for (const t of tiles.values()) { t.handle.dispose(); t.el.remove(); } tiles.clear(); };

  function makeTile(id) {
    const el = node('div', 'fb-tile');
    const host = node('div', 'fb-face');
    const name = node('div', 'fb-name');
    const detail = node('div', 'fb-detail');
    el.append(host, paintAgent(node('div'), id), name, detail);
    if (id) el.addEventListener('pointerdown', (ev) => startDrag(ev, id, el));
    return { el, host, name, detail };
  }

  function startDrag(ev, id, el) {
    if (ev.button !== 0 || drag) return;
    const b = box.getBoundingClientRect();
    drag = { id, el, dx: ev.clientX - b.left - el.offsetLeft, dy: ev.clientY - b.top - el.offsetTop, x0: ev.clientX, y0: ev.clientY, pid: ev.pointerId, moved: false };
    el.setPointerCapture?.(ev.pointerId);
    el.classList.add('is-dragging');
    el.addEventListener('pointermove', onMove);
    el.addEventListener('pointerup', endDrag);
    el.addEventListener('pointercancel', endDrag);
    ev.preventDefault();
  }
  const clampPx = (x, y) => { const m = maxPx(size(), TILE); return { x: Math.min(Math.max(0, x), m.x), y: Math.min(Math.max(0, y), m.y) }; };
  function onMove(ev) {
    if (!drag || ev.pointerId !== drag.pid) return;
    if (!drag.moved && !isDrag(ev.clientX - drag.x0, ev.clientY - drag.y0)) return;
    const b = box.getBoundingClientRect();
    const p = clampPx(ev.clientX - b.left - drag.dx, ev.clientY - b.top - drag.dy);
    drag.el.style.left = p.x + 'px'; drag.el.style.top = p.y + 'px';
    drag.moved = true;
  }
  function endDrag(ev) {
    if (!drag || ev.pointerId !== drag.pid) return;
    const d = drag; drag = null;
    d.el.releasePointerCapture?.(d.pid);
    d.el.classList.remove('is-dragging');
    d.el.removeEventListener('pointermove', onMove);
    d.el.removeEventListener('pointerup', endDrag);
    d.el.removeEventListener('pointercancel', endDrag);
    if (!d.moved && ev.type === 'pointerup') api.pick?.(d.id);   // a click, not a drag: the detail card
    if (d.moved && ev.type === 'pointerup') {
      const frac = toFraction({ x: d.el.offsetLeft, y: d.el.offsetTop }, size(), TILE);
      overrides[d.id] = frac;
      const s = sessions.find((x) => x.id === d.id);
      if (s && tileKey(s.folder)) api.moveTile(s.folder, frac);
    }
    render();
  }

  function render() {
    arrange.textContent = tr('board.arrange'); arrange.title = tr('board.arrangeTitle');
    if (!visible || !settings) return;
    const sz = size();
    if (!sz.w || !sz.h) return;      // not laid out yet: the ResizeObserver calls back
    const ids = new Set(sessions.map((s) => s.id));
    for (const id of Object.keys(overrides)) if (!ids.has(id)) delete overrides[id];
    const layout = boardLayout(sessions, settings, sz, TILE, overrides);
    const live = new Set(layout.map((e) => e.id));
    for (const [id, t] of tiles) if (!live.has(id)) dropTile(id, t);
    for (const e of layout) {
      let t = tiles.get(e.id);
      if (t && t.key !== e.face) { dropTile(e.id, t); t = undefined; }
      if (!t) {
        t = makeTile(e.id);
        t.handle = mountFace(t.host, e.face); t.key = e.face;
        tiles.set(e.id, t);
        box.insertBefore(t.el, arrange);
      }
      t.el.classList.toggle('is-urgent', e.urgent);
      paintBadges(t.el, badges?.get(e.id), api.t);
      paintVerdict(t.el, e, api.t);
      paintLoop(t.el, e, api.t);
      paintDanger(t.el, e, api.t);
      t.name.textContent = e.name; t.name.title = e.name;
      const detail = detailText(e.detail, api.t);
      t.detail.textContent = detail; t.detail.title = detail;
      t.handle.set(e.state, e.subagents);
      if (drag?.id !== e.id) { t.el.style.left = e.x + 'px'; t.el.style.top = e.y + 'px'; }
    }
  }

  box.append(arrange);
  if (typeof ResizeObserver !== 'undefined') new ResizeObserver(() => render()).observe(box);

  return {
    update(next) {
      if (next.sessions) sessions = next.sessions;
      if (next.settings) settings = next.settings;
      if (next.badges !== undefined) badges = next.badges;
      render();
    },
    /** Faces live only while the board is shown. */
    show(on) {
      visible = !!on;
      if (visible) render(); else { drag = null; clearTiles(); }
    },
  };
}
