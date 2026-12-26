// The Coordination view: who works on what, what waits for the owner, which reserved files changed. Documents are the
// reference and none is ever changed; care-dialog.js creates one or moves some to the Recycle Bin, on the owner's click only. Layout of proposal 3 of the prototype (strip, agents, missions | reservations, detail).
// Texts only through textContent; a refresh with an unchanged snapshot touches nothing but the clock-driven texts.
import { mountFace } from '../faces/catalog.js';
import { ensureNotifyPermission } from '../faces/notify.js';
import { ALERT_GROUPS, alertSettings } from './alerts-model.js';
import { createBoard } from './board.js';
import { newProject } from './board-model.js';
import { h, icon, setText } from './dom.js';
import { openHandoff } from './handoff.js';
import { newDraft } from './start.js';
import { openStart } from './start-dialog.js';
import {
  GROUPS, activeText, agentCards, agoOf, alertRows, badDocs, badProjects, changeText, forProject, frozenSince,
  groupMissions, groupOf, isEmpty, isSeen, originOf, personOf, readAt, reservationScope, screenOf, signature, srcOf,
  stripFigures, topicOf, unnamedText, val, visibleAlerts,
} from './model.js';

const REFRESH_MS = 10000;     // repeats `open: true` (the backend lets the view lapse after 25 s)
const NARROW = 900, WIDE = 1500;
const TONE = { not_configured: 'warn', denied_missing: 'warn', root_missing: 'bad', root_refused: 'bad', killed: 'bad', panics: 'bad', settings_invalid: 'bad' };
const SETTINGS_PROBLEMS = new Set(['not_configured', 'denied_missing', 'root_missing', 'root_refused', 'settings_invalid']);
const ORIGIN_ICON = { declared: 'doc', observed: 'eye', deduced: 'calc' };
const FIELDS = ['owner', 'next', 'project', 'priority', 'needs', 'updated', 'report', 'depends', 'installed'];
const LEVELS = [1, 2, 3, 4];
const MAX_PROJECTS = 20;        // the backend keeps no more (git watches the files of the first six)

