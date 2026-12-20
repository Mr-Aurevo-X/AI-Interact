import { CREATURES } from './creatures.js';
import { createPixelFace } from './pixel.js';
import { createSphereFace } from './sphere.js';
import { createMinimalFace } from './minimal.js';

export const STATES = ['idle', 'think', 'read', 'write', 'run', 'error', 'done', 'wait', 'sleep'];

const pixel = (def) => ({ name: def.name, create: (host) => createPixelFace(host, def) });

export const FACES = {
  blob: pixel(CREATURES.blob),
  robot: pixel(CREATURES.robot),
  ghost: pixel(CREATURES.ghost),
  cat: pixel(CREATURES.cat),
  sphere: { name: 'Sphere', create: createSphereFace },
  minimal: { name: 'Minimal', create: createMinimalFace },
};

/** Mount a face (unknown key mounts blob). Returns { key, set(state, subagents), dispose() }. */
export function mountFace(host, key) {
  const k = Object.hasOwn(FACES, key) ? key : 'blob';
  host.classList.add('face');
  host.replaceChildren();
  const impl = FACES[k].create(host);
  const sats = document.createElement('div'); sats.className = 'sats'; host.append(sats);
  let n = -1;
  return {
    key: k,
    set(state, subagents = 0) {
      impl.set(state);
      if (subagents !== n) {
        n = subagents;
        sats.replaceChildren(...Array.from({ length: n }, (_, i) => {
          const d = document.createElement('i'); const a = (i / Math.max(n, 1)) * Math.PI * 2;
          d.style.left = 50 + Math.cos(a) * 50 + '%'; d.style.top = 50 + Math.sin(a) * 50 + '%'; return d;
        }));
      }
    },
    dispose() { impl.dispose?.(); host.replaceChildren(); },
  };
}

export const normFolder = (f) => String(f ?? '').replace(/\\/g, '/').toLowerCase().replace(/\/+$/, '');

/** Face key for a project folder: per-folder choice, else the default, else blob. */
export function faceFor(folder, settings) {
  const s = settings || {};
  const f = normFolder(folder);
  const stored = (f && s.faces && Object.hasOwn(s.faces, f) ? s.faces[f] : undefined) ?? s.defaultFace;
  return typeof stored === 'string' && Object.hasOwn(FACES, stored) ? stored : 'blob';
}
