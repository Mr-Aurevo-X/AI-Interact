// Optional desktop notification when a session starts waiting for the user (setting notifyOnWait, off by default).
// Uses the webview's Notification API: nothing leaves the machine. `env` is injectable for tests.
import { ctxWarning, detailText, newlyWaiting } from './control.js';
import { createT } from '../i18n.js';
import { displayNames, withAgent } from './agent.js';
import { agentLabel } from '../session-key.js';

/** Fires one notification per session that just started waiting. Returns how many were shown. */
export function notifyWaiting(prev, next, settings, env = {}) {
  const t = env.t ?? createT('en');
  const Notif = env.Notification ?? (typeof Notification === 'undefined' ? null : Notification);
  const focused = env.focused ?? (typeof document !== 'undefined' && document.hasFocus());
  if (!settings?.notifyOnWait || !Notif || focused || Notif.permission !== 'granted') return 0;
  const list = newlyWaiting(prev, next), names = displayNames(next);
  for (const s of list) {
    try { new Notif(t('notify.title', { x: withAgent(s.id, names.get(s.id)) }), { body: detailText(s.detail, t) || t('notify.body', { x: agentLabel(s.id) }), tag: `ai-interact-wait-${s.id}`, silent: false }); } catch { /* refused: ignore */ }
  }
  return list.length;
}

/**
 * Tells once when the context of a session gets nearly full, then once more when it is about to be compacted.
 * `seen` (Map session id -> last level) belongs to the caller: the first reading of a session is only noted, so that
 * opening a window does not repeat old news; falling back under the limit (compaction) starts over.
 */
export function notifyContext(seen, reading, sessions, settings, env = {}) {
  const id = reading?.session;
  if (!id) return false;
  const t = env.t ?? createT('en');
  const w = ctxWarning(reading, t), level = w ? (w.level === 'crit' ? 2 : 1) : 0, before = seen.get(id);
  seen.set(id, level);
  if (before === undefined || level <= before) return false;
  const Notif = env.Notification ?? (typeof Notification === 'undefined' ? null : Notification);
  const focused = env.focused ?? (typeof document !== 'undefined' && document.hasFocus());
  const s = (sessions ?? []).find((x) => x.id === id);
  if (!s || !settings?.notifyOnContext || !Notif || focused || Notif.permission !== 'granted') return false;
  try {
    new Notif(t('notify.ctxTitle', { x: withAgent(id, displayNames(sessions).get(id)), pct: w.pct }), { body: t(level === 2 ? 'notify.ctxCrit' : 'notify.ctxWarn'), tag: `ai-interact-ctx-${id}`, silent: false });
  } catch { return false; }
  return true;
}

/** The new alerts of the Coordination view (the backend sends only those the user asked for): one each, or one for all when there are many.
 *  The name of a private project never leaves the window. Every page may be told: the tag makes them one. */
export function notifyCoordination(list, env = {}) {
  const t = env.t ?? createT('en');
  const Notif = env.Notification ?? (typeof Notification === 'undefined' ? null : Notification);
  const focused = env.focused ?? (typeof document !== 'undefined' && document.hasFocus());
  if (!list?.length || !Notif || focused || Notif.permission !== 'granted') return 0;
  const line = (a) => t(`coord.a.n.${a.kind}${a.kind === 'clash' && !a.sure ? 'Near' : ''}`);
  const all = list.length > 3
    ? [{ title: t('coord.a.many', { n: list.length }), body: [...new Set(list.map(line))].slice(0, 4).join('\n'), tag: 'ai-interact-coord' }]
    : list.map((a) => ({ title: line(a), body: a.private ? t('coord.privateProject') : [a.project, a.mission, a.who.join(', ')].filter(Boolean).join(' · '), tag: `ai-interact-coord-${a.id}` }));
  let n = 0;
  for (const x of all) { try { new Notif(x.title, { body: x.body, tag: x.tag, silent: false }); n++; } catch { /* refused: ignore */ } }
  return n;
}

/** Asks for the permission once, when the user switches the setting on. Resolves to the final permission. */
export async function ensureNotifyPermission(env = {}) {
  const Notif = env.Notification ?? (typeof Notification === 'undefined' ? null : Notification);
  if (!Notif) return 'denied';
  if (Notif.permission === 'default') { try { return await Notif.requestPermission(); } catch { return 'denied'; } }
  return Notif.permission;
}
