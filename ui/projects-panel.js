// "Projects" page: the last diagnosis written by the user's Doctor script, project by project, and a button to run a new
// one. A report is data: its texts go through textContent, its suggestions are shown and never run. The numbers come from
// the backend, which counts them again from the rows. Application only: browser mode has no such page.
import { formatClock } from './tools-panel.js';

export const FILTERS = ['issue', 'incomplete', 'all'];
/** Beyond this the clock of the computer was changed: the age says nothing. */
const FUTURE_MS = 5 * 60_000;
const HOUR = 3_600_000;

/** When the report was made: its own date (local time), else the date of its file. `null` when neither is known. */
export function madeAt(snap) {
  const own = snap?.report?.generatedAt ? new Date(snap.report.generatedAt).getTime() : NaN;
  if (Number.isFinite(own)) return own;
  return snap?.modifiedMs > 0 ? snap.modifiedMs : null;
}

/** fresh | stale | unknown. A date in the future or no date at all cannot be trusted. */
export function freshness(snap, now) {
  const at = madeAt(snap);
  if (at == null || at - now > FUTURE_MS) return 'unknown';
  return now - at > (snap.config?.staleHours ?? 24) * HOUR ? 'stale' : 'fresh';
}

/** "12 min ago", "3 h ago", "2 d ago". */
export function ageText(ms, t) {
  const min = Math.max(0, Math.floor(ms / 60_000));
  if (min < 1) return t('proj.now');
  if (min < 60) return t('proj.min', { x: min });
  const h = Math.floor(min / 60);
  return h < 48 ? t('proj.hours', { x: h }) : t('proj.days', { x: Math.floor(h / 24) });
}

/** The rows of a filter, in the order of the report (the worst first). */
export function rowsFor(report, filter) {
  const all = report?.repos ?? [];
  if (filter === 'issue') return all.filter((r) => r.state === 'issue');
  if (filter === 'incomplete') return all.filter((r) => r.state === 'incomplete' || r.checks.some((c) => c.state !== 'issue'));
  return all;
}

/** The filter to start with: what needs attention, else everything. */
export function firstFilter(report) {
  return FILTERS.find((f) => rowsFor(report, f).length > 0) ?? 'all';
}

/** Checks that could not be done. */
export const unfinished = (totals) => (totals?.unavailable ?? 0) + (totals?.error ?? 0);

/** One line under a project name: what the script saw of its repository. */
export function repoLine(r, t) {
  const out = [];
  if (r.group) out.push(r.group);
  if (r.version) out.push(r.version);
  if (r.branch) out.push(r.branch);
  if (r.dirty > 0) out.push(t('proj.dirty', { n: r.dirty }));
  const sync = { ahead: 'proj.ahead', behind: 'proj.behind', diverged: 'proj.diverged' }[r.sync];
  if (sync) out.push(t(sync));
  out.push(t('proj.okCount', { n: r.ok }));
  if (r.skipped) out.push(t('proj.skippedCount', { n: r.skipped }));
  return out.join(' · ');
}

/** What the page says of the age of its report. */
export function ageLine(snap, now, t, lang) {
  const at = madeAt(snap);
  if (at == null) return t('proj.noDate');
  const when = new Date(at).toLocaleString(lang === 'fr' ? 'fr-FR' : 'en-US', { dateStyle: 'medium', timeStyle: 'short' });
  return freshness(snap, now) === 'unknown' ? when : `${when} · ${ageText(now - at, t)}`;
}

/** How the last run ended, or `null` when there is nothing to say. */
export function runLine(run, t) {
  switch (run?.state) {
    case 'done': return { text: t('proj.run.done', { time: formatClock(run.endedMs - run.startedMs) }), bad: false };
    case 'stopped': return { text: t('proj.run.stopped'), bad: false };
    case 'timed_out': return { text: t('proj.run.timedOut'), bad: true };
    case 'failed': return { text: `${t('proj.run.failed')} ${known(t, `proj.err.${run.error}`, 'proj.err.other')}${run.detail ? ` (${run.detail})` : ''}`, bad: true };
    default: return null;
  }
}

/** The text of a key, or of a fallback key when the backend sent a code this page does not know. */
function known(t, key, fallback) {
  const s = t(key);
  return s === key ? t(fallback) : s;
}

/** The form as a change for the backend, or `{ error }` (a translation key). */
export function changeFrom(f) {
  const hours = Number(String(f.staleHours ?? '').trim());
  if (!Number.isInteger(hours) || hours < 1 || hours > 2160) return { error: 'proj.err.hours' };
  return {
    change: {
      script: String(f.script ?? '').trim(), reports: String(f.reports ?? '').trim(), staleHours: hours,
      hidden: String(f.hidden ?? '').split(/\r?\n/).map((l) => l.trim()).filter(Boolean),
    },
  };
}

