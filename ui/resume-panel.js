// "Where was I?": project by project, what was going on and what is left to check. The records come from the backend
// (memcore-core `resume.rs`): folders, session ids, times, file names, test results and verdicts. No goal: the app does
// not know it, so nothing here claims one. Application only (the records hold full folder paths).
// projectsOf / stateOf / agoText / resumeMessage / awaySince are pure (tested); the rest is DOM. Dynamic text goes
// through textContent only.
import { verdictModel } from './verdict.js';
import { agentLabel, agentOf } from './session-key.js';

/** Away longer than this: the app says where the work was. */
export const AWAY_MS = 4 * 3_600_000;
const SHOWN_FILES = 8;
const AWAY_KEY = 'aiinteract.resumeSeen.v1';

const folderKey = (p) => String(p).replace(/\\/g, '/').replace(/\/+$/, '').toLowerCase();

/** Records -> one entry per project, latest first; its sessions latest first too. */
export function projectsOf(sessions) {
  const by = new Map();
  for (const r of [...(sessions ?? [])].sort((a, b) => b.atMs - a.atMs)) {
    const key = folderKey(r.project || r.folder);
    let p = by.get(key);
    if (!p) by.set(key, (p = { key, name: r.name, folder: r.project || r.folder, atMs: r.atMs, sessions: [], agents: [], files: [], more: 0 }));
    p.sessions.push(r);
    if (!p.agents.includes(agentLabel(r.session))) p.agents.push(agentLabel(r.session));
    for (const f of r.files ?? []) if (!p.files.includes(f)) p.files.push(f);
    p.more = Math.max(p.more, r.more ?? 0);
  }
  return [...by.values()];
}

/** One session in words: { state, cls, sign, title, left: [text], checks: [text] }. */
export function stateOf(r, t) {
  const m = verdictModel({ id: r.session, verdict: r.verdict }, t);
  if (m) {
    return { state: m.state, cls: m.cls, sign: m.sign, title: m.title, left: m.state === 'checked' ? [] : m.reasons, checks: m.facts };
  }
  const checks = ['test', 'build'].filter((k) => r[k] === 'ok' || r[k] === 'failed').map((k) => t(`verdict.${k}.${r[k]}`));
  if (r.partial) checks.push(t('verdict.partial'));
  // Code changed and nothing was proven: the turn was cut short, or the app restarted since.
  return r.changedMs > 0
    ? { state: 'notVerified', cls: 'is-none', sign: '?', title: t('verdict.notVerified'), left: [t('resume.notChecked')], checks }
    : { state: 'none', cls: 'is-quiet', sign: '·', title: t('resume.noCode'), left: [], checks };
}

/** "3 hours ago". */
export function agoText(ms, t) {
  const min = Math.max(0, Math.floor(ms / 60_000));
  if (min < 1) return t('resume.now');
  if (min < 60) return t('resume.min', { n: min });
  const h = Math.floor(min / 60);
  return h < 48 ? t('resume.hours', { n: h }) : t('resume.days', { n: Math.floor(h / 24) });
}

const dateText = (ms, lang) => new Date(ms).toLocaleString(lang === 'fr' ? 'fr-FR' : 'en-US', { dateStyle: 'medium', timeStyle: 'short' });

const filesText = (files, more, t) => {
  const rest = Math.max(0, files.length - SHOWN_FILES) + more;
  return files.slice(0, SHOWN_FILES).join(', ') + (rest ? t('verdict.more', { n: rest }) : '');
};

/** The message that picks the work up again, for any AI: what was recorded, then "check it yourself". */
export function resumeMessage(p, t, lang) {
  const last = p.sessions[0];
  const s = stateOf(last, t);
  const lines = [t('resume.msg.intro'), '', t('resume.msg.folder', { x: p.folder }), t('resume.msg.last', { x: dateText(p.atMs, lang), ai: agentLabel(last.session) })];
  if (p.files.length) lines.push(t('resume.msg.files', { x: filesText(p.files, p.more, t) }));
  const facts = [...s.checks, ...s.left];
  if (facts.length) lines.push('', t('resume.msg.state'), ...facts.map((x) => `- ${x}`));
  lines.push('', t('resume.msg.do'));
  return lines.join('\n');
}

/** How long the user has been away from the latest work, when long enough and not already dismissed; else null. */
export function awaySince(sessions, now, seenAt) {
  const latest = Math.max(0, ...(sessions ?? []).map((r) => r.atMs));
  return latest > 0 && now - latest >= AWAY_MS && latest !== seenAt ? { atMs: latest, ms: now - latest } : null;
}

const node = (tag, cls, text) => { const n = document.createElement(tag); if (cls) n.className = cls; if (text != null) n.textContent = text; return n; };

