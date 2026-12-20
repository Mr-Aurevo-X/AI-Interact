import test from 'node:test';
import assert from 'node:assert/strict';
import { createContextMeter, levelOf, CONTEXT_COST, contextText, formatTokens, UNCERTAIN_FILL } from '../../ui/engine/context-meter.js';

const close = (a, b, eps = 1e-9) => Math.abs(a - b) < eps;

test('context meter: a session starts with its base load (system prompt, CLAUDE.md)', () => {
  const m = createContextMeter({ budget: 100000, base: 10000 });
  assert.equal(m.current(), null);
  m.start('s1', 1);
  assert.ok(close(m.current().fill, 0.1));
  assert.equal(m.current().session, 's1');
  assert.equal(m.current().compactions, 0);
});

test('context meter: activity adds its estimated cost; unknown kinds a small default; unknown session starts at base', () => {
  const m = createContextMeter({ budget: 100000, base: 10000 });
  m.add('s1', 'read', 1);                                  // never started: base first
  assert.ok(close(m.current().fill, (10000 + CONTEXT_COST.read) / 100000));
  const before = m.current().fill;
  m.add('s1', 'no-such-kind', 2);
  const d = m.current().fill - before;
  assert.ok(d > 0 && d < CONTEXT_COST.read / 100000);
  m.add(null, 'write', 3);                                 // no session id: its own bucket
  assert.equal(m.current().session, null);
});

test('context meter: crossing the auto-compaction threshold empties the ring to the kept summary', () => {
  const m = createContextMeter({ budget: 10000, base: 0, compactAt: 0.9, keep: 0.2 });
  m.start('s', 0);
  let out = null;
  for (let i = 0; i < 50 && !(out && out.compacted); i++) out = m.add('s', 'read', i);
  assert.ok(out.compacted, 'compaction happened');
  assert.ok(close(m.current().fill, 0.2));
  assert.equal(m.current().compactions, 1);
  // the fill never shows above the threshold
  const m2 = createContextMeter({ budget: 10000, base: 0, compactAt: 0.9, keep: 0.2 });
  for (let i = 0; i < 200; i++) { m2.add('s', 'read', i); assert.ok(m2.current().fill <= 0.9 + 1e-9); }
});

test('context meter: explicit compaction and explicit fill', () => {
  const m = createContextMeter({ budget: 100000, base: 0, keep: 0.15 });
  m.set('a', 0.8, 1);
  assert.ok(close(m.current().fill, 0.8));
  const r = m.compact('a', 2);
  assert.ok(r.compacted && close(r.fill, 0.15));
  assert.equal(m.current().compactions, 1);
  m.set('a', 7, 3); assert.equal(m.current().fill, 1);
  m.set('a', -1, 4); assert.equal(m.current().fill, 0);
  assert.equal(m.compact('nobody', 5).compacted, false);
});

test('context meter: the ring follows the most recently active session; ending it falls back', () => {
  const m = createContextMeter({ budget: 100000, base: 0 });
  m.add('a', 'read', 1); m.add('b', 'write', 2);
  assert.equal(m.current().session, 'b');
  m.add('a', 'think', 3);
  assert.equal(m.current().session, 'a');
  m.end('a');
  assert.equal(m.current().session, 'b');
  m.end('b');
  assert.equal(m.current(), null);
});

test('context meter: levels (ok, warm near 70 %, full from 85 %)', () => {
  assert.equal(levelOf(0), 'ok');
  assert.equal(levelOf(0.69), 'ok');
  assert.equal(levelOf(0.7), 'warm');
  assert.equal(levelOf(0.85), 'full');
  assert.equal(levelOf(1), 'full');
});

test('context meter: an exact reading replaces the estimate and is marked exact', () => {
  const m = createContextMeter({ budget: 200000, base: 18000 });
  m.start('s', 0);
  assert.equal(m.current().exact, false);
  assert.equal(m.current().tokens, null);
  const r = m.exact('s', 86000, 200000, 1);
  assert.ok(close(r.fill, 0.43));
  const c = m.current();
  assert.equal(c.exact, true); assert.equal(c.tokens, 86000); assert.equal(c.limit, 200000);
  assert.ok(close(c.fill, 0.43)); assert.equal(c.level, 'ok');
  m.exact('s', 950000, 1000000, 2);
  assert.ok(close(m.current().fill, 0.95)); assert.equal(m.current().limit, 1000000);
  // nonsense readings are refused
  assert.equal(m.exact('s', -5, 200000, 3), null);
  assert.equal(m.exact('s', 5, 0, 3), null);
  assert.ok(close(m.current().fill, 0.95));
});

