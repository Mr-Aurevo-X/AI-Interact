// The alerts of the Coordination view as sentences. Pure (no DOM), tested by tests/js/coordination-alerts.test.mjs. The backend finds
// them (memcore-core/src/coord/alerts.rs); here nothing is added: a possible risk is never said as a certain one.
export const ALERT_GROUPS = ['report', 'decision', 'blocked', 'conflict', 'forgotten', 'close', 'changes', 'done', 'cleanup'];
export const LISTS = ['todo', 'seen', 'info'];

/** Which list an alert is in. */
export const listOf = (a) => (a.seen ? 'seen' : a.info ? 'info' : 'todo');
export const inList = (snap, list) => (snap?.alerts ?? []).filter((a) => listOf(a) === list);
export const countAlerts = (snap) => Object.fromEntries(LISTS.map((l) => [l, inList(snap, l).length]));

/** The card of the board an alert is about, when there is one. */
export const cardOf = (a, cards) => cards.find((c) => (a.card ? c.key === `f:${a.card}` : a.mission && c.key === `m:${a.mission}`)) ?? null;
export const alertsOf = (card, snap) => (snap?.alerts ?? []).filter((a) => (a.card ? card.key === `f:${a.card}` : !!a.mission && card.key === `m:${a.mission}`));

/** The variant of the sentence: what is said depends on what is known. */
export function sentenceKey(a) {
  const n = a.who.length;
  switch (a.kind) {
    case 'clash': return n < 2 ? 'clashGit' : a.sure ? 'clash' : 'clashNear';
    case 'touched': return a.sure ? 'touched' : 'touchedUnknown';
    case 'held': return a.card ? 'heldReplaced' : 'held';
    case 'mismatch': return a.doc ? 'mismatchReport' : a.files.length === 2 ? 'mismatch' : 'mismatchRoot';
    case 'decision': case 'blocked': return n ? a.kind : a.lot ? `${a.kind}Lot` : `${a.kind}Mission`;
    default: return a.kind;
  }
}
/** `{ key, vars, advice, files }`: `name(who)` and `state(s)` give the words shown. */
export function sentenceOf(a, { name = (x) => x, state = (x) => x } = {}) {
  const who = a.who.map(name), key = sentenceKey(a), twin = key === 'mismatch';
  const lots = a.kind === 'order' || a.kind === 'joining';
  return {
    key: `coord.a.k.${key}`, advice: `coord.a.do.${a.kind}`, files: twin || lots ? [] : a.files,
    vars: { who: who.join(', '), a: who[0] ?? '', b: who[1] ?? '', lot: a.lot ?? '', list: lots ? a.files.join(', ') : '', x: twin ? state(a.files[0]) : '', y: twin ? state(a.files[1]) : '', doc: a.doc ?? '', rev: a.rev ?? '' },
  };
}
/** The switches of the settings form as the backend wants them. */
export const alertSettings = (enabled, on, days) => ({ enabled: !!enabled, muted: ALERT_GROUPS.filter((g) => !on.includes(g)), days: Math.min(90, Math.max(1, Math.round(Number(days)) || 3)) });
