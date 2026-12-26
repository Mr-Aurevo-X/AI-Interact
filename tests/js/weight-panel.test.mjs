import test from 'node:test';
import assert from 'node:assert/strict';
import { roundTokens, partsOf, adviceOf, weightModel, shortPath } from '../../ui/weight-panel.js';

const f = (part, tokens, lines = 10, cutLines = 0) => ({ path: `C:\\P\\${part}\\CLAUDE.md`, part, tokens, lines, cutLines });
const p = (slug, files) => ({ slug, label: slug, tokens: files.reduce((n, x) => n + x.tokens, 0), files });

test('an estimate keeps two significant digits', () => {
  assert.deepEqual([0, 7, 94, 128, 4567, 12999].map(roundTokens), [0, 7, 94, 130, 4600, 13000]);
  assert.equal(roundTokens(undefined), 0);
});
test('parts are summed in loading order, empty ones left out', () => {
  assert.deepEqual(partsOf(p('a', [f('memory', 5), f('global', 3), f('global', 4)])), [{ part: 'global', tokens: 7 }, { part: 'memory', tokens: 5 }]);
});
test('advice: an index that is cut, an instruction file over 200 lines', () => {
  assert.deepEqual(adviceOf(f('memory', 9, 260, 60)), { key: 'weight.cut', n: 60 });
  assert.deepEqual(adviceOf(f('project', 9, 201)), { key: 'weight.long', n: 201 });
  assert.equal(adviceOf(f('project', 9, 200)), null);
  assert.equal(adviceOf(f('memory', 9, 200)), null);
});
test('the model sorts projects, finds the shared weight and drops empty projects', () => {
  const m = weightModel([p('light', [f('global', 10)]), p('empty', []), p('heavy', [f('global', 10), f('project', 30, 300)])]);
  assert.deepEqual(m.projects.map((x) => [x.slug, x.advice]), [['heavy', 1], ['light', 0]]);
  assert.deepEqual([m.shared, m.max], [10, 40]);
  assert.deepEqual(weightModel(null), { shared: 0, projects: [], max: 0 });
});
test('short path', () => assert.equal(shortPath('C:\\Projects\\app\\CLAUDE.md'), 'app/CLAUDE.md'));
