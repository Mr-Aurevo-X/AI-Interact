// The graphics driver can restart (crash, update, sleep): the canvas then loses its WebGL context. The engines free
// their static arrays once uploaded (engine/body.js releaseAfterUpload), so three.js cannot refill the new context:
// the whole view is built again on a fresh canvas instead.

/** Without a "restored" event, the first attempt is made after this delay. */
export const RESTORE_WAIT_MS = 5000;
/** Delays between failed attempts; the last one repeats, so the view comes back however long the driver takes. */
export const RETRY_MS = [2000, 5000, 15000, 60000];

/**
 * Calls `rebuild()` once the context lost by `canvas` can be had again. `isLive()`: false once the canvas is no longer
 * the one on screen (view changed, window asleep, engine destroyed on purpose): nothing is rebuilt then.
 * `rebuild` (may be async) returns false or throws when it could not build: another attempt follows, `onFail(error)` is
 * told once. From the second attempt on, `rebuild` itself checks that a view is still wanted (its canvas changed).
 */
export function watchContext(canvas, { isLive, rebuild, onFail = () => {}, setTimer = setTimeout, clearTimer = clearTimeout }) {
  let timer = 0, tries = 0, done = false, lost = false;
  const later = (ms) => { clearTimer(timer); timer = setTimer(attempt, ms); };
  async function attempt() {
    if (done) return;
    if (tries === 0 && !isLive()) { done = true; return; }
    let error = null;
    try { if (await rebuild() !== false) { done = true; return; } } catch (e) { error = e; }
    if (error && tries === 0) onFail(error);
    later(RETRY_MS[Math.min(tries++, RETRY_MS.length - 1)]);
  }
  canvas.addEventListener('webglcontextlost', (e) => {
    if (done || lost || !isLive()) return;
    lost = true; e.preventDefault?.();       // asks the browser for a "restored" event
    later(RESTORE_WAIT_MS);
  });
  canvas.addEventListener('webglcontextrestored', () => {
    if (lost && !done && tries === 0) { clearTimer(timer); attempt(); }   // at once: the old engine must not draw a frame
  });
}
