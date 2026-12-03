#!/usr/bin/env bash
# The pinned toolchain for the Phero Lang Studio worker (ADR 0015, ST3):
# `wasm-bindgen` (must equal the `wasm-bindgen` crate version in Cargo.lock)
# and binaryen's `wasm-opt`. Downloads the release tarballs once into
# target/studio-tools, verifies their SHA-256, and prints the two binary
# paths (`WASM_BINDGEN=…` / `WASM_OPT=…`) for `eval`.
#
# Usage: eval "$(scripts/studio-tools.sh)"
# Set WASM_BINDGEN / WASM_OPT beforehand to use your own binaries instead.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
TOOLS="$ROOT/target/studio-tools"

WASM_BINDGEN_VERSION="0.2.128"
WASM_BINDGEN_SHA256="b51f0208fdff83515a787bd8ab9ac5865ed84dabb66d0c709957bb59793c645f"
BINARYEN_VERSION="123"
BINARYEN_SHA256="e959f2170af4c20c552e9de3a0253704d6a9d2766e8fdb88e4d6ac4bae9388fe"

case "$(uname -s)-$(uname -m)" in
  Linux-x86_64) ;;
  *)
    echo "studio-tools: no pinned tarball for $(uname -s)-$(uname -m);" \
      "set WASM_BINDGEN and WASM_OPT to wasm-bindgen $WASM_BINDGEN_VERSION and binaryen $BINARYEN_VERSION" >&2
    exit 1
    ;;
esac

# The lockfile is the authority for the crate version the CLI must match.
locked="$(awk '/^name = "wasm-bindgen"$/ { getline; gsub(/version = |"/, ""); print; exit }' "$ROOT/Cargo.lock")"
if [ "$locked" != "$WASM_BINDGEN_VERSION" ]; then
  echo "studio-tools: Cargo.lock has wasm-bindgen $locked but this script pins $WASM_BINDGEN_VERSION;" \
    "bump WASM_BINDGEN_VERSION and its SHA-256 together" >&2
  exit 1
fi

fetch() { # url sha256 file
  local url="$1" sum="$2" file="$3"
  if [ ! -f "$file" ] || ! echo "$sum  $file" | sha256sum -c --status; then
    curl -sSfL --retry 4 -o "$file.part" "$url"
    echo "$sum  $file.part" | sha256sum -c --status \
      || { echo "studio-tools: SHA-256 mismatch for $url" >&2; rm -f "$file.part"; exit 1; }
    mv "$file.part" "$file"
  fi
}

mkdir -p "$TOOLS"
if [ -z "${WASM_BINDGEN:-}" ]; then
  name="wasm-bindgen-$WASM_BINDGEN_VERSION-x86_64-unknown-linux-musl"
  WASM_BINDGEN="$TOOLS/$name/wasm-bindgen"
  if [ ! -x "$WASM_BINDGEN" ]; then
    fetch "https://github.com/rustwasm/wasm-bindgen/releases/download/$WASM_BINDGEN_VERSION/$name.tar.gz" \
      "$WASM_BINDGEN_SHA256" "$TOOLS/$name.tar.gz"
    tar xzf "$TOOLS/$name.tar.gz" -C "$TOOLS" "$name/wasm-bindgen"
  fi
fi
if [ -z "${WASM_OPT:-}" ]; then
  name="binaryen-version_$BINARYEN_VERSION"
  WASM_OPT="$TOOLS/$name/bin/wasm-opt"
  if [ ! -x "$WASM_OPT" ]; then
    fetch "https://github.com/WebAssembly/binaryen/releases/download/version_$BINARYEN_VERSION/$name-x86_64-linux.tar.gz" \
      "$BINARYEN_SHA256" "$TOOLS/$name.tar.gz"
    tar xzf "$TOOLS/$name.tar.gz" -C "$TOOLS" "$name/bin/wasm-opt"
  fi
fi

echo "WASM_BINDGEN='$WASM_BINDGEN'"
echo "WASM_OPT='$WASM_OPT'"
