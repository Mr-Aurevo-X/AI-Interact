// "Hand over": a ready message to carry a session's work to another AI (or a new session). The facts come from
// memcore-core `handover.rs` (files, last results, what is left to check). The goal is not known here: the message
// leaves a marked place for it, and a second message asks the current AI to write it.
// handoverModel / summaryMessage / nextMessage are pure (tested); createHandover is the DOM part.
// All dynamic text goes through textContent or a textarea's value.
import { createT } from './i18n.js';
import { agentLabel } from './session-key.js';
import { verdictModel } from './verdict.js';

const EN = createT('en');
const RESULTS = ['ok', 'failed', 'unknown'];

/** Folder names are part of these paths: on screen they can be replaced, the copied message keeps them. */
const shownFile = (file, hide) => (hide && file.includes('/') ? `…/${file.slice(file.lastIndexOf('/') + 1)}` : file);

/** data (get_handover) + the session's folder -> { folder, files: [text], tests: [text], left: [text] }. */
export function handoverModel(data, folder, t = EN, { hide = false } = {}) {
  const files = (data.files ?? []).map((f) => shownFile(f, hide));
  if (data.more > 0) files.push(t('handover.more', { n: data.more }));
  if (data.outside > 0) files.push(t('handover.outside', { n: data.outside }));
  if (!files.length) files.push(t(data.whole ? 'handover.noFiles' : 'handover.noFilesSeen'));

  const tests = [];
  if (RESULTS.includes(data.test)) tests.push(t(`handover.test.${data.test}`));
  else tests.push(t(data.whole ? 'handover.test.none' : 'handover.test.notSeen'));
  if (RESULTS.includes(data.build)) tests.push(t(`handover.build.${data.build}`));

  const v = verdictModel({ id: data.id, verdict: data.verdict }, t);
  let left;
  if (data.working) left = [t('handover.working')];
  else if (!v) left = [t('handover.notAssessed')];
  else if (!v.reasons.length) left = [t('handover.nothingLeft')];
  else left = v.reasons;

  return { folder: folder ? (hide ? t('handover.hiddenFolder') : folder) : t('handover.noFolder'), files, tests, left };
}

/** For the AI of the session: write the note that only it can write. */
export const summaryMessage = (t = EN) => t('handover.summary');

/** For the next AI: the facts, what to do first, and the place for the previous AI's note. */
export function nextMessage(data, session, t = EN, opts = {}) {
  const m = handoverModel({ ...data, id: session.id }, session.folder, t, opts);
  const list = (items) => items.map((x) => `- ${x}`);
  return [
    t('handover.next.intro', { x: agentLabel(session.id) }),
    '',
    t('handover.next.folder', { x: m.folder }),
    '',
    t('handover.next.first'),
    ...list([t('handover.next.read'), t('handover.next.verify')]),
    '',
    t('handover.next.seen'),
    ...list([t('handover.next.limits'), ...(data.whole ? [] : [t('handover.partial')])]),
    '',
    t('handover.next.files'),
    ...list(m.files),
    '',
    t('handover.next.results'),
    ...list(m.tests),
    '',
    t('handover.next.left'),
    ...list(m.left),
    '',
    t('handover.next.notes'),
    t('handover.next.paste'),
  ].join('\n');
}

const node = (tag, cls, text) => { const n = document.createElement(tag); if (cls) n.className = cls; if (text != null) n.textContent = text; return n; };
const FOCUSABLE = 'button:not([disabled]):not([hidden]), input:not([disabled]), textarea';

/**
 * The panel, above the session card. api: { load(id) -> Promise<Handover|null>, copy(text) -> Promise,
 * namesHidden() -> bool }. `opts.t()` gives the current language's strings. open(session) shows it.
 */
