// Full mode: the visual in the middle (mood label above it), one column on the right with tabs
// (Activity, Memory, Code; card, health, face styles and settings as sub-pages), the live sessions bar at
// the bottom, the top bar (connected pill, Brain / Faces, Zen, settings menu with hooks, catch-up, compact).
// The map opens on the overview (code tree · mascot · spine); a click on a
// vertebra dives into that project's galaxy, Esc or "← Overview" goes back up. Only one WebGL
// engine lives at a time: the other is destroyed and its context released (fresh canvas on every swap).
// Double-click on the map background: compact mode.
// All dynamic text goes through textContent; the markdown body is rendered by markdown.js
// (raw HTML escaped, no outgoing links) then filtered through an allowlist before entering the DOM.
import { createEngine } from './engine/engine.js';
import { createOverview } from './engine/overview.js';
import { projectCounts } from './engine/tree-layout.js';
import { overviewGraph, galaxyGraph, createReplayQueue } from './scene-data.js';
import { renderMarkdown, sanitizeHtml } from './markdown.js';
import { pauseWhenHidden } from './frugal.js';
import { watchContext } from './gl-recovery.js';
import { createHealthPanel } from './health-panel.js';
import { problemsFor, twinsOf, markMap, recallSummary, historyBody, problemsBody, createRulesPanel } from './inspector.js';
import { FILTER_KEY, parseFilters } from './hud-layout.js';
import { createColumn } from './column.js';
import { createMemoryActions, actionsFor } from './memory-actions.js';
import { createMemoryCopy } from './memory-copy.js';
import { createMemorySort } from './memory-sort.js';
import { createFlatMap } from './flat-map.js';
import { createWeightPanel } from './weight-panel.js';
import { createSessionBar } from './sessions-bar.js';
import { createMood, createRecap, recapNotes, recapText, departed } from './activity.js';
import { createT, applyStrings, labelWords, normLang, normTheme, LANG_KEY, THEME_KEY, errorText } from './i18n.js';
import { createFacesView } from './faces-view.js';
import { createToolsPanel, badgeCount as toolsBadgeCount, flagIds } from './tools-panel.js';
import { createProjectsPanel } from './projects-panel.js';
import { createUndoPanel } from './undo-panel.js';
import { createResumePanel } from './resume-panel.js';
import { createMyRules } from './rules-panel.js';
import { createFacesBoard } from './faces-board.js';
import { badges } from './faces/control.js';
import { createCard, copyText } from './faces/card.js';
import { createHandover } from './handover.js';
import { notifyWaiting, notifyContext, notifyCoordination, ensureNotifyPermission } from './faces/notify.js';
import { notifyDanger, showDangerSettings, wireDangerSettings } from './danger.js';
import { rootsView, cleanPathInput, mascotChoice, mascotValueFor, normNames, EFFECTS_KEY, isReduced, markEffects } from './settings-view.js';
import { createCoordinationApi } from './coordination/api.js';
import { createCoordinationView } from './coordination/view.js';
import { validStage, stagePlan, sideFor, chipTarget, escapeStep } from './coordination/stage.js';
import { agentColor, agentLabel, agentOf, createAgentsSeen, rawId, sessionKey, shortSession } from './session-key.js';
import { displayNames, withAgent } from './faces/agent.js';

const T = window.__TAURI__;
const invoke = (cmd, args) => T.core.invoke(cmd, args);
const listen = (name, cb) => T.event.listen(name, (e) => cb(e.payload));
const $ = (id) => document.getElementById(id);

const TOAST_MS = 6000;
const RECAP_MS = 15000;
const HINT_KEY = 'aiinteract.hint.v1';     // 'seen' once the anatomy hint was shown
const HINT_MS = 14000;
const STAGE_KEY = 'aiinteract.stage.v1';   // 'brain' (default) or 'flat': the view of the memories at start
const TYPES = ['project', 'feedback', 'user', 'reference', 'unknown'];
const typeLabel = (type) => (TYPES.includes(type) ? t(`type.${type}`) : type);
const agentsSeen = createAgentsSeen(localStorage);   // the AIs connected to the app
const PULSE_KINDS = new Set(['recall', 'write', 'create', 'delete']);
const SWAP_FLY_MAX_MS = 1500;     // the flight to the vertebra lasts ~0.6 s; window paused: do not wait longer

// ------------------------------------------------------------------ small helpers
const norm = (p) => String(p ?? '').replace(/\\/g, '/').toLowerCase();
const baseName = (p) => String(p ?? '').split(/[\\/]/).pop();
const stem = (p) => baseName(p).replace(/\.md$/i, '');
const store = {
  get(k) { try { return localStorage.getItem(k); } catch (_) { return null; } },
  set(k, v) { try { localStorage.setItem(k, v); } catch (_) { /* never mind */ } },
};
let lang = normLang(store.get(LANG_KEY));
let t = createT(lang);
const why = (e) => errorText(t, e);
function fmtDate(v) {
  if (v == null || v === '') return '—';
  const d = new Date(v);
  return Number.isNaN(d.getTime()) ? String(v) : d.toLocaleString(lang === 'fr' ? 'fr-FR' : 'en-US');
}

/** Creates an element; `on` = handlers (never an on* attribute). */
function el(tag, opts = {}, ...children) {
  const e = document.createElement(tag);
  if (opts.cls) e.className = opts.cls;
  if (opts.text != null) e.textContent = opts.text;
  if (opts.title) e.title = opts.title;
  if (opts.attrs) for (const [k, v] of Object.entries(opts.attrs)) e.setAttribute(k, v);
  if (opts.style) for (const [k, v] of Object.entries(opts.style)) e.style.setProperty(k, v);
  if (opts.on) for (const [k, v] of Object.entries(opts.on)) e.addEventListener(k, v);
  for (const c of children) if (c != null) e.append(c);
  return e;
}

// ------------------------------------------------------------------ state
const state = {
  graph: { nodes: [], edges: [], projects: [], claudeMd: [], sessions: [] },
  byId: new Map(),        // id -> NodeDto
  byNorm: new Map(),      // normalized path -> id
  ringByNorm: new Map(),  // normalized CLAUDE.md path -> ring id
  sessions: new Set(),
  hiddenTypes: new Set(),
  hiddenProjects: new Set(),
  query: '',
  hits: null,             // Set of ids, or null with no search
  selected: null,
  memory: null,           // MemoryDto shown
  pending: [],            // pulses waiting for a node not yet in the graph
  pendingRings: [],       // CLAUDE.md files loaded before they are in the ring
  hooks: null,            // HooksInfoDto
  view: 'overview',       // 'overview' | 'galaxy'
  project: null,          // slug of the galaxy shown
  tree: { root: '', nodes: new Map() },   // code tree: id -> isDir (kept to recreate the overview)
};
let engine = null;        // project galaxy (createEngine)
let facesView = null;    // Faces tab (created at startup)
let faceSessions = [];   // latest get_faces / mem://faces sessions
let appSettings = null;   // SettingsDto (code folders, mascot), reloaded on mem://settings
let builtinMascots = [];
let mascot = null;        // MascotDto of the setting (null = nothing drawn)
let stage = 'brain';      // 'brain' | 'flat' | 'faces' | 'coord': what fills the map area; only the brain owns the engine / WebGL context
let facesBoard = null;
let flatMap = null;       // flat map and list of the memories (no WebGL)
let coordView = null;     // Coordination view (read-only, no WebGL)
let sideSaved = null;     // right column state to restore when leaving Coordination
let ov = null;            // overview (createOverview); never both at once
let palette = null;
let fpsMode = 'auto';     // last pauseWhenHidden state, applied to every new engine
let healthPanel = null;
let memorySort = null;
let weightPanel = null, memoryCopy = null;
let rulesPanel = null;   // CLAUDE.md coherence block of the Health tab
let healthNow = null;    // last health report (card problems, brain tints)
let recallMode = false;  // search box asks "what would Claude recall?"
let recalled = null;     // last recall answer (summary), while recallMode
let column = null;        // right column: Activity / Memory / Code content (column.js)
let sessionBar = null;    // bottom bar: live sessions (sessions-bar.js)
let brainOnline = false;
let zen = false;
const mood = createMood();
const recap = createRecap();
let lastPick;             // null: the last click hit nothing (double-click -> compact)
const queue = createReplayQueue();   // events received during an engine swap
let swapSeq = 0;
let swapInFlight = false;            // a dive is waiting for its flight to end (the only case cancelSwap cancels)

// ------------------------------------------------------------------ window
const currentWindow = () => T.window?.getCurrentWindow?.() ?? null;
async function winCall(method) {
  try { await currentWindow()?.[method]?.(); } catch (_) { /* best effort */ }
}
async function switchTo(mode) {
  try {
    await invoke('switch_mode', { mode });
  } catch (e) {
    toast(t('msg.mode', { x: why(e) }), true);
  }
}

// ------------------------------------------------------------------ toast and confirmation
let toastTimer = 0;
function toast(text, isError = false) {
  const t = $('toast');
  t.textContent = text;
  t.classList.toggle('is-error', isError);
  t.hidden = false;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => { t.hidden = true; }, TOAST_MS);
}

function confirmDialog(title, lines, okText) {
  return new Promise((resolve) => {
    const modal = $('modal');
    $('modalTitle').textContent = title;
    $('modalBody').replaceChildren(...lines.map(([label, value]) =>
      el('p', {}, el('span', { cls: 'mc-muted', text: label }), value != null ? el('code', { text: value }) : null)));
    $('modalOk').textContent = okText;
    modal.hidden = false;
    $('modalCancel').focus();   // default: change nothing
    const done = (ok) => {
      modal.hidden = true;
      $('modalOk').removeEventListener('click', onOk);
      $('modalCancel').removeEventListener('click', onCancel);
      document.removeEventListener('keydown', onKey);
      resolve(ok);
    };
    const onOk = () => done(true);
    const onCancel = () => done(false);
    const onKey = (e) => { if (e.key === 'Escape') done(false); };
    $('modalOk').addEventListener('click', onOk);
    $('modalCancel').addEventListener('click', onCancel);
    document.addEventListener('keydown', onKey);
  });
}

// ------------------------------------------------------------------ top bar
/** "Connected" pill: the hook receiver is alive (mem://brain / brain_online). */
function setBrain(online) {
  brainOnline = !!online;
  const pill = $('brainState');
  pill.classList.toggle('is-off', !brainOnline);
  $('brainText').dataset.i18n = brainOnline ? 'pill.on' : 'pill.off';
  $('brainText').textContent = t($('brainText').dataset.i18n);
  pill.dataset.i18nTitle = brainOnline ? 'pill.onTitle' : 'pill.offTitle';
  pill.title = t(pill.dataset.i18nTitle);
}