/**
 * The page, and the line shown after a long absence.
 * deps : { invoke, t, lang(), names(): 'all'|'projects'|'none', copy(text), why(e), lineHost, open(), store }
 */
export function createResumePanel(root, deps) {
  const { t } = deps;
  let data = null, failed = '', note = '', visible = false, asked = 0, timer = 0, confirming = false;
  let undo = null;   // { name, sessions }: the project just put away
  const live = node('p', 'rs-live'); live.setAttribute('role', 'status');
  const page = node('div', 'rs');
  root.replaceChildren(live, page);

  const line = node('div', 'rs-away'); line.hidden = true; line.setAttribute('role', 'status');
  deps.lineHost.append(line);

  const button = (key, text, onClick, cls = 'mc-btn') => {
    const b = node('button', cls, text);
    b.type = 'button'; b.dataset.key = key;
    b.addEventListener('click', onClick);
    return b;
  };
  const say = (text) => { note = text; live.textContent = text; };
  const failedWith = (e) => { say(t('resume.failed', { x: deps.why(e) })); render(); };

  function take(dto, mine) {
    if (mine !== asked) return;
    data = dto; failed = '';
    render(); paintLine();
  }
  function refresh() {
    const mine = ++asked;
    return deps.invoke('get_resume').then((d) => take(d, mine), (e) => { if (mine === asked) { failed = deps.why(e); render(); } });
  }
  const change = (call) => { const mine = ++asked; return call.then((d) => take(d, mine)).catch(failedWith); };

  // ---------------------------------------------------------------- the line

  function paintLine() {
    const away = visible ? null : awaySince(data?.sessions, Date.now(), Number(deps.store.get(AWAY_KEY)) || 0);
    line.hidden = !away;
    line.replaceChildren();
    if (!away) return;
    const seen = () => { deps.store.set(AWAY_KEY, String(away.atMs)); line.hidden = true; };
    const close = button('away-close', '×', seen, 'rs-x');
    close.setAttribute('aria-label', t('recap.close'));
    line.append(node('span', '', t('resume.away', { x: agoText(away.ms, t) })), button('away-open', t('resume.awayOpen'), () => { seen(); deps.open(); }), close);
  }

  // ---------------------------------------------------------------- the page

  const projectName = (p, i) => (deps.names() === 'none' ? t('resume.hidden', { n: i + 1 }) : p.name);

  function goButton(r, key, label) {
    return button(key, label, () => deps.invoke('open_resume_session', { session: r.session }).then(() => say(t('card.went')), (e) => {
      const why = String(e?.message ?? e);
      say(why === 'not_in_app' ? t('card.notInApp') : t('card.cannotOpen', { x: why }));
    }).then(render));
  }

  function list(cls, items) {
    const ul = node('ul', cls);
    ul.append(...items.map((x) => node('li', '', x)));
    return ul;
  }

  function entry(p, i, now) {
    const box = node('li', 'rs-entry');
    const last = p.sessions[0];
    const s = stateOf(last, t);
    box.classList.add(s.cls);
    const name = node('h3', 'rs-name', projectName(p, i));
    name.title = p.folder;
    const when = node('p', 'rs-when', `${agoText(now - p.atMs, t)} · ${p.agents.join(', ')}${p.sessions.length > 1 ? ` · ${t('resume.sessions', { n: p.sessions.length })}` : ''}`);
    when.title = dateText(p.atMs, deps.lang());
    const state = node('p', 'rs-state');
    const sign = node('span', 'rs-sign', s.sign); sign.setAttribute('aria-hidden', 'true');
    state.append(sign, node('b', '', s.title));
    box.append(name, when, state);
    if (p.files.length) box.append(node('p', 'rs-files', t('resume.changed', { x: filesText(p.files, p.more, t) })));
    if (s.left.length) box.append(node('p', 'rs-label', t('resume.left')), list('rs-left', s.left));
    else if (s.state === 'checked') box.append(node('p', 'rs-checks', t('verdict.sum.checked')));
    if (s.checks.length) box.append(node('p', 'rs-checks', s.checks.join(' · ')));

    const open = p.sessions.slice(1).map((r) => ({ r, s: stateOf(r, t) })).filter((x) => x.s.left.length);
    if (open.length) {
      const more = node('details', 'rs-earlier');
      more.dataset.key = `more-${p.key}`;
      more.append(node('summary', '', t('resume.earlier', { n: open.length })), node('p', 'rs-checks', t('resume.earlierHint')));
      for (const [j, x] of open.entries()) {
        const row = node('div', 'rs-old');
        row.append(node('p', 'rs-when', `${agoText(now - x.r.atMs, t)} · ${agentLabel(x.r.session)}`), list('rs-left', x.s.left));
        if (agentOf(x.r.session) === 'claude') row.append(goButton(x.r, `go-${p.key}-${j}`, t('card.go')));
        more.append(row);
      }
      box.append(more);
    }

    const acts = node('div', 'rs-actions');
    if (agentOf(last.session) === 'claude') acts.append(goButton(last, `go-${p.key}`, t('card.go')));
    acts.append(
      button(`folder-${p.key}`, t('card.openFolder'), () => deps.invoke('open_resume_folder', { session: last.session })
        .then(() => say(t('card.opened')), (e) => say(String(e?.message ?? e) === 'folder_gone' ? t('resume.folderGone') : t('card.cannotOpen', { x: deps.why(e) }))).then(render)),
      button(`copy-${p.key}`, t('resume.copy'), () => deps.copy(resumeMessage(p, t, deps.lang()))
        .then(() => say(t('resume.copied')), () => say(t('card.cannotCopy'))).then(render), 'mc-btn is-accent'),
      button(`done-${p.key}`, t('resume.done'), () => {
        const ids = p.sessions.map((r) => r.session);
        undo = { name: projectName(p, i), sessions: ids };
        say(t('resume.putAway', { x: undo.name }));
        change(deps.invoke('resume_done', { sessions: ids, done: true })).then(() => page.querySelector('[data-key="undo"]')?.focus());
      }),
    );
    box.append(acts);
    return box;
  }

  function settings() {
    const box = node('section', 'rs-settings');
    const label = node('label', 'rs-switch');
    const check = node('input'); check.type = 'checkbox'; check.checked = !!data.enabled; check.dataset.key = 'keep';
    check.addEventListener('change', () => change(deps.invoke('set_resume_memory', { on: check.checked })));
    label.append(check, node('span', '', t('resume.keep')));
    box.append(label, node('p', 'mc-hint', t('resume.keepHint')));
    const acts = node('div', 'rs-actions');
    if (confirming) {
      acts.append(node('span', 'mc-hint', t('resume.clearAsk')),
        button('clear-yes', t('resume.clearYes'), () => { confirming = false; undo = null; say(t('resume.cleared')); change(deps.invoke('clear_resume')); }, 'mc-btn is-accent'),
        button('clear-no', t('ask.cancel'), () => { confirming = false; render(); page.querySelector('[data-key="clear"]')?.focus(); }));
    } else {
      acts.append(button('clear', t('resume.clear'), () => { confirming = true; render(); page.querySelector('[data-key="clear-no"]')?.focus(); }));
    }
    box.append(acts);
    return box;
  }

  function render() {
    if (!visible) return;
    const focused = page.contains(document.activeElement) ? document.activeElement.closest('[data-key]')?.dataset.key : null;
    const unfolded = new Set([...page.querySelectorAll('details[open]')].map((d) => d.dataset.key));
    page.replaceChildren();
    if (failed) { page.append(node('p', 'mc-empty', t('resume.failed', { x: failed }))); return; }
    if (!data) return;
    page.append(node('p', 'mc-hint', t('resume.intro')));
    if (!data.enabled) page.append(node('p', 'rs-off', t('resume.off')));
    if (note) page.append(node('p', 'rs-note', note));
    if (undo) {
      page.append(button('undo', t('resume.undo', { x: undo.name }), () => {
        const ids = undo.sessions; undo = null; say('');
        change(deps.invoke('resume_done', { sessions: ids, done: false }));
      }));
    }
    const projects = projectsOf(data.sessions);
    if (!projects.length) page.append(node('p', 'mc-empty', t('resume.empty')));
    else {
      const ol = node('ol', 'rs-list');
      const now = Date.now();
      ol.append(...projects.map((p, i) => entry(p, i, now)));
      page.append(ol);
    }
    page.append(settings());
    for (const d of page.querySelectorAll('details')) d.open = unfolded.has(d.dataset.key);
    if (focused) [...page.querySelectorAll('[data-key]')].find((e) => e.dataset.key === focused)?.focus();
  }

  const back = () => { if (document.visibilityState === 'visible') refresh(); };
  document.addEventListener('visibilitychange', back);
  window.addEventListener('focus', back);
  refresh();

  return {
    show(on) {
      if (on === visible) return;
      visible = on;
      if (!on) { note = ''; undo = null; confirming = false; live.textContent = ''; return; }
      deps.store.set(AWAY_KEY, String(Math.max(0, ...(data?.sessions ?? []).map((r) => r.atMs))));
      line.hidden = true;
      render(); refresh();
    },
    /** A session moved: read again while the page is open. */
    poke() {
      if (!visible || timer) return;
      timer = setTimeout(() => { timer = 0; refresh(); }, 1000);
    },
    redraw() { note = ''; render(); paintLine(); },
  };
}
