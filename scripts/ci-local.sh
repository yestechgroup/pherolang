#!/bin/bash
# Local replication of .github/workflows/ci.yml — the CI gates, exactly,
# before pushing. Run this until every step reports *-OK; only then push
# (GitHub Actions credits are not a test bench).
#
# This script is the SINGLE SOURCE OF TRUTH for the gate sequence and the
# fixture-glob list: ci.yml's steps invoke the subcommands below, so local
# and remote can never drift (issue #121). Adding a fixture directory or
# surface means editing FIXTURE_FORMAT_GLOBS here — in exactly one file.
#
# Mirrors CI's env: CARGO_INCREMENTAL=0 and RUSTFLAGS="-C debuginfo=0"
# (the dsntk disk-budget tweak, workflow env block), and the Tests step
# runs under TMPDIR=$PWD/target/tmp with --jobs 2 (the doctest SIGBUS
# remedy — the AGENTS.md testing-quirks gotcha). That env block lives once,
# in scripts/ci-env.sh, shared with scripts/regen-goldens.sh so a
# regenerated golden is byte-identical to the one this gate compares.
# Small-machine guardrails: nice, orphaned rustc/lld killed between steps,
# plus the informational disk-budget print/warning before the build (issue
# #261). On a beefier machine you can drop the nice and the job cap.
#
# Usage: scripts/ci-local.sh [all|build|rebrand|site-inputs|docs-lint|test|clippy|fmt|receipt|docs|audit|mutants]
#        (default: all — the full sequence; ~30-60 min cold)
#
# Exit status: non-zero when any step printed a *-FAIL marker. `all` still
# runs every step, so one run reports every gate, then exits non-zero.
set -u
. "$(dirname "$0")/ci-env.sh" || exit 1

# Every gate step prints an X-OK or X-FAIL marker. `fail` prints the marker
# and records it, and the script exits non-zero at the end when any step
# failed. A red marker is therefore a red CI step: before this, every step
# exited 0, so CI stayed green whatever the markers said.
GATE_FAILED=0
fail() { echo "$*"; GATE_FAILED=1; }

step() { echo; echo "=== $1 ==="; }
kill_orphans() {
  pkill -f "[r]ustc" 2>/dev/null
  pkill -f "[r]ust-lld" 2>/dev/null
  sleep 1
}

# Disk budget (issue #261): cargo never collects the old hashes under
# target/debug/build/<pkg>/<hash>/out/, and with the workspace default
# debuginfo=2 one worktree has reached 100+ GB. When the filesystem fills,
# doctest linking dies with `ld terminated with signal 7 [Bus error]` — the
# #87-class failure, disk-induced (see the AGENTS.md operational bullet).
# Informational only: this warns, and never changes a gate's pass/fail
# semantics. Override the floor with PHERO_DISK_MIN_GB.
PHERO_DISK_MIN_GB="${PHERO_DISK_MIN_GB:-20}"
case "$PHERO_DISK_MIN_GB" in
  '' | *[!0-9]*) PHERO_DISK_MIN_GB=20 ;;
esac
disk_budget() {
  echo "--- disk budget (warn only; floor ${PHERO_DISK_MIN_GB} GB, PHERO_DISK_MIN_GB) ---"
  df -h .
  if [ -d target ]; then
    du -sh target
  else
    echo "target: absent (cold build)"
  fi
  free_gb=$(df -Pk . | awk 'NR == 2 { printf "%d", $4 / 1024 / 1024 }')
  if [ "${free_gb:-0}" -lt "$PHERO_DISK_MIN_GB" ]; then
    echo "WARNING: ${free_gb} GB free on this filesystem, below the ${PHERO_DISK_MIN_GB} GB floor."
    echo "  Reclaim safely (workspace crates only; external deps survive):"
    echo "    rm -rf target/debug/build/phero-*"
    echo "  Never delete target/debug/build wholesale: it is the live build cache."
  fi
}

