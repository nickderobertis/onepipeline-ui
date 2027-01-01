import { execFileSync, spawnSync } from "node:child_process";
import {
  existsSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { NODE_TIMELINE_PARTIAL_DELAY_MS } from "@onepipeline-ui/timeline-categories";
import { expect, test } from "@playwright/test";
import { z } from "zod";
import { DRIVERS, largeTelemetrySchema, telemetrySchema } from "./telemetry";
import workload from "./workload.json" with { type: "json" };

/**
 * The runner as `budgets.yaml` runs it, against telemetry of known figures: it
 * reports what was recorded, and refuses to read a figure off telemetry that is
 * missing or that was not recorded over the stated workload.
 */

const RUNNER = join(import.meta.dirname, "read-latency-budget.mjs");
const CHECK = join(
  import.meta.dirname,
  "../../../node_modules/.bin/onebudgetspec",
);

const resultSchema = z.object({
  results: z.array(
    z.object({
      id: z.string(),
      verdict: z.string(),
      actual: z.number().nullable().optional(),
      detail: z.string().nullable().optional(),
    }),
  ),
});

const page = (requests: number, p95: number) => ({
  filter: {},
  window_s: 120,
  writes_by_kind: { raise: 20, answer: 7, complete: 7, dismiss: 6 },
  journal_at_start: {
    events: workload.human_item_events_at_start,
    bytes: workload.human_item_bytes_at_start,
  },
  requests,
  requests_per_min: requests / 2,
  requests_by_route: requests === 0 ? {} : { "GET /api/human-items": requests },
  connections_opened: 0,
  lag: {
    writes: workload.writes,
    shown: workload.writes,
    never_shown: 0,
    p50_s: 0.4,
    p95_s: p95,
    max_s: p95 + 0.1,
    frame_arrival: { p50_s: 0.3, p95_s: 0.6, max_s: 0.7 },
  },
  host_load: {
    start: { load_1m: 1, load_5m: 1, load_15m: 1, cores: 8 },
    end: { load_1m: 1, load_5m: 1, load_15m: 1, cores: 8 },
  },
});

const FILTERED = { priority: "high" };

const load = { load_1m: 1, load_5m: 1, load_15m: 1, cores: 8 };
const reading = (seconds: number | null) => ({
  seconds,
  navigation_to_post_s: 0.05,
  post_s: 0.5,
  answer_to_mark_s: 0.05,
  server: {
    heads_s: 0.2,
    fetch_s: 0.05,
    fetched_records: 30_000,
    records: 116_000,
    index_s: 0.05,
    detail_s: 0.01,
    timeline_s: 0.1,
    answer_s: 0.4,
    serialize_s: 0.02,
    bytes: 1_200_000,
  },
  first_answer_bytes: 1_200_000,
  first_answer_gzipped: 130_000,
  checked: { screen_against_answer: true, answer_against_complete: true },
  host_load: load,
});
const view = (seconds: number) => ({
  readings: [reading(seconds), reading(seconds), reading(seconds)],
  median_s: seconds,
  cold_cache: reading(seconds + 0.1),
  fresh_server: reading(seconds),
  small_run_s: 0.1,
});
/** One opening of the busiest node's Timeline, complete after `seconds`. */
const nodeReading = (seconds: number | null, held = 10_001) => ({
  seconds,
  first_render_s: 0.6,
  partial_s: null,
  requests: 1,
  bytes_decoded: 9_000_000,
  bytes_on_wire: 1_200_000,
  server: { ttfb_s: 1.3, heads_s: 0.3, fetch_s: 0.04, build_s: 0.8 },
  held: { expected: 10_001, chart: held, list: held },
  host_load: load,
});
/** One refusal's three readings, as the large run's phase records them. */
const refusal = (record: string, readings: readonly number[]) => ({
  record,
  lines: 720,
  readings: readings.map((seconds) => ({
    seconds,
    response_s: seconds / 3,
    bytes: 65_700,
    render_s: seconds / 2,
  })),
  median_s: [...readings].sort((a, b) => a - b)[1] ?? 0,
});

const largeRun = (overrides: object = {}) => ({
  corpus: { ...DRIVERS },
  first_view: {
    graph: view(0.4),
    overall: view(0.7),
    node: view(0.6),
    relayed_overall: view(0.5),
    slowest_view: "overall",
    slowest_s: 0.7,
  },
  rest_arrived: {
    overall_s: 40,
    graph_s: 35,
    node_s: 42,
    patch_frame_bytes: 900,
    server_peak_rss_mb: 2_000,
    complete: true,
  },
  history_page: {
    node_before_rest_s: 0.6,
    node_after_rest_s: 0.2,
    overall_span_page_s: 0.3,
    slowest_s: 0.6,
    rows_read_after: 100,
  },
  node_timeline_complete: {
    readings: [nodeReading(5.1), nodeReading(4.8), nodeReading(6.2)],
    median_s: 5.1,
  },
  status: {
    small_s: 0.05,
    large_s: 0.4,
    slowest_s: 0.4,
    checkpoint_bytes: DRIVERS.checkpoint_bytes,
    stand_in_starts: 0,
  },
  refusal_detail: {
    refusals: 500,
    newest: refusal("a.1001", [0.3, 0.32, 0.31]),
    oldest: refusal("a.3", [0.5, 0.45, 0.52]),
    slowest_s: 0.5,
  },
  diff_open: {
    readings: [0.5, 0.9, 0.6].map((seconds) => ({
      seconds,
      request_s: 0.3,
      history_read_s: 0.25,
      draw_s: 0.1,
      bytes_on_wire: 60_000,
      bytes_decoded: 300_000,
    })),
    median_s: 0.6,
  },
  host_load: { start: load, end: load },
  ...overrides,
});
/** A batch phase whose slowest tab took `slowest` seconds. */
const batch = (slowest = 1) => {
  const pressed_at_ms = 1_000_000;
  const tab = (lag_s: number) => ({
    lag_s,
    left_at_ms: pressed_at_ms + lag_s * 1000,
    requests: 0,
    still_listed: 0,
  });
  return {
    questions: workload.batch_questions,
    with_choices: workload.batch_with_choices,
    choices_each: workload.batch_choices_each,
    requests: 1,
    answers_in_request: workload.batch_questions,
    answered: workload.batch_questions,
    pressed_at_ms,
    committed_at_ms: pressed_at_ms + 200,
    response_s: 0.4,
    tabs: { unfiltered: tab(slowest), filtered: tab(0.5) },
    host_load: {
      start: { load_1m: 1, load_5m: 1, load_15m: 1, cores: 8 },
      end: { load_1m: 1, load_5m: 1, load_15m: 1, cores: 8 },
    },
  };
};

/** One view's three openings, its median `seconds`. */
const budgetView = (seconds: number) => ({
  readings: [seconds - 0.1, seconds, seconds + 0.2].map((each) => ({
    seconds: each,
    server_s: 0.02,
    bytes: 40_000,
    draw_s: 0.05,
    reads: [
      {
        path: "/api/v2/runs/budget-run/budgets",
        asked_s: 0.3,
        server_s: 0.02,
        done_s: 0.33,
        bytes: 40_000,
      },
    ],
  })),
  median_s: seconds,
});
const budgetViews = (changed: object = {}) => ({
  views: {
    graph: budgetView(0.6),
    overall: budgetView(0.5),
    node: budgetView(0.9),
    budgets: budgetView(0.7),
    ...changed,
  },
  host_load: { start: load, end: load },
});

const llmlintViews = (changed: object = {}) => ({
  views: { session: budgetView(0.6), rules: budgetView(0.8), ...changed },
  host_load: { start: load, end: load },
});

const WORKLOAD = {
  runs: workload.runs,
  write_spacing_s: workload.write_spacing_s,
  budget_nodes: workload.budget_nodes,
  budget_results_per_change: workload.budget_results_per_change,
  budget_repositories: workload.budget_repositories,
  budgets_per_repository: workload.budgets_per_repository,
  budget_commits: workload.budget_commits,
  llmlint_nodes: workload.llmlint_nodes,
  llmlint_runs_per_node: workload.llmlint_runs_per_node,
  llmlint_conversations: workload.llmlint_conversations,
  llmlint_history_runs: workload.llmlint_history_runs,
  llmlint_repositories: workload.llmlint_repositories,
  llmlint_rules: workload.llmlint_rules,
  llmlint_outcomes: workload.llmlint_outcomes,
  llmlint_suite_runs: workload.llmlint_suite_runs,
  llmlint_case_runs: workload.llmlint_case_runs,
};

const telemetry = (overrides: object = {}) => ({
  schema_version: 4,
  recorded_at: "2026-11-07T00:00:00.000Z",
  commit: "a".repeat(40),
  dirty: false,
  workload: WORKLOAD,
  human_items: {
    unfiltered: page(0, 0.8),
    filtered: { ...page(4, 1.5), filter: FILTERED },
  },
  batch: batch(),
  budgets: budgetViews(),
  llmlint: llmlintViews(),
  ...overrides,
});

const largeTelemetry = (overrides: object = {}) => ({
  schema_version: 6,
  recorded_at: "2026-11-07T00:00:00.000Z",
  commit: "a".repeat(40),
  dirty: false,
  large_run: largeRun(),
  ...overrides,
});

/** The two budgets over `path`, through the real `onebudgetspec check`. */
function check(
  path: string,
  metrics: readonly (readonly [string, number])[] = [
    ["human-items-requests", 1],
    ["human-items-lag", 3],
  ],
) {
  const dir = mkdtempSync(join(tmpdir(), "read-latency-budget-"));
  try {
    const budgets = metrics.map(
      ([metric, threshold]) => `  - id: runner-${metric}
    description: The runner's ${metric} metric over a fixture.
    measure: reported
    command: [node, ${JSON.stringify(RUNNER)}, --telemetry, ${JSON.stringify(path)}, --metric, ${metric}]
    unit: figure
    direction: max
    threshold: ${threshold}`,
    );
    const file = join(dir, "budgets.yaml");
    writeFileSync(file, `schema_version: 1\nbudgets:\n${budgets.join("\n")}\n`);
    const run = spawnSync(CHECK, ["check", file, "--output", "json"], {
      encoding: "utf8",
    });
    return resultSchema.parse(JSON.parse(run.stdout)).results;
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

function measure(metric: string, path: string) {
  return spawnSync(
    process.execPath,
    [RUNNER, "--metric", metric, "--telemetry", path],
    { encoding: "utf8" },
  );
}

function recorded(document: object) {
  const dir = mkdtempSync(join(tmpdir(), "read-latency-telemetry-"));
  const path = join(dir, "read-latency.json");
  writeFileSync(path, JSON.stringify(document));
  return path;
}

test("reports the slowest page's figure as recorded, and a figure over its line fails", () => {
  telemetrySchema.parse(telemetry());
  const results = check(recorded(telemetry()));
  expect(
    Object.fromEntries(
      results.map(({ id, actual, verdict }) => [id, [actual, verdict]]),
    ),
  ).toStrictEqual({
    "runner-human-items-requests": [2, "over"],
    "runner-human-items-lag": [1.5, "within"],
  });
  // The breakdown each budget states: each page, by route and by percentile.
  const detail = z
    .object({
      filtered: z.object({
        by_route: z.record(z.string(), z.number()),
        connections_opened: z.number(),
      }),
    })
    .parse(JSON.parse(results[0]?.detail ?? "{}"));
  expect(detail.filtered.by_route).toStrictEqual({ "GET /api/human-items": 4 });
  expect(detail.filtered.connections_opened).toBe(0);
  const lag = z
    .object({
      unfiltered: z.object({
        p50_s: z.number(),
        p95_s: z.number(),
        max_s: z.number(),
        frame_arrival: z.object({ p95_s: z.number() }),
      }),
    })
    .parse(JSON.parse(results[1]?.detail ?? "{}"));
  expect(lag.unfiltered.p95_s).toBe(0.8);
  expect(lag.unfiltered.frame_arrival.p95_s).toBe(0.6);
});

test("the large-run budgets report their figures and detail through the real check", () => {
  largeTelemetrySchema.parse(largeTelemetry());
  const results = check(recorded(largeTelemetry()), [
    ["first-view", 1],
    ["rest-arrived", 60],
    ["history-page", 1],
    ["node-timeline-complete", 7],
    ["status", 1],
    ["refusal-detail", 1],
    ["diff-open", 1],
  ]);
  expect(
    Object.fromEntries(
      results.map(({ id, actual, verdict }) => [id, [actual, verdict]]),
    ),
  ).toStrictEqual({
    "runner-first-view": [0.7, "within"],
    "runner-rest-arrived": [40, "within"],
    "runner-history-page": [0.6, "within"],
    "runner-node-timeline-complete": [5.1, "within"],
    "runner-status": [0.4, "within"],
    "runner-refusal-detail": [0.5, "within"],
    "runner-diff-open": [0.6, "within"],
  });
  // The refusal detail reports each refusal's readings and their breakdown.
  const refused = z
    .object({
      refusals: z.number(),
      slowest_s: z.number(),
      newest: z.object({
        record: z.string(),
        readings: z.array(
          z.object({
            seconds: z.number(),
            response_s: z.number(),
            bytes: z.number(),
            render_s: z.number(),
          }),
        ),
      }),
      oldest: z.object({ median_s: z.number() }),
    })
    .parse(JSON.parse(results[5]?.detail ?? "{}"));
  expect(refused.newest.readings).toHaveLength(3);
  expect(refused.oldest.median_s).toBe(0.5);
  // And a diff's opening its request, the history read inside it, the drawing and bytes.
  const opened = z
    .object({
      readings: z.array(
        z.object({
          request_s: z.literal(0.3),
          history_read_s: z.literal(0.25),
          draw_s: z.literal(0.1),
          bytes_on_wire: z.literal(60_000),
        }),
      ),
    })
    .parse(JSON.parse(results[6]?.detail ?? "{}"));
  expect(opened.readings).toHaveLength(3);
  expect(results[0]?.detail).toContain("corpus");
  expect(results[4]?.detail).toContain("stand_in_starts");
  // The node's complete load reports every reading and its breakdown.
  const node = z
    .object({
      median_s: z.number(),
      readings: z.array(
        z.object({
          seconds: z.number(),
          first_render_s: z.number(),
          requests: z.number(),
          bytes_decoded: z.number(),
          bytes_on_wire: z.number(),
          server: z.object({ ttfb_s: z.number(), build_s: z.number() }),
          held: z.object({ chart: z.number(), list: z.number() }),
        }),
      ),
    })
    .parse(JSON.parse(results[3]?.detail ?? "{}"));
  expect(node.readings.map((reading) => reading.seconds)).toStrictEqual([
    5.1, 4.8, 6.2,
  ]);
  expect(node.readings[0]?.held).toStrictEqual({ chart: 10_001, list: 10_001 });
});

test("the node's complete load reports the median of its readings, and over the line fails", () => {
  const slow = recorded(
    largeTelemetry({
      large_run: largeRun({
        node_timeline_complete: {
          readings: [nodeReading(7.4), nodeReading(6.9), nodeReading(8.1)],
          median_s: 7.4,
        },
      }),
    }),
  );
  const [result] = check(slow, [["node-timeline-complete", 7]]);
  expect([result?.actual, result?.verdict]).toStrictEqual([7.4, "over"]);
});

test("a node load that never completed, or held fewer records than the node's, is refused naming the reading", () => {
  for (const [reading, says] of [
    [nodeReading(null), "never held every record"],
    [nodeReading(5, 9_990), "of the node's 10001 records"],
  ] as const) {
    const path = recorded(
      largeTelemetry({
        large_run: largeRun({
          node_timeline_complete: {
            readings: [reading, nodeReading(5), nodeReading(5)],
            median_s: 5,
          },
        }),
      }),
    );
    const run = measure("node-timeline-complete", path);
    expect(run.status).toBe(1);
    expect(run.stderr).toContain(says);
    const [result] = check(path, [["node-timeline-complete", 7]]);
    expect(result?.verdict).not.toBe("within");
  }
});

// Every driver a budget names, as a corpus that did not hold it: the check fails
// naming it rather than reading a smaller corpus as a pass.
for (const driver of Object.keys(DRIVERS) as (keyof typeof DRIVERS)[]) {
  test(`a corpus missing the ${driver} driver fails the check, naming it`, () => {
    const corpus: Record<string, number> = { ...DRIVERS };
    delete corpus[driver];
    const path = recorded(largeTelemetry({ large_run: largeRun({ corpus }) }));
    const run = measure("first-view", path);
    expect(run.status).toBe(1);
    expect(run.stderr).toContain(driver);
    const results = check(path, [["first-view", 1]]);
    expect(results[0]?.verdict).not.toBe("within");
    expect(results[0]?.detail ?? run.stderr).toContain(driver);
  });
}

test("Overall on the relayed run over the line fails the first-view budget, and one never read is refused", () => {
  const slow = recorded(
    largeTelemetry({
      large_run: largeRun({
        first_view: {
          ...largeRun().first_view,
          relayed_overall: view(2.1),
          slowest_view: "relayed_overall",
          slowest_s: 2.1,
        },
      }),
    }),
  );
  const [result] = check(slow, [["first-view", 1]]);
  expect([result?.actual, result?.verdict]).toStrictEqual([2.1, "over"]);
  expect(
    z
      .object({ slowest_view: z.string(), relayed_overall: z.unknown() })
      .parse(JSON.parse(result?.detail ?? "{}")).slowest_view,
  ).toBe("relayed_overall");
  // A large-run recording that never opened the relayed run measured a smaller
  // workload than the budget states, and is not read as a pass.
  const unread: Record<string, unknown> = { ...largeRun().first_view };
  delete unread.relayed_overall;
  const run = measure(
    "first-view",
    recorded(largeTelemetry({ large_run: largeRun({ first_view: unread }) })),
  );
  expect(run.status).toBe(1);
  expect(run.stderr).toContain("relayed_overall");
});

test("a run with no mark fails the check, naming the reading", () => {
  const graph = {
    ...view(0.4),
    readings: [reading(null), reading(0.4), reading(0.4)],
  };
  const path = recorded(
    largeTelemetry({
      large_run: largeRun({
        first_view: { ...largeRun().first_view, graph },
      }),
    }),
  );
  const run = measure("first-view", path);
  expect(run.status).toBe(1);
  expect(run.stderr).toContain("no first-useful-screen mark");
  expect(check(path, [["first-view", 1]])[0]?.verdict).not.toBe("within");
});

test("each metric reads only the document its own target records, and names that target", () => {
  const large = measure("first-view", recorded(telemetry()));
  expect(large.status).toBe(1);
  expect(large.stderr).toContain("dag-ui-read-latency:test-large");
  const human = measure("human-items-lag", recorded(largeTelemetry()));
  expect(human.status).toBe(1);
  expect(human.stderr).toContain("dag-ui-read-latency:test ");
});

test("a batch tab slower than the spaced writes becomes the figure, with each part in its detail", () => {
  const results = check(recorded(telemetry({ batch: batch(2.4) })));
  const lag = results.find(({ id }) => id === "runner-human-items-lag");
  expect(lag?.actual).toBe(2.4);
  expect(lag?.verdict).toBe("within");
  const detail = z
    .object({
      spaced_p95_s: z.number(),
      batch: z.object({
        response_s: z.number(),
        lag_s: z.object({ unfiltered: z.number(), filtered: z.number() }),
      }),
    })
    .parse(JSON.parse(lag?.detail ?? "{}"));
  expect(detail.spaced_p95_s).toBe(1.5);
  expect(detail.batch.lag_s).toStrictEqual({ unfiltered: 2.4, filtered: 0.5 });
  expect(detail.batch.response_s).toBe(0.4);
});

test("telemetry with no batch phase is refused rather than reported", () => {
  const none = Object.fromEntries(
    Object.entries(telemetry()).filter(([key]) => key !== "batch"),
  );
  const run = measure("human-items-lag", recorded(none));
  expect(run.status).toBe(1);
  expect(run.stderr).toContain("dag-ui-read-latency:test");
});

const MEASURE_RUN = join(import.meta.dirname, "measure-run.mjs");
const measureRun = (args: readonly string[]) =>
  spawnSync(process.execPath, [MEASURE_RUN, ...args], { encoding: "utf8" });

for (const [what, args] of [
  ["no arguments", []],
  ["no run", ["--runs-root", "/nowhere"]],
  ["no runs root", ["--run", "r"]],
  ["an unknown flag", ["--runs-root", "/nowhere", "--run", "r", "--fast"]],
  [
    "a run with no journal to choose a node from",
    ["--runs-root", "/nowhere", "--run", "r"],
  ],
] as const)
  test(`measure-run-load-on-host refuses ${what} as a usage error`, () => {
    const run = measureRun(args);
    expect(run.status).toBe(2);
    expect(run.stderr).toMatch(/^measure-run: /mu);
  });

// The run is joined to the root to find its journal, so one that names anything
// but a directory directly under it is refused before it names a path.
for (const run of ["../r", "a/b", "."])
  test(`measure-run-load-on-host refuses --run ${run} as a usage error`, () => {
    const measured = measureRun(["--runs-root", "/nowhere", "--run", run]);
    expect(measured.status).toBe(2);
    expect(measured.stderr).toContain(
      `measure-run: --run ${JSON.stringify(run)} names no directory directly under --runs-root`,
    );
  });

test("measure-run-load-on-host hands the root to the measurement and exits as it does", () => {
  const dir = mkdtempSync(join(tmpdir(), "measure-run-spec-"));
  try {
    // A root that is a file: the measurement's server refuses it, which only the
    // host measurement reaches, and only with the root it was handed.
    const root = join(dir, "not-a-runs-root");
    writeFileSync(root, "");
    const output = join(dir, "measured.json");
    const run = measureRun([
      "--runs-root",
      root,
      "--run",
      "r",
      "--node",
      "n",
      "--output",
      output,
    ]);
    expect(run.status).toBe(1);
    expect(`${run.stdout}${run.stderr}`).toContain(
      "the large run's server never answered",
    );
    expect(existsSync(output)).toBe(false);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("names the target to run when the telemetry is absent", () => {
  const run = measure("human-items-lag", join(tmpdir(), "no-such-telemetry"));
  expect(run.status).toBe(1);
  expect(run.stderr).toContain("nx run dag-ui-read-latency:test");
});

test("refuses telemetry that was not recorded over the stated workload", () => {
  const filteredAs = (changed: object) =>
    telemetry({
      human_items: {
        unfiltered: page(0, 0.8),
        filtered: { ...page(0, 0.8), filter: FILTERED, ...changed },
      },
    });
  const clean = page(0, 0.8).lag;
  for (const unrealistic of [
    telemetry({ workload: { ...WORKLOAD, runs: 10 } }),
    filteredAs({ journal_at_start: { events: 1, bytes: 100 } }),
    filteredAs({
      writes_by_kind: { raise: 40, answer: 0, complete: 0, dismiss: 0 },
    }),
    filteredAs({ lag: { ...clean, shown: 39, never_shown: 1 } }),
    // Counts that contradict each other, each of which reads as a pass.
    filteredAs({ lag: { ...clean, shown: 0 } }),
    filteredAs({ lag: { ...clean, p95_s: null } }),
    filteredAs({ requests: 4, requests_per_min: 0 }),
    filteredAs({ requests: 4, requests_per_min: 2, requests_by_route: {} }),
    // An unfiltered reading passed off as the filtered page's, and the reverse.
    filteredAs({ filter: {} }),
    telemetry({
      human_items: {
        unfiltered: { ...page(0, 0.8), filter: FILTERED },
        filtered: { ...page(0, 0.8), filter: FILTERED },
      },
    }),
    // A batch smaller than stated, one still listed, and one the reader sent.
    telemetry({ batch: { ...batch(), answers_in_request: 3 } }),
    telemetry({
      batch: {
        ...batch(),
        tabs: {
          ...batch().tabs,
          filtered: { ...batch().tabs.filtered, still_listed: 1 },
        },
      },
    }),
    telemetry({
      batch: {
        ...batch(),
        tabs: {
          ...batch().tabs,
          unfiltered: { ...batch().tabs.unfiltered, requests: 2 },
        },
      },
    }),
  ]) {
    const run = measure("human-items-lag", recorded(unrealistic));
    expect(run.status).toBe(1);
    expect(run.stderr).toContain("dag-ui-read-latency:test");
  }
});

test("reports the slowest view's budgets, with what each view took", () => {
  const [result] = check(recorded(telemetry()), [["budgets-ready", 1]]);
  expect(result?.actual).toBe(0.9);
  expect(result?.verdict).toBe("within");
  const view = z.object({
    median_s: z.number(),
    readings: z.array(
      z.object({
        server_s: z.number(),
        bytes: z.number(),
        draw_s: z.number(),
      }),
    ),
  });
  const detail = z
    .object({
      slowest_view: z.string(),
      graph: view,
      overall: view,
      node: view,
      budgets: view,
    })
    .parse(JSON.parse(result?.detail ?? "{}"));
  expect(detail.slowest_view).toBe("node");
  expect(detail.graph.median_s).toBe(0.6);
  expect(detail.budgets.readings[0]).toStrictEqual({
    server_s: 0.02,
    bytes: 40_000,
    draw_s: 0.05,
  });
});

test("refuses budget views timed over less than the budget states, or not at all", () => {
  for (const unrealistic of [
    telemetry({ workload: { ...WORKLOAD, budget_repositories: 1 } }),
    telemetry({ workload: { ...WORKLOAD, budgets_per_repository: 100 } }),
    telemetry({ budgets: undefined }),
    telemetry({ budgets: budgetViews({ node: undefined }) }),
    // A figure that is no reading's, and a view that read no budgets.
    telemetry({
      budgets: budgetViews({ node: { ...budgetView(3), median_s: 0.1 } }),
    }),
    telemetry({
      budgets: budgetViews({
        node: {
          ...budgetView(0.9),
          readings: budgetView(0.9).readings.map((reading) => ({
            ...reading,
            reads: [],
          })),
        },
      }),
    }),
  ]) {
    const run = measure("budgets-ready", recorded(unrealistic));
    expect(run.status).toBe(1);
    expect(run.stderr).toContain("dag-ui-read-latency:test");
  }
});

test("reports the slower llmlint view, with what each took, and over the line fails", () => {
  const [within] = check(recorded(telemetry()), [["llmlint-ready", 1]]);
  expect([within?.actual, within?.verdict]).toStrictEqual([0.8, "within"]);
  const view = z.object({
    median_s: z.number(),
    readings: z
      .array(
        z.object({
          server_s: z.number(),
          bytes: z.number(),
          draw_s: z.number(),
        }),
      )
      .length(3),
  });
  const detail = z
    .object({ slowest_view: z.string(), session: view, rules: view })
    .parse(JSON.parse(within?.detail ?? "{}"));
  expect(detail.slowest_view).toBe("rules");
  expect(detail.session.median_s).toBe(0.6);

  const slow = telemetry({
    llmlint: llmlintViews({ session: budgetView(1.4) }),
  });
  const [over] = check(recorded(slow), [["llmlint-ready", 1]]);
  expect([over?.actual, over?.verdict]).toStrictEqual([1.4, "over"]);
});

test("refuses llmlint views timed over less than the budget states, or not at all", () => {
  for (const unrealistic of [
    telemetry({ workload: { ...WORKLOAD, llmlint_history_runs: 100 } }),
    telemetry({ workload: { ...WORKLOAD, llmlint_suite_runs: 1 } }),
    telemetry({ llmlint: undefined }),
    telemetry({ llmlint: llmlintViews({ rules: undefined }) }),
    telemetry({
      llmlint: llmlintViews({ rules: { ...budgetView(3), median_s: 0.1 } }),
    }),
  ]) {
    const run = measure("llmlint-ready", recorded(unrealistic));
    expect(run.status).toBe(1);
    expect(run.stderr).toContain("dag-ui-read-latency:test");
  }
});

test("refuses a metric it does not measure, as a usage error", () => {
  const run = measure("human-items-speed", recorded(telemetry()));
  expect(run.status).toBe(2);
  expect(run.stderr).toContain("human-items-requests");
});

test("each budgets file names this runner's metrics and its own telemetry, with no host label", () => {
  // Each names the telemetry it reads, so a job without that file, such as
  // ci.yml's budgets job, reports the file missing rather than running the
  // runner where its imports do not resolve.
  for (const [file, runner, telemetry, metrics] of [
    [
      "budgets.yaml",
      "read-latency-budget.mjs",
      "read-latency.json",
      [
        "human-items-requests",
        "human-items-lag",
        "budgets-ready",
        "llmlint-ready",
      ],
    ],
    [
      "large-run/budgets.yaml",
      "../read-latency-budget.mjs",
      "read-latency-large.json",
      [
        "first-view",
        "rest-arrived",
        "history-page",
        "node-timeline-complete",
        "status",
        "refusal-detail",
        "diff-open",
      ],
    ],
  ] as const) {
    const text = readFileSync(join(import.meta.dirname, file), "utf8");
    for (const metric of metrics)
      expect(text).toContain(
        `command: [node, ${runner}, --telemetry, apps/dag-ui-e2e/read-latency/telemetry/${telemetry}, --metric, ${metric}]`,
      );
    expect(text.match(/command:/gu)).toHaveLength(metrics.length);
    expect(text).not.toMatch(/labels:/u);
  }
});

test("the view marks a node partial at the node budget's own threshold", () => {
  // One number: a node that loads within its budget is never marked partial, and
  // the journeys run their clock past exactly this delay.
  const text = readFileSync(
    join(import.meta.dirname, "large-run/budgets.yaml"),
    "utf8",
  );
  const entry = text.slice(
    text.indexOf("- id: dag-ui-node-timeline-complete-seconds"),
  );
  const threshold = /\n {4}threshold: (\d+(?:\.\d+)?)\n/u.exec(entry)?.[1];
  expect(Number(threshold) * 1_000).toBe(NODE_TIMELINE_PARTIAL_DELAY_MS);
});

test("the budgets file states the workload workload.json records", () => {
  const text = readFileSync(
    join(import.meta.dirname, "budgets.yaml"),
    "utf8",
  ).replace(/\s+/gu, " ");
  const kilobytes = Math.round(workload.human_item_bytes_at_start / 1000);
  for (const stated of [
    `a server over ${workload.runs} run directories`,
    `a human-item journal starting at ${workload.human_item_events_at_start} events and ${kilobytes} KB`,
    `and ${workload.writes} raises, answers, completions and dismissals`,
    `spaced ${workload.write_spacing_s} s apart`,
  ])
    expect(text.split(stated)).toHaveLength(3);
  const questions = workload.batch_questions;
  const chosen = workload.batch_with_choices;
  const typed = questions - chosen;
  // Only the page-update budget times the batch, so each figure is stated once.
  for (const stated of [
    `for one ${questions}-answer batch sent at once from the page`,
    `${questions} open high-priority questions raised through the real CLI`,
    `(${chosen} offering ${workload.batch_choices_each} choices, ${typed} offering none)`,
    `drafts all ${questions} (${chosen} by a choice press, ${typed} by typed text)`,
    `carrying ${questions} answers`,
  ])
    expect(text.split(stated)).toHaveLength(2);
  const grouped = (figure: number) => figure.toLocaleString("en-US");
  expect(text).toContain(
    `A run of ${workload.budget_nodes} nodes that each made a change, ${grouped(workload.budget_results_per_change)} budget results per change, against ${workload.budget_repositories} repositories holding ${grouped(workload.budgets_per_repository)} budgets with ${workload.budget_commits} measured commits each`,
  );
  expect(text).toContain(
    `A run of ${workload.llmlint_nodes} nodes with ${workload.llmlint_runs_per_node} llmlint runs each and ${workload.llmlint_conversations} judge conversations a run, on a host whose history holds ${grouped(workload.llmlint_history_runs)} runs within the last 90 days over ${workload.llmlint_repositories} repositories, ${workload.llmlint_rules} distinct rules and ${workload.llmlint_outcomes} outcomes a run; ${workload.llmlint_suite_runs} suite runs of ${grouped(workload.llmlint_case_runs)} case runs in llmlint-test's`,
  );
});

test("the large-run budgets file states the relayed run large-run-workload.json records", () => {
  const text = readFileSync(
    join(import.meta.dirname, "large-run/budgets.yaml"),
    "utf8",
  ).replace(/\s+/gu, " ");
  const { relayed } = z
    .object({
      relayed: z.object({
        nodes: z.number().int(),
        records: z.number().int(),
        journal_bytes: z.number().int(),
        run_level_records: z.number().int(),
      }),
    })
    .parse(
      JSON.parse(
        readFileSync(
          join(import.meta.dirname, "large-run-workload.json"),
          "utf8",
        ),
      ),
    );
  const count = (n: number) => n.toLocaleString("en-US");
  const megabytes = Math.round(relayed.journal_bytes / 1_000_000);
  // Only the first-view budget opens the relayed run, so it is stated once.
  expect(
    text.split(
      `Overall on a settled ${relayed.nodes}-node run of ${count(relayed.records)} records and ${megabytes} MB whose drivers relayed ${count(relayed.run_level_records)} of them at no node`,
    ),
  ).toHaveLength(2);
});

/** The members of a generated journal record this test reads. */
const journalRecordSchema = z.looseObject({
  stream: z.string(),
  kind: z.string(),
  labels: z.looseObject({ node: z.string().optional() }),
  payload: z.looseObject({
    kind: z.unknown().optional(),
    detail: z.unknown().optional(),
    transcript: z
      .looseObject({
        history_id: z.string(),
        history_session: z.string().optional(),
        index: z.number().optional(),
      })
      .optional(),
  }),
});
type JournalRecord = z.infer<typeof journalRecordSchema>;

/** The members of a generated plan this test reads. */
const planSchema = z.looseObject({
  tasks: z.array(
    z.looseObject({ id: z.string(), deps: z.array(z.string()).optional() }),
  ),
});

test("the large-run corpus writes the shapes its drivers are read from, at a small size", () => {
  const dir = mkdtempSync(join(tmpdir(), "read-latency-corpus-"));
  try {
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
          file_changes: {
            records: 40,
            opened: {
              patch_bytes: 20_000,
              patch_lines: 400,
              patch_files: 4,
              history_bytes: 300_000,
            },
          },
        },
      }),
    );
    const root = join(dir, "runs");
    const facts = z
      .object({
        openLiveRun: z.string(),
        smallRun: z.string(),
        large: z.object({
          busiestNode: z.string(),
          offGraphNode: z.string(),
          gatedNode: z.string(),
          crossRunRef: z.string(),
          openedChange: z.object({
            record: z.string(),
            id: z.string(),
            history: z.string(),
          }),
        }),
      })
      .parse(
        JSON.parse(
          execFileSync(
            process.execPath,
            [join(import.meta.dirname, "../load/corpus.mjs"), root, workload],
            { encoding: "utf8" },
          ),
        ),
      );
    const run = join(root, facts.openLiveRun);
    const records = z.array(journalRecordSchema).parse(
      readFileSync(join(run, "events.jsonl"), "utf8")
        .split("\n")
        .filter(Boolean)
        .map((line) => JSON.parse(line)),
    );
    const nodeOf = (record: JournalRecord) => record.labels.node;
    // Sized to the workload, a node off the plan, and more than one stream.
    const journalBytes = readFileSync(join(run, "events.jsonl")).length;
    expect(Math.abs(journalBytes - 3_000_000)).toBeLessThan(3_000_000 * 0.03);
    expect(
      new Set(records.map((record) => record.stream)).size,
    ).toBeGreaterThan(40);
    expect(
      records.filter((record) => nodeOf(record) === facts.large.busiestNode)
        .length,
    ).toBeGreaterThanOrEqual(300);
    const plan = planSchema.parse(
      JSON.parse(readFileSync(join(run, "plan.json"), "utf8")),
    );
    expect(plan.tasks.map((task) => task.id)).not.toContain(
      facts.large.offGraphNode,
    );
    expect(plan.tasks.flatMap((task) => task.deps ?? [])).toContain(
      facts.large.crossRunRef,
    );
    // Each stream's edge rests on a record a read by kind would drop.
    const firstOfStream = new Map<string, { kind: string }>();
    const lastOfStream = new Map<string, { kind: string }>();
    for (const record of records) {
      if (!record.stream.startsWith("node-scope-")) continue;
      if (!firstOfStream.has(record.stream))
        firstOfStream.set(record.stream, record);
      lastOfStream.set(record.stream, record);
    }
    expect(
      [...firstOfStream.values()].every(
        (record) => record.kind === "member-heartbeat",
      ),
    ).toBe(true);
    // A reference into a session store, with its id a UUID v7.
    const references = records.filter(
      (record) => record.payload.transcript !== undefined,
    );
    expect(references.length).toBeGreaterThan(0);
    expect(references[0]?.payload.transcript?.history_id).toMatch(
      /^[0-9a-f]{8}-[0-9a-f]{4}-7[0-9a-f]{3}-8[0-9a-f]{3}-[0-9a-f]{12}$/u,
    );
    // The stated number of changes, each relayed as where it is recorded alone.
    const changes = records.filter(
      (record) => record.payload.kind === "files_changed",
    );
    expect(changes).toHaveLength(40);
    for (const change of changes) expect(change.payload.detail).toBe("");
    // And each recorded there with its diff, seen while the call before it ran.
    const recorded = z.object({
      event: z.object({
        kind: z.literal("files_changed"),
        index: z.number(),
        input: z.object({
          files_total: z.number(),
          added: z.number(),
          tool_call_ids: z.array(z.string()).length(1),
        }),
        output: z.string().startsWith("diff --git "),
      }),
    });
    const { openedChange } = facts.large;
    for (const change of changes) {
      const at = change.payload.transcript;
      const held = readFileSync(
        join(
          dir,
          "history/load-history-project",
          `${at?.history_session}.jsonl`,
        ),
        "utf8",
      )
        .split("\n")
        .filter(Boolean)
        .map((line) => JSON.parse(line))
        .filter(({ event }) => event.index === at?.index);
      expect(held).toHaveLength(1);
      const { event } = recorded.parse(held[0]);
      const opened = `${at?.history_id}.${at?.index}` === openedChange.id;
      expect(event.input.files_total).toBe(opened ? 4 : 3);
      expect(event.output.match(/^\+export/gmu)).toHaveLength(
        event.input.added,
      );
      if (!opened) continue;
      expect(Math.abs(event.output.length - 20_000)).toBeLessThan(1_000);
      expect(event.output.trimEnd().split("\n")).toHaveLength(400);
    }
    expect(readFileSync(openedChange.history).length).toBeGreaterThanOrEqual(
      300_000,
    );
    // The harness-scope spans' pointer file, one line per span.
    expect(
      readFileSync(join(run, "oneharness-sessions.jsonl"), "utf8")
        .split("\n")
        .filter(Boolean),
    ).toHaveLength(50);
    expect(existsSync(join(root, facts.smallRun, "result.json"))).toBe(true);
    expect(readdirSync(root)).toHaveLength(6);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("the relayed run is written settled, at its size, its long driver's heartbeats naming no session past its earlier drivers' records", () => {
  const dir = mkdtempSync(join(tmpdir(), "read-latency-relayed-"));
  try {
    const relayed = {
      state: "settled",
      nodes: 9,
      records: 6000,
      journal_bytes: 4_000_000,
      run_level_records: 2200,
      driver_streams: 4,
      records_before_long_driver: 500,
      heartbeats_per_turn: 19,
      named_per_turn: 8,
      second_member_every: 8,
      session_search_records: 700_000,
    };
    const workload = join(dir, "workload.json");
    writeFileSync(
      workload,
      JSON.stringify({
        runs: 6,
        projects: 3,
        other_live_runs: 1,
        stopped_runs: 1,
        open_live_run_records_at_start: 300,
        settled_big_records: 60,
        settled_small_records: 20,
        relayed,
      }),
    );
    const root = join(dir, "runs");
    const facts = z
      .object({
        relayed: z.object({
          run: z.string(),
          nodes: z.array(z.string()),
          longDriver: z.string(),
        }),
      })
      .parse(
        JSON.parse(
          execFileSync(
            process.execPath,
            [join(import.meta.dirname, "../load/corpus.mjs"), root, workload],
            { encoding: "utf8" },
          ),
        ),
      );
    const run = join(root, facts.relayed.run);
    const records = z
      .array(
        journalRecordSchema.extend({
          source: z.string(),
          labels: z.looseObject({
            node: z.string().optional(),
            member: z.string().optional(),
            session: z.string().optional(),
          }),
        }),
      )
      .parse(
        readFileSync(join(run, "events.jsonl"), "utf8")
          .split("\n")
          .filter(Boolean)
          .map((line) => JSON.parse(line)),
      );
    expect(records).toHaveLength(relayed.records);
    const journalBytes = readFileSync(join(run, "events.jsonl")).length;
    expect(Math.abs(journalBytes - relayed.journal_bytes)).toBeLessThan(
      relayed.journal_bytes * 0.03,
    );
    const plan = planSchema.parse(
      JSON.parse(readFileSync(join(run, "plan.json"), "utf8")),
    );
    expect(plan.tasks.map((task) => task.id)).toStrictEqual(
      facts.relayed.nodes,
    );
    expect(
      records
        .filter((record) => record.kind === "node-settled")
        .map((record) => record.labels.node),
    ).toStrictEqual(facts.relayed.nodes);
    expect(
      z
        .object({ state: z.literal("complete"), nodes: z.array(z.unknown()) })
        .parse(JSON.parse(readFileSync(join(run, "result.json"), "utf8")))
        .nodes,
    ).toHaveLength(relayed.nodes);
    // A third of its records relayed at no node, on its driver streams.
    const runLevel = records.filter(
      (record) => record.labels.node === undefined,
    );
    expect(runLevel.length).toBe(relayed.run_level_records + 1);
    const drivers = new Set(
      runLevel
        .filter((record) => record.source === "agentgraph")
        .map((record) => record.stream),
    );
    expect(drivers.size).toBe(relayed.driver_streams);
    // The long driver's heartbeats name no session, and the first of its records
    // that does lies past every earlier driver's.
    const long = runLevel.filter(
      (record) => record.stream === facts.relayed.longDriver,
    );
    const unnamed = long.filter(
      (record) => record.labels.session === undefined,
    );
    expect(unnamed.length).toBeGreaterThan(long.length / 2);
    expect(
      unnamed.every(
        (record) =>
          record.kind === "member-heartbeat" &&
          record.labels.member !== undefined,
      ),
    ).toBe(true);
    const firstNamed = runLevel.findIndex(
      (record) =>
        record.stream === facts.relayed.longDriver &&
        record.labels.session !== undefined,
    );
    expect(firstNamed).toBeGreaterThan(relayed.records_before_long_driver);
    expect(readdirSync(root)).toHaveLength(6);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