test('context meter: with exact data the activity no longer moves the fill nor fakes a compaction', () => {
  const m = createContextMeter({ budget: 10000, base: 0, compactAt: 0.9, keep: 0.2 });
  m.exact('s', 8900, 10000, 0);
  for (let i = 1; i < 50; i++) { const r = m.add('s', 'read', i); assert.equal(r.compacted, false); }
  assert.ok(close(m.current().fill, 0.89));
  assert.equal(m.current().compactions, 0);
  m.start('s', 60);                                       // SessionStart (resume, after compact): keeps the reading
  assert.ok(close(m.current().fill, 0.89));
  // other sessions keep the estimate and its fallback compaction
  let out = null;
  for (let i = 0; i < 50 && !(out && out.compacted); i++) out = m.add('t', 'read', 100 + i);
  assert.ok(out.compacted);
});

test('context meter: a real compaction of an exact session drops to the estimate until the next reading', () => {
  const m = createContextMeter({ budget: 200000, base: 0, keep: 0.16 });
  m.exact('s', 180000, 200000, 0);
  const r = m.compact('s', 1);
  assert.ok(r.compacted && close(r.fill, 0.16));
  const c = m.current();
  assert.equal(c.compactions, 1); assert.equal(c.tokens, null); assert.equal(c.exact, true);
  assert.equal(m.add('s', 'read', 2).fill, 0.16, 'still exact mode: no estimate growth');
  m.exact('s', 31000, 200000, 3);
  assert.equal(m.current().tokens, 31000); assert.equal(m.current().compactions, 1);
});

test('context label: exact with tokens, tilde for the estimate', () => {
  assert.equal(contextText(null), 'CONTEXT · no session');
  assert.equal(contextText({ fill: 0.43, exact: true, tokens: 86000, limit: 200000 }), 'CONTEXT · 43 % · 86k / 200k');
  assert.equal(contextText({ fill: 0.43, exact: true, tokens: 86000, limit: 200000 }, 0.4), 'CONTEXT · 40 % · 86k / 200k');
  assert.equal(contextText({ fill: 0.0012, exact: true, tokens: 1200, limit: 1000000 }), 'CONTEXT · 0 % · 1.2k / 1M');
  assert.equal(contextText({ fill: 0.43, exact: false, tokens: null, limit: null }), 'CONTEXT · ~43 %');
  assert.equal(contextText({ fill: 0.16, exact: true, tokens: null, limit: 200000 }), 'CONTEXT · ~16 %');
  assert.equal(formatTokens(999), '999'); assert.equal(formatTokens(86400), '86k'); assert.equal(formatTokens(1500000), '1.5M');
});

test('context meter: a reading with no certain limit shows tokens only and a neutral fill', () => {
  const m = createContextMeter({ budget: 200000, base: 0 });
  m.exact('s', 196000, 200000, 0, 'model');
  assert.equal(m.current().source, 'model'); assert.equal(m.current().certain, true);
  assert.equal(contextText(m.current()), 'CONTEXT · 98 % · 196k / 200k');
  // the backend is not certain any more (no silent switch to 1M): tokens only, mid level
  m.exact('s', 211000, null, 1);
  const c = m.current();
  assert.equal(c.limit, null); assert.equal(c.certain, false); assert.equal(c.fill, UNCERTAIN_FILL);
  assert.equal(c.level, 'ok');
  assert.equal(contextText(c), 'CONTEXT · 211k');
  assert.equal(contextText(c, 0.31), 'CONTEXT · 211k', 'no percentage, whatever is drawn');
  // a limit the reading already passed is not certain either
  m.exact('s', 211000, 200000, 2);
  assert.equal(m.current().limit, null); assert.equal(contextText(m.current()), 'CONTEXT · 211k');
  // a learned limit makes it certain again
  m.exact('s', 133000, 266000, 3, 'learned');
  assert.equal(contextText(m.current()), 'CONTEXT · 50 % · 133k / 266k'); assert.equal(m.current().source, 'learned');
  // estimates stay 'certain' (their tilde label says they are estimates)
  m.start('t', 4); assert.equal(m.current().certain, true);
});
