import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { dirname, join } from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..', '..', '..');

test('the VS Code extension lists every surface of the surface table', () => {
  // `--check` exits non-zero when editors/vscode/package.json drifts from
  // site/data/surfaces.json (RN15).
  const output = execFileSync(
    process.execPath,
    [join(root, 'editors', 'vscode', 'sync-grammar.mjs'), '--check'],
    { encoding: 'utf8' },
  );
  assert.match(output, /lists the 11 surfaces/);
});
