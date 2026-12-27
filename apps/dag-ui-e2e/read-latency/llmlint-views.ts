/**
 * How soon what llmlint decided shows, at the workload
 * `dag-ui-llmlint-ready-seconds` states: on an llmlint session's panel in a run, and on
 * the Rules page.
 *
 * Every reading is a server just started and a browser that has cached nothing. The
 * history is the one llmlint's own generator writes, and the run's lints are recorded
 * into it by the released llmlint, so their sessions are ones oneharness wrote. One
 * discovery plugin registered with each tool never answers, so a view that waited for
 * it would never be ready.
 */

import { type ChildProcess, execFileSync, spawn } from "node:child_process";
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import type { Browser } from "@playwright/test";
import { z } from "zod";
import { REPO, releaseBinary } from "./journey-world";
import {
  LLMLINT_VIEWS,
  type LlmlintReading,
  type LlmlintView,
} from "./telemetry";
import workload from "./workload.json" with { type: "json" };

const RUN = "lint-run";
const READINGS = 3;
/** A guard against a hang: only a view that never shows llmlint's part reaches it. */
const NEVER_MS = 120_000;
/** How many of the run's lints are recorded side by side. */
const AT_ONCE = 5;

const nodeId = (index: number) => `n${String(index).padStart(2, "0")}`;

/** A program `compile-release-server` puts beside the server. */
function beside(name: string): string {
  const program = join(dirname(releaseBinary()), name);
  if (!existsSync(program))
    throw new Error(
      `no ${program}: run 'npx nx run dag-ui-read-latency:compile-release-server'`,
    );
  return program;
}

const recordedSchema = z.object({
  history: z.string().min(1),
  suite_history: z.string().min(1),
  llmlint: z.string().min(1),
  llmlint_test: z.string().min(1),
  onevcs: z.string().min(1),
});

interface Host {
  readonly workspace: string;
  readonly runs: string;
  readonly env: NodeJS.ProcessEnv;
  /** One harness record of the session the panel opens. */
  readonly opened: { readonly node: string; readonly historyId: string };
}

function buildHost(): Host {
  const workspace = mkdtempSync(join(tmpdir(), "dag-ui-llmlint-views-"));
  const runs = join(workspace, "runs");
  mkdirSync(runs);
  const nodes = Array.from({ length: workload.llmlint_nodes }, (_, at) => at);
  execFileSync(beside("budget-corpus"), {
    input: JSON.stringify({
      published: join(workspace, "published"),
      runs_root: runs,
      runs: [
        {
          run: RUN,
          nodes: nodes.map((at) => ({ id: nodeId(at), standing: "working" })),
        },
      ],
    }),
    stdio: ["pipe", "ignore", "inherit"],
  });
  const world = (lints: readonly object[]) =>
    recordedSchema.parse(
      JSON.parse(
        execFileSync(
          process.execPath,
          [join(REPO, "tests/support/llmlint/world.mjs")],
          {
            input: JSON.stringify({
              directory: join(workspace, "llmlint"),
              runs,
              lints,
            }),
            encoding: "utf8",
          },
        ),
      ),
    );
  // Asked for nothing first, for where the histories are to be.
  const { history, suite_history, llmlint, llmlint_test, onevcs } = world([]);
  const own = workload.llmlint_nodes * workload.llmlint_runs_per_node;
  execFileSync(
    beside("llmlint-history-scale"),
    [
      "generate",
      history,
      String(workload.llmlint_history_runs - own),
      String(workload.llmlint_repositories),
    ],
    { stdio: ["ignore", "ignore", "inherit"] },
  );
  execFileSync(
    beside("llmlint-test-history-scale"),
    [
      "generate",
      suite_history,
      llmlint,
      beside("llmlint-history-scale"),
      "one-suite",
      String(workload.llmlint_suite_runs),
      String(workload.llmlint_cases),
      String(workload.llmlint_case_runs),
    ],
    { stdio: ["ignore", "ignore", "inherit"] },
  );
  world(
    nodes.flatMap((at) =>
      Array.from({ length: workload.llmlint_runs_per_node }, (_, lint) => ({
        id: `${nodeId(at)}-${lint}`,
        run: RUN,
        node: nodeId(at),
        repository: "example/project-0",
        failing: 6,
        passing: workload.llmlint_outcomes - 6,
        batch: workload.llmlint_outcomes / workload.llmlint_conversations,
        rules: "project",
        together: `${nodeId(at)} ${Math.floor(lint / AT_ONCE)}`,
      })),
    ),
  );
  const pointers = z
    .object({
      history_id: z.string().min(1),
      labels: z.object({ "onepipeline.node": z.string().min(1) }),
    })
    .array()
    .parse(
      readFileSync(join(runs, RUN, "oneharness-sessions.jsonl"), "utf8")
        .trimEnd()
        .split("\n")
        .map((line) => JSON.parse(line)),
    );
  const sessions = own * workload.llmlint_conversations;
  const [first] = pointers;
  if (pointers.length !== sessions || first === undefined)
    throw new Error(
      `the run launched ${pointers.length} sessions, and the budget states ${sessions}`,
    );
  const silent = (tool: string) =>
    JSON.stringify([
      {
        name: "silent",
        command: [
          process.execPath,
          join(
            REPO,
            "tests/fixtures/llmlint-discovery",
            tool,
            "tests/discovery-plugin/plugin.mjs",
          ),
          join(
            REPO,
            "tests/fixtures/llmlint-discovery",
            tool,
            "tests/discovery-plugin/documents",
          ),
          "--as",
          "hang",
        ],
      },
    ]);
  const env: NodeJS.ProcessEnv = {
    ...process.env,
    XDG_CONFIG_HOME: join(workspace, "config"),
    XDG_STATE_HOME: join(workspace, "state"),
    XDG_CACHE_HOME: join(workspace, "cache"),
    ONEAGENTGRAPH_STATE_DIR: join(workspace, "oneagentgraph"),
    ONEVCS_HOME: join(workspace, "onevcs-home"),
  };
  // A setting of whoever runs this would serve another history than the one written.
  for (const name of Object.keys(env))
    if (
      /^(?:LLMLINT|ONEBUDGETSPEC|ONEPIPELINE|ONETASKGRAPH|ONEHARNESS)_/u.test(
        name,
      )
    )
      delete env[name];
  Object.assign(env, {
    LLMLINT_HISTORY_DIR: history,
    LLMLINT_HISTORY_DISCOVERY: silent(""),
    LLMLINT_TEST_HISTORY__DIR: suite_history,
    LLMLINT_TEST_HISTORY__DISCOVERY: silent("llmlint-test"),
    LLMLINT_UI_LLMLINT_TEST: llmlint_test,
    LLMLINT_TEST_LLMLINT__BIN: llmlint,
    LLMLINT_UI_ONEVCS: onevcs,
  });
  return {
    workspace,
    runs,
    env,
    opened: {
      node: first.labels["onepipeline.node"],
      historyId: first.history_id,
    },
  };
}