export function createHandover(host, api, opts = {}) {
  const t = (key, vars) => (opts.t?.() ?? EN)(key, vars);
  const tr = () => opts.t?.() ?? EN;
  const back = node('div', 'ho-back'); back.hidden = true;
  host.append(back);
  let session = null, data = null, choice = 'summary', reveal = false, opener = null, seq = 0;
  let parts = null;

  function close() {
    if (back.hidden) return;
    seq++;
    back.hidden = true; back.replaceChildren(); session = data = parts = null;
    // The card is redrawn every second: its button may be a new one.
    const again = opener?.isConnected ? opener : document.querySelector('[data-act="handover"]');
    again?.focus(); opener = null;
  }

  const hiding = () => !!api.namesHidden?.();
  const message = (hide) => (choice === 'summary' ? summaryMessage(tr()) : data ? nextMessage(data, session, tr(), { hide }) : '');

  function paint() {
    for (const [key, b] of Object.entries(parts.choices)) {
      b.setAttribute('aria-pressed', String(key === choice));
      b.classList.toggle('is-on', key === choice);
    }
    const next = choice === 'next';
    parts.what.textContent = t(next ? 'handover.nextWhat' : 'handover.summaryWhat', { x: agentLabel(session.id) });
    const masked = next && hiding();
    parts.hidden.hidden = !masked;
    parts.revealRow.hidden = !masked;
    parts.preview.value = data || !next ? message(masked && !reveal) : t(data === null ? 'handover.loading' : 'handover.gone');
    parts.copy.disabled = next && !data;
    parts.status.textContent = '';
    parts.status.classList.remove('is-error');
  }

  function copy() {
    const done = (text, bad) => { if (!parts) return; parts.status.textContent = text; parts.status.classList.toggle('is-error', bad); };
    const which = choice;
    api.copy(message(false)).then(
      () => done(t(which === 'next' ? 'handover.copiedNext' : 'handover.copiedSummary'), false),
      () => {
        if (!parts) return;
        // Copying by hand needs the whole message on screen.
        if (!parts.revealRow.hidden) { reveal = true; parts.reveal.checked = true; paint(); }
        done(t('handover.cannotCopy'), true);
        parts.preview.focus(); parts.preview.select();
      });
  }

  function build() {
    const panel = node('div', 'ho-panel');
    panel.setAttribute('role', 'dialog'); panel.setAttribute('aria-modal', 'true'); panel.setAttribute('aria-label', t('handover.title'));
    const head = node('div', 'ho-head');
    const x = node('button', 'ho-x', '×'); x.type = 'button'; x.setAttribute('aria-label', t('handover.close')); x.addEventListener('click', close);
    head.append(node('b', '', t('handover.title')), node('span', 'ho-who', session.name), x);
    const group = node('div', 'ho-choices'); group.setAttribute('role', 'group'); group.setAttribute('aria-label', t('handover.title'));
    const choices = {};
    for (const [key, label] of [['summary', 'handover.askSummary'], ['next', 'handover.forNext']]) {
      const b = node('button', 'mc-btn ho-choice', t(label)); b.type = 'button';
      b.addEventListener('click', () => { choice = key; paint(); });
      choices[key] = b; group.append(b);
    }
    const what = node('p', 'ho-what');
    const hidden = node('p', 'ho-hidden', t('handover.namesHidden'));
    const preview = node('textarea', 'ho-preview'); preview.readOnly = true; preview.rows = 10; preview.spellcheck = false;
    preview.setAttribute('aria-label', t('handover.preview'));
    const revealRow = node('label', 'ho-reveal');
    const box = node('input'); box.type = 'checkbox'; box.addEventListener('change', () => { reveal = box.checked; paint(); });
    revealRow.append(box, node('span', '', t('handover.reveal')));
    const acts = node('div', 'ho-actions');
    const copyButton = node('button', 'mc-btn ho-copy', t('handover.copy')); copyButton.type = 'button'; copyButton.addEventListener('click', copy);
    const shut = node('button', 'mc-btn', t('handover.close')); shut.type = 'button'; shut.addEventListener('click', close);
    acts.append(copyButton, shut);
    const status = node('p', 'ho-status'); status.setAttribute('role', 'status');
    panel.append(head, node('p', 'ho-note', t('handover.noGoal')), group, what, preview, hidden, revealRow, acts, status);
    back.replaceChildren(panel);
    parts = { panel, choices, what, hidden, revealRow, reveal: box, preview, copy: copyButton, status };
  }

  back.addEventListener('pointerdown', (e) => { if (e.target === back) close(); });
  // Before the card and the window: they have their own Esc and keys.
  window.addEventListener('keydown', (e) => {
    if (back.hidden) return;
    if (e.key === 'Tab') {
      const all = [...parts.panel.querySelectorAll(FOCUSABLE)].filter((n) => !n.closest('[hidden]'));
      const at = all.indexOf(document.activeElement);
      const to = e.shiftKey ? (at <= 0 ? all.length - 1 : at - 1) : (at < 0 || at === all.length - 1 ? 0 : at + 1);
      e.preventDefault(); all[to]?.focus();
    } else if (e.key === 'Escape') { e.preventDefault(); close(); }
    e.stopPropagation();
  }, true);

  return {
    get isOpen() { return !back.hidden; },
    open(next) {
      opener = document.activeElement;
      session = next; data = null; choice = 'summary'; reveal = false;
      const mine = ++seq;
      build();
      back.hidden = false;
      paint();
      parts.choices.summary.focus();
      api.load(next.id).then((d) => d ?? false, () => false).then((d) => {
        if (mine !== seq) return;
        data = d;
        if (choice === 'next') paint();
      });
    },
    close,
  };
}
