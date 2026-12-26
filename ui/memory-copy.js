// "Take the memory to another PC" (Settings): copies every memory and instruction file into a folder or a USB stick.
// The backend only reads Claude's data and never overwrites a copy. Dynamic text goes through textContent.
import { cleanPathInput } from './settings-view.js';

const KEY = 'aiinteract.copyFolder.v1';
const two = (n) => String(n).padStart(2, '0');

/** Local date and time, for the name of the folder: 2026-12-25_2130. */
export const stampOf = (d) => `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())}_${two(d.getHours())}${two(d.getMinutes())}`;

/** 734 KB, 1.2 MB. */
export function sizeText(bytes, lang = 'en') {
  const kb = bytes / 1024, big = kb >= 1000;
  const n = (big ? kb / 1024 : Math.max(1, kb)).toLocaleString(lang === 'fr' ? 'fr-FR' : 'en-US', { maximumFractionDigits: big ? 1 : 0 });
  return `${n} ${lang === 'fr' ? (big ? 'Mo' : 'Ko') : big ? 'MB' : 'KB'}`;
}

/** What the copy holds, one sentence. */
export const doneText = (r, t, lang) => [t('copy.memories', { n: r.memories }), t('copy.projects', { n: r.projects }), t('copy.rules', { n: r.instructions }), ...(r.links ? [t('copy.links', { n: r.links })] : []), sizeText(r.bytes, lang)].join(' · ');

/** deps: { invoke, t, lang(), why(error), copy(text) -> promise, toast(text, isError) } */
export function createMemoryCopy(root, deps) {
  const { invoke } = deps;
  const t = (k, v) => deps.t(k, v);
  const el = (tag, cls, text) => { const e = document.createElement(tag); if (cls) e.className = cls; if (text != null) e.textContent = text; return e; };
  let usb = [], busy = false, result = null, error = null, folder = '';
  try { folder = localStorage.getItem(KEY) ?? ''; } catch { /* storage unavailable */ }

  async function go() {
    folder = cleanPathInput(folder);
    if (busy || !folder) return;
    busy = true; result = null; error = null;
    render();
    try {
      result = await invoke('copy_memory', { folder, stamp: stampOf(new Date()), note: t('copy.note') });
      try { localStorage.setItem(KEY, folder); } catch { /* not kept */ }
    } catch (e) { error = e; }
    busy = false;
    render();
  }
  function button(cls, text, onClick, title) {
    const b = el('button', cls, text);
    b.type = 'button';
    if (title) b.title = title;
    b.addEventListener('click', onClick);
    return b;
  }
  function render() {
    const form = el('form', 'mc-set-form');
    const input = el('input');
    Object.assign(input, { type: 'text', value: folder, placeholder: t('copy.ph'), autocomplete: 'off', spellcheck: false, disabled: busy });
    input.setAttribute('aria-label', t('copy.ph'));
    input.addEventListener('input', () => { folder = input.value; });
    const ok = el('button', 'mc-btn is-accent', t(busy ? 'copy.busy' : 'copy.go'));
    ok.type = 'submit';
    ok.disabled = busy;
    form.append(input, ok);
    form.addEventListener('submit', (e) => { e.preventDefault(); go(); });
    const out = [el('p', 'mc-hint', t('copy.hint')), form];
    if (usb.length) {
      const row = el('div', 'mc-act-row');
      row.append(...usb.map((d) => { const b = button('mc-btn', t('copy.usb', { x: d }), () => { folder = d; render(); }); b.disabled = busy; return b; }));
      out.push(row);
    }
    const state = el('div', 'mc-copy-state');
    state.setAttribute('role', 'status');
    if (error != null) state.append(el('p', 'mc-set-error', deps.why(error)));
    if (result) {
      const where = el('p', 'mc-copy-path', result.folder), row = el('div', 'mc-act-row');
      row.append(button('mc-btn', t('copy.open'), () => invoke('open_memory_copy').catch((e) => deps.toast(deps.why(e), true))),
        button('mc-btn', t('copy.ask'), () => deps.copy(t('copy.askText')).then(() => deps.toast(t('copy.asked')), () => deps.toast(t('copy.noClip'), true)), t('copy.askTitle')));
      state.append(el('p', 'mc-copy-ok', t('copy.done')), el('p', null, doneText(result, t, deps.lang())), where);
      if (result.skipped.length) {
        const d = el('details', 'mc-copy-skipped');
        d.append(el('summary', null, t('copy.skipped', { n: result.skipped.length })), ...result.skipped.map((p) => el('p', 'mc-copy-path', p)));
        state.append(d);
      }
      state.append(row);
    }
    out.push(state, el('p', 'mc-hint', t('copy.private')));
    root.replaceChildren(...out);
  }
  render();
  return {
    /** The page is opened: look again for USB sticks. */
    async open() {
      const next = await invoke('list_usb').catch(() => []);
      if (JSON.stringify(next) === JSON.stringify(usb)) return;
      usb = next;
      if (!root.contains(document.activeElement)) render();
    },
    refresh: render,   // language changed
  };
}
