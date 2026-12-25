import type { TelemetryClient } from "@onepipeline-ui/telemetry-client";
import { useRead } from "../../lib/useRead";
import { hourOf, OPENING_DAYS } from "./budget-window";

const WINDOW_MS = OPENING_DAYS * 24 * 60 * 60 * 1000;

/**
 * How many budgets are worse and not yet fixed over every repository the Budgets
 * page covers, read once `ready` and again whenever a look `found` newer results.
 */
export function useOpenRegressions(
  client: TelemetryClient,
  ready: boolean,
  found: number,
): number | undefined {
  return useRead(
    ready ? "open-regressions" : undefined,
    () =>
      client.countOpenRegressions(
        hourOf(new Date(Date.now() - WINDOW_MS).toISOString()),
      ),
    found,
  ).value;
}
