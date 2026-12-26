// "Map" stage: one bubble per project with its memories inside (click to zoom), or a sortable list. Plain SVG and HTML:
// no 3D, no WebGL, so it stays light and works even when the graphics card does not. Pure helpers first (tested by
// tests/js/flat-map.test.mjs), then the view. Dynamic text goes through textContent.
import { timeAgo } from './inspector.js';
import { sizeText } from './memory-copy.js';

const norm = (p) => String(p ?? '').replace(/\\/g, '/').toLowerCase();
const GAP = 3, PAD = 8, EDGE = 8, LABEL_H = 34, WEEK = 7 * 86400000;
const K_MIN = 0.75, K_MAX = 2.2;          // drawing scale of the circles: never unreadably small, never huge
/** Projects with at most this many memories share one bubble (when there are at least two of them). */
export const SMALL_MAX = 2;
export const SMALL = ':small';            // its slug: no project slug starts with ':'
export const STATES = ['week', 'past', 'never', 'check'];
export const COLUMNS = ['name', 'project', 'bytes', 'modifiedMs', 'lastRecall', 'recalls'];

/** State of a memory: something to check first, then its freshness (read this week, before, never). */
export function stateOf(n, marks, now = Date.now()) {
  const mark = marks?.get(norm(n.id));
  if (mark && mark !== 'stale') return 'check';
  if (n.lastRecall != null && now - n.lastRecall < WEEK) return 'week';
  return n.recalls > 0 || n.lastRecall != null ? 'past' : 'never';
}

/** Radius of a circle: grows with the number of times the memory was read again. */
export const radiusOf = (recalls) => Math.min(20, 5 + 2.4 * Math.log2(1 + Math.max(0, recalls || 0)));

/** Places circles side by side around the first one, without overlap. Returns { spots: [{x, y}], r }. */
export function packCircles(radii) {
  const spots = [];
  let r = 0, from = 0;
  for (const [i, rad] of radii.entries()) {
    let x = 0, y = 0;
    const touches = (j) => { const s = spots[j], dx = s.x - x, dy = s.y - y, min = radii[j] + rad + GAP; return dx * dx + dy * dy < min * min; };
    if (i > 0) {
      // A circle as large as the last one cannot fit where that one did not: the search goes on from there.
      let a = rad === radii[i - 1] ? from : 0, last = 0;
      for (; ; a += Math.min(0.5, 2 / (0.6 * a + 1))) {
        x = Math.cos(a) * 0.6 * a; y = Math.sin(a) * 0.6 * a;
        if (touches(last)) continue;   // usually the same neighbour as one step before
        let j = 0;
        while (j < i && !touches(j)) j++;
        if (j === i) break;
        last = j;
      }
      from = a;
    }
    spots.push({ x, y });
    r = Math.max(r, Math.hypot(x, y) + rad);
  }
  return { spots, r };
}

const byReads = (a, b) => b.recalls - a.recalls || String(a.id).localeCompare(String(b.id));

/** One group per project; the projects with few memories are gathered in one. [{ slug, label, small, list }] */
export function groupBubbles(nodes, projects) {
  const label = new Map(projects.map((p) => [p.slug, p.label]));
  const by = new Map();
  for (const n of nodes) { if (!by.has(n.project)) by.set(n.project, []); by.get(n.project).push(n); }
  const all = [...by].map(([slug, list]) => ({ slug, label: label.get(slug) ?? slug, small: false, list }));
  const few = all.filter((g) => g.list.length <= SMALL_MAX);
  const groups = few.length < 2 ? all : [...all.filter((g) => g.list.length > SMALL_MAX), { slug: SMALL, label: '', small: true, list: few.flatMap((g) => g.list) }];
  for (const g of groups) g.list.sort(byReads);
  return groups.sort((a, b) => b.list.length - a.list.length || a.small - b.small || a.label.localeCompare(b.label));
}

