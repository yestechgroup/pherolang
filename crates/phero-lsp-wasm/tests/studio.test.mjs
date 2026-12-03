// The Phero Lang Studio worker, driven like the page drives it (ADR 0015,
// ST3): the built `phero_lsp_wasm` glue + `.wasm` loaded into Node, seeded
// with `examples/support`, and spoken to in LSP JSON-RPC one message at a
// time.
//
// Run: scripts/build-studio-wasm.sh target/studio
//      STUDIO_DIR=target/studio node --test crates/phero-lsp-wasm/tests/studio.test.mjs
// (`scripts/ci-local.sh studio` does both.)

import assert from 'node:assert/strict';
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join, relative, resolve } from 'node:path';
import { before, test } from 'node:test';
import { fileURLToPath, pathToFileURL } from 'node:url';

const ROOT = resolve(fileURLToPath(import.meta.url), '../../../..');
const STUDIO_DIR = resolve(ROOT, process.env.STUDIO_DIR ?? 'site/phero-web/public/studio');
const EXAMPLE = join(ROOT, 'examples/support');
const BASE = '/studio/support';

const uri = (name) => `file://${BASE}/${name}`;

/** Every file under examples/support, keyed by its path in the worker. */
function exampleFiles() {
  const files = {};
  const walk = (dir) => {
    for (const name of readdirSync(dir)) {
      const path = join(dir, name);
      if (statSync(path).isDirectory()) walk(path);
      else files[`${BASE}/${relative(EXAMPLE, path)}`] = readFileSync(path, 'utf8');
    }
  };
  walk(EXAMPLE);
  return files;
}

const files = exampleFiles();
let studio;
let nextId = 0;

/** Sends one message; returns the messages the server produced for it. */
function send(method, params, { notification = false } = {}) {
  const message = { jsonrpc: '2.0', method, params };
  if (!notification) message.id = ++nextId;
  const out = JSON.parse(studio.handle(JSON.stringify(message)));
  assert.ok(Array.isArray(out), `${method} returns an array`);
  return out;
}

const notify = (method, params) => send(method, params, { notification: true });

function result(out) {
  const responses = out.filter((message) => 'id' in message);
  assert.equal(responses.length, 1, `exactly one response: ${JSON.stringify(out)}`);
  assert.ok(!('error' in responses[0]), `no error: ${JSON.stringify(responses[0])}`);
  return responses[0].result;
}

function publishes(out, name) {
  return out.filter(
    (message) =>
      message.method === 'textDocument/publishDiagnostics' && message.params.uri === uri(name),
  );
}

function open(name, text = files[`${BASE}/${name}`]) {
  return notify('textDocument/didOpen', {
    textDocument: { uri: uri(name), languageId: 'phero', version: 1, text },
  });
}

/** The zero-based position of the `nth` occurrence of `needle` in `text`. */
function positionOf(text, needle, nth = 0) {
  let offset = -1;
  for (let i = 0; i <= nth; i++) offset = text.indexOf(needle, offset + 1);
  assert.ok(offset >= 0, `${needle} occurs ${nth + 1} times`);
  const before = text.slice(0, offset).split('\n');
  return { line: before.length - 1, character: before.at(-1).length };
}

before(async () => {
  const glue = await import(pathToFileURL(join(STUDIO_DIR, 'phero_lsp_wasm.js')).href);
  glue.initSync({ module: readFileSync(join(STUDIO_DIR, 'phero_lsp_wasm_bg.wasm')) });
  studio = new glue.Studio(JSON.stringify(files));
});

test('initialize negotiates the native capabilities', () => {
  const capabilities = result(send('initialize', { capabilities: {} })).capabilities;
  assert.equal(capabilities.hoverProvider, true);
  assert.equal(capabilities.definitionProvider, true);
  assert.deepEqual(notify('initialized', {}), []);
});

test('opening the support application publishes clean diagnostics', () => {
  for (const name of ['support.mox', 'support.actor', 'support.ddd', 'support.evt', 'support.dmn']) {
    const published = publishes(open(name), name);
    assert.equal(published.length, 1, `${name} publishes once`);
    assert.deepEqual(published[0].params.diagnostics, [], `${name} compiles clean`);
  }
});

test('hover describes a declaration', () => {
  const text = files[`${BASE}/support.mox`];
  const hover = result(
    send('textDocument/hover', {
      textDocument: { uri: uri('support.mox') },
      position: positionOf(text, 'Ticket {'),
    }),
  );
  assert.match(hover.contents.value, /\*\*class Ticket\*\*/);
});

test('definition crosses files: a capability noun lands in the domain model', () => {
  const actor = files[`${BASE}/support.actor`];
  const { line, character } = positionOf(actor, 'on Ticket');
  const target = result(
    send('textDocument/definition', {
      textDocument: { uri: uri('support.actor') },
      position: { line, character: character + 'on '.length },
    }),
  );
  assert.equal(target.uri, uri('support.mox'));
  const mox = files[`${BASE}/support.mox`];
  assert.deepEqual(target.range.start, positionOf(mox, 'Ticket {'));
});

test('a broken domain republishes its open dependents straight away', () => {
  const broken = files[`${BASE}/support.mox`].replaceAll('refundCents', 'refundAmount');
  const out = notify('textDocument/didChange', {
    textDocument: { uri: uri('support.mox'), version: 2 },
    contentChanges: [{ text: broken }],
  });
  assert.equal(publishes(out, 'support.mox').length, 1, 'the domain publishes');
  const published = publishes(out, 'support.actor');
  assert.equal(published.length, 1, 'the open policy is republished by the same change');
  const messages = published[0].params.diagnostics.map((diagnostic) => diagnostic.message);
  assert.ok(
    messages.some((message) => message.includes('refundCents')),
    `the actor policy names the removed feature: ${JSON.stringify(messages)}`,
  );

  const fixed = notify('textDocument/didChange', {
    textDocument: { uri: uri('support.mox'), version: 3 },
    contentChanges: [{ text: files[`${BASE}/support.mox`] }],
  });
  for (const name of ['support.actor', 'support.ddd']) {
    const [publish] = publishes(fixed, name);
    assert.ok(publish, `${name} is republished by the fix`);
    assert.deepEqual(publish.params.diagnostics, [], `${name} is clean again`);
  }
});

test('a client response is accepted and produces nothing', () => {
  assert.equal(studio.handle(JSON.stringify({ jsonrpc: '2.0', id: 99, result: null })), '[]');
});
