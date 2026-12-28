#!/usr/bin/env bash
# Build the two programs llmlint's repository writes large made-up histories with, for
# the read-latency timings of `dag-ui-llmlint-ready-seconds`: `llmlint-history-scale`
# and `llmlint-test-history-scale`, both from the tag of the llmlint release the root
# package.json pins, whose tree holds the two. Installed as programs of their own: the
# second links llmlint-test, which no lock of this repository may hold.
#
# Usage: llmlint-histories.sh
#
# Exits 0 with both in target/llmlint-histories/bin, 2 on a usage error, and 1 naming the
# one that could not be built.
set -euo pipefail

if [ $# -ne 0 ]; then
  echo "llmlint-histories: takes no arguments, and was given '$*'" >&2
  echo "ACTION: run 'npx nx run dag-ui-read-latency:compile-llmlint-histories'" >&2
  exit 2
fi
cd "$(dirname -- "${BASH_SOURCE[0]}")/.."
root="target/llmlint-histories"
repository="https://github.com/nickderobertis/llmlint"

# Nothing times the generators, and each is a dependency graph no other build here shares,
# so they are built unoptimized but for the crates that write the histories out: the
# compression, the JSON and what those call. Two release builds cost a cold test-linux as
# much as the shipped server's; these cost under a third of it, and write the same histories
# in about twice the time (docs/linux-cold-cache-timing.md). Without debug assertions or
# overflow checks, which were most of what the writing ran. Every setting is given here,
# debug info's too: an install from a repository reads none of this one's
# `.cargo/config.toml`, and full debug info was a third of these builds.
export CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0
export CARGO_PROFILE_DEV_DEBUG_ASSERTIONS=false CARGO_PROFILE_DEV_OVERFLOW_CHECKS=false
# Test-linux hands both to the budgets job as an artifact, which is smaller without symbols.
export CARGO_PROFILE_DEV_STRIP=symbols
levels=()
for crate in miniz_oxide flate2 crc32fast simd-adler32 adler2 serde_json memchr itoa zmij; do
  levels+=(--config "profile.dev.package.$crate.opt-level=3")
done
for crate in llmlint-history-scale serde serde_core indexmap hashbrown foldhash; do
  levels+=(--config "profile.dev.package.$crate.opt-level=1")
done

tag="v$(node -p "require('./package.json').optionalDependencies['@llmlint/cli-linux-x64']")"

# One build directory for both, whose graphs meet in a third of the second's crates, and
# removed at the end: `target` is a cache whose size is held to a budget.
export CARGO_TARGET_DIR="$root/build"
trap 'rm -rf "$CARGO_TARGET_DIR"' EXIT

build() {
  local program="$1"
  # Cargo leaves a program it already installed from this tag as it is.
  cargo install --debug --quiet --locked "${levels[@]}" --git "$repository" --tag "$tag" \
    --root "$root" "$program" >&2 || {
    echo "llmlint-histories: could not build $program from $tag" >&2
    echo "ACTION: read cargo's diagnostic above; check that $repository has the tag $tag and that it can be reached" >&2
    exit 1
  }
}

build llmlint-history-scale
build llmlint-test-history-scale
