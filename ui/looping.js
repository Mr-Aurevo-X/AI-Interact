// "Going in circles": a session repeats itself in its current turn. The alert comes from memcore-core `looping.rs`
// (a kind, counts and file names only). It never says "fails" when nothing says how the runs went.
// loopModel / stopMessage / dismiss are pure (tested); paintLoop / loopBlock are the DOM part. All text goes through textContent.
import { createT } from './i18n.js';

const EN = createT('en');
const KINDS = ['failing', 'churn', 'repeating'];
const COMMANDS = ['test', 'build', 'lint', 'install', 'push'];
const DISMISSED = 'looping.dismissed';   // shared by the two windows, so a dismissed alert is dismissed in both
const MAX_DISMISSED = 50;

let memory = [];
function dismissed() {
  try { const v = JSON.parse(globalThis.localStorage.getItem(DISMISSED)); return Array.isArray(v) ? v : []; } catch { return memory; }
}
const keyOf = (session) => `${session.id}|${session.looping.turn}`;

/** Hide the alert of this session until its next turn. */
export function dismiss(session) {
  if (!session?.looping) return;
  memory = [...dismissed().filter((k) => k !== keyOf(session)), keyOf(session)].slice(-MAX_DISMISSED);
  try { globalThis.localStorage.setItem(DISMISSED, JSON.stringify(memory)); } catch { /* kept in memory */ }
}

/** Alert of a session -> { title, sum, note, facts: [text] } or null (nothing to say, or dismissed). */
export function loopModel(session, t = EN) {
  const a = session?.looping;
  if (!a || !KINDS.includes(a.kind) || dismissed().includes(keyOf(session))) return null;
  const n = a.count ?? 0;
  const x = t(`looping.what.${COMMANDS.includes(a.command) ? a.command : 'other'}`);
  const sum = a.kind === 'churn' ? t('looping.churn', { n, x: a.file ?? '' }) : t(`looping.${a.kind}`, { n, x });
  const facts = [];
  if (a.kind !== 'churn') {
    const names = a.between ?? [];
    const files = names.join(', ') + (a.changed > names.length ? t('looping.more', { n: a.changed - names.length }) : '');
    facts.push(names.length ? t('looping.between', { x: files }) : t('looping.nothing'));
  }
  return { title: t('looping.title'), sum, note: a.kind === 'repeating' ? t('looping.unsure') : '', facts };
}

/** The message for the AI of that session, whichever it is: the facts, then what is expected. */
export function stopMessage(session, t = EN) {
  const m = loopModel(session, t);
  if (!m) return '';
  const list = [m.sum, ...m.facts, ...(m.note ? [m.note] : [])].map((x) => `- ${x}`);
  return [t('looping.ask.intro'), '', ...list, '', t('looping.ask.do'), '', t('looping.ask.rule')].join('\n');
}

const node = (tag, cls, text) => { const n = document.createElement(tag); if (cls) n.className = cls; if (text != null) n.textContent = text; return n; };

/** The small mark on a face, under the other badges (`paintBadges` comes first). */
export function paintLoop(cell, session, t = EN) {
  const box = cell.querySelector(':scope > .ctl-badges');
  if (!box) return;
  let mark = box.querySelector(':scope > .lp-mark');
  if (!mark) { mark = node('span', 'lp-mark'); box.append(mark); }
  const m = loopModel(session, t);
  mark.hidden = !m;
  mark.textContent = m ? '↻' : '';
  if (m) { mark.title = m.sum; mark.setAttribute('aria-label', m.title); }
  else { mark.removeAttribute('title'); mark.removeAttribute('aria-label'); }
}

/**
 * The block of the detail card, or null. api: { copy(text) } (a promise), note(text) shows a line at the bottom of the card.
 * The card is redrawn every second: `data-act` lets it give the focus back.
 */
export function loopBlock(session, api, note, t = EN) {
  const m = loopModel(session, t);
  if (!m) return null;
  const root = node('section', 'lp');
  root.setAttribute('aria-label', m.title);
  const head = node('div', 'lp-head');
  const sign = node('span', 'lp-sign', '↻'); sign.setAttribute('aria-hidden', 'true');
  head.append(sign, node('b', '', m.title));
  root.append(head, node('p', 'lp-sum', m.sum));
  if (m.note) root.append(node('p', 'lp-note', m.note));
  if (m.facts.length) {
    const ul = node('ul', 'lp-facts');
    ul.append(...m.facts.map((x) => node('li', '', x)));
    root.append(ul);
  }
  const acts = node('div', 'ctl-actions');
  const button = (act, text, title, run) => {
    const b = node('button', 'mc-btn', text);
    b.type = 'button'; b.dataset.act = act; b.title = title;
    b.addEventListener('click', run);
    acts.append(b);
  };
  const message = stopMessage(session, t);
  button('loop-ask', t('looping.copy'), t('looping.copyTitle'),
    () => api.copy(message).then(() => note(t('looping.copied')), () => note(t('card.cannotCopy'))));
  button('loop-dismiss', t('looping.dismiss'), t('looping.dismissTitle'), () => {
    dismiss(session);
    root.remove();
    note(t('looping.dismissed'));
  });
  root.append(acts);
  return root;
}