const HOOKS_BUTTON = { absent: 'hooks.install', installed: 'hooks.remove', stale: 'hooks.repair' };
const connectedAgents = () => agentsSeen.list(Date.now(), ['installed', 'stale'].includes(state.hooks?.state));
/** A session shows a sign of life: its AI is connected. The health page is redrawn only when that changes its choice. */
function noteAgent(id) {
  const before = connectedAgents().sort().join();
  agentsSeen.note(id, Date.now());
  if (connectedAgents().sort().join() !== before) { healthPanel?.refresh(); memorySort?.refresh(); }
}
const hooksLabel = () => (state.hooks ? t(HOOKS_BUTTON[state.hooks.state] ?? 'hooks.install') : t('hooks.unavailable'));

async function refreshHooks() {
  hooksChecked = true;
  try {
    state.hooks = await invoke('hooks_info');
    $('btnHooks').textContent = hooksLabel();
    $('btnHooks').title = state.hooks.state === 'stale'
      ? t('ask.stale')
      : '';
    $('btnHooks').disabled = false;
  } catch (e) {
    state.hooks = null;
    $('btnHooks').textContent = hooksLabel();
    $('btnHooks').disabled = true;
    $('btnHooks').title = why(e);
  }
}

let hooksBusy = false;
let hooksChecked = false;   // refreshHooks answered once: the menu item shows its real action
async function onHooks() {
  const info = state.hooks;
  if (!info || hooksBusy) return;
  hooksBusy = true;
  try { await hooksFlow(info); } finally { hooksBusy = false; }
}

/** Requested from the taskbar: same confirmation as the button. */
async function onAskHooks() {
  if (hooksBusy) return;
  await refreshHooks();
  if (state.hooks) await onHooks();
  else toast(t('msg.hooks', { x: $('btnHooks').title }), true);
}

async function hooksFlow(info) {
  // absent -> install; stale -> repair (same command: rewrites the path); installed -> remove
  const action = info.state === 'installed' ? 'remove' : info.state === 'stale' ? 'repair' : 'install';
  const ok = await confirmDialog(
    t(`ask.${action}`),
    [
      [t('ask.file'), info.settings],
      [t('ask.backup'), info.backups],
      [t(`ask.${action}Text`), null],
    ],
    t(`ask.${action}Ok`),
  );
  if (!ok) return;
  $('btnHooks').disabled = true;
  try {
    const backup = await invoke(action === 'remove' ? 'hooks_uninstall' : 'hooks_install');
    toast(t(backup ? 'ask.withBackup' : 'ask.unchanged', { x: t(`ask.${action}Done`), b: backup }));
  } catch (e) {
    toast(t('msg.failed', { x: why(e) }), true);
  }
  await refreshHooks();
}

async function onBackfill() {
  const b = $('btnBackfill');
  b.disabled = true;
  b.textContent = t('menu.backfillBusy');
  try {
    const n = await invoke('run_backfill');
    toast(t('msg.caughtUp', { n }));
  } catch (e) {
    toast(t('msg.catchUp', { x: why(e) }), true);
  } finally {
    b.disabled = false;
    b.textContent = t('menu.backfill');
  }
}

// ------------------------------------------------------------------ graph -> engine
const nodeLabel = (n) => n.name || stem(n.id);
const isVisible = (n) => !state.hiddenTypes.has(n.mtype) && !state.hiddenProjects.has(n.project);

function applyGraph(g) {
  state.graph = g;
  state.byId = new Map(g.nodes.map((n) => [n.id, n]));
  state.byNorm = new Map(g.nodes.filter((n) => !n.ghost).map((n) => [norm(n.id), n.id]));
  state.ringByNorm = new Map(g.claudeMd.map((p) => [norm(p), p]));
  state.sessions = new Set(g.sessions.map(sessionKey).filter(Boolean));   // same keys as the events (full ids)
  state.sessions.forEach(noteAgent);
  for (const slug of [...state.hiddenProjects]) if (!g.projects.some((p) => p.slug === slug)) state.hiddenProjects.delete(slug);
  if (state.view === 'galaxy' && !g.projects.some((p) => p.slug === state.project)) {
    toast(t('msg.projectGone', { x: state.project }));
    if (state.selected && !state.byId.has(state.selected)) select(null);
    leaveGalaxy();
  } else {
    pushToEngine();                    // overview: setSpine on every graph (also cleans up satellites)
    if (engine) {
      engine.setRing(g.claudeMd.map((p) => ({ id: p, label: shortClaudeMd(p) })));
      pushSatellites();
    }
  }
  renderFilters();
  renderLatest();
  flushPending();
  if (state.query) runSearch();
  if (state.selected) refreshCardSoon();
}

function shortClaudeMd(p) {
  const parts = String(p).split(/[\\/]/).filter(Boolean);
  return parts.length > 1 ? `${parts[parts.length - 2]}\\${parts[parts.length - 1]}` : String(p);
}

/** Overview graph: the panel filters (hidden projects, types) apply to it too. */
// Sessions come from the live state (mem://event), not from the last graph: when returning from a galaxy,
// satellites opened or closed since that graph must be right.
const overviewData = () => ({
  ...overviewGraph(state.graph, { hidden: state.hiddenProjects, keep: (n) => !state.hiddenTypes.has(n.mtype) }),
  sessions: [...state.sessions],
});

/** Flat map: the same panel filters as the brain; no index file, no missing link. */
function pushToFlat() {
  const g = state.graph;
  flatMap?.update({ nodes: g.nodes.filter((n) => !n.ghost && !n.isIndex && isVisible(n)), edges: g.edges, projects: g.projects, marks: markMap(healthNow), names: mapNames() });
}
/** Words of the project labels on the brain, in the language of the page. */
const mapWords = () => labelWords(t);

/** Pushes the graph to the live engine: spine, or the galaxy of the single open project. */
function pushToEngine() {
  updateStats();
  pushToFlat();
  if (ov) { ov.setSpine(overviewData()); return; }
  if (!engine) return;
  const p = state.graph.projects.find((x) => x.slug === state.project);
  const { nodes, edges } = galaxyGraph(state.graph, state.project, isVisible);
  engine.setGraph({
    nodes: nodes.map((n) => ({ id: n.id, group: n.project, label: nodeLabel(n), colorKey: n.colorKey, size: n.size, glow: n.glow, ghost: n.ghost ?? undefined })),
    edges,
    groups: p ? [{ id: p.slug, label: p.label, rank: 0 }] : [],
  });
  if (state.selected) engine.highlight(state.selected);
}

// Live sessions are counted from the face state (bottom bar), not from the Memory Core sessions.
function updateStats() {
  const g = state.graph;
  const mems = g.nodes.filter((n) => !n.ghost && !n.isIndex).length;
  column?.setStats({ mems, projects: g.projects.length, sessions: sessionBar?.count() ?? 0 });
  if (state.view === 'galaxy') {
    const p = g.projects.find((x) => x.slug === state.project);
    $('mapStats').textContent = `${p?.label ?? state.project} · ${t('stats.mems', { n: p?.count ?? 0 })}`;
    return;
  }
  // every project folder is listed, with or without memories
  const pc = projectCounts(g);
  $('mapStats').textContent = `${t('stats.mems', { n: mems })} · ${t('stats.projects', { n: pc.projects })} ${t('stats.withMems', { m: pc.withMemories })}`;
}

const LATEST_MAX = 8;
/** Memory tab: the most recently active memories, newest first. */
function renderLatest() {
  const list = state.graph.nodes.filter((n) => !n.ghost && !n.isIndex && isVisible(n))
    .sort((a, b) => (Number(b.lastActivity) || 0) - (Number(a.lastActivity) || 0)).slice(0, LATEST_MAX);
  column?.setLatest(list.map((n) => nodeButton(n.id)));
  memorySort?.refresh();   // same moments: new graph, filters changed
}

function pushSatellites() {
  engine?.setSatellites([...state.sessions].map((id) => ({ id, color: agentColor(id) })));
}

// ------------------------------------------------------------------ overview <-> galaxy
/** Loses the WebGL context of a canvas whose engine was just destroyed (Chrome limits their number). */
function loseContext(canvas) {
  for (const type of ['webgl2', 'webgl']) {
    const gl = canvas.getContext(type);   // returns the existing context (null if the other type was created)
    if (gl) { gl.getExtension('WEBGL_lose_context')?.loseContext(); return; }
  }
}

/** Canvas for a new engine: the page's own the first time, a fresh one afterwards. */
function takeCanvas() {
  let c = $('gl');
  if (c.dataset.used) {
    const fresh = document.createElement('canvas');
    fresh.id = 'gl';
    c.replaceWith(fresh);
    c = fresh;
  }
  c.dataset.used = '1';
  // Double-click on the background (nothing hit): compact mode. `lastPick` is null when the engine's
  // last click hit nothing; undefined while no click is resolved.
  c.addEventListener('pointerdown', () => { lastPick = undefined; });
  c.addEventListener('dblclick', () => { if (lastPick === null) switchTo('compact'); });
  watchContext(c, { isLive: () => $('gl') === c && !!(ov || engine), rebuild: () => rebuildView(c), onFail: noGraphics });
  return c;
}

/** No 3D for now (graphics card or driver): the flat map takes over, without changing the user's own choice. */
function noGraphics(e) {
  toast(t('msg.flatInstead', { x: why(e) }), true);
  if (stage === 'brain') { setStage('flat', false); flatForNow = true; }
}
let flatForNow = false;   // the flat map stands in for the brain: the brain comes back with the graphics driver
const has3D = () => { const c = document.createElement('canvas'), ok = !!c.getContext('webgl2'); if (ok) loseContext(c); return ok; };

/** The graphics driver restarted: the current view is built again (false: not now, another attempt follows). */
function rebuildView(lostCanvas) {
  if (flatForNow && !asleep) {
    if (!has3D()) return false;
    setStage('brain', false);
    return true;
  }
  if (asleep || stage !== 'brain') return true;                    // built when the window or the map returns
  if ((ov || engine) && $('gl') !== lostCanvas) return true;       // already replaced by another view
  if (swapInFlight) return false;
  remountView();
  return true;
}

/** Destroys the live engine and releases its context. */
function unmount() {
  const c = $('gl');
  if (ov) { ov.destroy(); ov = null; loseContext(c); }
  if (engine) { engine.destroy(); engine = null; loseContext(c); }
}