# The `pherolang fmt --check` fixture gate — the one copy of the list.
#
# Directory arguments are used where the gate set is provably identical to
# the expansion (examples/, patterns/ifml/, and every conformance surface
# directory whose model files are all canonical — the formatter-golden
# `X.fmt.<ext>` skip is built into directory mode). A deliberate glob
# remains where a directory would WIDEN the gate:
# - tests/conformance/models/: holds the formatter's non-canonical golden
#   sources (models/events.evt, models/deploy.deploy, models/usecases.uc,
#   models/cmmn.cmmn, models/dmn.dmn) next to the canonical files the globs
#   name — a directory scan here would fail by design (issue #224). Moving
#   those sources to their own directory would let this become a directory
#   argument; that rename is a follow-up, not a side effect.
# Every other `tests/conformance/<surface>/` directory is recruited whole
# (ddd, usecases, cmmn, dmn, ifml), including the imported companion
# domains, policies, and contracts — they are committed canonical and are
# gated as such (issue #224).
FIXTURE_FORMAT_GLOBS=(
  examples
  patterns/ifml
  tests/conformance/events
  tests/conformance/deploy
  tests/conformance/graph
  tests/conformance/rune-import
  tests/conformance/models/*.mox
  tests/conformance/models/*.actor
  tests/conformance/ddd
  tests/conformance/usecases
  tests/conformance/cmmn
  tests/conformance/dmn
  tests/conformance/intents
  tests/conformance/ifml
  tests/rune/fmt
)

step_build() {
  step "CI 1/8: cargo build --workspace --all-targets"
  disk_budget
  nice -n 19 cargo build --workspace --all-targets \
    && wasm_check \
    && echo "BUILD-OK" || fail "BUILD-FAIL"
  kill_orphans
}

# The wasm32 gate (ADR 0015, pherolang#487/#488): the compile path and the
# language-server core build for the browser worker — the driver without its
# `fs` feature (every file arrives as host input), the LSP without stdio or
# the disk (tower-lsp-server's runtime-agnostic mode), and the Studio worker
# crate itself — clippy'd here, since natively it is empty. Warnings fail it, like
# every other gate; the extra flag only touches the wasm32 units.
wasm_check() {
  RUSTFLAGS="$RUSTFLAGS -D warnings" nice -n 19 cargo check \
    --target wasm32-unknown-unknown -p phero-driver --no-default-features \
    && RUSTFLAGS="$RUSTFLAGS -D warnings" nice -n 19 cargo check \
      --target wasm32-unknown-unknown -p phero-lsp --no-default-features \
      --features runtime-agnostic \
    && nice -n 19 cargo clippy --target wasm32-unknown-unknown -p phero-lsp-wasm \
      -- -D warnings
}

# The platform and rebrand guards (issue pherolang#284, epic pherolang#270):
# fail on a revived non-Linux platform token or a revived pre-0.3 name.
# Both run early and cheaply — before the expensive test step — because a
# reintroduced platform claim or old name is a documentation/identifier
# regression no other gate can see. The contracts they enforce are
# docs/adr/0004 and docs/NAMING.md.
step_rebrand() {
  step "CI 2/8: platform + rebrand + site-input guards (scripts/check-platforms.sh, scripts/check-rebrand.sh, site/scripts/check-inputs.mjs)"
  ./scripts/check-platforms.sh && echo "PLATFORMS-STEP-OK" || fail "PLATFORMS-STEP-FAIL"
  ./scripts/check-rebrand.sh && echo "REBRAND-STEP-OK" || fail "REBRAND-STEP-FAIL"
  site_inputs
}

# The site's inputs, checked from the DSL side (pherolang#449): the Site
# workflow fires on `site/**` only, so a DSL PR that moves an excerpted
# block of examples/support/* or edits a docs fence must fail here instead
# of merging green and breaking the next site build. Node builtins only —
# no pnpm install, no binary — so it rides with the cheap guards.
site_inputs() {
  node site/scripts/check-inputs.mjs && echo "SITE-INPUTS-OK" || fail "SITE-INPUTS-FAIL"
}

# The documentation quality gate (docs/documentation/EDITORIAL_POLICY.md and
# CONTENT_MODEL.md): frontmatter, heading sets, page placement, terminology,
# implementation vocabulary, issue references, template drift, and every
# compilable Guide example. It needs only the binary step 1 built, and a
# documentation regression should fail fast — before the test step.
step_docs_lint() {
  step "CI 3/8: documentation quality (pherolang docs lint)"
  nice -n 19 cargo run -q -p phero-cli -- docs lint && echo "DOCS-LINT-OK" || fail "DOCS-LINT-FAIL"
}

step_test() {
  step "CI 4/8: TMPDIR=\$PWD/target/tmp cargo test --workspace --jobs 2"
  # Issue #261: the test step recreates target/tmp, so clear the previous
  # run's leftovers first (doctest linking writes there; a stale pile of
  # scratch artifacts is exactly the disk pressure this budgets).
  rm -rf target/tmp/* 2>/dev/null
  mkdir -p target/tmp
  test_log=target/tmp/ci-local-tests.log
  if nice -n 19 cargo test --workspace --jobs 2 > "$test_log" 2>&1; then
    grep "test result:" "$test_log" | tail -20
    echo "TESTS-OK"
  else
    grep -E "test result:|FAILED|panicked at|error\[|^error" "$test_log" | head -80
    fail "TESTS-FAIL (full output: $test_log)"
  fi
  kill_orphans
}

step_clippy() {
  step "CI 5/8: clippy -D warnings"
  nice -n 19 cargo clippy --workspace --all-targets -- -D warnings && echo "CLIPPY-OK" || fail "CLIPPY-FAIL"
  kill_orphans
}

step_fmt() {
  step "CI 6/8: format check"
  nice -n 19 cargo fmt --all -- --check && echo "RUSTFMT-OK" || fail "RUSTFMT-FAIL"
  nice -n 19 cargo run -q -p phero-cli -- fmt --check "${FIXTURE_FORMAT_GLOBS[@]}" \
    && echo "PHEROFMT-OK" || fail "PHEROFMT-FAIL"
  # The generated editor grammar package is a golden too (SH5/SH8). `--check`
  # is Rust-only and byte-compares `site/packages/highlighting`, so a hand edit
  # or a metadata change without regeneration fails here without needing Node.
  nice -n 19 cargo run -q -p phero-cli -- grammar --check site/packages/highlighting \
    && echo "GRAMMAR-CHECK-OK" || fail "GRAMMAR-CHECK-FAIL"
  kill_orphans
}

# The receipt freshness gate (issue #207): regenerate the flagship receipt
# from the sources it names and byte-compare with the committed file. The
# receipt is a golden — a source, artifact, or register change without
# regeneration is red here, with the exact command to run (the same
# regenerate-and-compare discipline as the fmt fixture gate).
step_receipt() {
  step "CI 7/8: receipt freshness (pherolang verify --check-fresh)"
  if nice -n 19 cargo run -q -p phero-cli -- verify --check-fresh \
      examples/artifacts/support.receipt.json; then
    echo "RECEIPT-OK"
  else
    fail "RECEIPT-FAIL"
    echo "Regenerate the flagship receipt (and read the diff — it is the spec):"
    echo "  cargo run -q -p phero-cli -- verify \\"
    echo "    examples/support/support.actor examples/support/support.cmmn \\"
    echo "    examples/support/support.ddd examples/support/support.deploy \\"
    echo "    examples/support/support.dmn examples/support/support.evt \\"
    echo "    examples/support/support.ifml examples/support/support.intent \\"
    echo "    examples/support/support.mox \\"
    echo "    examples/support/support.uc \\"
    echo "    -o examples/artifacts/support.receipt.json"
  fi
  kill_orphans
}

step_docs() {
  # The strict rustdoc gate: broken intra-doc links are warnings by
  # default; -D warnings makes them errors (issue #175). cargo doc runs no
  # doctests, but it inherits the script's TMPDIR export like every step.
  step "CI 8/8: RUSTDOCFLAGS=-D warnings cargo doc --workspace --no-deps"
  nice -n 19 env RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps \
    && echo "DOC-OK" || fail "DOC-FAIL"
  kill_orphans
}

# Optional subcommand: the advisory/license/supply-chain gate that CI runs
# as separate fast jobs (`audit` + `deny`), locally in one shot.
if [ "${1:-}" = "audit" ]; then
  step "audit: cargo deny check + cargo audit"
  nice -n 19 cargo deny check && echo "DENY-OK" || fail "DENY-FAIL"
  nice -n 19 cargo audit && echo "AUDIT-OK" || fail "AUDIT-FAIL"
  exit "$GATE_FAILED"
fi

# Optional subcommand (issue #208): the anti-vacuity mutant harness CI runs as
# its own fast job. A survivor must turn the job red without blocking the
# seven-step gate, so this one exits non-zero immediately on a red
# run — CI invokes it directly (`scripts/ci-local.sh mutants`). It mutates the
# tree per row and builds test binaries, which is why it is never part of
# `all` and why it insists on a clean tree.
# The Phero Lang Studio worker (ADR 0015, ST3): build `phero-lsp-wasm` with
# the pinned wasm-bindgen + wasm-opt (scripts/studio-tools.sh fetches them),
# enforce the brotli budget, and drive the built worker from Node through
# initialize -> didOpen -> publishDiagnostics -> hover -> cross-file
# definition. Its own CI job (`studio`), never in `all`: it needs Node and
# the two downloaded tools.
step_studio() {
  step "studio: worker build + Node test (scripts/build-studio-wasm.sh)"
  local out="$PWD/target/studio"
  if nice -n 19 ./scripts/build-studio-wasm.sh "$out" \
    && STUDIO_DIR="$out" node --test crates/phero-lsp-wasm/tests/studio.test.mjs; then
    echo "STUDIO-OK"
  else
    echo "STUDIO-FAIL"
    exit 1
  fi
}

step_mutants() {
  step "mutants: #208 anti-vacuity (scripts/mutants.sh)"
  if nice -n 19 ./scripts/mutants.sh; then
    echo "MUTANTS-OK"
  else
    echo "MUTANTS-FAIL"
    exit 1
  fi
}

# Optional subcommand (RN5, issue #396): the Rune parity deep gate. It needs
# JDK 21 + Maven (the Java `com.regnosys.rosetta` oracle, tools/rune-oracle-dumper)
# and network (Maven Central, and the CDM corpus from github.com/finos), so it is
# never part of `all`: the default gate stays offline and Java-free. CI runs it
# nightly (.github/workflows/rune-oracle.yml). It checks, in order:
#   1. the committed tests/rune/oracle goldens against the oracle (--goldens);
#   2. the whole legacy CDM 6.7.0 corpus against the oracle (--cdm);
#   3. the pinned master CDM corpus against tests/rune/cdm/master-snapshot.json,
#      with PHERO_REQUIRE_CDM=1 so an absent corpus fails instead of skipping.
step_rune_oracle() {
  step "rune-oracle: Rune parity deep gate (Java oracle + CDM corpus)"
  local missing=""
  for tool in java mvn python3 git; do
    command -v "$tool" >/dev/null 2>&1 || missing="$missing $tool"
  done
  if [ -n "$missing" ]; then
    echo "rune-oracle needs:$missing (JDK 21 + Maven for the oracle, git for the CDM corpus)"
    echo "RUNE-ORACLE-FAIL"
    exit 1
  fi
  nice -n 19 cargo build -p phero-cli \
    && (cd tools/rune-oracle-dumper && mvn -q compile) \
    && python3 scripts/rune/oracle_compare.py --goldens \
    && scripts/rune/fetch-cdm.sh legacy \
    && python3 scripts/rune/oracle_compare.py --cdm \
    && scripts/rune/fetch-cdm.sh master \
    && PHERO_REQUIRE_CDM=1 nice -n 19 cargo test -p phero-driver --test rune_cdm \
    && echo "RUNE-ORACLE-OK" || { echo "RUNE-ORACLE-FAIL"; exit 1; }
}

case "${1:-all}" in
  build)  step_build ;;
  rebrand) step_rebrand ;;
  site-inputs) step "site-input guard (site/scripts/check-inputs.mjs)"; site_inputs ;;
  docs-lint) step_docs_lint ;;
  test)   step_test ;;
  clippy) step_clippy ;;
  fmt)    step_fmt ;;
  receipt) step_receipt ;;
  docs)   step_docs ;;
  mutants) step_mutants ;;
  studio) step_studio ;;
  rune-oracle) step_rune_oracle ;;
  all)
    step_build
    step_rebrand
    step_docs_lint
    step_test
    step_clippy
    step_fmt
    step_receipt
    step_docs
    echo
    echo "ALL EIGHT STEPS MUST END IN *-OK BEFORE PUSHING."
    ;;
  *)
    echo "usage: scripts/ci-local.sh [all|build|rebrand|site-inputs|docs-lint|test|clippy|fmt|receipt|docs|audit|mutants|studio|rune-oracle]" >&2
    exit 2
    ;;
esac
if [ "$GATE_FAILED" -ne 0 ]; then
  echo "CI-LOCAL-FAILED: at least one step above reported *-FAIL"
  exit 1
fi
echo "CI-LOCAL-DONE"
