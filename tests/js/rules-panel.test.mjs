import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { KINDS, ruleLabel, instructionLine, factText, stateModel, cardRules, reminderMessage } from '../../ui/rules-panel.js';
import { STRINGS, createT } from '../../ui/i18n.js';

const WHYS = ['untested', 'outside', 'touched', 'tried', 'testUnknown', 'commands', 'unreadable', 'partial', 'noFolder', 'working', 'silent'];
const result = (kind, state, why = null, more = {}) => ({ rule: { kind, project: '', name: kind === 'protect' ? 'secrets' : '' }, state, why, atMs: 0, file: null, count: 1, ...more });

test('every rule, state and reason has its words in both languages', () => {
  const keys = [...KINDS, 'protect'].flatMap((k) => [`myrules.rule.${k}`, `myrules.hint.${k}`, `myrules.line.${k}`]);
  keys.push(...WHYS.map((w) => `myrules.why.${w}`), ...['push', 'delete', 'install'].map((k) => `myrules.why.did.${k}`));
  keys.push(...['followed', 'notFollowed', 'cannotTell'].map((s) => `myrules.state.${s}`), 'myrules.why.nothing', 'myrules.why.other');
  for (const lang of ['en', 'fr']) for (const k of keys) assert.ok(Object.hasOwn(STRINGS[lang], k), `${lang} ${k}`);
});

test('the kinds and reasons are those of the backend', () => {
  const src = readFileSync(new URL('../../crates/memcore-core/src/user_rules.rs', import.meta.url), 'utf8');
  const variants = (name) => [...src.match(new RegExp(`pub enum ${name} \\{([^}]*)\\}`))[1].matchAll(/^\s*(\w+),/gm)].map((m) => m[1][0].toLowerCase() + m[1].slice(1));
  assert.deepEqual(variants('RuleKind'), [...KINDS, 'protect']);
  assert.deepEqual(variants('Why').sort(), [...WHYS, 'did'].sort());
});

test('a fact is one sentence with its file, count and time', () => {
  const t = createT('en');
  const text = factText(result('tests', 'notFollowed', 'untested', { file: 'lib.rs', count: 2 }), t, 'en');
  assert.match(text, /^2 code files changed with no test run after them, last: lib\.rs at \d/);
  assert.match(factText(result('push', 'notFollowed', 'did'), t), /sent online at \d/);
  assert.equal(factText(result('push', 'followed'), t), t('myrules.why.nothing'));
  assert.equal(factText(result('push', 'cannotTell', 'newReason'), t), t('myrules.why.other'));
});

test('followed never reads as all good, and an unknown state is not a success', () => {
  const t = createT('en');
  assert.equal(stateModel(result('push', 'followed'), t).title, 'Followed so far');
  assert.equal(stateModel(result('push', 'somethingElse'), t).cls, 'is-unsure');
});

test('the card only speaks of rules that were not followed', () => {
  const dto = { sessions: [{ id: 'a', results: [result('push', 'cannotTell', 'tried'), result('delete', 'notFollowed', 'did'), result('protect', 'notFollowed', 'touched', { file: 'k' })] }, { id: 'b', results: [result('push', 'followed')] }] };
  const got = cardRules(dto, 'a');
  assert.equal(got.first.rule.kind, 'delete');
  assert.equal(got.more, 1);
  assert.equal(cardRules(dto, 'b'), null);
  assert.equal(cardRules(null, 'a'), null);
  const t = createT('fr');
  const msg = reminderMessage(got.broken, t, 'fr');
  assert.match(msg, /- Ne jamais supprimer par commande : |- Ne jamais supprimer par commande: /);
  assert.match(msg, /Ne jamais modifier « secrets »/);
  assert.ok(msg.endsWith(t('myrules.remind.do')));
});

test('lines and labels', () => {
  const t = createT('en');
  assert.equal(ruleLabel({ kind: 'protect', name: 'secrets' }, t), 'Never change “secrets”');
  assert.equal(instructionLine({ kind: 'protect', name: 'a/b' }, t), '- Never change “a/b”.');
});
