// "Tools" page: one button per tool declared in the settings (gitleaks, ruff, cargo-audit, your own), the
// reports of the last runs, a form to add a tool, and a console docked at the bottom: the runs being
// executed (progress, elapsed time, Stop) and a log of starts and ends with the report file path. A tool only ever comes from the settings: nothing is
// read from a scanned project. All dynamic text goes through textContent.

import { errorText } from './i18n.js';

export const SCOPES = ['files', 'project', 'all', 'once'];
export const FORMATS = ['raw', 'gitleaks', 'ruff', 'cargo-audit'];
const PRESET_IDS = new Set(['gitleaks', 'ruff', 'cargo-audit']);
const MAX_ROWS = 200;
const MAX_LOG = 100;
const CURRENT_CHARS = 60;
/** The console folds itself and empties its log this long after the last run ended (paused while hovered). */
export const CONSOLE_LINGER_MS = 20_000;
/** A "Clear all" click must be confirmed by a second click within this time. */
const CONFIRM_MS = 4000;

const baseName = (p) => String(p ?? '').split(/[\\/]/).pop();

/** The scopes a tool can run on, in display order. */
export function scopeChoices(def) {
  const own = new Set(def?.scopes ?? []);
  return SCOPES.filter((s) => own.has(s));
}

/** Total findings flagged on files (the number shown on the menu badge). */
export function badgeCount(dto) {
  return (dto?.issues?.files ?? []).reduce((n, f) => n + (f.count ?? 0), 0);
}

/** Code tree node ids to flag, without duplicates. */
export function flagIds(dto) {
  return [...new Set((dto?.issues?.files ?? []).map((f) => f.nodeId).filter(Boolean))];
}

/** Rows of a report, sorted by file then line, capped for the screen. `more` = rows left out. */
export function findingRows(report) {
  const all = [...(report?.findings ?? [])].sort((a, b) => a.file.localeCompare(b.file) || a.line - b.line);
  const rows = all.slice(0, MAX_ROWS).map((f) => ({
    file: f.file, base: baseName(f.file), line: f.line, rule: f.rule, message: f.message,
    label: `${baseName(f.file)}:${f.line}`,
  }));
  return { rows, more: Math.max(0, all.length - rows.length) };
}

/** One line for a report in the list: tool, scope, folder name, result. */
export function summaryLine(s, t) {
  const result = s.stopped ? t('tools.stopped') : s.timedOut ? t('tools.timedOutShort') : s.failed ? t('tools.failed')
    : s.findings === 0 ? t('tools.clean') : t('tools.findings', { n: s.findings });
  return `${s.toolName} · ${t(`tools.scope.${s.scope}`)} · ${baseName(s.root) || s.root} · ${result}`;
}

/** `m:ss` (or `h:mm:ss` from one hour) for a duration in milliseconds. */
export function formatClock(ms) {
  const total = Math.max(0, Math.floor((Number(ms) || 0) / 1000));
  const h = Math.floor(total / 3600), m = Math.floor((total % 3600) / 60), sec = total % 60;
  const ss = String(sec).padStart(2, '0');
  return h ? `${h}:${String(m).padStart(2, '0')}:${ss}` : `${m}:${ss}`;
}

/** `HH:MM:SS` of a timestamp, local time. */
export function timeOfDay(ms) {
  const d = new Date(ms);
  return [d.getHours(), d.getMinutes(), d.getSeconds()].map((x) => String(x).padStart(2, '0')).join(':');
}

/** `s` cut to at most `n` characters by replacing its middle with an ellipsis (keeps the file name visible). */
export function middleEllipsis(s, n) {
  const str = String(s ?? '');
  if (str.length <= n) return str;
  if (n <= 1) return '…'.slice(0, n);
  const tail = Math.ceil((n - 1) / 2), head = n - 1 - tail;
  return `${str.slice(0, head)}…${str.slice(str.length - tail)}`;
}

