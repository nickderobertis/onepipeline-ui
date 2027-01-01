import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join, sep } from "node:path";
import { defineConfig } from "@playwright/test";
import { z } from "zod";

/**
 * The loopback address every server here binds, every URL here names, and every
 * readiness check here connects to — one literal, because the whole failure it
 * exists to prevent is two of them disagreeing.
 *
 * An address rather than `localhost`, and named rather than defaulted, because
 * `localhost` is a name a host resolves and this is a number a socket binds. Vite's
 * dev server binds whatever `--host` resolves to and defaults to `localhost`, so on
 * a host whose `/etc/hosts` gives `::1` first — as Ubuntu images with
 * `::1 localhost` do, and Node resolves verbatim since 17 — it listens on `[::1]`
 * alone while Playwright waits on `http://127.0.0.1:<port>`, which is refused for
 * the whole readiness budget. It prints `ready in 253 ms` either way, so the log
 * says a server started and Playwright says one never did. That is a CI failure
 * this tier cannot see from a host where the same name resolves to `127.0.0.1`.
 */
const LOOPBACK = "127.0.0.1";

/**
 * The app these journeys drive, which is where the Vite origins below run from:
 * that is where its `vite.config.ts` and the bundle `dag-ui:build` produced are.
 *
 * The fixture servers are named from this project instead, because the script
 * they run belongs to the journeys rather than to the app.
 */
const APP = join(import.meta.dirname, "../dag-ui");

/** The fixture server this project owns, named from this file. */
const SERVE_FIXTURE = join(import.meta.dirname, "fixtures/serve-fixture.mjs");

/**
 * Everything one run of this tier must not share with another: its ports and the
 * fixture directory its servers build.
 *
 * Concurrent worktrees are the normal state on this host, so two runs of this tier
 * overlapping is normal too — and fixed ports plus one shared fixture path made them
 * collide by construction. The second run's `--strictPort` Vite refuses to start on a
 * port the first is holding, and its fixture server rebuilds, from scratch, the very
 * run directory the first run is asserting against.
 *
 * The choice is made once per *run* rather than once per process: Playwright loads this
 * file again in every worker it forks, and a worker that chose ports of its own would
 * drive servers nobody started. Workers are forked with the runner's environment, so
 * the runner records what it chose there and every later process — worker, teardown —
 * reads that back instead of choosing again.
 */
const port = z.number().int().min(1).max(65535);
/**
 * The fixture directory, confined to the shape this tier makes for itself.
 *
 * `e2e/global-teardown.ts` removes this path recursively, and it arrives through
 * the environment — which every worker inherits and anything else could set. A
 * length check would let one that named a checkout be deleted by the run that
 * read it, so what is accepted is what `mkdtempSync` below produces and nothing
 * else: a directory of this host's temporary directory, named by this tier.
 */
const FIXTURE_PREFIX = join(tmpdir(), "dag-ui-e2e-fixture-");
const fixtureWorkspace = z
  .string()
  .startsWith(
    FIXTURE_PREFIX,
    `a fixture workspace is a ${FIXTURE_PREFIX}* directory`,
  )
  .refine((path) => !path.slice(FIXTURE_PREFIX.length).includes(sep), {
    message:
      "a fixture workspace is that directory itself, not a path under it",
  });

const sessionSchema = z.object({
  api: port,
  ui: port,
  offlineApi: port,
  offlineUi: port,
  stalledApi: port,
  stalledUi: port,
  changedApi: port,
  changedUi: port,
  workspace: fixtureWorkspace,
});
type Session = z.infer<typeof sessionSchema>;

/**
 * The program that finds eight ports free together; running it is what produces the
 * eight numbers.
 *
 * They are a block below 32768, under every port Linux, macOS and Windows by default
 * hand to a socket that names none. Nothing here reserves a port, because it has to be
 * free for a server to take it, and the servers start one at a time: a number from the
 * kernel's own range could go to any other process first, a server of the
 * `dag-ui-e2e:test` run beside `test-isolation` included. Binding the whole block is
 * what says it is free, and a random start is what keeps two runs apart. Should two
 * choose overlapping blocks at once, a `--strictPort` Vite or the stall server refuses
 * to start; no run quietly attaches to another run's server.
 *
 * It runs in a child process because the answer has to be produced synchronously,
 * before this module finishes evaluating, and binding a socket in Node is not.
 */
