import assert from 'node:assert/strict';
import test from 'node:test';

import {
  JS_ISLANDS,
  JS_ISLAND_PAGES,
  chunkReferences,
  classifyPageScripts,
  isExecutableScript,
} from '../gate/budget.mjs';

test('an external module is executable', () => {
  const { external, inline } = classifyPageScripts(
    '<script type="module" src="/_astro/graph.js"></script>',
  );
  assert.deepEqual(external, ['/_astro/graph.js']);
  assert.equal(inline.length, 0);
});

test('an inline module is executable', () => {
  const { external, inline } = classifyPageScripts('<script type="module">console.log(1)</script>');
  assert.equal(external.length, 0);
  assert.equal(inline.length, 1);
});

test('a classic inline script with no type is executable', () => {
  assert.equal(isExecutableScript({}), true);
  assert.equal(isExecutableScript({ type: 'text/javascript' }), true);
  assert.equal(isExecutableScript({ type: 'application/javascript' }), true);
});

test('JSON data blocks are not executable', () => {
  const html = [
    '<script type="application/json" data-graph-explorer-data>{}</script>',
    '<script type="application/ld+json">{"@type":"Thing"}</script>',
  ].join('\n');
  assert.deepEqual(classifyPageScripts(html), { external: [], inline: [] });
});

test('the documented islands are the graph explorer and the Studio editor', () => {
  assert.deepEqual([...JS_ISLAND_PAGES], ['demo/index.html', 'studio/index.html']);
  assert.equal(JS_ISLANDS.get('demo/index.html').budget, 12 * 1024);
  assert.ok(JS_ISLANDS.get('studio/index.html').entryBudget < JS_ISLANDS.get('studio/index.html').budget);
});

test('chunk references follow imports, dynamic imports, preloads and workers', () => {
  const source = [
    'import{a}from"./shared.Ab1.js";',
    'const m=()=>import(`./monaco.Cd2.js`);',
    'const deps=["_astro/monaco.Cd2.js","_astro/monaco.css"];',
    'new Worker(new URL(`/_astro/lsp.worker-Ef3.js`,import.meta.url));',
    'const glue=`${base}/phero_lsp_wasm.js`;',
  ].join('\n');
  assert.deepEqual(chunkReferences(source), [
    '/_astro/lsp.worker-Ef3.js',
    '/_astro/monaco.Cd2.js',
    '/_astro/shared.Ab1.js',
  ]);
});
