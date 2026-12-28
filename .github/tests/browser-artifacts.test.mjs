// What a failed browser journey leaves for a reader once the runner is gone: the
// job that runs `dag-ui-e2e`'s journeys uploads the directory their Playwright
// config writes results to, when the job fails, for a bounded number of days.
//
// An intermittent journey failure rarely reproduces locally, so the trace and
// error context the runner kept are the only evidence there is. The config side
// (what a failing journey writes, and that a re-run attempt writes its trace) is
// held by `apps/dag-ui-e2e/isolation/concurrent-runs.spec.ts`; this holds the
// workflow side to the same directory, read from the config itself rather than
// restated, so moving one without the other fails here.
import assert from "node:assert/strict";
import { globSync, readFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, posix, relative, resolve, sep } from "node:path";
import { test } from "node:test";
import { parse } from "yaml";

/** The job whose recipe runs the browser journeys (`scripts/ci-job.sh`). */
const JOB = "test-linux";
const RECIPE = `just ci-${JOB}`;
const UPLOAD = "actions/upload-artifact@";
/** GitHub's own ceiling on an artifact's retention. */
const MAX_RETENTION_DAYS = 90;

const ci = () => parse(readFileSync(".github/workflows/ci.yml", "utf8"));
const clone = (value) => JSON.parse(JSON.stringify(value));

/**
 * The directory every run of the browser tier writes beneath, relative to the
 * repository root.
 *
 * The config names one directory per run, after that run's fixture workspace, so
 * what a job can upload is the parent they all share. Loading the config would
 * otherwise choose ports and create a fixture directory; a recorded session is
 * how its own workers skip that, and naming one here does the same.
 */
async function browserResultsRoot() {
  process.env.DAG_UI_E2E_SESSION = JSON.stringify({
    api: 1,
    ui: 2,
    offlineApi: 3,
    offlineUi: 4,
    stalledApi: 5,
    stalledUi: 6,
    changedApi: 7,
    changedUi: 8,
    workspace: join(tmpdir(), "dag-ui-e2e-fixture-workflow-test"),
  });
  const { default: config } = await import(
    resolve("apps/dag-ui-e2e/playwright.config.ts")
  );
  return relative(process.cwd(), dirname(config.outputDir))
    .split(sep)
    .join(posix.sep);
}

const normalize = (path) => posix.normalize(String(path)).replace(/\/+$/, "");

export function uploadProblems(workflow, resultsRoot) {
  const steps = workflow.jobs?.[JOB]?.steps;
  if (!steps) return [`ci.yml has no ${JOB} job`];
  const runs = steps.findIndex((step) =>
    (step.run ?? "").trim().startsWith(RECIPE),
  );
  if (runs === -1) return [`${JOB} does not run '${RECIPE}'`];
  const uploads = steps
    .map((step, index) => ({ step, index }))
    .filter(
      ({ step }) =>
        (step.uses ?? "").startsWith(UPLOAD) &&
        normalize(step.with?.path) === resultsRoot,
    );
  if (uploads.length !== 1)
    return [`${JOB} uploads ${resultsRoot} ${uploads.length} times, not once`];
  const [{ step, index }] = uploads;
  const problems = [];
  if (index < runs)
    problems.push(`${JOB} uploads ${resultsRoot} before '${RECIPE}' runs`);
  // `always()` would do too; what must not happen is skipping the failed run.
  if (!["failure()", "always()"].includes(step.if))
    problems.push(`${JOB} uploads ${resultsRoot} if ${step.if}`);
  const days = step.with?.["retention-days"];
  if (!Number.isInteger(days) || days < 1 || days > MAX_RETENTION_DAYS)
    problems.push(
      `${JOB} keeps ${resultsRoot} for retention-days ${days}, not 1..${MAX_RETENTION_DAYS}`,
    );
  return problems;
}

test("the browser tier's config writes beneath dag-ui-e2e's test-results", async () => {
  assert.equal(await browserResultsRoot(), "apps/dag-ui-e2e/test-results");
});

// Playwright's CI default fetches the pull request's base with `--depth=1`, which makes
// the job's checkout shallow at that commit while other tasks read its merge base.
test("no Playwright config lets a run fetch into the job's checkout", async () => {
  const configs = globSync("apps/dag-ui-e2e/**/*.config.ts", {
    exclude: ["**/node_modules/**"],
  });
  // One that spreads another takes its setting from there.
  const own = configs.filter(
    (file) => !/^ {2}\.\.\.\w+,$/m.test(readFileSync(file, "utf8")),
  );
  assert.ok(own.length > 1, `found only ${own}`);
  for (const file of own) {
    const { default: config } = await import(resolve(file));
    assert.equal(config.captureGitInfo?.diff, false, file);
  }
});

test("test-linux uploads the browser tier's results when it fails", async () => {
  assert.deepEqual(uploadProblems(ci(), await browserResultsRoot()), []);
});

test("each defect in that upload is named", async () => {
  const root = await browserResultsRoot();
  const stepOf = (workflow) =>
    workflow.jobs[JOB].steps.find(
      (step) =>
        (step.uses ?? "").startsWith(UPLOAD) &&
        normalize(step.with?.path) === root,
    );
  const cases = [
    [
      (w) => {
        w.jobs[JOB].steps = w.jobs[JOB].steps.filter((s) => s !== stepOf(w));
      },
      `${JOB} uploads ${root} 0 times, not once`,
    ],
    [
      (w) => {
        stepOf(w).with.path = "apps/dag-ui-e2e/somewhere-else/";
      },
      `${JOB} uploads ${root} 0 times, not once`,
    ],
    [
      (w) => {
        stepOf(w).if = "success()";
      },
      `${JOB} uploads ${root} if success()`,
    ],
    [
      (w) => {
        delete stepOf(w).if;
      },
      `${JOB} uploads ${root} if undefined`,
    ],
    [
      (w) => {
        delete stepOf(w).with["retention-days"];
      },
      `${JOB} keeps ${root} for retention-days undefined, not 1..${MAX_RETENTION_DAYS}`,
    ],
    [
      (w) => {
        const steps = w.jobs[JOB].steps;
        const upload = stepOf(w);
        w.jobs[JOB].steps = [upload, ...steps.filter((s) => s !== upload)];
      },
      `${JOB} uploads ${root} before '${RECIPE}' runs`,
    ],
  ];
  for (const [mutate, problem] of cases) {
    const workflow = clone(ci());
    mutate(workflow);
    assert.deepEqual(uploadProblems(workflow, root), [problem]);
  }
  // And a config that wrote somewhere the job does not upload is caught too.
  assert.deepEqual(uploadProblems(ci(), "apps/dag-ui-e2e/elsewhere"), [
    `${JOB} uploads apps/dag-ui-e2e/elsewhere 0 times, not once`,
  ]);
});
