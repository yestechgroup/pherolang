#!/usr/bin/env node
/**
 * Install the *released* Phero Lang Studio worker into
 * `site/phero-web/public/studio/` (ADR 0015, ST3).
 *
 * The worker is the language server compiled to wasm. Like the model and
 * highlight data (#343), the site serves what a release publishes and never
 * builds this checkout: this downloads `pherolang-studio-<version>.tar.gz`,
 * verifies it against the release's `SHA256SUMS`, unpacks it, and verifies
 * every file against the `studio.json` manifest inside it. The output
 * directory is gitignored; a local build for development is
 * `scripts/build-studio-wasm.sh` at the repository root.
 *
 * The version is the workspace version (production deploys only when the
 * released version matches it). There is no fallback to an older release:
 * the worker must speak the language this tree documents. An unpublished
 * release (or one without the asset) is the named skip: printed, exit 1 —
 * or, with `--allow-missing` (the site deploy and preview jobs), exit 0 with
 * any stale install removed, so the page ships its read-only fallback. A
 * worker that is published but fails verification is never allowed.
 *
 * `phero-web`'s `build` runs it with `--when-deploying`: a no-op unless the
 * build is a deploy — Cloudflare Workers Builds (`WORKERS_CI`, which builds
 * production and branch previews) or a job that sets `PHERO_STUDIO_SYNC=1`.
 * Local and fork-safe CI builds stay offline and keep a locally built
 * worker.
 *
 * Usage:
 *   node scripts/sync-studio.mjs            # install
 *   node scripts/sync-studio.mjs --allow-missing   # install, or ship the fallback when the release has no worker
 *   node scripts/sync-studio.mjs --allow-missing --when-deploying   # phero-web's build: only on a deploy
 *   node scripts/sync-studio.mjs --check    # verify the installed files against the release, exit 1 on drift
 *   STUDIO_VERSION=0.5.0 node scripts/...   # pin another release
 *   STUDIO_RELEASE_BASE=<dir|url>           # read the release from elsewhere (tests)
 */

import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, readFileSync } from 'node:fs';
import { cp, mkdir, mkdtemp, readdir, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const SITE = dirname(dirname(fileURLToPath(import.meta.url)));
const ROOT = dirname(SITE);
const REPO = 'yestechgroup/pherolang';

export const OUTPUT = join(SITE, 'phero-web/public/studio');

/** The asset one release publishes for the worker. */
export const assetFor = (version) => `pherolang-studio-${version}.tar.gz`;

export function workspaceVersion(root = ROOT) {
  const manifest = readFileSync(join(root, 'Cargo.toml'), 'utf8');
  const match = /^\[workspace\.package\][^[]*?^version = "([^"]+)"/ms.exec(manifest);
  if (!match) throw new Error('cannot read [workspace.package] version from Cargo.toml');
  return match[1];
}

const sha256 = (bytes) => createHash('sha256').update(bytes).digest('hex');

/** A release file's bytes, or `null` when it is not published. */
async function fetchOptional(base, name) {
  if (!/^https?:/.test(base)) {
    const path = join(base, name);
    return existsSync(path) ? readFile(path) : null;
  }
  const response = await fetch(`${base}/${name}`, { redirect: 'follow' });
  if (response.status === 404) return null;
  if (!response.ok) throw new Error(`GET ${base}/${name} -> ${response.status} ${response.statusText}`);
  return Buffer.from(await response.arrayBuffer());
}

/**
 * Verifies a directory against its `studio.json`: the manifest names every
 * file (itself excluded) with its size and SHA-256, and nothing else is
 * there. Returns the problems, empty when the directory is the manifest.
 */
export async function verifyDirectory(dir) {
  const manifestPath = join(dir, 'studio.json');
  if (!existsSync(manifestPath)) return [`${manifestPath} is missing`];
  const manifest = JSON.parse(await readFile(manifestPath, 'utf8'));
  const problems = [];
  const present = (await readdir(dir)).filter((name) => name !== 'studio.json').sort();
  const listed = Object.keys(manifest.files ?? {}).sort();
  for (const name of listed.filter((name) => !present.includes(name))) problems.push(`${name} is missing`);
  for (const name of present.filter((name) => !listed.includes(name))) problems.push(`${name} is not in studio.json`);
  for (const name of listed.filter((name) => present.includes(name))) {
    const bytes = await readFile(join(dir, name));
    const { sha256: expected, bytes: size } = manifest.files[name];
    if (bytes.length !== size || sha256(bytes) !== expected) problems.push(`${name} does not match studio.json`);
  }
  return problems;
}

