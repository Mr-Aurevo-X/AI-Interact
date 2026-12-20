import { PAL, STATE_PAL, SVG_NS } from './palettes.js';

// Per state: breathing speed (s), breathing scale, eye offset, eye radius, and flags.
export const SPHERE_STATES = {
  idle:  { sp: 3.2, sc: 1.06, eye: [0, 0],   ry: 14 },
  think: { sp: 1.2, sc: 1.12, eye: [10, -10], ry: 11 },
  read:  { sp: 2.4, sc: 1.04, eye: [0, 8],   ry: 8, scan: 1 },
  write: { sp: 1.8, sc: 1.05, eye: [-6, 8],  ry: 7 },
  run:   { sp: 0.9, sc: 1.08, eye: [0, 0],   ry: 12 },
  error: { sp: 3.0, sc: 1.02, eye: [0, 4],   ry: 12, flick: 1 },
  done:  { sp: 2.6, sc: 1.08, eye: [0, 0],   happy: 1 },
  wait:  { sp: 1.8, sc: 1.10, eye: [0, 0],   ry: 16, ring: 1 },
  sleep: { sp: 5.0, sc: 1.03, eye: [0, 0],   ry: 14, sleep: 1 },
};

export function createSphereFace(host) {
  const svg = document.createElementNS(SVG_NS, 'svg');
  svg.setAttribute('viewBox', '0 0 300 300');
  svg.innerHTML = `
    <circle class="ring" cx="150" cy="150" r="140" fill="none" stroke="#f7c38f" stroke-width="5" opacity="0"/>
    <g class="float">
      <circle class="lay" cx="150" cy="150" r="138" opacity=".18"/>
      <circle class="lay" cx="150" cy="150" r="120" opacity=".35" style="animation-delay:.2s"/>
      <circle class="lay" cx="150" cy="150" r="104"/>
      <circle class="lay" cx="150" cy="158" r="74" style="animation-delay:.4s"/>
      <circle class="lay" cx="150" cy="164" r="44" style="animation-delay:.6s"/>
      <ellipse cx="108" cy="98" rx="28" ry="15" fill="#fff4e8" opacity=".2" transform="rotate(-30 108 98)"/>
      <g class="eyes"><g class="eyesInner">
        <ellipse class="eye" cx="122" cy="146" rx="9" ry="14" fill="#2a1d16"/>
        <ellipse class="eye" cx="178" cy="146" rx="9" ry="14" fill="#2a1d16"/>
        <path class="hap" d="M112 150Q122 136 132 150M168 150Q178 136 188 150" fill="none" stroke="#2a1d16" stroke-width="5" stroke-linecap="round" opacity="0"/>
        <path class="zz" d="M113 148Q122 155 131 148M169 148Q178 155 187 148" fill="none" stroke="#2a1d16" stroke-width="4" stroke-linecap="round" opacity="0"/>
      </g></g>
    </g>`;
  host.append(svg);
  return {
    set(key) {
      const s = SPHERE_STATES[key] || SPHERE_STATES.idle;
      const pal = PAL[STATE_PAL[key] || 'warm'];
      svg.querySelectorAll('.lay').forEach((l, i) => l.setAttribute('fill', pal[i]));
      svg.style.setProperty('--sp', s.sp + 's'); svg.style.setProperty('--sc', s.sc);
      svg.setAttribute('class', ['orb', s.flick && 'flick', s.scan && 'scan', s.sleep && 'sleep'].filter(Boolean).join(' '));
      svg.querySelector('.eyes').style.transform = `translate(${s.eye[0]}px, ${s.eye[1]}px)`;
      svg.querySelectorAll('.eye').forEach((e) => { e.setAttribute('ry', s.ry || 14); e.style.opacity = s.happy || s.sleep ? 0 : 1; });
      svg.querySelector('.hap').setAttribute('opacity', s.happy ? 1 : 0);
      svg.querySelector('.zz').setAttribute('opacity', s.sleep ? 1 : 0);
      svg.querySelector('.ring').style.display = s.ring ? '' : 'none';
    },
    dispose() { svg.remove(); },
  };
}