export function createCoordinationView(host, { api, t, now = Date.now, faceKey = () => 'blob', toast = () => {}, onClose = () => {} }) {
  let snap = null, seen = {}, open = false, timer = 0, tick = 0, lastSig = '', busy = false;
  let sel = null;                                   // { kind: 'mission' | 'agent' | 'change', id }
  let tab = 'center';                               // narrow layouts: 'agents' | 'center' | 'detail'
  let side = 'missions';                            // middle zone: 'missions' | 'reservations'
  const filter = { project: '', agent: '' };
  const folded = new Set(['done']);                 // closed groups
  let width = 1200, dialog = null, settingsDialog = null, startDialog = null;
  let mode = 'board';                               // 'board' (a card per coordination) | 'full' (agents, missions, reservations)
  let draft = null;                                 // the coordination being prepared: kept while the app runs, never written
  const cards = new Map();                          // agent id -> { el, face, key }

  // ---- persistent shell: info bar, frozen banner, body
  const fresh = h('span', { cls: 'cb-fresh' });
  const skipped = h('span', { cls: 'cb-skipped' });
  const bSettings = h('button', { cls: 'cb-btn', attrs: { type: 'button' }, on: { click: () => openSettings() } });
  const bOff = h('button', { cls: 'cb-btn', attrs: { type: 'button' }, on: { click: () => turnOff() } });
  const bStart = h('button', { cls: 'cb-btn cb-start', attrs: { type: 'button' }, on: { click: () => openStartDialog() } });
  const bAlerts = h('button', { cls: 'cb-btn', attrs: { type: 'button' }, on: { click: () => openAlertSettings() } });
  const bMode = h('button', { cls: 'cb-btn cb-mode', attrs: { type: 'button' }, on: { click: () => { setMode(mode === 'board' ? 'full' : 'board'); } } });
  const bar = h('div', { cls: 'cb-bar' }, bStart, bMode, fresh, skipped, h('span', { cls: 'cb-grow' }), bAlerts, bSettings, bOff);
  const frozen = h('div', { cls: 'cb-banner is-bad', attrs: { role: 'status', hidden: true } });
  const body = h('div', { cls: 'cb-body' });
  host.classList.add('cb');
  const foot = h('p', { cls: 'cb-foot', text: t('coord.foot') });
  host.append(bar, frozen, body, foot);

  // ---- data
  async function pull(openFlag = open) {
    // A failed call keeps the last data: the "frozen" banner follows from its age. Without any data yet, say it stopped.
    let next = null;
    try { next = await api.get(openFlag); } catch (_) { if (openFlag && !snap) next = { status: 'stopped', problem: 'panics' }; }
    // Left while the answer was on its way: nothing is drawn, and the backend is told again that the view is closed.
    if (openFlag && !open) { api.get(false).catch(() => {}); return; }
    setSnap(next);
  }
  function setSnap(next) {
    if (!next) return;
    snap = next;
    if (filter.project && !(snap.config?.projects ?? []).some((p) => p.id === filter.project)) filter.project = '';   // renamed or removed
    tickTexts();
    renderIfChanged();
  }
  function renderIfChanged() {
    if (!open) return;
    const sig = `${signature(snap, seen)}|${mode}|${board.sig()}|${tab}|${side}|${filter.project}|${filter.agent}|${sel?.kind}:${sel?.id}|${[...folded]}|${width < NARROW ? 'n' : width >= WIDE ? 'w' : 'm'}`;
    if (sig === lastSig) return;
    lastSig = sig;
    render();
  }
  const forceRender = () => { lastSig = ''; renderIfChanged(); };

  // ---- clock-driven texts (never rebuild the DOM)
  const agoText = (ms) => { const a = agoOf(ms, now()); return a ? t(a.key, { n: a.n }) : t('coord.never'); };
  const clock = (ms) => new Date(ms).toLocaleTimeString(document.documentElement.lang || undefined, { hour: '2-digit', minute: '2-digit' });
  const moment = (ms) => new Date(ms).toLocaleString(document.documentElement.lang || undefined, { day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' });
  /** How long ago for two days, then the date. */
  const whenText = (ms) => (now() - ms < 172800000 ? agoText(ms) : moment(ms));
  function tickTexts() {
    const s = screenOf(snap);
    setText(fresh, s === 'data' ? t('coord.read', { ago: agoText(readAt(snap)) }) : '');
    fresh.classList.toggle('is-stale', s === 'data' && snap.fresh === false);
    setText(skipped, s === 'data' && snap.skipped ? t('coord.skipped', { n: snap.skipped }) : '');
    skipped.hidden = !skipped.textContent;
    const since = frozenSince(snap, now());
    frozen.hidden = !since;
    if (since) setText(frozen, t('coord.frozen', { time: clock(since) }));
    bOff.hidden = !(snap?.status && snap.status !== 'off');
    bSettings.hidden = !snap || snap.status === 'off';
    bMode.hidden = s !== 'data';
    bAlerts.hidden = s !== 'data' || !snap?.config?.alerts;
    for (const e of body.querySelectorAll('[data-when]')) if (e.dataset.when) setText(e, t('coord.b.updated', { when: whenText(Number(e.dataset.when)) }));
    for (const e of body.querySelectorAll('[data-ago]')) {
      const a = (snap?.agents ?? []).find((x) => x.id === e.dataset.ago);
      setText(e, t('coord.lastSign', { ago: a?.lastMs ? agoText(a.lastMs) : t('coord.never') }));
    }
  }
  const startText = () => bStart.replaceChildren(icon('plus'), t('coord.new.open'));
  startText();
  setText(bAlerts, t('coord.a.bar'));
  setText(bSettings, t('coord.settings'));
  setText(bOff, t('coord.turnOff'));
  const modeText = () => setText(bMode, t(mode === 'board' ? 'coord.b.toFull' : 'coord.b.toBoard'));
  modeText();

  // ---- helpers
  const label = (id) => (id === 'claude' ? 'Claude' : id === 'codex' ? 'Codex' : t('coord.otherAgent'));
  /** A person of the documents: a known one by name, any other as written. */
  const person = (who) => { const p = personOf(who, ownerName()); return p === 'owner' ? ownerName() || t('coord.you') : p ? label(p) : String(who ?? ''); };
  /** A project by its label; a private one keeps its name to the settings form. */
  const projectLabel = (id) => { const p = (snap?.config?.projects ?? []).find((x) => x.id === id); return p ? (p.private ? t('coord.privateProject') : p.label) : id ?? ''; };
  const stateText = (s) => t(`coord.state.${s}`);
  const ownerName = () => snap?.config?.ownerName ?? '';
  function provenance(f) {
    const o = originOf(f);
    if (!o) return null;
    return h('span', { cls: `cb-origin is-${o}`, attrs: { title: t(`coord.origin.${o}T`) } }, icon(ORIGIN_ICON[o]), t(`coord.origin.${o}`), srcOf(f) ? h('code', { text: srcOf(f) }) : null);
  }
  const levelTag = (n) => h('span', { cls: `cb-lvl is-${n}`, text: t(`coord.lv.${n}`) });
  const btn = (text, on, { cls = '', ic = null, attrs = {}, key = null } = {}) =>
    h('button', { cls: `cb-btn ${cls}`.trim(), attrs: { type: 'button', ...attrs }, on: { click: on }, dataset: key ? { fk: key } : {} }, ic ? icon(ic) : null, text);

  const focusOn = (key) => body.querySelector(`[data-fk="${CSS.escape(key)}"]`)?.focus();
  function setMode(next) { mode = next; modeText(); forceRender(); }
  const board = createBoard({
    t, btn, api, toast, now, when: whenText, moment, projectLabel, snap: () => snap, seen: () => seen, narrow: () => width < NARROW, redraw: forceRender, focus: focusOn, person, lang: () => document.documentElement.lang || 'en',
    mark: async (ids, on) => { try { setSnap(await api.markAlerts(ids, on)); } catch (_) { toast(t('coord.form.failed'), true); } },
    showFiles: () => { setMode('full'); jumpCheck(); },
    showMission: (id) => { setMode('full'); const m = (snap?.missions ?? []).find((x) => x.id === id); if (m) folded.delete(groupOf(m, ownerName())); side = 'missions'; filter.project = ''; filter.agent = ''; select({ kind: 'mission', id }, null); focusOn(`mission-${id}`); },
    addProject,
  });
  tickTexts();

  // ---- body
  function render() {
    const focusKey = host.contains(document.activeElement) ? document.activeElement.dataset?.fk : null;
    const scrolls = new Map([...body.querySelectorAll('[data-scroll]')].map((e) => [e.dataset.scroll, e.scrollTop]));
    const inBody = body.contains(document.activeElement);
    const unfolded = new Set([...body.querySelectorAll('details[data-keep][open]')].map((e) => e.dataset.keep));
    for (const c of cards.values()) { c.el.remove(); c.used = false; }
    const kids = { loading: loadingScreen, off: offScreen, problem: problemScreen, data: dataScreen }[screenOf(snap)]();
    body.replaceChildren(...kids);
    for (const e of body.querySelectorAll('details[data-keep]')) e.open = unfolded.has(e.dataset.keep);
    for (const [k, v] of scrolls) { const e = body.querySelector(`[data-scroll="${k}"]`); if (e) e.scrollTop = v; }
    pruneCards();
    if (focusKey) body.querySelector(`[data-fk="${CSS.escape(focusKey)}"]`)?.focus({ preventScroll: true });
    else if (inBody) body.querySelector('[data-fk]')?.focus({ preventScroll: true });
    tickTexts();
  }

  function loadingScreen() {
    return [h('div', { cls: 'cb-loading', attrs: { role: 'status' } }, h('p', { text: t('coord.loading') }), h('div', { cls: 'cb-skel' }, h('i'), h('i'), h('i')))];
  }

  function offScreen() {
    return [snap.problem ? problemBanner(snap.problem) : null, h('div', { cls: 'cb-off' },
      h('h2', { text: t('coord.off.title') }),
      h('p', { text: t('coord.off.does') }),
      h('p', { text: t('coord.off.reads') }),
      h('p', { cls: 'cb-hint' }, icon('lock'), t('coord.off.safe')),
      settingsForm({ submitText: t('coord.turnOn'), onDone: () => {} }))].filter(Boolean);
  }

  /** Nothing was read: the reason and the way out, no figure. */
  const problemScreen = () => [problemBanner(snap.problem ?? 'panics'), h('p', { cls: 'cb-hint cb-nothing', text: t('coord.nothingRead') })];

  function dataScreen() {
    const out = [];
    const bad = badDocs(snap);
    if (bad.length) out.push(docsBanner(bad));
    if (mode === 'board') return [...out, ...board.screen()];
    out.push(strip());
    out.push(narrowTabs());
    if (isEmpty(snap)) out.push(h('div', { cls: 'cb-banner is-info', attrs: { role: 'status' } }, t('coord.empty')));
    out.push(h('div', { cls: `cb-cols is-${tab}` }, agentsCol(), centerCol(), detailCol()));
    return out;
  }

  /** One version of a disagreement: codes of ours in words, anything else as written. */
  function sideText(kind, text) {
    if (kind === 'status') return t(`coord.st.${text}`);
    return text === 'yes' ? t('coord.isInstalled') : text === 'no' ? t('coord.notInstalled') : text === 'backup' ? t('coord.hasBackup') : text ?? '';
  }
  async function restart() {
    try { setSnap(await api.set({ enabled: true })); } catch (e) { toast(t(TONE[String(e)] ? `coord.p.${e}` : 'coord.form.failed'), true); }
  }
  function problemBanner(code) {
    const tone = TONE[code] ?? 'bad';
    return h('div', { cls: `cb-banner is-${tone}`, attrs: { role: 'alert' } }, icon(tone === 'bad' ? 'stop' : 'warn'), h('span', { text: t(`coord.p.${code}`) }),
      SETTINGS_PROBLEMS.has(code) ? btn(t('coord.settings'), () => openSettings(), { key: 'problem-settings' }) : null,
      snap.status === 'stopped' ? btn(t('coord.restart'), restart, { key: 'problem-restart' }) : null);
  }

  function docsBanner(bad) {
    return h('div', { cls: 'cb-banner is-warn', attrs: { role: 'status' } }, icon('warn'),
      h('ul', {}, bad.map((d) => h('li', { text: t(`coord.doc.${d.state}`, { name: d.name, time: d.readMs ? clock(d.readMs) : t('coord.never') }) }))));
  }

  // ---- strip
  function strip() {
    const f = stripFigures(snap, seen);
    const item = (key, n, text, on, cls = '') => h('button', { cls: `cb-kpi ${cls}`, attrs: { type: 'button' }, on: { click: on }, dataset: { fk: `kpi-${key}` } },
      h('b', { text: String(n) }), h('span', { text }));
    return h('div', { cls: 'cb-strip', attrs: { role: 'group', 'aria-label': t('coord.stripLabel') } },
      item('owner', f.owner, f.owner ? t('coord.kpi.owner', { n: f.owner }) : t('coord.kpi.ownerNone'), () => jump('owner'), f.owner ? 'is-owner' : ''),
      item('check', f.check, t('coord.kpi.check', { n: f.check }), jumpCheck, f.check ? 'is-warn' : ''),
      item('blocked', f.blocked, t('coord.kpi.blocked', { n: f.blocked }), () => jump('blocked'), f.blocked ? 'is-bad' : ''),
      item('doing', f.doing, t('coord.kpi.doing', { n: f.doing }), () => jump('doing')),
      item('active', `${f.on}/${f.total}`, t('coord.kpi.active'), () => { tab = 'agents'; forceRender(); host.querySelector('[data-fk^="agent-"]')?.focus(); }, f.on ? '' : 'is-muted'));
  }
  /** To what needs a look: the changed files, or else the first mission whose documents disagree. */
  function jumpCheck() {
    const m = visibleAlerts(snap?.changes, seen).length ? null : (snap?.missions ?? []).find((x) => (x.disagreements ?? []).length);
    if (!m) { side = 'reservations'; sel = null; tab = 'center'; filter.project = ''; filter.agent = ''; forceRender(); return; }
    sel = { kind: 'mission', id: m.id };
    jump(groupOf(m, ownerName()));
    body.querySelector(`[data-fk="${CSS.escape(`mission-${m.id}`)}"]`)?.focus();
  }
  function jump(group) {
    side = 'missions'; tab = 'center'; filter.project = ''; filter.agent = ''; folded.delete(group);
    forceRender();
    body.querySelector(`[data-group="${group}"]`)?.scrollIntoView({ block: 'nearest' });
    body.querySelector(`[data-group="${group}"] [data-fk]`)?.focus();
  }

  function narrowTabs() {
    const mk = (id, text) => h('button', { cls: `cb-tab${tab === id ? ' is-on' : ''}`, attrs: { type: 'button', role: 'tab', 'aria-selected': String(tab === id) }, dataset: { fk: `tab-${id}` },
      on: { click: () => { tab = id; forceRender(); } } }, text);
    return h('div', { cls: 'cb-narrow-tabs', attrs: { role: 'tablist' } }, mk('agents', t('coord.tab.agents')), mk('center', t('coord.tab.center')), mk('detail', t('coord.tab.detail')));
  }

  // ---- agents
  function agentsCol() {
    const list = agentCards(snap, seen);
    const kids = list.map((a) => agentCard(a));
    const all = list.length && list.every((a) => a.offline);
    return h('section', { cls: 'cb-col cb-col-agents', attrs: { 'aria-label': t('coord.agents') } },
      h('h2', { text: t('coord.agents') }),
      all ? h('p', { cls: 'cb-hint', text: t('coord.allOffline') }) : null,
      h('div', { cls: 'cb-scroll', dataset: { scroll: 'agents' } }, kids));
  }
  function pruneCards() {
    for (const [id, c] of cards) if (!c.used) { c.face?.dispose(); cards.delete(id); }
  }
  function agentCard(a) {
    let c = cards.get(a.id);
    const fk = faceKey(a);
    if (!c) { c = { el: h('button', { cls: 'cb-agent', attrs: { type: 'button' } }), face: null, key: null, used: true }; cards.set(a.id, c); }
    c.used = true;
    const faceBox = h('div', { cls: 'cb-face', attrs: { 'aria-hidden': 'true' } });
    if (!c.face || c.key !== fk) { c.face?.dispose(); c.face = mountFace(faceBox, fk); c.key = fk; c.faceBox = faceBox; } else faceBox.replaceWith(c.faceBox);
    c.face.set(a.offline ? 'sleep' : a.state, 0);
    const m = a.missions[0];
    const proj = a.project ? projectLabel(a.project) : null;
    const name = `${label(a.id)}`;
    const aria = [name, stateText(a.state), proj, m ? `${m.id} ${val(topicOf(m)) ?? ''}` : t('coord.noMission'), t('coord.counts', { s: a.sessions, r: a.reservations }), a.alerts ? t('coord.alertsN', { n: a.alerts }) : ''].filter(Boolean).join(', ');
    const on = sel?.kind === 'agent' && sel.id === a.id;
    c.el.className = `cb-agent is-${a.id}${a.offline ? ' is-offline' : ''}${on ? ' is-selected' : ''}`;
    c.el.setAttribute('aria-label', aria);
    c.el.setAttribute('aria-pressed', String(on));
    c.el.dataset.fk = `agent-${a.id}`;
    c.el.onclick = () => select({ kind: 'agent', id: a.id }, c.el);
    c.el.replaceChildren(c.faceBox,
      h('div', { cls: 'cb-agent-txt' },
        h('div', { cls: 'cb-agent-head' }, h('span', { cls: `cb-badge is-${a.id}`, text: name }), a.alerts ? h('span', { cls: 'cb-chip is-warn', text: t('coord.alertsN', { n: a.alerts }) }) : null),
        h('div', { cls: 'cb-agent-line', text: stateText(a.state) }),
        proj ? h('div', { cls: 'cb-agent-line', text: proj }) : null,
        h('div', { cls: 'cb-agent-line cb-mission-line', text: m ? `${m.id} · ${val(topicOf(m)) ?? ''}` : t('coord.noMission') }),
        h('div', { cls: 'cb-agent-line cb-muted', text: t('coord.counts', { s: a.sessions, r: a.reservations }) }),
        h('div', { cls: 'cb-agent-line cb-muted', dataset: { ago: a.id } })));
    return c.el;
  }

  // ---- middle zone
  function centerCol() {
    const choices = snap.config?.projects ?? [];
    const sel_ = h('select', { cls: 'cb-select', attrs: { 'aria-label': t('coord.project') }, dataset: { fk: 'filter-project' },
      on: { change: (e) => { filter.project = e.target.value; forceRender(); } } },
      h('option', { text: t('coord.allProjects'), attrs: { value: '' } }),
      choices.map((p) => h('option', { text: projectLabel(p.id), attrs: { value: p.id, selected: filter.project === p.id } })));
    const seg = (id, text) => h('button', { cls: `cb-segbtn${side === id ? ' is-on' : ''}`, attrs: { type: 'button', role: 'tab', 'aria-selected': String(side === id) }, dataset: { fk: `seg-${id}` },
      on: { click: () => { side = id; forceRender(); } } }, text);
    return h('section', { cls: 'cb-col cb-col-center', attrs: { 'aria-label': t('coord.center') } },
      h('div', { cls: 'cb-toolbar' },
        h('div', { cls: 'cb-seg', attrs: { role: 'tablist' } }, seg('missions', t('coord.missions')), seg('reservations', t('coord.reservations'))),
        choices.length > 1 ? sel_ : null,
        filter.agent ? btn(t('coord.agentFilter', { name: label(filter.agent) }), () => { filter.agent = ''; forceRender(); }, { ic: 'cross', key: 'filter-agent' }) : null),
      h('div', { cls: 'cb-scroll', dataset: { scroll: `center-${side}` } }, side === 'missions' ? missionsList() : reservationsList()));
  }

  function missionsList() {
    const groups = groupMissions(snap.missions, { ownerName: ownerName(), project: filter.project || null, agent: filter.agent || null });
    if (!groups.length) return h('p', { cls: 'cb-hint', text: (snap.missions ?? []).length ? t('coord.noResult') : t('coord.noMissions') });
    return h('div', { cls: 'cb-groups' }, groups.map((g) => {
      const isFolded = folded.has(g.key);
      return h('section', { cls: `cb-group is-${g.key}`, dataset: { group: g.key }, attrs: { 'aria-label': t(`coord.g.${g.key}`) } },
        h('h3', {}, h('button', { cls: 'cb-ghead', attrs: { type: 'button', 'aria-expanded': String(!isFolded) }, dataset: { fk: `group-${g.key}` },
          on: { click: () => { if (folded.has(g.key)) folded.delete(g.key); else folded.add(g.key); forceRender(); } } },
          icon(g.icon), h('span', { text: t(`coord.g.${g.key}`) }), h('em', { text: String(g.items.length) }))),
        isFolded ? null : h('div', { cls: 'cb-mlist' }, g.items.map((m) => missionButton(m, g))));
    }));
  }
  function missionButton(m, g) {
    const on = sel?.kind === 'mission' && sel.id === m.id;
    const owner = val(m.owner);
    const dis = (m.disagreements ?? []).length;
    const name = [m.id, val(topicOf(m)), t(`coord.g.${g.key}`), owner ? t('coord.ownerIs', { name: person(owner) }) : t('coord.noOwner'), dis ? t('coord.disagreeN', { n: dis }) : ''].filter(Boolean).join(', ');
    return h('button', { cls: `cb-mission${on ? ' is-selected' : ''}`, attrs: { type: 'button', 'aria-label': name, 'aria-pressed': String(on) }, dataset: { fk: `mission-${m.id}` },
      on: { click: (e) => select({ kind: 'mission', id: m.id }, e.currentTarget) } },
      h('code', { text: m.id }), h('span', { cls: 'cb-mtitle', text: val(topicOf(m)) ?? m.id }),
      h('span', { cls: 'cb-mmeta' }, owner ? h('span', { cls: 'cb-chip', text: person(owner) }) : null, val(m.project) ? h('span', { cls: 'cb-chip', text: projectLabel(val(m.project)) }) : null,
        dis ? h('span', { cls: 'cb-chip is-warn' }, icon('warn'), t('coord.disagree')) : null));
  }

  function reservationsList() {
    const changes = forProject(snap.changes, filter.project || null);
    const rows = alertRows(changes, seen);
    const quiet = changes.filter((c) => !c.alert);
    const out = [h('h3', { cls: 'cb-sub', text: t('coord.changed', { n: snap.changesTotal ?? changes.length }) })];
    const blind = badProjects(snap).filter((p) => !filter.project || p.id === filter.project);
    for (const p of blind) out.push(h('p', { cls: 'cb-hint cb-blind' }, icon('warn'), t(`coord.proj.${p.state}`, { name: projectLabel(p.id) })));
    if (snap.lost) out.push(h('p', { cls: 'cb-hint cb-blind' }, icon('warn'), t('coord.lost', { n: snap.lost })));
    if (snap.settledEarly) out.push(h('p', { cls: 'cb-hint cb-blind' }, icon('warn'), t('coord.settledEarly', { n: snap.settledEarly })));
    if (!changes.length && !blind.length) out.push(h('p', { cls: 'cb-hint', text: t('coord.noChanges') }));
    for (const r of rows) out.push(r.group ? groupedRow(r) : changeRow(r.change, true));
    for (const c of quiet) out.push(changeRow(c, false));
    if ((snap.changesTotal ?? 0) > changes.length && !filter.project) out.push(h('p', { cls: 'cb-hint', text: t('coord.moreChanges', { n: snap.changesTotal - changes.length }) }));
    out.push(h('h3', { cls: 'cb-sub', text: t('coord.reservationsTitle') }));
    const rs = forProject(snap.reservations, filter.project || null);
    out.push(rs.length ? reservationsTable(rs) : h('p', { cls: 'cb-hint', text: t('coord.noReservations') }));
    out.push(h('h3', { cls: 'cb-sub', text: t('coord.levels') }), legend(), h('p', { cls: 'cb-hint' }, icon('lock'), t('coord.noLock')));
    return h('div', { cls: 'cb-res' }, out);
  }
  function groupedRow(r) {
    return h('div', { cls: 'cb-row is-alert' }, icon('warn'), h('span', { text: t('coord.grouped', { n: r.count }) }),
      btn(t('coord.checkedAll'), () => { for (const c of r.changes) seen[c.id] = Math.max(c.alertMs ?? 0, c.atMs ?? 0); forceRender(); }, { key: 'checked-all' }));
  }
  function changeRow(c, alert) {
    const x = changeText(c, person), more = [activeText(c, person), unnamedText(c, person)].filter(Boolean).map((v) => t(v.key, v.vars));
    const on = sel?.kind === 'change' && sel.id === c.id;
    return h('div', { cls: `cb-row${alert ? ' is-alert' : ''}${on ? ' is-selected' : ''}` },
      h('button', { cls: 'cb-rowmain', attrs: { type: 'button', 'aria-label': [t(`coord.lv.${c.level}`), c.path, t(x.key, x.vars), ...more].join(', '), 'aria-pressed': String(on) }, dataset: { fk: `change-${c.id}` },
        on: { click: (e) => select({ kind: 'change', id: c.id }, e.currentTarget) } },
        levelTag(c.level), h('code', { cls: 'cb-path', text: c.path }), h('span', { cls: 'cb-sentence', text: t(x.key, x.vars) }),
        more.map((text) => h('span', { cls: 'cb-sentence', text }))),
      alert ? btn(t('coord.checked'), () => { seen[c.id] = Math.max(c.alertMs ?? 0, c.atMs ?? 0); if (sel?.id === c.id) sel = null; forceRender(); }, { key: `checked-${c.id}` }) : null);
  }
  const pathNote = (key, list) => (list?.length ? h('div', { cls: 'cb-muted', text: t(key, { list: list.join(', ') }) }) : null);
  const exceptions = (r) => [pathNote('coord.except', r.exclude), pathNote('coord.unseen', r.unseen)];
  function reservationsTable(rs) {
    const head = ['coord.col.owner', 'coord.col.project', 'coord.col.files', 'coord.col.mission', 'coord.col.state'];
    return h('div', { cls: 'cb-tablewrap' }, h('table', { cls: 'cb-table' },
      h('thead', {}, h('tr', {}, head.map((k) => h('th', { text: t(k), attrs: { scope: 'col' } })))),
      h('tbody', {}, rs.map((r) => h('tr', {},
        h('td', { text: person(r.owner) }), h('td', { text: projectLabel(r.project) }),
        h('td', {}, (r.include ?? []).map((f) => h('code', { text: f })), exceptions(r)),
        h('td', { text: r.mission ?? '' }),
        h('td', {}, r.state === 'ok' ? h('span', { text: t('coord.rs.ok') }) : h('span', { cls: 'cb-chip is-warn' }, icon('warn'), t(`coord.rs.${r.state}`)),
          r.state !== 'ok' && r.raw ? h('div', { cls: 'cb-muted' }, h('code', { text: r.raw })) : null))))));
  }
  const legend = () => h('ol', { cls: 'cb-legend' }, LEVELS.map((n) => h('li', {}, levelTag(n), h('span', { text: t(`coord.lvT.${n}`) }))));

  // ---- detail
  function detailCol() {
    return h('section', { cls: 'cb-col cb-col-detail', attrs: { 'aria-label': t('coord.detail') } },
      h('div', { cls: 'cb-scroll', dataset: { scroll: 'detail' } }, sel ? detailOf() : h('p', { cls: 'cb-hint', text: t('coord.pick') })));
  }
  const backBtn = () => btn(t('coord.back'), () => closeDetail(), { ic: 'back', cls: 'cb-back', key: 'detail-back' });
  function detailOf() {
    if (sel.kind === 'mission') return missionDetail((snap.missions ?? []).find((m) => m.id === sel.id));
    if (sel.kind === 'agent') return agentDetail((agentCards(snap, seen)).find((a) => a.id === sel.id));
    return changeDetail((snap.changes ?? []).find((c) => c.id === sel.id));
  }
  const gone = () => h('p', { cls: 'cb-hint', text: t('coord.gone') });
  function missionDetail(m) {
    if (!m) return [backBtn(), gone()];
    const group = groupMissions([m], { ownerName: ownerName() })[0];
    const status = val(m.status);
    const dl = [];
    dl.push(h('dt', { text: t('coord.f.status') }), h('dd', {}, h('span', { text: t(`coord.st.${status || 'unknown'}`) }), provenance(m.status),
      val(m.statusText) && val(m.title) ? h('blockquote', { cls: 'cb-quote', text: val(m.statusText) }) : null));
    for (const k of FIELDS) {
      const v = val(m[k]);
      if (v == null || v === '' || (Array.isArray(v) && !v.length)) continue;
      const shown = k === 'project' ? projectLabel(v) : k === 'owner' || k === 'next' ? person(v) : k === 'installed' ? t(v === 'yes' ? 'coord.yes' : 'coord.no')
        : k === 'updated' && !Number.isNaN(Date.parse(v)) ? moment(Date.parse(v)) : Array.isArray(v) ? v.join(', ') : String(v);
      dl.push(h('dt', { text: t(`coord.f.${k}`) }), h('dd', {}, h('span', { text: shown }), provenance(m[k])));
    }
    return [backBtn(),
      h('header', { cls: 'cb-dhead' }, h('code', { text: m.id }), group ? h('span', { cls: `cb-chip is-${group.key}`, text: t(`coord.g.${group.key}`) }) : null),
      h('h2', { text: val(topicOf(m)) ?? m.id }), provenance(topicOf(m)),
      h('dl', { cls: 'cb-dl' }, dl),
      (m.disagreements ?? []).length ? h('div', { cls: 'cb-disagree' }, h('h3', {}, icon('warn'), t('coord.disagreeTitle')),
        m.disagreements.map((d) => h('div', { cls: 'cb-versions' }, [d.a, d.b].map((v) => h('blockquote', {}, h('p', { text: sideText(d.kind, v?.text) }), h('code', { text: v?.source ?? '' })))))) : null,
      missionReservations(m),
      btn(t('coord.handoff'), (e) => openDialog(m.id, e.currentTarget), { cls: 'is-accent', ic: 'send', key: `handoff-${m.id}` })];
  }
  // the same selection as the hand-off text, each part with where it is and who holds it
  function missionReservations(m) {
    const s = reservationScope(m, snap);
    const part = (title, list) => (list.length ? [h('h4', { cls: 'cb-scope', text: title }), h('ul', { cls: 'cb-plain' }, list.map((r) => h('li', {},
      h('span', { cls: 'cb-chip', text: person(r.owner) }), r.mission ? h('span', { cls: 'cb-muted', text: ` ${r.mission === m.id ? t('coord.sc.mine') : t('coord.sc.for', { id: r.mission })}` }) : null,
      r.state === 'ok' ? null : h('span', { cls: 'cb-muted', text: ` ${t(`coord.rs.${r.state}`)}` }),
      (r.state === 'not_understood' || !r.include?.length ? [r.raw ?? r.id] : r.include).map((f) => h('code', { text: f })), r.state === 'not_understood' ? null : exceptions(r))))] : []);
    const hint = (key, vars) => h('p', { cls: 'cb-hint', text: t(key, vars) });
    return h('div', { cls: 'cb-mres' }, h('h3', { cls: 'cb-sub', text: t('coord.reservationsTitle') }),
      !s.project ? hint('coord.sc.unknown') : s.here.length ? part(projectLabel(s.project.id), s.here) : hint('coord.sc.none'),
      part(t('coord.sc.docs'), s.docs),
      [...Map.groupBy(s.elsewhere, (r) => r.project)].flatMap(([id, list]) => part(t('coord.sc.elsewhere', { name: projectLabel(id) }), list)),
      part(t('coord.sc.idle'), s.idle),
      s.others ? hint('coord.sc.others', { n: s.others }) : null, hint('coord.sc.absent'));
  }
  function agentDetail(a) {
    if (!a) return [backBtn(), gone()];
    const dl = [h('dt', { text: t('coord.f.state') }), h('dd', { text: stateText(a.state) }),
      h('dt', { text: t('coord.f.lastSign') }), h('dd', { dataset: { ago: a.id }, text: '' }),
      h('dt', { text: t('coord.f.sessions') }), h('dd', { text: String(a.sessions) })];
    if (a.project) dl.push(h('dt', { text: t('coord.f.project') }), h('dd', { text: projectLabel(a.project) }));
    if ((a.folders ?? []).length) dl.push(h('dt', { text: t('coord.f.folders') }), h('dd', {}, a.folders.map((f) => h('code', { text: f }))));
    dl.push(h('dt', { text: t('coord.f.reservations') }), h('dd', { text: String(a.reservations) }), h('dt', { text: t('coord.f.alerts') }), h('dd', { text: String(a.alerts) }));
    return [backBtn(), h('header', { cls: 'cb-dhead' }, h('span', { cls: `cb-badge is-${a.id}`, text: label(a.id) })),
      h('h2', { text: label(a.id) }), h('p', { cls: 'cb-hint', text: t('coord.agentNote') }),
      h('dl', { cls: 'cb-dl' }, dl),
      a.missions.length ? h('ul', { cls: 'cb-plain' }, a.missions.map((m) => h('li', {}, h('code', { text: m.id }), ` ${val(topicOf(m)) ?? ''}`))) : null,
      btn(t('coord.showTheirs', { name: label(a.id) }), () => { filter.agent = a.id; side = 'missions'; tab = 'center'; forceRender(); body.querySelector('[data-fk="filter-agent"]')?.focus(); }, { key: 'show-theirs' })];
  }
  function changeDetail(c) {
    if (!c) return [backBtn(), gone()];
    const x = changeText(c, person), more = [activeText(c, person), unnamedText(c, person)].filter(Boolean);
    const dl = [h('dt', { text: t('coord.f.file') }), h('dd', {}, h('code', { text: c.path })), h('dt', { text: t('coord.f.project') }), h('dd', { text: projectLabel(c.project) }),
      h('dt', { text: t('coord.f.holder') }), h('dd', { text: c.holder ? person(c.holder) : t('coord.nobody') })];
    if ((c.by ?? []).length) dl.push(h('dt', { text: t('coord.f.by') }), h('dd', { text: c.by.map(person).join(', ') }));
    if (c.gitMoved) dl.push(h('dt', { text: t('coord.f.git') }), h('dd', { text: t('coord.gitMoved') }));
    return [backBtn(), h('header', { cls: 'cb-dhead' }, levelTag(c.level)), h('p', { cls: 'cb-sentence', text: t(x.key, x.vars) }), more.map((v) => h('p', { cls: 'cb-sentence', text: t(v.key, v.vars) })), h('dl', { cls: 'cb-dl' }, dl),
      c.alert && !isSeen(c, seen) ? btn(t('coord.checked'), () => { seen[c.id] = Math.max(c.alertMs ?? 0, c.atMs ?? 0); closeDetail(); }, { key: 'detail-checked' }) : null];
  }

  // ---- selection
  let origin = null;
  function select(next, from) {
    sel = next; origin = from?.dataset?.fk ?? null;
    if (width < NARROW) tab = 'detail';
    forceRender();
    body.querySelector(width < NARROW ? '[data-fk="detail-back"]' : `[data-fk="${CSS.escape(origin ?? '')}"]`)?.focus();
  }
  function closeDetail() {
    sel = null; if (width < NARROW) tab = 'center';
    forceRender();
    if (origin) body.querySelector(`[data-fk="${CSS.escape(origin)}"]`)?.focus();
  }

  // ---- dialogs and settings
  function openDialog(id, opener) {
    dialog = openHandoff({ host: document.body, t, snap, missionId: id, opener, toast, onClose: () => { dialog = null; } });
  }

  function openStartDialog() {
    if (startDialog) return;
    draft ??= newDraft();
    startDialog = openStart({ host: document.body, t, api, draft, config: snap?.config ?? null, opener: bStart, onClose: () => { startDialog = null; } });
  }

  /** A folder picked in Windows' own window fills a new line of the settings: the owner names it, says if it is private, and saves. */
  async function addProject(card) {
    let path = null;
    try { path = await api.chooseFolder(); } catch (_) { toast(t('coord.new.pickFail'), true); return; }
    if (!path || !open) return;
    const line = newProject(path, card, snap?.config);
    if (line) openSettings(line); else toast(t('coord.b.already'));
  }

  function settingsForm({ submitText, onDone, line = null }) {
    const cfg = snap?.config ?? {};
    const err = h('p', { cls: 'cb-error', attrs: { role: 'alert', hidden: true } });
    const root = h('input', { attrs: { type: 'text', value: cfg.root ?? '', autocomplete: 'off', spellcheck: 'false', required: true, name: 'root' } });
    const owner = h('input', { attrs: { type: 'text', value: cfg.ownerName ?? '', autocomplete: 'off', name: 'owner' } });
    const denied = h('textarea', { attrs: { rows: 3, spellcheck: 'false', name: 'denied' } });
    denied.value = (cfg.denied ?? []).join('\n');
    const rows = h('div', { cls: 'cb-prows' });
    const addRow = (p = {}) => {
      const row = h('div', { cls: 'cb-prow' },
        h('input', { attrs: { type: 'text', 'aria-label': t('coord.form.plabel'), placeholder: t('coord.form.plabel'), value: p.label ?? '', autocomplete: 'off' } }),
        h('input', { attrs: { type: 'text', 'aria-label': t('coord.form.pfolder'), placeholder: t('coord.form.pfolder'), value: p.path ?? '', autocomplete: 'off', spellcheck: 'false' } }),
        h('input', { attrs: { type: 'text', 'aria-label': t('coord.form.pprefix'), placeholder: t('coord.form.pprefix'), value: (p.prefixes ?? []).join(' '), autocomplete: 'off' } }),
        h('label', { cls: 'cb-check' }, h('input', { attrs: { type: 'checkbox', checked: !!p.private } }), t('coord.form.pprivate')),
        btn('', () => { row.remove(); }, { ic: 'cross', attrs: { 'aria-label': t('coord.form.remove') }, cls: 'cb-iconbtn' }));
      rows.append(row);
    };
    for (const p of cfg.projects ?? []) addRow(p);
    if (line) addRow(line); else if (!(cfg.projects ?? []).length) addRow();
    const field = (text, ctl, hint) => h('label', { cls: 'cb-field' }, h('span', { text }), ctl, hint ? h('small', { text: hint }) : null);
    const form = h('form', { cls: 'cb-form', attrs: { novalidate: true }, on: { submit: async (e) => {
      e.preventDefault();
      const projects = [...rows.children].map((r) => { const [l, p, x] = [...r.querySelectorAll('input[type=text]')].map((i) => i.value.trim());
        return { label: l, path: p, prefixes: x.toUpperCase().split(/[\s,;]+/).map((s) => s.replace(/-+$/, '')).filter(Boolean), private: r.querySelector('input[type=checkbox]').checked }; }).filter((p) => p.label || p.path);
      if (!root.value.trim()) { showErr(t('coord.form.rootNeeded')); root.focus(); return; }
      busy = true; go.disabled = true;
      try {
        setSnap(await api.set({ enabled: true, root: root.value.trim(), ownerName: owner.value.trim(), denied: denied.value.split(/\r?\n/).map((s) => s.trim()).filter(Boolean), projects }));
        busy = false; onDone();
        pull(true);
      } catch (x) { busy = false; go.disabled = false; showErr(t(`coord.p.${x}`) === `coord.p.${x}` ? t('coord.form.failed') : t(`coord.p.${x}`)); }
    } } },
      field(t('coord.form.root'), root, t('coord.form.rootHint')),
      field(t('coord.form.owner'), owner, t('coord.form.ownerHint')),
      h('fieldset', { cls: 'cb-fieldset' }, h('legend', { text: t('coord.form.projects') }), h('small', { text: t('coord.form.projectsHint') }), rows,
        btn(t('coord.form.addProject'), () => { if (rows.children.length < MAX_PROJECTS) addRow(); }, { ic: 'plus' })),
      field(t('coord.form.denied'), denied, t('coord.form.deniedHint')), err);
    const go = h('button', { cls: 'cb-btn is-accent', attrs: { type: 'submit' }, text: submitText });
    form.append(h('div', { cls: 'cb-formfoot' }, go));
    function showErr(msg) { err.hidden = false; setText(err, msg); }
    return form;
  }

  function openSettings(line = null) {
    if (settingsDialog) return;
    const opener = document.activeElement;
    const close = () => settingsDialog?.close();
    const d = h('dialog', { cls: 'cb-dialog', attrs: { 'aria-labelledby': 'cbSetTitle' }, on: { close: () => { d.remove(); settingsDialog = null; opener?.focus?.(); } } },
      h('header', {}, h('h2', { text: t('coord.settingsTitle'), attrs: { id: 'cbSetTitle' } }), btn('', close, { ic: 'cross', cls: 'cb-iconbtn', attrs: { 'aria-label': t('coord.close') } })),
      h('div', { cls: 'cb-dbody' }, settingsForm({ submitText: t('coord.save'), onDone: close, line })));
    settingsDialog = d;
    document.body.append(d);
    d.showModal();
    (line ? [...d.querySelectorAll('.cb-prow')].pop() : d).querySelector('input')?.focus();
  }

  /** Which alerts become a notification of Windows, and after how long a silence is told. */
  function openAlertSettings() {
    if (settingsDialog) return;
    const cfg = snap?.config?.alerts ?? { enabled: false, muted: [], days: 3 };
    const box = (on, text, small = null) => { const i = h('input', { attrs: { type: 'checkbox' } }); i.checked = on; return { i, el: h('label', { cls: 'cb-check' }, i, h('span', {}, text, small ? h('small', { text: small }) : null)) }; };
    const main = box(cfg.enabled, t('coord.a.set.on')), kinds = ALERT_GROUPS.map((g) => [g, box(!cfg.muted.includes(g), t(`coord.a.g.${g}`))]);
    const days = h('input', { attrs: { type: 'number', min: 1, max: 90, value: cfg.days, inputmode: 'numeric' } });
    const error = h('p', { cls: 'cb-error', attrs: { role: 'alert', hidden: true } });
    const list = h('fieldset', { cls: 'cb-fieldset cb-kinds' }, h('legend', { text: t('coord.a.set.kinds') }), kinds.map(([, b]) => b.el));
    const follow = () => { list.disabled = !main.i.checked; };
    main.i.addEventListener('change', follow); follow();
    const close = () => settingsDialog?.close();
    const form = h('form', { cls: 'cb-form', attrs: { novalidate: true }, on: { submit: async (e) => {
      e.preventDefault();
      const say = (k) => { error.textContent = t(k); error.hidden = false; };
      if (main.i.checked && (await ensureNotifyPermission()) !== 'granted') { main.i.checked = false; follow(); say('set.notifyBlocked'); return; }
      try { setSnap(await api.set({ alerts: alertSettings(main.i.checked, kinds.filter(([, b]) => b.i.checked).map(([g]) => g), days.value) })); close(); } catch (_) { say('coord.form.failed'); }
    } } },
    main.el, h('small', { cls: 'cb-hint', text: t('coord.a.set.how') }), list,
    h('label', { cls: 'cb-field' }, h('span', { text: t('coord.a.set.days') }), days, h('small', { text: t('coord.a.set.daysHint') })),
    h('p', { cls: 'cb-hint', text: t('coord.a.set.limits') }), error,
    h('div', { cls: 'cb-formfoot' }, h('button', { cls: 'cb-btn is-accent', text: t('coord.save'), attrs: { type: 'submit' } })));
    const d = h('dialog', { cls: 'cb-dialog cb-alset', attrs: { 'aria-labelledby': 'cbAlTitle' }, on: { close: () => { d.remove(); settingsDialog = null; bAlerts.focus(); } } },
      h('header', {}, h('h2', { text: t('coord.a.set.title'), attrs: { id: 'cbAlTitle' } }), btn('', close, { ic: 'cross', cls: 'cb-iconbtn', attrs: { 'aria-label': t('coord.close') } })), h('div', { cls: 'cb-dbody' }, form));
    settingsDialog = d;
    document.body.append(d);
    d.showModal();
    main.i.focus();
  }

  async function turnOff() {
    try { setSnap(await api.set({ enabled: false })); toast(t('coord.turnedOff')); } catch (_) { toast(t('coord.form.failed'), true); }
  }

  // ---- lifecycle
  const ro = typeof ResizeObserver === 'function' ? new ResizeObserver((es) => {
    const w = Math.round(es[0].contentRect.width);
    if (!w || (w < NARROW) === (width < NARROW) && (w >= WIDE) === (width >= WIDE)) { width = w || width; return; }
    width = w; host.classList.toggle('is-narrow', w < NARROW); host.classList.toggle('is-wide', w >= WIDE);
    if (open) forceRender();
  }) : null;
  ro?.observe(host);

  // Arrow keys walk the buttons of a list (agents, missions, changes) inside its scroll zone; Tab still moves between zones.
  host.addEventListener('keydown', (e) => {
    if (e.defaultPrevented || e.altKey || e.ctrlKey || e.metaKey || !['ArrowDown', 'ArrowUp', 'Home', 'End'].includes(e.key)) return;
    const el = e.target instanceof HTMLElement ? e.target : null;
    const zone = el?.closest('[data-scroll]');
    if (!el || !zone || !el.matches('button')) return;
    const items = [...zone.querySelectorAll('button[data-fk]')].filter((x) => x.getClientRects().length);
    const at = items.indexOf(el);
    if (at < 0) return;
    const to = e.key === 'Home' ? 0 : e.key === 'End' ? items.length - 1 : Math.max(0, Math.min(items.length - 1, at + (e.key === 'ArrowDown' ? 1 : -1)));
    e.preventDefault();
    items[to].focus();
  });

  function start() {
    if (open) return;
    open = true; host.hidden = false; snap = null;   // what was read before leaving is not shown as new
    tickTexts(); forceRender();
    pull(true);
    timer = setInterval(() => { if (!busy) pull(true); }, REFRESH_MS);
    tick = setInterval(tickTexts, 1000);
  }
  function stop() {
    if (!open) return;
    open = false; clearInterval(timer); clearInterval(tick); timer = tick = 0;
    api.get(false).catch(() => {});
    for (const c of cards.values()) c.face?.dispose();
    cards.clear(); lastSig = ''; body.replaceChildren();
    dialog?.close?.(); settingsDialog?.close(); startDialog?.close(); board.close();
  }

  return {
    /** Open or close the view (the backend reads documents only while it is open). */
    show(on) { if (on) start(); else stop(); },
    isOpen: () => open,
    /** Event `mem://coordination` (a revision number): pull again when it moved. */
    poke(revision) { if (open && revision !== snap?.revision) pull(true); },
    /** A session chip was clicked: select that agent. */
    selectAgent(id) {
      const a = id === 'codex' ? 'codex' : id === 'claude' ? 'claude' : 'other';
      mode = 'full'; modeText();
      sel = { kind: 'agent', id: a }; if (width < NARROW) tab = 'detail'; forceRender();
    },
    /** Esc: true when the view used it (a dialog closes by itself). */
    handleEscape() {
      if (dialog || settingsDialog || startDialog || board.escape()) return true;
      if (mode === 'board') return false;
      if (!sel) return false;
      closeDetail(); return true;
    },
    setLang() { startText(); modeText(); setText(bAlerts, t('coord.a.bar')); setText(bSettings, t('coord.settings')); setText(bOff, t('coord.turnOff')); setText(foot, t('coord.foot')); forceRender(); },
    dispose() { stop(); ro?.disconnect(); },
  };
}