// Window hidden for SLEEP_MS (screen corner shown): no engine or WebGL context stays alive here, to keep
// the compact mode RAM budget. The same view is recreated when the window returns.
const SLEEP_MS = 10000;
let windowHidden = false;
let asleep = false, sleepTimer = 0;
function onWindowFps(mode) {
  fpsMode = mode; (ov ?? engine)?.setFps(mode);
  windowHidden = mode === 'paused';
  applyStagePlan();
  sessionBar?.show(!zen && !windowHidden);
  clearTimeout(sleepTimer);
  if (mode === 'paused') sleepTimer = setTimeout(goToSleep, SLEEP_MS);
  else if (asleep) wakeUp();
}
function goToSleep() {
  if (swapInFlight) { sleepTimer = setTimeout(goToSleep, SLEEP_MS); return; }
  asleep = true; unmount();
}
/** Builds the current view again: the project's galaxy when it still exists, else the overview. */
function remountView() {
  queue.hold();
  try {
    if (state.view === 'galaxy' && state.graph.projects.some((p) => p.slug === state.project)) mountGalaxy(state.project);
    else mountOverview();
  } finally { queue.release(playItem); }
}
function wakeUp() {
  asleep = false;
  try { remountView(); } catch (e) { noGraphics(e); }
}

function mountOverview() {
  unmount();
  state.view = 'overview'; state.project = null;
  if (asleep || stage !== 'brain') return;      // recreated when the window returns / the board is closed
  ov = createOverview(takeCanvas(), { palette, mascot, style: visualStyle(), names: mapNames(), words: mapWords(), reduced: reducedEffects() });
  ov.onPick((id) => { lastPick = id; select(id); if (id) showTab('card'); });
  ov.onVertebra((slug) => { lastPick = slug; enterGalaxy(slug).catch(swapFailed); });
  ov.setFps(fpsMode);
  ov.setTree(treeDto());
  pushToEngine();
  if (lastToolsDto) { ov.setFlags(flagIds(lastToolsDto)); ov.setScans(lastToolsDto, scanText()); }
  applyInspector();
  updateViewUi();
  flushPending();
}

function mountGalaxy(slug) {
  unmount();
  state.view = 'galaxy'; state.project = slug;
  if (asleep || stage !== 'brain') return;
  engine = createEngine(takeCanvas(), { palette, mascot, reduced: reducedEffects() });
  engine.onPick((id) => { lastPick = id; selectAndFly(id); });
  engine.setHoverLabels(true);
  engine.setLabels($('labelsAll').checked ? 'all' : 'event');
  engine.setFps(fpsMode);
  pushToEngine();
  engine.setRing(state.graph.claudeMd.map((p) => ({ id: p, label: shortClaudeMd(p) })));
  pushSatellites();
  engine.frameGroup(slug);           // the project's constellation is not centered: frame it
  updateViewUi();
  flushPending();
}

function updateViewUi() {
  const galaxy = state.view === 'galaxy';
  $('btnOverview').hidden = !galaxy;
  $('labelsAllWrap').hidden = !galaxy;
  renderHint();
  $('mapSection').setAttribute('aria-label', galaxy
    ? `Galaxy of project ${projectLabel(state.project)} (Esc: overview; double-click the background: compact mode)`
    : "Overview: code tree, Claude, memory spine (double-click the background: compact mode)");
  updateStats();
}

const delay = (ms) => new Promise((r) => setTimeout(r, ms));

/**
 * Dives into a project's galaxy: flight to its vertebra (overview), then engine swap.
 * Events received in the meantime are held then replayed in the new engine. `after` runs
 * once the galaxy is ready (flight to a memory, for example).
 */
async function enterGalaxy(slug, after) {
  if (!state.graph.projects.some((p) => p.slug === slug)) return;
  if (engine && state.project === slug) { after?.(); return; }
  const seq = ++swapSeq;
  swapInFlight = true;
  queue.hold();
  let mounted = false;
  try {
    if (state.hiddenProjects.has(slug)) { state.hiddenProjects.delete(slug); onFiltersChanged(); }
    if (ov) {
      const arrived = await Promise.race([ov.flyToVertebra(slug), delay(SWAP_FLY_MAX_MS)]);
      if (seq !== swapSeq) return;                 // another swap (or Esc) took over
      if (arrived === false) return;               // flight interrupted by a gesture: stay
    }
    if (!state.graph.projects.some((p) => p.slug === slug)) return;   // gone during the flight
    mountGalaxy(slug);
    mounted = true;
  } catch (e) {
    if (seq === swapSeq) {
      toast(t('msg.galaxy', { p: slug, x: why(e) }), true);
      try { mountOverview(); } catch (e2) { toast(t('msg.overview', { x: why(e2) }), true); }
    }
  } finally {
    // the most recent swap (or cancelSwap) releases the queue; a superseded swap touches nothing
    if (seq === swapSeq) { swapInFlight = false; queue.release(playItem); }
  }
  if (mounted) after?.();
}
const swapFailed = (e) => toast(t('msg.view', { x: why(e) }), true);

/** Back to the overview (button, Esc, project gone). */
function leaveGalaxy() {
  swapSeq++;
  swapInFlight = false;
  queue.hold();
  try { mountOverview(); } catch (e) { toast(t('msg.overview', { x: why(e) }), true); }
  finally { queue.release(playItem); }
}

/** Cancels a dive in flight (Esc, Recenter); held events go to the overview. */
function cancelSwap() {
  if (!swapInFlight) return;            // nothing in flight: the queue (at startup, for example) stays with whoever holds it
  swapSeq++;
  swapInFlight = false;
  queue.release(playItem);
}

/** Opens (or frames) a project's galaxy. */
function openProject(slug) {
  if (engine && state.project === slug) engine.frameGroup(slug);
  else enterGalaxy(slug).catch(swapFailed);
}

// ------------------------------------------------------------------ code tree
let scanTimer = 0, scanBusy = false, scanLast = 0;
/** Re-runs the code scan (lines, size, languages): 3 s after the last change, at most once a minute. */
function scheduleCodeScan() {
  clearTimeout(scanTimer);
  const wait = Math.max(3000, 60000 - (Date.now() - scanLast));
  scanTimer = setTimeout(async () => {
    if (scanBusy || !state.tree.nodes.size) return;
    scanBusy = true;
    column?.setScan(null);
    try { const s = await invoke('get_code_scan'); if (s) column?.setScan(s); } catch (_) { /* stays "in progress" until the next one */ }
    scanBusy = false;
    scanLast = Date.now();
  }, scanLast ? wait : 500);
}
function setTreeState(t) {
  state.tree = { root: String(t?.root ?? ''), nodes: new Map((t?.nodes ?? []).map((n) => [n.id, !!n.isDir])) };
  column?.setTree(state.tree.root, state.tree.nodes);
  scheduleCodeScan();
}
function treeDto() {
  return { root: state.tree.root, nodes: [...state.tree.nodes].map(([id, isDir]) => ({ id, isDir })) };
}
let treeEventSeen = false;   // a mem://tree already received is newer than a get_tree still in flight
function onTree(t) { treeEventSeen = true; setTreeState(t); ov?.setTree(treeDto()); }
function onTreeDiff(d) {
  const nodes = state.tree.nodes;
  for (const id of d?.removed ?? []) {
    nodes.delete(id);
    const prefix = id + '/';
    for (const k of [...nodes.keys()]) if (k.startsWith(prefix)) nodes.delete(k);
  }
  for (const n of d?.added ?? []) if (n && typeof n.id === 'string') nodes.set(n.id, !!n.isDir);
  ov?.applyTreeDiff(d);
  column?.setTree(state.tree.root, nodes);
  scheduleCodeScan();
}

// ------------------------------------------------------------------ filters
function chip(label, active, color, onToggle, title) {
  return el('button', {
    cls: 'mc-chip' + (active ? ' is-on' : ''), text: label, title,
    attrs: { type: 'button', 'aria-pressed': String(active) },
    style: color ? { '--chip': `var(--${color})` } : undefined,
    on: { click: onToggle },
  });
}

function renderFilters() {
  const count = (type) => state.graph.nodes.filter((n) => n.mtype === type).length;
  $('typeFilters').replaceChildren(...TYPES.map((type) => chip(
    `${typeLabel(type)} ${count(type)}`, !state.hiddenTypes.has(type), type === 'unknown' ? 'grey' : colorKeyOfType(type),
    () => { toggle(state.hiddenTypes, type); onFiltersChanged(); }, t('chip.type', { x: typeLabel(type) }))));
  $('projectFilters').replaceChildren(...state.graph.projects.map(projectChip));
  renderProjectCount();
  renderSettings();
}
/** Title line of the folded project list: how many, and how many are shown when some are hidden. */
function renderProjectCount() {
  const all = state.graph?.projects ?? [], n = all.length, m = all.filter((p) => !state.hiddenProjects.has(p.slug)).length;
  $('projectCount').textContent = m === n ? String(n) : t('mem.projectsShown', { m, n });
}
/** Project chip: click on the name = frame the constellation (shows it again if hidden); the eye = hide/show. */
function projectChip(p) {
  const on = !state.hiddenProjects.has(p.slug);
  return el('span', { cls: 'mc-chip mc-pchip' + (on ? ' is-on' : '') },
    el('button', {
      cls: 'mc-pchip-name', text: `${p.label} ${p.count}`, title: t('chip.open', { x: p.slug }),
      attrs: { type: 'button' },
      on: { click: () => {
        if (state.hiddenProjects.has(p.slug)) { state.hiddenProjects.delete(p.slug); onFiltersChanged(); }
        openProject(p.slug);
      } },
    }),
    el('button', {
      cls: 'mc-pchip-eye', text: on ? '◉' : '○', title: t(on ? 'chip.hide' : 'chip.show'),
      attrs: { type: 'button', 'aria-pressed': String(on), 'aria-label': `${on ? 'Hide' : 'Show'} project ${p.label}` },
      on: { click: () => { toggle(state.hiddenProjects, p.slug); onFiltersChanged(); } },
    }));
}
function colorKeyOfType(t) { return { project: 'cyan', feedback: 'orange', user: 'green', reference: 'violet' }[t] ?? 'grey'; }
function toggle(set, v) { if (set.has(v)) set.delete(v); else set.add(v); }
function onFiltersChanged() { saveFilters(); renderFilters(); pushToEngine(); renderResults(); renderLatest(); }

// ------------------------------------------------------------------ side panel (open / closed)
const SIDE_KEY = 'memcore.side.v1';
function setSide(open, persist = true) {
  document.querySelector('.mc-shell').classList.toggle('is-side-closed', !open);
  $('sidePanel').inert = !open;
  const b = $('btnSide');
  b.textContent = open ? '›' : '‹';
  b.dataset.i18nTitle = open ? 'side.close' : 'side.open';
  b.title = t(b.dataset.i18nTitle);
  b.setAttribute('aria-expanded', String(open));
  if (persist) try { localStorage.setItem(SIDE_KEY, open ? 'open' : 'closed'); } catch (_) { /* never mind */ }
}
const sideOpen = () => !document.querySelector('.mc-shell').classList.contains('is-side-closed');