// A bubble takes its circle and the block of its name under it.
const labelBox = (b) => ({ x0: b.x - b.labelW / 2, x1: b.x + b.labelW / 2, y0: b.y + b.r + 4, y1: b.y + b.r + 4 + LABEL_H });
const nearBox = (c, box) => Math.hypot(c.x - Math.max(box.x0, Math.min(c.x, box.x1)), c.y - Math.max(box.y0, Math.min(c.y, box.y1))) < c.r + 4;
function collides(a, b) {
  // Too far apart for circles or names to meet: the cheap answer, most of the time.
  const reach = a.r + b.r + (a.labelW + b.labelW) / 2 + 10;
  if (Math.abs(a.x - b.x) > reach || Math.abs(a.y - b.y) > a.r + b.r + LABEL_H + 10) return false;
  if (Math.hypot(a.x - b.x, a.y - b.y) < a.r + b.r + 10) return true;
  const la = labelBox(a), lb = labelBox(b);
  return (la.x0 < lb.x1 + 8 && lb.x0 < la.x1 + 8 && la.y0 < lb.y1 + 2 && lb.y0 < la.y1 + 2) || nearBox(a, lb) || nearBox(b, la);
}

/** Bubbles ({ r, labelW }) placed around the centre, the first in the middle; `stretch` widens the cloud. Returns its box. */
function placeBubbles(bubbles, stretch) {
  const done = [];
  for (const b of bubbles) {
    let last = null;
    for (let a = 0; ; a += Math.min(0.6, 8 / (1.6 * a + 1))) {
      b.x = Math.cos(a) * 1.6 * a * stretch; b.y = Math.sin(a) * 1.6 * a;
      if (last && collides(last, b)) continue;
      last = done.find((o) => collides(o, b));
      if (!last) break;
    }
    done.push(b);
  }
  const x0 = Math.min(...bubbles.map((b) => b.x - Math.max(b.r, b.labelW / 2))), x1 = Math.max(...bubbles.map((b) => b.x + Math.max(b.r, b.labelW / 2)));
  const y0 = Math.min(...bubbles.map((b) => b.y - b.r)), y1 = Math.max(...bubbles.map((b) => labelBox(b).y1));
  return { x0, y0, w: x1 - x0, h: y1 - y0 };
}

/** Width in pixels kept for the name of a bubble (cut to this width when drawn). */
export const labelWidth = (text, r) => Math.min(Math.max(2 * r, 110), Math.max(56, 7.2 * String(text).length + 8));

/**
 * The whole map in a box of `width` x `height` pixels: the largest circle scale at which every bubble and its name fit.
 * When even the smallest scale does not fit, the map grows downwards. `text(group)` is the name written under a bubble.
 * Returns { width, height, bubbles: [{ slug, label, small, count, x, y, r, labelW }], dots: [{ n, x, y, r, bubble }] }.
 */
export function layoutBubbles(nodes, projects, width, height, text = (g) => g.label) {
  const W = Math.max(Math.floor(width), 240), H = Math.max(Math.floor(height), 200);
  const groups = groupBubbles(nodes, projects).map((g) => {
    const radii = g.list.map((n) => radiusOf(n.recalls));
    return { ...g, radii, ...packCircles(radii) };
  }).sort((a, b) => b.r - a.r);
  if (!groups.length) return { width: W, height: H, bubbles: [], dots: [] };
  const attempt = (k, stretch) => {
    const bubbles = groups.map((g) => { const r = Math.max(20, g.r * k + PAD); return { g, r, labelW: labelWidth(text(g), r) }; });
    return { k, bubbles, box: placeBubbles(bubbles, stretch) };
  };
  const widest = Math.max(...groups.map((g) => g.r));
  const kWide = Math.min(K_MAX, (W / 2 - EDGE - PAD) / widest);   // the largest bubble must fit the width
  const shape = Math.max(0.5, Math.min(3, W / H));
  const fits = (t, h) => t.box.w <= W - 2 * EDGE && (!h || t.box.h <= H - 2 * EDGE);
  let found = null;
  for (let k = kWide; !found && k >= K_MIN; k *= 0.9) {
    for (const s of [shape, shape * 1.35, shape * 0.75]) { const t = attempt(k, s); if (fits(t, true)) { found = t; break; } }
  }
  for (let s = shape, i = 0; !found && i < 6; s *= 0.7, i++) { const t = attempt(Math.min(K_MIN, kWide), s); if (fits(t, false) || i === 5) found = t; }
  const { k, box } = found;
  const outW = Math.max(W, Math.ceil(box.w + 2 * EDGE)), outH = Math.max(H, Math.ceil(box.h + 2 * EDGE));
  const dx = (outW - box.w) / 2 - box.x0, dy = (outH - box.h) / 2 - box.y0;
  const bubbles = [], dots = [];
  for (const b of found.bubbles) {
    const { g } = b, x = b.x + dx, y = b.y + dy;
    bubbles.push({ slug: g.slug, label: g.label, small: g.small, count: g.list.length, x, y, r: b.r, labelW: b.labelW });
    g.list.forEach((n, i) => dots.push({ n, x: x + g.spots[i].x * k, y: y + g.spots[i].y * k, r: g.radii[i] * k, bubble: g.slug }));
  }
  return { width: outW, height: outH, bubbles, dots };
}