const FREE_PORTS_SCRIPT = `
const { randomInt } = require("node:crypto");
const { once } = require("node:events");
const { createServer } = require("node:net");
const free = async (ports) => {
  const held = ports.map(() => createServer());
  const bound = await Promise.allSettled(
    held.map((server, at) => once(server.listen(ports[at], "${LOOPBACK}"), "listening")),
  );
  for (const server of held) server.close();
  return bound.every(({ status }) => status === "fulfilled");
};
(async () => {
  for (let tries = 0; tries < 100; tries += 1) {
    const first = randomInt(20000, 32768 - 7);
    const ports = Array.from({ length: 8 }, (_, at) => first + at);
    if (await free(ports)) return console.log(JSON.stringify(ports));
  }
  throw new Error("no eight ports together are free between 20000 and 32767");
})();
`;

/**
 * A fixed name for the fixture directory, which only the screenshot tier asks for.
 *
 * Served payloads carry paths under it, and `mkdtempSync`'s random suffix would
 * give them a different width on every capture. The capture runs in a container
 * whose temporary directory nothing else shares; elsewhere `mkdirSync` refuses a
 * second run rather than sharing a directory.
 */
const fixtureName = z
  .string()
  .regex(/^[a-z0-9-]+$/, "a fixture name is lowercase letters, digits and -");

function makeWorkspace(): string {
  const named = process.env.DAG_UI_E2E_FIXTURE_NAME;
  if (named === undefined) return mkdtempSync(FIXTURE_PREFIX);
  const workspace = `${FIXTURE_PREFIX}${fixtureName.parse(named)}`;
  mkdirSync(workspace);
  return workspace;
}

function chooseSession(): Session {
  const [
    api,
    ui,
    offlineApi,
    offlineUi,
    stalledApi,
    stalledUi,
    changedApi,
    changedUi,
  ] = z.tuple([port, port, port, port, port, port, port, port]).parse(
    JSON.parse(
      execFileSync(process.execPath, ["-e", FREE_PORTS_SCRIPT], {
        encoding: "utf8",
      }),
    ),
  );
  return {
    api,
    ui,
    offlineApi,
    offlineUi,
    stalledApi,
    stalledUi,
    changedApi,
    changedUi,
    workspace: makeWorkspace(),
  };
}

function currentSession(): Session {
  const recorded = process.env.DAG_UI_E2E_SESSION;
  if (recorded !== undefined) {
    return sessionSchema.parse(JSON.parse(recorded));
  }
  const chosen = chooseSession();
  process.env.DAG_UI_E2E_SESSION = JSON.stringify(chosen);
  return chosen;
}

const session = currentSession();

/**
 * The read API's own origin, which serves the browser view too: the fixture
 * server below starts it with `--ui`, so this is the view and the API from one
 * `onepipeline-api serve` with no static server in front — the way a host that
 * installed the binary alone opens it. `dag-ui-served.spec.ts` drives it;
 * every other journey reaches the same server through the Vite preview below,
 * which is what holds the API to answering the same with the view beside it.
 */
export const SERVED_UI_URL = `http://${LOOPBACK}:${session.api}`;
/**
 * A second UI origin whose proxy points at a port where every connection is dropped
 * as it arrives. It is how the unreachable-API journey reaches the real failure — a
 * real browser making real requests that really fail — without mocking anything. The
 * stall server below holds that port for the run rather than leaving it free, because
 * a free port is one a concurrent run's API server could take, and this journey would
 * quietly be driving a reachable API.
 */
