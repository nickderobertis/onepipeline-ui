/**
 * `telemetry/project-outputs/*.json`, declared once: what each project-page
 * journey of `dag-ui-project-centric.spec.ts` cost the plan store — per tab, the
 * page's opens, its refreshes from the Outputs section, the `run.changed` frames
 * it received for the project and the outputs requests it sent — which
 * `project-outputs-budget.mjs` reads for `dag-ui-project-outputs-reads-per-hour`.
 * Producer and consumer parse through the one schema here.
 *
 * One file per journey, named for it, so a journey retried in a fresh worker
 * replaces its own record rather than adding a second.
 */

import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { z } from "zod";

/** Where the journeys record, beside the other telemetry of this project. */
export const PROJECT_OUTPUTS_DIR = join(
  import.meta.dirname,
  "telemetry",
  "project-outputs",
);

/**
 * The journeys one whole run of the project-page journeys records: the page's
 * own reads, and the budget's workload — a compressed hour of two tabs.
 */
export const PROJECT_OUTPUT_JOURNEYS = [
  "page-reads",
  "hour-of-two-tabs",
] as const;

/** The journey whose tabs' outputs requests, summed, are the budget's figure. */
export const HOUR_JOURNEY = "hour-of-two-tabs";

const count = z.number().int().nonnegative();

/** One tab's page views and what they asked of the plan store. */
export const tabSchema = z.object({
  opens: count,
  refreshes: count,
  /** `run.changed` frames the tab received for the project. */
  frames: count,
  /** Requests the tab sent to the outputs route, each one plan-store listing. */
  outputs_requests: count,
});
export type TabReads = z.infer<typeof tabSchema>;

export const projectOutputsSchema = z.object({
  journey: z.enum(PROJECT_OUTPUT_JOURNEYS),
  /** When the journey ran: a record left from an earlier run says so. */
  recorded_at: z.iso.datetime(),
  tabs: z.array(tabSchema).min(1),
});
export type ProjectOutputsRecord = z.infer<typeof projectOutputsSchema>;

/** Write `journey`'s record, replacing whatever an earlier run left. */
export function recordProjectOutputs(
  journey: (typeof PROJECT_OUTPUT_JOURNEYS)[number],
  tabs: readonly TabReads[],
): void {
  mkdirSync(PROJECT_OUTPUTS_DIR, { recursive: true });
  const record = projectOutputsSchema.parse({
    journey,
    recorded_at: new Date().toISOString(),
    tabs,
  });
  writeFileSync(
    join(PROJECT_OUTPUTS_DIR, `${journey}.json`),
    `${JSON.stringify(record, null, 2)}\n`,
  );
}
