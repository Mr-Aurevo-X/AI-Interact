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
import { createHealthPanel } from './health-panel.js';
import { problemsFor, markMap, recallSummary, historyBody, problemsBody, createRulesPanel } from './inspector.js';
import { FILTER_KEY, parseFilters } from './hud-layout.js';
import { createColumn } from './column.js';
import { createSessionBar } from './sessions-bar.js';
import { createMood, createRecap, recapNotes, recapText, departed } from './activity.js';
import { createT, applyStrings, normLang, normTheme, LANG_KEY, THEME_KEY } from './i18n.js';
import { createFacesView } from './faces-view.js';
import { createToolsPanel, badgeCount as toolsBadgeCount, flagIds } from './tools-panel.js';
import { createFacesBoard } from './faces-board.js';
import { badges } from './faces/control.js';
import { createCard, copyText } from './faces/card.js';
import { notifyWaiting, ensureNotifyPermission } from './faces/notify.js';
import { rootsView, cleanPathInput, mascotChoice, mascotValueFor, EMPTY_HINT } from './settings-view.js';
import { agentColor, agentLabel, agentOf, rawId, sessionKey, shortSession } from './session-key.js';
import { displayNames, withAgent } from './faces/agent.js';

const T = window.__TAURI__;
const invoke = (cmd, args) => T.core.invoke(cmd, args);
const listen = (name, cb) => T.event.listen(name, (e) => cb(e.payload));
const $ = (id) => document.getElementById(id);

