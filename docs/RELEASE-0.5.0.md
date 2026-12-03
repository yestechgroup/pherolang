# Release runbook: v0.5.0 (Phero Lang)

The operator sequence for cutting **v0.5.0**. It is the first release that
publishes the Phero Lang Studio worker
(`pherolang-studio-0.5.0.tar.gz`), so `pherolang.com/studio` runs the
language service only after this release and the site rebuild that follows
it. The release PR already bumps the workspace version, regenerates every
provenance-bearing golden, and cuts the changelog. This page covers the tag,
the publish, the site regeneration, and the Studio check. Policy is
[VERSIONING.md](VERSIONING.md#the-05-release); the Studio decision is
[ADR 0015](adr/0015-phero-lang-studio-wasm-language-service.md).

Run every command from a clean clone of the repository, on `main`, with an
authenticated `gh`.

## 0. Preconditions

The release is cut only from a green tree:

```sh
scripts/ci-local.sh
scripts/ci-local.sh audit
scripts/ci-local.sh studio
pnpm -C site install --frozen-lockfile
node site/scripts/gate.mjs
gh run list --branch main --limit 1
```

The workspace version is `0.5.0`, the `CHANGELOG.md` section is
`## [0.5.0]`, and the regenerated goldens differ from 0.4.0 only in the
`pheroVersion` string. `scripts/ci-local.sh studio` must report a worker whose
`target/studio/studio.json` names `"pheroVersion": "0.5.0"`.

**Tag right after the release PR merges.** Production is built by Cloudflare
Workers Builds on every push to `main`, independent of the `Site` workflow's
release gate. From the merge until the tag publishes, the install pages name
v0.5.0 downloads that do not exist yet.

## 1. Verify the contract in a local build

```sh
cargo build -q -p phero-cli
target/debug/pherolang --version
printf 'class A { }\n' | target/debug/pherolang highlight --surface mox --format json -
target/debug/pherolang grammar --check site/packages/highlighting
```

`--version` must print `pherolang 0.5.0`. The JSON must report
`"formatVersion": 1` and `"surface": "mox"`.

## 2. Tag and publish

```sh
git switch main
git pull --ff-only
git status --short        # must be empty
git tag -a v0.5.0 -m "Phero Lang 0.5.0"
git push origin v0.5.0
```

The `Release` workflow builds the binary, checks the highlight/grammar
contract on it, builds the Studio worker with the same
`scripts/ci-local.sh studio` step CI runs, assembles `SHA256SUMS`, and
publishes the GitHub Release. If a leg fails, fix the tree, re-tag, and push
the tag again; the workflow resolves the version from the tag.

```sh
gh release view v0.5.0 --json assets -q '.assets[].name'
gh release download v0.5.0 --dir /tmp/pherolang-0.5.0
(cd /tmp/pherolang-0.5.0 && sha256sum -c SHA256SUMS)
tar -xzf /tmp/pherolang-0.5.0/pherolang-0.5.0-x86_64-unknown-linux-gnu.tar.gz \
  -C /tmp/pherolang-0.5.0
/tmp/pherolang-0.5.0/pherolang --version
```

The asset list must include `pherolang-0.5.0-x86_64-unknown-linux-gnu.tar.gz`,
`pherolang-studio-0.5.0.tar.gz`, and `SHA256SUMS`.

## 3. Verify the Studio worker

`sync-studio` downloads the worker, checks it against `SHA256SUMS` and its own
`studio.json`, and refuses a worker built from another version:

```sh
STUDIO_VERSION=0.5.0 node site/scripts/sync-studio.mjs
STUDIO_VERSION=0.5.0 node site/scripts/sync-studio.mjs --check
```

Both must exit `0`. With the worker installed, the site gate drives `/studio`
in Chromium under the production CSP:

```sh
pnpm -C site/phero-web build
PHERO_STUDIO_REQUIRED=1 node site/scripts/gate.mjs --only=studio
```

## 4. Regenerate the site data with the released binary

Before the tag, the committed site data came from the release-candidate
binary (`PHEROLANG_BIN`), because v0.4.0 predates the DSL on main. The
released asset is built from the same commit, so regenerating with it must
leave no diff:

```sh
PHEROLANG_VERSION=0.5.0 node site/scripts/fetch-pherolang.mjs
node site/scripts/sync-model.mjs
node site/scripts/sync-highlight.mjs
git diff --exit-code site/data
```

A non-empty diff is a release finding: review it rather than committing it
blindly.

## 5. Rebuild production and confirm

The build of the release PR's merge ran before the asset existed, so it
shipped the Studio fallback and logged
`sync-studio: skipped — v0.5.0 is not published`. Rebuild `main` in the
`pherolang` Worker's Workers Builds (or push any commit to `main`); that build
installs the worker. Then:

```sh
gh run list --workflow Site --limit 3
curl -fsS https://pherolang.com/install | grep -o 'v0\.5\.0' | head -1
curl -fsSI https://pherolang.com/studio/phero_lsp_wasm_bg.wasm | head -1
```

The worker request must return `200`. Open `https://pherolang.com/studio`:
the "language service unavailable" banner must be absent, and renaming
`Ticket` in `support.mox` must report problems in `support.actor` and
`support.ddd`.

## 6. If the release slips

Until v0.5.0 is published, `/studio` keeps its read-only fallback and the
committed site data stays release-candidate-built. Do not describe the site
data as released-binary-fresh, or Studio as live, before steps 4 and 5 pass.
