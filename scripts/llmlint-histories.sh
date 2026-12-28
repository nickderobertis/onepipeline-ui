#!/usr/bin/env bash
# Build the two programs llmlint's repository writes large made-up histories with, for
# the read-latency timings of `dag-ui-llmlint-ready-seconds`: `llmlint-history-scale`
# and `llmlint-test-history-scale`, both from the tag of the llmlint release the root
# package.json pins, whose tree holds the two. Installed as programs of their own: the second links llmlint-test, which no lock of this repository may hold.
#
# Usage: llmlint-histories.sh DIRECTORY
#
# Exits 0 with both in DIRECTORY, 2 on a usage error, and 1 naming the one that could
# not be built.
set -euo pipefail

if [ $# -ne 1 ] || [ -z "$1" ]; then
  echo "llmlint-histories: needs the directory to put the programs in" >&2
  echo "ACTION: run 'npx nx run dag-ui-read-latency:compile-release-server', which names it" >&2
  exit 2
fi
cd "$(dirname -- "${BASH_SOURCE[0]}")/.."
into="$1"
root="target/llmlint-histories"
repository="https://github.com/nickderobertis/llmlint"

# The generators are timed by nothing: link-time optimization would only cost time here.
export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16

tag="v$(node -p "require('./package.json').optionalDependencies['@llmlint/cli-linux-x64']")"

build() {
  local program="$1"
  # Cargo leaves a program it already installed from this tag as it is, and builds in a
  # directory it removes: `target` is a cache whose size is held to a budget.
  cargo install --quiet --locked --git "$repository" --tag "$tag" \
    --root "$root" "$program" >&2 || {
    echo "llmlint-histories: could not build $program from $tag" >&2
    echo "ACTION: read cargo's diagnostic above; check that $repository has the tag $tag and that it can be reached" >&2
    exit 1
  }
  mkdir -p "$into"
  cp "$root/bin/$program" "$into/"
}

build llmlint-history-scale
build llmlint-test-history-scale
