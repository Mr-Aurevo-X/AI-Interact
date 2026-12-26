// Right column of the full window: the Activity, Memory and Code tabs' live content (readable action
// feed, files written today, memory figures, code scan figures). Replaces the floating HUD panels.
// Pure wording comes from activity.js and the i18n table; all text goes through textContent.
import { codeAction, memoryAction, sentence, createDayLog, ICON } from './activity.js';
import { badgeColor } from './session-key.js';

const FEED_MAX = 60;
const TODAY_SHOWN = 12;
const LANG_COLOR = ['#00e5ff', '#ff8a1f', '#39ff88', '#b84dff', '#ffd24d', '#ff5c8a', '#7fb5d8'];

function h(tag, cls, text) {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text != null) e.textContent = text;
  return e;
}
const fmt = (n, lang) => Number(n).toLocaleString(lang === 'fr' ? 'fr-FR' : 'en-US');
function fmtCount(n, lang) {
  const loc = lang === 'fr' ? 'fr-FR' : 'en-US';
  if (n >= 1e6) return `${(n / 1e6).toLocaleString(loc, { maximumFractionDigits: 1 })} M`;
  if (n >= 1e4) return `${(n / 1e3).toLocaleString(loc, { maximumFractionDigits: 1 })} k`;
  return fmt(n, lang);
}
function fmtBytes(b, lang) {
  const u = lang === 'fr' ? ['o', 'Ko', 'Mo', 'Go', 'To'] : ['B', 'KB', 'MB', 'GB', 'TB'];
  let i = 0;
  while (b >= 1024 && i < u.length - 1) { b /= 1024; i += 1; }
  return `${b.toLocaleString(lang === 'fr' ? 'fr-FR' : 'en-US', { maximumFractionDigits: i ? 1 : 0 })} ${u[i]}`;
}

/** Figure tiles: [{ key, label, value, color }] -> grid, values updated in place. */
function tiles(box, defs) {
  const cells = {};
  box.replaceChildren(...defs.map(([key, color]) => {
    const c = h('div', 'mc-tile');
    c.style.setProperty('--tile', `var(--${color})`);
    const v = h('b', 'mc-tile-v', '—');
    const k = h('span', 'mc-tile-k');
    c.append(v, k);
    cells[key] = { v, k };
    return c;
  }));
  return cells;
}

/**
 * @param {Record<string, HTMLElement>} els  feed, today, memTiles, latest, codeTiles, langs, scanFoot, rootLine
 * @param {{ t: Function, lang: string, storage?: Storage, onOpenMemory?: (id: string) => void,
 *           whoOf?: (session: string) => { name: string, agent: string, label: string } | null }} opts
 */