// ------------------------------------------------------------------ settings (panels, memories shown)
function loadFilters() {
  let f = { types: [], projects: [] };
  try { f = parseFilters(localStorage.getItem(FILTER_KEY) ?? 'null'); } catch (_) { /* storage unavailable */ }
  state.hiddenTypes = new Set(f.types.filter((t) => TYPES.includes(t)));
  state.hiddenProjects = new Set(f.projects);
}
function saveFilters() {
  try {
    localStorage.setItem(FILTER_KEY, JSON.stringify({ types: [...state.hiddenTypes], projects: [...state.hiddenProjects] }));
  } catch (_) { /* never mind */ }
}
function checkRow(label, checked, onChange, color) {
  const box = el('input', { attrs: { type: 'checkbox' } });
  box.checked = checked;
  box.addEventListener('change', () => onChange(box.checked));
  const row = el('label', { cls: 'mc-set-row' }, box, el('span', { text: label }));
  if (color) row.style.setProperty('--chip', `var(--${color})`);
  return row;
}
function renderSettings() {
  if (!$('setTypes')) return;
  const count = (type) => state.graph.nodes.filter((n) => n.mtype === type).length;
  $('setTypes').replaceChildren(...TYPES.map((type) => checkRow(`${typeLabel(type)} (${count(type)})`, !state.hiddenTypes.has(type), (v) => {
    if (v) state.hiddenTypes.delete(type); else state.hiddenTypes.add(type);
    onFiltersChanged();
  }, type === 'unknown' ? 'grey' : colorKeyOfType(type))));
  $('setProjects').replaceChildren(...state.graph.projects.map((p) => checkRow(`${p.label} (${p.count})`, !state.hiddenProjects.has(p.slug), (v) => {
    if (v) state.hiddenProjects.delete(p.slug); else state.hiddenProjects.add(p.slug);
    onFiltersChanged();
  })));
}

// ------------------------------------------------------------------ settings: code folders and mascot
function renderCodeFolders() {
  const { roots, empty } = rootsView(appSettings);
  column?.setRoots(roots.length);
  const list = $('setRoots');
  if (!list) return;
  list.replaceChildren(...(empty ? [el('li', { cls: 'mc-root-none', text: t('set.noFolder') })]
    : roots.map((r) => el('li', {}, el('span', { text: r }),
      el('button', { cls: 'mc-btn', text: t('set.remove'), attrs: { type: 'button', 'aria-label': t('set.removeX', { x: r }) }, on: { click: () => saveRoots(roots.filter((x) => x !== r)) } })))));
  renderHint();
}

// ------------------------------------------------------------------ map hint
// The anatomy hint shows on the first visit only (then fades); with no code folder, the empty-state hint
// and its "Add a code folder" button stay until a folder is added.
let hintShown = false, hintTimer = 0;
function renderHint() {
  if (appSettings == null) return;   // not known yet: empty state or not
  const empty = rootsView(appSettings).empty;
  const hint = $('mapHint');
  $('btnEmptyAdd').hidden = !empty;
  $('btnHintOk').hidden = empty;
  if (empty) {
    $('mapHintText').textContent = t('hint.empty');
    hint.classList.remove('is-fading');
    hint.hidden = state.view === 'galaxy';
    return;
  }
  $('mapHintText').textContent = t(STYLE_HINT[visualStyle()]);
  if (store.get(HINT_KEY) === 'seen' && !hintShown) { hint.hidden = true; return; }
  if (!hintShown) {
    hintShown = true;
    store.set(HINT_KEY, 'seen');
    clearTimeout(hintTimer);
    hintTimer = setTimeout(dismissHint, HINT_MS);
  }
  hint.hidden = state.view === 'galaxy' || hint.classList.contains('is-gone');
}
function dismissHint() {
  const hint = $('mapHint');
  if (rootsView(appSettings).empty) return;
  clearTimeout(hintTimer);
  hint.classList.add('is-fading');
  setTimeout(() => { hint.classList.add('is-gone'); hint.hidden = true; }, 700);
}
function showRootNotes(notices, error) {
  $('rootNotes').replaceChildren(...(error ? [el('div', { cls: 'mc-set-error', text: error })] : []),
    ...(notices ?? []).map((n) => el('div', { text: why(n) })));
}
async function saveRoots(roots) {
  try {
    const r = await invoke('set_code_roots', { roots });
    appSettings = { ...appSettings, codeRoots: r.roots };
    showRootNotes(r.notices);
  } catch (e) { showRootNotes([], why(e)); return false; }
  renderCodeFolders();
  return true;
}
async function addRoot() {
  const path = cleanPathInput($('rootInput').value);
  if (!path) return;
  const before = rootsView(appSettings).roots;
  if (await saveRoots([...before, path])) $('rootInput').value = '';
}
function renderMascotChoice() {
  const sel = $('mascotSelect');
  const c = mascotChoice(appSettings?.mascot ?? null, builtinMascots);
  sel.replaceChildren(el('option', { text: t('set.mascotNone'), attrs: { value: 'none' } }),
    ...builtinMascots.map((n) => el('option', { text: n, attrs: { value: `builtin:${n}` } })),
    el('option', { text: t('set.mascotCustom'), attrs: { value: 'custom' } }));
  // a half-filled "Custom file..." choice (no path applied yet) stays on screen
  const pending = sel.dataset.pending === '1' && c.select === 'none';
  sel.value = pending ? 'custom' : c.select;
  $('mascotForm').hidden = !pending && c.select !== 'custom';
  if (c.path) $('mascotPath').value = c.path;
}
async function applyMascot(select) {
  const value = mascotValueFor(select, $('mascotPath').value);
  $('mascotSelect').dataset.pending = select === 'custom' ? '1' : '0';   // survives a mem://settings reload
  $('mascotForm').hidden = select !== 'custom';
  if (value === undefined) { $('mascotPath').focus(); return; }   // custom chosen, no path yet
  const err = $('mascotError');
  try {
    await invoke('set_mascot', { value });
    appSettings = { ...appSettings, mascot: value };
    err.hidden = true;
  } catch (e) {
    err.textContent = why(e); err.hidden = false;
    renderMascotChoice();   // the stored mascot stays selected
  }
}
// ------------------------------------------------------------------ settings: overview style (Neural / Strings / Atom / Tokamak)
const STYLES = ['neural', 'strings', 'atom', 'tokamak'];
const STYLE_HINT = { neural: 'hint.text', strings: 'hint.textStrings', atom: 'hint.textAtom', tokamak: 'hint.textTokamak' };
const visualStyle = () => (STYLES.includes(appSettings?.visualStyle) ? appSettings.visualStyle : 'neural');
async function saveStyle(style) {
  try {
    const s = await invoke('set_visual_style', { style });
    appSettings = { ...appSettings, visualStyle: s?.visualStyle ?? style };
  } catch (e) { toast(t('set.styleError', { x: why(e) }), true); }
  syncStyle();
}
function syncStyle() {
  $('styleSelect').value = visualStyle();
  ov?.setStyle(visualStyle());   // no-op when unchanged
  if (!$('mapHint').hidden) renderHint();
}
// ------------------------------------------------------------------ settings: names written on the map (this PC's window only)
const NAMES_KEY = 'aiinteract.mapNames.v1';
const mapNames = () => normNames(store.get(NAMES_KEY));
function setMapNames(v) { store.set(NAMES_KEY, normNames(v)); ov?.setNames(mapNames()); flatMap?.update({ names: mapNames() }); memorySort?.refresh(); resumePanel?.redraw(); }
// ------------------------------------------------------------------ settings: reduced effects (this PC, both windows)
const reducedEffects = () => isReduced(store.get(EFFECTS_KEY));
function setReducedEffects(on) { store.set(EFFECTS_KEY, on ? 'reduced' : 'full'); markEffects(document.documentElement, on); (ov ?? engine)?.setReduced(on); }
// ------------------------------------------------------------------ settings: context limit (Auto / 200k / 1M)
const CTX_LIMITS = ['auto', '200k', '1m'];
const ctxLimit = () => (CTX_LIMITS.includes(appSettings?.contextLimit) ? appSettings.contextLimit : 'auto');
async function saveCtxLimit(limit) {
  try {
    const s = await invoke('set_context_limit', { limit });
    appSettings = { ...appSettings, contextLimit: s?.contextLimit ?? limit };
  } catch (e) { toast(t('set.limitError', { x: why(e) }), true); }
  $('ctxLimitSelect').value = ctxLimit();
}
async function loadAppSettings() {
  const prev = appSettings;
  appSettings = await invoke('get_settings').catch(() => appSettings);
  // stale messages go when the setting they talk about changed (our own saves already updated `prev`)
  if (prev?.mascot !== appSettings?.mascot) $('mascotError').hidden = true;
  if (JSON.stringify(prev?.codeRoots) !== JSON.stringify(appSettings?.codeRoots)) showRootNotes([]);
  renderCodeFolders();
  renderMascotChoice();
  syncStyle();
  $('ctxLimitSelect').value = ctxLimit();
  $('notifyWaitBox').checked = !!appSettings?.notifyOnWait;
  $('notifyCtxBox').checked = !!appSettings?.notifyOnContext;
  showDangerSettings(document, appSettings);
  facesView?.update({ settings: appSettings });
  facesBoard?.update({ settings: appSettings });
  sessionBar?.update({ settings: appSettings });
  toolsPanel?.setTools(appSettings?.tools);
}

// ------------------------------------------------------------------ search
let searchTimer = 0, searchSeq = 0;
function onSearchInput() {
  clearTimeout(searchTimer);
  searchTimer = setTimeout(() => { state.query = $('search').value.trim(); runSearch(); }, 150);
}
async function runSearch() {
  const seq = ++searchSeq;
  if (!state.query) { state.hits = null; recalled = null; renderResults(); applyInspector(); return; }
  try {
    if (recallMode) {
      const r = await invoke('recall', { query: state.query });
      if (seq !== searchSeq) return;
      recalled = recallSummary(r);
      state.hits = new Set(recalled.memories.map(norm));
    } else {
      const ids = await invoke('search', { query: state.query });
      if (seq !== searchSeq) return;
      recalled = null;
      state.hits = new Set(ids.map(norm));
    }
  } catch (e) {
    if (seq !== searchSeq) return;
    state.hits = new Set();
    recalled = null;
    toast(t('msg.search', { x: why(e) }), true);
  }
  renderResults();
  applyInspector();
}

// ------------------------------------------------------------------ memory inspector
/** Health report received: panel, card problems and brain tints. */
function onHealth(h) {
  healthNow = h;
  flatMap?.update({ marks: markMap(h) });
  healthPanel?.update(h);
  memorySort?.refresh();
  applyInspector();
  if (state.memory && state.selected) fillProblems(state.selected);
}

