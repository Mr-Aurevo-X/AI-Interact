// "Weight at startup" block of the Memory tab: what Claude reads before the first message, project by project.
// Pure helpers first (tested), then the DOM. Sizes are estimates; all dynamic text goes through textContent.

const SHOWN = 8;
/** Claude Code advises to keep a CLAUDE.md under this many lines. */
const LONG_LINES = 200;
const PARTS = ['global', 'parent', 'project', 'memory'];

/** Two significant digits: an estimate must not look exact. */
export function roundTokens(n) {
  if (!(n > 0)) return 0;
  const step = 10 ** Math.max(0, Math.floor(Math.log10(n)) - 1);
  return Math.round(n / step) * step;
}

/** Tokens of each part of a project, in loading order, empty parts left out. */
export function partsOf(p) {
  return PARTS.map((part) => ({ part, tokens: p.files.filter((f) => f.part === part).reduce((n, f) => n + f.tokens, 0) }))
    .filter((x) => x.tokens > 0);
}

/** What could be made lighter in a file: `cut` (end of a MEMORY.md never read), `long` (over 200 lines) or null. */
export function adviceOf(f) {
  if (f.cutLines > 0) return { key: 'weight.cut', n: f.cutLines };
  if (f.part !== 'memory' && f.lines > LONG_LINES) return { key: 'weight.long', n: f.lines };
  return null;
}

/** The shared weight (same user-wide files everywhere) and the projects, heaviest first. */
export function weightModel(list) {
  const projects = (list ?? []).filter((p) => p.tokens > 0).map((p) => ({
    ...p, parts: partsOf(p), advice: p.files.map(adviceOf).filter(Boolean).length,
  })).sort((a, b) => b.tokens - a.tokens);
  const shared = projects[0]?.parts.find((x) => x.part === 'global')?.tokens ?? 0;
  return { shared, projects, max: projects[0]?.tokens ?? 0 };
}

/** "CLAUDE.md" alone says little: the last two parts of the path. */
export const shortPath = (p) => String(p).split(/[\\/]/).filter(Boolean).slice(-2).join('/');

function h(tag, cls, text) {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text != null) e.textContent = text;
  return e;
}

/** @param {HTMLElement} root  @param {{ t: Function, lang: string }} opts */
export function createWeightPanel(root, { t, lang }) {
  let list = null, failed = false, all = false;
  const open = new Set();
  const fmt = (n) => roundTokens(n).toLocaleString(lang === 'fr' ? 'fr-FR' : 'en-US');

  function fileRow(f) {
    const li = h('li', 'mc-w-file');
    li.title = f.path;
    li.append(h('i', `mc-w-dot is-${f.part}`), h('span', 'mc-w-path', shortPath(f.path)), h('span', 'mc-w-n', fmt(f.tokens)));
    const a = adviceOf(f);
    if (a) li.append(h('p', 'mc-w-advice', t(a.key, { n: a.n })));
    return li;
  }
  function projectRow(p, max) {
    const d = h('details', 'mc-w-row');
    d.open = open.has(p.slug);
    d.addEventListener('toggle', () => { if (d.open) open.add(p.slug); else open.delete(p.slug); });
    const bar = h('span', 'mc-w-bar');
    for (const x of p.parts) {
      const i = h('i', `is-${x.part}`);
      i.style.width = `${(x.tokens / max) * 100}%`;
      i.title = `${t(`weight.part.${x.part}`)}: ${fmt(x.tokens)}`;
      bar.append(i);
    }
    const name = h('span', 'mc-w-name', p.label);
    name.title = p.label;
    const n = h('span', 'mc-w-n', fmt(p.tokens));
    if (p.advice) { n.classList.add('is-advice'); n.title = t('weight.advice', { n: p.advice }); }
    const sum = h('summary');
    sum.append(name, bar, n);
    const ul = h('ul', 'mc-w-files');
    ul.append(...p.files.map(fileRow));
    d.append(sum, ul);
    return d;
  }
  function render() {
    if (!list) { root.replaceChildren(h('p', 'mc-empty', t(failed ? 'weight.failed' : 'weight.loading'))); return; }
    const m = weightModel(list);
    if (!m.projects.length) { root.replaceChildren(h('p', 'mc-empty', t('weight.none'))); return; }
    const legend = h('p', 'mc-w-legend');
    for (const part of PARTS) {
      if (m.projects.some((p) => p.parts.some((x) => x.part === part))) legend.append(h('i', `mc-w-dot is-${part}`), h('span', null, t(`weight.part.${part}`)));
    }
    const rows = (all ? m.projects : m.projects.slice(0, SHOWN)).map((p) => projectRow(p, m.max));
    const out = [h('p', 'mc-w-intro', m.shared ? t('weight.shared', { x: fmt(m.shared) }) : t('weight.intro')), legend, ...rows];
    if (m.projects.length > SHOWN) {
      const b = h('button', 'mc-btn mc-w-more', all ? t('weight.less') : t('weight.more', { n: m.projects.length - SHOWN }));
      b.type = 'button';
      b.addEventListener('click', () => { all = !all; render(); });
      out.push(b);
    }
    out.push(h('p', 'mc-w-foot', t('weight.foot')));
    root.replaceChildren(...out);
  }
  render();
  return {
    update(next) { list = next; failed = false; render(); },
    fail() { failed = true; render(); },
    setLang(nextT, nextLang) { t = nextT; lang = nextLang; render(); },
  };
}
