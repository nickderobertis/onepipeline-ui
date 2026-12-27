/**
 * How soon a view shows what its nodes did to budgets, at the workload
 * `dag-ui-budgets-ready-seconds` states.
 *
 * Every reading is a server just started and a browser that has cached nothing,
 * over a cache filled as a host's own is: by the views having been opened once. The
 * first repository's history is read for real; the others published the very same
 * under names of their own, and `budget-cache.ts` says why theirs are written from it.
 */

import { type ChildProcess, execFileSync, spawn } from "node:child_process";
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { request } from "node:http";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import type { Browser } from "@playwright/test";
import { z } from "zod";
import { fillAlike } from "./budget-cache";
import { REPO, releaseBinary } from "./journey-world";
import { BUDGET_VIEWS, type BudgetReading, type BudgetView } from "./telemetry";
import workload from "./workload.json" with { type: "json" };

const PROVIDER = join(REPO, "tests/support/budget-provider.mjs");
const RUN = "budget-run";
const READINGS = 3;
/** A guard against a hang: only a view that never shows its budgets reaches it. */
const NEVER_MS = 120_000;
/**
 * The longest every history may take to be read from a filled cache. One read anew
 * alone takes longer, so past it the cache written for the others was refused.
 */
const FILLED_MS = 90_000;
/** The commit every change lands as: the newest results are later than it. */
const LANDS = workload.budget_commits - 10;
const GROUPS = 20;
const SLOWED = 5;

const repository = (index: number) => `acme/r${String(index).padStart(2, "0")}`;
const nodeId = (index: number) => `n${String(index).padStart(2, "0")}`;
const headOf = (index: number) => String(index).padStart(2, "0").repeat(20);

/**
 * What the repositories published, and the one run whose nodes changed them, in the
 * shape `examples/budget-corpus.rs` reads and refuses anything else than.
 */
function written() {
  const nodes = Array.from({ length: workload.budget_nodes }, (_, at) => at);
  return {
    repositories: [
      {
        repository: repository(0),
        alike: Array.from(
          { length: workload.budget_repositories - 1 },
          (_, at) => repository(at + 1),
        ),
        commits: workload.budget_commits,
        short_figures: true,
        budgets: [
          ...Array.from({ length: GROUPS }, (_, group) => ({
            id: `g${String(group).padStart(2, "0")}`,
            mean: 100 + group,
            noise: 2,
            count:
              workload.budgets_per_repository / GROUPS -
              (group === 0 ? SLOWED : 0),
            file: `packages/p${String(group).padStart(2, "0")}/budgets.yaml`,
          })),
          ...Array.from({ length: SLOWED }, (_, at) => ({
            id: `slow${at}`,
            mean: 100,
            noise: 2,
            events: [{ shift: { at: LANDS, by: 8 + at } }],
          })),
        ],
        changes: nodes.map((at) => ({
          ref: `work/${nodeId(at)}`,
          head: headOf(at),
          at: LANDS,
          measured: workload.budget_results_per_change,
          values: { [`g01-${at}`]: 170 },
        })),
      },
    ],
    runs: [
      {
        run: RUN,
        nodes: nodes.map((at) => ({
          id: nodeId(at),
          change: {
            repository: `github.com/${repository(at % workload.budget_repositories)}`,
            heads: [headOf(at)],
            landed_at: LANDS,
          },
          standing: "settled",
          check: "finished",
        })),
      },
    ],
  };
}

interface Host {
  readonly workspace: string;
  readonly cache: string;
  readonly runs: string;
  readonly env: NodeJS.ProcessEnv;
}

function buildHost(): Host {
  // `compile-release-server` puts the corpus writer beside the server.
  const writer = join(dirname(releaseBinary()), "budget-corpus");
  if (!existsSync(writer))
    throw new Error(
      `no ${writer}: run 'npx nx run dag-ui-read-latency:compile-release-server'`,
    );
  const workspace = mkdtempSync(join(tmpdir(), "dag-ui-budget-views-"));
  const runs = join(workspace, "runs");
  const published = join(workspace, "published");
  const cache = join(workspace, "cache");
  const config = join(workspace, "config");
  for (const directory of [
    runs,
    published,
    cache,
    join(config, "onebudgetspec"),
  ])
    mkdirSync(directory, { recursive: true });
  writeFileSync(
    join(config, "onebudgetspec/config.yaml"),
    JSON.stringify({ provider: [process.execPath, PROVIDER, published] }),
  );
  execFileSync(writer, {
    input: JSON.stringify({ published, runs_root: runs, ...written() }),
    // It prints every repository's commits, which nothing here reads.
    stdio: ["pipe", "ignore", "inherit"],
  });
  const env: NodeJS.ProcessEnv = {
    ...process.env,
    XDG_CONFIG_HOME: config,
    XDG_STATE_HOME: join(workspace, "state"),
    XDG_CACHE_HOME: cache,
    ONEAGENTGRAPH_STATE_DIR: join(workspace, "oneagentgraph"),
    ONEVCS_HOME: join(workspace, "onevcs-home"),
  };
  // A setting of whoever runs this would judge the changes by another's settings.
  for (const name of Object.keys(env))
    if (/^(?:ONEBUDGETSPEC|ONEPIPELINE|ONETASKGRAPH)_/u.test(name))
      delete env[name];
  return { workspace, cache, runs, env };
}

interface Serving {
  readonly origin: string;
  readonly stop: () => Promise<void>;
}

async function serve(host: Host, port: number): Promise<Serving> {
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
      throw new Error("the budget views' server never answered");
    }
    await new Promise((wake) => setTimeout(wake, 20));
  }
}

