// Pure layout of the name tags on screen (no three.js or DOM), tested by tests/js/label-layout.test.mjs.
/**
 * Screen-space label layout that never overlaps. items: [{ id, y (anchor, px), side: -1 | 1, priority }].
 * Each side is a column; it holds at most floor((bottom - top) / minGap) + 1 labels, picked by priority (ties: lower
 * index first), then spread so that neighbours are at least minGap apart, each as close to its anchor as possible.
 * Items whose anchor is outside [top - margin, bottom + margin] are dropped. Returns [{ id, y, side, anchor }].
 */
export function layoutLabels(items, { top = 0, bottom = 600, minGap = 18, margin = 40 } = {}) {
  const out = [];
  const cap = Math.max(0, Math.floor((bottom - top) / minGap) + 1);
  for (const side of [-1, 1]) {
    const col = items.map((it, i) => ({ ...it, i })).filter((it) => it.side === side && it.y >= top - margin && it.y <= bottom + margin);
    col.sort((a, b) => (b.priority - a.priority) || (a.i - b.i));
    const kept = col.slice(0, cap).sort((a, b) => (a.y - b.y) || (a.i - b.i));
    const y = kept.map((k) => Math.min(bottom, Math.max(top, k.y)));
    for (let i = 1; i < y.length; i++) y[i] = Math.max(y[i], y[i - 1] + minGap);
    if (y.length && y[y.length - 1] > bottom) {
      y[y.length - 1] = bottom;
      for (let i = y.length - 2; i >= 0; i--) y[i] = Math.min(y[i], y[i + 1] - minGap);
    }
    kept.forEach((k, i) => out.push({ id: k.id, y: y[i], side, anchor: k.y }));
  }
  return out;
}
