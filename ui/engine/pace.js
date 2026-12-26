// How often a scene is drawn, and how much it moves. Pure logic, no DOM: both engines (overview.js, engine.js) ask it
// once per frame. Full effects: 60 fps at work, 15 at rest, always moving. Reduced effects: 30 fps at work, then the
// scene slows down over a few seconds and stands still: nothing is drawn until something happens.
export const FPS = { active: 60, idle: 15, reducedActive: 30 };
export const EASE_MS = 6000;      // reduced: from the first quiet frame to stillness (the last glows fade meanwhile)
export const SETTLE_MS = 1500;    // reduced: a change of content still plays its short animation on a still scene
export const HALO = 0.6;          // reduced: part of the halo that is kept

export function createPace(on = false) {
  let reduced = !!on, quietAt = null, settleUntil = -Infinity;
  return {
    get reduced() { return reduced; },
    get halo() { return reduced ? HALO : 1; },
    /** Returns true when the choice changed. */
    set(v) { if (!!v === reduced) return false; reduced = !!v; quietAt = null; return true; },
    /** The content changed (a file, a project, a hovered name): keep drawing for a short while. */
    touch(now) { settleUntil = now + SETTLE_MS; },
    /** `motion`: 1 = full speed, 0 = still. `still`: this frame is the last one until the next wake-up. */
    step(now, active) {
      if (active) { quietAt = null; return { fps: reduced ? FPS.reducedActive : FPS.active, motion: 1, still: false }; }
      if (!reduced) return { fps: FPS.idle, motion: 1, still: false };
      if (quietAt === null) quietAt = now;
      const k = Math.min(1, Math.max(0, (now - quietAt) / EASE_MS)), settling = now < settleUntil;
      return { fps: settling ? FPS.reducedActive : FPS.idle, motion: 1 - k * k, still: k >= 1 && !settling };
    },
  };
}
