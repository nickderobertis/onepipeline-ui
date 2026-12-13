#!/usr/bin/env node
/**
 * The runner `dag-ui-project-outputs-reads-per-hour` measures with.
 *
 * It reads what the project-page journeys recorded on their last run
 * (`project-outputs.ts`) and reports, through the onebudgetspec reporter, the
 * outputs requests every tab of the compressed hour sent, summed — each one
 * plan-store listing, as `tests/e2e/plan_outputs.rs` holds — and, as the
 * breakdown, each journey's opens, refreshes, `run.changed` frames and outputs
 * requests per tab. It compares nothing — the threshold is the budgets file's —
 * and runs no journey.
 *
 *   node apps/dag-ui-e2e/project-outputs-budget.mjs \
 *     --telemetry apps/dag-ui-e2e/telemetry/project-outputs
 *
 * Paths are read from the repository root, wherever it is run from. A journey
 * the directory lacks is refused rather than read as one that read nothing.
 *
 * Exits 0 once the figure is reported, 1 when the recorded journeys cannot be
 * read (missing, malformed, or under another journey's name), and 2 on a usage
 * error (an unknown option or no `--telemetry`).
 */

import { readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import { report } from "@onebudgetspec/sdk";
import {
  HOUR_JOURNEY,
  PROJECT_OUTPUT_JOURNEYS,
  projectOutputsSchema,
} from "./project-outputs.ts";

class UsageError extends Error {}

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
const ACTION =
  "ACTION: run dag-ui-e2e:test on this tree, whose project-page journeys record it";

function journey(directory, name) {
  let text;
  try {
    text = readFileSync(join(directory, `${name}.json`), "utf8");
  } catch (error) {
    throw new Error(
      `no ${name} journey is recorded (${error.code}); ${ACTION}`,
    );
  }
  const parsed = projectOutputsSchema.safeParse(JSON.parse(text));
  if (!parsed.success)
    throw new Error(
      `the ${name} journey is not what the journeys record (${parsed.error.issues
        .map((issue) => `${issue.path.join(".")}: ${issue.message}`)
        .join("; ")}); ${ACTION}`,
    );
  if (parsed.data.journey !== name)
    throw new Error(`${name}.json records ${parsed.data.journey}; ${ACTION}`);
  return parsed.data;
}

try {
  const { values } = parseArgs({ options: { telemetry: { type: "string" } } });
  if (!values.telemetry) throw new UsageError("--telemetry is required");
  const directory = resolve(ROOT, values.telemetry);
  const journeys = PROJECT_OUTPUT_JOURNEYS.map((name) =>
    journey(directory, name),
  );
  const hour = journeys.find((each) => each.journey === HOUR_JOURNEY);
  const value = hour.tabs.reduce((sum, tab) => sum + tab.outputs_requests, 0);
  report(
    value,
    JSON.stringify({
      journeys: Object.fromEntries(
        journeys.map(({ journey: name, recorded_at, tabs }) => [
          name,
          { recorded_at, tabs },
        ]),
      ),
    }),
  );
  console.log(JSON.stringify({ metric: "project-outputs-reads", value }));
} catch (error) {
  console.error(`project-outputs-budget: ${error.message}`);
  process.exitCode =
    error instanceof UsageError || error.code?.startsWith("ERR_PARSE_ARGS_")
      ? 2
      : 1;
}
