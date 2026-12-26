// Words of the project labels on the map. English by default; the page gives the ones of the user's language.
export const WORDS = {
  mems: (n) => `${n} ${n === 1 ? 'memory' : 'memories'}`,
  sessions: (n) => `${n} ${n === 1 ? 'session' : 'sessions'}`,
  none: 'no memories',
  gone: 'folder gone',
};

/** Second line of a project label: "3 memories", "no memories", then whether its folder is gone from disk. */
export const countLine = (g, w = WORDS) => (g.empty ? w.none : w.mems(g.count)) + (g.missing ? ` · ${w.gone}` : '');
