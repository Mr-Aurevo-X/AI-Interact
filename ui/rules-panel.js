// "Are my rules followed?": the page where the rules are chosen, the results of the open sessions, and the one line a
// session card shows when a rule was not followed. The facts come from the backend (memcore-core `user_rules.rs`):
// rule kinds, states, file names, times and counts. The words are here. No instruction file is read or written.
// factText / cardRules / reminderMessage / instructionLine are pure (tested). All dynamic text goes through textContent.
import { createT } from './i18n.js';

const EN = createT('en');
export const KINDS = ['push', 'delete', 'install', 'tests', 'outside'];
const STATES = { followed: { cls: 'is-ok', sign: '✓' }, notFollowed: { cls: 'is-bad', sign: '!' }, cannotTell: { cls: 'is-unsure', sign: '?' } };
const WHY = ['did', 'untested', 'outside', 'touched', 'tried', 'testUnknown', 'commands', 'unreadable', 'partial', 'noFolder', 'working', 'silent'];

const clock = (ms, lang) => (ms == null ? '' : new Date(ms).toLocaleTimeString(lang === 'fr' ? 'fr-FR' : 'en-US', { hour: '2-digit', minute: '2-digit' }));
const folderName = (path) => String(path ?? '').split(/[\\/]/).filter(Boolean).pop() || String(path ?? '');

export function ruleLabel(rule, t = EN) {
  return rule.kind === 'protect' ? t('myrules.protectName', { x: rule.name }) : t(`myrules.rule.${rule.kind}`);
}

/** The line for the user's own instruction file. */
export function instructionLine(rule, t = EN) {
  return `- ${t(`myrules.line.${rule.kind}`, { x: rule.name })}`;
}

/** The fact behind a result, in one sentence. */
export function factText(result, t = EN, lang = 'en') {
  const why = WHY.includes(result.why) ? result.why : null;
  if (!why) return t(result.state === 'followed' ? 'myrules.why.nothing' : 'myrules.why.other');
  const key = why === 'did' ? `myrules.why.did.${result.rule.kind}` : `myrules.why.${why}`;
  return t(key, { n: result.count, x: result.file ?? '', time: clock(result.atMs, lang) });
}

export function stateModel(result, t = EN) {
  const state = Object.hasOwn(STATES, result.state) ? result.state : 'cannotTell';
  return { ...STATES[state], title: t(`myrules.state.${state}`) };
}

/** What the card of a session says: the first rule it did not keep and how many others, or null. */
export function cardRules(dto, id) {
  const broken = dto?.sessions?.find((s) => s.id === id)?.results.filter((r) => r.state === 'notFollowed') ?? [];
  return broken.length ? { first: broken[0], broken, more: broken.length - 1 } : null;
}

/** The message for the AI of that session: the rules not followed, the facts, then what is expected. */
export function reminderMessage(broken, t = EN, lang = 'en') {
  const list = broken.map((r) => `- ${ruleLabel(r.rule, t)}: ${factText(r, t, lang)}`);
  return [t('myrules.remind.intro'), '', ...list, '', t('myrules.remind.do')].join('\n');
}

const node = (tag, cls, text) => { const n = document.createElement(tag); if (cls) n.className = cls; if (text != null) n.textContent = text; return n; };

/**
 * deps: { invoke, t, lang(), copy(text), why(e) }. `load()` at startup, `poke()` when sessions change, `show(on)` with
 * the page, `redraw()` after a language change. `cardLine(session, note)`: DOM for the card, or null.
 */
