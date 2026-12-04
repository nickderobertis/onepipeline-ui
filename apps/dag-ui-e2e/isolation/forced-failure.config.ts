import { join } from "node:path";
import { defineConfig } from "@playwright/test";
import tier from "../playwright.config";

/**
 * The browser tier's own configuration, made to run one journey that fails with a
 * page open — so what a failed journey leaves behind is what the tier itself leaves.
 *
 * `concurrent-runs.spec.ts` launches this rather than the journeys with a short
 * `--timeout`: a timeout too short to pass is also too short to finish opening a
 * browser context, so nothing it fails ever had a page, and a failure with no page
 * writes neither an error context nor a trace. Everything else is spread from
 * `playwright.config.ts` — its output directory, its trace setting, its servers and
 * its teardown — because those are what the spec holds; only which journey runs, and
 * from where, is this file's.
 */
export default defineConfig({
  ...tier,
  testDir: import.meta.dirname,
  // The tier's lanes select the tier's journeys, and would override `testMatch` here.
  projects: undefined,
  testMatch: "forced-failure.journey.ts",
  testIgnore: [],
  workers: 1,
  // Named from here: the tier's is relative to the directory above this one.
  globalTeardown: join(import.meta.dirname, "../global-teardown.ts"),
});
