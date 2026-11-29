#!/usr/bin/env node
/**
 * The site's inputs, checked from the DSL side (pherolang#449).
 *
 * The Site workflow fires on `site/**` only (its header records why), yet the
 * site reads files outside `site/`: the language pages quote exact line
 * ranges of `examples/support/*`, and the committed highlight artifact
 * (`site/data/highlighting/spans.json`) is keyed by the exact bytes of every
 * docs fence and excerpt. A DSL PR that moves a quoted block or edits a fence
 * would merge green and break the next site build. This script is the Rust
 * gate's `site-inputs` step (`scripts/ci-local.sh`): node builtins only — no
 * pnpm install, no `pherolang` binary — so it costs well under a second.
 *
 * Two checks:
 *   1. every `language.*` excerpt in `excerpts.json` is a whole block of its
 *      source (`wholeBlockProblem`, the rule LanguagePage.astro enforces), and
 *      every excerpt's range lies inside its file (`loadExcerpt`);
 *   2. every collected source (docs fences, examples, excerpts) has an entry
 *      in the committed highlight artifact, and no entry is stale. This is
 *      coverage, not regeneration: the bytes are still the released binary's
 *      (the #343 freshness contract), and the fix is
 *      `node site/scripts/sync-highlight.mjs`.
 *
 * Usage: node site/scripts/check-inputs.mjs   # exit 1, naming each problem
 */

import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

import { findRepoRoot, keyFor, loadArtifact } from '../packages/highlighting/src/artifact.mjs';
import { allExcerptSpecs, loadExcerpt, wholeBlockProblem } from '../packages/highlighting/src/excerpts.mjs';
import { collectSources } from './highlighting/sources.mjs';

/** Every problem with the site's inputs under `root`, as sentences. */
export function checkInputs(root = findRepoRoot()) {
  const problems = [];

  for (const spec of allExcerptSpecs(root)) {
    let excerpt;
    try {
      excerpt = loadExcerpt(spec.key, root);
    } catch (error) {
      problems.push(error.message);
      continue;
    }
    if (spec.group !== 'language') continue;
    const sourceText = readFileSync(join(root, excerpt.source), 'utf8');
    const problem = wholeBlockProblem(`excerpts.json#${spec.key}`, excerpt, sourceText);
    if (problem) problems.push(problem);
  }

  const collected = collectSources(root);
  problems.push(...collected.problems);
  const { artifact, error } = loadArtifact(root);
  if (!artifact) {
    problems.push(error ?? 'the highlight artifact did not load');
    return problems;
  }
  const entries = new Set(Object.keys(artifact.entries ?? {}));
  const sourceKeys = new Set();
  for (const source of collected.sources) {
    const key = keyFor(source.surface, source.source);
    sourceKeys.add(key);
    if (!entries.has(key)) {
      problems.push(
        `${source.origin} (surface ${source.surface}) has no entry in site/data/highlighting/spans.json — ` +
          'run `node site/scripts/sync-highlight.mjs`',
      );
    }
  }
  const stale = [...entries].filter((key) => !sourceKeys.has(key));
  if (stale.length > 0) {
    problems.push(
      `site/data/highlighting/spans.json has ${stale.length} stale entr${stale.length === 1 ? 'y' : 'ies'} ` +
        '(no collected source hashes to it) — run `node site/scripts/sync-highlight.mjs`',
    );
  }
  return problems;
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) {
  const problems = checkInputs();
  if (problems.length > 0) {
    console.error(`check-inputs: ${problems.length} problem(s) with the site's inputs:`);
    for (const problem of problems) console.error(`  - ${problem}`);
    process.exit(1);
  }
  console.log('check-inputs: every excerpt is a whole block and every source has a highlight entry');
}
