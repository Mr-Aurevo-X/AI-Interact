// "Faces" tab of the full window: the default face and one face per project folder, with live previews.
// folderRows is pure (tested); createFacesView mounts previews only while the tab is visible.
import { FACES, STATES, mountFace, faceFor, normFolder } from './faces/catalog.js';

const CYCLE_MS = 1500;
const lastSegment = (key) => key.split('/').filter(Boolean).pop() || key;

/** One row per normalized folder among active sessions and configured folders, sorted by name. */
export function folderRows(sessions, settings) {
  const faces = settings?.faces ?? {};
  const byKey = new Map();
  for (const s of sessions ?? []) {
    const key = normFolder(s.folder);
    if (key && !byKey.has(key)) byKey.set(key, { folder: s.folder, name: s.name, active: true });
  }
  for (const key of Object.keys(faces)) {
    if (key && !byKey.has(key)) byKey.set(key, { folder: key, name: lastSegment(key), active: false });
  }
  return [...byKey].map(([key, r]) => ({
    folder: r.folder, name: r.name, face: faceFor(r.folder, settings),
    custom: Object.hasOwn(faces, key), active: r.active,
  })).sort((a, b) => a.name.toLowerCase().localeCompare(b.name.toLowerCase()));
}

function node(tag, cls, text) {
  const n = document.createElement(tag);
  if (cls) n.className = cls;
  if (text != null) n.textContent = text;
  return n;
}

function faceSelect(value, label, onPick) {
  const sel = node('select', 'mc-select');
  sel.setAttribute('aria-label', label);
  for (const [key, f] of Object.entries(FACES)) sel.append(new Option(f.name, key));
  sel.value = value;
  sel.addEventListener('change', () => onPick(sel.value));
  return sel;
}

/**
 * `box` is the (empty) tab pane. api: { setFace(folder, face), setDefaultFace(face) } return promises;
 * the view redraws from update() once the settings come back, so a failed call changes nothing.
 */
export function createFacesView(box, api) {
  let sessions = [], settings = null, visible = false;
  let sig = '', selected = null;          // selected: normalized folder whose face the big preview shows
  let previews = [], big = null, bigKey = null, timer = 0, step = 0;

  const unmount = () => { for (const p of previews) p.dispose(); previews = []; };
  const stopBig = () => { clearInterval(timer); timer = 0; big?.dispose(); big = null; bigKey = null; };

  function bigFaceKey(rows) {
    const row = selected && rows.find((r) => normFolder(r.folder) === selected);
    return row ? row.face : faceFor('', settings);
  }
  function syncBig(host, rows) {
    const key = bigFaceKey(rows);
    stopBig();
    big = mountFace(host, key); bigKey = key;
    step = 0; big.set(STATES[0], 0);
    timer = setInterval(() => big.set(STATES[++step % STATES.length], 0), CYCLE_MS);
  }

  function render() {
    if (!visible || !settings) return;
    const rows = folderRows(sessions, settings);
    const next = JSON.stringify([settings.defaultFace, rows, selected]);
    if (next === sig) return;
    sig = next;
    unmount(); stopBig();

    const bigHost = node('div', 'fv-big');
    const label = node('p', 'mc-hint fv-bigcap');
    const sel = selected && rows.find((r) => normFolder(r.folder) === selected);
    label.textContent = sel ? `Preview: ${sel.name}` : 'Preview: default face';

    const list = node('div', 'fv-rows');
    if (!rows.length) list.append(node('p', 'mc-hint', 'No project folder yet. Folders appear here while a Claude Code session runs in them.'));
    for (const r of rows) {
      const key = normFolder(r.folder);
      const row = node('div', 'fv-row' + (key === selected ? ' is-selected' : '') + (r.active ? '' : ' is-idle'));
      const prev = node('div', 'fv-prev');
      const mounted = mountFace(prev, r.face); mounted.set('idle', 0); previews.push(mounted);
      const who = node('button', 'fv-who');
      who.type = 'button'; who.title = 'Show this face in the large preview';
      who.append(node('span', 'fv-name', r.name), node('small', 'fv-path', r.folder));
      who.addEventListener('click', () => { selected = key === selected ? null : key; render(); });
      row.append(prev, who, faceSelect(r.face, `Face for ${r.name}`, (f) => api.setFace(r.folder, f)));
      if (r.custom) {
        const reset = node('button', 'mc-btn', 'Use default'); reset.type = 'button';
        reset.addEventListener('click', () => api.clearFace(r.folder));
        row.append(reset);
      }
      list.append(row);
    }

    const defSel = faceSelect(faceFor('', settings), 'Default face', (f) => api.setDefaultFace(f));
    box.replaceChildren(
      node('h2', null, 'Default face'),
      node('p', 'mc-hint', 'Used by every project folder without its own face.'),
      defSel, bigHost, label,
      node('h2', null, 'Project folders'),
      node('p', 'mc-hint', 'One face per project folder, shared by all sessions in it. Click a name to preview it.'),
      list);
    syncBig(bigHost, rows);
  }

  return {
    update(next) {
      if (next.sessions) sessions = next.sessions;
      if (next.settings) settings = next.settings;
      render();
    },
    /** Previews live only while the tab is shown. */
    show(on) {
      visible = !!on;
      if (visible) { sig = ''; render(); } else { unmount(); stopBig(); sig = ''; }
    },
  };
}
