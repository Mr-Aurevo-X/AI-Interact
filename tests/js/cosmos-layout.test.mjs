import test from 'node:test';
import assert from 'node:assert/strict';
import { isScratchSlug, constellationGroups, SCRATCH_LABEL } from '../../ui/engine/cosmos-layout.js';

const dist = (a, b) => Math.hypot(a.x - b.x, a.y - b.y, a.z - b.z);
const SCR = 'C--Users-demo-AppData-Local-Claude-Data-claude-x-scratch-workspaces-aaaa-bbbb-scratch-2026-12-19-1';

test('groups: one constellation per project folder, temporary session folders merged into one', () => {
  assert.ok(isScratchSlug(SCR) && isScratchSlug(SCR.toLowerCase()) && !isScratchSlug('D--Demo'));
  const projects = [
    { slug: 'D--Demo', label: 'Demo', count: 5 },
    { slug: SCR + 'a', label: 'scratch-a', count: 1 },
    { slug: 'D--Demo-Forge', label: 'Forge', count: 2 },
    { slug: SCR + 'b', label: 'scratch-b', count: 3 },
  ];
  const { groups, of } = constellationGroups(projects);
  assert.equal(groups.length, 3);
  assert.deepEqual(groups.map((g) => g.label), ['Demo', SCRATCH_LABEL, 'Forge']);
  const s = groups[1];
  assert.ok(s.scratch);
  assert.deepEqual(s.members, [1, 3]);
  assert.equal(s.count, 4);
  assert.equal(s.primary, 3, 'the member with the most memories opens the galaxy');
  assert.deepEqual(of[1], { group: 1, sub: 0, subs: 2 });
  assert.deepEqual(of[3], { group: 1, sub: 1, subs: 2 });
  assert.deepEqual(of[2], { group: 2, sub: 0, subs: 1 });
  assert.equal(constellationGroups([]).groups.length, 0);
});

test('names: projects with memories always, empty ones on hover, while worked on, or close up', async () => {
  const { nameShown, NEAR_NAME } = await import('../../ui/engine/cosmos-layout.js');
  assert.equal(nameShown({ empty: false, d: 5000, dCentre: 900 }), true);
  assert.equal(nameShown({ empty: true, d: 900, dCentre: 1000 }), false, 'overview: a quiet shape');
  assert.equal(nameShown({ empty: true, hovered: true, d: 900, dCentre: 1000 }), true);
  assert.equal(nameShown({ empty: true, worked: true, d: 900, dCentre: 1000 }), true);
  assert.equal(nameShown({ empty: true, d: NEAR_NAME - 1, dCentre: 100 }), true, 'close up');
  assert.equal(nameShown({ empty: true, d: 300, dCentre: 700 }), true, 'zoomed onto it, the brain behind');
  assert.equal(nameShown({ empty: true, d: 600, dCentre: 700 }), false);
});
