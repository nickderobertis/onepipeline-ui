#!/usr/bin/env bash
# The one entry point to this workspace's Nx.
#
# Nx lives in `node_modules/.bin`, which a fresh clone does not have, so every
# invocation heals through `scripts/workspace-install.sh` first. That is what lets
# `just check` work from a clean clone without a separate "install the orchestrator"
# step, and what keeps one recipe from failing with `nx: command not found` while
# another quietly repaired it.
#
# Nx's own streams are handed straight through: every target here shells out to a
# language-native tool (cargo, clippy, rustdoc), whose diagnostics already name
# the exact problem and its fix. Wrapping them would bury the signal.
#
# Nx orchestrates targets; it is never a runtime dependency of the scripts it
# runs.
# llmlint: ignore-file[tool_output_is_signal] this is the wrapper, not a step: every
# target it fans out shells to cargo, clippy, rustdoc, biome, tsc, vitest or
# playwright, and their diagnostics are the whole reason a reader ran it. Quieting
# the successful ones would also quiet which project a failing one was, because Nx
# is what names the project.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT" || {
  echo "nx: cannot enter the repository root $ROOT" >&2
  echo "ACTION: run this from a checkout whose directories are readable" >&2
  exit 1
}

# The daemon is a long-lived background process per workspace root that buys
# about a tenth of a second here; it is not worth a resident process the gate
# never reaps. `NX_DAEMON=true` still turns it back on for anyone who wants it.
export NX_DAEMON="${NX_DAEMON-false}"
# Load Nx's graph plugins in its own process. Isolated, each plugin is a Node
# process of its own that every invocation starts and stops: planning this
# workspace's graph took 1.74 CPU-seconds that way and 0.63 without.
export NX_ISOLATE_PLUGINS="${NX_ISOLATE_PLUGINS-false}"
# Keep a daemon that *is* turned back on from fetching its own private `nx@latest`
# for housekeeping: this workspace's pinned Nx is the only one that may run.
export NX_USE_LOCAL=true

# Its exit code is passed through: it names which of its refusals this was.
bash "$ROOT/scripts/workspace-install.sh" || exit $?

# The npm-written shim rather than a path inside the package: Nx has moved its
# bin entry between releases, and the shim is the one name that cannot.
NX_BIN="node_modules/.bin/nx"
[ -e "$NX_BIN" ] || NX_BIN="node_modules/.bin/nx.cmd"

exec "$NX_BIN" "$@"
