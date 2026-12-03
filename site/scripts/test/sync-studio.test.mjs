import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

import assert from 'node:assert/strict';
import test from 'node:test';

import { assetFor, syncStudio, verifyDirectory, workspaceVersion } from '../sync-studio.mjs';

const sha256 = (bytes) => createHash('sha256').update(bytes).digest('hex');

/** A fake release directory publishing a worker built "from" `built`. */
function release(version, { built = version, tamper = false, list = true } = {}) {
  const root = mkdtempSync(join(tmpdir(), 'studio-release-'));
  const worker = join(root, 'worker');
  mkdirSync(worker);
  const files = { 'phero_lsp_wasm.js': 'export {}\n', 'phero_lsp_wasm_bg.wasm': '\0asm' };
  const manifest = { formatVersion: 1, pheroVersion: built, files: {}, payload: {} };
  for (const [name, text] of Object.entries(files)) {
    writeFileSync(join(worker, name), text);
    manifest.files[name] = { bytes: Buffer.byteLength(text), sha256: sha256(Buffer.from(text)) };
  }
  writeFileSync(join(worker, 'studio.json'), JSON.stringify(manifest));
  if (tamper) writeFileSync(join(worker, 'phero_lsp_wasm.js'), 'tampered\n');
  const base = join(root, 'release');
  mkdirSync(base);
  const asset = assetFor(version);
  execFileSync('tar', ['-czf', join(base, asset), '-C', worker, '.']);
  const archive = readFileSync(join(base, asset));
  writeFileSync(join(base, 'SHA256SUMS'), list ? `${sha256(archive)}  ${asset}\n` : '');
  return { base, root, cleanup: () => rmSync(root, { recursive: true, force: true }) };
}

const quiet = { log: () => {} };

test('the workspace version is read from [workspace.package]', () => {
  assert.match(workspaceVersion(), /^\d+\.\d+\.\d+$/);
});

test('install then --check round-trips, and drift is caught', async () => {
  const fake = release('9.9.9');
  const output = join(fake.root, 'out');
  try {
    assert.equal(await syncStudio({ version: '9.9.9', base: fake.base, output, ...quiet }), 0);
    assert.deepEqual(await verifyDirectory(output), []);
    assert.equal(await syncStudio({ version: '9.9.9', base: fake.base, output, check: true, ...quiet }), 0);
    writeFileSync(join(output, 'phero_lsp_wasm.js'), 'edited\n');
    assert.equal(await syncStudio({ version: '9.9.9', base: fake.base, output, check: true, ...quiet }), 1);
  } finally {
    fake.cleanup();
  }
});

test('an unpublished release or a missing asset is the named skip', async () => {
  const fake = release('9.9.9', { list: false });
  const lines = [];
  try {
    const output = join(fake.root, 'out');
    assert.equal(await syncStudio({ version: '9.9.9', base: fake.base, output, log: (l) => lines.push(l) }), 1);
    assert.equal(await syncStudio({ version: '1.0.0', base: join(fake.root, 'nowhere'), output, log: (l) => lines.push(l) }), 1);
    assert.match(lines[0], /skipped — v9\.9\.9 publishes no pherolang-studio-9\.9\.9\.tar\.gz/);
    assert.match(lines[1], /skipped — v1\.0\.0 is not published/);
  } finally {
    fake.cleanup();
  }
});

test('a worker that fails its manifest or names another version is refused', async () => {
  const tampered = release('9.9.9', { tamper: true });
  const other = release('9.9.9', { built: '9.9.8' });
  try {
    const output = join(tampered.root, 'out');
    await assert.rejects(syncStudio({ version: '9.9.9', base: tampered.base, output, ...quiet }), /does not match its own studio\.json/);
    await assert.rejects(syncStudio({ version: '9.9.9', base: other.base, output, ...quiet }), /was built from 9\.9\.8, not 9\.9\.9/);
  } finally {
    tampered.cleanup();
    other.cleanup();
  }
});
