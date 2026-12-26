// Two windows of a coordination card: go on or hand over (creates a takeover document), and tidy up once the mission is closed
// (moves the ticked documents to the Recycle Bin). Nothing happens before the last button, and the window says what was really done.
import { h, icon, setText } from './dom.js';
import { frame } from './doc-dialog.js';
import { composeResume, levelsAbove, newResume, resumeMessages, resumeName, resumeProblems, risksOf, sizeOf, ticksOf } from './resume.js';
import { KNOWN_AIS, fileName } from './start.js';

const said = (t, k, e, or) => { const key = `coord.${k}.err.${e}`, s = t(key); return s === key ? t(`coord.${k}.err.${or}`) : s; };
const button = (text, click, cls = '') => h('button', { cls: `cb-btn ${cls}`.trim(), attrs: { type: 'button' }, text, on: { click } });
let count = 0;

/** `owner`, `root`: the settings. `copy(text)`: true when the clipboard took it. */
export function openResume({ t, api, card, snap, copy, opener, onClose = () => {}, now = Date.now }) {
  const tr = (k, v) => t(`coord.r.${k}`, v), n = ++count, opened = now();
  const w = frame({ t, title: tr('title'), opener, onClose }), draft = newResume();
  w.d.classList.add('cb-care');
  // `base`: what the form gave when the text was corrected by hand. When the form gives something else since, the text is out of date.
  let edited = false, base = '', at = opened, taken = false;
  const composed = () => composeResume(draft, card, snap, { now: opened, ownerName: snap.config?.ownerName, root: snap.config?.root });
  const names = new Set(card.members.map((m) => m.name));
  const team = h('select', { attrs: { 'data-field': 'from' }, on: { change: () => { draft.from = team.value; draft.stopped = null; stopped.querySelectorAll('input').forEach((i) => { i.checked = false; }); changed(); } } },
    h('option', { text: tr('nobody'), attrs: { value: '' } }), card.members.map((m) => h('option', { text: m.lead ? tr('isLead', { name: m.name }) : m.name, attrs: { value: m.key } })));
  const to = h('input', { attrs: { type: 'text', autocomplete: 'off', maxlength: 24, list: `cbCare${n}`, 'data-field': 'to' }, on: { input: () => { draft.to = to.value; changed(); } } });
  const toRow = h('label', { cls: 'cb-field' }, h('span', { text: tr('to') }), to, h('datalist', { attrs: { id: `cbCare${n}` } }, [...new Set([...names, ...KNOWN_AIS])].map((x) => h('option', { attrs: { value: x } }))));
  const why = h('ul');
  const pick = (value, key) => h('label', { cls: 'cb-check' }, h('input', { attrs: { type: 'radio', name: `cbStop${n}`, 'data-field': value ? 'stopped' : null }, on: { change: () => { draft.stopped = value; changed(); } } }), h('span', { text: tr(key) }));
  const stoppedTitle = h('b');
  const stopped = h('div', { cls: 'cb-found', attrs: { role: 'group' } }, stoppedTitle, why, pick(true, 'stopped'), pick(false, 'notSure'));
  const levels = levelsAbove(card);
  const level = h('select', { on: { change: () => { draft.level = level.value; changed(); } } }, h('option', { text: tr('sameLevel'), attrs: { value: '' } }), levels.map((l) => h('option', { text: t(`coord.b.lv.${l}`), attrs: { value: l } })));
  const notes = h('textarea', { attrs: { rows: 3, placeholder: tr('notesP') }, on: { input: () => { draft.notes = notes.value; changed(); } } });
  const preview = h('textarea', { cls: 'cb-care-text', attrs: { spellcheck: 'false', 'aria-label': tr('preview') }, on: { input: () => { if (!edited) base = composed(); edited = true; again.hidden = false; error.hidden = true; } } });
  const again = button(tr('redo'), () => { edited = false; changed(); preview.focus(); });
  const file = h('code'), error = h('p', { cls: 'cb-error', attrs: { role: 'alert', hidden: true } });
  const go = button(tr('create'), create, 'is-go');
  const fail = (text) => { setText(error, text); error.hidden = false; };

  function changed() {
    const from = card.members.find((m) => m.key === draft.from) ?? null, risks = risksOf(card, snap, from);
    toRow.hidden = !from; stopped.hidden = !risks.length; again.hidden = !edited; error.hidden = true;
    setText(stoppedTitle, tr('sure', { name: from?.name ?? '' }));
    why.replaceChildren(...risks.map((r) => h('li', { text: tr(`risk.${r}`) })));
    setText(file, from && !fileName(draft.to) ? 'REPRISE-….md' : resumeName(draft, card, at, taken));
    if (!edited) preview.value = composed(); else if (base !== composed()) fail(tr('stale'));
  }
  async function create() {
    const [bad] = resumeProblems(draft, card, snap);
    if (bad) { fail(tr(bad.key)); w.d.querySelector(`[data-field="${bad.field}"]`)?.focus(); return; }
    if (edited && base !== composed()) { fail(tr('stale')); again.focus(); return; }
    const name = resumeName(draft, card, at, taken), form = { ...draft };
    go.disabled = true;
    try { await api.writeResume(card.docs, name, preview.value); } catch (e) {
      go.disabled = false;
      // It came in the meantime: the next try has another name.
      if (e === 'exists') { taken = true; at = now(); setText(file, resumeName(draft, card, at, taken)); }
      fail(said(t, 'r', e, 'not_written')); return;
    }
    const done = h('p', { cls: 'cb-hint', attrs: { role: 'status', tabindex: -1 } }, icon('check'), tr('created', { name }));
    w.body.replaceChildren(done, h('p', { cls: 'cb-hint', text: tr('nowSend') }), ...resumeMessages(form, card, name).map((m) => {
      const b = button(t('coord.b.copy'), async () => setText(b, t((await copy(m.text)) ? 'coord.b.copied' : 'coord.b.copyFail')), 'is-go');
      return h('div', { cls: 'cb-msg' }, h('div', {}, h('b', { text: m.to ? t('coord.b.msgTo', { what: t(`coord.b.msg.${m.kind}`), name: m.to }) : t(`coord.b.msg.${m.kind}`) }), b), h('code', { text: card.private ? m.text.replace(card.folder, '[…]') : m.text }));
    }));
    w.foot.replaceChildren(button(t('coord.close'), w.close));
    done.focus();
  }
  w.body.append(h('p', { cls: 'cb-hint', text: tr('hint') }), h('div', { cls: 'cb-care-grid' },
    h('div', { cls: 'cb-care-form' }, h('label', { cls: 'cb-field' }, h('span', { text: tr('from') }), team), toRow, stopped,
      levels.length ? h('label', { cls: 'cb-field' }, h('span', { text: tr('level') }), level) : null, h('label', { cls: 'cb-field' }, h('span', { text: tr('notes') }), notes)),
    h('div', { cls: 'cb-care-prev' }, h('div', { cls: 'cb-btnrow' }, h('b', {}, `${tr('preview')} `, file), h('span', { cls: 'cb-grow' }), again), preview)));
  w.foot.append(error, h('span', { cls: 'cb-hint', text: tr('neverOver') }), button(t('coord.new.cancel'), w.close), go);
  changed();
  team.focus();
  return w.d;
}

