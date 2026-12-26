// Canvas 2D renderer for the pixel-art creatures.
export const GRID = 20;
const ERROR_PAL = ['#5e1f1b', '#a3352d', '#b8463a', '#d0624f', '#e88a70'];

/** Draw one frame of a creature in the given state at time tSeconds. Pure: only touches ctx. */
export function drawCreature(ctx, def, state, tSeconds) {
  const g = ctx, T = tSeconds, G = GRID;
  const px = (x, y, col, w = 1, h = 1) => { g.fillStyle = col; g.fillRect(x, y, w, h); };
  const pal = state === 'error' ? ERROR_PAL : def.pal;
  g.clearRect(0, 0, G, G);
  let dy = 0;
  if (def.float) dy = Math.round(Math.sin(T * 1.8) * 0.8);
  if (state === 'idle' || state === 'wait') dy += Math.round(Math.sin(T * 2.2) * 0.6);
  if (state === 'think') dy = Math.round(Math.sin(T * 5) * 0.6);
  if (state === 'run') dy = -Math.abs(Math.round(Math.sin(T * 9) * 1.4));
  if (state === 'done') dy = -Math.abs(Math.round(Math.sin(T * 4) * 1.6));
  if (state === 'sleep') dy = 1;
  const y0 = 5 + dy;
  const flick = state === 'error' && Math.floor(T * 7) % 3 === 0;
  if (state === 'wait') {
    const p = (T * 1.4) % 1; g.globalAlpha = 1 - p;
    g.strokeStyle = '#f7c38f'; g.lineWidth = 0.7; g.beginPath(); g.arc(10, 10 + dy, 8.5 + p * 1.5, 0, Math.PI * 2); g.stroke();
    g.globalAlpha = 1;
  }
  g.globalAlpha = flick ? 0.55 : 1;
  def.behind?.(px, y0, T, state, pal);
  const rows = def.rows, last = rows.length - 1;
  rows.forEach(([a, b], i) => {
    px(a - 1, y0 + i, pal[0]); px(b + 1, y0 + i, pal[0]);
    px(a, y0 + i, i >= 7 ? pal[1] : pal[2], b - a + 1);
  });
  px(rows[0][0], y0 - 1, pal[0], rows[0][1] - rows[0][0] + 1);
  if (def.wavy) {
    const ph = Math.floor(T * 4) % 4;
    for (let x = rows[last][0] - 1; x <= rows[last][1] + 1; x++) if ((x + ph) % 4 < 2) px(x, y0 + last + 1, pal[1]);
  } else px(rows[last][0], y0 + last + 1, pal[0], rows[last][1] - rows[last][0] + 1);
  px(rows[1][0] + 1, y0 + 1, pal[4], 2); px(rows[2][0] + 1, y0 + 2, pal[4]); px(rows[2][0] + 1, y0 + 3, pal[3]);
  if (def.feet) {
    const step = state === 'run' ? Math.floor(T * 9) % 2 : 0;
    px(6, y0 + last + 2 - step, pal[0], 2); px(12, y0 + last + 2 - (state === 'run' ? 1 - step : 0), pal[0], 2);
  }
  def.extras?.(px, y0, T, state, pal);
  g.globalAlpha = 1;
  // eyes
  const E = '#2a1d16';
  let ex = 0, ey = 0;
  if (state === 'think') { ex = 1; ey = -1; }
  if (state === 'read') { ex = 1 + Math.round(Math.sin(T * 4.5) * 0.8); ey = 1; }
  if (state === 'write') { ex = 1; ey = 1; }
  const blink = (T % 4.2) > 4.05;
  const L = 7 + ex, R = 12 + ex, Y = y0 + 3 + ey;
  if (state === 'sleep') { px(L - 1, Y + 1, E, 2); px(R - 1, Y + 1, E, 2); }
  else if (state === 'done') { for (const X of [L, R]) { px(X - 2, Y + 1, E); px(X - 1, Y, E, 1); px(X, Y + 1, E); } }
  else if (state === 'error') { for (const X of [L, R]) { px(X - 1, Y, E); px(X, Y + 1, E); px(X, Y, E); px(X - 1, Y + 1, E); } }
  else if (blink) { px(L - 1, Y + 1, E, 2); px(R - 1, Y + 1, E, 2); }
  else {
    const h = state === 'write' ? 1 : state === 'wait' ? 3 : 2, oy = state === 'write' ? 1 : 0;
    px(L - 1, Y + oy, E, 2, h); px(R - 1, Y + oy, E, 2, h);
    if (state !== 'write') { px(L - 1, Y, '#fff4e8'); px(R - 1, Y, '#fff4e8'); }
  }
  // mouth
  if (def.mouth) def.mouth(px, Y, state, E, pal);
  if (state === 'done') px(9, Y + 3, E, 2);
  if (state === 'error') px(8, Y + 4, E, 4);
  if (state === 'wait') px(9, Y + 4, E, 2, 2);
  // state props
  if (state === 'think') { for (let i = 0; i < 3; i++) if (Math.floor(T * 3) % 4 > i) px(14 + i * 2, y0 - 4, '#fff0c8'); }
  if (state === 'wait' && Math.floor(T * 2.5) % 2 === 0) { px(17, y0 - 4, '#f7c38f', 1, 3); px(17, y0, '#f7c38f'); }
  if (state === 'write') { px(16, y0 + 7, '#f8cf88'); px(17, y0 + 6, '#f8cf88'); px(18, y0 + 5, '#2a1d16'); }
  if (state === 'read') {                                       // open book held on the right
    px(15, y0 + 6, '#5a3b2a', 5, 4); px(16, y0 + 6, '#fff4e8', 3, 3); px(17, y0 + 6, '#d9c6b4', 1, 3);
  }
  if (state === 'run') { const k = Math.floor(T * 9) % 3; px(0, y0 + 4 + k, pal[3]); px(19, y0 + 6 - k, pal[3]); }
  if (state === 'done') { const k = Math.floor(T * 3) % 2; px(k ? 1 : 18, y0 - 1, '#fff1cf'); px(k ? 18 : 1, y0 + 3, '#fff1cf'); }
  if (state === 'sleep') {
    g.globalCompositeOperation = 'source-atop'; px(0, 0, 'rgba(16,13,12,.55)', G, G); g.globalCompositeOperation = 'source-over';
    const k = (T * 0.8) % 1; g.globalAlpha = 1 - k;
    const zy = Math.round(y0 - 2 - k * 4); px(15, zy, '#b9a6c9', 2); px(16, zy + 1, '#b9a6c9'); px(15, zy + 2, '#b9a6c9', 2);
    g.globalAlpha = 1;
  }
}

// One shared animation loop for every mounted pixel face; it stops when none is left.
const live = new Set();
let rafId = 0;
function loop(now) {
  for (const f of live) f.tick(now);
  rafId = live.size ? next() : 0;
}
// Reduced effects: 10 images per second are enough for these creatures (their fastest gesture changes 9 times a second).
function next() {
  if (globalThis.document?.documentElement?.dataset?.effects !== 'reduced') return requestAnimationFrame(loop);
  return setTimeout(() => requestAnimationFrame(loop), 100);
}

/** Mount a pixel creature canvas into host. Returns { set(state), dispose() }. */
export function createPixelFace(host, def) {
  const c = document.createElement('canvas'); c.width = GRID; c.height = GRID; host.append(c);
  const ctx = c.getContext('2d');
  let state = 'idle';
  const face = { tick(now) { drawCreature(ctx, def, state, now / 1000); } };
  live.add(face);
  face.tick(performance.now());
  if (!rafId) rafId = requestAnimationFrame(loop);
  return {
    set(s) { state = s; },
    dispose() { live.delete(face); c.remove(); },
  };
}