const TOAST_MS = 6000;
const RECAP_MS = 15000;
const HINT_KEY = 'aiinteract.hint.v1';     // 'seen' once the anatomy hint was shown
const HINT_MS = 14000;
const TYPES = ['project', 'feedback', 'user', 'reference', 'unknown'];
const TYPE_LABEL = { project: 'project', feedback: 'feedback', user: 'user', reference: 'reference', unknown: 'unknown' };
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
function fmtDate(v) {
  if (v == null || v === '') return '—';
  const d = new Date(v);
  return Number.isNaN(d.getTime()) ? String(v) : d.toLocaleString('en-US');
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
let boardOn = false;      // Faces board shown instead of the map (no engine, no WebGL context)
let facesBoard = null;
let ov = null;            // overview (createOverview); never both at once
let palette = null;
let fpsMode = 'auto';     // last pauseWhenHidden state, applied to every new engine
let healthPanel = null;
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
    toast(`Cannot switch mode: ${e?.message ?? e}`, true);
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
const hooksLabel = () => (state.hooks ? t(HOOKS_BUTTON[state.hooks.state] ?? 'hooks.install') : t('hooks.unavailable'));

async function refreshHooks() {
  hooksChecked = true;
  try {
    state.hooks = await invoke('hooks_info');
    $('btnHooks').textContent = hooksLabel();
    $('btnHooks').title = state.hooks.state === 'stale'
      ? 'ai-interact-hook entries exist but point to a different path, are incomplete, or the relay is missing or older than this app.'
      : '';
    $('btnHooks').disabled = false;
  } catch (e) {
    state.hooks = null;
    $('btnHooks').textContent = hooksLabel();
    $('btnHooks').disabled = true;
    $('btnHooks').title = String(e);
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
  else toast(`Hooks unavailable: ${$('btnHooks').title}`, true);
}

async function hooksFlow(info) {
  // absent -> install; stale -> repair (same command: rewrites the path); installed -> remove
  const action = info.state === 'installed' ? 'remove' : info.state === 'stale' ? 'repair' : 'install';
  const TEXT = {
    install: ['Install AI-Interact hooks', 'Adds 14 ai-interact-hook entries; other hooks stay untouched.', 'Install', 'Hooks installed'],
    repair: ['Repair AI-Interact hooks', 'Refreshes the relay and the path of the ai-interact-hook entries (and adds missing ones); other hooks stay untouched.', 'Repair', 'Hooks repaired'],
    remove: ['Remove AI-Interact hooks', 'Removes only the ai-interact-hook entries; the rest of the file is left as is.', 'Remove', 'Hooks removed'],
  }[action];
  const ok = await confirmDialog(
    TEXT[0],
    [
      ['File modified: ', info.settings],
      ['Backup first saved to: ', info.backups],
      [TEXT[1], null],
    ],
    TEXT[2],
  );
  if (!ok) return;
  $('btnHooks').disabled = true;
  try {
    const backup = await invoke(action === 'remove' ? 'hooks_uninstall' : 'hooks_install');
    toast(backup ? `${TEXT[3]}. Backup: ${backup}` : `${TEXT[3]}: settings file already right, left untouched.`);
  } catch (e) {
    toast(`Failed: ${e}`, true);
  }
  await refreshHooks();
}

async function onBackfill() {
  const b = $('btnBackfill');
  b.disabled = true;
  b.textContent = t('menu.backfillBusy');
  try {
    const n = await invoke('run_backfill');
    toast(`Catch-up complete: ${n} event${n > 1 ? 's' : ''} added.`);
  } catch (e) {
    toast(`Catch-up failed: ${e}`, true);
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
  for (const slug of [...state.hiddenProjects]) if (!g.projects.some((p) => p.slug === slug)) state.hiddenProjects.delete(slug);
  if (state.view === 'galaxy' && !g.projects.some((p) => p.slug === state.project)) {
    toast(`Project ${state.project} has no memory left: back to the overview.`);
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

/** Pushes the graph to the live engine: spine, or the galaxy of the single open project. */
function pushToEngine() {
  updateStats();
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
  return c;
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
  facesBoard?.show(boardOn && !windowHidden);
  sessionBar?.show(!zen && !windowHidden);
  clearTimeout(sleepTimer);
  if (mode === 'paused') sleepTimer = setTimeout(goToSleep, SLEEP_MS);
  else if (asleep) wakeUp();
}
function goToSleep() {
  if (swapInFlight) { sleepTimer = setTimeout(goToSleep, SLEEP_MS); return; }
  asleep = true; unmount();
}
function wakeUp() {
  asleep = false;
  queue.hold();
  try {
    if (state.view === 'galaxy' && state.graph.projects.some((p) => p.slug === state.project)) mountGalaxy(state.project);
    else mountOverview();
  } catch (e) { toast(`Cannot recreate the view: ${e?.message ?? e}`, true); }
  finally { queue.release(playItem); }
}

function mountOverview() {
  unmount();
  state.view = 'overview'; state.project = null;
  if (asleep || boardOn) return;      // recreated when the window returns / the board is closed
  ov = createOverview(takeCanvas(), { palette, mascot, style: visualStyle() });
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
  if (asleep || boardOn) return;
  engine = createEngine(takeCanvas(), { palette, mascot });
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
      toast(`Cannot open the galaxy of project ${slug}: ${e?.message ?? e}`, true);
      try { mountOverview(); } catch (e2) { toast(`Cannot recreate the overview: ${e2?.message ?? e2}`, true); }
    }
  } finally {
    // the most recent swap (or cancelSwap) releases the queue; a superseded swap touches nothing
    if (seq === swapSeq) { swapInFlight = false; queue.release(playItem); }
  }
  if (mounted) after?.();
}
const swapFailed = (e) => toast(`Cannot change view: ${e?.message ?? e}`, true);

/** Back to the overview (button, Esc, project gone). */
function leaveGalaxy() {
  swapSeq++;
  swapInFlight = false;
  queue.hold();
  try { mountOverview(); } catch (e) { toast(`Cannot recreate the overview: ${e?.message ?? e}`, true); }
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
  const count = (t) => state.graph.nodes.filter((n) => n.mtype === t).length;
  $('typeFilters').replaceChildren(...TYPES.map((t) => chip(
    `${TYPE_LABEL[t]} ${count(t)}`, !state.hiddenTypes.has(t), t === 'unknown' ? 'grey' : colorKeyOfType(t),
    () => { toggle(state.hiddenTypes, t); onFiltersChanged(); }, `Show or hide the "${TYPE_LABEL[t]}" type`)));
  $('projectFilters').replaceChildren(...state.graph.projects.map(projectChip));
  renderSettings();
}
/** Project chip: click on the name = frame the constellation (shows it again if hidden); the eye = hide/show. */
function projectChip(p) {
  const on = !state.hiddenProjects.has(p.slug);
  return el('span', { cls: 'mc-chip mc-pchip' + (on ? ' is-on' : '') },
    el('button', {
      cls: 'mc-pchip-name', text: `${p.label} ${p.count}`, title: `Open the galaxy of project ${p.slug}`,
      attrs: { type: 'button' },
      on: { click: () => {
        if (state.hiddenProjects.has(p.slug)) { state.hiddenProjects.delete(p.slug); onFiltersChanged(); }
        openProject(p.slug);
      } },
    }),
    el('button', {
      cls: 'mc-pchip-eye', text: on ? '◉' : '○', title: on ? 'Hide this project' : 'Show this project',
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
  const count = (t) => state.graph.nodes.filter((n) => n.mtype === t).length;
  $('setTypes').replaceChildren(...TYPES.map((t) => checkRow(`${TYPE_LABEL[t]} (${count(t)})`, !state.hiddenTypes.has(t), (v) => {
    if (v) state.hiddenTypes.delete(t); else state.hiddenTypes.add(t);
    onFiltersChanged();
  }, t === 'unknown' ? 'grey' : colorKeyOfType(t))));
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
  list.replaceChildren(...(empty ? [el('li', { cls: 'mc-root-none', text: 'No code folder yet.' })]
    : roots.map((r) => el('li', {}, el('span', { text: r }),
      el('button', { cls: 'mc-btn', text: 'Remove', attrs: { type: 'button', 'aria-label': `Remove ${r}` }, on: { click: () => saveRoots(roots.filter((x) => x !== r)) } })))));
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
    $('mapHintText').textContent = EMPTY_HINT;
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
    ...(notices ?? []).map((n) => el('div', { text: n })));
}
async function saveRoots(roots) {
  try {
    const r = await invoke('set_code_roots', { roots });
    appSettings = { ...appSettings, codeRoots: r.roots };
    showRootNotes(r.notices);
  } catch (e) { showRootNotes([], String(e?.message ?? e)); return false; }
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
  sel.replaceChildren(el('option', { text: 'None', attrs: { value: 'none' } }),
    ...builtinMascots.map((n) => el('option', { text: n, attrs: { value: `builtin:${n}` } })),
    el('option', { text: 'Custom file…', attrs: { value: 'custom' } }));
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
    err.textContent = String(e?.message ?? e); err.hidden = false;
    renderMascotChoice();   // the stored mascot stays selected
  }
}
// ------------------------------------------------------------------ settings: overview style (Neural / Circuit / Helix / Swarm)
const STYLES = ['neural', 'circuit', 'helix', 'swarm'];
const STYLE_BTN = { neural: 'btnNeural', circuit: 'btnCircuit', helix: 'btnHelix', swarm: 'btnSwarm' };
const STYLE_HINT = { neural: 'hint.text', circuit: 'hint.textCircuit', helix: 'hint.textHelix', swarm: 'hint.textSwarm' };
const visualStyle = () => (STYLES.includes(appSettings?.visualStyle) ? appSettings.visualStyle : 'neural');
async function saveStyle(style) {
  try {
    const s = await invoke('set_visual_style', { style });
    appSettings = { ...appSettings, visualStyle: s?.visualStyle ?? style };
  } catch (e) { toast(`Cannot change the brain style: ${e?.message ?? e}`, true); }
  syncStyle();
}
function syncStyle() {
  const cur = visualStyle();
  $('styleSelect').value = cur;
  for (const [id, on] of STYLES.map((s) => [STYLE_BTN[s], s === cur])) {
    $(id).classList.toggle('is-on', on);
    $(id).setAttribute('aria-pressed', String(on));
  }
  ov?.setStyle(visualStyle());   // no-op when unchanged
  if (!$('mapHint').hidden) renderHint();
}
// ------------------------------------------------------------------ settings: context limit (Auto / 200k / 1M)
const CTX_LIMITS = ['auto', '200k', '1m'];
const ctxLimit = () => (CTX_LIMITS.includes(appSettings?.contextLimit) ? appSettings.contextLimit : 'auto');
async function saveCtxLimit(limit) {
  try {
    const s = await invoke('set_context_limit', { limit });
    appSettings = { ...appSettings, contextLimit: s?.contextLimit ?? limit };
  } catch (e) { toast(`Cannot change the context limit: ${e?.message ?? e}`, true); }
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
    toast(`Search failed: ${e}`, true);
  }
  renderResults();
  applyInspector();
}

// ------------------------------------------------------------------ memory inspector
/** Health report received: panel, card problems and brain tints. */
function onHealth(h) {
  healthNow = h;
  healthPanel?.update(h);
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

function toggleRecall() {
  recallMode = !recallMode;
  $('recallToggle').setAttribute('aria-pressed', String(recallMode));
  $('recallToggle').classList.toggle('is-on', recallMode);
  $('search').placeholder = recallMode ? 'What would Claude recall for this question?' : 'Search memories: name, description, content';
  recalled = null;
  state.query = $('search').value.trim();
  runSearch();
}

function fillProblems(id) {
  const host = document.getElementById('cardProblems');
  if (!host || state.selected !== id) return;
  host.replaceChildren(problemsBody(problemsFor(healthNow, id), (x) => state.byId.get(x) ? nodeLabel(state.byId.get(x)) : stem(x), selectAndFly));
}

async function fillHistory(id) {
  const host = document.getElementById('cardHistory');
  if (!host) return;
  try {
    const h = await invoke('memory_history', { path: id });
    if (state.selected !== id || !document.getElementById('cardHistory')) return;
    host.replaceChildren(historyBody(h, Date.now()));
  } catch (e) {
    host.replaceChildren(el('p', { cls: 'mc-muted', text: `History unavailable: ${e}` }));
  }
}
function renderResults() {
  const box = $('results');
  if (!state.hits) { box.hidden = true; box.replaceChildren(); return; }
  const found = state.graph.nodes.filter((n) => !n.ghost && state.hits.has(norm(n.id)));
  const shown = found.filter(isVisible);
  const hidden = found.length - shown.length;
  const head = el('div', { cls: 'mc-results-head',
    text: `${shown.length} result${shown.length > 1 ? 's' : ''}` + (hidden ? ` (${hidden} hidden by filters)` : '') });
  const extra = [];
  if (recallMode && recalled) {
    if (recalled.empty) extra.push(el('p', { cls: 'mc-empty', text: 'Nothing matches: Claude would not recall anything here. A memory may be missing.' }));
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
  const slug = state.byId.get(id)?.project;
  if (engine && state.project === slug) engine.flyTo(id);
  else if (slug) enterGalaxy(slug, () => { if (state.selected === id) { engine?.highlight(id); engine?.flyTo(id); } }).catch(swapFailed);
  return p;
}

// ------------------------------------------------------------------ column tabs
// Three tabs (Activity, Memory, Code); the card, health, face styles and settings are sub-pages with a
// "Back" bar that returns to the tab they were opened from.
const TABS = { activity: 'paneActivity', memory: 'paneMemory', code: 'paneCode' };
const SUBPAGES = { card: ['paneCard', 'pane.card'], health: ['paneHealth', 'pane.health'], tools: ['paneTools', 'pane.tools'], faces: ['paneFaces', 'pane.faces'], settings: ['paneSettings', 'pane.settings'] };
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
  if (name === 'health' && healthPanel) {   // recomputed on open
    invoke('get_health').then(onHealth).catch(() => {});
    invoke('claude_md_check').then((r) => rulesPanel?.update(r)).catch(() => {});
  }
}
let toolsPanel = null;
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
    $('card').replaceChildren(el('p', { cls: 'mc-empty', text: `Memory unreadable: ${e}` }));
  }
}
let cardTimer = 0;
function refreshCardSoon() { clearTimeout(cardTimer); cardTimer = setTimeout(() => select(state.selected), 200); }

function renderEmptyCard() {
  $('card').replaceChildren(el('p', { cls: 'mc-empty', text: 'Click a memory on the map, a search result or a line of the activity feed to show its card.' }));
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
  if (!ids.length) return el('p', { cls: 'mc-muted', text: 'none' });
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
    if (id) selectAndFly(id); else toast(`Link "${a.dataset.target}": no matching memory.`, true);
  });
  const sessions = m.sessions.length
    ? el('div', { cls: 'mc-sessions' }, ...m.sessions.map((s) => el('code', { text: shortSession(s), title: s })))
    : el('p', { cls: 'mc-muted', text: 'none' });

  $('card').replaceChildren(
    cardHeader(n, `${TYPE_LABEL[n.mtype] ?? n.mtype} · ${projectLabel(n.project)}${n.isIndex ? ' · index' : ''}`),
    n.description ? el('p', { cls: 'mc-desc', text: n.description }) : null,
    section('Frontmatter', fields([
      ['name', n.name], ['description', n.description], ['type', n.mtype],
      ['modified', m.modified], ['originSessionId', m.originSession],
    ])),
    section('Usage', fields([
      ['Recalls', m.recalls], ['Writes', m.writes],
      ['Last recall', fmtDate(m.lastRecall)], ['Last write', fmtDate(m.lastWrite)],
      ['Last activity', fmtDate(n.lastActivity)], ['Modified (frontmatter)', fmtDate(m.modified)],
    ])),
    section('Usage history', el('div', { attrs: { id: 'cardHistory' } }, el('p', { cls: 'mc-muted', text: 'Loading…' }))),
    section('Problems', el('div', { attrs: { id: 'cardProblems' } })),
    section(`Sessions (${m.sessions.length})`, sessions),
    section(`Outgoing links (${m.linksOut.length})`, linkList(m.linksOut)),
    section(`Incoming links (${m.linksIn.length})`, linkList(m.linksIn)),
    section('Content', body),
    el('div', { cls: 'mc-card-actions' },
      el('code', { cls: 'mc-path', text: n.id, title: n.id }),
      el('button', { cls: 'mc-btn is-accent', text: 'Open in editor', attrs: { type: 'button' }, on: { click: () => openInEditor(n.id) } })),
  );
  fillProblems(n.id);
  fillHistory(n.id);
}

