// Compact mode (screen corner): the overview alone (code tree · mascot · spine), transparent
// background, fixed framing, 4 s event label. Projects in `hiddenProjects` (settings) lose their
// vertebra: their events only make the mascot jump. Dragging moves the window; double-click: full mode.
// All text goes through textContent.
import { createOverview } from './engine/overview.js';
import { pauseWhenHidden } from './frugal.js';
import { watchContext } from './gl-recovery.js';
import { overviewGraph, createReplayQueue } from './scene-data.js';
import { cornerModel, renderCorner } from './faces/corner.js';
import { badges } from './faces/control.js';
import { createCard, copyText } from './faces/card.js';
import { createHandover } from './handover.js';
import { normNames, EFFECTS_KEY, isReduced, markEffects } from './settings-view.js';
import { createMyRules } from './rules-panel.js';
import { notifyWaiting, notifyContext, notifyCoordination } from './faces/notify.js';
import { notifyDanger } from './danger.js';
import { createT, labelWords, LANG_KEY } from './i18n.js';

const T = window.__TAURI__;
const invoke = (cmd, args) => T.core.invoke(cmd, args);
const listen = (name, cb) => T.event.listen(name, (e) => cb(e.payload));
const $ = (id) => document.getElementById(id);
const norm = (p) => String(p ?? '').replace(/\\/g, '/').toLowerCase();
const PENDING_MS = 10000;
/** The language chosen in the full window (same storage); English without one. */
const readT = () => { try { return createT(localStorage.getItem(LANG_KEY)); } catch { return createT('en'); } };
let t = readT();

const state = {
  graph: { nodes: [], edges: [], projects: [], claudeMd: [], sessions: [], spine: [] },
  ringByNorm: new Map(),  // normalized CLAUDE.md path -> ring id
  hidden: new Set(),      // slugs hidden in compact mode
  pendingRings: [],       // CLAUDE.md files loaded before they are in the necklace
};
let ov = null;
let mode = null;                // 'faces' | 'brain'
let modeSeq = 0;                // invalidates a mode switch still awaiting data
let winHidden = false;          // window hidden or minimized
let settingsNow = {};
let faceList = [];
let faceSeen = false;           // the first snapshot never notifies
let toolIssues = null;          // mem://tools issues.sessions: session id -> findings
let lastTools = null;          // last mem://tools (the brain mode's map shows the scans)
const ctxSeen = new Map();       // session id -> context level already told
const ctxMap = new Map();        // session id -> last mem://context reading
let card = null;
const mounted = new Map();      // session id -> mounted face (Faces mode)
const queue = createReplayQueue();   // events received before the scene is ready

// ------------------------------------------------------------------ graph -> scene
/** setSpine on every graph: hidden projects removed (ranks computed Rust-side over all projects). */
function pushSpine() {
  if (!ov) return;
  ov.setSpine(overviewGraph(state.graph, { hidden: state.hidden }));
}

function applyGraph(g) {
  state.graph = g;
  state.ringByNorm = new Map(g.claudeMd.map((p) => [norm(p), p]));
  pushSpine();
  if (!$('projects').hidden) renderProjects();
  flushPending();
}

// ------------------------------------------------------------------ live events
/** The overview routes by itself: hidden project (vertebra absent) or unknown -> the mascot alone. */
function play(item) {
  if (!ov) return;
  if (item.type === 'code') { ov.codeActivity(item.c); return; }
  const e = item.e;
  if (!ov.memoryEvent(e) && e.kind === 'claude_md_load' && e.path) state.pendingRings.push({ path: norm(e.path), at: Date.now() });
}
const toScene = (item) => { if (mode === 'faces') return; if (!queue.offer(item)) play(item); };

/** A never-seen CLAUDE.md joins the necklace with the next graph: replay its glow. */
function flushPending() {
  const now = Date.now();
  state.pendingRings = state.pendingRings.filter((r) => {
    if (now - r.at > PENDING_MS) return false;
    const ring = state.ringByNorm.get(r.path);
    if (!ring) return true;
    ov?.memoryEvent({ kind: 'claude_md_load', path: ring });
    return false;
  });
}

// ------------------------------------------------------------------ hidden projects
function renderProjects() {
  const box = $('projects');
  const rows = state.graph.projects.map((p) => {
    const input = document.createElement('input');
    input.type = 'checkbox';
    input.checked = !state.hidden.has(p.slug);
    input.addEventListener('change', () => setHidden(p.slug, !input.checked, input));
    const label = document.createElement('label');
    label.title = p.slug;
    const name = document.createElement('span');
    name.textContent = p.label;
    const count = document.createElement('small');
    count.textContent = String(p.count);
    label.append(input, name, count);
    return label;
  });
  const title = document.createElement('h2');
  title.textContent = 'Projects shown';
  if (!rows.length) {
    const empty = document.createElement('p');
    empty.className = 'mc-cempty';
    empty.textContent = 'no projects';
    rows.push(empty);
  }
  box.replaceChildren(title, ...rows);
}

