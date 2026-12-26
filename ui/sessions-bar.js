// Bottom bar of the full window: one small chip per live session (pixel face, name, agent, state),
// from the same face state as the Faces tab and board (get_faces / mem://faces).
// Faces live only while the bar is shown (show(false): disposed, nothing animates). All text via textContent.
import { mountFace } from './faces/catalog.js';
import { cornerModel } from './faces/corner.js';
import { detailText } from './faces/control.js';
import { displayNames, paintAgent, withAgent } from './faces/agent.js';

/**
 * @param {HTMLElement} box   chip container
 * @param {{ t: (k: string, v?: object) => string, onPick?: (id: string) => void }} opts
 */
export function createSessionBar(box, { t, onPick = () => {} }) {
  let sessions = [], settings = null, visible = true;
  const mounted = new Map();   // id -> { key, chip, host, handle, name, state }

  function clear() {
    for (const m of mounted.values()) { m.handle.dispose(); m.chip.remove(); }
    mounted.clear();
    box.replaceChildren();
  }

  function render() {
    if (!visible) return;
    if (!sessions.length) {
      clear();
      const none = document.createElement('span');
      none.className = 'mc-sbar-none';
      none.textContent = t('bar.none');
      box.append(none);
      return;
    }
    box.querySelector('.mc-sbar-none')?.remove();
    const model = cornerModel(sessions, settings);
    const ids = new Set(model.map((e) => e.id));
    for (const [id, m] of mounted) if (!ids.has(id)) { m.handle.dispose(); m.chip.remove(); mounted.delete(id); }
    model.forEach((e, i) => {
      let m = mounted.get(e.id);
      if (m && m.key !== e.face) { m.handle.dispose(); m.chip.remove(); mounted.delete(e.id); m = undefined; }
      if (!m) {
        const chip = document.createElement('button');
        chip.type = 'button';
        chip.className = 'mc-schip';
        const host = document.createElement('span');
        host.className = 'mc-sface';
        const text = document.createElement('span');
        text.className = 'mc-stext';
        const name = document.createElement('b');
        const state = document.createElement('small');
        const line = document.createElement('span');
        line.className = 'mc-sline';
        line.append(paintAgent(document.createElement('span'), e.id), state);
        text.append(name, line);
        chip.append(host, text);
        chip.addEventListener('click', () => onPick(e.id));
        m = { key: e.face, chip, handle: mountFace(host, e.face), name, state };
        mounted.set(e.id, m);
      }
      const word = t(`state.${e.state}`);
      m.chip.dataset.state = e.state;
      m.chip.classList.toggle('is-urgent', e.urgent);
      m.name.textContent = e.name;
      m.state.textContent = word;
      m.chip.title = [withAgent(e.id, e.name), word, detailText(e.detail, t)].filter(Boolean).join(' · ');
      m.handle.set(e.state, e.subagents);
      if (box.children[i] !== m.chip) box.insertBefore(m.chip, box.children[i] ?? null);
    });
  }

  return {
    update(next = {}) {
      if (next.sessions) sessions = next.sessions;
      if ('settings' in next) settings = next.settings;
      render();
    },
    /** Name of a live session by its full id, as the chips show it. */
    nameOf(id) { return displayNames(sessions).get(id) ?? null; },
    count: () => sessions.length,
    sessions: () => sessions,
    show(on) { visible = !!on; if (visible) render(); else clear(); },
    /** Language changed: state words again. */
    refresh() { clear(); render(); },
  };
}
