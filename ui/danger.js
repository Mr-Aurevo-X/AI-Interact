// "Careful!": what a session did that deserves a look, in words. The alerts come from memcore-core `danger.rs` (kind, time,
// count and file names only). It only tells: nothing is blocked. Never more than is known: a command deletes, not what.
// dangerModel / dangerAsk / newDangers are pure (tested); the rest is the DOM and notification part.
// All dynamic text goes through textContent.
import { createT } from './i18n.js';
import { waitLabel } from './faces/control.js';
import { displayNames, withAgent } from './faces/agent.js';

const EN = createT('en');
const KINDS = ['wideDelete', 'delete', 'push', 'outside', 'aiSettings'];
const FILES = ['outside', 'aiSettings'];   // told with file names
const STATES = ['pending', 'done', 'failed', 'unknown'];
const BOXES = { wideDelete: 'dangerWideDeleteBox', delete: 'dangerDeleteBox', push: 'dangerPushBox', outside: 'dangerOutsideBox', aiSettings: 'dangerAiSettingsBox' };

const alertsOf = (session) => (session?.danger ?? []).filter((a) => KINDS.includes(a.kind));

function what(a, t) {
  const n = a.count ?? 0;
  if (!FILES.includes(a.kind)) return t(`danger.what.${a.kind}`, { n });
  const names = a.files ?? [];
  return t(`danger.what.${a.kind}`, { n, x: names.join(', ') + (n > names.length ? t('danger.more', { n: n - names.length }) : '') });
}

function how(a, t) {
  if (FILES.includes(a.kind)) return t('danger.state.written');
  return t(`danger.state.${STATES.includes(a.state) ? a.state : 'unknown'}`);
}

/** Alerts of a session -> { items: [{ what, how, when }], upto, note } or null (nothing to say). */
export function dangerModel(session, now = Date.now(), t = EN) {
  const list = alertsOf(session);
  if (!list.length) return null;
  const items = list.map((a) => {
    const ago = waitLabel(a.atMs, now);
    return { kind: a.kind, what: what(a, t), how: how(a, t), when: ago ? t('danger.ago', { x: ago }) : '' };
  });
  return { items, upto: Math.max(...list.map((a) => a.upto ?? 0)) };
}

/** The message for the AI of that session, whichever it is. */
export function dangerAsk(session, t = EN) {
  const list = alertsOf(session);
  if (!list.length) return '';
  return [t('danger.ask.intro'), '', ...list.map((a) => `- ${what(a, t)} (${how(a, t)})`), '', t('danger.ask.do'), '', t('danger.ask.rule')].join('\n');
}

const identity = (s, a) => `${s.id}|${a.kind}|${a.turn}`;

/** Alerts that were not there before: [{ session, alert }], one per session. `prev` null = first snapshot: nothing is new. */
export function newDangers(prev, next) {
  if (!prev) return [];
  const was = new Set(prev.flatMap((s) => alertsOf(s).map((a) => identity(s, a))));
  const out = [];
  for (const session of next ?? []) {
    const alert = alertsOf(session).find((a) => !was.has(identity(session, a)));
    if (alert) out.push({ session, alert });
  }
  return out;
}

/** One desktop notification per session with something new, when the user has switched notifications on. */
export function notifyDanger(prev, next, settings, env = {}) {
  const t = env.t ?? EN;
  const Notif = env.Notification ?? (typeof Notification === 'undefined' ? null : Notification);
  const focused = env.focused ?? (typeof document !== 'undefined' && document.hasFocus());
  if (!(settings?.notifyOnWait || settings?.notifyOnContext) || !Notif || focused || Notif.permission !== 'granted') return 0;
  const list = newDangers(prev, next), names = displayNames(next ?? []);
  for (const { session, alert } of list) {
    try { new Notif(t('danger.notify', { x: withAgent(session.id, names.get(session.id)) }), { body: what(alert, t), tag: `ai-interact-danger-${session.id}`, silent: false }); } catch { /* refused: ignore */ }
  }
  return list.length;
}

const node = (tag, cls, text) => { const n = document.createElement(tag); if (cls) n.className = cls; if (text != null) n.textContent = text; return n; };

/** The mark on a face, under the other badges (`paintBadges` comes first), and the red ring around it. */
export function paintDanger(cell, session, t = EN) {
  const box = cell.querySelector(':scope > .ctl-badges');
  if (!box) return;
  let mark = box.querySelector(':scope > .dg-mark');
  if (!mark) { mark = node('span', 'dg-mark'); box.append(mark); }
  const on = alertsOf(session).length > 0;
  cell.classList.toggle('is-danger', on);
  mark.hidden = !on;
  mark.textContent = on ? t('danger.mark') : '';
}

/**
 * The block of the detail card, or null. api: { copy(text), seen(id, upto) } (promises), note(text) shows a line at the
 * bottom of the card. The card is redrawn every second: `data-act` lets it give the focus back.
 */
export function dangerBlock(session, api, note, t = EN, now = Date.now()) {
  const m = dangerModel(session, now, t);
  if (!m) return null;
  const root = node('section', 'dg');
  root.setAttribute('aria-label', t('danger.title'));
  const head = node('div', 'dg-head');
  const sign = node('span', 'dg-sign', '!'); sign.setAttribute('aria-hidden', 'true');
  head.append(sign, node('b', '', t('danger.title')));
  const list = node('ul', 'dg-list');
  for (const item of m.items) {
    const li = node('li');
    li.append(node('div', 'dg-what', item.what), node('div', 'dg-how', [item.how, item.when].filter(Boolean).join(' · ')));
    list.append(li);
  }
  const acts = node('div', 'ctl-actions');
  const button = (act, text, title, run) => {
    const b = node('button', 'mc-btn', text);
    b.type = 'button'; b.dataset.act = act; b.title = title;
    b.addEventListener('click', run);
    acts.append(b);
  };
  button('danger-ask', t('danger.askButton'), t('danger.askTitle'),
    () => api.copy(dangerAsk(session, t)).then(() => note(t('danger.asked')), () => note(t('card.cannotCopy'))));
  if (api.seen) {
    button('danger-seen', t('danger.seen'), t('danger.seenTitle'),
      () => api.seen(session.id, m.upto).catch((e) => note(t('danger.cannotSee', { x: e?.message ?? e }))));
  }
  root.append(head, list, node('p', 'dg-note', t('danger.note')), acts);
  return root;
}

/** The checkboxes of the Settings tab show what is saved. */
export function showDangerSettings(doc, settings) {
  for (const [kind, id] of Object.entries(BOXES)) {
    const box = doc.getElementById(id);
    if (box) box.checked = !!settings?.dangerAlerts?.[kind];
  }
}

/** api: { invoke, saved(settings), failed(error) }. */
export function wireDangerSettings(doc, { invoke, saved, failed }) {
  for (const [kind, id] of Object.entries(BOXES)) {
    const box = doc.getElementById(id);
    box?.addEventListener('change', () => {
      const on = box.checked;
      invoke('set_danger_alert', { kind, on }).then(saved, (e) => { box.checked = !on; failed(e); });
    });
  }
}
