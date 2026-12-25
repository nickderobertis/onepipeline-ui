#!/usr/bin/env bash
# Throwaway spike. Captures every image of the report into spikes/llmlint-views/out/.
#   bash spikes/llmlint-views/capture.sh [--keep-before]
# --keep-before redraws the mocks over the "before" pictures an earlier run left in out/.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"; root="$(cd "$here/../.." && pwd)"; cd "$root"
out="$here/out"; mkdir -p "$out"

if [ "${1:-}" != "--keep-before" ]; then
  # View 11, before: the published gallery's Host page, held to this tree's baseline digest.
  git fetch -q origin gh-pages
  git show FETCH_HEAD:x86_64/12-host-1440x900.png > "$out/11-dag-ui-rules-before.png"
  want="$(node -p 'require("./shots/baseline/x86_64.json").shots.find(s=>s.name==="12-host"&&s.toggles.viewport==="1440x900").hash')"
  echo "$want  $out/11-dag-ui-rules-before.png" | sha256sum -c -

  # View 10, before: the gallery holds no llmlint session, so the gallery's own
  # conversation capture is taken with the llmlint row opened instead of the judge's.
  spec=apps/dag-ui-e2e/llmlint-session.screens.spec.ts
  trap 'rm -f "$root/$spec"; rm -rf "$out/live"' EXIT
  sed "s/aria-label^='worker · judge'/aria-label^='llmlint'/" apps/dag-ui-e2e/gallery.screens.spec.ts > "$spec"
  SHOTS_OUT="$out/live" bash scripts/visual-capture.sh llmlint-session --grep "at 1440x900 captures A conversation in the right panel"
  cp "$out/live/08-conversation-1440x900.png" "$out/10-dag-ui-llmlint-session-before.png"
fi

# The mocks, drawn in the capture's own container so both share its fonts.
version="$(node -p 'require("./apps/dag-ui-e2e/package.json").devDependencies["@playwright/test"]')"
docker run --rm --ipc=host --user "$(id -u):$(id -g)" --env HOME=/tmp --volume "$root:/work" --workdir /work \
  "mcr.microsoft.com/playwright:v$version-noble" node spikes/llmlint-views/shoot.mjs