export const OFFLINE_UI_URL = `http://${LOOPBACK}:${session.offlineUi}`;
/**
 * A third UI origin whose proxy points at a listener that accepts and never answers,
 * so the app's first read stays in flight and its loading view stays on screen long
 * enough for a real browser to observe it.
 */
export const STALLED_UI_URL = `http://${LOOPBACK}:${session.stalledUi}`;
/**
 * Where the fixture server writes the run directory it serves, rebuilt on every start.
 * It is this run's own directory, and it sits outside the checkout, so no tool has to
 * be told to ignore it. `e2e/global-teardown.ts` removes it when the run ends. Many
 * journeys read it at once, so none changes it: that is what `CHANGED_WORKSPACE` is for.
 */
export const FIXTURE_WORKSPACE = session.workspace;
/**
 * The same corpus again, behind a server and an origin of its own, for the one spec
 * whose journeys change what the server is serving (`CHANGES_ITS_SERVER`). Named after
 * the run's fixture directory, and removed with it.
 */
export const CHANGED_WORKSPACE = `${session.workspace}-changed`;
/**
 * Where this run writes its artifacts: a directory of its own under `test-results/`,
 * named after its fixture workspace. Playwright empties its output directory as a run
 * starts, so one directory shared between runs is a concurrent run's deleted out from
 * under it — `dag-ui-e2e:test` and `test-isolation` run side by side in ci.yml's
 * `test-linux`, and the isolation spec launches runs of this config besides, and a run
 * failed there with `ENOENT … scandir test-results`. It stays in the checkout rather
 * than in the fixture workspace so a failed run's traces outlive the teardown.
 */
export const OUTPUT_DIR = join(
  import.meta.dirname,
  "test-results",
  basename(session.workspace),
);

/**
 * What other configs select. The gallery lives beside the journeys because it drives
 * the same surfaces against the same stack, but it asserts nothing and writes images;
 * `screenshots.config.ts` selects it, and `just dag-ui-screens` is when it runs.
 * `isolation/` runs *this* config rather than being run by it. Both would otherwise
 * be selected, since the journeys and they share a directory. The load telemetry is
 * `dag-ui-e2e:test-load`'s, in a config of its own, and the read-latency telemetry
 * is its own project's.
 */
const NOT_THIS_TIER = [
  "**/*.screens.spec.ts",
  "isolation/**",
  "load/**",
  "read-latency/**",
];

/**
 * The spec whose journeys change what their server is serving: records appended to a
 * run, a run taken away. They run one at a time, against a server nothing else reads.
 */
const CHANGES_ITS_SERVER = ["**/dag-ui.spec.ts"];

/**
 * Specs that read only servers they start themselves, each over a directory of its
 * own, so any of them may run beside any other (see `workers` below).
 */
const OWN_SERVERS = [
  "**/dag-ui-human-items.spec.ts",
  "**/dag-ui-update-settings.spec.ts",
  "**/dag-ui-attest.spec.ts",
  "**/dag-ui-human-items-expiry.spec.ts",
  "**/dag-ui-event-list.spec.ts",
  "**/dag-ui-event-order.spec.ts",
  "**/dag-ui-connection.spec.ts",
  "**/dag-ui-event-details.spec.ts",
  "**/dag-ui-file-changes.spec.ts",
  "**/dag-ui-sealed.spec.ts",
  "**/dag-ui-skill-links.spec.ts",
  "**/dag-ui-budget-*.spec.ts",
  "**/dag-ui-conversation-focus.spec.ts",
  "**/dag-ui-judge-events.spec.ts",
  "**/dag-ui-judge-turns.spec.ts",
  "**/dag-ui-readable-tools.spec.ts",
  "**/dag-ui-turn-times.spec.ts",
  "**/dag-ui-chart-inset.spec.ts",
  "**/dag-ui-ruling-row-chart.spec.ts",
  "**/dag-ui-header.spec.ts",
  "**/dag-ui-live-updates.spec.ts",
  "**/dag-ui-shutdown.spec.ts",
  "**/dag-ui-held-rest.spec.ts",
  "**/dag-ui-transcripts.spec.ts",
  "**/dag-ui-check-visibility.spec.ts",
  "**/dag-ui-node-timeline-load.spec.ts",
  "**/dag-ui-run-state.spec.ts",
  "**/dag-ui-readability.spec.ts",
  "**/dag-ui-command-steps.spec.ts",
  "**/dag-ui-timeline-hover.spec.ts",
  "**/dag-ui-timeline-axis.spec.ts",
  "**/dag-ui-large-run-views.spec.ts",
  "**/dag-ui-project-centric.spec.ts",
  "**/dag-ui-refusals.spec.ts",
  "**/dag-ui-review-loop.spec.ts",
  "**/dag-ui-preserve.spec.ts",
];