/**
 * The memories of one bubble with their names: one cell each, so names never touch. The most read ones are in the middle;
 * the "small projects" bubble goes project by project, in rows, with the project under each name.
 * Returns { width, height, cellW, cellH, r, cells: [{ n, x, y, r }] } (x, y: centre of the circle).
 */
export function layoutZoom(group, projects, width, height) {
  const label = new Map(projects.map((p) => [p.slug, p.label]));
  const W = Math.max(Math.floor(width), 240), H = Math.max(Math.floor(height), 200);
  const list = group.small
    ? [...group.list].sort((a, b) => String(label.get(a.project) ?? a.project).localeCompare(String(label.get(b.project) ?? b.project), undefined, { numeric: true }) || byReads(a, b))
    : [...group.list].sort(byReads);
  const k = list.length <= 12 ? 1.6 : list.length <= 40 ? 1.2 : 0.9;
  const rmax = Math.max(...list.map((n) => radiusOf(n.recalls))) * k;
  const cellW = list.length <= 30 ? 140 : 112, cellH = Math.ceil(2 * rmax + (group.small ? 40 : 26));
  const room = Math.max(1, Math.floor((W - 2 * EDGE) / cellW));
  const rows = Math.max(1, Math.floor((H - 2 * EDGE) / cellH));
  const fit = list.length <= room * rows;
  // A cloud roughly the shape of the window when everything fits; otherwise full rows and a scroll.
  const cols = fit ? Math.min(room, list.length, Math.max(1, Math.ceil(Math.sqrt(list.length * (W / H) * (cellH / cellW))))) : room;
  const nRows = fit ? Math.min(rows, Math.ceil(list.length / cols) + 1) : Math.ceil(list.length / cols);
  let places = [];
  for (let row = 0; row < nRows; row++) for (let col = 0; col < cols; col++) places.push({ col, row });
  if (fit && !group.small) {
    const far = (p) => Math.hypot((p.col - (cols - 1) / 2) * cellW / W, (p.row - (nRows - 1) / 2) * cellH / H);
    places.sort((a, b) => far(a) - far(b));
  }
  places = places.slice(0, list.length);
  const usedRows = Math.max(...places.map((p) => p.row)) + 1, firstRow = Math.min(...places.map((p) => p.row));
  const outH = Math.max(H, (usedRows - firstRow) * cellH + 2 * EDGE);
  const left = (W - cols * cellW) / 2, top = (outH - (usedRows - firstRow) * cellH) / 2;
  const cells = list.map((n, i) => ({
    n, r: radiusOf(n.recalls) * k,
    x: left + (places[i].col + 0.5) * cellW, y: top + (places[i].row - firstRow) * cellH + rmax + 4,
  }));
  return { width: W, height: outH, cellW, cellH, r: rmax, cells };
}

/** A link as a slight curve from one circle to the other. */
export const linkPath = (a, b) => `M${a.x} ${a.y}Q${(a.x + b.x) / 2 - (b.y - a.y) * 0.18} ${(a.y + b.y) / 2 + (b.x - a.x) * 0.18} ${b.x} ${b.y}`;

/** Rows sorted by a column; empty dates always come last, equal rows by name. */
export function sortRows(rows, key, desc) {
  const text = key === 'name' || key === 'project';
  return [...rows].sort((a, b) => {
    const x = a[key], y = b[key];
    if ((x == null) !== (y == null)) return x == null ? 1 : -1;
    const c = x == null ? 0 : text ? String(x).localeCompare(String(y)) : x - y;
    return (desc ? -c : c) || a.name.localeCompare(b.name);
  });
}

