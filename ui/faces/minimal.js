import { PAL, STATE_PAL, SVG_NS } from './palettes.js';

// Per state: arc length (fraction of the ring), arc spin period (s), dot [cx, cy, r], breathing speed/scale.
export const MINIMAL_STATES = {
  idle:  { arc: 0,   rs: 0,   dot: [50, 50, 9],  sp: 3.2, sc: 1.10 },
  think: { arc: .3,  rs: 1.4, dot: [55, 45, 9],  sp: 1.0, sc: 1.20 },
  read:  { arc: .2,  rs: 3.2, dot: [50, 57, 8],  sp: 2.4, sc: 1.05 },
  write: { arc: .5,  rs: 2.2, dot: [45, 57, 7],  sp: 1.6, sc: 1.08 },
  run:   { arc: .25, rs: .7,  dot: [50, 50, 10], sp: .8,  sc: 1.18 },
  error: { arc: 0,   rs: 0,   dot: [50, 52, 9],  sp: 3,   sc: 1.0, flick: 1 },
  done:  { arc: 1,   rs: 0,   dot: [50, 50, 12], sp: 2.6, sc: 1.08 },
  wait:  { arc: 0,   rs: 0,   dot: [50, 50, 11], sp: 1.6, sc: 1.15, pulse: 1 },
  sleep: { arc: 0,   rs: 0,   dot: [50, 54, 5],  sp: 5,   sc: 1.03 },
};

export function createMinimalFace(host) {
  const svg = document.createElementNS(SVG_NS, 'svg');
  svg.setAttribute('viewBox', '0 0 100 100');
  const C = 2 * Math.PI * 36;
  svg.innerHTML = `
    <circle class="pulse" cx="50" cy="50" r="40" fill="none" stroke="#f7c38f" stroke-width="3"/>
    <circle class="base" cx="50" cy="50" r="36" fill="none" stroke-width="5"/>
    <circle class="arc" cx="50" cy="50" r="36" fill="none" stroke-width="5" stroke-linecap="round" stroke-dasharray="0 ${C}"/>
    <g class="dotp"><circle class="dot" cx="50" cy="50" r="9"/></g>`;
  host.append(svg);
  return {
    set(key) {
      const s = MINIMAL_STATES[key] || MINIMAL_STATES.idle, pal = PAL[STATE_PAL[key] || 'warm'];
      svg.setAttribute('class', 'mini-v' + (s.flick ? ' flick' : ''));
      svg.style.setProperty('--sp', s.sp + 's'); svg.style.setProperty('--sc', s.sc);
      const base = svg.querySelector('.base'), arc = svg.querySelector('.arc'), dot = svg.querySelector('.dot');
      base.setAttribute('stroke', key === 'done' ? pal[3] : pal[1]); base.style.opacity = key === 'sleep' ? .5 : .55;
      arc.setAttribute('stroke', pal[4]);
      arc.setAttribute('stroke-dasharray', `${C * s.arc} ${C}`);
      arc.style.setProperty('--rs', (s.rs || 1) + 's'); arc.style.animationPlayState = s.rs ? 'running' : 'paused';
      dot.setAttribute('cx', s.dot[0]); dot.setAttribute('cy', s.dot[1]); dot.setAttribute('r', s.dot[2]);
      dot.setAttribute('fill', pal[4]); dot.style.opacity = key === 'sleep' ? .6 : 1;
      svg.querySelector('.pulse').style.display = s.pulse ? '' : 'none';
    },
    dispose() { svg.remove(); },
  };
}
