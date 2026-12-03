/**
 * Check 6 — the client-JS budgets and the zero-JS page rule.
 *
 * The marketing site is static-first: every page renders complete HTML, and
 * only the documented islands ship script. This check does three things:
 *
 *   1. **Zero-JS pages.** Every other built marketing page must reference no
 *      executable script and contain no inline executable script. A new
 *      island, an analytics bundle or an Astro prefetch runtime is a finding,
 *      not a silent budget increase. (`<script type="application/json">` is
 *      data, not code, and is ignored.)
 *   2. **Each island's budget.** An island is its page's `<script src>`
 *      entries plus every `/_astro` chunk reachable from them — dynamic
 *      imports, workers, shared chunks — so a lazy chunk counts too. The
 *      gzipped total stays under the island's own budget.
 *   3. **Each island's entry budget**, where one is set: the eager scripts
 *      alone (the /studio boot module), so the page's first JavaScript stays
 *      small however large the lazy editor is.
 *
 * Gzip is measured at level 9 over the exact bytes the origin serves. The SH7
 * hover surface ships no JavaScript at all; it is covered by the same rule and
 * by its own gate.
 */

import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { gzipSync } from 'node:zlib';

import {
  APPS,
  JS_BUDGET_BYTES,
  STUDIO_ENTRY_BUDGET_BYTES,
  STUDIO_JS_BUDGET_BYTES,
} from './paths.mjs';
import { scripts } from './html-scan.mjs';
import { bytes, isFile, plural, readText, walk } from './util.mjs';

const NAME = 'budget';

const gzipped = (buffer) => gzipSync(buffer, { level: 9 }).length;

/**
 * The documented client-JS islands, keyed by page path relative to
 * `dist/client` (POSIX separators): the graph explorer on `/demo` and the
 * Studio editor on `/studio` (ADR 0015). SH7 and the hover page are static.
 */
export const JS_ISLANDS = new Map([
  ['demo/index.html', { name: 'the /demo graph explorer', budget: JS_BUDGET_BYTES }],
  [
    'studio/index.html',
    {
      name: 'the /studio editor',
      budget: STUDIO_JS_BUDGET_BYTES,
      entryBudget: STUDIO_ENTRY_BUDGET_BYTES,
    },
  ],
]);

export const JS_ISLAND_PAGES = new Set(JS_ISLANDS.keys());

/**
 * The `/_astro` JavaScript files one built chunk references: relative
 * (`./x.js`) and root-relative (`/_astro/x.js`, `_astro/x.js`) string
 * literals, the spellings Vite emits for imports, dynamic imports, preload
 * lists and `new URL(…, import.meta.url)` workers. Pure, for the unit tests.
 */