async function serve(host: Host, port: number) {
  const server: ChildProcess = spawn(
    releaseBinary(),
    ["serve", "--runs-root", host.runs, "--bind", `127.0.0.1:${port}`, "--ui"],
    { stdio: "ignore", env: host.env, cwd: host.workspace },
  );
  const origin = `http://127.0.0.1:${port}`;
  const stop = async () => {
    if (server.exitCode !== null) return;
    server.kill("SIGTERM");
    await new Promise((wake) => server.once("exit", wake));
  };
  const deadline = Date.now() + NEVER_MS;
  for (;;) {
    const up = await fetch(`${origin}/healthz`).then(
      (response) => response.ok,
      () => false,
    );
    if (up) return { origin, stop };
    if (server.exitCode !== null || Date.now() > deadline) {
      await stop();
      throw new Error("the llmlint views' server never answered");
    }
    await new Promise((wake) => setTimeout(wake, 20));
  }
}

const drawnSchema = z.object({
  ready_ms: z.number().positive(),
  reads: z.array(
    z.object({
      path: z.string(),
      asked_ms: z.number().nonnegative(),
      server_ms: z.number().nonnegative(),
      done_ms: z.number().nonnegative(),
      bytes: z.number().int().nonnegative(),
    }),
  ),
});

/** Runs in the page before anything of it: watch each frame for the view's own part. */
function watchLlmlint({
  view,
  repositories,
}: {
  readonly view: LlmlintView;
  readonly repositories: number;
}): void {
  // llmlint: ignore-block[e2e_uses_accessible_selectors] this runs inside the page on every frame to stamp the one llmlint's part is drawn in, where Playwright's role engine does not exist; the journeys find the same parts by role.
  const shown = (selector: string) =>
    [...document.querySelectorAll(selector)].filter((found) =>
      found.checkVisibility({ visibilityProperty: true }),
    ).length;
  const holds: Record<LlmlintView, () => boolean> = {
    // The counts, the first failures and the rule set, not the words before them.
    session: () =>
      shown('.session-llmlint [aria-label="Failures"] li[data-outcome]') ===
        3 && shown(".session-llmlint details") > 0,
    // Every repository, the failing rules, the latest runs and llmlint-test's tab.
    rules: () =>
      shown('.rules-page table[aria-label^="Repositories"] tbody tr') ===
        repositories &&
      shown('.rules-page [aria-label="Rules that failed most"] li') > 0 &&
      shown('.rules-page table[aria-label^="Latest runs"] tbody tr') > 0 &&
      shown('.rules-page nav[aria-label="llmlint"] a') === 4,
  };
  // llmlint: ignore-end[e2e_uses_accessible_selectors]
  const look = () => {
    if (!holds[view]()) {
      requestAnimationFrame(look);
      return;
    }
    const ready_ms = performance.now();
    const reads = performance
      .getEntriesByType("resource")
      .filter(
        (entry): entry is PerformanceResourceTiming =>
          entry instanceof PerformanceResourceTiming &&
          /\/api\/v2\/.*(?:llmlint|agents)/u.test(entry.name) &&
          entry.responseEnd > 0 &&
          entry.responseEnd <= ready_ms,
      )
      .map((entry) => ({
        path: new URL(entry.name).pathname,
        asked_ms: entry.requestStart,
        server_ms: entry.responseStart - entry.requestStart,
        done_ms: entry.responseEnd,
        bytes: entry.transferSize,
      }));
    Object.assign(window, { __llmlintDrawn: { ready_ms, reads } });
  };
  requestAnimationFrame(look);
}

