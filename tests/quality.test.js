import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';

const glossary = readFileSync('src-tauri/src/glossary.tsv', 'utf8');
const targets = new Set(
  glossary
    .split('\n')
    .filter(l => l && !l.startsWith('#'))
    .map(l => l.split('\t')[1]?.trim())
    .filter(Boolean)
);
const corpus = JSON.parse(readFileSync('tests/corpus.json', 'utf8'));

// Terms the specification explicitly protects from regression.
const required = [
  'choom', 'ripperdoc', 'ripperdocs', 'MaxTac', 'eddies', 'fixer', 'fixers',
  'Arasaka', 'Arasaka Tower', 'Night City', 'Dogtown', 'netrunner', 'netrunners',
  'Tyger Claws', 'Maelstrom', 'Voodoo Boys', 'cyberdeck', 'Blackwall',
  'Sandevistan', 'Kabuki', 'Heywood', 'BARGHEST'
];

test('the glossary still covers every protected Cyberpunk term', () => {
  assert.ok(targets.size >= 350, `glossary shrank to ${targets.size} targets`);
  for (const term of required) {
    assert.ok(targets.has(term), `glossary lost the term: ${term}`);
  }
});

test('the regression corpus only references known glossary terms', () => {
  assert.ok(corpus.length >= 15, 'corpus is too small');
  for (const phrase of corpus) {
    assert.ok(phrase.ru.trim().length > 0 && phrase.ru.length <= 400, `bad phrase: ${phrase.ru}`);
    for (const term of phrase.terms) {
      assert.ok(targets.has(term), `corpus term not in glossary: ${term}`);
    }
  }
});

test('short phrases, questions, negations, numbers, names and mixed text are covered', () => {
  const kinds = {
    short: corpus.some(p => p.ru.length <= 4),
    question: corpus.some(p => p.ru.includes('?')),
    negation: corpus.some(p => /не|Нет/.test(p.ru)),
    number: corpus.some(p => /\d/.test(p.ru)),
    mixed: corpus.some(p => /[a-zA-Z]/.test(p.ru) && /[а-яА-Я]/.test(p.ru)),
    name: corpus.some(p => p.ru.includes('Ви'))
  };
  for (const [kind, ok] of Object.entries(kinds)) {
    assert.ok(ok, `corpus is missing a ${kind} phrase`);
  }
});
