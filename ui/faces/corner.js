// Corner window, Faces mode: one face per live session, side by side (4 per row, then wrap).
// All text goes through textContent.
import { mountFace, faceFor } from './catalog.js';
import { paintBadges } from './card.js';
import { displayNames, paintAgent } from './agent.js';
import { detailText } from './control.js';
import { paintVerdict } from '../verdict.js';
import { paintLoop } from '../looping.js';
import { paintDanger } from '../danger.js';

/** Sessions (already sorted) + settings -> what to draw. Same-folder sessions get ` · <end of id>`. */
export function cornerModel(sessions, settings) {
  const list = sessions ?? [];
  if (!list.length) {
    return [{ id: '', face: faceFor('', settings), name: 'No session', state: 'sleep', detail: '', subagents: 0, urgent: false }];
  }
  const names = displayNames(list);
  return list.map((s) => ({
    id: s.id,
    face: faceFor(s.folder, settings),
    name: names.get(s.id),
    state: s.state,
    detail: s.detail ?? '',
    subagents: s.subagents ?? 0,
    urgent: s.state === 'wait' || s.state === 'error',
    verdict: s.verdict ?? null,
    looping: s.looping ?? null,
    danger: s.danger ?? [],
  }));
}

/** Keep one mounted face per id (remount only when its face changed); drop the sessions that left.
 *  `mounted` is a Map(id -> { key, cell, handle, name, detail }) owned by the caller. */
export function renderCorner(box, model, mounted, opts = {}) {
  const ids = new Set(model.map((e) => e.id));
  for (const [id, m] of mounted) {
    if (!ids.has(id)) { m.handle.dispose(); m.cell.remove(); mounted.delete(id); }
  }
  box.style.setProperty('--cols', String(Math.min(Math.max(model.length, 1), 4)));
  model.forEach((e, i) => {
    let m = mounted.get(e.id);
    if (m && m.key !== e.face) { m.handle.dispose(); m.cell.remove(); mounted.delete(e.id); m = undefined; }
    if (!m) {
      const cell = document.createElement('div'); cell.className = 'corner-cell';
      const host = document.createElement('div');
      const name = document.createElement('div'); name.className = 'corner-name';
      const detail = document.createElement('div'); detail.className = 'corner-detail';
      cell.append(host, paintAgent(document.createElement('div'), e.id), name, detail);
      const handle = mountFace(host, e.face);
      m = { key: e.face, cell, handle, name, detail, id: e.id };
      mounted.set(e.id, m);
    }
    m.cell.classList.toggle('is-urgent', e.urgent);
    m.cell.dataset.id = e.id;
    paintBadges(m.cell, opts.badges?.get(e.id), opts.t);
    paintVerdict(m.cell, e, opts.t);
    paintLoop(m.cell, e, opts.t);
    paintDanger(m.cell, e, opts.t);
    m.name.textContent = e.name; m.name.title = e.name;
    const detail = detailText(e.detail, opts.t);
    m.detail.textContent = detail; m.detail.title = detail;
    m.handle.set(e.state, e.subagents);
    if (box.children[i] !== m.cell) box.insertBefore(m.cell, box.children[i] ?? null);
  });
}
