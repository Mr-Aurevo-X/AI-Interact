// The board: one card per coordination, its team, what the documents say of the progress, and the short messages to copy.
// A message goes to the clipboard on the owner's click only, nothing is sent and no document is changed. Two windows act on the folder,
// on the owner's click too (care-dialog.js): a new takeover document, and the Recycle Bin once the mission is closed.
import { FACES, mountFace } from '../faces/catalog.js';
import { FILTERS, LEVELS, STATES, TONE, aisOf, cardsOf, figures, historyOf, kindOf, messagesOf, outsideDocs, pick, presenceOf } from './board-model.js';
import { LISTS, alertsOf, cardOf, countAlerts, inList, sentenceOf } from './alerts-model.js';
import { openDoc, openOutside } from './doc-dialog.js';
import { openResume, openTidy } from './care-dialog.js';
import { canResume, closeMessage, closingOf } from './resume.js';
import { h, icon } from './dom.js';
import { visibleAlerts } from './model.js';

const FACE = { claude: 'blob', codex: 'robot', gemini: 'ghost', muse: 'cat' };
const TABS = ['messages', 'lots', 'docs', 'history', 'closing'];
const PAGE = 30;                 // cards drawn at once: a long list stays quick
const portraits = new Map();

/** A still picture of a face: dozens of moving ones would keep the processor busy for nothing. */
function portrait(name) {
  const key = FACE[kindOf(name)];
  const box = h('span', { cls: 'cb-pic', attrs: { 'aria-hidden': 'true' } });
  if (!key || !Object.hasOwn(FACES, key)) { box.textContent = [...String(name).trim()][0]?.toUpperCase() ?? '?'; return box; }
  if (!portraits.has(key)) {
    const host = document.createElement('div'), f = mountFace(host, key), c = host.querySelector('canvas');
    portraits.set(key, c ? c.toDataURL() : ''); f.dispose();
  }
  if (portraits.get(key)) box.append(h('img', { attrs: { src: portraits.get(key), alt: '' } }));
  return box;
}

export async function copyText(text) {
  try { await navigator.clipboard.writeText(text); return true; } catch (_) { return false; }
}