/** Tints unhealthy memories and lights recall hits on the brain (the galaxy engine is not tinted). */
function applyInspector() {
  if (!ov) return;
  ov.setMarks(markMap(healthNow));
  ov.setLit(recallMode && recalled && !recalled.empty ? state.hits : null);
  if (recallMode && recalled) for (const p of recalled.files) ov.memoryEvent({ kind: 'claude_md_load', path: p });
}

/** `applyStrings` fills the search field from `data-i18n-ph`: that key follows the mode. */
function setSearchHint() {
  const s = $('search');
  s.dataset.i18nPh = recallMode ? 'recall.ph' : 'mem.search';
  s.placeholder = t(s.dataset.i18nPh);
}

function toggleRecall() {
  recallMode = !recallMode;
  $('recallToggle').setAttribute('aria-pressed', String(recallMode));
  $('recallToggle').classList.toggle('is-on', recallMode);
  setSearchHint();
  recalled = null;
  state.query = $('search').value.trim();
  runSearch();
}

/** The block of the memory shown, built once per memory: a redraw of the card keeps what is being typed. */
let actions = null;   // { id, panel }
function actionsBlock(n) {
  if (actions?.id !== n.id) actions = { id: n.id, panel: createMemoryActions(n, { t: (k, v) => t(k, v), agents: connectedAgents, copy: copyText, toast }) };
  actions.panel.refresh();
  actions.panel.setTwins(twinsOf(healthNow, n.id));
  return actions.panel.root;
}
function fillProblems(id) {
  const host = document.getElementById('cardProblems');
  if (!host || state.selected !== id) return;
  host.replaceChildren(problemsBody(problemsFor(healthNow, id), (x) => state.byId.get(x) ? nodeLabel(state.byId.get(x)) : stem(x), selectAndFly, t));
}

async function fillHistory(id) {
  const host = document.getElementById('cardHistory');
  if (!host) return;
  try {
    const h = await invoke('memory_history', { path: id });
    if (state.selected !== id || !document.getElementById('cardHistory')) return;
    host.replaceChildren(historyBody(h, Date.now(), t));
  } catch (e) {
    host.replaceChildren(el('p', { cls: 'mc-muted', text: t('hist.failed', { x: why(e) }) }));
  }
}
function renderResults() {
  const box = $('results');
  flatMap?.setHits(state.hits ?? null);
  if (!state.hits) { box.hidden = true; box.replaceChildren(); return; }
  const found = state.graph.nodes.filter((n) => !n.ghost && state.hits.has(norm(n.id)));
  const shown = found.filter(isVisible);
  const hidden = found.length - shown.length;
  const head = el('div', { cls: 'mc-results-head',
    text: [t('find.results', { n: shown.length }), hidden ? t('find.hidden', { n: hidden }) : ''].filter(Boolean).join(' ') });
  const extra = [];
  if (recallMode && recalled) {
    if (recalled.empty) extra.push(el('p', { cls: 'mc-empty', text: t('recall.none') }));
    for (const r of recalled.rules) {
      extra.push(el('button', { cls: 'mc-result mc-rule-hit', attrs: { type: 'button' }, title: `${r.path}:${r.line}`,
        on: { click: () => openInEditor(r.path) } }, el('span', { text: r.text })));
    }
  }
  box.replaceChildren(head, ...shown.map((n) => nodeButton(n.id, 'mc-result')), ...extra);
  box.hidden = false;
}

// ------------------------------------------------------------------ selection and card
/**
 * Choosing a memory from the panel: the camera leaves right away, the card follows (async loading).
 * Outside its project's galaxy (overview or another project), dive in first.
 */
function selectAndFly(id) {
  const p = select(id);
  if (!id) return p;
  showTab('card');
  if (stage === 'flat') { flatMap.reveal(id); return p; }
  const slug = state.byId.get(id)?.project;
  if (engine && state.project === slug) engine.flyTo(id);
  else if (slug) enterGalaxy(slug, () => { if (state.selected === id) { engine?.highlight(id); engine?.flyTo(id); } }).catch(swapFailed);
  return p;
}

// ------------------------------------------------------------------ column tabs
// Three tabs (Activity, Memory, Code); the card, health, face styles and settings are sub-pages with a
// "Back" bar that returns to the tab they were opened from.
const TABS = { activity: 'paneActivity', memory: 'paneMemory', code: 'paneCode' };
const SUBPAGES = { card: ['paneCard', 'pane.card'], health: ['paneHealth', 'pane.health'], tools: ['paneTools', 'pane.tools'], projects: ['paneProjects', 'pane.projects'], myrules: ['paneMyRules', 'pane.myrules'], undo: ['paneUndo', 'pane.undo'], resume: ['paneResume', 'pane.resume'], faces: ['paneFaces', 'pane.faces'], settings: ['paneSettings', 'pane.settings'] };
let currentTab = 'activity', currentPage = 'activity';
function showTab(name) {
  const sub = Object.hasOwn(SUBPAGES, name);
  if (!sub && !Object.hasOwn(TABS, name)) return;
  if (!sub) currentTab = name;
  currentPage = name;
  for (const [k, pane] of Object.entries(TABS)) $(pane).hidden = k !== name;
  for (const [k, [pane]] of Object.entries(SUBPAGES)) $(pane).hidden = k !== name;
  for (const btn of document.querySelectorAll('.mc-tab')) {
    const on = btn.dataset.tab === currentTab;
    btn.classList.toggle('is-on', on);
    btn.setAttribute('aria-selected', String(on && !sub));
  }
  $('subHead').hidden = !sub;
  if (sub) { $('subTitle').dataset.i18n = SUBPAGES[name][1]; $('subTitle').textContent = t(SUBPAGES[name][1]); }
  if (sub && !zen && !sideOpen()) setSide(true);
  facesView?.show(name === 'faces');
  projectsPanel?.show(name === 'projects');
  undoPanel?.show(name === 'undo');
  resumePanel?.show(name === 'resume');
  myRules?.show(name === 'myrules');
  if (name === 'settings') memoryCopy?.open();
  if (name === 'memory' && weightPanel) invoke('memory_weight').then((w) => weightPanel.update(w)).catch(() => weightPanel.fail());   // read again on open
  if (name === 'health' && healthPanel) {   // recomputed on open
    invoke('get_health').then(onHealth).catch(() => {});
    invoke('claude_md_check').then((r) => rulesPanel?.update(r)).catch(() => {});
  }
}
/** Shortcuts of the menu and of the Memory tab: Settings, at the copy of the memory. */
function openCopy() {
  showTab('settings');
  $('copyTitle').scrollIntoView({ block: 'start' });
  $('memoryCopy').querySelector('input')?.focus({ preventScroll: true });
}
let toolsPanel = null;
let myRules = null;   // "Are my rules followed?"
let projectsPanel = null;   // project health (application only: browser mode has no backend for it)
let undoPanel = null;       // the same for the page that puts files back
let resumePanel = null;     // "Where was I?" (application only as well)
/** Tool runs: the panel, the menu badge and the red flags on the code tree. */
function onTools(dto) {
  toolsPanel?.setState(dto);
  const n = toolsBadgeCount(dto);
  const b = $('toolsBadge'); b.textContent = String(n); b.hidden = n === 0;
  ov?.setFlags(flagIds(dto));
  ov?.setScans(dto, scanText());
  lastToolsDto = dto;
  refreshControl();
}
let lastToolsDto = null;
/** Map labels of the tool scans, in the UI language. */
const scanText = () => ({
  findings: (tools, n) => t('scan.findings', { tools: tools.join(', '), n }),
  clean: (tools) => t('scan.clean', { tools: tools.join(', ') }),
});
let healthCount = 0;
function setHealthBadge(n) {
  healthCount = n;
  const b = $('healthBadge'); b.textContent = String(n); b.hidden = n === 0;
  $('menuDot').hidden = n === 0;
  const line = $('healthLine');
  line.hidden = false;
  line.classList.toggle('is-ok', n === 0);
  line.textContent = n ? t('mem.health', { n }) : t('mem.healthOk');
}

function nodeButton(id, cls = 'mc-link', onClick = () => selectAndFly(id)) {
  const n = state.byId.get(id);
  const label = n ? nodeLabel(n) : stem(id);
  const extra = n?.ghost === 'missing' ? ' (not found)' : n?.ghost === 'ambiguous' ? ' (ambiguous)' : '';
  const project = n ? projectLabel(n.project) : '';
  return el('button', {
    cls, attrs: { type: 'button' }, title: id,
    style: { '--dot': `var(--${n?.colorKey ?? 'grey'})` },
    on: { click: onClick },
  }, el('i', { attrs: { 'aria-hidden': 'true' } }), el('span', { text: label + extra }), project ? el('small', { text: project }) : null);
}
const projectLabel = (slug) => state.graph.projects.find((p) => p.slug === slug)?.label ?? slug;

let cardSeq = 0;
async function select(id) {
  state.selected = id || null;
  engine?.highlight(state.selected);
  flatMap?.setSelected(state.selected);
  const seq = ++cardSeq;
  if (!id) { state.memory = null; renderEmptyCard(); return; }
  const node = state.byId.get(id);
  if (node?.ghost) { state.memory = null; renderGhostCard(node); return; }
  try {
    const m = await invoke('get_memory', { path: id });
    if (seq !== cardSeq) return;
    state.memory = m;
    renderMemoryCard(m);
  } catch (e) {
    if (seq !== cardSeq) return;
    state.memory = null;
    $('card').replaceChildren(el('p', { cls: 'mc-empty', text: t('mcard.unreadable', { x: why(e) }) }));
  }
}
let cardTimer = 0;
function refreshCardSoon() { clearTimeout(cardTimer); cardTimer = setTimeout(() => select(state.selected), 200); }

function renderEmptyCard() {
  $('card').replaceChildren(el('p', { cls: 'mc-empty', text: t('mcard.empty') }));
}

function cardHeader(n, subtitle) {
  return el('header', { cls: 'mc-card-head', style: { '--dot': `var(--${n.colorKey})` } },
    el('h2', {}, el('i', { attrs: { 'aria-hidden': 'true' } }), el('span', { text: nodeLabel(n) })),
    el('p', { cls: 'mc-muted', text: subtitle }));
}

function fields(rows) {
  const dl = el('dl', { cls: 'mc-fields' });
  for (const [k, v] of rows) dl.append(el('dt', { text: k }), el('dd', { text: v == null || v === '' ? '—' : String(v) }));
  return dl;
}

function section(title, ...content) {
  return el('section', { cls: 'mc-sec' }, el('h3', { text: title }), ...content);
}

function linkList(ids) {
  if (!ids.length) return el('p', { cls: 'mc-muted', text: t('mcard.none') });
  return el('div', { cls: 'mc-links' }, ...ids.map((id) => nodeButton(id)));
}