/** The direction of a first click on a column: names from A, everything else from the largest or newest. */
export const firstDesc = (key) => key !== 'name' && key !== 'project';

const SVG = 'http://www.w3.org/2000/svg';
const svg = (tag, attrs = {}) => { const e = document.createElementNS(SVG, tag); for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, v); return e; };
const el = (tag, cls, text) => { const e = document.createElement(tag); if (cls) e.className = cls; if (text != null) e.textContent = text; return e; };
const cut = (s, w, char = 7.2) => { const max = Math.max(5, Math.floor(w / char)); return s.length > max ? `${s.slice(0, max - 1)}…` : s; };

/** deps: { t, lang(), pick(id), nameOf(node), store: { get, set } } */
export function createFlatMap(root, deps) {
  const t = (k, v) => deps.t(k, v);
  const VIEW_KEY = 'aiinteract.flatView.v1';
  let data = { nodes: [], edges: [], projects: [], marks: new Map(), names: 'all' };
  let shown = false, dirty = true, view = deps.store.get(VIEW_KEY) === 'list' ? 'list' : 'map';
  let only = null, sort = { key: 'recalls', desc: true }, selected = null, hits = null;
  let zoomed = null;           // slug of the bubble shown alone, or null
  let spots = new Map();       // id -> its circle group or its row
  let at = new Map();          // id -> { x, y } on the map drawn now
  let layer = null, lastSize = '';
  const bar = el('div', 'fm-bar'), body = el('div', 'fm-body'), tip = el('div', 'fm-tip');
  body.tabIndex = -1;
  tip.hidden = true;
  root.replaceChildren(bar, body, tip);

  const button = (cls, text, on) => { const b = el('button', cls, text); b.type = 'button'; b.addEventListener('click', on); return b; };
  const projectLabel = (slug) => data.projects.find((p) => p.slug === slug)?.label ?? slug;
  const bubbleName = (g) => (g.small ? t('flat.small') : g.label);
  const memoriesText = (n) => t('stats.mems', { n });

  function drawBar(states, title) {
    const focus = bar.contains(document.activeElement) ? document.activeElement.dataset.k : null;
    const seg = el('div', 'mc-seg');
    seg.setAttribute('role', 'group');
    for (const v of ['map', 'list']) {
      const b = button(`mc-segbtn${view === v ? ' is-on' : ''}`, t(`flat.${v}`), () => { view = v; deps.store.set(VIEW_KEY, v); render(); });
      b.setAttribute('aria-pressed', String(view === v));
      b.dataset.k = v;
      seg.append(b);
    }
    const chips = el('div', 'fm-states');
    for (const s of STATES) {
      const b = button(`fm-state is-${s}${only === s ? ' is-on' : ''}`, null, () => { only = only === s ? null : s; render(); });
      b.append(el('i'), el('span', null, `${t(`flat.${s}`)} (${states.get(s) ?? 0})`));
      b.title = t(`flat.${s}Title`);
      b.setAttribute('aria-pressed', String(only === s));
      b.dataset.k = s;
      chips.append(b);
    }
    bar.replaceChildren(seg, chips);
    if (view === 'map' && title) {
      const b = button('mc-btn fm-back', t('flat.back'), () => back());
      b.dataset.k = 'back';
      bar.prepend(b);
      // A hidden project name stays off the bar; pointing at it still gives it.
      const name = el('span', 'fm-title', data.names === 'none' && !title.small ? memoriesText(title.list.length) : `${bubbleName(title)} · ${memoriesText(title.list.length)}`);
      name.title = bubbleName(title);
      bar.append(name);
    } else if (view === 'map') bar.append(el('span', 'fm-hint', t('flat.sizeHint')));
    if (focus) bar.querySelector(`[data-k="${focus}"]`)?.focus();
  }

  /** A circle that opens its memory: `tab` makes it reachable with the keyboard (zoomed view). */
  function memory(d, state, tab) {
    const g = svg('g', { class: `fm-mem is-${state(d.n)}` });
    g.dataset.id = d.n.id;
    g.append(svg('circle', { cx: d.x, cy: d.y, r: d.r, class: 'fm-dot' }));
    if (tab) { g.setAttribute('tabindex', '0'); g.setAttribute('role', 'button'); g.setAttribute('aria-label', describe(d.n)); }
    spots.set(d.n.id, g);
    at.set(d.n.id, d);
    return g;
  }

  const text = (cls, x, y, value) => { const e = svg('text', { x, y, class: cls }); e.textContent = value; return e; };

  function drawOverview(s, state, w, h) {
    const L = layoutBubbles(data.nodes, data.projects, w, h, (g) => (data.names === 'none' && !g.small ? memoriesText(g.list.length) : bubbleName(g)));
    s.setAttribute('width', L.width);
    s.setAttribute('height', L.height);
    const dots = Map.groupBy(L.dots, (d) => d.bubble);
    for (const b of L.bubbles) {
      const g = svg('g', { class: `fm-bubble${b.small ? ' is-small' : ''}`, tabindex: 0, role: 'button' });
      g.dataset.bubble = b.slug;
      g.setAttribute('aria-label', `${bubbleName(b)}, ${memoriesText(b.count)}`);
      g.append(svg('circle', { cx: b.x, cy: b.y, r: b.r, class: 'fm-ring' }));
      for (const d of dots.get(b.slug)) g.append(memory(d, state, false));
      const secret = data.names === 'none' && !b.small;
      const name = text(`fm-name${secret ? ' is-secret' : ''}`, b.x, b.y + b.r + 17, cut(bubbleName(b), b.labelW));
      const full = svg('title');
      full.textContent = bubbleName(b);
      name.append(full);
      g.append(name, text('fm-count', b.x, b.y + b.r + 32, secret ? memoriesText(b.count) : String(b.count)));
      s.append(g);
    }
  }

  function drawZoom(s, state, group, w, h) {
    const Z = layoutZoom(group, data.projects, w, h);
    s.setAttribute('width', Z.width);
    s.setAttribute('height', Z.height);
    for (const d of Z.cells) {
      const g = memory(d, state, true);
      const y = d.y + d.r + 14;
      g.append(text('fm-memname', d.x, y, cut(deps.nameOf(d.n), Z.cellW - 8, 6.6)));
      if (group.small) g.append(text(`fm-count${data.names === 'none' ? ' is-secret' : ''}`, d.x, y + 13, cut(projectLabel(d.n.project), Z.cellW - 8, 6)));
      s.append(g);
    }
  }

  function drawMap(state, group) {
    lastSize = `${body.clientWidth}x${body.clientHeight}`;
    const s = svg('svg', { class: `fm-svg${group ? ' is-zoom' : ''}`, role: 'group' });
    s.setAttribute('aria-label', t('flat.aria', { n: data.nodes.length }));
    if (group) drawZoom(s, state, group, body.clientWidth, body.clientHeight);
    else drawOverview(s, state, body.clientWidth, body.clientHeight);
    layer = svg('g', { class: 'fm-links', 'aria-hidden': 'true' });
    s.append(layer);
    body.replaceChildren(s);
  }

  function drawList(state) {
    const now = Date.now();
    const rows = data.nodes.filter((n) => (!only || state(n) === only) && (!hits || hits.has(norm(n.id))))
      .map((n) => ({ ...n, name: deps.nameOf(n), project: projectLabel(n.project) }));
    const cols = COLUMNS.filter((k) => k !== 'project' || data.names !== 'none');
    const table = el('table', 'fm-table'), head = el('tr');
    for (const k of cols) {
      const th = el('th', `is-${k}`);
      th.scope = 'col';
      th.setAttribute('aria-sort', sort.key !== k ? 'none' : sort.desc ? 'descending' : 'ascending');
      const b = button('fm-sort', `${t(`flat.col.${k}`)}${sort.key !== k ? '' : sort.desc ? ' ↓' : ' ↑'}`, () => {
        sort = { key: k, desc: sort.key === k ? !sort.desc : firstDesc(k) };
        render();
        body.querySelector(`[data-k="${k}"]`)?.focus();
      });
      b.dataset.k = k;
      th.append(b);
      head.append(th);
    }
    const tbody = el('tbody');
    for (const r of sortRows(rows, sort.key, sort.desc)) {
      const tr = el('tr'), open = button('fm-open', null, () => {});   // the click is handled once, on the body
      tr.dataset.id = r.id;
      open.append(el('i', `is-${state(r)}`), el('span', null, r.name));
      open.title = r.description || r.name;
      const cell = { name: open, project: r.project, bytes: sizeText(r.bytes ?? 0, deps.lang()), modifiedMs: r.modifiedMs == null ? '—' : timeAgo(r.modifiedMs, now, deps.t),
        lastRecall: timeAgo(r.lastRecall, now, deps.t), recalls: String(r.recalls) };
      for (const k of cols) { const td = el('td', `is-${k}`); td.append(cell[k]); tr.append(td); }
      spots.set(r.id, tr);
      tbody.append(tr);
    }
    const thead = el('thead');
    thead.append(head);
    table.append(thead, tbody);
    body.replaceChildren(table);
    if (!rows.length) body.append(el('p', 'mc-empty', t('flat.none')));
  }

  /** Selection, search hits and the state chosen in the legend: classes only, nothing is laid out again. */
  function paint() {
    for (const [id, e] of spots) {
      e.classList.toggle('is-selected', id === selected);
      e.classList.toggle('is-dim', view === 'map' && ((!!hits && !hits.has(norm(id))) || (!!only && !e.classList.contains(`is-${only}`))));
    }
  }

  const focusKey = () => {
    const a = body.contains(document.activeElement) ? document.activeElement : null;
    return a?.dataset.id ? ['id', a.dataset.id] : a?.dataset.bubble ? ['bubble', a.dataset.bubble] : null;
  };
  const focusOn = (key) => key && [...body.querySelectorAll(`[data-${key[0]}]`)].find((e) => e.dataset[key[0]] === key[1])?.focus({ preventScroll: true });

  function render() {
    if (!shown) { dirty = true; return; }
    dirty = false;
    unpoint();
    const now = Date.now();
    const known = new Map(data.nodes.map((n) => [n.id, stateOf(n, data.marks, now)])), counts = new Map();
    for (const s of known.values()) counts.set(s, (counts.get(s) ?? 0) + 1);
    const state = (n) => known.get(n.id);
    const top = body.scrollTop, focus = focusKey();
    const group = view === 'map' && zoomed ? groupBubbles(data.nodes, data.projects).find((g) => g.slug === zoomed) : null;
    if (view === 'map' && data.nodes.length) zoomed = group?.slug ?? null;
    spots = new Map(); at = new Map(); layer = null;
    body.classList.toggle('is-list', view === 'list');
    drawBar(counts, group);
    if (!data.nodes.length) body.replaceChildren(el('p', 'mc-empty', t('mem.none')));
    else if (view === 'map') drawMap(state, group);
    else drawList(state);
    body.scrollTop = top;
    paint();
    focusOn(focus);
  }

  function zoom(slug) {
    zoomed = slug;
    body.scrollTop = 0;
    render();
    body.querySelector('.fm-svg')?.classList.add('is-entering');
  }

  /** Back to all the bubbles. False when there was nothing to leave. */
  function back() {
    if (!shown || view !== 'map' || !zoomed) return false;
    const from = zoomed;
    zoom(null);
    focusOn(['bubble', from]);
    return true;
  }

  const linksOf = (id) => data.edges.filter((e) => e.from !== e.to && (e.from === id || e.to === id));
  const linkText = (n) => (n ? t('flat.links', { n }) : t('flat.noLinks'));
  const describe = (n) => `${deps.nameOf(n)}, ${projectLabel(n.project)}: ${t(`flat.${stateOf(n, data.marks)}`)}, ${t('flat.reads', { n: n.recalls })}, ${linkText(linksOf(n.id).length)}`;

  /** A memory pointed at or focused: its links are drawn, the other circles step back, its card pops up. */
  function point(id) {
    const n = view === 'map' && id ? data.nodes.find((x) => x.id === id) : null;
    const s = body.querySelector('.fm-svg');
    if (!n || !s || !layer) { unpoint(); return; }
    const links = linksOf(id), near = new Set([id]), paths = [];
    for (const e of links) {
      near.add(e.from); near.add(e.to);
      const a = at.get(e.from), b = at.get(e.to);
      if (a && b) paths.push(svg('path', { d: linkPath(a, b), class: 'fm-link' }));
    }
    layer.replaceChildren(...paths);
    s.classList.toggle('is-linking', links.length > 0);   // nothing to single out: nothing steps back
    for (const [k, e] of spots) e.classList.toggle('is-near', near.has(k));
    tip.replaceChildren(el('b', null, deps.nameOf(n)), el('span', 'fm-tip-project', projectLabel(n.project)), ...(n.description ? [el('span', null, n.description)] : []),
      el('small', null, `${t(`flat.${stateOf(n, data.marks)}`)} · ${t('flat.reads', { n: n.recalls })} · ${linkText(links.length)}`));
    tip.hidden = false;
    const box = root.getBoundingClientRect(), dot = spots.get(id).firstChild.getBoundingClientRect(), w = tip.offsetWidth, h = tip.offsetHeight;
    tip.style.left = `${Math.max(6, Math.min(box.width - w - 6, dot.left + dot.width / 2 - box.left - w / 2))}px`;
    const above = dot.top - box.top - h - 8;
    tip.style.top = `${above > 6 ? above : dot.bottom - box.top + 8}px`;
  }

  function unpoint() {
    tip.hidden = true;
    layer?.replaceChildren();
    body.querySelector('.fm-svg')?.classList.remove('is-linking');
  }

  const idAt = (e) => e.target.closest?.('[data-id]')?.dataset.id ?? null;
  function activate(e) {
    const id = idAt(e), bubble = e.target.closest?.('[data-bubble]')?.dataset.bubble;
    if (id) deps.pick(id);
    else if (bubble) zoom(bubble);
    else if (view === 'map') deps.pick(null);
  }
  body.addEventListener('click', activate);
  body.addEventListener('keydown', (e) => {
    if ((e.key !== 'Enter' && e.key !== ' ') || !(e.target instanceof SVGElement)) return;
    e.preventDefault();
    const fromBubble = !!e.target.dataset.bubble;
    activate(e);
    if (fromBubble) body.querySelector('.fm-mem')?.focus();
  });
  body.addEventListener('pointerover', (e) => { if (view === 'map') point(idAt(e)); });
  body.addEventListener('focusin', (e) => { if (view === 'map' && e.target.matches(':focus-visible')) point(idAt(e)); });
  body.addEventListener('focusout', unpoint);
  body.addEventListener('pointerleave', unpoint);
  body.addEventListener('scroll', () => { tip.hidden = true; });
  new ResizeObserver(() => { if (shown && view === 'map' && body.clientWidth && `${body.clientWidth}x${body.clientHeight}` !== lastSize) render(); }).observe(body);

  return {
    /** Nothing is drawn while the stage is closed or the window hidden. */
    show(on) { shown = !!on; if (shown && dirty) render(); if (!shown) tip.hidden = true; },
    /** nodes: the memories to show (no index, no ghost, filters applied); marks: inspector.js markMap(health). */
    update(next) { data = { ...data, ...next }; render(); },
    setSelected(id) { selected = id || null; paint(); },
    /** Search results (normalized ids), or null. */
    setHits(set) { if (hits === set) return; hits = set; if (view === 'list') render(); else paint(); },
    /** Brings a memory into sight: if another bubble is open, its own one is opened instead. */
    reveal(id) {
      if (view === 'map' && zoomed && !spots.has(id)) {
        const g = groupBubbles(data.nodes, data.projects).find((x) => x.list.some((n) => n.id === id));
        if (g) zoom(g.slug);
      }
      spots.get(id)?.scrollIntoView({ block: 'nearest' });
    },
    back,
    /** A memory was just read or written: its circle or row lights up for a moment. */
    pulse(id) {
      const e = shown && spots.get(id);
      if (!e) return;
      e.classList.remove('is-live');
      e.getBoundingClientRect();   // restarts the animation
      e.classList.add('is-live');
    },
    refresh: render,   // language changed
  };
}