function renderGhostCard(n) {
  const linksIn = state.graph.edges.filter((e) => e.to === n.id).map((e) => e.from);
  const ambiguous = n.ghost === 'ambiguous';
  $('card').replaceChildren(
    cardHeader(n, `${ambiguous ? 'ambiguous link' : 'link not found'} · ${projectLabel(n.project)}`),
    el('p', { cls: 'mc-desc', text: ambiguous
      ? `Several memories are named "${n.name}": the link [[${n.name}]] does not point to any one of them.`
      : `No memory is named "${n.name}".` }),
    ambiguous ? section(`Candidates (${n.candidates?.length ?? 0})`, linkList(n.candidates ?? [])) : null,
    section(`Incoming links (${linksIn.length})`, linkList(linksIn)),
  );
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
  try { await invoke('open_in_editor', { path }); } catch (e) { toast(String(e), true); }
}

// ------------------------------------------------------------------ live events
/** `mem://event`: state (satellites, feed) right away; the scene may wait for the end of a swap. */
function onEvent(e) {
  const id = e.path ? state.byNorm.get(norm(e.path)) ?? null : null;
  const sk = sessionKey(e.session);
  let satChanged = false;
  if (sk && e.kind !== 'session_end' && !state.sessions.has(sk)) { state.sessions.add(sk); satChanged = true; }
  else if (e.kind === 'session_end' && sk && state.sessions.delete(sk)) satChanged = true;
  toScene({ type: 'mem', e, id, satChanged });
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
const faceCtx = new Map();       // session id -> last mem://context reading
let sessionCard = null;
/** Wait timers, context warnings and the open card follow the sessions and the clock. */
function refreshControl() {
  const now = Date.now();
  facesBoard?.update({ badges: badges(liveSessions, faceCtx, now, lastToolsDto?.issues?.sessions) });
  sessionCard?.update({ sessions: liveSessions, ctx: faceCtx }, now);
}
/** Who did a feed line, once several sessions are live: { name, agent, label } or null. */
function whoOf(sid) {
  const name = liveSessions.length > 1 ? sessionBar?.nameOf(sid) : null;
  return name ? { name, agent: agentOf(sid), label: agentLabel(sid) } : null;
}
function onFaces(sessions) {
  const names = displayNames(liveSessions);
  for (const s of departed(liveSessions, sessions)) { showRecap(s.id, names.get(s.id)); faceCtx.delete(s.id); }
  notifyWaiting(facesSeen ? liveSessions : null, sessions, appSettings);
  facesSeen = true;
  liveSessions = sessions;
  refreshControl();
  facesView?.update({ sessions });
  facesBoard?.update({ sessions });
  sessionBar?.update({ sessions });
  toolsPanel?.refresh();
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

/** "Brain" / "Faces" toolbar switch: the map is replaced by the Faces board (engine destroyed) and back. */
function setBoard(on) {
  if (boardOn === !!on) return;
  boardOn = !!on;
  cancelSwap();
  $('mapSection').classList.toggle('is-board', boardOn);
  $('facesBoard').hidden = !boardOn;
  $('btnBrain').classList.toggle('is-on', !boardOn);
  $('btnBrain').setAttribute('aria-pressed', String(!boardOn));
  $('btnFaces').classList.toggle('is-on', boardOn);
  $('btnFaces').setAttribute('aria-pressed', String(boardOn));
  if (boardOn) { unmount(); facesBoard.show(!windowHidden); }
  else { facesBoard.show(false); if (!asleep) mountOverview(); }
}

// ------------------------------------------------------------------ Zen: only the visual
function setZen(on) {
  zen = !!on;
  document.body.classList.toggle('is-zen', zen);
  $('btnZen').setAttribute('aria-pressed', String(zen));
  $('btnZenExit').hidden = !zen;   // not only invisible: gone from the tab order and the accessibility tree
  $('sidePanel').inert = zen || !sideOpen();
  sessionBar?.show(!zen && !windowHidden);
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
function applyLook() {
  document.documentElement.lang = lang;
  document.documentElement.dataset.theme = normTheme(store.get(THEME_KEY));
  applyStrings(document, t);
  $('langSelect').value = lang;
  $('themeSelect').value = normTheme(store.get(THEME_KEY));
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
  sessionBar?.refresh();
  if (!$('recap').hidden) hideRecap();
}
function setTheme(v) { store.set(THEME_KEY, normTheme(v)); applyLook(); }

/** Esc: leaves Zen, closes the menu, then the selection (and framing), only then back up to the overview. */
function onEscape() {
  if (zen) { setZen(false); return; }
  if (!$('mainMenu').hidden) { closeMenu(); $('btnMenu').focus(); return; }
  if (boardOn) return;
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
  $('btnBrain').addEventListener('click', () => setBoard(false));
  $('btnFaces').addEventListener('click', () => setBoard(true));
  $('btnZen').addEventListener('click', () => setZen(!zen));
  $('btnZenExit').addEventListener('click', () => setZen(false));
  $('btnMenu').addEventListener('click', (e) => { e.stopPropagation(); if ($('mainMenu').hidden) openMenu(); else closeMenu(); });
  $('mainMenu').addEventListener('click', (e) => { if (e.target.closest('button')) setTimeout(closeMenu, 0); });
  document.addEventListener('pointerdown', (e) => { if (!e.target.closest('.mc-menuwrap')) closeMenu(); });
  $('menuSettings').addEventListener('click', () => showTab('settings'));
  $('menuFaces').addEventListener('click', () => showTab('faces'));
  $('menuTools').addEventListener('click', () => showTab('tools'));
  $('menuHealth').addEventListener('click', () => showTab('health'));
  for (const s of STYLES) $(STYLE_BTN[s]).addEventListener('click', () => { if (visualStyle() !== s) saveStyle(s); });
  // the menu item cycles through the styles
  $('menuStyle').addEventListener('click', () => saveStyle(STYLES[(STYLES.indexOf(visualStyle()) + 1) % STYLES.length]));
  $('styleSelect').addEventListener('change', () => saveStyle($('styleSelect').value));
  $('ctxLimitSelect').addEventListener('change', () => saveCtxLimit($('ctxLimitSelect').value));
  $('healthLine').addEventListener('click', () => showTab('health'));
  $('btnBack').addEventListener('click', () => showTab(currentTab));
  $('btnHintOk').addEventListener('click', dismissHint);
  $('recapClose').addEventListener('click', hideRecap);
  $('langSelect').addEventListener('change', () => setLang($('langSelect').value));
  $('themeSelect').addEventListener('change', () => setTheme($('themeSelect').value));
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
  sessionBar = createSessionBar($('sessionChips'), { t: (k, v) => t(k, v), onPick: () => setBoard(true) });   // t changes with the language
  applyLook();
  setInterval(() => setMood(null), 1000);   // back to "Resting" after a quiet moment
  $('rootForm').addEventListener('submit', (e) => { e.preventDefault(); addRoot(); });
  $('mascotSelect').addEventListener('change', () => applyMascot($('mascotSelect').value));
  $('mascotForm').addEventListener('submit', (e) => { e.preventDefault(); applyMascot('custom'); });
  $('btnEmptyAdd').addEventListener('click', () => { showTab('settings'); if (!sideOpen()) setSide(true); $('rootInput').focus(); });
  $('btnShowAll').addEventListener('click', () => { state.hiddenTypes.clear(); state.hiddenProjects.clear(); onFiltersChanged(); });
  facesView = createFacesView($('paneFaces'), {
    setFace: (folder, face) => invoke('set_face', { folder, face }).catch((e) => toast(`Cannot set the face: ${e?.message ?? e}`, true)),
    clearFace: (folder) => invoke('set_face', { folder, face: null }).catch((e) => toast(`Cannot reset the face: ${e?.message ?? e}`, true)),
    setDefaultFace: (face) => invoke('set_default_face', { face }).catch((e) => toast(`Cannot set the default face: ${e?.message ?? e}`, true)),
  });
  facesBoard = createFacesBoard($('facesBoard'), {
    moveTile: (folder, pos) => invoke('set_face_tile', { folder, pos }).catch((e) => toast(`Cannot save the face position: ${e?.message ?? e}`, true)),
    clearTiles: () => invoke('clear_face_tiles').catch((e) => toast(`Cannot arrange the faces: ${e?.message ?? e}`, true)),
    pick: (id) => sessionCard.show(id),
  });
  sessionCard = createCard(document.body, { openFolder: (id) => invoke('open_session_folder', { id }), copy: copyText });
  setInterval(() => { if (liveSessions.some((s) => s.state === 'wait') || sessionCard.isOpen) refreshControl(); }, 1000);   // wait timers
  $('notifyWaitBox').addEventListener('change', async () => {
    const on = $('notifyWaitBox').checked;
    if (on && (await ensureNotifyPermission()) !== 'granted') {
      $('notifyWaitBox').checked = false;
      toast('Notifications are blocked for this window', true);
      return;
    }
    try { appSettings = { ...appSettings, ...(await invoke('set_notify_on_wait', { on })) }; }
    catch (e) { $('notifyWaitBox').checked = !on; toast(`Cannot save the notification setting: ${e?.message ?? e}`, true); }
  });
  toolsPanel = createToolsPanel($('tools'), {
    invoke, t: (k, v) => t(k, v), toast,
    openFinding: (path, line) => invoke('open_finding', { path, line }).catch((e) => toast(`Cannot open the file: ${e?.message ?? e}`, true)),
    sessions: () => { const names = displayNames(liveSessions); return liveSessions.map((s) => ({ id: s.id, name: withAgent(s.id, names.get(s.id) || rawId(s.id).slice(-8)) })); },
    folders: () => (appSettings?.codeRoots ?? []).map((p) => ({ path: p, name: String(p).split(/[\\/]/).filter(Boolean).pop() || p })),
  });
  healthPanel = createHealthPanel($('health'), { onOpen: selectAndFly, toast, setBadge: setHealthBadge });
  rulesPanel = createRulesPanel($('rules'), { openFile: openInEditor, toast });
  $('recallToggle').addEventListener('click', toggleRecall);
  renderEmptyCard();

  await listen('mem://settings', async () => {
    await loadAppSettings();
    mascot = await invoke('get_mascot').catch(() => null);
    ov?.setMascot(mascot); engine?.setMascot(mascot);
  });
  await listen('mem://faces', (f) => onFaces(f?.sessions ?? []));
  await listen('mem://graph', applyGraph);
  await listen('mem://health', onHealth);
  await listen('mem://tools', onTools);
  await listen('mem://tool-progress', (p) => toolsPanel?.setProgress(p?.runs));
  await listen('mem://event', onEvent);
  await listen('mem://code', onCode);
  await listen('mem://context', (c) => { if (c?.session) faceCtx.set(c.session, c); ov?.contextReading(c); refreshControl(); });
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
  mountOverview();
  queue.release(playItem);
  if (window.mockTauri) window.mockTauri.app = { state, get ov() { return ov; }, get engine() { return engine; }, openProject, selectAndFly, showTab };   // dev pages only
  invoke('get_health').then(onHealth).catch((e) => toast(`Health unavailable: ${e}`, true));
  onTools(await invoke('get_tools').catch(() => null));
  setBrain(await invoke('brain_online'));   // mem://brain is only emitted on change
  await refreshHooks();
}

start().catch((e) => toast(`Incomplete startup: ${e?.message ?? e}`, true));