function renderMemoryCard(m) {
  const n = m.node;
  const body = el('div', { cls: 'mc-md' });
  body.append(sanitizeHtml(renderMarkdown(m.body)));
  body.addEventListener('click', (e) => {
    const a = e.target.closest('a.mc-wikilink');
    if (!a) return;
    e.preventDefault();
    const id = resolveWikilink(a.dataset.target, m);
    if (id) selectAndFly(id); else toast(t('msg.link', { x: a.dataset.target }), true);
  });
  const sessions = m.sessions.length
    ? el('div', { cls: 'mc-sessions' }, ...m.sessions.map((s) => el('code', { text: shortSession(s), title: s })))
    : el('p', { cls: 'mc-muted', text: t('mcard.none') });

  const typing = document.activeElement?.closest?.('.mc-act') ? document.activeElement : null;
  $('card').replaceChildren(...[
    cardHeader(n, `${typeLabel(n.mtype)} · ${projectLabel(n.project)}${n.isIndex ? ` · ${t('mcard.index')}` : ''}`),
    n.description ? el('p', { cls: 'mc-desc', text: n.description }) : null,
    actionsFor(n).length ? section(t('act.title'), actionsBlock(n)) : null,
    section(t('mcard.header'), fields([
      [t('mcard.name'), n.name], [t('mcard.desc'), n.description], [t('mcard.type'), typeLabel(n.mtype)],
      [t('mcard.modified'), m.modified], [t('mcard.origin'), m.originSession],
    ])),
    section(t('mcard.usage'), fields([
      [t('mcard.recalls'), m.recalls], [t('mcard.writes'), m.writes],
      [t('mcard.lastRecall'), fmtDate(m.lastRecall)], [t('mcard.lastWrite'), fmtDate(m.lastWrite)],
      [t('mcard.lastActivity'), fmtDate(n.lastActivity)], [t('mcard.modifiedAt'), fmtDate(m.modified)],
    ])),
    section(t('mcard.history'), el('div', { attrs: { id: 'cardHistory' } }, el('p', { cls: 'mc-muted', text: t('mcard.loading') }))),
    section(t('mcard.problems'), el('div', { attrs: { id: 'cardProblems' } })),
    section(t('mcard.sessions', { x: m.sessions.length }), sessions),
    section(t('mcard.out', { x: m.linksOut.length }), linkList(m.linksOut)),
    section(t('mcard.in', { x: m.linksIn.length }), linkList(m.linksIn)),
    section(t('mcard.content'), body),
    el('div', { cls: 'mc-card-actions' },
      el('code', { cls: 'mc-path', text: n.id, title: n.id }),
      el('button', { cls: 'mc-btn is-accent', text: t('mcard.open'), attrs: { type: 'button' }, on: { click: () => openInEditor(n.id) } })),
  ].filter(Boolean));
  if (typing?.isConnected) typing.focus({ preventScroll: true });
  fillProblems(n.id);
  fillHistory(n.id);
}

function renderGhostCard(n) {
  const linksIn = state.graph.edges.filter((e) => e.to === n.id).map((e) => e.from);
  const ambiguous = n.ghost === 'ambiguous';
  $('card').replaceChildren(...[
    cardHeader(n, `${t(ambiguous ? 'mcard.ambiguous' : 'mcard.ghost')} · ${projectLabel(n.project)}`),
    el('p', { cls: 'mc-desc', text: t(ambiguous ? 'mcard.several' : 'mcard.noneNamed', { x: n.name }) }),
    ambiguous ? section(t('mcard.candidates', { x: n.candidates?.length ?? 0 }), linkList(n.candidates ?? [])) : null,
    section(t('mcard.in', { x: linksIn.length }), linkList(linksIn)),
  ].filter(Boolean));
}

/** [[x]] -> the node resolved by the link engine (outgoing links), otherwise a memory with the same name. */
function resolveWikilink(target, m) {
  const t = String(target).trim().toLowerCase();
  const matches = (n) => n && (nodeLabel(n).trim().toLowerCase() === t || (!n.ghost && stem(n.id).toLowerCase() === t));
  const out = m.linksOut.map((id) => state.byId.get(id)).find(matches);
  if (out) return out.id;
  const same = state.graph.nodes.filter((n) => !n.ghost && !n.isIndex && matches(n));
  return (same.find((n) => n.project === m.node.project) ?? same[0])?.id ?? null;
}

async function openInEditor(path) {
  try { await invoke('open_in_editor', { path }); } catch (e) { toast(why(e), true); }
}

// ------------------------------------------------------------------ live events
/** `mem://event`: state (satellites, feed) right away; the scene may wait for the end of a swap. */
function onEvent(e) {
  const id = e.path ? state.byNorm.get(norm(e.path)) ?? null : null;
  const sk = sessionKey(e.session);
  let satChanged = false;
  if (sk) noteAgent(sk);
  if (sk && e.kind !== 'session_end' && !state.sessions.has(sk)) { state.sessions.add(sk); satChanged = true; }
  else if (e.kind === 'session_end' && sk && state.sessions.delete(sk)) satChanged = true;
  toScene({ type: 'mem', e, id, satChanged });
  if (id && PULSE_KINDS.has(e.kind)) flatMap?.pulse(id);
  const n = id ? state.byId.get(id) : null;
  column?.memory(e, id, n ? nodeLabel(n) : null);
  recap.memory(e);
  setMood(e.kind);
  if (e.kind === 'session_end') showRecap(e.session, sessionBar?.nameOf(e.session));
  if (id && id === state.selected) refreshCardSoon();
}

/** `mem://code`: feed, mood, recap counts, and the overview's tree lights up. */
function onCode(c) {
  column?.code(c);
  recap.code(c);
  setMood(c?.kind);
  toScene({ type: 'code', c });
}

// ------------------------------------------------------------------ mood (label and glow above the visual)
function setMood(kind) {
  if (kind) mood.hit(kind, Date.now());
  const m = mood.current(Date.now());
  const map = $('mapSection');
  if (map.dataset.mood === m && $('moodText').dataset.i18n === `mood.${m}`) return;
  map.dataset.mood = m;
  $('moodText').dataset.i18n = `mood.${m}`;
  $('moodText').textContent = t(`mood.${m}`);
}

// ------------------------------------------------------------------ end-of-session recap
let recapTimer = 0;
/** A session ended (SessionEnd hook, or gone from the live faces): one card with what it did. Both signals may come:
 *  `take` empties the counts, so the second one finds nothing to show. */
function showRecap(session, name) {
  const key = sessionKey(session);
  if (!key) return;
  column?.sessionEnd(session);
  const counts = recap.take(session);
  const text = recapText(counts, t);
  if (!text) return;
  $('recapTitle').textContent = t('recap.title', { x: withAgent(key, name || rawId(key).slice(-8)) });
  $('recapText').textContent = text;
  $('recapText').title = counts.read || counts.modified || counts.edits || counts.commands ? t('recap.announced') : '';
  const box = $('recap');
  for (const old of box.querySelectorAll('.mc-recap-note')) old.remove();
  for (const note of recapNotes(counts, agentOf(key))) {
    const p = document.createElement('p');
    p.className = 'mc-recap-note';
    p.textContent = t(note);
    box.append(p);
  }
  box.hidden = false;
  box.classList.remove('is-out');
  clearTimeout(recapTimer);
  recapTimer = setTimeout(hideRecap, RECAP_MS);
}
function hideRecap() {
  clearTimeout(recapTimer);
  const box = $('recap');
  if (box.hidden) return;
  box.classList.add('is-out');
  setTimeout(() => { if (box.classList.contains('is-out')) box.hidden = true; }, 350);
}

// ------------------------------------------------------------------ live sessions (bottom bar)
let liveSessions = [];
let facesSeen = false;           // the first snapshot never notifies
const ctxSeen = new Map();       // session id -> context level already told
const faceCtx = new Map();       // session id -> last mem://context reading
let sessionCard = null;
/** Wait timers, context warnings and the open card follow the sessions and the clock. */
function refreshControl() {
  const now = Date.now();
  facesBoard?.update({ badges: badges(liveSessions, faceCtx, now, lastToolsDto?.issues?.sessions, t) });
  sessionCard?.update({ sessions: liveSessions, ctx: faceCtx }, now);
}
/** Who did a feed line, once several sessions are live: { name, agent, label } or null. */
function whoOf(sid) {
  const name = liveSessions.length > 1 ? sessionBar?.nameOf(sid) : null;
  return name ? { name, agent: agentOf(sid), label: agentLabel(sid) } : null;
}
function onFaces(sessions) {
  const names = displayNames(liveSessions);
  for (const s of departed(liveSessions, sessions)) { showRecap(s.id, names.get(s.id)); faceCtx.delete(s.id); ctxSeen.delete(s.id); }
  notifyWaiting(facesSeen ? liveSessions : null, sessions, appSettings, { t });
  notifyDanger(facesSeen ? liveSessions : null, sessions, appSettings, { t });
  facesSeen = true;
  liveSessions = sessions;
  refreshControl();
  facesView?.update({ sessions });
  facesBoard?.update({ sessions });
  sessionBar?.update({ sessions });
  toolsPanel?.refresh();
  resumePanel?.poke();
  myRules?.poke();
  updateStats();
}

function toScene(item) { if (!queue.offer(item)) playItem(item); }

function playItem(item) {
  if (item.type === 'code') { ov?.codeActivity(item.c); return; }
  if (ov) overviewEvent(item);
  else if (engine) galaxyEvent(item);
}

function overviewEvent({ e, id }) {
  const n = id ? state.byId.get(id) : null;
  // memory hidden by the filters: no bead or pulse, only the mascot reacts
  const ev = n && !isVisible(n) ? { ...e, path: null } : e;
  if (!ov.memoryEvent(ev) && e.kind === 'claude_md_load' && e.path) state.pendingRings.push({ path: norm(e.path), at: Date.now() });
}

function galaxyEvent({ e, id, satChanged }) {
  const sk = sessionKey(e.session);
  if (satChanged) pushSatellites();
  if (PULSE_KINDS.has(e.kind)) {
    const sat = sk && state.sessions.has(sk) ? sk : undefined;
    if (!id || !engine.pulse(id, e.kind, sat)) {
      if (e.path && (e.kind === 'create' || e.kind === 'write')) state.pending.push({ path: norm(e.path), kind: e.kind, sat, at: Date.now() });
    }
  } else if (e.kind === 'claude_md_load' && e.path) {
    const ring = state.ringByNorm.get(norm(e.path));
    if (ring) engine.lightRing(ring);
    else state.pendingRings.push({ path: norm(e.path), at: Date.now() });   // joins the ring with the next graph
  }
}

/**
 * A just-created memory (or a never-seen CLAUDE.md) arrives with the next graph: replay its
 * pulse (or glow). The overview places a provisional bead itself: only glows are replayed there.
 */
