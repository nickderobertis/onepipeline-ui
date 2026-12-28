import { execFile } from "node:child_process";
import { existsSync, readdirSync, rmSync } from "node:fs";
import { basename, join } from "node:path";

import { expect, test } from "@playwright/test";

/**
 * The config these runs launch, named absolutely.
 *
 * Playwright resolves a relative `--config` against the nearest `package.json`
 * rather than against the working directory, so a bare `playwright.config.ts`
 * here is looked for one directory above this project and found nowhere.
 */
const TIER_DIR = join(import.meta.dirname, "..");
const TIER_CONFIG = join(TIER_DIR, "playwright.config.ts");
/** The tier's config running one journey that fails with its page open. */
const FAILING_CONFIG = join(import.meta.dirname, "forced-failure.config.ts");

/**
 * What one run of the browser tier owes another, proven by running the tier itself.
 *
 * Two runs at once is the state this host is normally in — concurrent worktrees, each
 * running its own — and fixed ports with one shared fixture path made that collide by
 * construction: a `--strictPort` Vite refusing a port the other run holds, and a
 * fixture server rebuilding the run directory the other run is asserting against. The
 * other half of that bargain is giving the directory back, including when the run
 * fails, which is when a tier that leaks one leaks one per failure.
 */

/**
 * The two journeys that touch what the runs would otherwise share. Starting the servers
 * is where the ports collide, and every server starts whatever the filter selects, so
 * this narrows to what the *fixture directory* needs: "drops a run the server stops
 * serving" takes a run out of the directory its own run is being served, which a shared
 * directory turns into the other run's fixture changing underneath it, and "surfaces a
 * telemetry read it cannot complete" needs its unreachable API to stay unreachable,
 * which is the port the stall server holds bound for exactly that reason.
 */
const JOURNEYS =
  "drops a run the server stops serving|surfaces a telemetry read it cannot complete";

/** What `e2e/global-teardown.ts` says on its way out, naming the directory it built. */
const REMOVED = /dag-ui e2e: removed fixture workspace (\S+)/g;

interface TierRun {
  ok: boolean;
  output: string;
}

/** One real run of `playwright.config.ts`, reported rather than thrown. */
function runTier(): Promise<TierRun> {
  return run(["--config", TIER_CONFIG, "--grep", JOURNEYS], {});
}

/**
 * One real run of the tier's config over a journey that fails, as attempt `attempt`
 * of a CI job: `GITHUB_RUN_ATTEMPT` is what the tier reads to decide whether a
 * failing journey keeps its trace, and it is named here rather than inherited so a
 * re-run of the CI job running this spec does not change what the spec asks.
 */
function runFailing(attempt: number): Promise<TierRun> {
  return run(["--config", FAILING_CONFIG], {
    GITHUB_RUN_ATTEMPT: String(attempt),
  });
}

function run(args: string[], env: NodeJS.ProcessEnv): Promise<TierRun> {
  return new Promise((resolve) => {
    execFile(
      "npx",
      ["playwright", "test", ...args],
      { env: { ...process.env, ...env } },
      (error, stdout, stderr) => {
        resolve({ ok: error === null, output: stdout + stderr });
      },
    );
  });
}

function workspacesOf(run: TierRun): string[] {
  return [...run.output.matchAll(REMOVED)].flatMap(([, directory]) =>
    directory === undefined ? [] : [directory],
  );
}

test("two runs of the browser tier at once stay out of each other's way", async () => {
  const [first, second] = await Promise.all([runTier(), runTier()]);

  for (const run of [first, second]) {
    expect(run.ok, run.output).toBe(true);
  }
  // Each run built, served, and then removed two fixture directories of its own. Both runs
  // getting here at all is the port half: a shared port fails the run outright.
  const directories = [workspacesOf(first), workspacesOf(second)];
  expect(directories.map((found) => found.length)).toEqual([2, 2]);
  expect(new Set(directories.flat()).size).toBe(4);
  for (const found of directories.flat()) {
    expect(existsSync(found)).toBe(false);
  }
  // And each wrote its artifacts to a directory of its own, which the other's start
  // left standing: Playwright empties a run's output directory as the run begins, so
  // a shared one is deleted under whichever run started first.
  const outputs = directories.map(([served]) =>
    join(TIER_DIR, "test-results", basename(String(served))),
  );
  try {
    for (const output of outputs) {
      expect(existsSync(join(output, ".last-run.json")), output).toBe(true);
    }
  } finally {
    for (const output of outputs) {
      rmSync(output, { recursive: true, force: true });
    }
  }
});

/**
 * The files Playwright wrote for each journey of a run, by name, relative to the
 * run's own directory under `test-results/` — the directory ci.yml's `test-linux`
 * uploads when it fails (`.github/tests/browser-artifacts.test.mjs`).
 */
function artifactsOf(output: string): string[] {
  return readdirSync(output, { recursive: true, encoding: "utf8" })
    .filter((path) => /(^|[\\/])(error-context\.md|trace\.zip)$/.test(path))
    .map((path) => basename(path))
    .sort();
}

test("a run that fails still gives its fixture directories back", async () => {
  // A journey that fails after its page drew, run as a first attempt and as a re-run
  // at once: the two runs share nothing (the test above), and a failed run is the
  // one a reader has to diagnose, from what CI kept, once the runner is gone. What
  // has to survive that is the teardown too: a tier that only cleans up after a
  // green run leaks a directory per red one, and red is exactly when a run is
  // repeated.
  const [first, rerun] = await Promise.all([runFailing(1), runFailing(2)]);

  const outputs: string[] = [];
  try {
    for (const [failed, expected] of [
      // A first attempt records no trace: snapshots cost every journey on a loaded
      // runner, and a first attempt that passes should pay nothing.
      [first, ["error-context.md"]],
      [rerun, ["error-context.md", "trace.zip"]],
    ] as const) {
      // The run's own output rides every assertion: a run that never reached its
      // teardown says why only there.
      expect(failed.ok, failed.output).toBe(false);
      const [directory, changed, ...extra] = workspacesOf(failed);
      expect(extra, failed.output).toEqual([]);
      expect(directory, failed.output).toBeDefined();
      expect(changed, failed.output).toBe(`${directory}-changed`);
      expect(existsSync(String(directory)), failed.output).toBe(false);
      expect(existsSync(String(changed)), failed.output).toBe(false);
      const output = join(
        TIER_DIR,
        "test-results",
        basename(String(directory)),
      );
      outputs.push(output);
      expect(artifactsOf(output), failed.output).toEqual(expected);
    }
  } finally {
    for (const output of outputs) {
      rmSync(output, { recursive: true, force: true });
    }
  }
});