/** `v`: what the view lends (texts, dates, dialogs). `screen()` gives the nodes, `sig()` what they depend on beside the snapshot. */
export function createBoard(v) {
  const { t, btn, api, toast } = v;
  const tb = (k, vars) => t(`coord.b.${k}`, vars);
  const filter = { state: 'open', project: '', ai: '', level: '' };
  let sel = null, tab = 'messages', shown = PAGE, picked = false, dialog = null, cards = [];
  let listing = null;              // the alerts in place of the cards: 'todo' | 'seen' | 'info'

  const redraw = () => v.redraw();
  const nameOf = (c) => (c.private ? t('coord.privateProject') : c.projectName || tb('noProject'));
  const stateChip = (s) => h('span', { cls: `cb-st${TONE[s] ? ` is-${TONE[s]}` : ''}`, text: tb(`st.${STATES.includes(s) ? s : 'unknown'}`) });
  const when = (ms) => (ms ? tb('updated', { when: v.when(ms) }) : tb('noDate'));
  const setFilter = (change) => { Object.assign(filter, change); shown = PAGE; redraw(); };

  function select(key, name, list, value) {
    return h('select', { cls: 'cb-select', attrs: { 'aria-label': name }, dataset: { fk: `board-${key}` }, on: { change: (e) => setFilter({ [key]: e.target.value }) } },
      list.map(([id, text]) => h('option', { text, attrs: { value: id, selected: id === value } })));
  }
  function filters() {
    const projects = (v.snap().config?.projects ?? []).filter((p) => cards.some((c) => c.project === p.id));
    const list = [['', t('coord.allProjects')], ...projects.map((p) => [p.id, p.private ? t('coord.privateProject') : p.label])];
    if (cards.some((c) => !c.project)) list.push(['?', tb('untracked')]);
    return h('div', { cls: 'cb-bfilters', attrs: { role: 'group', 'aria-label': tb('filters') } },
      select('state', tb('byState'), FILTERS.map((k) => [k, tb(`flt.${k}`)]), filter.state), select('project', t('coord.project'), list, filter.project),
      select('ai', tb('byAi'), [['', tb('allAis')], ...aisOf(cards)], filter.ai), select('level', tb('byLevel'), [['', tb('allLevels')], ...LEVELS.map((l) => [l, tb(`lv.${l}`)])], filter.level));
  }

  function strip() {
    const f = figures(cards), files = visibleAlerts(v.snap().changes, v.seen()).length;
    const item = (key, n, on, cls = '', pressed = null) => h('button', { cls: `cb-kpi${n && cls ? ` ${cls}` : ''}`, attrs: { type: 'button', 'aria-pressed': on ? pressed === null ? null : String(pressed) : String(!listing && filter.state === key) }, dataset: { fk: `bkpi-${key}` },
      on: { click: on ?? (() => { listing = null; setFilter({ state: key, project: '', ai: '', level: '' }); }) } }, h('b', { text: String(n) }), h('span', { text: tb(`kpi.${key}`, { n }) }));
    return h('div', { cls: 'cb-strip', attrs: { role: 'group', 'aria-label': t('coord.stripLabel') } },
      item('decision', f.decision, null, 'is-owner'), item('reports', f.reports), item('blocked', f.blocked, null, 'is-bad'), v.snap().alerts ? item('alerts', countAlerts(v.snap()).todo, () => { listing = listing ? null : 'todo'; redraw(); }, 'is-warn', listing !== null) : item('check', f.check, null, 'is-warn'), item('open', f.open),
      files ? item('files', files, v.showFiles, 'is-warn') : null);
  }

  /** What the owner has to know about the places read: a folder that would leave with the project comes first. */
  function notes() {
    const s = v.snap(), out = [], name = (id) => (id ? v.projectLabel(id) : tb('root'));
    for (const p of s.places ?? []) {
      if (p.exposed) out.push(['warn', tb('exposed', { name: name(p.project) })]);
      if (p.state === 'refused' || p.state === 'missing') out.push(['warn', tb(`place.${p.state}`, { name: name(p.project) })]);
      if (p.more) out.push(['warn', tb('tooMany', { name: name(p.project) })]);
    }
    return out.length ? h('div', { cls: 'cb-banner is-warn', attrs: { role: 'status' } }, icon('warn'), h('ul', {}, out.map(([, text]) => h('li', { text })))) : null;
  }

  function progressText(c) {
    if (c.progress) return `${c.progress.percent} %`;
    return c.closed ? '' : tb(c.state === 'doing' || c.state === 'accepted' ? 'running' : 'noProgress');
  }
  function flags(c) {
    const out = [];
    if (c.waits && c.state !== 'decision') out.push(['own', tb('flag.decision')]);
    if (c.stuck && c.state !== 'blocked') out.push(['bad', tb('flag.blocked')]);
    if (!c.closed && c.toCheck) out.push(['', tb('flag.reports', { n: c.toCheck })]);
    if (c.toClose && !c.closed) out.push(['warn', tb('flag.toClose')]);
    if (c.state === 'unknown') out.push(['warn', tb('flag.unknown')]);
    if (c.files.some((f) => f.state !== 'ok')) out.push(['warn', tb('flag.unread')]);
    if (!c.project) out.push(['', tb('untracked')]);
    return out.length ? h('span', { cls: 'cb-flags' }, out.map(([k, text]) => h('span', { cls: k ? `is-${k}` : '', text }))) : null;
  }
  function card(c, on) {
    const pct = progressText(c), lots = c.progress ? tb('lots', { n: c.progress.done, all: c.progress.total }) : null;
    return h('button', { cls: `cb-card${c.waits ? ' is-owner' : ''}${on ? ' is-selected' : ''}`, dataset: { fk: `card-${c.key}` },
      attrs: { type: 'button', 'aria-pressed': String(on), 'aria-label': [nameOf(c), c.title, tb(`st.${c.state}`), pct, lots].filter(Boolean).join(', ') }, on: { click: () => choose(c.key) } },
      h('span', { cls: 'cb-card-head' }, h('b', { text: nameOf(c) }), h('span', { cls: 'cb-muted cb-card-title', text: c.title ?? '' }), h('span', { cls: `cb-pct${c.progress ? '' : ' is-none'}`, text: pct })),
      c.progress ? h('span', { cls: 'cb-track' }, h('i', { attrs: { style: `width:${Math.max(0, Math.min(100, c.progress.percent))}%` } })) : null,
      h('span', { cls: 'cb-muted cb-card-sub' }, stateChip(c.state), h('span', { text: [c.level && tb(`lv.${c.level}`), c.id, lots].filter(Boolean).join(' · ') }), h('span', { dataset: { when: c.updatedMs ?? '' }, text: when(c.updatedMs) })),
      c.members.length ? h('span', { cls: 'cb-team' }, c.members.map((m) => h('span', { cls: 'cb-mate' }, portrait(m.name), h('b', { text: m.name }),
        h('span', { cls: 'cb-muted', text: [m.lead && tb('lead'), m.role && !(m.lead && /^(lead|pilote?)$/i.test(m.role.trim())) ? m.role : null].filter(Boolean).join(', ') }), stateChip(m.state)))) : null,
      flags(c));
  }
  // ---- alerts
  const doc = (c, name, opener) => { dialog = openDoc({ t, api, toast, card: c, name, opener, onClose: () => { dialog = null; } }); };
  function alertRow(a, inCard = null) {
    const c = inCard ?? cardOf(a, cards), s = sentenceOf(a, { name: v.person, state: (x) => tb(`st.${STATES.includes(x) ? x : 'unknown'}`) });
    const where = [c ? nameOf(c) : a.project ? v.projectLabel(a.project) : null, [a.mission, a.also].filter(Boolean).join(' + '), c?.title].filter(Boolean).join(' · ');
    const kind = a.info ? 'info' : a.sure ? 'sure' : 'maybe';
    return h('li', { cls: `cb-al is-${kind}` },
      h('div', { cls: 'cb-al-head' }, h('span', { cls: `cb-chip${kind === 'sure' ? ' is-warn' : ''}`, text: t(`coord.a.${kind}`) }), h('b', { text: t(s.key, s.vars) }), a.ms ? h('time', { cls: 'cb-muted', text: v.moment(a.ms) }) : null),
      inCard || !where ? null : h('span', { cls: 'cb-muted', text: where }),
      s.files.length ? h('span', { cls: 'cb-al-files' }, s.files.map((f) => h('code', { text: f })), a.more ? h('span', { cls: 'cb-muted', text: t('coord.a.more', { n: a.more }) }) : null) : null,
      h('span', { text: t(s.advice) }),
      h('div', { cls: 'cb-btnrow' }, c && !inCard ? btn(t('coord.a.open'), () => { listing = null; Object.assign(filter, { state: 'all', project: '', ai: '', level: '' }); choose(c.key); }, { key: `al-open-${a.id}` }) : null,
        c && a.doc && c.files.some((f) => f.name === a.doc) ? btn(a.doc, (e) => doc(c, a.doc, e.currentTarget), { ic: 'doc', key: `al-doc-${a.id}` }) : null,
        btn(t(a.seen ? 'coord.a.unsee' : 'coord.a.see'), () => v.mark([a.id], !a.seen), { ic: a.seen ? null : 'check', key: `al-see-${a.id}` })));
  }
  function alertsScreen() {
    const n = countAlerts(v.snap()), list = inList(v.snap(), listing);
    return h('section', { cls: 'cb-scroll cb-als', dataset: { scroll: `alerts-${listing}` }, attrs: { 'aria-label': t('coord.a.title') } },
      h('div', { cls: 'cb-btnrow' }, btn(t('coord.a.back'), () => { listing = null; redraw(); v.focus('bkpi-alerts'); }, { ic: 'back', key: 'al-back' }),
        h('div', { cls: 'cb-btnrow', attrs: { role: 'tablist' } }, LISTS.map((l) => btn(`${t(`coord.a.list.${l}`)} (${n[l]})`, () => { listing = l; shown = PAGE; redraw(); }, { cls: l === listing ? 'is-on' : '', key: `al-tab-${l}`, attrs: { role: 'tab', 'aria-selected': String(l === listing) } }))),
        h('span', { cls: 'cb-grow' }), list.length > 1 && listing !== 'seen' ? btn(t('coord.a.seeAll'), () => v.mark(list.map((a) => a.id), true), { ic: 'check', key: 'al-all' }) : null),
      h('p', { cls: 'cb-hint', text: t(list.length ? `coord.a.hint.${listing}` : 'coord.a.none') }),
      list.length ? h('ul', { cls: 'cb-allist' }, list.slice(0, shown).map((a) => alertRow(a))) : null,
      list.length > shown ? btn(tb('more', { n: list.length - shown }), () => { shown += PAGE; redraw(); }, { key: 'al-more' }) : null);
  }
  function choose(key) {
    sel = key; picked = true; tab = 'messages'; redraw();
    if (v.narrow()) v.focus('board-back');
  }

  // ---- detail
  async function copy(text) { toast(tb((await copyText(text)) ? 'copied' : 'copyFail')); }
  /** A private project keeps its folder off the screen: the message copied still holds it, the note says so. */
  const shownText = (c, m) => (c.private && c.folder ? m.text.replace(c.folder, '[…]') : m.text);
  function message(c, m) {
    return h('div', { cls: `cb-msg${m.now ? ' is-now' : ''}` },
      h('div', {}, h('b', { text: m.to ? tb('msgTo', { what: tb(`msg.${m.kind}`), name: m.to }) : tb(`msg.${m.kind}`) }), btn(tb('copy'), () => copy(m.text), { cls: m.now ? 'is-go' : '', key: `msg-${m.kind}-${m.doc}`, attrs: { 'aria-label': tb('copyOf', { what: tb(`msg.${m.kind}`), name: m.to ?? '' }) } })),
      h('code', { text: shownText(c, m) }));
  }
  function messages(c) {
    if (!c.folder) return [h('p', { cls: 'cb-hint', text: tb('noFolder') })];
    const all = messagesOf(c), now = all.filter((m) => m.now), rest = all.filter((m) => !m.now);
    const outside = c.members.filter((m) => outsideDocs(c, m).some((n) => n === m.mission || n === m.resume));
    return [
      now.length ? null : h('p', { cls: 'cb-hint', text: tb(all.length ? 'nothingDue' : 'noMessage') }), ...now.map((m) => message(c, m)),
      rest.length ? h('details', { cls: 'cb-more', dataset: { keep: 'rest' } }, h('summary', { text: tb('others', { n: rest.length }), dataset: { fk: 'msg-rest' } }), rest.map((m) => message(c, m))) : null,
      outside.length && !c.closed ? h('details', { cls: 'cb-more', dataset: { keep: 'outside' } }, h('summary', { text: tb('outside'), dataset: { fk: 'msg-outside' } }), h('p', { cls: 'cb-hint', text: tb('outsideHint') }),
        h('div', { cls: 'cb-btnrow' }, outside.map((m) => btn(tb('outsideFor', { name: m.name }), (e) => { dialog = openOutside({ t, api, toast, card: c, member: m, opener: e.currentTarget, onClose: () => { dialog = null; } }); }, { key: `outside-${m.key}` })))) : null,
      c.private ? h('p', { cls: 'cb-hint' }, icon('lock'), tb('privatePath')) : null,
    ];
  }
  function lots(c) {
    if (!c.lots.length) return [h('p', { cls: 'cb-hint', text: tb('noLots') })];
    return [c.progress?.weighted ? h('p', { cls: 'cb-hint', text: tb('weighted') }) : null, h('ul', { cls: 'cb-lots' }, c.lots.map((l) => h('li', {},
      h('div', {}, h('code', { text: l.id }), h('b', { text: l.owners.map((k) => c.members.find((m) => m.key === k)?.name ?? k).join(', ') || tb('nobody') }), stateChip(l.state)),
      l.result ? h('span', { text: l.result }) : null, l.raw ? h('span', { cls: 'cb-muted', text: tb('written', { text: l.raw }) }) : null, l.depends ? h('span', { cls: 'cb-muted', text: tb('after', { list: l.depends }) }) : null,
      l.reported ? h('span', { cls: 'cb-muted', text: tb('reported') }) : null)))];
  }
  function docs(c) {
    if (!c.files.length) return [h('p', { cls: 'cb-hint', text: tb('noFolder') })];
    return [h('ul', { cls: 'cb-docs' }, c.files.map((f) => h('li', {},
      btn(f.name, (e) => doc(c, f.name, e.currentTarget), { ic: 'doc', key: `doc-${f.name}` }),
      h('span', { cls: 'cb-muted', text: f.ms ? v.moment(f.ms) : '' }), f.state === 'ok' ? null : h('span', { cls: 'cb-chip is-warn', text: tb(`file.${f.state}`) })))),
    btn(tb('showFolder'), () => api.showDoc(c.docs, null).catch(() => toast(tb('showFail'), true)), { ic: 'file', key: 'doc-folder' })];
  }
  function history(c) {
    const list = historyOf(c, v.now(), v.snap().history ?? []);
    if (!list.length) return [h('p', { cls: 'cb-hint', text: tb('noHistory') })];
    return [h('ol', { cls: 'cb-hist' }, list.map((e) => h('li', {}, h('time', { text: v.moment(e.ms) }),
      h('span', { text: e.kind === 'file' ? tb('h.file', { name: e.name }) : tb(e.kind === 'seen' ? (e.who ? 'h.seen' : 'h.seenAll') : e.who ? 'h.report' : 'h.told', { name: e.who, state: tb(`st.${STATES.includes(e.state) ? e.state : 'unknown'}`) }) })))), h('p', { cls: 'cb-hint', text: tb('historyHint') })];
  }
  const care = (open, c, e) => { dialog = open({ t, api, card: c, snap: v.snap(), lang: v.lang, copy: copyText, opener: e.currentTarget, onClose: () => { dialog = null; redraw(); } }); };
  function closing(c) {
    if (!c.folder) return [h('p', { cls: 'cb-hint', text: tb('noFolder') })];
    if (c.closed) return [h('p', { cls: 'cb-hint', text: t(c.state === 'cancelled' ? 'coord.c.cancelled' : 'coord.c.closed') }), h('div', { cls: 'cb-btnrow' }, btn(t('coord.c.open'), (e) => care(openTidy, c, e), { key: 'tidy' })), h('p', { cls: 'cb-hint', text: t('coord.c.never') })];
    const list = closingOf(c, v.snap()), m = closeMessage(c, v.snap()), kind = (x) => (x.ok === null ? 'unknown' : x.ok ? 'yes' : 'no');
    return [h('p', { cls: 'cb-hint', text: t(list.every((x) => x.ok !== false) ? 'coord.k.ready' : 'coord.k.notYet') }),
      h('ul', { cls: 'cb-checks' }, list.map((x) => h('li', { cls: `is-${kind(x)}` }, icon(x.ok === null ? 'help' : x.ok ? 'check' : 'cross'), h('span', {}, h('span', { cls: 'cb-sr', text: `${t(`coord.k.${kind(x)}`)} : ` }), t(`coord.k.${x.key}`), x.list.length ? h('span', { cls: 'cb-muted', text: ` ${x.list.join(', ')}` }) : null)))),
      m ? message(c, m) : null, h('p', { cls: 'cb-hint', text: t('coord.k.hint') })];
  }
  function presence(c) {
    const by = Map.groupBy(c.members, (m) => presenceOf(m.name, c.project, v.snap()));
    return h('ul', { cls: 'cb-plain cb-presence' }, ['here', 'elsewhere', 'none', 'unknown'].filter((k) => by.has(k)).map((k) => h('li', { cls: `is-${k}`, text: tb(`pr.${k}`, { list: [...new Set(by.get(k).map((m) => m.name))].join(', ') }) })));
  }
  function detail(c) {
    if (!c) return h('p', { cls: 'cb-hint', text: tb('pick') });
    const own = c.lots.filter((l) => !l.owners.length && (l.state === 'decision' || l.state === 'blocked') && !c.closed);
    // What the two frames above and the reports tab already say is not said twice.
    const news = alertsOf(c, v.snap()).filter((a) => !a.seen && !a.info && !['decision', 'blocked'].includes(a.kind));
    const asks = c.members.filter((m) => (m.state === 'decision' || m.state === 'blocked') && !c.closed);
    const seg = (id) => btn(tb(`tab.${id}`), () => { tab = id; redraw(); }, { cls: tab === id ? 'is-on' : '', key: `btab-${id}`, attrs: { role: 'tab', 'aria-selected': String(tab === id) } });
    return [btn(t('coord.back'), () => { picked = false; redraw(); v.focus(`card-${c.key}`); }, { ic: 'back', cls: 'cb-back', key: 'board-back' }),
      h('header', {}, h('h2', { text: nameOf(c) }), h('p', { cls: 'cb-muted', text: [c.id, c.title].filter(Boolean).join(' · ') })),
      c.state === 'decision' && !asks.length && !own.length ? h('div', { cls: 'cb-ask is-own' }, h('b', { text: tb('yourCall') }), h('span', { text: tb('yourCallHint') })) : null,
      asks.map((m) => h('div', { cls: `cb-ask is-${m.state === 'decision' ? 'own' : 'bad'}` }, h('b', { text: tb(m.state === 'decision' ? 'yourCall' : 'isBlocked', { name: m.name }) }), m.note ? h('span', { text: m.note }) : null,
        h('span', { cls: 'cb-muted', text: tb('saidBy', { name: m.name, doc: m.from === 'report' && m.report ? m.report : 'TASKS.md' }) }))),
      own.map((l) => h('div', { cls: `cb-ask is-${l.state === 'decision' ? 'own' : 'bad'}` }, h('b', { text: tb(l.state === 'decision' ? 'yourCall' : 'lotBlocked') }), h('span', { text: [l.id, l.result].filter(Boolean).join(' · ') }), h('span', { cls: 'cb-muted', text: tb('inTable') }))),
      news.length ? h('ul', { cls: 'cb-allist' }, news.slice(0, 6).map((a) => alertRow(a, c))) : null,
      canResume(c) ? h('div', { cls: 'cb-btnrow' }, btn(t('coord.r.open'), (e) => care(openResume, c, e), { ic: 'play', key: 'resume' })) : null,
      c.mission ? h('div', { cls: 'cb-btnrow' }, btn(tb('openMission'), () => v.showMission(c.mission), { key: 'open-mission' })) : null,
      c.project ? null : h('div', { cls: 'cb-msg' }, h('span', { text: tb('untrackedHint') }), h('div', {}, btn(tb('addThis'), () => v.addProject(c), { ic: 'plus', key: 'add-this' }))),
      h('div', { cls: 'cb-btnrow', attrs: { role: 'tablist' } }, TABS.map(seg)),
      h('div', { cls: 'cb-tabbody', attrs: { role: 'tabpanel', 'aria-label': tb(`tab.${tab}`) } }, { messages, lots, docs, history, closing }[tab](c)),
      c.members.length ? [h('h3', { text: tb('presence') }), presence(c)] : null].flat();
  }

  return {
    screen() {
      cards = cardsOf(v.snap());
      const list = pick(cards, filter), cur = list.find((c) => c.key === sel) ?? (v.narrow() ? null : list[0]) ?? null;
      const onDetail = v.narrow() && picked && cur;
      if (listing && !v.snap().alerts) listing = null;
      if (listing) return [notes(), strip(), alertsScreen()].filter(Boolean);
      const add = btn(tb('add'), () => v.addProject(null), { ic: 'plus', key: 'board-add' });
      return [notes(), strip(), h('div', { cls: 'cb-btools' }, filters(), h('span', { cls: 'cb-grow' }), add),
        h('div', { cls: `cb-board${onDetail ? ' is-detail' : ''}` },
          h('section', { cls: 'cb-scroll cb-cards', dataset: { scroll: 'board' }, attrs: { 'aria-label': tb('title') } },
            list.length ? list.slice(0, shown).map((c) => card(c, c === cur)) : h('p', { cls: 'cb-hint', text: tb(cards.length ? 'noResult' : 'empty') }),
            list.length > shown ? btn(tb('more', { n: list.length - shown }), () => { shown += PAGE; redraw(); }, { key: 'board-more' }) : null),
          h('aside', { cls: 'cb-scroll cb-bdetail', dataset: { scroll: 'board-detail' }, attrs: { 'aria-label': t('coord.detail') } }, detail(cur)))].filter(Boolean);
    },
    sig: () => JSON.stringify([filter, sel, tab, shown, picked, listing]),
    escape() { if (dialog) return true; if (listing) { listing = null; redraw(); v.focus('bkpi-alerts'); return true; } if (v.narrow() && picked) { picked = false; redraw(); return true; } return false; },
    close() { dialog?.close?.(); },
  };
}