/** `path` relative to `root` when it lies inside it (any case, either slash); else `path` unchanged. */
export function relativeTo(root, path) {
  const p = String(path ?? '');
  const r = String(root ?? '').replace(/[\\/]+$/, '');
  if (!r) return p;
  const norm = (x) => x.replace(/\//g, '\\').toLowerCase();
  const np = norm(p), nr = norm(r);
  if (np === nr) return '';
  return np.startsWith(`${nr}\\`) ? p.slice(r.length + 1) : p;
}

/** Runs that appeared and runs that left between two `scanning` lists, by token. */
export function scanningDiff(prev, next) {
  const before = new Map((prev ?? []).filter((r) => r?.token != null).map((r) => [r.token, r]));
  const after = new Map((next ?? []).filter((r) => r?.token != null).map((r) => [r.token, r]));
  return {
    started: [...after.values()].filter((r) => !before.has(r.token)),
    ended: [...before.values()].filter((r) => !after.has(r.token)),
  };
}

/** The report summary written by a run that ended: same tool, root and scope, started at or after it. */
export function matchReport(run, reports) {
  const same = (reports ?? []).filter((s) => s.toolId === run.toolId && s.root === run.root && s.scope === run.scope
    && s.startedMs >= (run.startedMs ?? 0));
  return same.sort((a, b) => a.startedMs - b.startedMs)[0] ?? null;
}

/** One run in the console: `tool · scope · folder` (+ `step i/n`). */
export function runTitle(run, t) {
  const p = run.progress ?? {};
  const step = p.steps > 1 ? ` · ${t('tools.con.step', { i: p.step, n: p.steps })}` : '';
  return `${run.toolName} · ${t(`tools.scope.${run.scope}`)} · ${baseName(run.root) || run.root}${step}`;
}

/** How a run ended, from its full report. */
export function runEndLine(report, t) {
  if (report.stopped) return t('tools.con.stopped');
  if (report.timedOut) return t('tools.con.timedOut', { time: formatClock(report.durationMs) });
  if (report.error) return t('tools.con.failed', { error: report.error });
  const n = report.findings?.length ?? 0;
  return `${t('tools.con.done', { time: formatClock(report.durationMs) })} · ${n ? t('tools.findings', { n }) : t('tools.con.nothing')}`;
}

/** Arguments are typed one per line (no shell, no quoting rules). */
export function parseArgs(text) {
  return String(text ?? '').split(/\r?\n/).map((l) => l.trim()).filter(Boolean);
}
export const argsText = (args) => (args ?? []).join('\n');

/** A tool from the form values, or `{ error }` (a translation key). */
export function toolFromForm(f) {
  const name = String(f.name ?? '').trim();
  const command = String(f.command ?? '').trim();
  if (!name) return { error: 'tools.errName' };
  if (!command) return { error: 'tools.errCommand' };
  const scopes = SCOPES.filter((s) => (f.scopes ?? []).includes(s));
  if (!scopes.length) return { error: 'tools.errScope' };
  const timeout = Math.min(1800, Math.max(1, Math.round(Number(f.timeoutSecs)) || 120));
  const format = FORMATS.includes(f.format) ? f.format : 'raw';
  return {
    tool: { id: '', name, command, args: parseArgs(f.args), format, scopes, timeoutSecs: timeout, autoRun: false },
  };
}

/** Custom tools can be removed; the three presets stay (their command is a setting you can change). */
export const isPreset = (def) => PRESET_IDS.has(def?.id);

/**
 * Builds the page in `root`.
 * deps : { invoke, t, toast(text, isError), openFinding(path, line), sessions(): [{id, name}], folders(): [{path, name}] }
 */
export function createToolsPanel(root, deps) {
  const { t } = deps;
  let tools = [];
  let dto = { running: 0, scanning: [], reports: [], issues: { sessions: {}, files: [] } };
  let shown = null;          // report being read
  let shownPath = '';        // its file
  let session = '';
  let folder = '';

  const el = (tag, cls, text) => {
    const e = document.createElement(tag);
    if (cls) e.className = cls;
    if (text != null) e.textContent = text;
    return e;
  };
  const fail = (e) => deps.toast(errorText(t, e), true);
  const save = (next) => deps.invoke('set_tools', { tools: next }).then((s) => { tools = s?.tools ?? next; render(); }).catch(fail);

  function run(def, scope) {
    const args = { toolId: def.id, scope, session: scope === 'files' ? session || null : null, folder: scope === 'project' ? folder || null : null };
    deps.invoke('run_tool', args).catch(fail);
  }

  function pick(label, items, value, onChange) {
    const sel = el('select', 'mc-select');
    sel.setAttribute('aria-label', label);
    for (const it of items) {
      const o = el('option', null, it.name);
      o.value = it.id;
      sel.append(o);
    }
    sel.value = value;
    sel.addEventListener('change', () => onChange(sel.value));
    const wrap = el('label', 'mc-t-pick');
    wrap.append(el('span', null, label), sel);
    return wrap;
  }

  function toolRow(def) {
    const li = el('li', 'mc-t-row');
    const head = el('div', 'mc-t-head');
    head.append(el('b', null, def.name), el('code', 'mc-t-cmd', [def.command, ...(def.args ?? [])].join(' ')));
    const btns = el('div', 'mc-t-btns');
    for (const scope of scopeChoices(def)) {
      const b = el('button', 'mc-btn', t(`tools.run.${scope}`));
      b.type = 'button';
      b.disabled = (scope === 'files' && !session) || (scope === 'project' && !folder);
      b.addEventListener('click', () => run(def, scope));
      btns.append(b);
    }
    li.append(head, btns);
    if (scopeChoices(def).includes('files')) {
      const lab = el('label', 'mc-t-auto');
      const cb = el('input');
      cb.type = 'checkbox';
      cb.checked = !!def.autoRun;
      cb.addEventListener('change', () => save(tools.map((x) => (x.id === def.id ? { ...x, autoRun: cb.checked } : x))));
      lab.append(cb, el('span', null, t('tools.auto')));
      li.append(lab);
    }
    if (!isPreset(def)) {
      const del = el('button', 'mc-btn mc-t-del', t('tools.delete'));
      del.type = 'button';
      del.addEventListener('click', () => save(tools.filter((x) => x.id !== def.id)));
      li.append(del);
    }
    return li;
  }

  function reportList() {
    const sec = el('section', 'mc-t-sec');
    const head = el('div', 'mc-t-reports-head');
    head.append(el('h2', null, t('tools.reports')));
    if (dto.reports.length) {
      const confirming = clearArmed > Date.now();
      const all = el('button', `mc-btn mc-t-clear-all${confirming ? ' is-armed' : ''}`, t(confirming ? 'tools.clearConfirm' : 'tools.clearAll'));
      all.type = 'button';
      all.addEventListener('click', () => {
        if (clearArmed <= Date.now()) {
          clearArmed = Date.now() + CONFIRM_MS;
          setTimeout(() => { if (clearArmed && clearArmed <= Date.now()) { clearArmed = 0; if (!shown) render(); } }, CONFIRM_MS + 50);
          render();
          return;
        }
        clearArmed = 0;
        deps.invoke('clear_reports').catch(fail);
      });
      head.append(all);
    }
    sec.append(head);
    if (!dto.reports.length) { sec.append(el('p', 'mc-muted', t('tools.noReports'))); return sec; }
    const ul = el('ul', 'mc-t-reports');
    for (const s of dto.reports) {
      const li = el('li', 'mc-t-report-row');
      const b = el('button', `mc-t-report${s.stopped ? ' is-stopped' : s.failed ? ' is-failed' : s.findings ? ' has-findings' : ''}`, summaryLine(s, t));
      b.type = 'button';
      b.title = new Date(s.startedMs).toLocaleString();
      b.addEventListener('click', () => deps.invoke('get_report', { id: s.id }).then((r) => { shown = r; shownPath = s.path ?? ''; render(); }).catch(fail));
      const x = el('button', 'mc-t-report-del', '×');
      x.type = 'button';
      x.title = t('tools.deleteReport');
      x.setAttribute('aria-label', t('tools.deleteReport'));
      x.addEventListener('click', () => deps.invoke('delete_report', { id: s.id }).catch(fail));
      li.append(b, x);
      ul.append(li);
    }
    sec.append(ul);
    return sec;
  }

  function reportView() {
    const sec = el('section', 'mc-t-sec mc-t-view');
    const back = el('button', 'mc-btn', t('tools.back'));
    back.type = 'button';
    back.addEventListener('click', () => { shown = null; shownPath = ''; render(); });
    sec.append(back, el('h2', null, `${shown.toolName} · ${baseName(shown.root) || shown.root}`));
    if (shownPath) sec.append(pathRow(shownPath, t('tools.reportPath')));
    if (shown.error) sec.append(el('p', 'mc-t-error', shown.error));
    if (shown.timedOut) sec.append(el('p', 'mc-t-error', t('tools.timedOut')));
    if (shown.stopped) sec.append(el('p', 'mc-muted', t('tools.stoppedLong')));
    const { rows, more } = findingRows(shown);
    if (!shown.error && !shown.stopped && !shown.timedOut && !rows.length && !shown.raw) sec.append(el('p', 'mc-h-head is-ok', t('tools.clean')));
    if (rows.length) {
      const ul = el('ul', 'mc-t-findings');
      for (const r of rows) {
        const li = el('li', 'mc-t-finding');
        const b = el('button', 'mc-h-name', r.label);
        b.type = 'button';
        b.title = r.file;
        b.addEventListener('click', () => deps.openFinding(r.file, r.line));
        li.append(b, el('span', 'mc-t-rule', r.rule), el('p', 'mc-h-reason', r.message));
        ul.append(li);
      }
      sec.append(ul);
      if (more) sec.append(el('p', 'mc-muted', t('tools.more', { n: more })));
    }
    if (shown.raw) sec.append(el('pre', 'mc-t-raw', shown.raw));
    return sec;
  }

  function addForm() {
    const det = el('details', 'mc-t-sec');
    det.append(el('summary', null, t('tools.add')));
    const form = el('form', 'mc-t-form');
    const field = (key, node) => { const l = el('label'); l.append(el('span', null, t(key)), node); return l; };
    const name = el('input'); name.type = 'text'; name.autocomplete = 'off';
    const command = el('input'); command.type = 'text'; command.autocomplete = 'off'; command.spellcheck = false;
    const args = el('textarea'); args.rows = 3; args.spellcheck = false; args.placeholder = '{target}';
    const format = el('select', 'mc-select');
    for (const f of FORMATS) { const o = el('option', null, f); o.value = f; format.append(o); }
    const timeout = el('input'); timeout.type = 'number'; timeout.min = '1'; timeout.max = '1800'; timeout.value = '120';
    const scopes = el('div', 'mc-t-scopes');
    const boxes = SCOPES.map((s) => {
      const l = el('label'); const cb = el('input'); cb.type = 'checkbox'; cb.value = s; cb.checked = s === 'project';
      l.append(cb, el('span', null, t(`tools.scope.${s}`)));
      scopes.append(l);
      return cb;
    });
    const err = el('p', 'mc-t-error'); err.hidden = true;
    const go = el('button', 'mc-btn', t('tools.save')); go.type = 'submit';
    form.append(field('tools.name', name), field('tools.command', command), field('tools.args', args), field('tools.format', format),
      field('tools.timeout', timeout), el('p', 'mc-hint', t('tools.scopes')), scopes, err, go);
    form.addEventListener('submit', (ev) => {
      ev.preventDefault();
      const r = toolFromForm({ name: name.value, command: command.value, args: args.value, format: format.value, timeoutSecs: timeout.value, scopes: boxes.filter((b) => b.checked).map((b) => b.value) });
      err.hidden = !r.error;
      if (r.error) { err.textContent = t(r.error); return; }
      save([...tools, r.tool]);
    });
    det.append(form);
    return det;
  }

  /** Import from a JSON file: preview the merged list (nothing saved), then ask before saving. */
  function importBox() {
    const det = el('details', 'mc-t-sec');
    det.append(el('summary', null, t('tools.import')));
    const body = el('div', 'mc-t-form');
    const file = el('input'); file.type = 'file'; file.accept = '.json,application/json'; file.setAttribute('aria-label', t('tools.import'));
    const out = el('div');
    const reset = () => { out.replaceChildren(); file.value = ''; };
    file.addEventListener('change', async () => {
      const f = file.files?.[0];
      if (!f) return;
      let json;
      try { json = await f.text(); } catch (e) { fail(e); return; }
      deps.invoke('import_tools', { json, apply: false }).then((plan) => {
        const changed = new Set([...(plan.added ?? []), ...(plan.replaced ?? [])]);
        out.replaceChildren();
        if (!changed.size) { out.append(el('p', 'mc-muted', t('tools.importNone', { n: plan.skipped ?? 0 }))); return; }
        out.append(el('p', 'mc-hint', t('tools.importAsk')));
        const ul = el('ul', 'mc-t-list');
        for (const d of plan.tools.filter((x) => changed.has(x.id))) {
          const li = el('li', 'mc-t-row');
          const head = el('div', 'mc-t-head');
          head.append(el('b', null, d.name), el('span', 'mc-t-rule', t(plan.replaced.includes(d.id) ? 'tools.importReplaced' : 'tools.importNew')),
            el('code', 'mc-t-cmd', [d.command, ...(d.args ?? [])].join(' ')));
          li.append(head);
          ul.append(li);
        }
        out.append(ul);
        if (plan.skipped) out.append(el('p', 'mc-muted', t('tools.importSkipped', { n: plan.skipped })));
        const ok = el('button', 'mc-btn', t('tools.importConfirm')); ok.type = 'button';
        const no = el('button', 'mc-btn', t('tools.importCancel')); no.type = 'button';
        ok.addEventListener('click', () => deps.invoke('import_tools', { json, apply: true })
          .then((r) => { tools = r?.settings?.tools ?? tools; reset(); render(); }).catch(fail));
        no.addEventListener('click', reset);
        out.append(ok, no);
      }).catch(fail);
    });
    body.append(el('p', 'mc-hint', t('tools.importHint')), file, out);
    det.append(body);
    return det;
  }

  /** A report file path in monospace with a Copy path button ("Copied" for a moment). */
  function pathRow(path, label) {
    const row = el('div', 'mc-t-path');
    if (label) row.append(el('span', 'mc-t-path-label', label));
    const code = el('code', 'mc-t-path-text', path);
    code.title = path;
    const b = el('button', 'mc-btn mc-t-copy', t('tools.copyPath'));
    b.type = 'button';
    b.addEventListener('click', () => {
      const done = () => { b.textContent = t('tools.copied'); setTimeout(() => { b.textContent = t('tools.copyPath'); }, 1500); };
      const clip = globalThis.navigator?.clipboard;
      if (!clip) { fail(t('tools.copyFailed')); return; }
      clip.writeText(path).then(done, () => fail(t('tools.copyFailed')));
    });
    row.append(code, b);
    return row;
  }

  // ------------------------------------------------------------ console
  const log = [];            // { at, text, kind, path } for this session, oldest first
  const stopping = new Set(); // tokens a Stop was asked for
  let conOpen = false;
  let ticker = null;
  let follow = true;          // the log sticks to its newest line
  let logTop = 0;
  let linger = null;          // timer that folds the console once every run is over
  let hovered = false;
  let clearArmed = 0;         // "Clear all" waits for a second click until this time
  const con = el('section', 'mc-t-console');
  con.addEventListener('mouseenter', () => { hovered = true; armLinger(); });
  con.addEventListener('mouseleave', () => { hovered = false; armLinger(); });
  con.setAttribute('aria-label', t('tools.con.title'));
  const conHead = el('div', 'mc-t-con-head');
  const conTitle = el('b', null, t('tools.con.title'));
  const conCount = el('span', 'mc-t-con-count');
  const conToggle = el('button', 'mc-btn', '');
  conToggle.type = 'button';
  conToggle.addEventListener('click', () => { conOpen = !conOpen; renderConsole(); });
  const conClear = el('button', 'mc-btn', t('tools.con.clear'));
  conClear.type = 'button';
  conClear.addEventListener('click', () => { log.length = 0; renderConsole(); });
  conHead.append(conTitle, conCount, conClear, conToggle);
  const conRuns = el('div', 'mc-t-con-runs');
  const conLog = el('ol', 'mc-t-con-log');
  conLog.addEventListener('scroll', () => {
    if (!conLog.isConnected || !conLog.clientHeight) return;
    logTop = conLog.scrollTop;
    follow = conLog.scrollHeight - conLog.scrollTop - conLog.clientHeight < 24;
  });
  const conBody = el('div', 'mc-t-con-body');
  conBody.append(conRuns, conLog);
  con.append(conHead, conBody);

  function addLog(text, kind, path) {
    log.push({ at: Date.now(), text, kind, path: path || '' });
    if (log.length > MAX_LOG) log.splice(0, log.length - MAX_LOG);
  }

  function runCard(run) {
    const card = el('div', 'mc-t-run');
    card.append(el('div', 'mc-t-run-title', runTitle(run, t)));
    const elapsed = Math.max(0, Date.now() - (run.startedMs ?? Date.now()));
    const limit = (run.timeoutSecs ?? 0) * 1000;
    const bar = el('div', 'mc-t-bar');
    const fill = el('div', 'mc-t-bar-fill');
    fill.style.width = `${limit ? Math.min(100, (elapsed / limit) * 100) : 0}%`;
    bar.append(fill);
    const meta = el('div', 'mc-t-run-meta');
    meta.append(el('span', 'mc-t-clock', `${formatClock(elapsed)} / ${formatClock(limit)}`));
    const p = run.progress ?? {};
    if (p.filesRead) meta.append(el('span', null, t('tools.con.filesRead', { n: p.filesRead })));
    const stop = el('button', 'mc-btn mc-t-stop', t(stopping.has(run.token) ? 'tools.con.stopping' : 'tools.con.stop'));
    stop.type = 'button';
    stop.disabled = stopping.has(run.token);
    stop.addEventListener('click', () => {
      stopping.add(run.token);
      renderConsole();
      deps.invoke('stop_tool', { token: run.token }).catch((e) => { stopping.delete(run.token); renderConsole(); fail(e); });
    });
    meta.append(stop);
    card.append(bar, meta);
    if (p.current) {
      const rel = relativeTo(run.root, p.current);
      const cur = el('div', 'mc-t-current', middleEllipsis(rel, CURRENT_CHARS));
      cur.title = rel;
      card.append(cur);
    }
    return card;
  }

  function renderConsole() {
    const runs = dto.scanning ?? [];
    con.hidden = !runs.length && !log.length && !conOpen;
    const queued = Math.max(dto.running ?? 0, runs.length);   // same count as the page: queued jobs included
    conCount.textContent = queued ? t('tools.running', { n: queued }) : '';
    conToggle.textContent = t(conOpen ? 'tools.con.collapse' : 'tools.con.expand');
    conToggle.setAttribute('aria-expanded', String(conOpen));
    conBody.hidden = !conOpen;
    con.classList.toggle('is-open', conOpen);
    if (!conOpen) return;
    conRuns.replaceChildren(...(runs.length ? runs.map(runCard) : [el('p', 'mc-muted', t('tools.con.idle'))]));
    conLog.replaceChildren(...log.map((e) => {
      const li = el('li', `mc-t-con-line${e.kind ? ` is-${e.kind}` : ''}`);
      li.append(el('span', 'mc-t-con-time', timeOfDay(e.at)), el('span', null, e.text));
      if (e.path) li.append(pathRow(e.path));
      return li;
    }));
    // newest at the bottom: follow it unless the log was scrolled up to read older lines (the page re-render
    // moves the console, which resets its scroll position: put it back)
    conLog.scrollTop = follow ? conLog.scrollHeight : logTop;
  }

  /** Once nothing runs and the console is not hovered, it folds and empties its log after a while. */
  function armLinger() {
    if (linger) { clearTimeout(linger); linger = null; }
    const idle = !(dto.scanning ?? []).length && !(dto.running ?? 0);
    if (!idle || hovered || (!conOpen && !log.length)) return;
    linger = setTimeout(() => {
      linger = null;
      if ((dto.scanning ?? []).length || dto.running || hovered) return;
      log.length = 0;
      conOpen = false;
      follow = true;
      renderConsole();
    }, CONSOLE_LINGER_MS);
  }

  /** The elapsed clocks tick every second while something runs. */
  function syncTicker() {
    const busy = (dto.scanning ?? []).length > 0;
    if (busy && !ticker) ticker = setInterval(renderConsole, 1000);
    if (!busy && ticker) { clearInterval(ticker); ticker = null; }
  }

  const where = (run) => `${run.toolName} · ${t(`tools.scope.${run.scope}`)} · ${baseName(run.root) || run.root}`;

  /** Logs the runs that started and ended between two `mem://tools` states. */
  function noteRuns(prev, next) {
    const { started, ended } = scanningDiff(prev.scanning, next.scanning);
    for (const r of started) addLog(`${t('tools.con.started')} ${where(r)}`, 'start');
    if (started.length) conOpen = true;
    for (const r of ended) {
      stopping.delete(r.token);
      const s = matchReport(r, next.reports);
      if (!s) { addLog(`${where(r)}: ${t('tools.con.noReport')}`, 'fail'); continue; }
      const kind = s.stopped ? 'stop' : s.failed ? 'fail' : s.findings ? 'found' : 'ok';
      const entry = { at: Date.now(), text: `${where(r)}: …`, kind, path: s.path ?? '' };
      log.push(entry);
      if (log.length > MAX_LOG) log.splice(0, log.length - MAX_LOG);
      // The full report gives the duration and the error text.
      deps.invoke('get_report', { id: s.id })
        .then((rep) => { entry.text = `${where(r)}: ${runEndLine(rep, t)}`; renderConsole(); })
        .catch(() => { entry.text = `${where(r)}: ${summaryLine(s, t)}`; renderConsole(); });
    }
  }

  function render() {
    if (shown) { root.replaceChildren(reportView(), con); renderConsole(); return; }
    const sessions = deps.sessions();
    const folders = deps.folders();
    if (!sessions.some((s) => s.id === session)) session = sessions[0]?.id ?? '';
    if (!folders.some((f) => f.path === folder)) folder = folders[0]?.path ?? '';
    const run_ = el('section', 'mc-t-sec');
    run_.append(el('p', 'mc-hint', t('tools.hint')));
    if (sessions.length) run_.append(pick(t('tools.session'), sessions, session, (v) => { session = v; render(); }));
    if (folders.length) run_.append(pick(t('tools.folder'), folders.map((f) => ({ id: f.path, name: f.name })), folder, (v) => { folder = v; render(); }));
    if (dto.running) run_.append(el('p', 'mc-t-running', t('tools.running', { n: dto.running })));
    const ul = el('ul', 'mc-t-list');
    tools.forEach((d) => ul.append(toolRow(d)));
    run_.append(ul);
    root.replaceChildren(run_, reportList(), formNode, importNode, con);
    renderConsole();
  }

  const importNode = importBox();
  const formNode = addForm();   // built once: a run finishing never wipes what is being typed
  render();
  return {
    setTools(list) { tools = list ?? []; render(); },
    setState(d) {
      const next = d ?? dto;
      noteRuns(dto, next);
      dto = next;
      syncTicker();
      armLinger();
      if (!shown) render(); else renderConsole();
    },
    /** `mem://tool-progress`: the runs being executed, with their progress (no report list). */
    setProgress(runs) {
      const byToken = new Map((runs ?? []).map((r) => [r.token, r]));
      dto = { ...dto, scanning: (dto.scanning ?? []).map((r) => byToken.get(r.token) ?? r) };
      renderConsole();
    },
    /** Sessions or folders changed: refresh the pickers. */
    refresh() { if (!shown) render(); },
  };
}
