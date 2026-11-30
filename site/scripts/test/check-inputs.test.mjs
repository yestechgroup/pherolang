import assert from 'node:assert/strict';
import { cpSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';

import { wholeBlockProblem } from '../../packages/highlighting/src/excerpts.mjs';
import { checkInputs } from '../check-inputs.mjs';
import { REPO } from '../gate/paths.mjs';

test('the committed tree has no site-input problems', () => {
  assert.deepEqual(checkInputs(REPO), []);
});

test('a braced range must end on a closing brace and balance', () => {
  const at = { surface: 'ddd', source: 'x.ddd', start: 1, end: 2 };
  assert.equal(wholeBlockProblem('x', { ...at, text: 'a {\n}' }, 'a {\n}\n'), null);
  assert.match(wholeBlockProblem('x', { ...at, text: 'a {\n  b;' }, ''), /instead of a closing brace/);
  assert.match(wholeBlockProblem('x', { ...at, text: 'a {\n{ }\n}\n}' }, ''), /-1 delimiter\(s\) unbalanced/);
  // Delimiters inside strings and comments do not count.
  assert.equal(wholeBlockProblem('x', { ...at, text: 'a { "}" // {\n}' }, ''), null);
});

test('an indented (rosetta) range must end on code followed by a blank line', () => {
  const at = { surface: 'rosetta', source: 'x.rosetta', start: 1, end: 2 };
  assert.equal(wholeBlockProblem('x', { ...at, text: 'type A:\n  b int (1..1)' }, 'type A:\n  b int (1..1)\n\nmore'), null);
  assert.match(
    wholeBlockProblem('x', { ...at, text: 'type A:\n  b int (1..1)' }, 'type A:\n  b int (1..1)\n  c int (1..1)'),
    /whole indented block/,
  );
});

test('a DSL edit that shifts a quoted block is named', () => {
  // A scratch copy of exactly what checkInputs reads, so the edit never
  // touches the checkout.
  const root = mkdtempSync(join(tmpdir(), 'check-inputs-'));
  try {
    writeFileSync(join(root, 'Cargo.toml'), '');
    for (const dir of ['crates/phero-syntax', 'docs', 'examples', 'site/packages/highlighting', 'site/data/highlighting']) {
      cpSync(join(REPO, dir), join(root, dir), { recursive: true });
    }
    assert.deepEqual(checkInputs(root), []);
    const ddd = join(root, 'examples/support/support.ddd');
    writeFileSync(ddd, `// shifted\n${readFileSync(ddd, 'utf8')}`);
    const problems = checkInputs(root);
    assert.ok(
      problems.some((problem) => problem.startsWith('excerpts.json#ddd cites examples/support/support.ddd')),
      problems.join('\n'),
    );
    assert.ok(
      problems.some((problem) => problem.includes('has no entry in site/data/highlighting/spans.json')),
      problems.join('\n'),
    );
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});
