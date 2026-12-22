// Optional desktop notification when a session starts waiting for the user (setting notifyOnWait, off by default).
// Uses the webview's Notification API: nothing leaves the machine. `env` is injectable for tests.
import { newlyWaiting } from './control.js';
import { displayNames, withAgent } from './agent.js';
import { agentLabel } from '../session-key.js';

/** Fires one notification per session that just started waiting. Returns how many were shown. */
export function notifyWaiting(prev, next, settings, env = {}) {
  const Notif = env.Notification ?? (typeof Notification === 'undefined' ? null : Notification);
  const focused = env.focused ?? (typeof document !== 'undefined' && document.hasFocus());
  if (!settings?.notifyOnWait || !Notif || focused || Notif.permission !== 'granted') return 0;
  const list = newlyWaiting(prev, next), names = displayNames(next);
  for (const s of list) {
    try { new Notif(`${withAgent(s.id, names.get(s.id))} is waiting for you`, { body: s.detail || `${agentLabel(s.id)} needs an answer or a permission.`, tag: `ai-interact-wait-${s.id}`, silent: false }); } catch { /* refused: ignore */ }
  }
  return list.length;
}

/** Asks for the permission once, when the user switches the setting on. Resolves to the final permission. */
export async function ensureNotifyPermission(env = {}) {
  const Notif = env.Notification ?? (typeof Notification === 'undefined' ? null : Notification);
  if (!Notif) return 'denied';
  if (Notif.permission === 'default') { try { return await Notif.requestPermission(); } catch { return 'denied'; } }
  return Notif.permission;
}