async function setHidden(slug, hide, input) {
  const before = new Set(state.hidden);
  if (hide) state.hidden.add(slug); else state.hidden.delete(slug);
  pushSpine();
  try {
    await invoke('set_hidden_projects', { slugs: [...state.hidden] });
  } catch (_) {
    state.hidden = before;                               // not saved: roll back
    input.checked = !state.hidden.has(slug);
    pushSpine();
  }
}

function toggleProjects(open = $('projects').hidden) {
  $('projects').hidden = !open;
  $('btnProjects').setAttribute('aria-expanded', String(open));
  document.body.classList.toggle('is-open', open);
  if (open) renderProjects();
}

// ------------------------------------------------------------------ window
const toFull = () => invoke('switch_mode', { mode: 'full' }).catch(() => {});

function bindWindow() {
  const win = T.window?.getCurrentWindow?.();
  // Dragging anywhere on the map moves the window; the 2nd press of a double-click toggles.
  $('btnCorner').addEventListener('click', () => invoke('set_corner_mode', { mode: mode === 'faces' ? 'brain' : 'faces' }).catch(() => {}));
  $('map').addEventListener('mousedown', (e) => {
    if (e.button !== 0) return;
    if (!$('projects').hidden) { toggleProjects(false); return; }
    if (e.detail >= 2) { toFull(); return; }
    const id = e.target.closest?.('.corner-cell')?.dataset.id;
    if (id) { pressFace(e, id, win); return; }
    win?.startDragging?.().catch(() => {});
  });
  $('map').addEventListener('dblclick', toFull);
  $('btnFull').addEventListener('click', toFull);
  $('btnProjects').addEventListener('click', () => toggleProjects());
  document.addEventListener('keydown', (e) => { if (e.key === 'Escape' && !$('projects').hidden) toggleProjects(false); });
}

/** A press on a face: a click opens its detail card, a drag (more than 4 px) moves the window. */
function pressFace(e, id, win) {
  const x0 = e.clientX, y0 = e.clientY;
  const off = () => { removeEventListener('mousemove', move); removeEventListener('mouseup', up); };
  const move = (ev) => {
    if (Math.hypot(ev.clientX - x0, ev.clientY - y0) <= 4) return;
    off(); win?.startDragging?.().catch(() => {});
  };
  const up = () => { off(); card.show(id); };
  addEventListener('mousemove', move); addEventListener('mouseup', up);
}

function setBrain(online) {
  $('brain').classList.toggle('is-off', !online);
  $('brain').title = online ? 'live feed on' : 'live feed off';
}

// ------------------------------------------------------------------ corner modes
function drawFaces() {
  if (mode !== 'faces') return;
  // A hidden window shows no face at all: nothing animates (canvas loop and CSS animations stop).
  const now = Date.now();
  renderCorner($('faces'), winHidden ? [] : cornerModel(faceList, settingsNow), mounted, { badges: badges(faceList, ctxMap, now, toolIssues, t), t });
  card?.update({ sessions: faceList, ctx: ctxMap }, now);
}

/** Window visibility (same contract as pauseWhenHidden's engine argument). */
const visibility = { setFps(m) { winHidden = m === 'paused'; ov?.setFps(m); drawFaces(); } };

const reducedEffects = () => { try { return isReduced(localStorage.getItem(EFFECTS_KEY)); } catch { return false; } };
function applyEffects() { markEffects(document.documentElement, reducedEffects()); ov?.setReduced(reducedEffects()); }

function dropBrain() {
  if (ov) { ov.destroy(); ov = null; }
  const fresh = document.createElement('canvas');   // a new canvas frees the old WebGL context
  fresh.id = 'gl';
  $('gl').replaceWith(fresh);
}
/** The graphics driver restarted: the brain is built again. */
async function rebuildBrain(lostCanvas) {
  if (mode !== 'brain' || (ov && $('gl') !== lostCanvas)) return true;   // faces shown, or already replaced
  dropBrain();
  await enterBrain(++modeSeq);
  return true;
}

function enterFaces() {
  if (ov) dropBrain();
  if (queue.held) queue.release(() => {});
  $('gl').hidden = true;
  $('faces').hidden = false;
  drawFaces();
}

async function enterBrain(seq) {
  state.treeEventSeen = false;   // a tree dropped while in Faces mode must not hide the get_tree below
  renderCorner($('faces'), [], mounted);
  $('faces').hidden = true;
  $('gl').hidden = false;
  queue.hold();
  const css = getComputedStyle(document.documentElement);
  const palette = {};
  for (const k of ['cyan', 'orange', 'green', 'violet', 'grey']) palette[k] = css.getPropertyValue('--' + k).trim();
  const mascot = await invoke('get_mascot').catch(() => null);   // an unreadable mascot: nothing drawn
  if (seq !== modeSeq) return;
  ov = createOverview($('gl'), { palette, transparent: true, mascot, style: settingsNow?.visualStyle, words: labelWords(t), reduced: reducedEffects() });
  const canvas = $('gl');
  watchContext(canvas, { isLive: () => $('gl') === canvas && !!ov, rebuild: () => rebuildBrain(canvas) });
  if (winHidden) ov.setFps('paused');
  const mine = ov;
  const tree = await invoke('get_tree').catch(() => null);   // empty until the first scan: mem://tree follows
  if (seq !== modeSeq || ov !== mine) return;
  if (tree && !state.treeEventSeen) ov.setTree(tree);
  applyGraph(await invoke('get_graph'));
  if (seq !== modeSeq || ov !== mine) return;
  const tools = lastTools ?? await invoke('get_tools').catch(() => null);
  if (seq !== modeSeq || ov !== mine) return;
  ov.setScans(tools);
  queue.release(play);
  if (window.mockTauri) window.mockTauri.app = { state, get ov() { return ov; } };   // dev pages only
}

