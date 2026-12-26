// Projects as groups of memories, for the physics styles (no three.js or DOM), tested by tests/js/cosmos-layout.test.mjs:
// one group per project folder (the temporary session folders of the desktop app are merged into one), and when its
// name is shown.
export const SCRATCH_LABEL = 'Sessions without folder';

/** Slug of a temporary session folder of the Claude desktop app (…\scratch-workspaces\…). */
export const isScratchSlug = (slug) => /scratch-workspaces/i.test(String(slug ?? ''));

/**
 * projects: [{ slug, label, count }] in spine order. Returns
 *   groups: [{ key, label, scratch, members: [project index], count, primary }]   (first-appearance order)
 *   of:     [{ group, sub, subs }] per project (sub = rank inside a merged constellation)
 */
export function constellationGroups(projects) {
  const groups = [], of = [], byKey = new Map();
  (projects || []).forEach((p, i) => {
    const scratch = isScratchSlug(p.slug), key = scratch ? '~scratch' : String(p.slug);
    let g = byKey.get(key);
    if (!g) { g = { key, label: scratch ? SCRATCH_LABEL : String(p.label ?? p.slug), scratch, members: [], count: 0, primary: i }; byKey.set(key, g); groups.push(g); }
    g.members.push(i);
    const c = Math.max(0, Number(p.count) || 0);
    if (c > (Number(projects[g.primary].count) || 0)) g.primary = i;
    g.count += c;
  });
  const gi = new Map(groups.map((g, k) => [g, k]));
  (projects || []).forEach((p, i) => {
    const g = byKey.get(isScratchSlug(p.slug) ? '~scratch' : String(p.slug));
    of[i] = { group: gi.get(g), sub: g.members.indexOf(i), subs: g.members.length };
  });
  return { groups, of };
}

/** A project label is "close" when the camera is this near to it, or nearer than this share of its distance to the
 *  brain (zoomed onto the project, the brain behind it). */
export const NEAR_NAME = 230, NEAR_NAME_K = 0.55;
/** Whether a project is named at all: projects with memories always are; one without memories
 *  only on hover, while it is worked on, or when the camera is close to it (it stays a quiet shape otherwise). */
export function nameShown({ empty, hovered = false, worked = false, d = Infinity, dCentre = Infinity }) {
  return !empty || hovered || worked || d < NEAR_NAME || d < dCentre * NEAR_NAME_K;
}

/** Index of a star in a (possibly merged) constellation: member `sub` of `subs`, its memory slot `slot`. */
export const starIndex = (slot, sub = 0, subs = 1) => (slot | 0) * Math.max(1, subs | 0) + (sub | 0);
