// "Undo what the AI did" page: the files an AI changed, session by session, and a button to put each of them back.
// The backend finds the copies by the identifiers it gave; this page never sends a path. What a click replaces is always
// kept, so each "Put back" can be taken back. Application only: browser mode has no such page.
import { sizeText } from './memory-copy.js';
import { agentLabel, shortSession } from './session-key.js';

/** Files the AI left different from how they were: they can be put back. */
export const canPutBack = (f) => ['changed', 'created', 'deleted'].includes(f.state);
/** Those only the AI touched: "Put the session back" takes these and leaves the others for one-by-one decisions. */
export const sureFiles = (files) => files.filter((f) => canPutBack(f) && !f.doubt);
export const doubtFiles = (files) => files.filter((f) => canPutBack(f) && f.doubt);

const RANK = { changed: 0, created: 0, deleted: 0, back: 1, none: 2, same: 3 };
/** What can be put back first; the order of the backend inside each group. */
export const sortFiles = (files) => files.map((f, i) => [f, i]).sort((a, b) => RANK[a[0].state] - RANK[b[0].state] || a[1] - b[1]).map(([f]) => f);

/** `{ name, folder }`: the folder is written from the session's one when the file is inside it. */
export function splitPath(path, root) {
  const at = Math.max(path.lastIndexOf('\\'), path.lastIndexOf('/'));
  const name = path.slice(at + 1), dir = path.slice(0, Math.max(at, 0));
  const same = (s) => s.replace(/\//g, '\\').replace(/\\+$/, '').toLowerCase();
  const base = same(root ?? ''), full = same(dir);
  if (base && full === base) return { name, folder: '' };
  if (base && full.startsWith(`${base}\\`)) return { name, folder: dir.slice(base.length + 1) };
  return { name, folder: dir };
}

/** Last folder of a path. */
export const folderName = (p) => String(p ?? '').split(/[\\/]/).filter(Boolean).pop() ?? '';

/** The text of a key, or of a fallback key when the backend sent a code this page does not know. */
export function known(t, key, fallback) {
  const s = t(key);
  return s === key ? t(fallback) : s;
}

/** "12 lines, 3 KB", or that there is no file. */
export function sideText(side, t, lang) {
  if (!side) return t('undo.noFile');
  return side.lines == null ? sizeText(side.bytes, lang) : t('undo.side', { n: side.lines, size: sizeText(side.bytes, lang) });
}

/** What happened to the file, in plain words. */
export function stateText(f, t) {
  return f.state === 'none' ? t('undo.st.none', { x: known(t, `undo.why.${f.why}`, 'undo.why.other') }) : t(`undo.st.${f.state}`);
}

/** The result of a whole session, one sentence. */
export function resultText(outcomes, t) {
  const bad = outcomes.filter((o) => o.error).length, good = outcomes.length - bad;
  return [good || !bad ? t('undo.doneMany', { n: good }) : null, bad ? t('undo.failedMany', { n: bad }) : null].filter(Boolean).join(' · ');
}

/**
 * Builds the page in `root`.
 * deps: { invoke, t, lang(), why(error), confirm(title, lines, ok) -> promise of a boolean }
 */
export function createUndoPanel(root, deps) {
  const { invoke, t } = deps;
  let snap = null, files = null;
  let openKey = null;         // the session shown, or null for the list
  let wanted = null;          // a session asked for from its card
  let message = null;         // () => { text, bad }: put in words when shown, the language may change
  let errors = new Map();     // file -> code of the last refusal
  let pressed = null;         // the button of the action under way: the keyboard goes back there
  let busy = false, visible = false, asked = 0;
  const live = document.createElement('p');
  live.setAttribute('role', 'status');
  const page = document.createElement('div');
  root.replaceChildren(live, page);

  const el = (tag, cls, text) => {
    const e = document.createElement(tag);
    if (cls) e.className = cls;
    if (text != null) e.textContent = text;
    return e;
  };
  /** `key`: where the keyboard goes back to after a redraw. */
  const button = (key, text, cls, onClick, disabled = busy) => {
    const b = el('button', cls, text);
    b.type = 'button';
    b.dataset.key = key;
    b.disabled = disabled;
    b.addEventListener('click', () => { pressed = key; onClick(); });
    return b;
  };
  const when = (ms) => new Date(ms).toLocaleString(deps.lang() === 'fr' ? 'fr-FR' : 'en-US', { dateStyle: 'medium', timeStyle: 'short' });
  const say = (key, vars, bad = false) => { message = () => ({ text: t(key, vars), bad }); };
  const sayError = (e) => { message = () => ({ text: deps.why(e), bad: true }); };
  const session = () => snap?.sessions.find((s) => s.key === openKey) ?? null;
  const nameOf = (s) => `${agentLabel(s.session)} · ${folderName(s.folder) || shortSession(s.session)}`;

  /** Reads everything again; only the last answer counts. */
  async function load() {
    const mine = ++asked;
    try {
      const next = await invoke('get_undo');
      if (mine !== asked) return;
      if (wanted != null) {
        const s = next.sessions.find((x) => x.session === wanted);
        openKey = s?.key ?? null;
        if (!s && next.on) say('undo.noneHere');
        wanted = null;
      }
      const list = openKey ? await invoke('undo_files', { session: openKey }) : null;
      if (mine !== asked) return;
      snap = next;
      files = list && sortFiles(list);
      if (openKey && !session()) { openKey = null; files = null; }   // its copies are gone
    } catch (e) {
      if (mine !== asked) return;
      sayError(e);
    }
    render();
  }

  /** One action at a time; the page is read again afterwards, whatever happened. */
  async function act(run) {
    if (busy) return;
    busy = true;
    message = null;
    render();
    try { await run(); } catch (e) { sayError(e); }
    busy = false;
    await load();
  }

  const change = (call) => act(async () => { snap = await call(); });

  async function clear() {
    if (await deps.confirm(t('undo.clear'), [[t('undo.clearAsk')]], t('undo.clearOk'))) await change(() => invoke('clear_undo'));
  }

  async function putBack(f) {
    const { name } = splitPath(f.path);
    const lines = [[name], [f.state === 'created' ? t('undo.ask.created') : t('undo.ask.back', { x: when(f.keptMs) })], [t('undo.ask.kept')]];
    if (f.doubt) lines.splice(1, 0, [t(`undo.doubt.${f.doubt}`)], [t('undo.ask.lose')]);
    if (!(await deps.confirm(t(f.doubt ? 'undo.ask.sure' : 'undo.ask.one'), lines, t(f.doubt ? 'undo.anyway' : 'undo.put')))) return;
    await act(async () => {
      errors = new Map();
      const [o] = await invoke('undo_put_back', { session: openKey, files: [{ id: f.id, seen: f.seen, force: !!f.doubt }] });
      if (o.error) { errors.set(o.id, o.error); say('undo.failedOne', { x: name }, true); } else say('undo.doneOne', { x: name });
    });
  }

  async function putAllBack() {
    const list = sureFiles(files), made = list.filter((f) => f.state === 'created').length, left = doubtFiles(files).length;
    const lines = [[t('undo.ask.many', { n: list.length })], [t('undo.ask.kept')]];
    if (made) lines.splice(1, 0, [t('undo.ask.bin', { n: made })]);
    if (left) lines.push([t('undo.left', { n: left })]);
    if (!(await deps.confirm(t('undo.ask.session'), lines, t('undo.put')))) return;
    await act(async () => {
      errors = new Map();
      const out = await invoke('undo_put_back', { session: openKey, files: list.map((f) => ({ id: f.id, seen: f.seen, force: false })) });
      for (const o of out) if (o.error) errors.set(o.id, o.error);
      message = () => ({ text: resultText(out, t), bad: out.some((o) => o.error) });
    });
  }

  const takeBack = (f) => act(async () => {
    errors = new Map();
    const { name } = splitPath(f.path);
    const [o] = await invoke('undo_revert', { files: [{ id: f.revert, seen: f.seen }] });
    if (o.error) { errors.set(f.id, o.error); say('undo.failedOne', { x: name }, true); } else say('undo.revertDone', { x: name });
  });

  // ---------------------------------------------------------------- parts

  function settings() {
    const box = el('section', 'mc-u-set');
    const label = el('label', 'mc-u-on'), cb = el('input');
    Object.assign(cb, { type: 'checkbox', checked: snap.on, disabled: busy });
    cb.dataset.key = 'on';
    cb.addEventListener('change', () => change(() => invoke('set_undo', { on: cb.checked })));
    label.append(cb, el('span', null, t('undo.on')));
    const limits = { days: snap.days, max: sizeText(snap.maxBytes, deps.lang()), file: sizeText(snap.maxFileBytes, deps.lang()) };
    box.append(label, el('p', 'mc-hint', t('undo.hint')), el('p', 'mc-hint', t('undo.limits', limits)), el('p', 'mc-hint', t('undo.private')));
    if (snap.sessions.length || snap.bytes) {
      const row = el('div', 'mc-u-row');
      row.append(el('span', 'mc-muted', t('undo.space', { x: sizeText(snap.bytes, deps.lang()) })), button('clear', t('undo.clear'), 'mc-btn', clear));
      box.append(row);
    }
    return box;
  }

  function sessionList() {
    const box = el('section');
    const row = el('div', 'mc-u-row');
    row.append(el('h2', null, t('undo.sessions')), button('refresh', t('undo.refresh'), 'mc-btn', load));
    box.append(row);
    if (!snap.sessions.length) { box.append(el('p', 'mc-muted', t(snap.on ? 'undo.empty' : 'undo.off'))); return box; }
    const ul = el('ul', 'mc-u-list');
    for (const s of snap.sessions) {
      const li = el('li'), b = button(`s.${s.key}`, null, 'mc-u-session', () => { openKey = s.key; files = null; message = null; errors = new Map(); load(); });
      b.title = s.folder;
      b.append(el('b', null, nameOf(s)), el('span', 'mc-muted', `${when(s.lastMs)} · ${t('undo.files', { n: s.files })}`));
      li.append(b);
      ul.append(li);
    }
    box.append(ul);
    return box;
  }

  function fileRow(f, folder) {
    const li = el('li', `mc-u-file is-${f.state}${f.doubt ? ' is-doubt' : ''}`);
    const { name, folder: dir } = splitPath(f.path, folder);
    const head = el('p', 'mc-u-name');
    head.title = f.path;
    head.append(el('b', null, name));
    if (dir) head.append(el('span', 'mc-muted', dir));
    li.append(head, el('p', 'mc-u-state', stateText(f, t)));
    if (canPutBack(f) || f.state === 'back') {
      li.append(el('p', 'mc-hint', `${t('undo.before')} ${sideText(f.before, t, deps.lang())} · ${t('undo.now')} ${sideText(f.now, t, deps.lang())}`));
      if (f.before) li.append(el('p', 'mc-hint', t('undo.kept', { x: when(f.keptMs) })));
    }
    if (f.doubt) li.append(el('p', 'mc-u-warn', t(`undo.doubt.${f.doubt}`)));
    const code = errors.get(f.id);
    if (code) li.append(el('p', 'mc-u-error', known(t, `undo.err.${code}`, 'undo.err.other')));
    if (canPutBack(f)) li.append(button(`f.${f.id}`, t('undo.put'), 'mc-btn', () => putBack(f)));
    if (f.revert) li.append(button(`f.${f.id}`, t('undo.revert'), 'mc-btn', () => takeBack(f)));
    for (const b of li.querySelectorAll('button')) b.setAttribute('aria-label', `${b.textContent}: ${name}`);
    return li;
  }

  function sessionPage(s) {
    const box = el('section');
    const row = el('div', 'mc-u-row');
    row.append(button('all', t('undo.all'), 'mc-btn', () => { openKey = null; files = null; message = null; load(); }), button('refresh', t('undo.refresh'), 'mc-btn', load));
    const title = el('h2', null, nameOf(s));
    title.title = s.folder;
    box.append(row, title, el('p', 'mc-hint', `${s.folder} · ${when(s.lastMs)}`), el('p', 'mc-u-note', t('undo.shell')));
    if (s.more) box.append(el('p', 'mc-u-note', t('undo.more')));
    if (!files) { box.append(el('p', 'mc-muted', t('undo.loading'))); return box; }
    const sure = sureFiles(files), left = doubtFiles(files);
    if (sure.length) box.append(button('session', t('undo.putAll', { n: sure.length }), 'mc-btn is-accent', putAllBack));
    else if (!left.length) box.append(el('p', 'mc-muted', t('undo.nothing')));
    if (left.length) box.append(el('p', 'mc-hint', t('undo.left', { n: left.length })));
    const ul = el('ul', 'mc-u-list');
    for (const f of files) ul.append(fileRow(f, s.folder));
    box.append(ul);
    return box;
  }

  function render() {
    if (!visible) return;
    const at = document.activeElement;
    const lost = pressed && !busy && (at === document.body || !!at?.closest('[hidden]'));   // its button was redrawn, or the question is closed
    const focused = page.contains(document.activeElement) ? document.activeElement.dataset.key : lost ? pressed : null;
    const m = message?.();
    live.className = m ? `mc-u-msg${m.bad ? ' is-bad' : ''}` : 'mc-u-msg is-empty';
    const text = busy ? t('undo.busy') : m?.text ?? '';
    if (live.textContent !== text) live.textContent = text;
    const s = session();
    page.replaceChildren(...(!snap ? [el('p', 'mc-muted', t('undo.loading'))] : s ? [sessionPage(s)] : [settings(), sessionList()]));
    if (focused) (page.querySelector(`[data-key="${focused}"]:not(:disabled)`) ?? page.querySelector('button:not(:disabled)'))?.focus({ preventScroll: true });
  }

  return {
    /** The page is shown or hidden. */
    show(on) {
      const opened = on && !visible;
      visible = on;
      if (!opened) return;
      if (wanted == null) message = null;
      render();
      load();
    },
    /** From the card of a session: call before showing the page. */
    ask(id) { wanted = id; openKey = null; files = null; message = null; errors = new Map(); if (visible) load(); },
    redraw: render,   // language changed
  };
}