export function createColumn(els, { t, lang = 'en', storage = window.localStorage, onOpenMemory = () => {}, whoOf = () => null }) {
  const day = createDayLog(storage);
  const items = [];   // { a, ts, id, who }
  const mem = tiles(els.memTiles, [['mems', 'cyan'], ['projects', 'orange'], ['sessions', 'green'], ['recalled', 'violet']]);
  const MEM_LABEL = { mems: 'mem.count', projects: 'mem.projects', sessions: 'mem.sessions', recalled: 'mem.recalled' };
  const code = tiles(els.codeTiles, [['dirs', 'cyan'], ['files', 'cyan'], ['lines', 'green'], ['code', 'cyan'], ['langs', 'violet'], ['size', 'orange']]);
  const CODE_LABEL = { dirs: 'code.dirs', files: 'code.files', lines: 'code.lines', code: 'code.codeFiles', langs: 'code.langs', size: 'code.size' };
  let stats = { mems: 0, projects: 0, sessions: 0 };
  let scan = null, scanState = 'pending', roots = 1, root = '', treeCounts = null;

  const clock = (ts) => new Date(ts).toLocaleTimeString(lang === 'fr' ? 'fr-FR' : 'en-US', { hour: '2-digit', minute: '2-digit' });

  function row(it) {
    const li = h('li', 'mc-ev');
    li.dataset.kind = it.a.kind;
    const text = sentence(it.a, t);
    li.append(h('i', 'mc-ev-ic', it.a.icon), h('span', 'mc-ev-txt', text));
    if (it.who) {
      const who = h('small', 'mc-ev-who');
      const dot = h('i', `agent-dot is-${it.who.agent}`);
      if (dot.style) dot.style.color = badgeColor(it.who.agent);
      dot.setAttribute('role', 'img'); dot.setAttribute('aria-label', it.who.label);
      who.append(dot, it.who.name);
      li.append(who);
    }
    li.append(h('time', 'mc-ev-t', clock(it.ts)));
    li.title = [text, it.who?.label, it.who?.name].filter(Boolean).join(' · ');
    if (it.id) {
      li.classList.add('is-link');
      li.tabIndex = 0;
      li.addEventListener('click', () => onOpenMemory(it.id));
      li.addEventListener('keydown', (e) => { if (e.key === 'Enter') onOpenMemory(it.id); });
    }
    return li;
  }
  function emptyFeed() { return h('li', 'mc-ev-empty', t('feed.empty')); }
  function renderFeed() { els.feed.replaceChildren(...(items.length ? items.map(row) : [emptyFeed()])); }
  function push(it) {
    items.unshift(it);
    if (items.length > FEED_MAX) items.length = FEED_MAX;
    els.feed.querySelector('.mc-ev-empty')?.remove();
    els.feed.prepend(row(it));
    while (els.feed.childElementCount > FEED_MAX) els.feed.lastElementChild.remove();
  }

  function renderToday() {
    const v = day.view(Date.now());
    if (!v.files.length && !v.edits) { els.today.replaceChildren(h('li', 'mc-today-empty', t('today.empty'))); }
    else {
      const rows = v.files.slice(0, TODAY_SHOWN).map((f) => {
        const li = h('li', 'mc-today-row');
        li.append(h('i', 'mc-ev-ic', ICON.write), h('span', 'mc-today-name', f.name), h('small', null, f.n > 1 ? `×${f.n}` : ''));
        li.title = f.path;
        return li;
      });
      if (v.edits) rows.push(h('li', 'mc-today-empty', t('today.edits', { n: v.edits })));
      els.today.replaceChildren(...rows);
    }
    mem.recalled.v.textContent = fmt(v.recalls, lang);
  }

  function renderMem() {
    for (const [k, key] of Object.entries(MEM_LABEL)) mem[k].k.textContent = t(key);
    mem.mems.v.textContent = fmt(stats.mems, lang);
    mem.projects.v.textContent = fmt(stats.projects, lang);
    mem.sessions.v.textContent = fmt(stats.sessions, lang);
  }

  function renderCode() {
    for (const [k, key] of Object.entries(CODE_LABEL)) code[k].k.textContent = t(key);
    const foot = els.scanFoot;
    foot.classList.toggle('is-run', scanState === 'running');
    if (!roots) {
      for (const c of Object.values(code)) c.v.textContent = '—';
      foot.textContent = t('code.noFolder');
      els.langs.replaceChildren();
      els.rootLine.textContent = '';
      return;
    }
    els.rootLine.textContent = root ? t('code.root', { x: root }) : '';
    if (!scan) {
      code.dirs.v.textContent = treeCounts ? fmtCount(treeCounts.dirs, lang) : '—';
      code.files.v.textContent = treeCounts ? fmtCount(treeCounts.files, lang) : '—';
      foot.textContent = scanState === 'running' ? t('code.running') : t('code.pending');
      return;
    }
    const s = scan;
    code.dirs.v.textContent = fmtCount(s.dirs, lang);
    code.files.v.textContent = fmtCount(s.files, lang);
    code.lines.v.textContent = fmtCount(s.lines, lang);
    code.code.v.textContent = fmtCount(s.codeFiles, lang);
    code.langs.v.textContent = String(s.langs.length);
    code.size.v.textContent = fmtBytes(s.bytes + s.ignBytes, lang);
    code.size.v.parentElement.title = s.ignBytes ? t('code.ignored', { x: fmtBytes(s.bytes, lang) }) : '';
    if (scanState !== 'running') {
      const secs = (s.ms / 1000).toLocaleString(lang === 'fr' ? 'fr-FR' : 'en-US', { maximumFractionDigits: 1 });
      foot.textContent = t('code.done', { s: secs, time: clock(scan.at) });
    } else foot.textContent = t('code.running');
    const top = s.langs.slice(0, 7);
    const max = top[0]?.lines || 1;
    els.langs.replaceChildren(...top.map((l, i) => {
      const r = h('div', 'mc-lang');
      const bar = h('span', 'mc-lang-bar');
      const fill = h('i');
      fill.style.width = Math.max(2, Math.round((l.lines / max) * 100)) + '%';
      fill.style.background = LANG_COLOR[i % LANG_COLOR.length];
      bar.append(fill);
      r.append(h('span', 'mc-lang-n', l.name), bar, h('span', 'mc-lang-c', fmtCount(l.lines, lang)));
      r.title = `${l.name}: ${fmt(l.files, lang)} · ${fmt(l.lines, lang)}`;
      return r;
    }));
  }

  renderFeed(); renderToday(); renderMem(); renderCode();
  // the day changes at midnight: the "today" list and counter empty themselves
  const tick = setInterval(renderToday, 60000);

  return {
    /** `mem://code`. */
    code(c) {
      const a = codeAction(c);
      push({ a, ts: Date.now(), id: null, who: c?.session ? whoOf(c.session) : null });
      if (day.code(c, Date.now())) renderToday();
    },
    /** `mem://event`; `id` = graph node of the memory (click opens its card), `name` = its display name. */
    memory(e, id, name) {
      const a = memoryAction(e, name);
      if (!a) return;
      push({ a, ts: e?.ts_ms ?? Date.now(), id: id ?? null, who: e?.session ? whoOf(e.session) : null });
      if (e.kind === 'recall') { day.recall(Date.now()); renderToday(); }
    },
    /** A session is over, with or without a SessionEnd hook. */
    sessionEnd(session) { day.end(session); },
    setStats(s) { stats = { ...stats, ...s }; renderMem(); },
    setLatest(buttons) { els.latest.replaceChildren(...(buttons.length ? buttons : [h('p', 'mc-empty', t('mem.none'))])); },
    setTree(r, nodes) {
      root = r || '';
      let dirs = 0, files = 0;
      for (const isDir of nodes.values()) if (isDir) dirs += 1; else files += 1;
      treeCounts = nodes.size ? { dirs, files } : null;
      renderCode();
    },
    /** Result of get_code_scan; null = a scan is running. */
    setScan(s) {
      if (!s) scanState = 'running';
      else { scan = { ...s, at: Date.now() }; scanState = 'done'; }
      renderCode();
    },
    setRoots(n) { roots = n; if (!n) { scan = null; scanState = 'pending'; } renderCode(); },
    setLang(nextT, nextLang) { t = nextT; lang = nextLang; renderFeed(); renderToday(); renderMem(); renderCode(); },
    dispose() { clearInterval(tick); },
  };
}