function flushPending() {
  const now = Date.now();
  if (engine) {
    state.pending = state.pending.filter((p) => {
      if (now - p.at > 10000) return false;
      const id = state.byNorm.get(p.path);
      if (!id) return true;
      engine.pulse(id, p.kind, p.sat);
      return false;
    });
  }
  if (!engine && !ov) return;
  state.pendingRings = state.pendingRings.filter((r) => {
    if (now - r.at > 10000) return false;
    const ring = state.ringByNorm.get(r.path);
    if (!ring) return true;
    if (engine) engine.lightRing(ring); else ov.memoryEvent({ kind: 'claude_md_load', path: ring });
    return false;
  });
}

/** "Recenter": no more selection, default framing of the displayed view. */
function recenterView() {
  cancelSwap();
  select(null);
  if (engine) engine.recenter(); else ov?.recenter();
}

/** What the current stage keeps alive (stage.js decides): the Faces board and the Coordination view stop reading while the
 *  window is hidden, Coordination also in Zen. */
function applyStagePlan() {
  const plan = stagePlan(stage, { windowHidden, zen });
  flatMap?.show(plan.flat);
  facesBoard?.show(plan.faces);
  coordView?.show(plan.coordOpen);
}

/** "Brain" / "Map" / "Faces" / "Coordination" toolbar switch: the brain is replaced by a board (engine destroyed) and back.
 *  The choice between the brain and the flat map is kept for the next start (`keep` false: not the user's choice). */
function setStage(next, keep = true) {
  next = validStage(next, { browser: !!window.__AI_BROWSER__ });
  flatForNow = false;
  if (keep && (next === 'brain' || next === 'flat')) store.set(STAGE_KEY, next);
  if (stage === next) return;
  const prev = stage;
  stage = next;
  cancelSwap();
  $('mapSection').classList.toggle('is-board', stage !== 'brain');
  $('flatBoard').hidden = stage !== 'flat';
  $('facesBoard').hidden = stage !== 'faces';
  $('coordBoard').hidden = stage !== 'coord';
  for (const [id, s] of [['btnBrain', 'brain'], ['btnFlat', 'flat'], ['btnFaces', 'faces'], ['btnCoord', 'coord']]) {
    $(id).classList.toggle('is-on', stage === s);
    $(id).setAttribute('aria-pressed', String(stage === s));
  }
  const side = sideFor(prev, stage, { open: sideOpen(), saved: sideSaved });
  sideSaved = side.saved;
  if (side.apply !== null) setSide(side.apply, false);   // never saved: the user's own choice comes back on leaving
  if (stage !== 'brain') unmount();
  else if (!asleep) { try { mountOverview(); } catch (e) { noGraphics(e); return; } }
  applyStagePlan();
}

// ------------------------------------------------------------------ Zen: only the visual
function setZen(on) {
  zen = !!on;
  document.body.classList.toggle('is-zen', zen);
  $('btnZen').setAttribute('aria-pressed', String(zen));
  $('btnZenExit').hidden = !zen;   // not only invisible: gone from the tab order and the accessibility tree
  $('sidePanel').inert = zen || !sideOpen();
  sessionBar?.show(!zen && !windowHidden);
  applyStagePlan();
  closeMenu();
  if (zen) hideRecap();
}

// ------------------------------------------------------------------ settings menu (top bar)
function openMenu() {
  $('mainMenu').hidden = false;
  $('btnMenu').setAttribute('aria-expanded', 'true');
  $('mainMenu').querySelector('button:not(:disabled)')?.focus();
}
function closeMenu() {
  if ($('mainMenu').hidden) return;
  $('mainMenu').hidden = true;
  $('btnMenu').setAttribute('aria-expanded', 'false');
}

// ------------------------------------------------------------------ language and theme
/** The tray menu is drawn by the program, in the language of this page (no tray of its own in browser mode). */
function sendTrayLabels() {
  const keys = ['show', 'compact', 'full', 'toFaces', 'toBrain', 'browser', 'clickThrough', 'hooks', 'autostart', 'quit', 'tip'];
  T.event.emit?.('ui://tray-labels', Object.fromEntries(keys.map((k) => [k, t(`tray.${k}`)])))?.catch?.(() => {});
}
function applyLook() {
  document.documentElement.lang = lang;
  document.documentElement.dataset.theme = normTheme(store.get(THEME_KEY));
  applyStrings(document, t);
  sendTrayLabels();
  $('langSelect').value = lang;
  $('themeSelect').value = normTheme(store.get(THEME_KEY));
  $('namesSelect').value = mapNames();
  $('reducedBox').checked = reducedEffects();
  markEffects(document.documentElement, reducedEffects());
  if (hooksChecked) $('btnHooks').textContent = hooksLabel();
  setSide(sideOpen(), false);
  setHealthBadge(healthCount);
  renderHint();
  updateStats();
}
function setLang(v) {
  lang = normLang(v);
  t = createT(lang);
  store.set(LANG_KEY, lang);
  applyLook();
  column?.setLang(t, lang);
  coordView?.setLang();
  ov?.setWords(mapWords());
  flatMap?.refresh();
  weightPanel?.setLang(t, lang);
  memoryCopy?.refresh();
  if (state.graph) renderFilters();
  healthPanel?.refresh();
  memorySort?.refresh();
  rulesPanel?.refresh();
  renderResults();
  if (state.selected) select(state.selected); else renderEmptyCard();
  renderCodeFolders();
  renderMascotChoice();
  projectsPanel?.redraw();
  undoPanel?.redraw();
  resumePanel?.redraw();
  myRules?.redraw();
  sessionBar?.refresh();
  facesBoard?.update({});
  refreshControl();
  if (!$('recap').hidden) hideRecap();
}
function setTheme(v) { store.set(THEME_KEY, normTheme(v)); applyLook(); }

/** Esc: leaves Zen, closes the menu, then the selection (and framing), only then back up to the overview. */
function onEscape() {
  if (zen) { setZen(false); return; }
  if (!$('mainMenu').hidden) { closeMenu(); $('btnMenu').focus(); return; }
  const step = escapeStep({ zen: false, menu: false, stage, viewHandled: stage === 'coord' && coordView?.handleEscape() });
  if (step === 'flat') { if (state.selected) select(null); else flatMap?.back(); return; }   // the card first, then the open bubble
  if (step !== 'map') return;
  if (state.view === 'galaxy' && !state.selected) leaveGalaxy();
  else recenterView();
}