/** The documents of a closed mission: kept, suggested, chosen one by one. */
export function openTidy({ t, api, card, lang = () => 'en', opener, onClose = () => {} }) {
  const tc = (k, v) => t(`coord.c.${k}`, v), n = ++count, size = (b) => sizeOf(b, lang());
  const w = frame({ t, title: tc('title'), opener, onClose });
  w.d.classList.add('cb-care');
  const error = h('p', { cls: 'cb-error', attrs: { role: 'alert', hidden: true } });
  const fail = (e) => { setText(error, said(t, 'c', e, 'busy')); error.hidden = false; };

  function list(p) {
    let choice = 'all', busy = false;
    const rows = p.list.map((x) => {
      const i = h('input', { attrs: { type: 'checkbox', disabled: x.locked, 'aria-label': x.name }, on: { change: () => { choice = 'custom'; radios.custom.checked = true; follow(); } } });
      return { x, i, el: h('li', { cls: x.locked ? 'is-locked' : '' }, h('label', {}, i, h('b', { text: x.name }), h('span', { cls: 'cb-muted', text: size(x.size) }), h('span', { cls: `cb-chip${x.keep ? '' : ' is-warn'}`, text: tc(x.keep ? 'keep' : 'drop') })),
        h('span', { text: tc(`why.${x.why}`) }), h('code', { cls: 'cb-muted', text: x.path })) };
    });
    const radios = {};
    const pick = (k) => { radios[k] = h('input', { attrs: { type: 'radio', name: `cbTidy${n}` }, on: { change: () => { choice = k; if (k !== 'custom') { const on = new Set(ticksOf(k, p.list)); for (const r of rows) r.i.checked = on.has(r.x.name); } follow(); } } }); return h('label', { cls: 'cb-check' }, radios[k], h('span', { text: tc(`choice.${k}`) })); };
    const choices = h('div', { cls: 'cb-btnrow', attrs: { role: 'radiogroup', 'aria-label': tc('choices') } }, ['all', 'useful', 'custom'].map(pick));
    const sum = h('p', { attrs: { role: 'status' } });
    const over = h('input', { attrs: { type: 'checkbox' }, on: { change: () => follow() } });
    const go = button('', async () => {
      const ticked = rows.filter((r) => r.i.checked).map((r) => ({ name: r.x.name, stamp: r.x.stamp ?? '' }));
      if (busy) return;
      const locked = [...w.d.querySelectorAll('input, .cb-formfoot button, footer button')].filter((e) => !e.disabled);
      busy = true; locked.forEach((e) => { e.disabled = true; });
      try { result(await api.tidy(card.docs, ticked), p); } catch (e) { busy = false; locked.forEach((x) => { x.disabled = false; }); follow(); fail(e); }
    }, 'is-danger');
    const follow = () => {
      const on = rows.filter((r) => r.i.checked), bytes = on.reduce((a, r) => a + r.x.size, 0);
      setText(sum, on.length ? tc('sum', { n: on.length, size: size(bytes) }) : tc('sumNone'));
      setText(go, tc('go', { n: on.length })); go.disabled = !on.length || !over.checked; error.hidden = true;
    };
    const could = p.list.filter((x) => !x.keep);
    w.body.replaceChildren(h('p', { cls: 'cb-hint', text: tc(could.length ? 'hint' : 'nothing', { n: could.length, size: size(could.reduce((a, x) => a + x.size, 0)) }) }), choices,
      h('ul', { cls: 'cb-tidy' }, rows.map((r) => r.el)), p.others ? h('p', { cls: 'cb-hint', text: tc('others', { n: p.others }) }) : null, h('p', { cls: 'cb-hint', text: tc('bin') }));
    w.foot.replaceChildren(error, h('div', { cls: 'cb-care-ok' }, sum, h('label', { cls: 'cb-check' }, over, h('span', { text: tc('over') }))), button(tc('keepAll'), w.close), go);
    radios.all.checked = true; follow(); radios.all.focus();
  }
  function result(out, p) {
    const done = out.filter((o) => o.result === 'done'), kept = out.filter((o) => o.result !== 'done');
    const freed = p.list.filter((x) => done.some((o) => o.name === x.name)).reduce((a, x) => a + x.size, 0);
    const text = h('p', { attrs: { role: 'status', tabindex: -1 }, text: tc('done', { n: done.length, size: size(freed) }) });
    w.body.replaceChildren(...[text, kept.length ? h('div', { cls: 'cb-found' }, h('b', {}, icon('warn'), tc('left', { n: kept.length })), h('ul', {}, kept.map((o) => h('li', { text: `${o.name} : ${tc(`out.${o.result}`)}` })))) : null].filter(Boolean));
    w.foot.replaceChildren(...[kept.some((o) => o.result === 'changed') ? button(tc('again'), load) : null, button(t('coord.close'), w.close)].filter(Boolean));
    text.focus();
  }
  function load() {
    w.body.replaceChildren(h('p', { cls: 'cb-hint', text: t('coord.b.opening') }));
    w.foot.replaceChildren(error);
    api.papers(card.docs).then((p) => { if (w.d.isConnected) list(p); }, (e) => { w.body.replaceChildren(h('p', { cls: 'cb-hint', attrs: { role: 'alert' }, text: said(t, 'c', e, 'busy') })); w.foot.replaceChildren(button(t('coord.close'), w.close)); });
  }
  load();
  return w.d;
}
