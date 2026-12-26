import test from 'node:test';
import assert from 'node:assert/strict';
import { createT, errorText } from '../../ui/i18n.js';
import { doneText, sizeText, stampOf } from '../../ui/memory-copy.js';

test('the folder name holds the local date and time', () => {
  assert.equal(stampOf(new Date(2026, 0, 5, 9, 7)), '2026-01-05_0907');
});
test('sizes and summary in the language of the user', () => {
  assert.equal(sizeText(10), '1 KB');
  assert.equal(sizeText(1300000), '1.2 MB');
  assert.equal(sizeText(1300000, 'fr'), '1,2 Mo');
  const r = { memories: 1, projects: 2, instructions: 3, bytes: 2048 };
  assert.equal(doneText(r, createT('en'), 'en'), '1 memory · 2 projects · 3 instruction files · 2 KB');
  assert.equal(doneText(r, createT('fr'), 'fr'), '1 souvenir · 2 projets · 3 fichiers de consignes · 2 Ko');
  assert.equal(doneText({ ...r, links: 2 }, createT('fr'), 'fr'), '1 souvenir · 2 projets · 3 fichiers de consignes · 2 dossiers liés notés · 2 Ko');
});
test('refusals are translated; the note for the other PC fits the limit of the backend', () => {
  const fr = createT('fr');
  assert.equal(errorText(fr, 'folder not found: E:\\x'), 'dossier introuvable : E:\\x');
  for (const lang of ['en', 'fr']) assert.ok(new TextEncoder().encode(createT(lang)('copy.note')).length < 20000);
  assert.match(fr('copy.note'), /D:\\Work\\app/);
});
