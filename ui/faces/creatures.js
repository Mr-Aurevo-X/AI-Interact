// Pixel-art creature definitions (20x20 grid).
// Palette tones: [outline, lower shade, fill, shade spot, highlight].
const ROUND = [[7, 12], [5, 14], [4, 15], [3, 16], [3, 16], [3, 16], [3, 16], [3, 16], [4, 15], [5, 14]];

export const CREATURES = {
  blob: {
    name: 'Blob',
    pal: ['#8a3b22', '#c96442', '#d97a4e', '#ec9d67', '#f7c38f'],
    rows: ROUND, feet: true,
  },
  robot: {
    name: 'Robot',
    pal: ['#27344a', '#56708f', '#7f98b4', '#a9c0d8', '#e2eefa'],
    rows: [[5, 14], [4, 15], [4, 15], [4, 15], [4, 15], [4, 15], [4, 15], [4, 15], [4, 15], [5, 14]], feet: true,
    extras(px, y0, T, state, pal) {
      px(9, y0 - 3, pal[0], 2, 2);                                   // antenna stalk
      const lamp = { think: '#fff0a0', run: '#ffd27a', error: '#ff5a4a', wait: '#f7c38f', done: '#fff1cf', sleep: '#3a4658' }[state] || '#9fd8ff';
      const on = state === 'wait' || state === 'think' ? Math.floor(T * 4) % 2 === 0 : true;
      px(9, y0 - 4, on ? lamp : pal[0], 2, 1);
      px(3, y0 + 4, pal[0], 1, 3); px(16, y0 + 4, pal[0], 1, 3);    // ear bolts
    },
    mouth(px, Y, state, E, pal) { if (state === 'idle' || state === 'read' || state === 'run' || state === 'sleep') px(8, Y + 4, pal[0], 4); },
  },
  ghost: {
    name: 'Ghost',
    pal: ['#5b4a86', '#a796d6', '#cbbff0', '#ddd4f8', '#ffffff'],
    rows: [[7, 12], [5, 14], [4, 15], [3, 16], [3, 16], [3, 16], [3, 16], [3, 16], [3, 16], [3, 16]],
    float: true, wavy: true,
  },
  cat: {
    name: 'Cat',
    pal: ['#7a2f4b', '#b85c7d', '#de86a3', '#f0adc3', '#ffe0ea'],
    rows: ROUND, feet: true,
    behind(px, y0, T, state, pal) {                                    // tail, drawn behind the body
      const k = state === 'sleep' ? 0 : Math.round(Math.sin(T * (state === 'run' ? 8 : 2.5)));
      px(17, y0 + 8, pal[0], 1, 1); px(18, y0 + 7, pal[0]); px(18, y0 + 6, pal[0]); px(18 + k, y0 + 5, pal[0]); px(18 + k, y0 + 4, pal[1]);
    },
    extras(px, y0, T, state, pal) {                                    // ears + whiskers
      px(5, y0 - 2, pal[0], 1, 2); px(6, y0 - 1, pal[0]); px(6, y0 - 2, pal[3]);
      px(14, y0 - 2, pal[0], 1, 2); px(13, y0 - 1, pal[0]); px(13, y0 - 2, pal[3]);
      px(5, y0 - 3, pal[0]); px(14, y0 - 3, pal[0]);
      px(1, y0 + 6, pal[4], 2); px(17, y0 + 6, pal[4], 2);
    },
  },
};
