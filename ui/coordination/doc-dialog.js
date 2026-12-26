// Two windows of the board: one document as it is on the disk, and the whole of what an AI without access to the disk needs.
// Both list what is sensitive before anything is copied. The text comes from the backend by a key and a name, never by a path.
import { foundIn, outsideDocs, outsideText } from './board-model.js';
import { h, icon, setText } from './dom.js';

let count = 0;

export function frame({ t, title, opener, onClose }) {
  const id = `cbDoc${++count}`;
  const body = h('div', { cls: 'cb-doc-body' }), foot = h('footer');
  const close = () => d.close();
  const d = h('dialog', { cls: 'cb-dialog cb-doc', attrs: { 'aria-labelledby': id }, on: { close: () => { d.remove(); onClose(); (opener?.isConnected ? opener : document.querySelector(`[data-fk="${CSS.escape(opener?.dataset?.fk ?? '')}"]`))?.focus?.(); } } },
    h('header', {}, h('h2', { text: title, attrs: { id } }), h('button', { cls: 'cb-btn cb-iconbtn', attrs: { type: 'button', 'aria-label': t('coord.close') }, on: { click: close } }, icon('cross'))), body, foot);
  document.body.append(d);
  d.showModal();
  return { d, body, foot, close };
}

/** The sensitive things found, in words, or the sentence that nothing was recognised (which proves nothing). */
function warning(t, list, several) {
  if (!list.length) return h('p', { cls: 'cb-hint', text: t('coord.b.found.none') });
  const place = (w) => { const at = w.lines.length ? t('coord.b.found.lines', { list: w.lines.slice(0, 8).join(', ') }) : ''; return [several && w.name, at].filter(Boolean).join(' '); };
  return h('div', { cls: 'cb-found', attrs: { role: 'alert' } }, h('b', {}, icon('warn'), t('coord.b.found.title')),
    h('ul', {}, list.map((f) => h('li', { text: `${t(`coord.b.found.${f.kind}`, { n: f.count })} (${f.where.map(place).filter(Boolean).join(' ; ')})` }))));
}

const reason = (t, e) => { const k = `coord.b.err.${e}`; return t(k) === k ? t('coord.b.err.busy') : t(k); };

function fill(w, { t, toast, text, found, several, extra = null }) {
  const area = h('textarea', { attrs: { readonly: true, spellcheck: 'false', 'aria-label': t('coord.b.content') } });
  area.value = text;
  const said = h('span', { cls: 'cb-hint', attrs: { role: 'status' } });
  const go = h('button', { cls: 'cb-btn is-go', attrs: { type: 'button' }, text: t(found.length ? 'coord.b.copyAnyway' : 'coord.b.copyAll'), on: { click: async () => {
    let ok = false;
    try { await navigator.clipboard.writeText(text); ok = true; } catch (_) { area.focus(); area.select(); }
    setText(said, t(ok ? 'coord.b.copied' : 'coord.b.copyFail')); if (!ok) toast(t('coord.b.copyFail'), true);
  } } });
  w.body.replaceChildren(warning(t, found, several), area);
  w.foot.replaceChildren(said, ...[extra].flat().filter(Boolean), go);
  area.focus(); area.setSelectionRange(0, 0); area.scrollTop = 0;
}

export function openDoc({ t, api, toast, card, name, opener, onClose = () => {} }) {
  const w = frame({ t, title: name, opener, onClose });
  const show = h('button', { cls: 'cb-btn', attrs: { type: 'button' }, text: t('coord.b.show'), on: { click: () => api.showDoc(card.docs, name).catch((e) => toast(reason(t, e), true)) } });
  w.body.append(h('p', { cls: 'cb-hint', text: t('coord.b.opening') }));
  api.readDoc(card.docs, name).then((d) => { if (w.d.isConnected) fill(w, { t, toast, text: d.text, found: foundIn([d]), several: false, extra: show }); },
    (e) => { w.body.replaceChildren(h('p', { cls: 'cb-hint', attrs: { role: 'alert' }, text: reason(t, e) })); w.foot.replaceChildren(show); });
  return w.d;
}

export function openOutside({ t, api, toast, card, member, opener, onClose = () => {} }) {
  const w = frame({ t, title: t('coord.b.outsideFor', { name: member.name }), opener, onClose });
  w.body.append(h('p', { cls: 'cb-hint', text: t('coord.b.opening') }));
  const names = outsideDocs(card, member);
  // One document that cannot be read stops it all: the AI would work on half of its instructions without knowing.
  Promise.all(names.map((n) => api.readDoc(card.docs, n))).then((docs) => { if (w.d.isConnected) fill(w, { t, toast, text: outsideText(member, docs), found: foundIn(docs), several: true }); },
    (e) => { w.body.replaceChildren(h('p', { cls: 'cb-hint', attrs: { role: 'alert' }, text: reason(t, e) })); });
  return w.d;
}