// ------------------------------------------------------------------ startup
async function start() {
  const css = getComputedStyle(document.documentElement);
  palette = {};
  for (const k of ['cyan', 'orange', 'green', 'violet', 'grey']) palette[k] = css.getPropertyValue('--' + k).trim();
  queue.hold();   // nothing is played before the first engine
  // pauseWhenHidden sees a single "engine": the one alive at the time of the change
  await pauseWhenHidden({ setFps: onWindowFps });

  $('winMin').addEventListener('click', () => winCall('minimize'));
  $('winMax').addEventListener('click', () => winCall('toggleMaximize'));
  $('winClose').addEventListener('click', () => winCall('close'));
  $('btnHooks').addEventListener('click', onHooks);
  $('btnBackfill').addEventListener('click', onBackfill);
  $('btnCompact').addEventListener('click', () => { closeMenu(); switchTo('compact'); });
  $('btnBrain').addEventListener('click', () => setStage('brain'));
  $('btnFlat').addEventListener('click', () => setStage('flat'));
  $('btnFaces').addEventListener('click', () => setStage('faces'));
  $('btnCoord').hidden = !!window.__AI_BROWSER__;   // browser mode has no backend reader for it
  $('btnCoord').addEventListener('click', () => setStage('coord'));
  $('btnZen').addEventListener('click', () => setZen(!zen));
  $('btnZenExit').addEventListener('click', () => setZen(false));
  $('btnMenu').addEventListener('click', (e) => { e.stopPropagation(); if ($('mainMenu').hidden) openMenu(); else closeMenu(); });
  $('mainMenu').addEventListener('click', (e) => { if (e.target.closest('button')) setTimeout(closeMenu, 0); });
  document.addEventListener('pointerdown', (e) => { if (!e.target.closest('.mc-menuwrap')) closeMenu(); });
  $('menuSettings').addEventListener('click', () => showTab('settings'));
  $('menuFaces').addEventListener('click', () => showTab('faces'));
  $('menuTools').addEventListener('click', () => showTab('tools'));
  $('menuProjects').hidden = !!window.__AI_BROWSER__;
  $('menuProjects').addEventListener('click', () => showTab('projects'));
  $('menuUndo').hidden = !!window.__AI_BROWSER__;
  $('menuUndo').addEventListener('click', () => showTab('undo'));
  $('menuMyRules').addEventListener('click', () => showTab('myrules'));
  $('menuHealth').addEventListener('click', () => showTab('health'));
  $('menuResume').hidden = !!window.__AI_BROWSER__;
  $('menuResume').addEventListener('click', () => showTab('resume'));
  for (const id of ['menuCopy', 'btnCopyMemory']) {   // application only, like the copy itself
    $(id).hidden = !!window.__AI_BROWSER__;
    $(id).addEventListener('click', openCopy);
  }
  $('styleSelect').addEventListener('change', () => saveStyle($('styleSelect').value));
  $('ctxLimitSelect').addEventListener('change', () => saveCtxLimit($('ctxLimitSelect').value));
  $('healthLine').addEventListener('click', () => showTab('health'));
  $('btnBack').addEventListener('click', () => showTab(currentTab));
  $('btnHintOk').addEventListener('click', dismissHint);
  $('recapClose').addEventListener('click', hideRecap);
  $('langSelect').addEventListener('change', () => setLang($('langSelect').value));
  $('themeSelect').addEventListener('change', () => setTheme($('themeSelect').value));
  $('namesSelect').addEventListener('change', () => setMapNames($('namesSelect').value));
  $('reducedBox').addEventListener('change', () => setReducedEffects($('reducedBox').checked));
  $('search').addEventListener('input', onSearchInput);
  $('labelsAll').addEventListener('change', (e) => engine?.setLabels(e.target.checked ? 'all' : 'event'));
  $('btnRecenter').addEventListener('click', recenterView);
  $('btnOverview').addEventListener('click', leaveGalaxy);
  document.addEventListener('keydown', (e) => {
    if (e.key !== 'Escape' || !$('modal').hidden) return;                 // the confirmation keeps its Esc
    if (!zen && e.target instanceof HTMLElement && e.target.matches('input, textarea')) return;   // Esc clears the search
    onEscape();
  });
  for (const b of document.querySelectorAll('.mc-tab')) b.addEventListener('click', () => showTab(b.dataset.tab));
  loadFilters();
  let side0 = 'open';
  try { side0 = localStorage.getItem(SIDE_KEY) ?? 'open'; } catch (_) { /* storage unavailable */ }
  setSide(side0 !== 'closed', false);
  $('btnSide').addEventListener('click', () => setSide(!sideOpen()));
  document.addEventListener('keydown', (e) => {
    if ((e.key !== 'p' && e.key !== 'P') || e.ctrlKey || e.altKey || e.metaKey) return;
    if (e.target instanceof HTMLElement && e.target.matches('input, textarea, select, [contenteditable]')) return;
    if (zen) return;
    setSide(!sideOpen());
  });
  column = createColumn({
    feed: $('feed'), today: $('today'), memTiles: $('memTiles'), latest: $('latest'),
    codeTiles: $('codeTiles'), langs: $('langs'), scanFoot: $('scanFoot'), rootLine: $('rootLine'),
  }, { t, lang, onOpenMemory: selectAndFly, whoOf });
  sessionBar = createSessionBar($('sessionChips'), { t: (k, v) => t(k, v), onPick: (id) => { if (chipTarget(stage) === 'agent') coordView?.selectAgent(agentOf(id)); else setStage('faces'); } });   // t changes with the language
  applyLook();
  setInterval(() => setMood(null), 1000);   // back to "Resting" after a quiet moment
  $('rootForm').addEventListener('submit', (e) => { e.preventDefault(); addRoot(); });
  $('mascotSelect').addEventListener('change', () => applyMascot($('mascotSelect').value));
  $('mascotForm').addEventListener('submit', (e) => { e.preventDefault(); applyMascot('custom'); });
  $('btnEmptyAdd').addEventListener('click', () => { showTab('settings'); if (!sideOpen()) setSide(true); $('rootInput').focus(); });
  $('btnShowAll').addEventListener('click', () => { state.hiddenTypes.clear(); state.hiddenProjects.clear(); onFiltersChanged(); });
  facesView = createFacesView($('paneFaces'), {
    setFace: (folder, face) => invoke('set_face', { folder, face }).catch((e) => toast(t('msg.face', { x: why(e) }), true)),
    clearFace: (folder) => invoke('set_face', { folder, face: null }).catch((e) => toast(t('msg.faceReset', { x: why(e) }), true)),
    setDefaultFace: (face) => invoke('set_default_face', { face }).catch((e) => toast(t('msg.faceDefault', { x: why(e) }), true)),
  });
  coordView = createCoordinationView($('coordBoard'), {
    api: createCoordinationApi(invoke), t: (k, v) => t(k, v), toast,
    faceKey: (a) => (a.id === 'codex' ? 'robot' : a.id === 'claude' ? 'blob' : 'minimal'),
  });
  flatMap = createFlatMap($('flatBoard'), {
    t: (k, v) => t(k, v), lang: () => lang, nameOf: nodeLabel, store,
    pick: (id) => { select(id); if (id) showTab('card'); },
  });
  facesBoard = createFacesBoard($('facesBoard'), {
    moveTile: (folder, pos) => invoke('set_face_tile', { folder, pos }).catch((e) => toast(t('msg.facePos', { x: why(e) }), true)),
    clearTiles: () => invoke('clear_face_tiles').catch((e) => toast(t('msg.faceArrange', { x: why(e) }), true)),
    pick: (id) => sessionCard.show(id),
    t: (k, v) => t(k, v),
  });
  const handover = createHandover(document.body, {
    load: (id) => invoke('get_handover', { id }), copy: copyText, namesHidden: () => mapNames() !== 'all',
  }, { t: () => t });
  myRules = createMyRules($('myRules'), { invoke, t: (k, v) => t(k, v), lang: () => lang, copy: copyText, why });
  myRules.load();
  sessionCard = createCard(document.body, {
    handOver: (s) => handover.open({ ...s, name: displayNames(liveSessions).get(s.id) }),
    rulesLine: (s, note) => myRules.cardLine(s, note),
    openFolder: (id) => invoke('open_session_folder', { id }), copy: copyText,
    goTo: window.__AI_BROWSER__ ? null : (id) => invoke('open_session', { id }),   // application only
    seen: (id, upto) => invoke('seen_danger', { id, upto }),
    tools: () => appSettings?.tools, runTool: (toolId, folder) => invoke('run_tool', { toolId, scope: 'project', session: null, folder }),
    undo: window.__AI_BROWSER__ ? null : (id) => { sessionCard.hide(); undoPanel.ask(id); showTab('undo'); },
  }, { t: () => t });
  setInterval(() => { if (liveSessions.some((s) => s.state === 'wait') || sessionCard.isOpen) refreshControl(); }, 1000);   // wait timers
  const notifySwitch = (box, save) => box.addEventListener('change', async () => {
    const on = box.checked;
    if (on && (await ensureNotifyPermission()) !== 'granted') {
      box.checked = false;
      toast(t('set.notifyBlocked'), true);
      return;
    }
    try { appSettings = { ...appSettings, ...(await save(on)) }; }
    catch (e) { box.checked = !on; toast(t('set.notifyFailed', { e: why(e) }), true); }
  });
  notifySwitch($('notifyWaitBox'), (on) => invoke('set_notify_on_wait', { on }));
  notifySwitch($('notifyCtxBox'), (on) => invoke('set_notify_on_context', { on }));
  wireDangerSettings(document, { invoke, saved: (s) => { appSettings = { ...appSettings, ...s }; }, failed: (e) => toast(t('set.dangerFailed', { e: why(e) }), true) });
  toolsPanel = createToolsPanel($('tools'), {
    invoke, t: (k, v) => t(k, v), toast,
    openFinding: (path, line) => invoke('open_finding', { path, line }).catch((e) => toast(t('msg.file', { x: why(e) }), true)),
    sessions: () => { const names = displayNames(liveSessions); return liveSessions.map((s) => ({ id: s.id, name: withAgent(s.id, names.get(s.id) || rawId(s.id).slice(-8)) })); },
    folders: () => (appSettings?.codeRoots ?? []).map((p) => ({ path: p, name: String(p).split(/[\\/]/).filter(Boolean).pop() || p })),
  });
  if (!window.__AI_BROWSER__) projectsPanel = createProjectsPanel($('projects'), { invoke, t: (k, v) => t(k, v), lang: () => lang });
  if (!window.__AI_BROWSER__) undoPanel = createUndoPanel($('undo'), { invoke, t: (k, v) => t(k, v), lang: () => lang, why, confirm: confirmDialog });
  if (!window.__AI_BROWSER__) {
    resumePanel = createResumePanel($('resume'), {
      invoke, t: (k, v) => t(k, v), lang: () => lang, names: mapNames, copy: copyText, why, store, lineHost: $('mapSection'),
      open: () => showTab('resume'),
    });
  }
  if (window.__AI_BROWSER__) { $('copyTitle').hidden = true; $('memoryCopy').hidden = true; }   // application only
  else memoryCopy = createMemoryCopy($('memoryCopy'), { invoke, t: (k, v) => t(k, v), lang: () => lang, why, copy: copyText, toast });
  weightPanel = createWeightPanel($('weight'), { t, lang });
  healthPanel = createHealthPanel($('health'), { onOpen: selectAndFly, t: (k, v) => t(k, v), toast, setBadge: setHealthBadge, agents: connectedAgents });
  rulesPanel = createRulesPanel($('rules'), { openFile: openInEditor, t: (k, v) => t(k, v) });
  memorySort = createMemorySort($('memorySort'), {
    t: (k, v) => t(k, v), lang: () => lang, names: mapNames, agents: connectedAgents, store, copy: copyText, toast, onOpen: selectAndFly,
    data: () => state.graph && { nodes: state.graph.nodes.filter((n) => isVisible(n)), projects: state.graph.projects, health: healthNow },
  });
  $('recallToggle').addEventListener('click', toggleRecall);
  for (const box of document.querySelectorAll('details.mc-fold')) {   // folded until opened once, then as left
    const key = `memcore.fold.${box.id}.v1`;
    box.open = store.get(key) === '1';
    box.addEventListener('toggle', () => store.set(key, box.open ? '1' : '0'));
  }
  renderEmptyCard();

  await listen('mem://settings', async () => {
    await loadAppSettings();
    mascot = await invoke('get_mascot').catch(() => null);
    ov?.setMascot(mascot); engine?.setMascot(mascot);
  });
  await listen('mem://coordination', (rev) => coordView?.poke(rev));
  await listen('mem://coordination-news', (list) => notifyCoordination(list, { t }));
  await listen('mem://projects', () => projectsPanel?.poke());
  await listen('mem://faces', (f) => onFaces(f?.sessions ?? []));
  await listen('mem://graph', applyGraph);
  await listen('mem://health', onHealth);
  await listen('mem://tools', onTools);
  await listen('mem://tool-progress', (p) => toolsPanel?.setProgress(p?.runs));
  await listen('mem://event', onEvent);
  await listen('mem://code', onCode);
  await listen('mem://context', (c) => { if (c?.session) { faceCtx.set(c.session, c); notifyContext(ctxSeen, c, liveSessions, appSettings, { t }); } ov?.contextReading(c); refreshControl(); });
  await listen('mem://scan', (e) => { if (e?.payload) column?.setScan(e.payload); });
  await listen('mem://tree', onTree);
  await listen('mem://tree-diff', onTreeDiff);
  await listen('mem://brain', setBrain);
  await listen('mem://ask-hooks', onAskHooks);
  const tree0 = await invoke('get_tree').catch(() => null);
  if (!treeEventSeen) setTreeState(tree0);   // empty until the first scan: mem://tree will follow
  applyGraph(await invoke('get_graph'));
  builtinMascots = await invoke('list_mascots').catch(() => []);
  const faces0 = (await invoke('get_faces').catch(() => ({ sessions: [] }))).sessions ?? [];
  await loadAppSettings();
  onFaces(faces0);
  mascot = await invoke('get_mascot').catch(() => null);   // an unreadable mascot: nothing drawn
  if (store.get(STAGE_KEY) === 'flat') setStage('flat');
  else try { mountOverview(); } catch (e) { noGraphics(e); }
  queue.release(playItem);
  if (window.mockTauri) window.mockTauri.app = { state, get ov() { return ov; }, get engine() { return engine; }, openProject, selectAndFly, showTab };   // dev pages only
  invoke('get_health').then(onHealth).catch((e) => toast(t('msg.health', { x: why(e) }), true));
  onTools(await invoke('get_tools').catch(() => null));
  setBrain(await invoke('brain_online'));   // mem://brain is only emitted on change
  invoke('app_version').then((v) => { $('appVersion').textContent = v; $('appVersion').hidden = !v; }).catch(() => {});   // no version: nothing shown
  await refreshHooks();
}

start().catch((e) => toast(t('msg.startup', { x: why(e) }), true));
