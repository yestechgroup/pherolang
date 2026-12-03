import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

import { productionCsp } from '../gate/studio.mjs';

const HEADERS = new URL('../../phero-web/public/_headers', import.meta.url);

test('the marketing CSP admits WebAssembly for /studio and nothing looser', () => {
  const csp = productionCsp(readFileSync(HEADERS, 'utf8'));
  assert.ok(csp, 'public/_headers carries a Content-Security-Policy');
  const scriptSrc = csp.split('; ').find((directive) => directive.startsWith('script-src'));
  assert.equal(scriptSrc, "script-src 'self' 'wasm-unsafe-eval'");
  assert.ok(csp.includes("worker-src 'self'"), 'the language-service worker is same-origin');
  assert.ok(!/'unsafe-eval'/.test(csp), "no 'unsafe-eval'");
});

test('the gate drops only upgrade-insecure-requests from the served policy', () => {
  const csp = productionCsp(
    "/*\n  Content-Security-Policy: default-src 'self'; script-src 'self'; upgrade-insecure-requests\n",
  );
  assert.equal(csp, "default-src 'self'; script-src 'self'");
  assert.equal(productionCsp('/*\n  X-Frame-Options: DENY\n'), null);
});
