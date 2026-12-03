#!/usr/bin/env node
/**
 * The runner `dag-ui-drawer-open-thread-ms` measures with.
 *
 * It reads the openings of panels' worker conversation that the
 * conversation-focus journeys recorded on their last run (`drawer-open.ts`),
 * reports the median of their main-thread time and, as the breakdown, each
 * opening's figures and the median of each phase, through the onebudgetspec
 * reporter. It compares nothing — the threshold is the budgets file's — and
 * runs no journey.
 *
 *   node apps/dag-ui-e2e/drawer-open-budget.mjs \
 *     --telemetry apps/dag-ui-e2e/telemetry/drawer-open
 *
 * Paths are read from the repository root, wherever it is run from. An opening
 * the directory lacks is refused rather than read as one that cost nothing.
 *
 * Exits 0 once the figure is reported, 1 when the recorded openings cannot be
 * read (missing, malformed, or under another opening's name), and 2 on a usage
 * error (an unknown option or no `--telemetry`).
 */

import { readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import { report } from "@onebudgetspec/sdk";
import { DRAWER_OPENINGS, drawerOpenSchema } from "./drawer-open.ts";

class UsageError extends Error {}

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
const PHASES = ["script_ms", "layout_ms", "style_ms", "other_ms", "wall_ms"];
const ACTION =
  "ACTION: run dag-ui-e2e:test on this tree, whose conversation-focus journeys record it";

function opening(directory, name) {
  let text;
  try {
    text = readFileSync(join(directory, `${name}.json`), "utf8");
  } catch (error) {
    throw new Error(
      `no ${name} opening is recorded (${error.code}); ${ACTION}`,
    );
  }
  const parsed = drawerOpenSchema.safeParse(JSON.parse(text));
  if (!parsed.success)
    throw new Error(
      `the ${name} opening is not what the journeys record (${parsed.error.issues
        .map((issue) => `${issue.path.join(".")}: ${issue.message}`)
        .join("; ")}); ${ACTION}`,
    );
  if (parsed.data.opening !== name)
    throw new Error(`${name}.json records ${parsed.data.opening}; ${ACTION}`);
  return parsed.data;
}

function median(values) {
  const sorted = [...values].sort((left, right) => left - right);
  const middle = Math.floor(sorted.length / 2);
  return sorted.length % 2 === 1
    ? sorted[middle]
    : (sorted[middle - 1] + sorted[middle]) / 2;
}

try {
  const { values } = parseArgs({ options: { telemetry: { type: "string" } } });
  if (!values.telemetry) throw new UsageError("--telemetry is required");
  const directory = resolve(ROOT, values.telemetry);
  const openings = DRAWER_OPENINGS.map((name) => opening(directory, name));
  const value = median(openings.map((each) => each.thread_ms));
  report(
    value,
    JSON.stringify({
      openings: Object.fromEntries(
        openings.map(({ opening: name, ...figures }) => [name, figures]),
      ),
      median_by_phase: Object.fromEntries(
        PHASES.map((phase) => [
          phase,
          median(openings.map((each) => each[phase])),
        ]),
      ),
    }),
  );
  console.log(JSON.stringify({ metric: "drawer-open-thread-ms", value }));
} catch (error) {
  console.error(`drawer-open-budget: ${error.message}`);
  process.exitCode =
    error instanceof UsageError || error.code?.startsWith("ERR_PARSE_ARGS_")
      ? 2
      : 1;
}
