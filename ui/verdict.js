// "Really done?": what the last turn of a session proves, in words. The verdict comes from memcore-core `facts.rs`
// (states, counts and file names only). Never "all good": "Checked" says that a test passed after the last change, no more.
// verdictModel / askMessage / testTools are pure (tested); paintVerdict / verdictBlock are the DOM part.
// All dynamic text goes through textContent.
import { createT } from './i18n.js';
import { agentOf } from './session-key.js';

const EN = createT('en');
const STATES = { checked: { cls: 'is-checked', sign: '✓' }, toCheck: { cls: 'is-tocheck', sign: '!' }, notVerified: { cls: 'is-none', sign: '?' } };
const FAILED = ['test', 'build', 'lint', 'install', 'push'];
const RESULTS = ['ok', 'failed'];
const MAX_TOOLS = 3;

function reasonText(r, t) {
  const n = r.count ?? 0;
  const names = r.files ?? [];
  const files = names.join(', ') + (n > names.length ? t('verdict.more', { n: n - names.length }) : '');
  switch (r.kind) {
    case 'failed': {
      const kinds = (r.kinds ?? []).filter((k) => FAILED.includes(k));
      return kinds.length === 1 ? t(`verdict.failed.${kinds[0]}`, { n }) : t('verdict.failed.many', { x: kinds.map((k) => t(`verdict.kind.${k}`)).join(', ') });
    }
    case 'changedAfterTest': return t('verdict.changedAfterTest', { n, x: files });
    case 'changedAfterBuild': return t('verdict.changedAfterBuild', { n, x: files });
    case 'testsNotSeen': return t('verdict.testsNotSeen');
    case 'testsUnknown': return t('verdict.testsUnknown');
    case 'helpersRunning': return t('verdict.helpersRunning', { n });
    default: return '';
  }
}

/** Verdict of a session -> { state, cls, sign, title, sum, facts: [text], reasons: [text], ask } or null (nothing to say). */
export function verdictModel(session, t = EN) {
  const v = session?.verdict;
  const look = Object.hasOwn(STATES, v?.state ?? '') ? STATES[v.state] : null;
  if (!look) return null;
  const facts = [];
  if (v.files > 0) facts.push(t('verdict.files', { n: v.files }));
  if (v.docs > 0) facts.push(t('verdict.docs', { n: v.docs }));
  for (const k of ['test', 'build', 'lint']) if (RESULTS.includes(v[k])) facts.push(t(`verdict.${k}.${v[k]}`));
  const reasons = (v.reasons ?? []).map((r) => reasonText(r, t)).filter(Boolean);
  if (agentOf(session.id) !== 'claude' && v.reasons?.some((r) => r.kind === 'testsUnknown')) reasons.push(t('verdict.silentAi'));
  if (v.partial) facts.push(t('verdict.partial'));
  return { state: v.state, ...look, title: t(`verdict.${v.state}`), sum: t(`verdict.sum.${v.state}`), facts, reasons, ask: v.state !== 'checked' };
}

/** The message for the AI of that session, whichever it is: the facts, then what is expected. */
export function askMessage(session, t = EN) {
  const m = verdictModel(session, t);
  if (!m) return '';
  const list = [...m.facts, ...m.reasons].map((x) => `- ${x}`);
  return [t('verdict.ask.intro'), '', ...list, '', t('verdict.ask.do'), '', t('verdict.ask.rule')].join('\n');
}

const PROGRAMS = new Set(['pytest', 'jest', 'vitest', 'mocha', 'ctest', 'tox', 'phpunit', 'rspec']);
const RUNNERS = new Set(['npm', 'pnpm', 'yarn', 'bun', 'cargo', 'go', 'dotnet', 'make', 'gradle', 'gradlew', 'mvn', 'node', 'python', 'python3', 'py']);

/** Tools the user declared (Tools page) that run tests on a folder. Nothing ever comes from a project. */
export function testTools(tools) {
  return (tools ?? []).filter((d) => {
    if (!d?.scopes?.includes('project')) return false;
    const program = String(d.command ?? '').split(/[\\/]/).pop().toLowerCase().replace(/\.(exe|cmd|bat)$/, '');
    const args = (d.args ?? []).map(String);
    return /\btests?\b/i.test(String(d.name ?? '')) || PROGRAMS.has(program)
      || (RUNNERS.has(program) && args.some((a) => a === 'test' || a === '--test' || PROGRAMS.has(a) || a === 'unittest'));
  }).slice(0, MAX_TOOLS);
}

const node = (tag, cls, text) => { const n = document.createElement(tag); if (cls) n.className = cls; if (text != null) n.textContent = text; return n; };

/** The small mark on a face, under the other badges (`paintBadges` comes first). */
export function paintVerdict(cell, session, t = EN) {
  const box = cell.querySelector(':scope > .ctl-badges');
  if (!box) return;
  let mark = box.querySelector(':scope > .vd-mark');
  if (!mark) { mark = node('span', 'vd-mark'); box.append(mark); }
  const m = verdictModel(session, t);
  mark.hidden = !m;
  mark.className = `vd-mark${m ? ` ${m.cls}` : ''}`;
  mark.textContent = m ? m.sign : '';
  if (m) mark.setAttribute('aria-label', m.title); else mark.removeAttribute('aria-label');
}

/**
 * The block of the detail card, or null. api: { copy(text), tools?(), runTool?(id, folder) } (promises), note(text) shows
 * a line at the bottom of the card. The card is redrawn every second: `data-act` lets it give the focus back.
 */
export function verdictBlock(session, api, note, t = EN) {
  const m = verdictModel(session, t);
  if (!m) return null;
  const root = node('section', `vd ${m.cls}`);
  root.setAttribute('aria-label', t('verdict.title'));
  const head = node('div', 'vd-head');
  const sign = node('span', 'vd-sign', m.sign); sign.setAttribute('aria-hidden', 'true');
  head.append(sign, node('b', '', m.title));
  root.append(head, node('p', 'vd-sum', m.sum));
  const list = (cls, items) => { if (!items.length) return; const ul = node('ul', cls); ul.append(...items.map((x) => node('li', '', x))); root.append(ul); };
  list('vd-reasons', m.reasons);
  list('vd-facts', m.facts);
  const acts = node('div', 'ctl-actions');
  const button = (act, text, title, run) => {
    const b = node('button', 'mc-btn', text);
    b.type = 'button'; b.dataset.act = act; b.title = title;
    b.addEventListener('click', run);
    acts.append(b);
  };
  if (m.ask) {
    button('verdict-ask', t('verdict.ask'), t('verdict.askTitle'),
      () => api.copy(askMessage(session, t)).then(() => note(t('verdict.asked')), () => note(t('card.cannotCopy'))));
  }
  const tools = api.runTool && session.folder ? testTools(api.tools?.()) : [];
  for (const d of tools) {
    button(`verdict-run-${d.id}`, tools.length > 1 ? t('verdict.runNamed', { x: d.name }) : t('verdict.run'), t('verdict.runTitle', { x: d.name }),
      () => api.runTool(d.id, session.folder).then(() => note(t('verdict.started', { x: d.name })), (e) => note(t('verdict.cannotRun', { x: e?.message ?? e }))));
  }
  if (acts.children.length) root.append(acts);
  return root;
}