/**
 * Downloads, verifies, and unpacks one release's worker into a temporary
 * directory. Returns `{ dir, cleanup }`, or `{ skip }` naming why the release
 * cannot provide it.
 */
export async function fetchRelease(version, base) {
  const asset = assetFor(version);
  const sums = await fetchOptional(base, 'SHA256SUMS');
  if (sums === null) return { skip: `v${version} is not published` };
  const expected = sums
    .toString('utf8')
    .split('\n')
    .map((line) => line.trim().split(/\s+/))
    .find(([, name]) => name === asset)?.[0];
  if (!expected) return { skip: `v${version} publishes no ${asset}` };
  const archive = await fetchOptional(base, asset);
  if (archive === null) return { skip: `v${version} lists ${asset} but does not publish it` };
  const actual = sha256(archive);
  if (actual !== expected) {
    throw new Error(`${asset} checksum mismatch\n  expected ${expected}\n  actual   ${actual}`);
  }
  const work = await mkdtemp(join(tmpdir(), 'pherolang-studio-'));
  const cleanup = () => rm(work, { recursive: true, force: true });
  const archivePath = join(work, asset);
  await writeFile(archivePath, archive);
  const dir = join(work, 'studio');
  await mkdir(dir);
  execFileSync('tar', ['-xzf', archivePath, '-C', dir]);
  const problems = await verifyDirectory(dir);
  if (problems.length) {
    await cleanup();
    throw new Error(`${asset} does not match its own studio.json:\n  ${problems.join('\n  ')}`);
  }
  const manifest = JSON.parse(await readFile(join(dir, 'studio.json'), 'utf8'));
  if (manifest.pheroVersion !== version) {
    await cleanup();
    throw new Error(`${asset} was built from ${manifest.pheroVersion}, not ${version}`);
  }
  return { dir, cleanup };
}

/** Installs (or, with `check`, compares) the worker. Returns an exit code. */
export async function syncStudio({
  version,
  base,
  output = OUTPUT,
  check = false,
  allowMissing = false,
  log = console.log,
}) {
  const say = (message) => log(`sync-studio: ${message}`);
  const fetched = await fetchRelease(version, base);
  if (fetched.skip) {
    if (allowMissing && !check) {
      // Never ship a worker from another version beside this tree's pages.
      await rm(output, { recursive: true, force: true });
      say(`skipped — ${fetched.skip}; /studio ships its read-only fallback`);
      return 0;
    }
    say(`skipped — ${fetched.skip}; build a local worker with scripts/build-studio-wasm.sh`);
    return 1;
  }
  try {
    const released = await readFile(join(fetched.dir, 'studio.json'), 'utf8');
    if (check) {
      const installed = join(output, 'studio.json');
      const problems = existsSync(installed)
        ? (await readFile(installed, 'utf8')) === released
          ? await verifyDirectory(output)
          : ['studio.json differs from the release']
        : [`${installed} is missing`];
      if (problems.length) {
        say(`drift against v${version}:\n  ${problems.join('\n  ')}\n  run node scripts/sync-studio.mjs`);
        return 1;
      }
      say(`${output} is the v${version} worker`);
      return 0;
    }
    await rm(output, { recursive: true, force: true });
    await mkdir(dirname(output), { recursive: true });
    await cp(fetched.dir, output, { recursive: true });
    say(`installed the v${version} worker into ${output}`);
    return 0;
  } finally {
    await fetched.cleanup();
  }
}

/** Whether this build deploys, so the worker must be the released one. */
export function deploying(env = process.env) {
  const on = (value) => value !== undefined && value !== '' && value !== '0' && value !== 'false';
  return on(env.WORKERS_CI) || on(env.PHERO_STUDIO_SYNC);
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  if (process.argv.includes('--when-deploying') && !deploying()) process.exit(0);
  const version = process.env.STUDIO_VERSION ?? workspaceVersion();
  const base = process.env.STUDIO_RELEASE_BASE ?? `https://github.com/${REPO}/releases/download/v${version}`;
  try {
    process.exit(
      await syncStudio({
        version,
        base,
        check: process.argv.includes('--check'),
        allowMissing: process.argv.includes('--allow-missing'),
      }),
    );
  } catch (error) {
    console.error(`sync-studio: ${error.message}`);
    process.exit(1);
  }
}
