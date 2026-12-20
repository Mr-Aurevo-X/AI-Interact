// Shared palettes for the SVG faces (sphere, minimal).
// Tones: [outline, lower shade, fill, shade spot, highlight].
export const PAL = {
  warm:   ['#c96442', '#c96442', '#d97a4e', '#ec9d67', '#f7c38f'],
  bright: ['#d9773f', '#e0864a', '#ef9a57', '#f8bb76', '#fff0c8'],
  run:    ['#c9703a', '#d27f42', '#e2934c', '#f0b066', '#fbd49a'],
  red:    ['#8f2f2a', '#a3352d', '#b8463a', '#d0624f', '#e88a70'],
  gold:   ['#d98a44', '#e39a52', '#f0b061', '#f8cf88', '#fff1cf'],
  dim:    ['#4a2a20', '#5a3326', '#6e3f2e', '#83503a', '#9a6448'],
};
export const STATE_PAL = { idle: 'warm', think: 'bright', read: 'warm', write: 'bright', run: 'run', error: 'red', done: 'gold', wait: 'warm', sleep: 'dim' };
export const SVG_NS = 'http://www.w3.org/2000/svg';