/**
 * Builds the page in `root`.
 * deps : { invoke, t, lang(): 'en' | 'fr' }
 */
export function createProjectsPanel(root, deps) {
  const { t } = deps;
  let snap = null;
  let failed = null;          // the last refused action: { key, by: 'read' | 'run' | 'save' }, put in words when shown
  let filter = null;          // null: chosen from the first report
  let visible = false;
  let asked = 0;              // only the last answer counts
  let timer = 0;
  let clock = null;           // the running time, refreshed without redrawing the page
  let aged = null;            // the age of the report, likewise: a page left open must not call an old report recent
  let told = null;            // the state of the run last read out
  let form = null;            // what is being typed, kept across redraws
  let formOpen = false;
  const options = { ci: false, audit: false };
  const open = new Set();     // projects unfolded, by path
  // What a screen reader says when a run starts or ends: this element must outlive the redraws.
  const live = document.createElement('p');
  live.className = 'mc-p-live';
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
  const button = (key, text, cls, onClick) => {
    const b = el('button', cls, text);
    b.type = 'button';
    b.dataset.key = key;
    b.addEventListener('click', onClick);
    return b;
  };
  const refused = (by) => (e) => { failed = { key: `proj.err.${String(e?.message ?? e)}`, by }; render(); };
  const running = () => snap?.run?.state === 'running' || snap?.run?.state === 'stopping';

  function refresh() {
    const mine = ++asked;
    return deps.invoke('get_projects').then((s) => {
      if (mine !== asked) return;
      snap = s;
      if (failed?.by !== 'save') failed = null; // read again: what was refused before no longer says anything
      render();
    }).catch((e) => { if (mine === asked) refused('read')(e); });
  }

  function start() {
    failed = null;
    // Read again rather than use the answer: a run that fails at once can end before its start is answered.
    deps.invoke('run_projects', { options: { ...options } }).then(refresh).catch(refused('run'));
  }

  function stop() {
    deps.invoke('stop_projects').then(refresh).catch(refused('run'));
  }

  function save() {
    const r = changeFrom(form);
    if (r.error) { failed = { key: r.error, by: 'save' }; render(); return; }
    failed = null;
    const mine = ++asked;
    deps.invoke('set_projects', { change: r.change }).then((s) => {
      form = null; formOpen = false; filter = null;
      snap = s;   // always: the form is filled again from it
      render();
      if (mine !== asked) refresh(); // something else was read meanwhile, before or after the change: read once more
    }).catch(refused('save'));
  }

  function tick() {
    if (!visible || !snap) return;
    const now = Date.now();
    if (running() && clock) clock.textContent = formatClock(now - snap.run.startedMs);
    if (aged) showAge(now);
  }

  function showAge(now) {
    const fresh = freshness(snap, now), text = t(`proj.${fresh}`), line = ageLine(snap, now, t, deps.lang());
    if (aged.pill.textContent !== text) { aged.pill.className = `mc-p-pill is-${fresh}`; aged.pill.textContent = text; }
    if (aged.when.textContent !== line) aged.when.textContent = line;
  }

  /** Reads out a run that starts or ends while the page is open, not what was already there. */
  function announce() {
    const now = snap.run.state;
    if (told !== null && told !== now) live.textContent = now === 'running' ? t('proj.running') : runLine(snap.run, t)?.text ?? '';
    told = now;
  }

  // ---------------------------------------------------------------- parts

  function head() {
    const box = el('section', 'mc-p-head');
    const r = snap.report;
    const pills = el('div', 'mc-p-pills');
    aged = { pill: el('span'), when: el('p', 'mc-p-when') };
    showAge(Date.now());
    pills.append(aged.pill, el('span', `mc-p-pill is-${r.complete ? 'fresh' : 'stale'}`, t(r.complete ? 'proj.complete' : 'proj.partial')));
    const scope = r.only.length ? t('proj.only', { x: r.only.join(', ') }) : t(r.wide ? 'proj.wide' : 'proj.main');
    const extra = [r.ciChecked && t('proj.withCi'), r.audited && t('proj.withAudit'), r.fetched && t('proj.withFetch')].filter(Boolean);
    box.append(pills, aged.when,
      el('p', 'mc-hint', [scope, t('proj.count', { n: r.totals.repos }), t('proj.checks', { n: r.totals.checks }), ...extra].join(' · ')));
    const notes = [
      ...snap.skipped.map((s) => (s.problem === 'narrow' ? t('proj.newerNarrow', { x: s.file }) : t('proj.newer', { x: s.file, why: known(t, `proj.err.${s.problem}`, 'proj.err.other') }))),
      ...r.gaps.map((g) => known(t, `proj.gap.${g}`, 'proj.gap.other')),
      ...(r.unknown.length ? [t('proj.names', { x: r.unknown.join(', ') })] : []),
      ...(r.missingTools.length ? [t('proj.missingTools', { x: r.missingTools.join(', ') })] : []),
      ...(r.hidden ? [t('proj.hiddenCount', { n: r.hidden })] : []),
    ];
    if (notes.length) { const ul = el('ul', 'mc-p-notes'); for (const n of notes) ul.append(el('li', null, n)); box.append(ul); }
    const tiles = el('div', 'mc-tiles');
    for (const [key, n, color] of [['high', r.totals.high, '#ff5d5d'], ['medium', r.totals.medium, 'var(--orange)'], ['low', r.totals.low, 'var(--cyan)'], ['unfinished', unfinished(r.totals), 'var(--violet)']]) {
      const tile = el('div', 'mc-tile');
      tile.style.setProperty('--tile', n ? color : 'var(--grey)');
      tile.append(el('span', 'mc-tile-v', String(n)), el('span', 'mc-tile-k', t(`proj.${key}`)));
      tiles.append(tile);
    }
    box.append(tiles);
    return box;
  }

  function runBox() {
    const box = el('section', 'mc-t-sec mc-p-run');
    if (running()) {
      const line = el('p', 'mc-t-running');
      clock = el('span', 'mc-t-clock', formatClock(Date.now() - snap.run.startedMs));
      line.append(el('span', null, `${t(snap.run.state === 'stopping' ? 'proj.stopping' : 'proj.running')} `), clock);
      if (snap.report?.durationMs) line.append(el('span', 'mc-muted', ` ${t('proj.lastTook', { time: formatClock(snap.report.durationMs) })}`));
      const b = button('run', t('proj.stop'), 'mc-btn', stop);
      b.disabled = snap.run.state === 'stopping';
      box.append(line, b);
      return box;
    }
    const go = button('run', t('proj.start'), 'mc-btn is-accent', start);
    go.disabled = !!snap.cannotRun;
    const row = el('div', 'mc-t-btns');
    row.append(go);
    box.append(row);
    if (snap.cannotRun) {
      const why = el('p', 'mc-hint', known(t, `proj.err.${snap.cannotRun}`, 'proj.err.other'));
      why.id = 'projCannotRun';
      go.setAttribute('aria-describedby', why.id);
      box.append(why);
    }
    else {
      for (const k of ['ci', 'audit']) {
        const l = el('label', 'mc-t-auto');
        const cb = el('input');
        cb.type = 'checkbox';
        cb.checked = options[k];
        cb.dataset.key = `opt.${k}`;
        cb.addEventListener('change', () => { options[k] = cb.checked; });
        l.append(cb, el('span', null, t(`proj.opt.${k}`)));
        box.append(l);
      }
    }
    const end = runLine(snap.run, t);
    if (end) box.append(el('p', end.bad ? 'mc-t-error' : 'mc-hint', end.text));
    if (end?.bad && snap.report) box.append(el('p', 'mc-hint', t('proj.kept')));
    return box;
  }

  function projectRow(r) {
    const li = el('li', `mc-p-row is-${r.state === 'issue' ? r.severity : r.state}`);
    const det = el('details');
    const sum = el('summary');
    const label = r.state === 'issue' ? t(`proj.sev.${r.severity}`) : t(`proj.state.${r.state}`);
    sum.append(el('b', null, r.name), el('span', 'mc-p-tag', label));
    det.append(sum, el('p', 'mc-hint', repoLine(r, t)));
    const id = `${r.group}/${r.rel}/${r.name}`; // two projects may have the same name
    sum.dataset.key = `row.${id}`;
    det.open = open.has(id);
    det.addEventListener('toggle', () => { if (det.open) open.add(id); else open.delete(id); });
    if (r.wip) det.append(el('p', 'mc-hint', t('proj.wip')));
    else if (!r.checks.length) det.append(el('p', 'mc-hint', t(r.state === 'incomplete' ? 'proj.noCheck' : 'proj.allGood')));
    if (r.checks.length) {
      const ul = el('ul', 'mc-p-checks');
      for (const c of r.checks) {
        const item = el('li', `is-${c.state === 'issue' ? c.severity : 'incomplete'}`);
        const top = el('div', 'mc-p-check');
        top.append(el('code', null, c.id), el('span', 'mc-p-tag', c.state === 'issue' ? t(`proj.sev.${c.severity}`) : t(`proj.check.${c.state}`)));
        item.append(top);
        if (c.evidence) item.append(el('p', null, c.evidence));
        if (c.suggestion) item.append(el('p', 'mc-p-tip', t('proj.tip', { x: c.suggestion })));
        ul.append(item);
      }
      det.append(ul);
    }
    li.append(det);
    return li;
  }

  function list() {
    const sec = el('section', 'mc-t-sec');
    if (!filter) filter = firstFilter(snap.report);
    const chips = el('div', 'mc-t-btns');
    chips.setAttribute('role', 'group');
    chips.setAttribute('aria-label', t('proj.filter'));
    for (const f of FILTERS) {
      const b = button(`filter.${f}`, `${t(`proj.filter.${f}`)} (${rowsFor(snap.report, f).length})`, `mc-btn${f === filter ? ' is-accent' : ''}`, () => { filter = f; render(); });
      b.setAttribute('aria-pressed', String(f === filter));
      chips.append(b);
    }
    sec.append(chips);
    const rows = rowsFor(snap.report, filter);
    if (!rows.length) sec.append(el('p', 'mc-muted', t('proj.noRow')));
    const ul = el('ul', 'mc-p-list');
    for (const r of rows) ul.append(projectRow(r));
    sec.append(ul, el('p', 'mc-hint', t('proj.notPermission')));
    return sec;
  }

  function setup() {
    const c = snap.config;
    form ??= { script: c.script, reports: c.reports, hidden: c.hidden.join('\n'), staleHours: String(c.staleHours) };
    const det = el('details', 'mc-t-sec');
    det.open = formOpen || snap.status === 'not_configured' || snap.problem === 'settings_invalid';
    const sum = el('summary', null, t('proj.setup'));
    sum.dataset.key = 'setup';
    // The click, not `toggle`: that one also comes when the page itself opens the form.
    sum.addEventListener('click', () => { formOpen = !det.open; });
    det.append(sum);
    const f = el('form', 'mc-t-form');
    const field = (key, tag, hint) => {
      const l = el('label');
      const input = el(tag);
      if (tag === 'input') input.type = key === 'staleHours' ? 'number' : 'text';
      if (key === 'staleHours') { input.min = '1'; input.max = '2160'; }
      if (tag === 'textarea') input.rows = 3;
      input.autocomplete = 'off';
      input.spellcheck = false;
      input.value = form[key];
      input.dataset.key = key;
      input.addEventListener('input', () => { form[key] = input.value; });
      l.append(el('span', null, t(`proj.set.${key}`)), input);
      if (hint) l.append(el('span', 'mc-hint', t(hint)));
      f.append(l);
    };
    field('script', 'input', 'proj.set.scriptHint');
    field('reports', 'input', 'proj.set.reportsHint');
    field('hidden', 'textarea', 'proj.set.hiddenHint');
    field('staleHours', 'input');
    const go = el('button', 'mc-btn', t('proj.save'));
    go.dataset.key = 'save';
    go.type = 'submit';
    f.append(go);
    f.addEventListener('submit', (ev) => { ev.preventDefault(); save(); });
    // Next to the button: the top of the page may be out of sight.
    if (failed?.by === 'save') f.append(refusal());
    det.append(f);
    return det;
  }

  function refusal() {
    const p = el('p', 'mc-t-error', known(t, failed.key, 'proj.err.other'));
    p.setAttribute('role', 'alert');
    return p;
  }

  function render() {
    // Redrawing must not take the keyboard away from the control being used.
    const had = page.contains(document.activeElement) ? document.activeElement : null;
    const focus = had?.dataset.key;
    const typing = focus && (had.type === 'text' || had.type === 'textarea') ? [had.selectionStart, had.selectionEnd, had.selectionDirection] : null;
    aged = clock = null;
    page.replaceChildren();
    if (failed && failed.by !== 'save') page.append(refusal());
    if (!snap) { if (!failed) page.append(el('p', 'mc-muted', t('proj.loading'))); return; }
    announce();
    if (snap.problem) page.append(el('p', 'mc-t-error', known(t, `proj.err.${snap.problem}`, 'proj.err.other')));
    if (snap.report) page.append(head());
    else {
      page.append(el('p', 'mc-hint', t(snap.status === 'not_configured' ? 'proj.intro' : 'proj.none')));
      for (const s of snap.skipped) page.append(el('p', 'mc-t-error', t('proj.unreadable', { x: s.file, why: known(t, `proj.err.${s.problem}`, 'proj.err.other') })));
    }
    if (snap.status !== 'not_configured' || running() || snap.run.state !== 'idle') page.append(runBox());
    if (snap.report) page.append(list());
    page.append(setup());
    if (focus) {
      const again = page.querySelector(`[data-key="${CSS.escape(focus)}"]`);
      again?.focus({ preventScroll: true });
      if (typing) again?.setSelectionRange(...typing);
    }
  }

  return {
    /** The page is on screen or not: nothing is read while it is not. */
    show(on) {
      if (on === visible) return;
      visible = on;
      clearInterval(timer);
      told = null;
      if (on) { refresh(); timer = setInterval(tick, 1000); }
    },
    /** `mem://projects`: a run started or ended. */
    poke() { if (visible) refresh(); },
    /** The language changed. */
    redraw() { if (visible) render(); },
  };
}
