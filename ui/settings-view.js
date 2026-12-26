// Pure helpers for the Settings tab (code folders, mascot). No DOM here.

/** Roots to list; `empty` drives the empty-state hint on the map. */
export function rootsView(settings) {
  const roots = (Array.isArray(settings?.codeRoots) ? settings.codeRoots : [])
    .filter((r) => typeof r === 'string' && r.trim());
  return { roots, empty: roots.length === 0 };
}

/** Names written on the map: every one, projects without their folder groups, or none (hovering still tells). */
export const MAP_NAMES = ['all', 'projects', 'none'];
export const normNames = (v) => (MAP_NAMES.includes(v) ? v : 'all');

/** Reduced effects (fewer frames, a still scene at rest): this PC only, shared by the two windows through localStorage. */
export const EFFECTS_KEY = 'aiinteract.effects.v1';
export const isReduced = (v) => v === 'reduced';
/** Tells the style sheets and the pixel faces. */
export function markEffects(root, reduced) { if (reduced) root.dataset.effects = 'reduced'; else delete root.dataset.effects; }

/** A pasted path: trimmed, without the quotes Explorer's "Copy as path" adds. */
export function cleanPathInput(text) {
  let s = String(text ?? '').trim();
  if (s.length >= 2 && (s[0] === '"' || s[0] === "'") && s[s.length - 1] === s[0]) s = s.slice(1, -1).trim();
  return s;
}

/** Select state for the stored mascot value (`null`, `builtin:<name>` or a file path). */
export function mascotChoice(value, builtinNames) {
  if (!value) return { select: 'none', path: '' };
  const m = /^builtin:(.+)$/.exec(value);
  if (m && (builtinNames ?? []).includes(m[1])) return { select: value, path: '' };
  return { select: 'custom', path: value };
}

/** `set_mascot` argument for a select state: `null` = none, `undefined` = nothing to apply yet. */
export function mascotValueFor(select, pathText) {
  if (select === 'none') return null;
  if (select === 'custom') return cleanPathInput(pathText) || undefined;
  return select;
}
