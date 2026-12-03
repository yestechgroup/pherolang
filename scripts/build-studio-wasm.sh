#!/usr/bin/env bash
# Build the Phero Lang Studio worker (ADR 0015, ST3): `phero-lsp-wasm` for
# wasm32-unknown-unknown with the `studio` profile, then `wasm-bindgen
# --target web` and `wasm-opt -Oz`, then `studio.json`: the files' sizes
# and SHA-256 plus the payload's gzip/brotli sizes. Fails when the `.wasm`
# exceeds the brotli budget ADR 0015 records (STUDIO_BROTLI_BUDGET).
#
# Usage: scripts/build-studio-wasm.sh [OUT_DIR]
#   OUT_DIR defaults to site/phero-web/public/studio (gitignored: the site
#   takes the released worker through site/scripts/sync-studio.mjs).
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT="${1:-$ROOT/site/phero-web/public/studio}"
# ADR 0015, "Worker payload budget": brotli -11 bytes of the `.wasm`.
STUDIO_BROTLI_BUDGET=1572864

. "$ROOT/scripts/ci-env.sh"
eval "$("$ROOT/scripts/studio-tools.sh")"

cd "$ROOT"
cargo build -p phero-lsp-wasm --target wasm32-unknown-unknown --profile studio

rm -rf "$OUT"
mkdir -p "$OUT"
"$WASM_BINDGEN" --target web --out-dir "$OUT" --out-name phero_lsp_wasm \
  target/wasm32-unknown-unknown/studio/phero_lsp_wasm.wasm
# The features rustc's wasm32-unknown-unknown target enables by default;
# binaryen validates against the set it is told about.
"$WASM_OPT" -Oz \
  --enable-bulk-memory --enable-nontrapping-float-to-int --enable-sign-ext \
  --enable-mutable-globals --enable-reference-types --enable-multivalue \
  "$OUT/phero_lsp_wasm_bg.wasm" -o "$OUT/phero_lsp_wasm_bg.wasm"

VERSION="$(awk -F'"' '/^version = / { print $2; exit }' "$ROOT/Cargo.toml")"
node - "$OUT" "$VERSION" "$STUDIO_BROTLI_BUDGET" <<'JS'
const { createHash } = require('node:crypto');
const { readdirSync, readFileSync, writeFileSync } = require('node:fs');
const { join } = require('node:path');
const zlib = require('node:zlib');

const [out, version, budget] = process.argv.slice(2);
const files = {};
for (const name of readdirSync(out).sort()) {
  const bytes = readFileSync(join(out, name));
  files[name] = { bytes: bytes.length, sha256: createHash('sha256').update(bytes).digest('hex') };
}
const wasm = readFileSync(join(out, 'phero_lsp_wasm_bg.wasm'));
const payload = {
  raw: wasm.length,
  gzip: zlib.gzipSync(wasm, { level: 9 }).length,
  brotli: zlib.brotliCompressSync(wasm, {
    params: { [zlib.constants.BROTLI_PARAM_QUALITY]: 11 },
  }).length,
  brotliBudget: Number(budget),
};
const manifest = { formatVersion: 1, pheroVersion: version, files, payload };
writeFileSync(join(out, 'studio.json'), JSON.stringify(manifest, null, 2) + '\n');
console.log(`studio: ${out}`);
console.log(`studio: wasm ${payload.raw} raw, ${payload.gzip} gzip -9, ${payload.brotli} brotli -11 (budget ${payload.brotliBudget})`);
if (payload.brotli > payload.brotliBudget) {
  console.error(`studio: the worker is over its brotli budget by ${payload.brotli - payload.brotliBudget} bytes (ADR 0015)`);
  process.exit(1);
}
JS
