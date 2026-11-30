/**
 * The one manifest of quoted source ranges.
 *
 * `catalog.ts` and the marketing pages read it to render an excerpt;
 * `scripts/sync-highlight.mjs` reads it to highlight the exact same bytes. A
 * range therefore cannot drift between the page and the artifact lookup.
 */

import { existsSync, readFileSync } from 'node:fs';
import { join } from 'node:path';

import { findRepoRoot } from './artifact.mjs';

const manifestCache = new Map();

function manifestPath(root) {
  return join(root, 'site', 'packages', 'highlighting', 'excerpts.json');
}

/** Load the manifest (cached by repository root). */
export function loadExcerptManifest(root = findRepoRoot()) {
  if (!root) throw new Error('excerpts: cannot find the repository root');
  const path = manifestPath(root);
  if (manifestCache.has(path)) return manifestCache.get(path);

  if (!existsSync(path)) throw new Error(`excerpts: missing ${path}`);
  const manifest = JSON.parse(readFileSync(path, 'utf8'));
  if (!manifest.language || !manifest.pages) {
    throw new Error(`excerpts: ${path} must declare both "language" and "pages"`);
  }
  manifestCache.set(path, manifest);
  return manifest;
}

/** Every excerpt spec, with its key and group (`language` or `pages`). */
export function allExcerptSpecs(root = findRepoRoot()) {
  const manifest = loadExcerptManifest(root);
  const specs = [];
  for (const [key, spec] of Object.entries(manifest.language)) {
    specs.push({ key, group: 'language', ...spec });
  }
  for (const [key, spec] of Object.entries(manifest.pages)) {
    specs.push({ key, group: 'pages', ...spec });
  }
  return specs;
}

/** One excerpt spec by key (`mox` or `getting-started.domain`). */
export function excerptSpec(key, root = findRepoRoot()) {
  const manifest = loadExcerptManifest(root);
  const spec = manifest.language[key] ?? manifest.pages[key];
  if (!spec) throw new Error(`excerpts: no excerpt named '${key}'`);
  return { key, ...spec };
}

/**
 * Read and slice one excerpt.
 *
 * The text is `lines.slice(start - 1, end).join('\n')` — exactly what the
 * language page and both marketing walkthroughs render. The source path is
 * resolved from the repository root, never from the caller's cwd.
 */
export function loadExcerpt(key, root = findRepoRoot()) {
  const spec = excerptSpec(key, root);
  const absolute = join(root, spec.source);
  if (!existsSync(absolute)) {
    throw new Error(`excerpts: '${key}' points at missing source '${spec.source}'`);
  }

  const lines = readFileSync(absolute, 'utf8').split(/\r?\n/);
  const { start, end } = spec;
  if (!Number.isInteger(start) || !Number.isInteger(end) || start < 1 || end < start) {
    throw new Error(`excerpts: '${key}' has an invalid range ${start}–${end}`);
  }
  if (end > lines.length) {
    throw new Error(
      `excerpts: '${key}' cites ${spec.source} lines ${start}–${end}, but the file has ${lines.length} lines`,
    );
  }

  return { ...spec, text: lines.slice(start - 1, end).join('\n') };
}

// ---------------------------------------------------------------------------
// The whole-block rule.
//
// A language page quotes a range only if the range is one complete block of
// the real source: braced surfaces end on `}` with balanced delimiters, and
// indentation-delimited Rune (`.rosetta`) blocks end on code followed by a
// blank line or the end of the file. `LanguagePage.astro` enforces it at
// build time and `scripts/check-inputs.mjs` enforces it in the Rust gate, so
// a DSL edit that moves a quoted block fails before merge (pherolang#449).
// ---------------------------------------------------------------------------

/** Surfaces whose blocks are delimited by indentation, not braces. */
export const INDENTED_SURFACES = new Set(['rosetta']);

/** The open-minus-close count of `{[(` / `}])`, ignoring strings and comments. */
export function delimitersBalance(source) {
  const stripped = source
    .replace(/"(?:[^"\\]|\\.)*"/g, '""')
    .replace(/\/\*[\s\S]*?\*\//g, '')
    .replace(/\/\/[^\n]*/g, '');

  let balance = 0;
  for (const character of stripped) {
    if (character === '{' || character === '[' || character === '(') balance += 1;
    else if (character === '}' || character === ']' || character === ')') balance -= 1;
  }
  return balance;
}

/**
 * Check one loaded excerpt (`loadExcerpt`'s result) against the whole-block
 * rule. Returns the problem as a sentence, or `null` when the range is whole.
 * `id` names the excerpt in the message; `sourceText` is the full source.
 */
export function wholeBlockProblem(id, excerpt, sourceText) {
  const { source, start, end, text } = excerpt;
  const lines = text.split('\n');
  const lastLine = lines[lines.length - 1]?.trim() ?? '';
  const cites = `${id} cites ${source} lines ${start}–${end}`;

  if (INDENTED_SURFACES.has(excerpt.surface)) {
    const following = sourceText.split(/\r?\n/)[end] ?? '';
    if (lastLine === '' || following.trim() !== '') {
      return (
        `${cites}, which do not cover a whole indented block (the range must end on code, ` +
        'followed by a blank line or the end of the file). Update the catalogue range.'
      );
    }
  } else if (lastLine !== '}') {
    return (
      `${cites}, which end on '${lastLine}' instead of a closing brace — the range no longer ` +
      'covers a whole block. Update the catalogue range.'
    );
  }

  const imbalance = delimitersBalance(text);
  if (imbalance !== 0) {
    return `${cites}, which leave ${imbalance} delimiter(s) unbalanced — the range is not a complete block.`;
  }
  return null;
}
