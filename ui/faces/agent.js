// Which agent a session belongs to, as shown in the views: the name badge, and names that tell sessions apart.
import { normFolder } from './catalog.js';
import { agentLabel, agentOf, badgeColor, suffixes } from '../session-key.js';

/** Session id -> name to show. Sessions of one folder (or, without a folder, of one name) get ` · <end of id>`. */
export function displayNames(sessions) {
  const groups = new Map();
  for (const s of sessions ?? []) {
    const k = normFolder(s.folder) || `name:${s.name}`;
    if (!groups.has(k)) groups.set(k, []);
    groups.get(k).push(s);
  }
  const out = new Map();
  for (const list of groups.values()) {
    const ends = list.length > 1 ? suffixes(list.map((s) => s.id)) : null;
    for (const s of list) out.set(s.id, ends ? `${s.name} · ${ends.get(s.id)}` : s.name);
  }
  return out;
}

/** `Codex · webapp`: a session in plain text (notification, recap, list). */
export const withAgent = (id, name) => [agentLabel(id), name].filter(Boolean).join(' · ');

/** Fills an agent badge; hidden when there is no session. The name is always written: never color alone. */
export function paintAgent(el, id) {
  const a = agentOf(id);
  el.className = `agent-badge${a ? ` is-${a}` : ''}`;
  if (el.style) el.style.color = badgeColor(a);
  el.textContent = agentLabel(id);
  el.hidden = !a;
  return el;
}
