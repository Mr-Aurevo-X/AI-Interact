// The window "Start a coordination": a form on the left, the first message for the lead AI on the right. It shows exactly what is
// copied. Nothing is created or sent: the clipboard is written on the Copy click only, and never read.
import { mountFace } from '../faces/catalog.js';
import { h, icon, setText } from './dom.js';
import { KNOWN_AIS, LEVELS, addMember, baseName, cleanPath, composeStart, levelOf, newDraft, problems, removeMember, suggestLevel } from './start.js';

const FACE = { Claude: 'blob', Codex: 'robot', Gemini: 'ghost', Muse: 'cat' };
let count = 0;

/** Opens the window on `draft` (changed in place, so that closing loses nothing). `config`: the coordination settings, or null.
 *  Returns the <dialog>; focus goes back to `opener` when it closes. */
export function openStart({ host, t, api, draft, config = null, opener, onClose = () => {} }) {
  const n = ++count, ids = (x) => `cbNew${n}-${x}`, tn = (k, v) => t(`coord.new.${k}`, v);
  const options = { ownerName: config?.ownerName ?? '', root: config?.root ?? '' };
  const projects = (config?.projects ?? []).filter((p) => !p.private);   // the name of a private project is never offered
  let faces = [], errorOn = null;
  const button = (text, on, { cls = '', ic = null, attrs = {}, key = null } = {}) =>
    h('button', { cls: `cb-btn ${cls}`.trim(), attrs: { type: 'button', ...attrs }, dataset: key ? { fk: key } : {}, on: { click: on } }, ic ? icon(ic) : null, text);

  // ---- fields
  const input = (key, attrs = {}) => h('input', { attrs: { type: 'text', autocomplete: 'off', ...attrs }, dataset: { field: key }, on: { input: (e) => { draft[key] = e.target.value; changed(key); } } });
  const area = (key, rows, attrs = {}) => h('textarea', { attrs: { rows, ...attrs }, dataset: { field: key }, on: { input: (e) => { draft[key] = e.target.value; changed(key); } } });
  const field = (key, ctl) => h('label', { cls: 'cb-field' }, h('span', { text: tn(key) }), ctl);
  const name = input('name', { list: projects.length ? ids('projects') : null });
  const path = input('path', { spellcheck: 'false', placeholder: tn('pathP') });
  const what = area('what', 4, { placeholder: tn('whatP') });
  const notes = area('notes', 2), limits = area('limits', 2, { placeholder: tn('limitsP') }), checks = area('checks', 2, { placeholder: tn('checksP') });
  const all = { name, path, what, notes, limits, checks };
  // A project of the settings brings its folder along, as long as no other folder was given.
  let given = null;
  name.addEventListener('change', () => {
    const p = projects.find((x) => x.label === name.value.trim());
    if (p && (!cleanPath(draft.path) || draft.path === given)) { given = draft.path = path.value = p.path; changed('path'); }
  });
  const pick = button(tn('pick'), async () => {
    pick.disabled = true;
    try {
      const got = await api.chooseFolder();
      if (got) {
        draft.path = path.value = got;
        if (!draft.name.trim()) draft.name = name.value = projects.find((p) => p.path.toLowerCase() === got.toLowerCase())?.label ?? baseName(got);
        changed('path');
      }
    } catch (_) { fail(tn('pickFail'), path); } finally { pick.disabled = false; }
  });

  // ---- team
  const rows = h('div', { cls: 'cb-new-team' });
  const adds = h('div', { cls: 'cb-new-adds' }, KNOWN_AIS.map((x) => button(x, () => { addMember(draft, x); drawTeam(); changed('team'); }, { ic: 'plus', attrs: { 'aria-label': tn('add', { name: x }) } })),
    button(tn('addOther'), () => { addMember(draft); drawTeam(); changed('team'); rows.querySelector('.cb-new-ai:last-child .cb-new-name')?.focus(); }, { ic: 'plus' }));
  const shown = (m) => m.name.trim() || tn('unnamed');
  function drawTeam(focus = null) {
    for (const f of faces) f.dispose();
    faces = [];
    rows.replaceChildren(...draft.team.map((m) => {
      const face = h('div', { cls: 'cb-face', attrs: { 'aria-hidden': 'true' } });
      const f = mountFace(face, FACE[m.base] ?? 'minimal'); f.set('idle'); faces.push(f);
      const isLead = m.id === draft.lead;
      const role = h('input', { cls: 'cb-new-role', attrs: { type: 'text', autocomplete: 'off', placeholder: tn('role'), 'aria-label': tn('roleOf', { name: shown(m) }), value: m.role }, on: { input: (e) => { m.role = e.target.value; changed('team'); } } });
      const lead = button(tn(isLead ? 'lead' : 'makeLead'), () => { draft.lead = m.id; drawTeam(`lead-${m.id}`); changed('team'); }, { cls: isLead ? 'is-on' : '', key: `lead-${m.id}`, attrs: { 'aria-pressed': String(isLead), 'aria-label': tn('makeLeadOf', { name: shown(m) }) } });
      const drop = button('', () => { removeMember(draft, m.id); drawTeam(`lead-${draft.lead}`); changed('team'); }, { ic: 'cross', cls: 'cb-iconbtn', attrs: { 'aria-label': tn('remove', { name: shown(m) }), disabled: draft.team.length < 2 } });
      const who = m.custom ? h('input', { cls: 'cb-new-name', attrs: { type: 'text', autocomplete: 'off', maxlength: 40, placeholder: tn('aiName'), 'aria-label': tn('aiName'), value: m.name }, dataset: { field: `ai-${m.id}` },
        on: { input: (e) => {
          m.name = e.target.value; changed(`ai-${m.id}`);
          role.setAttribute('aria-label', tn('roleOf', { name: shown(m) })); lead.setAttribute('aria-label', tn('makeLeadOf', { name: shown(m) })); drop.setAttribute('aria-label', tn('remove', { name: shown(m) }));
        } } }) : h('b', { text: m.name });
      return h('div', { cls: 'cb-new-ai' }, face, who, role, lead, drop);
    }));
    if (focus) rows.querySelector(`[data-fk="${focus}"]`)?.focus();
  }

  // ---- level
  const why = h('p', { cls: 'cb-hint', attrs: { 'aria-live': 'polite' } });
  const levels = Object.fromEntries(LEVELS.map((l) => {
    const tag = h('em', { text: tn('suggested') });
    return [l, { tag, el: h('button', { cls: 'cb-new-lv', attrs: { type: 'button' }, on: { click: () => { draft.level = l; changed('level'); } } }, h('b', {}, tn(`lv.${l}`), tag), h('span', { text: tn(`lv.${l}T`) }), h('small', { text: tn(`lv.${l}D`) })) }];
  }));

  // ---- message
  const preview = h('textarea', { attrs: { spellcheck: 'false', 'aria-describedby': ids('hint') }, on: { input: () => { draft.text = preview.value; clearError(); showEdited(); } } });
  const title = h('h3', { attrs: { id: ids('msg') } });
  preview.setAttribute('aria-labelledby', ids('msg'));
  const edited = h('p', { cls: 'cb-new-edited', attrs: { role: 'status' } }, h('span', { text: tn('edited') }), button(tn('redo'), () => { draft.text = null; changed(null); preview.focus(); }));
  const showEdited = () => { edited.hidden = draft.text == null; };
  const error = h('p', { cls: 'cb-error', attrs: { role: 'alert', id: ids('error'), hidden: true } });
  // Said in the window itself: a toast of the page stays behind a modal window.
  const said = h('p', { cls: 'cb-hint cb-new-kept', text: tn('kept'), attrs: { role: 'status' } });
  const fieldOf = (key) => form.querySelector(`[data-field="${key}"]`) ?? adds.querySelector('button');
  function fail(text, at) {
    clearError();
    error.hidden = false; setText(error, text);
    if (at) { errorOn = at; at.setAttribute('aria-invalid', 'true'); at.setAttribute('aria-describedby', ids('error')); at.focus(); }
  }
  function clearError() { setText(said, tn('kept')); said.classList.remove('is-ok'); error.hidden = true; setText(error, ''); errorOn?.removeAttribute('aria-invalid'); errorOn?.removeAttribute('aria-describedby'); errorOn = null; }

  function changed(from) {
    const { level, why: reason } = suggestLevel(draft), chosen = levelOf(draft);
    for (const l of LEVELS) { levels[l].el.setAttribute('aria-pressed', String(l === chosen)); levels[l].el.classList.toggle('is-on', l === chosen); levels[l].tag.hidden = l !== level; }
    setText(why, tn(`why.${reason}`));
    const lead = draft.team.find((m) => m.id === draft.lead);
    setText(title, tn('preview', { name: shown(lead) }));
    if (from) clearError();
    showEdited();
    const text = draft.text ?? composeStart(draft, options);
    if (preview.value !== text) { const top = preview.scrollTop; preview.value = text; preview.scrollTop = top; }
  }
  function fill() { for (const [k, e] of Object.entries(all)) e.value = draft[k]; drawTeam(); clearError(); changed(null); }

  async function copy() {
    // A message the user rewrote is copied as it is: it no longer comes from the form.
    const [bad] = draft.text == null ? problems(draft) : [];
    if (bad) { fail(tn(bad.key), fieldOf(bad.field)); return; }
    clearError();
    let ok = false;
    try { await navigator.clipboard.writeText(preview.value); ok = true; } catch (_) {
      preview.focus(); preview.select();
      try { ok = document.execCommand('copy'); } catch (__) { ok = false; }
    }
    if (ok) { setText(said, tn('copied', { name: shown(draft.team.find((m) => m.id === draft.lead)) })); said.classList.add('is-ok'); }
    else { fail(t('coord.ho.copyFail')); preview.focus(); preview.select(); }
  }

  // ---- window
  const form = h('div', { cls: 'cb-new-form' },
    field('name', name), projects.length ? h('datalist', { attrs: { id: ids('projects') } }, projects.map((p) => h('option', { attrs: { value: p.label } }))) : null,
    h('div', { cls: 'cb-new-path' }, field('path', path), pick), field('what', what),
    h('fieldset', { cls: 'cb-new-set' }, h('legend', { text: tn('team') }), h('p', { cls: 'cb-hint', text: tn('teamHint') }), rows, adds),
    h('fieldset', { cls: 'cb-new-set' }, h('legend', { text: tn('level') }), h('div', { cls: 'cb-new-lvs' }, LEVELS.map((l) => levels[l].el)), why),
    h('details', { attrs: { open: !!(draft.notes || draft.limits || draft.checks) } }, h('summary', { text: tn('more') }), field('notes', notes), field('limits', limits), field('checks', checks)));
  const d = h('dialog', { cls: 'cb-dialog cb-new', attrs: { 'aria-labelledby': ids('title') }, on: { close: () => { for (const f of faces) f.dispose(); d.remove(); onClose(); opener?.focus?.(); } } },
    h('header', {}, h('h2', { text: tn('title'), attrs: { id: ids('title') } }), button('', () => d.close(), { ic: 'cross', cls: 'cb-iconbtn', attrs: { 'aria-label': t('coord.close') } })),
    h('div', { cls: 'cb-new-grid' }, form,
      h('section', { cls: 'cb-new-prev' }, title, h('p', { cls: 'cb-hint', text: tn('previewHint'), attrs: { id: ids('hint') } }), edited, preview)),
    h('footer', {}, error, said, button(tn('cancel'), () => d.close()),
      button(tn('reset'), () => { Object.assign(draft, newDraft()); given = null; fill(); name.focus(); }), button(tn('copy'), copy, { cls: 'is-accent' })));
  host.append(d);
  fill();
  d.showModal();
  name.focus();
  return d;
}
