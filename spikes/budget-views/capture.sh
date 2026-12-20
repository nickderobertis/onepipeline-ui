#!/usr/bin/env bash
# Throwaway mock: captures all twelve images (two "before" images are copied from before/) into spikes/budget-views/images/.
# Renders in the gallery's own browser image, so the fonts match the "before" captures.
set -euo pipefail
here="$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)"
modules="$(mktemp -d)"
trap 'rm -rf "$modules"' EXIT
PLAYWRIGHT_SKIP_BROWSER_DOWNLOAD=1 npm install --silent --no-save --prefix "$modules" playwright@1.62.0
docker run --rm --user "$(id -u):$(id -g)" -e HOME=/tmp \
  -v "$here":/mock/views -v "$modules/node_modules":/mock/node_modules:ro \
  mcr.microsoft.com/playwright:v1.62.0-noble node /mock/views/capture.mjs
ls "$here/images"