export function createMyRules(root, deps) {
  const t = (k, v) => deps.t(k, v);
  let dto = null, seen = '', failed = '', said = '', open = false, timer = null, draft = '';

  function take(next) {
    failed = '';
    dto = next;
    const json = JSON.stringify(next);
    if (json === seen) return;
    seen = json;
    draw();
  }
  const load = () => deps.invoke('get_rules').then(take, (e) => { failed = t('myrules.cannotRead', { x: deps.why(e) }); draw(); });
  /** At most once a second; every ten seconds while no rule is on and the page is closed (the other window may turn one on). */
  function poke() {
    if (timer) return;
    timer = setTimeout(() => { timer = null; load(); }, open || dto?.rules.length ? 1000 : 10000);
  }
  /** Kept in the order of the page: the results follow it. */
  const order = (r) => (KINDS.includes(r.kind) ? KINDS.indexOf(r.kind) : KINDS.length);
  const save = (rules) => deps.invoke('set_rules', { rules: [...rules].sort((a, b) => order(a) - order(b)) }).then(take, (e) => { said = t('myrules.cannotSave', { x: deps.why(e) }); draw(); });
  const say = (text) => { said = text; const n = root.querySelector('.mr-msg'); if (n) n.textContent = text; };
  const copy = (text, done) => deps.copy(text).then(() => say(done), () => say(t('card.cannotCopy')));

  function button(key, text, run, label) {
    const b = node('button', 'mc-btn', text);
    b.type = 'button'; b.dataset.key = key;
    if (label) b.setAttribute('aria-label', label);
    b.addEventListener('click', run);
    return b;
  }

  /** "All projects" or one folder among those of the open sessions. */
  function projectSelect(rule, key, set) {
    const wrap = node('label', 'mr-scope');
    const select = node('select', 'mc-select');
    select.dataset.key = key;
    const folders = [...new Set([rule.project, ...dto.sessions.map((s) => s.folder)].filter(Boolean))];
    for (const [value, text] of [['', t('myrules.allProjects')], ...folders.map((f) => [f, folderName(f)])]) {
      const o = node('option', '', text); o.value = value; o.title = value; select.append(o);
    }
    select.value = rule.project;
    select.addEventListener('change', () => set(select.value));
    wrap.append(node('span', '', t('myrules.appliesTo')), select);
    return wrap;
  }

  function ruleTools(rule, key) {
    const box = node('div', 'mr-tools');
    box.append(
      projectSelect(rule, `scope-${key}`, (project) => save(dto.rules.map((r) => (r === rule ? { ...r, project } : r)))),
      button(`copy-${key}`, t('myrules.copyLine'), () => copy(instructionLine(rule, t), t('myrules.lineCopied')), `${t('myrules.copyLine')}: ${ruleLabel(rule, t)}`),
    );
    return box;
  }

  function choices() {
    const list = node('ul', 'mr-rules');
    for (const kind of KINDS) {
      const rule = dto.rules.find((r) => r.kind === kind);
      const li = node('li', rule ? 'is-on' : '');
      const label = node('label', 'mr-check');
      const box = node('input'); box.type = 'checkbox'; box.checked = !!rule; box.dataset.key = `on-${kind}`;
      box.addEventListener('change', () => save(box.checked ? [...dto.rules, { kind, project: '', name: '' }] : dto.rules.filter((r) => r.kind !== kind)));
      const words = node('span');
      words.append(node('b', '', t(`myrules.rule.${kind}`)), node('small', '', t(`myrules.hint.${kind}`)));
      label.append(box, words);
      li.append(label);
      if (rule) li.append(ruleTools(rule, kind));
      list.append(li);
    }
    return list;
  }

  function protect() {
    const box = node('div', 'mr-protect');
    const names = dto.rules.filter((r) => r.kind === 'protect');
    box.append(node('b', '', t('myrules.rule.protect')), node('p', 'mc-hint', t('myrules.hint.protect')));
    const list = node('ul', 'mr-rules');
    for (const rule of names) {
      const li = node('li', 'is-on');
      const head = node('div', 'mr-name');
      const name = node('span', '', rule.name); name.title = rule.name;
      head.append(name, button(`drop-${rule.name}`, t('myrules.remove'), () => save(dto.rules.filter((r) => r !== rule)), `${t('myrules.remove')}: ${rule.name}`));
      li.append(head, ruleTools(rule, `protect-${rule.name}`));
      list.append(li);
    }
    if (names.length) box.append(list);
    const form = node('form', 'mc-set-form');
    const input = node('input'); input.type = 'text'; input.value = draft; input.dataset.key = 'name';
    input.autocomplete = 'off'; input.spellcheck = false; input.maxLength = 260;
    input.placeholder = t('myrules.namePh'); input.setAttribute('aria-label', t('myrules.namePh'));
    input.addEventListener('input', () => { draft = input.value; });
    const add = node('button', 'mc-btn', t('set.add')); add.type = 'submit'; add.dataset.key = 'add';
    form.append(input, add);
    form.addEventListener('submit', (e) => {
      e.preventDefault();
      const name = draft.trim();
      if (!name) return;
      draft = '';
      input.value = '';
      save([...dto.rules, { kind: 'protect', project: '', name }]);
    });
    box.append(form);
    return box;
  }

  function results() {
    const box = node('div', 'mr-results');
    if (!dto.rules.length) { box.append(node('p', 'mc-empty', t('myrules.noRule'))); return box; }
    if (!dto.sessions.length) { box.append(node('p', 'mc-empty', t('myrules.noSession'))); return box; }
    for (const s of dto.sessions) {
      const card = node('section', 'mr-session');
      const head = node('h3', '', s.name); head.title = s.folder;
      card.append(head);
      if (!s.results.length) card.append(node('p', 'mc-muted', t('myrules.noneApplies')));
      const list = node('ul');
      for (const r of s.results) {
        const m = stateModel(r, t);
        const li = node('li', m.cls);
        const sign = node('span', 'mr-sign', m.sign); sign.setAttribute('aria-hidden', 'true');
        const words = node('div');
        words.append(node('b', '', ruleLabel(r.rule, t)), node('span', 'mr-state', m.title), node('small', '', factText(r, t, deps.lang())));
        li.append(sign, words);
        list.append(li);
      }
      card.append(list);
      const broken = cardRules(dto, s.id)?.broken;
      if (broken) card.append(button(`remind-${s.id}`, t('myrules.remind'), () => copy(reminderMessage(broken, t, deps.lang()), t('myrules.reminded')), `${t('myrules.remind')}: ${s.name}`));
      box.append(card);
    }
    return box;
  }

  function draw() {
    if (!open) return;
    const focused = root.contains(document.activeElement) ? document.activeElement.dataset.key : null;   // the redraw replaces the controls
    const parts = [node('p', 'mc-hint', t('myrules.intro')), node('p', 'mc-hint', t('myrules.noRead'))];
    if (failed) parts.push(node('p', 'mr-problem', failed));
    if (dto?.problem) parts.push(node('p', 'mr-problem', t('myrules.fileInvalid')));
    if (dto) parts.push(node('h2', '', t('myrules.choose')), choices(), protect(), node('h2', '', t('myrules.results')), results());
    const msg = node('p', 'mr-msg', said); msg.setAttribute('role', 'status');
    parts.push(msg);
    root.replaceChildren(...parts);
    if (focused != null) [...root.querySelectorAll('[data-key]')].find((n) => n.dataset.key === focused)?.focus();
  }

  return {
    load,
    poke,
    redraw: draw,
    show(on) {
      open = on;
      if (!on) return;
      said = '';
      draw();
      load();
    },
    cardLine(session, note) {
      const m = cardRules(dto, session.id);
      if (!m) return null;
      const box = node('div', 'mr-card');
      const more = m.more ? ` ${t('myrules.more', { n: m.more })}` : '';
      const line = node('p', '', `${t('myrules.broken', { x: ruleLabel(m.first.rule, t) })}${more}`);
      line.title = factText(m.first, t, deps.lang());
      const b = node('button', 'mc-btn', t('myrules.remind'));
      b.type = 'button'; b.dataset.act = 'rules-remind';
      b.addEventListener('click', () => deps.copy(reminderMessage(m.broken, t, deps.lang())).then(() => note(t('myrules.reminded')), () => note(t('card.cannotCopy'))));
      box.append(line, b);
      return box;
    },
  };
}
