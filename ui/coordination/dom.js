// Small DOM helpers of the Coordination view. Text only ever goes through textContent / attributes, never innerHTML.
const SVG = 'http://www.w3.org/2000/svg';
const ICONS = {
  hand: 'M5 8V4.2a1 1 0 0 1 2 0V7m0-3.6a1 1 0 0 1 2 0V7m0-2.8a1 1 0 0 1 2 0V8m0-1.4a1 1 0 0 1 2 0V10a4.5 4.5 0 0 1-4.5 4.5c-2 0-3-1-3.9-2.6L3 9.4a1 1 0 0 1 1.7-1L5 9',
  play: 'M5 3.5v9l7-4.5z', eye: 'M1.5 8S4 3.8 8 3.8 14.5 8 14.5 8 12 12.2 8 12.2 1.5 8 1.5 8zM8 9.8a1.8 1.8 0 1 0 0-3.6 1.8 1.8 0 0 0 0 3.6z',
  stop: 'M5.4 1.8h5.2l3.6 3.6v5.2l-3.6 3.6H5.4l-3.6-3.6V5.4zM5 8h6', circle: 'M8 14A6 6 0 1 0 8 2a6 6 0 0 0 0 12z', check: 'M3 8.5l3.2 3.2L13 4.8',
  cross: 'M4 4l8 8M12 4l-8 8', help: 'M5.8 6a2.2 2.2 0 1 1 3.2 2c-.7.4-1 .8-1 1.6M8 12v.2M8 14.8A6.8 6.8 0 1 0 8 1.2a6.8 6.8 0 0 0 0 13.6z',
  warn: 'M8 2l6.5 11.5h-13zM8 6.5v3.2M8 11.6v.2', lock: 'M4 7.2h8v6H4zM5.6 7.2V5a2.4 2.4 0 0 1 4.8 0v2.2', file: 'M4 1.8h5l3 3v9.4H4zM9 1.8v3h3',
  doc: 'M3.5 1.8h9v12.4h-9zM5.8 5h4.4M5.8 8h4.4M5.8 11h2.6', calc: 'M2.5 6c1.8-2 3.6-2 5.5 0s3.7 2 5.5 0M2.5 11c1.8-2 3.6-2 5.5 0s3.7 2 5.5 0',
  back: 'M10 3L5 8l5 5', send: 'M2 8l12-5.5L10.5 14 7.5 9.2zM7.5 9.2L14 2.5', plus: 'M8 3v10M3 8h10',
};

/** Inline SVG icon (decorative). */
export function icon(name) {
  const s = document.createElementNS(SVG, 'svg');
  const p = document.createElementNS(SVG, 'path');
  s.setAttribute('viewBox', '0 0 16 16');
  s.setAttribute('class', 'cb-ic');
  s.setAttribute('aria-hidden', 'true');
  p.setAttribute('d', ICONS[name] ?? ICONS.circle);
  s.append(p);
  return s;
}

/** Element: `h('button', { cls, text, attrs, on, dataset }, ...children)`; null children are skipped. */
export function h(tag, props = {}, ...kids) {
  const e = document.createElement(tag);
  if (props.cls) e.className = props.cls;
  if (props.text != null) e.textContent = props.text;
  for (const [k, v] of Object.entries(props.attrs ?? {})) if (v !== false && v != null) e.setAttribute(k, v === true ? '' : String(v));
  for (const [k, v] of Object.entries(props.dataset ?? {})) e.dataset[k] = v;
  for (const [k, v] of Object.entries(props.on ?? {})) e.addEventListener(k, v);
  for (const k of kids.flat()) if (k != null && k !== false) e.append(k);
  return e;
}

/** Assign text only when it changes (keeps the DOM untouched between identical refreshes). */
export function setText(e, text) {
  if (e.textContent !== text) e.textContent = text;
}