export function chunkReferences(source) {
  const found = new Set();
  const pattern = /["'`](?:\.\/|\/?_astro\/)([A-Za-z0-9._-]+\.js)["'`]/g;
  for (const match of source.matchAll(pattern)) found.add(`/_astro/${match[1]}`);
  return [...found].sort();
}

/** True when a `<script>` element runs code (as opposed to JSON data). */
export function isExecutableScript(attributes) {
  if (typeof attributes.src === 'string' && attributes.src !== '') return true;
  const type = String(attributes.type ?? '').trim().toLowerCase();
  return type === '' || type === 'module' || type.includes('javascript') || type.includes('ecmascript');
}

/**
 * Split one page's `<script>` elements into external sources and inline
 * executable scripts. Pure, so the unit tests can pin the classification.
 */
export function classifyPageScripts(html) {
  const external = [];
  const inline = [];
  for (const attributes of scripts(html)) {
    if (!isExecutableScript(attributes)) continue;
    if (typeof attributes.src === 'string' && attributes.src !== '') external.push(attributes.src);
    else inline.push(attributes);
  }
  return { external, inline };
}

export const check = {
  name: NAME,
  title: `static marketing pages ship no client JS except the documented islands (${[...JS_ISLANDS.values()]
    .map((island) => `${island.name} ${bytes(island.budget)} gzip`)
    .join(', ')})`,

  run() {
    const lines = [];
    const problems = [];
    let pages = 0;
    let pagesWithScripts = 0;
    const islands = new Map();

    for (const rel of walk(APPS.web.dist, (file) => file.endsWith('.html'))) {
      const html = readText(join(APPS.web.dist, rel));
      pages += 1;
      const classified = classifyPageScripts(html);
      if (classified.external.length > 0 || classified.inline.length > 0) pagesWithScripts += 1;
      const island = JS_ISLANDS.get(rel);
      if (!island) {
        for (const src of classified.external) {
          problems.push(
            `${rel} loads ${src}, but only the documented islands (${[...JS_ISLAND_PAGES].join(', ')}) may ship client JS`,
          );
        }
        if (classified.inline.length > 0) {
          problems.push(
            `${rel} contains ${plural(classified.inline.length, 'inline executable script')}; static pages are zero-JS`,
          );
        }
        continue;
      }
      if (classified.inline.length > 0) {
        problems.push(
          `${rel} contains ${plural(classified.inline.length, 'inline executable script')}; an island ships bundled modules only`,
        );
      }
      islands.set(rel, { ...island, entries: classified.external });
    }

    lines.push(
      `scanned ${plural(pages, 'built marketing page')}: ` +
        `${plural(pagesWithScripts, 'page with a script', 'pages with a script')}, ` +
        `${plural(islands.size, 'island')}`,
    );

    const gzipOf = new Map();
    const measure = (src) => {
      if (!gzipOf.has(src)) {
        const file = join(APPS.web.dist, src.replace(/^\/+/, ''));
        if (!isFile(file)) {
          gzipOf.set(src, null);
        } else {
          const buffer = readFileSync(file);
          gzipOf.set(src, { raw: buffer.length, gzip: gzipped(buffer), text: buffer.toString('utf8') });
        }
      }
      return gzipOf.get(src);
    };

    for (const [page, island] of islands) {
      const closure = new Set();
      const queue = [];
      for (const src of island.entries) {
        if (!/^\/.*\.js$/i.test(src)) {
          problems.push(`${page}: ${src} is a script source that is not a root-relative .js path`);
          continue;
        }
        queue.push(src);
      }
      let entryTotal = 0;
      for (const src of queue) entryTotal += measure(src)?.gzip ?? 0;
      while (queue.length > 0) {
        const src = queue.shift();
        if (closure.has(src)) continue;
        closure.add(src);
        const measured = measure(src);
        if (!measured) {
          problems.push(`${page}: ${src} is referenced but not present in dist/client`);
          continue;
        }
        for (const next of chunkReferences(measured.text)) {
          if (!closure.has(next)) queue.push(next);
        }
      }
      let total = 0;
      let raw = 0;
      lines.push(`     ${island.name} (${page}):`);
      for (const src of [...closure].sort()) {
        const measured = gzipOf.get(src);
        if (!measured) continue;
        total += measured.gzip;
        raw += measured.raw;
        lines.push(
          `       ${src}  ${bytes(measured.raw)} raw, ${bytes(measured.gzip)} gzip${island.entries.includes(src) ? '  (entry)' : ''}`,
        );
      }
      const within = total <= island.budget;
      lines.push(
        `${within ? 'ok  ' : 'FAIL'} ${island.name}: ${bytes(total)} gzip (${bytes(raw)} raw) against ${bytes(island.budget)} — ${bytes(Math.abs(island.budget - total))} ${within ? 'headroom' : 'over'}`,
      );
      if (!within) {
        problems.push(
          `${island.name} is ${bytes(total)} gzipped, over its ${bytes(island.budget)} budget by ${bytes(total - island.budget)}`,
        );
      }
      if (island.entryBudget !== undefined) {
        const entryWithin = entryTotal <= island.entryBudget;
        lines.push(
          `${entryWithin ? 'ok  ' : 'FAIL'} ${island.name} entry: ${bytes(entryTotal)} gzip against ${bytes(island.entryBudget)}`,
        );
        if (!entryWithin) {
          problems.push(
            `${island.name}'s eager script is ${bytes(entryTotal)} gzipped, over its ${bytes(island.entryBudget)} entry budget; move work into a lazy chunk`,
          );
        }
      }
      if (closure.size === 0) {
        lines.push(`     note: ${page} references no script — its static view is the whole page`);
      }
    }

    if (problems.length > 0) {
      for (const problem of problems) lines.push(`FAIL ${problem}`);
      return { status: 'fail', lines };
    }
    return { status: 'pass', lines };
  },
};
