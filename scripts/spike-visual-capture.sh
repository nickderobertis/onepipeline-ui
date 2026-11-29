#!/usr/bin/env bash
# SPIKE MOCK (spike-visual, user-words-in-briefs): re-captures every image of the
# spike report. Throwaway, never lands.
#   SPIKE_OUT=<dir> bash scripts/spike-visual-capture.sh
# The API is the released onepipeline-api 0.92.0 (this branch's base, v0.92.0), whose
# embedded bundle is the unchanged base's view — the "before". The "after" shots are a
# `vite preview` of this branch's mock bundle against the same API.
set -euo pipefail
cd "$(dirname "$0")/.."
out="${SPIKE_OUT:?set SPIKE_OUT to the directory the images go to}"
mkdir -p "$out"
work="${ONEPIPELINE_NODE_SCRATCH_DIR:-$(mktemp -d)}/spike-target"
real="$(readlink -f "$(command -v onepipeline-api)")"
binary="$(dirname "$real")/../../onepipeline-api-cli-linux-x64/bin/onepipeline-api"
mkdir -p "$work/debug"
cp "$binary" "$work/debug/onepipeline-api"
"$work/debug/onepipeline-api" --version
(cd apps/dag-ui && npx vite build >/dev/null)
cd apps/dag-ui-e2e
CARGO_TARGET_DIR="$work" SPIKE_OUT="$(cd "$out" && pwd)" \
  npx playwright test --config screenshots.config.ts spike-visual.screens.spec.ts --reporter=line