async function setCornerMode(next) {
  const m = next === 'brain' ? 'brain' : 'faces';
  const was = mode;
  mode = m;
  $('btnCorner').textContent = m === 'faces' ? 'Brain' : 'Faces';
  $('map').dataset.mode = m;
  if (m === was) { if (m === 'faces') drawFaces(); return; }
  const seq = ++modeSeq;
  if (m === 'faces') enterFaces(); else await enterBrain(seq);
}

/** mem://settings: new hidden projects, faces, mode and overview style. */
async function applySettings() {
  settingsNow = await invoke('get_settings');
  state.hidden = new Set(settingsNow.hiddenProjects ?? []);
  pushSpine();
  if (mode === 'brain' && ov) { ov.setMascot(await invoke('get_mascot').catch(() => null)); ov.setStyle(settingsNow.visualStyle); }
  await setCornerMode(settingsNow.cornerMode);
  drawFaces();
}

// ------------------------------------------------------------------ startup
async function start() {
  const handover = createHandover(document.body, {
    load: (id) => invoke('get_handover', { id }), copy: copyText,
    namesHidden: () => { try { return normNames(localStorage.getItem('aiinteract.mapNames.v1')) !== 'all'; } catch { return false; } },
  }, { t: () => t });
  // Only the card line here: the rules are chosen in the full window.
  const myRules = createMyRules(document.createElement('div'), { invoke, t: (k, v) => t(k, v), lang: () => localStorage.getItem(LANG_KEY), copy: copyText, why: (e) => String(e?.message ?? e) });
  card = createCard(document.body, {
    handOver: (s) => handover.open(s),
    rulesLine: (s, note) => myRules.cardLine(s, note),
    openFolder: (id) => invoke('open_session_folder', { id }),
    copy: copyText,
    goTo: (id) => invoke('open_session', { id }),
    seen: (id, upto) => invoke('seen_danger', { id, upto }),
    tools: () => settingsNow?.tools,
    runTool: (toolId, folder) => invoke('run_tool', { toolId, scope: 'project', session: null, folder }),
  }, { t: () => t });
  applyEffects();
  window.addEventListener('storage', (e) => { if (e.key === EFFECTS_KEY) applyEffects(); if (e.key === LANG_KEY) { t = readT(); ov?.setWords(labelWords(t)); drawFaces(); } });
  setInterval(() => { if (faceList.some((s) => s.state === 'wait') || card.isOpen) drawFaces(); }, 1000);   // wait timers
  bindWindow();
  state.treeEventSeen = false;   // a mem://tree already received is newer than a get_tree still in flight
  await pauseWhenHidden(visibility);
  await listen('mem://settings', applySettings);
  await listen('mem://faces', (f) => {
    const prev = faceSeen ? faceList : null;
    faceList = f?.sessions ?? [];
    for (const id of ctxMap.keys()) if (!faceList.some((s) => s.id === id)) { ctxMap.delete(id); ctxSeen.delete(id); }
    notifyWaiting(prev, faceList, settingsNow, { t });
    notifyDanger(prev, faceList, settingsNow, { t });
    myRules.poke();
    drawFaces();
  });
  await listen('mem://coordination-news', (list) => notifyCoordination(list, { t }));
  await listen('mem://graph', applyGraph);
  await listen('mem://event', (e) => toScene({ type: 'mem', e }));
  await listen('mem://code', (c) => toScene({ type: 'code', c }));
  await listen('mem://tools', (d) => { toolIssues = d?.issues?.sessions ?? null; lastTools = d; ov?.setScans(d); drawFaces(); });
  await listen('mem://context', (c) => { if (c?.session) { ctxMap.set(c.session, c); notifyContext(ctxSeen, c, faceList, settingsNow, { t }); } ov?.contextReading(c); drawFaces(); });
  await listen('mem://tree', (t) => { if (ov) { state.treeEventSeen = true; ov.setTree(t); } });   // dropped in Faces mode: not "seen"
  await listen('mem://tree-diff', (d) => ov?.applyTreeDiff(d));
  await listen('mem://brain', setBrain);
  settingsNow = await invoke('get_settings');
  state.hidden = new Set(settingsNow.hiddenProjects ?? []);
  faceList = (await invoke('get_faces').catch(() => ({ sessions: [] }))).sessions ?? [];
  faceSeen = true;
  myRules.load();
  await setCornerMode(settingsNow.cornerMode);
  setBrain(await invoke('brain_online'));   // mem://brain is only emitted on change
}

start().catch((e) => console.error('AI-Interact (compact): incomplete startup', e));