export default defineConfig({
  testDir: ".",
  globalTeardown: "./global-teardown.ts",
  outputDir: OUTPUT_DIR,
  /**
   * On a pull request Playwright otherwise fetches the base commit with `--depth=1`
   * to put the diff in its report. That marks the commit shallow in the checkout every
   * other task of the job is reading, so `git merge-base` finds no common ancestor
   * once the base has moved on, and the tiers that compare against it fail.
   */
  captureGitInfo: { diff: false },
  /**
   * Budgeted for this host rather than inherited. Every wait here crosses the browser,
   * the dev server, the axum server and a disk read, and this host runs live agent dispatches
   * beside its own tests, which roughly doubles a journey. Playwright's 5 s / 30 s
   * defaults assume a dedicated runner; the sibling configs driving the same servers
   * already budget for that (`isolation.config.ts`, `screenshots.config.ts`).
   *
   * Neither value can make a failing assertion pass — an element that never arrives
   * still fails, 15 s later.
   */
  expect: { timeout: 15_000 },
  timeout: 120_000,
  // The tier ends on its longest lane, and its journeys wait on pages far more than
  // they compute: 667 CPU-seconds in 594 s of wall at three workers
  // (docs/linux-cold-cache-timing.md). A lane is one worker where its journeys share a
  // server, and the specs that share nothing take a file each from three.
  workers: 5,
  fullyParallel: false,
  projects: [
    {
      name: "shared-server",
      testIgnore: [...NOT_THIS_TIER, ...CHANGES_ITS_SERVER, ...OWN_SERVERS],
      workers: 1,
    },
    {
      name: "changed-server",
      testMatch: CHANGES_ITS_SERVER,
      use: { baseURL: `http://${LOOPBACK}:${session.changedUi}` },
      workers: 1,
    },
    { name: "own-servers", testMatch: OWN_SERVERS, workers: 3 },
  ],
  use: {
    baseURL: `http://${LOOPBACK}:${session.ui}`,
    // On a re-run of a failed CI job, a failing journey keeps its trace —
    // every request with when it left and when it was answered, the console and
    // the DOM at each step — so a read that never answered can be read back
    // rather than guessed at; ci.yml's test-linux uploads `test-results/` when
    // the job fails. Only on a re-run: recording snapshots costs every journey
    // on a loaded runner, and a first attempt that passes should pay nothing.
    // Screenshots are off: the DOM snapshots say what was drawn.
    trace: {
      mode:
        Number(process.env.GITHUB_RUN_ATTEMPT ?? "1") > 1
          ? "retain-on-failure"
          : "off",
      screenshots: false,
    },
  },
  /**
   * Every timeout below is a *readiness* budget: how long a process may take to bind
   * its port, not how long it may take to exist. So no command here may build
   * anything. That is why the UI origins are `vite preview` over a bundle
   * `dag-ui:build` already produced rather than a `vite build` of their own, and
   * why the read API the fixture server serves through is built by
   * `dag-ui:build-api-server`. `dag-ui-e2e:test` depends on both of them, and
   * `serve-fixture.mjs` finds that binary and refuses in milliseconds when it is
   * absent. A compile here is a wait whose length is the runner's and whatever else
   * holds the cargo lock, and Playwright can only report it as a server that would
   * not start — which is the one thing that was not wrong.
   *
   * Every entry is named and keeps its stdout, because the whole of what Playwright
   * reports when one of them does not become ready is `Timed out waiting 120000ms
   * from config.webServer` — which names neither the server nor the reason. It
   * starts them one at a time, so on a host where that happens the run ends with no
   * record of which of them it was waiting for, and none of what the ones that
   * did start had said. `name` puts that on every line; `stdout: "pipe"` keeps the
   * line each server prints when it binds, which is the one that answers whether it
   * ever did. Playwright discards stdout by default, and here it is the evidence.
   */
  webServer: [
    {
      name: "fixture-api",
      cwd: APP,
      command: `node ${SERVE_FIXTURE} --workspace ${FIXTURE_WORKSPACE} --port ${session.api} --ui`,
      url: `http://${LOOPBACK}:${session.api}/healthz`,
      reuseExistingServer: false,
      stdout: "pipe",
      timeout: 120_000,
    },
    {
      name: "ui",
      cwd: APP,
      command: `npx vite preview --config vite.config.ts --host ${LOOPBACK} --port ${session.ui} --strictPort`,
      url: `http://${LOOPBACK}:${session.ui}`,
      env: { DAG_UI_API_URL: `http://${LOOPBACK}:${session.api}` },
      reuseExistingServer: false,
      stdout: "pipe",
      timeout: 120_000,
    },
    {
      name: "changed-api",
      cwd: APP,
      command: `node ${SERVE_FIXTURE} --workspace ${CHANGED_WORKSPACE} --port ${session.changedApi} --ui`,
      url: `http://${LOOPBACK}:${session.changedApi}/healthz`,
      reuseExistingServer: false,
      stdout: "pipe",
      timeout: 120_000,
    },
    {
      name: "changed-ui",
      cwd: APP,
      command: `npx vite preview --config vite.config.ts --host ${LOOPBACK} --port ${session.changedUi} --strictPort`,
      url: `http://${LOOPBACK}:${session.changedUi}`,
      env: { DAG_UI_API_URL: `http://${LOOPBACK}:${session.changedApi}` },
      reuseExistingServer: false,
      stdout: "pipe",
      timeout: 120_000,
    },
    {
      name: "stalled-api",
      cwd: APP,
      command: `node ${SERVE_FIXTURE} --stall --port ${session.stalledApi} --refuse-port ${session.offlineApi}`,
      /**
       * Readiness is what this server says, because it is the one server here that
       * answers nothing when it is working — an accepted connection is all a
       * reader could ask it for, and Playwright's `port` check asks the host that
       * question rather than this process: it says *something* is listening on that
       * number, which is also true of anything else that took it. The line says
       * this process took both of its ports. `port` stays alongside it for the
       * check Playwright makes before starting anything, which is what refuses a
       * port another run is already holding.
       */
      port: session.stalledApi,
      wait: {
        stdout: new RegExp(
          `serve-fixture: stalling on 127\\.0\\.0\\.1:${session.stalledApi}\\b`,
        ),
      },
      reuseExistingServer: false,
      stdout: "pipe",
      timeout: 120_000,
    },
    {
      name: "stalled-ui",
      cwd: APP,
      command: `npx vite preview --config vite.config.ts --host ${LOOPBACK} --port ${session.stalledUi} --strictPort`,
      url: STALLED_UI_URL,
      env: { DAG_UI_API_URL: `http://${LOOPBACK}:${session.stalledApi}` },
      reuseExistingServer: false,
      stdout: "pipe",
      timeout: 120_000,
    },
    {
      name: "offline-ui",
      cwd: APP,
      command: `npx vite preview --config vite.config.ts --host ${LOOPBACK} --port ${session.offlineUi} --strictPort`,
      url: OFFLINE_UI_URL,
      env: { DAG_UI_API_URL: `http://${LOOPBACK}:${session.offlineApi}` },
      reuseExistingServer: false,
      stdout: "pipe",
      timeout: 120_000,
    },
  ],
});