/**
 * Ask `path` and read its answer whole, or refuse once `within` has passed. Not
 * `fetch`, whose own five minutes a first read of a history can outlast.
 */
function ask(
  origin: string,
  path: string,
  { body, within }: { readonly body?: string; readonly within?: number } = {},
): Promise<void> {
  return new Promise((done, reject) => {
    const asked = request(
      `${origin}${path}`,
      body === undefined
        ? {}
        : {
            method: "POST",
            headers: { "content-type": "application/json" },
          },
      (response) => {
        response.resume();
        response.once("error", reject);
        response.once("end", () => {
          clearTimeout(late);
          if (response.statusCode === 200) done();
          else reject(new Error(`${path} answered ${response.statusCode}`));
        });
      },
    );
    const late =
      within === undefined
        ? undefined
        : setTimeout(
            () =>
              asked.destroy(
                new Error(
                  `${path} took over ${within / 1000} s on a filled cache; ACTION: hold budget-cache.ts to the pinned onebudgetspec-core's cache layout`,
                ),
              ),
            within,
          );
    asked.once("error", reject);
    asked.end(body);
  });
}

const ADDRESS: Readonly<Record<BudgetView, string>> = {
  graph: `/?run=${RUN}&view=graph`,
  overall: `/?run=${RUN}&view=overall`,
  node: `/?run=${RUN}&node=${nodeId(0)}&tab=budgets`,
  budgets: "/budgets",
};

/** Set by the page the moment its budgets are drawn, on the clock its reads are on. */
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

/** Runs in the page before anything of it: watch each frame for the view's budgets. */
function watchBudgets({
  view,
  nodes,
}: {
  readonly view: BudgetView;
  readonly nodes: number;
}): void {
  // llmlint: ignore-block[e2e_uses_accessible_selectors] this runs inside the page on every frame to stamp the one its budgets are drawn in, where Playwright's role engine does not exist; the journeys find the same parts by role.
  const shown = (selector: string) =>
    [...document.querySelectorAll(selector)].filter((found) =>
      found.checkVisibility({ visibilityProperty: true }),
    ).length;
  const holds: Record<BudgetView, () => boolean> = {
    // Every card's counts, not the words that stand in for them.
    graph: () => shown(".node-budgets .budget-counts") === nodes,
    overall: () =>
      shown('[role="group"][aria-label="Budgets"] .budget-counts') === 1 &&
      shown('[aria-label="Budgets this run changed"] .obs-range-strip') === 3,
    node: () => shown(".node-budgets-tab .budget-row .obs-range-strip") > 0,
    budgets: () => shown(".budgets-page li[data-state]") > 0,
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
          /\/api\/v2\/.*budgets/u.test(entry.name) &&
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
    Object.assign(window, { __budgetsDrawn: { ready_ms, reads } });
  };
  requestAnimationFrame(look);
}

/** Open `view` in a browser that has cached nothing, and read when its budgets show. */
async function open(
  browser: Browser,
  origin: string,
  view: BudgetView,
): Promise<BudgetReading> {
  const context = await browser.newContext({
    viewport: { width: 1440, height: 900 },
  });
  try {
    const page = await context.newPage();
    await page.addInitScript(watchBudgets, {
      view,
      nodes: workload.budget_nodes,
    });
    await page.goto(`${origin}${ADDRESS[view]}`, { waitUntil: "commit" });
    await page.waitForFunction("window.__budgetsDrawn", undefined, {
      timeout: NEVER_MS,
    });
    const { ready_ms, reads } = drawnSchema.parse(
      await page.evaluate("window.__budgetsDrawn"),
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

/** The clock hour the Budgets page's window ends in. */
const hour = () => Math.floor(Date.now() / 3_600_000);

export async function measureBudgetViews(
  browser: Browser,
  freePort: () => Promise<number>,
) {
  const host = buildHost();
  const on = async <T>(use: (origin: string) => Promise<T>): Promise<T> => {
    const { origin, stop } = await serve(host, await freePort());
    try {
      return await use(origin);
    } finally {
      await stop();
    }
  };
  try {
    await on((origin) =>
      ask(origin, "/api/v2/budgets/refresh", {
        body: JSON.stringify({ units: [repository(0)] }),
      }),
    );
    fillAlike(
      host.cache,
      repository(0),
      Array.from({ length: workload.budget_repositories - 1 }, (_, at) =>
        repository(at + 1),
      ),
    );
    await on(async (origin) => {
      await ask(origin, "/api/v2/budgets/units", { within: FILLED_MS });
      await ask(origin, `/api/v2/runs/${RUN}/budgets`);
      for (const view of BUDGET_VIEWS) await open(browser, origin, view);
    });
    const read = async (view: BudgetView): Promise<BudgetReading[]> => {
      const started = hour();
      const readings: BudgetReading[] = [];
      while (readings.length < READINGS)
        readings.push(await on((origin) => open(browser, origin, view)));
      if (hour() === started) return readings;
      // The page's window moved an hour, and nothing had been asked over it yet.
      await on((origin) => open(browser, origin, view));
      return read(view);
    };
    const measured = async (view: BudgetView) => {
      const readings = await read(view);
      const ordered = readings
        .map(({ seconds }) => seconds)
        .sort((left, right) => left - right);
      return {
        readings,
        median_s: ordered[Math.floor(READINGS / 2)] ?? Number.NaN,
      };
    };
    return {
      graph: await measured("graph"),
      overall: await measured("overall"),
      node: await measured("node"),
      budgets: await measured("budgets"),
    };
  } finally {
    rmSync(host.workspace, { recursive: true, force: true });
  }
}