/** Open `view` in a browser that has cached nothing, and read when its part shows. */
async function open(
  browser: Browser,
  origin: string,
  view: LlmlintView,
  { opened }: Host,
): Promise<LlmlintReading> {
  const context = await browser.newContext({
    viewport: { width: 1440, height: 900 },
  });
  try {
    const page = await context.newPage();
    await page.addInitScript(watchLlmlint, {
      view,
      repositories: workload.llmlint_repositories,
    });
    const address = {
      session: `/?run=${RUN}&node=${opened.node}&event=harness.${opened.historyId}`,
      rules: "/rules",
    }[view];
    await page.goto(`${origin}${address}`, { waitUntil: "commit" });
    await page.waitForFunction("window.__llmlintDrawn", undefined, {
      timeout: NEVER_MS,
    });
    const { ready_ms, reads } = drawnSchema.parse(
      await page.evaluate("window.__llmlintDrawn"),
    );
    const last = Math.max(...reads.map(({ done_ms }) => done_ms));
    return {
      seconds: ready_ms / 1000,
      server_s: Math.max(...reads.map(({ server_ms }) => server_ms)) / 1000,
      bytes: reads.reduce((sum, { bytes }) => sum + bytes, 0),
      draw_s: (ready_ms - last) / 1000,
      reads: reads.map(({ path, asked_ms, server_ms, done_ms, bytes }) => ({
        path,
        asked_s: asked_ms / 1000,
        server_s: server_ms / 1000,
        done_s: done_ms / 1000,
        bytes,
      })),
    };
  } finally {
    await context.close();
  }
}

const overviewSchema = z.object({
  totals: z.object({ runs: z.number().int(), rules: z.number().int() }),
  repositories: z.array(z.object({ repository: z.string().min(1) })),
});
const runsSchema = z.object({
  rows: z
    .array(z.object({ counts: z.record(z.string(), z.number().int()) }))
    .min(1),
});

/**
 * Hold the history to the workload the reading is reported at. Its rules and its runs'
 * outcomes are the generator's own to choose, so they are read back from what was
 * served, on a server no reading was taken from.
 */
async function holdToWorkload(host: Host, port: number): Promise<void> {
  const { origin, stop } = await serve(host, port);
  try {
    const read = async (path: string): Promise<unknown> => {
      const response = await fetch(`${origin}/api/v2/llmlint/${path}`);
      if (!response.ok) throw new Error(`${path}: ${await response.text()}`);
      return response.json();
    };
    const { totals, repositories } = overviewSchema.parse(
      await read("overview"),
    );
    // The run's lints add their repository's own rules to the generator's.
    const held =
      totals.runs === workload.llmlint_history_runs &&
      repositories.length === workload.llmlint_repositories &&
      totals.rules === workload.llmlint_rules + workload.llmlint_outcomes;
    const outcomes = await Promise.all(
      repositories.map(async ({ repository }) => {
        const { rows } = runsSchema.parse(
          await read(`runs?repository=${encodeURIComponent(repository)}`),
        );
        return rows.map(({ counts }) =>
          Object.values(counts).reduce((sum, count) => sum + count, 0),
        );
      }),
    );
    const sizes = [...new Set(outcomes.flat())];
    if (!held || sizes.length !== 1 || sizes[0] !== workload.llmlint_outcomes)
      throw new Error(
        `the history served holds ${totals.runs} runs over ${repositories.length} repositories, ${totals.rules} rules and ${sizes.join(" or ")} outcomes a run, which is not the workload workload.json states`,
      );
  } finally {
    await stop();
  }
}

export async function measureLlmlintViews(
  browser: Browser,
  freePort: () => Promise<number>,
) {
  const host = buildHost();
  try {
    const measured = async (view: LlmlintView) => {
      const readings: LlmlintReading[] = [];
      while (readings.length < READINGS) {
        const { origin, stop } = await serve(host, await freePort());
        try {
          readings.push(await open(browser, origin, view, host));
        } finally {
          await stop();
        }
      }
      const ordered = readings
        .map(({ seconds }) => seconds)
        .sort((left, right) => left - right);
      return {
        readings,
        median_s: ordered[Math.floor(READINGS / 2)] ?? Number.NaN,
      };
    };
    const [session, rules] = [
      await measured(LLMLINT_VIEWS[0]),
      await measured(LLMLINT_VIEWS[1]),
    ];
    await holdToWorkload(host, await freePort());
    return { session, rules };
  } finally {
    rmSync(host.workspace, { recursive: true, force: true });
  }
}
