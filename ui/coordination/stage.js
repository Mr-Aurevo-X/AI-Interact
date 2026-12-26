// Which "stage" fills the map area: the brain (WebGL), the flat map, the faces board or the Coordination view. Pure (no DOM), tested by
// tests/js/coordination-stage.test.mjs. full.js applies the plan; it keeps no other rule about stages.
export const STAGES = ['brain', 'flat', 'faces', 'coord'];

/** A stage that can be shown: unknown names fall back to the brain, Coordination is not offered in browser mode. */
export const validStage = (s, { browser = false } = {}) => (s === 'faces' || s === 'flat' || (s === 'coord' && !browser) ? s : 'brain');

/** What runs for a stage. Only the brain owns the WebGL engine; Coordination, Faces and the flat map are open only while the window is
 *  visible, Coordination also closes in Zen mode (the view tells the backend it stopped reading). */
export const stagePlan = (stage, { windowHidden = false, zen = false } = {}) => ({
  engine: stage === 'brain',
  flat: stage === 'flat' && !windowHidden,
  faces: stage === 'faces' && !windowHidden,
  coordOpen: stage === 'coord' && !windowHidden && !zen,
});

/** The right column is collapsed while Coordination is open, without saving that choice, and restored on leaving.
 *  `saved` is the column state to restore (null while Coordination is not open). Returns the new `saved` and the state to
 *  apply (`null` = leave as it is). */
export function sideFor(prev, next, { open, saved }) {
  if (next === 'coord' && prev !== 'coord') return { saved: open, apply: false };
  if (prev === 'coord' && next !== 'coord') return { saved: null, apply: saved };
  return { saved, apply: null };
}

/** Where a click on a live-session chip leads: inside Coordination it selects that agent, elsewhere it opens Faces. */
export const chipTarget = (stage) => (stage === 'coord' ? 'agent' : 'faces');

/** Esc, in the order of the app: Zen, then the menu, then the view's own dialog or detail; outside the brain the map
 *  has nothing of its own to close. */
export function escapeStep({ zen, menu, stage, viewHandled }) {
  if (zen) return 'zen';
  if (menu) return 'menu';
  if (stage === 'coord') return viewHandled ? 'view' : 'none';
  if (stage === 'faces') return 'none';
  if (stage === 'flat') return 'flat';
  return 'map';
}
