/**
 * `measure-run-load-on-host` measuring a run of a real runs root through its own
 * command line, as an operator runs it: the release server over that root, a real
 * browser on each view, and the figures handed back on stdout or in a file.
 */
import { execFileSync, spawn } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { expect, test } from "@playwright/test";
import { z } from "zod";
import { firstViewSchema } from "./telemetry";

const REPO = resolve(import.meta.dirname, "../../..");
const MEASURE_RUN = join(import.meta.dirname, "measure-run.mjs");
const CORPUS = join(import.meta.dirname, "../load/corpus.mjs");
const ENGINE = join(REPO, ".tools/bin/onepipeline");

/** What a host measurement hands back: the run and node it read, and their figures. */
const hostMeasurementSchema = z.object({
  run: z.string(),
  node: z.string(),
  first_view: firstViewSchema,
  rest_arrived: z.object({ overall_s: z.number(), complete: z.literal(true) }),
  history_page: z.object({
    node_before_rest_s: z.number().nullable(),
    node_after_rest_s: z.number(),
  }),
  status: z.object({
    small_s: z.null(),
    large_s: z.number(),
    checkpoint_bytes: z.number().positive(),
  }),
});

interface Root {
  readonly dir: string;
  readonly root: string;
  readonly run: string;
  /** The node `measure-run` chooses when none is named. */
  readonly busiest: string;
  /** Another node of the plan, with the most records after the busiest. */
  readonly named: string;
}

/** A small runs root from the one corpus generator, read once by the engine as any real root is. */
function realRoot(): Root {
  const dir = mkdtempSync(join(tmpdir(), "measure-run-host-"));
  const workload = join(dir, "workload.json");
  writeFileSync(
    workload,
    JSON.stringify({
      runs: 6,
      projects: 3,
      other_live_runs: 1,
      stopped_runs: 1,
      open_live_run_records_at_start: 3000,
      settled_big_records: 60,
      settled_small_records: 20,
      large: {
        state: "live",
        records: 3000,
        journal_bytes: 3_000_000,
        streams: 60,
        ordinary_spans: 100,
        session_records: 29,
        harness_spans: 50,
        checkpoint_bytes: 700_000,
        busiest_node_records: 300,
        off_graph_node_records: 200,
      },
    }),
  );
  const root = join(dir, "runs");
  const facts = z
    .object({
      openLiveRun: z.string(),
      large: z.object({ busiestNode: z.string() }),
    })
    .parse(
      JSON.parse(
        execFileSync(process.execPath, [CORPUS, root, workload], {
          encoding: "utf8",
        }),
      ),
    );
  // A real root has been read by the engine, which writes the run's checkpoint.
  execFileSync(ENGINE, ["status", facts.openLiveRun], {
    env: {
      ...process.env,
      ONEPIPELINE_RUNS_DIR: root,
      XDG_CONFIG_HOME: join(dir, "config"),
      XDG_STATE_HOME: join(dir, "state"),
      XDG_CACHE_HOME: join(dir, "cache"),
      ONEVCS_HOME: join(dir, "onevcs-home"),
      ONEPIPELINE_PROJECT_DIR: join(dir, "overrides"),
    },
    stdio: "ignore",
  });
  const run = join(root, facts.openLiveRun);
  const planned = new Set(
    z
      .object({ tasks: z.array(z.object({ id: z.string() })) })
      .parse(JSON.parse(readFileSync(join(run, "plan.json"), "utf8")))
      .tasks.map((task) => task.id),
  );
  const records = new Map<string, number>();
  for (const line of readFileSync(join(run, "events.jsonl"), "utf8").split(
    "\n",
  )) {
    if (line === "") continue;
    const node = z
      .object({ labels: z.object({ node: z.string().optional() }) })
      .parse(JSON.parse(line)).labels.node;
    if (node !== undefined) records.set(node, (records.get(node) ?? 0) + 1);
  }
  const [named] = [...records]
    .filter(([node]) => planned.has(node) && node !== facts.large.busiestNode)
    .sort((a, b) => b[1] - a[1])
    .map(([node]) => node);
  if (named === undefined) throw new Error("the corpus plans one node only");
  return {
    dir,
    root,
    run: facts.openLiveRun,
    busiest: facts.large.busiestNode,
    named,
  };
}

/** How long one measurement may take before it and everything it started stop. */
const MEASURE_DEADLINE_MS = 900_000;

/**
 * Run `measure-run.mjs` in a process group of its own and answer how it exited
 * and what it wrote. Past the deadline the whole group is asked to stop, then
 * killed: the nested runner, the servers its pages read and their browser, all
 * of which outlive a signal to the script alone and would hold the runner's CPU
 * through every test after this one.
 */
function measureRun(
  args: readonly string[],
): Promise<{ status: number | null; stdout: string; stderr: string }> {
  const child = spawn(process.execPath, [MEASURE_RUN, ...args], {
    detached: true,
    stdio: ["ignore", "pipe", "pipe"],
  });
  let stdout = "";
  let stderr = "";
  child.stdout.setEncoding("utf8").on("data", (chunk: string) => {
    stdout += chunk;
  });
  child.stderr.setEncoding("utf8").on("data", (chunk: string) => {
    stderr += chunk;
  });
  const group = (signal: NodeJS.Signals) => {
    try {
      if (child.pid !== undefined) process.kill(-child.pid, signal);
    } catch {
      // The group has already gone.
    }
  };
  const stopping = setTimeout(() => {
    stderr += `\nmeasure-run: past ${MEASURE_DEADLINE_MS / 1000} s; stopping its process group\n`;
    group("SIGTERM");
    setTimeout(() => group("SIGKILL"), 10_000).unref();
  }, MEASURE_DEADLINE_MS);
  return new Promise((done, failed) => {
    child.once("error", failed);
    child.once("close", (status) => {
      clearTimeout(stopping);
      // Anything the script left behind goes with it.
      group("SIGKILL");
      done({ status, stdout, stderr });
    });
  });
}

let host: Root;
test.beforeAll(() => {
  host = realRoot();
});
test.afterAll(() => rmSync(host.dir, { recursive: true, force: true }));

test("measure-run-load-on-host measures the node it is named into the file it is named", async () => {
  const output = join(host.dir, "measured.json");
  const run = await measureRun([
    "--runs-root",
    host.root,
    "--run",
    host.run,
    "--node",
    host.named,
    "--output",
    output,
  ]);
  expect(run.status, run.stderr).toBe(0);
  // The figures went to the file, so stdout carries nothing to mistake for them.
  expect(run.stdout).toBe("");
  const measured = hostMeasurementSchema.parse(
    JSON.parse(readFileSync(output, "utf8")),
  );
  expect(measured.run).toBe(host.run);
  expect(measured.node).toBe(host.named);
});

test("measure-run-load-on-host measures the busiest node by default and writes its figures alone on stdout", async () => {
  const run = await measureRun(["--runs-root", host.root, "--run", host.run]);
  expect(run.status, run.stderr).toBe(0);
  // stdout is the measurement and nothing else: the runner's own report goes to stderr.
  const measured = hostMeasurementSchema.parse(JSON.parse(run.stdout));
  expect(measured.run).toBe(host.run);
  expect(measured.node).toBe(host.busiest);
});
