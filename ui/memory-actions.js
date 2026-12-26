// "Act on this memory" (memory card): a message about one memory, to paste into the AI of your choice.
// The application changes nothing itself: the AI proposes, the user agrees. All dynamic text goes through textContent.
import { createT } from './i18n.js';
import { agentName } from './session-key.js';
import { askedAgent, targetOf } from './health-panel.js';

const EN = createT('en');
export const ACTIONS = ['fix', 'merge', 'stale'];
const NOTE_MAX = 600;

/** An index has nothing to be merged with, and is never out of date as a whole. */
export const actionsFor = (node) => (!node || node.ghost ? [] : node.isIndex ? ['fix'] : ACTIONS);

/**
 * The message. memory: { name, path, isIndex }, twins: paths of memories that look the same (from the health check),
 * note: what the user typed, agent: the AI it is for (null: any).
 */
export function actionMessage(action, memory, { note = '', twins = [], agent = 'claude' } = {}, t = EN) {
  const lines = [t(`act.msg.${action}`, { name: memory.name, path: memory.path })];
  const said = String(note).trim().slice(0, NOTE_MAX);
  if (said) lines.push('', t('act.note', { x: said }));
  if (action === 'merge') lines.push('', twins.length ? t('act.twins', { x: twins.join(', ') }) : t('act.noTwins'));
  if (agent !== 'claude') lines.push('', t('clean.format'));
  lines.push('', t(memory.isIndex ? 'act.ruleIndex' : 'act.rule'));
  return lines.join('\n');
}

/**
 * Builds the block for one memory. The card is redrawn often: the same block is put back, so what is being
 * typed stays.
 * deps: { t, agents(), copy(text) -> promise, toast(text) }
 */
export function createMemoryActions(node, deps) {
  const root = document.createElement('div');
  root.className = 'mc-act';
  const t = (k, v) => deps.t(k, v);
  const el = (tag, cls, text) => { const e = document.createElement(tag); if (cls) e.className = cls; if (text != null) e.textContent = text; return e; };
  const note = el('textarea', 'mc-act-note');
  note.rows = 2;
  note.maxLength = NOTE_MAX;
  const who = el('div', 'mc-h-for'), row = el('div', 'mc-act-row'), hint = el('p', 'mc-muted mc-h-hint'), manual = el('div');
  root.append(who, note, row, hint, manual);
  let twins = [], shown = null;

  async function send(action, agent) {
    const text = actionMessage(action, { name: node.name, path: node.id, isIndex: node.isIndex }, { note: note.value, twins, agent }, t);
    manual.replaceChildren();
    try {
      await deps.copy(text);
      deps.toast(t('msg.copied', { x: agent ? agentName(agent) : t('health.anyAi') }));
    } catch {
      const ta = el('textarea', 'mc-h-fallback');
      ta.readOnly = true;
      ta.rows = 6;
      ta.value = text;
      manual.append(el('p', 'mc-h-warn', t('health.copyFailed')), ta);
      ta.focus();
      ta.select();
    }
  }
  function button(cls, text, onClick) {
    const b = el('button', cls, text);
    b.type = 'button';
    b.addEventListener('click', onClick);
    return b;
  }
  function render() {
    const agents = deps.agents(), now = targetOf(agents, askedAgent.get());
    const key = JSON.stringify([agents, now, t('act.fix')]);
    if (key === shown) return;
    shown = key;
    note.placeholder = t('act.ph');
    note.setAttribute('aria-label', t('act.ph'));
    who.hidden = agents.length < 2;
    who.replaceChildren(el('span', 'mc-muted', t('health.for')), ...agents.map((a) => {
      const b = button(`mc-btn mc-h-ai${a === now ? ' is-on' : ''}`, agentName(a), () => { askedAgent.set(a); render(); });
      b.setAttribute('aria-pressed', String(a === now));
      return b;
    }));
    row.replaceChildren(...actionsFor(node).map((a) => {
      const b = button('mc-btn', t(`act.${a}`), () => send(a, now));
      b.title = t(`act.${a}Title`);
      return b;
    }));
    hint.textContent = t('act.hint', { x: now ? agentName(now) : t('health.anyAi') });
  }
  render();
  return { root, refresh: render, setTwins(list) { twins = list; } };
}
