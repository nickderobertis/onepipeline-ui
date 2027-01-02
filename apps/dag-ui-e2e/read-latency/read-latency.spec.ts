/**
 * How fast Action items follows what is written, and what that costs the browser
 * — recorded into `telemetry/read-latency.json` for the budgets in
 * `budgets.yaml` to read.
 *
 * One corpus at this host's scale (`../load/corpus.mjs`, sized by `workload.json`)
 * and a human-item journal grown through the real CLI to this host's size serve
 * both pages. Each page then starts from that journal and a fresh
 * `onepipeline-api serve --ui`, the release build that embeds the built bundle.
 * While the page is open, the real `onepipeline human-items` CLI raises, answers,
 * completes and dismisses one write every few seconds, and this records:
 *
 * - every request the browser sends (`page.on("request")`);
 * - per write, the lag from its commit — the journal's own modification time —
 *   to the page's list rendering the change, seen by a DOM observer in the page;
 * - when each `human-items.patch` frame arrived, as a breakdown of that lag;
 * - for one 50-answer batch sent from the page, from the send bar's press to each
 *   of two open tabs' list no longer holding any of the 50.
 *
 * Apart from those, one large run's first useful screens, the rest arriving, its
 * history pages and its status read are recorded into
 * `telemetry/read-latency-large.json` for `large-run/budgets.yaml`, by a test of
 * their own that `dag-ui-read-latency:test-large` runs.
 *
 * This asserts behaviour only, and holds no time bound beyond a guard against a
 * hang: every threshold is the budgets file's.
 */

import {
  type ChildProcess,
  execFile,
  execFileSync,
  spawn,
} from "node:child_process";
import {
  constants,
  copyFileSync,
  cpSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { createServer } from "node:net";
import { availableParallelism, loadavg, tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { promisify } from "node:util";
import { gzipSync } from "node:zlib";
import {
  liveRunDetailSchema,
  runTimelineSchema,
} from "@onepipeline-ui/dag-model";
import {
  type Browser,
  type BrowserContext,
  expect,
  type Page,
  test,
} from "@playwright/test";
import { z } from "zod";
import { measureBudgetViews } from "./budget-views";
import { visibleOf } from "./journey-world";
import largeWorkload from "./large-run-workload.json" with { type: "json" };
import { measureLlmlintViews } from "./llmlint-views";
import {
  checkAnswer,
  checkScreen,
  SCREEN_OBSERVER,
  type ScreenState,
  screenStateSchema,
  type Visible,
} from "./mark";
import {
  listenForRest,
  type RestListener,
  restArrivedAt,
} from "./rest-arrived";
import {
  type FIRST_VIEWS,
  firstViewSchema,
  type LargeRun,
  largeTelemetrySchema,
  MEASURED_VIEWS,
  type Reading,
  type ServerSplit,
  telemetrySchema,
} from "./telemetry";
import workload from "./workload.json" with { type: "json" };

const HISTORY_LOADING = "The rest of this run's history is still loading";

const REPO = resolve(import.meta.dirname, "../../..");
const TELEMETRY = join(import.meta.dirname, "telemetry/read-latency.json");
const LARGE_TELEMETRY = join(
  import.meta.dirname,
  "telemetry/read-latency-large.json",
);
const CORPUS = join(import.meta.dirname, "../load/corpus.mjs");
const WORKLOAD = join(import.meta.dirname, "workload.json");
const LARGE_WORKLOAD = join(import.meta.dirname, "large-run-workload.json");
/**
 * `measure-run-load-on-host`'s root, served as it stands: this harness writes no run
 * there, and the server it starts writes only what its own reads of a run write.
 */
const HOST_RUNS_ROOT = process.env.READ_LATENCY_RUNS_ROOT;
const HOST_OUTPUT = process.env.READ_LATENCY_OUTPUT;
const HOST_RUN = process.env.READ_LATENCY_RUN;
const HOST_NODE = process.env.READ_LATENCY_NODE;
const ENGINE = join(REPO, ".tools/bin/onepipeline");
/** The session every item here is raised as. */
const OWNER = "read-latency-session";
/** The priority every write in a window is raised at, which the filter selects. */
const WRITTEN_PRIORITY = "high";
/** A guard against a hang: only a page that never renders a write reaches it. */
const NEVER = 120_000;

const run = promisify(execFile);

/**
 * The server `compile-release-server` builds: the release's own Linux build, in
 * the cargo target directory `scripts/build-linux-wheel.sh` gives that target.
 */
function releaseBinary(): string {
  const triple = "x86_64-unknown-linux-gnu";
  const binary = join(
    REPO,
    "target",
    `wheel-${triple}`,
    triple,
    "release",
    "onepipeline-api",
  );
  if (!existsSync(binary))
    throw new Error(
      `no ${binary}: run 'npx nx run dag-ui-read-latency:test', which builds it after the bundle`,
    );
  return binary;
}

function freePort(): Promise<number> {
  return new Promise((resolvePort, reject) => {
    const probe = createServer();
    probe.once("error", reject);
    probe.listen(0, "127.0.0.1", () => {
      const address = probe.address();
      probe.close(() =>
        typeof address === "object" && address !== null
          ? resolvePort(address.port)
          : reject(new Error("the kernel named no port")),
      );
    });
  });
}

/** Where this tier's corpus lives, and the environment everything here runs in. */
interface World {
  readonly workspace: string;
  readonly runsRoot: string;
  readonly work: string;
  readonly env: NodeJS.ProcessEnv;
  readonly journal: string;
}

/** The corpus and a host whose configuration enables human items. */
function buildWorld(): World {
  const workspace = mkdtempSync(join(tmpdir(), "dag-ui-read-latency-"));
  const runsRoot = join(workspace, "runs");
  execFileSync(process.execPath, [CORPUS, runsRoot, WORKLOAD], {
    encoding: "utf8",
    maxBuffer: 1 << 20,
  });
  const config = join(workspace, "config/onepipeline");
  mkdirSync(config, { recursive: true });
  writeFileSync(join(config, "config.yaml"), "human_items:\n  enabled: true\n");
  const work = join(workspace, "work");
  mkdirSync(work);
  const env: NodeJS.ProcessEnv = {
    ...process.env,
    XDG_CONFIG_HOME: join(workspace, "config"),
    XDG_STATE_HOME: join(workspace, "state"),
    XDG_CACHE_HOME: join(workspace, "cache"),
    ONEAGENTGRAPH_STATE_DIR: join(workspace, "oneagentgraph"),
    ONEVCS_HOME: join(workspace, "onevcs-home"),
    ONEPIPELINE_PROJECT_DIR: join(workspace, "overrides"),
    ONEPIPELINE_RUNS_DIR: runsRoot,
  };
  for (const name of Object.keys(env))
    if (name.startsWith("ONETASKGRAPH_")) delete env[name];
  for (const name of [
    "ONEPIPELINE_CONFIG",
    "ONEPIPELINE_LAUNCHER_SESSION",
    "ONEPIPELINE_WAKE_BUDGET",
    "ONEPIPELINE_UI_LIVE_TRACE",
  ])
    delete env[name];
  return {
    workspace,
    runsRoot,
    work,
    env,
    journal: join(runsRoot, "human-items/events.ndjson"),
  };
}

const receiptSchema = z.object({
  item: z.object({ item: z.object({ id: z.string().min(1) }) }),
});

/** `onepipeline human-items ARGS…` in this world, as the real CLI answers it. */
async function humanItems(world: World, args: string[]): Promise<string> {
  const { stdout } = await run(ENGINE, ["human-items", ...args], {
    cwd: world.work,
    env: world.env,
    maxBuffer: 1 << 24,
  });
  return stdout;
}

/** Raise an item that blocks nothing, as its owner; answers its id. */
async function raise(
  world: World,
  key: string,
  kind: "question" | "task",
  priority: string,
  body: string,
  choices: readonly object[] = [],
): Promise<string> {
  const input = join(world.work, `raise-${key}.json`);
  writeFileSync(
    input,
    JSON.stringify({
      schema_version: 1,
      approval: null,
      dedup_key: key,
      kind,
      title: titleOf(key),
      body,
      ...(choices.length === 0 ? {} : { choices }),
      priority,
      owner: { session: OWNER, run: null, plan: null },
      block: { scope: "nothing" },
    }),
  );
  const { stdout } = await run(
    ENGINE,
    ["human-items", "raise", "--input", input],
    {
      cwd: world.work,
      env: { ...world.env, ONEPIPELINE_LAUNCHER_SESSION: OWNER },
      maxBuffer: 1 << 24,
    },
  );
  return receiptSchema.parse(JSON.parse(stdout)).item.item.id;
}

const titleOf = (key: string) => `Read latency item ${key}`;

function journalSize(world: World) {
  const text = readFileSync(world.journal, "utf8");
  return {
    events: text.split("\n").filter((line) => line.trim() !== "").length,
    bytes: Buffer.byteLength(text),
  };
}

/**
 * The journal this host's real one measures: so many events and so many bytes,
 * every one written by the real CLI. The items that get resolved are written
 * first, and then each remaining raise's body is sized from what is left and from
 * what the last raise's record took beyond its body, so the journal lands on its
 * size without this knowing a record's shape.
 */
async function growJournal(world: World): Promise<string> {
  const raises = workload.human_item_raises_at_start;
  const resolutions = workload.human_item_events_at_start - raises;
  const priorities = ["urgent", "medium", "low", "high"];
  const SENTENCE = "A body as long as a real item's. ";
  const raiseSeed = async (index: number, sentences: number) => {
    const kind = index % 2 === 0 ? "question" : "task";
    const priority = priorities[index % priorities.length] ?? "low";
    const body = SENTENCE.repeat(sentences);
    const id = await raise(world, `seed-${index}`, kind, priority, body);
    return { id, kind };
  };
  for (let index = 0; index < resolutions; index += 1) {
    const { id, kind } = await raiseSeed(index, 10);
    if (index % 3 === 2)
      await humanItems(world, ["dismiss", id, "--reason", "not needed"]);
    else if (kind === "question")
      await humanItems(world, ["answer", id, "--text", "Yes"]);
    else await humanItems(world, ["complete", id]);
  }
  let overhead = 1000;
  for (let index = resolutions; index < raises; index += 1) {
    const before = journalSize(world).bytes;
    const left = workload.human_item_bytes_at_start - before;
    const sentences = Math.max(
      1,
      Math.round((left / (raises - index) - overhead) / SENTENCE.length),
    );
    await raiseSeed(index, sentences);
    overhead = journalSize(world).bytes - before - sentences * SENTENCE.length;
  }
  const grown = join(world.workspace, "human-items.grown");
  cpSync(join(world.runsRoot, "human-items"), grown, { recursive: true });
  return grown;
}

/** A fresh server over the world, from the journal `grown` holds. */
async function serveFresh(world: World, grown: string, name: string) {
  rmSync(join(world.runsRoot, "human-items"), { recursive: true, force: true });
  cpSync(grown, join(world.runsRoot, "human-items"), { recursive: true });
  const bin = join(world.workspace, `bin-${name}`);
  mkdirSync(bin);
  const staged = join(bin, "onepipeline-api");
  copyFileSync(releaseBinary(), staged, constants.COPYFILE_FICLONE);
  const port = await freePort();
  const origin = `http://127.0.0.1:${port}`;
  // The server's own default poll interval: this measures the shipped cadence.
  const server: ChildProcess = spawn(
    staged,
    [
      "serve",
      "--runs-root",
      world.runsRoot,
      "--bind",
      `127.0.0.1:${port}`,
      "--session",
      OWNER,
      "--ui",
    ],
    {
      stdio: ["ignore", "inherit", "inherit"],
      env: world.env,
      cwd: world.work,
    },
  );
  const deadline = Date.now() + NEVER;
  for (;;) {
    if (server.exitCode !== null)
      throw new Error(`the ${name} server exited ${server.exitCode}`);
    const up = await fetch(`${origin}/healthz`).then(
      (response) => response.ok,
      () => false,
    );
    if (up) return { origin, server };
    if (Date.now() > deadline)
      throw new Error(`the ${name} server never answered`);
    await new Promise((wake) => setTimeout(wake, 100));
  }
}

async function stopServing(server: ChildProcess): Promise<void> {
  server.kill("SIGTERM");
  if (server.exitCode === null)
    await new Promise((wake) => server.once("exit", wake));
}

const hostLoad = () => {
  const [load_1m = 0, load_5m = 0, load_15m = 0] = loadavg();
  return { load_1m, load_5m, load_15m, cores: availableParallelism() };
};

/** An API or bundle path as a route: a subscription's id and the query dropped. */
function routeOf(method: string, url: URL): string {
  const path = url.pathname.replace(
    /^\/api\/v2\/subscriptions\/[^/]+/u,
    "/api/v2/subscriptions/:id",
  );
  return `${method} ${path}`;
}

/** Every title in the list, and when each first appeared and left. */
const renderedSchema = z.object({
  shown: z.record(z.string(), z.number()),
  gone: z.record(z.string(), z.number()),
});
type Rendered = z.infer<typeof renderedSchema>;

declare global {
  interface Window {
    readLatencyRendered?: Rendered;
  }
}

/**
 * The page's card list: one list per group heading under it while the cards are
 * grouped, as they are by Priority from the start, so the region rather than any
 * one list is what holds every card.
 */
const actionItemList = (page: Page) =>
  page.getByRole("region", { name: "Action item list" });

/** Watch the page's list from inside it, so a render is timed as it lands. */
async function observe(page: Page): Promise<void> {
  await actionItemList(page).evaluate((list: Element) => {
    const rendered: Rendered = { shown: {}, gone: {} };
    const look = () => {
      const at = Date.now();
      const titles = new Set(
        // llmlint: ignore[e2e_uses_accessible_selectors] this runs inside the page on every mutation to timestamp a render as it lands, where Playwright's role engine does not exist; the list itself was located by role above, and awaiting a locator per write from outside would time the round trip rather than the render.
        [...list.querySelectorAll("h3")].map((title) => title.textContent),
      );
      for (const title of titles) rendered.shown[title] ??= at;
      for (const title of Object.keys(rendered.shown))
        if (!titles.has(title)) rendered.gone[title] ??= at;
    };
    look();
    new MutationObserver(look).observe(list, {
      childList: true,
      subtree: true,
      characterData: true,
    });
    window.readLatencyRendered = rendered;
  });
}

async function renderedOn(page: Page): Promise<Rendered> {
  return renderedSchema.parse(
    await page.evaluate(() => window.readLatencyRendered),
  );
}

const WRITE_CYCLE = [
  "raise-question",
  "answer",
  "raise-task",
  "complete",
  "raise-dismissed",
  "dismiss",
] as const;

interface Written {
  readonly at: number;
  readonly title: string;
  readonly leaves: boolean;
  readonly kind: "raise" | "answer" | "complete" | "dismiss";
}

/**
 * The window's writes through the real CLI, one every few seconds from the same
 * clock, each stamped with when its record reached the journal.
 */
async function writeWindow(world: World, page: string): Promise<Written[]> {
  const written: Written[] = [];
  const started = Date.now();
  let last = "";
  for (let index = 0; index < workload.writes; index += 1) {
    const due = started + index * workload.write_spacing_s * 1000;
    await new Promise((wake) =>
      setTimeout(wake, Math.max(0, due - Date.now())),
    );
    const step = WRITE_CYCLE[index % WRITE_CYCLE.length] ?? "raise-task";
    const key = `${page}-${Math.floor(index / 2)}`;
    const body = "What this write asks of a person.";
    let kind: Written["kind"] = "raise";
    if (step === "raise-question")
      last = await raise(world, key, "question", WRITTEN_PRIORITY, body);
    else if (step === "raise-task" || step === "raise-dismissed")
      last = await raise(world, key, "task", WRITTEN_PRIORITY, body);
    else if (step === "answer") {
      kind = "answer";
      await humanItems(world, ["answer", last, "--text", "Yes"]);
    } else if (step === "complete") {
      kind = "complete";
      await humanItems(world, ["complete", last]);
    } else {
      kind = "dismiss";
      await humanItems(world, ["dismiss", last, "--reason", "not needed"]);
    }
    written.push({
      at: statSync(world.journal).mtimeMs,
      title: titleOf(key),
      leaves: kind !== "raise",
      kind,
    });
  }
  return written;
}

const seconds = (ms: number) => Math.round(ms) / 1000;

/** The `p`th percentile, nearest rank, or `null` for no values. */
function percentile(values: readonly number[], p: number): number | null {
  if (values.length === 0) return null;
  const sorted = [...values].sort((a, b) => a - b);
  const rank = Math.min(
    sorted.length - 1,
    Math.ceil((p / 100) * sorted.length) - 1,
  );
  return sorted[rank] ?? null;
}

/** One page's window, measured from the moment it has loaded. */
async function measurePage(
  page: Page,
  world: World,
  grown: string,
  name: "unfiltered" | "filtered",
) {
  const { origin, server } = await serveFresh(world, grown, name);
  try {
    const journal_at_start = journalSize(world);
    await page.goto(`${origin}/human-items`);
    const list = actionItemList(page);
    await expect(list.getByRole("listitem").first()).toBeVisible({
      timeout: NEVER,
    });
    const filter = name === "filtered" ? { priority: WRITTEN_PRIORITY } : {};
    if (name === "filtered") {
      const before = await list.getByRole("article").count();
      await page
        .getByRole("group", { name: "Filter action items" })
        .getByLabel("Priority", { exact: true })
        .selectOption(WRITTEN_PRIORITY);
      await expect
        .poll(() => list.getByRole("article").count(), { timeout: NEVER })
        .toBeLessThan(before);
    }
    const cdp = await page.context().newCDPSession(page);
    await cdp.send("Network.enable");
    const frames: { at: number }[] = [];
    cdp.on("Network.eventSourceMessageReceived", (event) => {
      if (event.eventName === "human-items.patch")
        frames.push({ at: Date.now() });
    });
    await observe(page);
    const requests: string[] = [];
    let connections = 0;
    const heard = (request: { method(): string; url(): string }) => {
      const route = routeOf(request.method(), new URL(request.url()));
      requests.push(route);
      if (route === "GET /api/v2/events") connections += 1;
    };
    page.on("request", heard);
    const start = hostLoad();
    const opened = Date.now();
    const written = await writeWindow(world, name);
    const showsEverything = (rendered: Rendered) =>
      written.every(({ title, leaves }) =>
        leaves ? rendered.gone[title] : rendered.shown[title],
      );
    await expect
      .poll(async () => showsEverything(await renderedOn(page)), {
        timeout: NEVER,
      })
      .toBe(true);
    const window_s = (Date.now() - opened) / 1000;
    page.off("request", heard);
    const rendered = await renderedOn(page);
    const lags = written.flatMap(({ at, title, leaves }) => {
      const landed = leaves ? rendered.gone[title] : rendered.shown[title];
      return landed === undefined ? [] : [seconds(landed - at)];
    });
    // For each write, how long until the first frame arrived after its commit.
    const arrivals = written.flatMap(({ at }) => {
      const first = frames.find((frame) => frame.at >= at);
      return first === undefined ? [] : [seconds(first.at - at)];
    });
    const count = (kind: Written["kind"]) =>
      written.filter((write) => write.kind === kind).length;
    return {
      filter,
      window_s,
      writes_by_kind: {
        raise: count("raise"),
        answer: count("answer"),
        complete: count("complete"),
        dismiss: count("dismiss"),
      },
      journal_at_start,
      requests: requests.length,
      requests_per_min: (requests.length / window_s) * 60,
      requests_by_route: Object.fromEntries(
        [...new Set(requests)].map((route) => [
          route,
          requests.filter((held) => held === route).length,
        ]),
      ),
      connections_opened: connections,
      lag: {
        writes: written.length,
        shown: lags.length,
        never_shown: written.length - lags.length,
        p50_s: percentile(lags, 50),
        p95_s: percentile(lags, 95),
        max_s: lags.length === 0 ? null : Math.max(...lags),
        frame_arrival: {
          p50_s: percentile(arrivals, 50),
          p95_s: percentile(arrivals, 95),
          max_s: arrivals.length === 0 ? null : Math.max(...arrivals),
        },
      },
      host_load: { start, end: hostLoad() },
    };
  } finally {
    await stopServing(server);
  }
}

/** The large run's world: its corpus, the sibling-written checkpoint, the stand-in. */
interface LargeWorld {
  readonly workspace: string;
  readonly runsRoot: string;
  readonly env: NodeJS.ProcessEnv;
  readonly run: string;
  readonly busiestNode: string;
  readonly smallRun: string;
  /** The settled run whose drivers relayed records at no node, or "" on a host. */
  readonly relayedRun: string;
  readonly facts: z.infer<typeof largeFactsSchema> | undefined;
  readonly standInLog: string;
  readonly writer: ChildProcess | undefined;
}

/** One refusal the large world wrote: its record, and the file it kept. */
const refusalFactSchema = z.object({
  record: z.string().min(1),
  kept: z.string().min(1),
  lines: z.number().int().positive(),
});

const largeFactsSchema = z.object({
  openLiveRun: z.string(),
  otherLiveRuns: z.array(z.string()),
  smallRun: z.string(),
  large: z.object({
    busiestNode: z.string(),
    offGraphNode: z.string(),
    gatedNode: z.string(),
    heldNode: z.string(),
    failedNode: z.string(),
    crossRunConsumer: z.string(),
    historyStore: z.string(),
    sessions: z.number().int(),
    refusals: z.object({
      records: z.number().int().positive(),
      oldest: refusalFactSchema,
      newest: refusalFactSchema,
    }),
    openedChange: z.object({
      record: z.string().min(1),
      id: z.string().min(1),
      history: z.string().min(1),
    }),
  }),
  relayed: z.object({ run: z.string() }),
});

const hostEnv = (workspace: string, runsRoot: string): NodeJS.ProcessEnv => {
  const env: NodeJS.ProcessEnv = {
    ...process.env,
    XDG_CONFIG_HOME: join(workspace, "config"),
    XDG_STATE_HOME: join(workspace, "state"),
    XDG_CACHE_HOME: join(workspace, "cache"),
    ONEVCS_HOME: join(workspace, "onevcs-home"),
    ONEPIPELINE_PROJECT_DIR: join(workspace, "overrides"),
    ONEPIPELINE_RUNS_DIR: runsRoot,
  };
  for (const name of [
    "ONEPIPELINE_LAUNCHER_SESSION",
    "ONEPIPELINE_WAKE_BUDGET",
    "ONEPIPELINE_UI_LIVE_TRACE",
  ])
    delete env[name];
  return env;
};

/**
 * A `claude` on PATH that takes 20 s and records each start: a status read that
 * asked the host for its provider report would wait on it and leave a line.
 */
// llmlint: ignore[e2e_not_mocked] the task's status budget is stated over exactly this: a `claude` on PATH that takes 20 s and records each start, so a status read that started the provider sweep would wait on it and leave a line; the server, its status route and the checkpoint it reads are real.
function writeStandIn(dir: string): string {
  mkdirSync(dir, { recursive: true });
  const log = join(dir, "claude-starts.log");
  const stand = join(dir, "claude");
  writeFileSync(
    stand,
    `#!/bin/sh\necho "$(date +%s)" >> "${log}"\nsleep 20\n`,
    { mode: 0o755 },
  );
  return log;
}

/** What the driver figures read of each journal record. */
const journalRecordSchema = z.looseObject({
  ts: z.string(),
  stream: z.string(),
  source: z.string().optional(),
  kind: z.string(),
  labels: z
    .looseObject({
      node: z.string().optional(),
      member: z.string().optional(),
      session: z.unknown().optional(),
    })
    .optional(),
  payload: z
    .looseObject({
      kind: z.unknown().optional(),
      transcript: z
        .looseObject({ history_id: z.string().optional() })
        .optional(),
    })
    .optional(),
});

type JournalRecord = z.infer<typeof journalRecordSchema>;

const journalOf = (world: LargeWorld, run: string) =>
  readFileSync(join(world.runsRoot, run, "events.jsonl"), "utf8")
    .split("\n")
    .filter((line) => line.trim() !== "")
    .map((line) => journalRecordSchema.parse(JSON.parse(line)));

/**
 * How many records a search of a run's run-level records passes to find the session
 * of each relayed one that names none: the first record of its stream, and of its
 * member where it has one, that names a session, or every record where none does.
 * What made the relayed run's Overall slow, as a figure of the corpus alone.
 */
function sessionSearchRecords(records: readonly JournalRecord[]): number {
  const runLevel = records.filter(
    (record) => record.labels?.node === undefined,
  );
  const firstNamed = new Map<string, number>();
  runLevel.forEach((record, at) => {
    if (typeof record.labels?.session !== "string") return;
    for (const member of [record.labels.member, undefined]) {
      const key = `${record.stream}\0${member ?? ""}`;
      if (!firstNamed.has(key)) firstNamed.set(key, at);
    }
  });
  let passed = 0;
  for (const record of runLevel) {
    if (
      record.source !== "agentgraph" ||
      typeof record.labels?.session === "string"
    )
      continue;
    const at = firstNamed.get(
      `${record.stream}\0${record.labels?.member ?? ""}`,
    );
    passed += at === undefined ? runLevel.length : at + 1;
  }
  return passed;
}

/** What the change the diff budget opens weighs, off the history file holding it. */
function openedChangeDrivers(world: LargeWorld): Record<string, number> {
  const change = world.facts?.large.openedChange;
  if (change === undefined) return {};
  const index = Number(change.id.slice(change.id.lastIndexOf(".") + 1));
  const held = z
    .object({
      event: z.object({
        input: z.object({ files_total: z.number() }),
        output: z.string(),
      }),
    })
    .parse(
      JSON.parse(readFileSync(change.history, "utf8").split("\n")[index] ?? ""),
    );
  return {
    opened_patch_bytes: Buffer.byteLength(held.event.output),
    opened_patch_lines: held.event.output.trimEnd().split("\n").length,
    opened_patch_files: held.event.input.files_total,
    opened_history_bytes: statSync(change.history).size,
  };
}

/** The driver figures read off the corpus itself, never off the corpus's word. */
function readCorpusDrivers(
  world: LargeWorld,
  complete: {
    graph: unknown;
    spans: readonly Record<string, unknown>[];
    firstAnswerBytes: number;
  },
) {
  const journal = readFileSync(
    join(world.runsRoot, world.run, "events.jsonl"),
    "utf8",
  )
    .split("\n")
    .filter((line) => line.trim() !== "");
  const records = journal.map((line) =>
    journalRecordSchema.parse(JSON.parse(line)),
  );
  const relayed = journalOf(world, world.relayedRun);
  const facts = world.facts;
  const nodeOf = (record: { labels?: { node?: string } }) =>
    record.labels?.node;
  const dropped = new Set(
    records
      .filter((record) =>
        ["member-heartbeat", "turn-activity"].includes(record.kind),
      )
      .map((record) => record.ts),
  );
  const ordinary = complete.spans.filter((span) => !span.harness_scope);
  const graph = z
    .object({
      node_gated_by: z.record(z.string(), z.array(z.string())).default({}),
      node_results: z
        .record(
          z.string(),
          z.looseObject({ awaiting: z.array(z.unknown()).optional() }),
        )
        .default({}),
      plan: z
        .looseObject({
          tasks: z.array(
            z.looseObject({
              id: z.string(),
              deps: z.array(z.string()).default([]),
            }),
          ),
        })
        .optional(),
    })
    .parse(complete.graph);
  // A consumer whose dependency names a run that is in this root, as `run:<id>#<node>`.
  const crossRunConsumers = (graph.plan?.tasks ?? []).filter((task) =>
    task.deps.some((dep) => {
      const named = /^run:([^#]+)#/u.exec(dep)?.[1];
      return named !== undefined && existsSync(join(world.runsRoot, named));
    }),
  );
  // The stand-in counts only where an executable `claude` is on the path it records.
  const standIn = join(dirname(world.standInLog), "claude");
  return {
    records: records.length,
    journal_bytes: Buffer.byteLength(journal.join("\n")) + journal.length,
    streams: new Set(records.map((record) => record.stream)).size,
    checkpoint_bytes: statSync(
      join(world.runsRoot, world.run, "checkpoint.json"),
    ).size,
    ordinary_spans: ordinary.length,
    harness_spans: complete.spans.length - ordinary.length,
    busiest_node_records: records.filter(
      (record) => nodeOf(record) === world.busiestNode,
    ).length,
    off_graph_node_records: records.filter(
      (record) => nodeOf(record) === facts?.large.offGraphNode,
    ).length,
    file_change_records: records.filter(
      (record) => record.payload?.kind === "files_changed",
    ).length,
    ...openedChangeDrivers(world),
    run_directories: readdirSync(world.runsRoot).length,
    other_live_runs: facts?.otherLiveRuns.length ?? 0,
    overall_first_answer_bytes: complete.firstAnswerBytes,
    // A UUID v7 reference, as the session store's history id spells one.
    session_references: records.filter((record) =>
      /^[0-9a-f]{8}-[0-9a-f]{4}-7[0-9a-f]{3}-8[0-9a-f]{3}-[0-9a-f]{12}$/u.test(
        record.payload?.transcript?.history_id ?? "",
      ),
    ).length,
    spans_resting_on_dropped_records: ordinary.filter(
      (span) =>
        dropped.has(span.started_at as string) ||
        dropped.has(span.ended_at as string),
    ).length,
    reasons: Object.keys(graph.node_gated_by).length,
    awaits: Object.values(graph.node_results).filter(
      (result) => (result.awaiting ?? []).length > 0,
    ).length,
    cross_run_settled_consumers: crossRunConsumers.length,
    stand_in_provider:
      existsSync(standIn) && (statSync(standIn).mode & 0o111) !== 0 ? 1 : 0,
    relayed_records: relayed.length,
    relayed_journal_bytes: statSync(
      join(world.runsRoot, world.relayedRun, "events.jsonl"),
    ).size,
    relayed_run_level_records: relayed.filter(
      (record) => record.labels?.node === undefined,
    ).length,
    relayed_session_search_records: sessionSearchRecords(relayed),
  };
}

function buildLargeWorld(): LargeWorld {
  if (HOST_RUNS_ROOT !== undefined) {
    const workspace = mkdtempSync(join(tmpdir(), "dag-ui-read-latency-host-"));
    if (HOST_RUN === undefined)
      throw new Error("--runs-root needs --run to name the opened run");
    return {
      workspace,
      runsRoot: HOST_RUNS_ROOT,
      env: hostEnv(workspace, HOST_RUNS_ROOT),
      run: HOST_RUN,
      busiestNode: HOST_NODE ?? "",
      smallRun: "",
      relayedRun: "",
      facts: undefined,
      standInLog: join(workspace, "no-stand-in"),
      writer: undefined,
    };
  }
  const workspace = mkdtempSync(join(tmpdir(), "dag-ui-read-latency-large-"));
  const runsRoot = join(workspace, "runs");
  const facts = largeFactsSchema.parse(
    JSON.parse(
      execFileSync(process.execPath, [CORPUS, runsRoot, LARGE_WORKLOAD], {
        encoding: "utf8",
        maxBuffer: 1 << 24,
      }),
    ),
  );
  const providerBin = join(workspace, "provider-bin");
  const standInLog = writeStandIn(providerBin);
  const env = hostEnv(workspace, runsRoot);
  env.PATH = `${providerBin}:${process.env.PATH ?? ""}`;
  // The engine writes its own fold into `checkpoint.json` on a read: the checkpoint
  // every reader then opens is the real one, of the real size.
  execFileSync(ENGINE, ["status", facts.openLiveRun], { env, stdio: "ignore" });
  const log = join(workspace, "appended.jsonl");
  writeFileSync(log, "");
  const runs = facts.otherLiveRuns.map((liveRun) => ({
    run: liveRun,
    node: "work",
  }));
  const writer = spawn(
    process.execPath,
    [
      join(import.meta.dirname, "../load/writer.mjs"),
      JSON.stringify({
        root: runsRoot,
        log,
        durationMs: 3_600_000,
        rate: largeWorkload.records_per_minute_per_live_run,
        runs,
        burst: 0,
        burstRun: runs[0]?.run,
        burstAt: 0,
        openRun: facts.otherLiveRuns[0],
      }),
    ],
    { stdio: "ignore" },
  );
  return {
    workspace,
    runsRoot,
    env,
    run: facts.openLiveRun,
    busiestNode: facts.large.busiestNode,
    smallRun: facts.smallRun,
    relayedRun: facts.relayed.run,
    facts,
    standInLog,
    writer,
  };
}

/** One fresh release server over `world`, on `port`, that has answered one sidebar read. */
async function serveLarge(
  world: LargeWorld,
  port: number,
  trace?: string,
  traced = "ONEPIPELINE_UI_LIVE_TRACE",
) {
  const server: ChildProcess = spawn(
    releaseBinary(),
    [
      "serve",
      "--runs-root",
      world.runsRoot,
      "--bind",
      `127.0.0.1:${port}`,
      "--session",
      OWNER,
      "--ui",
    ],
    {
      stdio: "ignore",
      env: trace === undefined ? world.env : { ...world.env, [traced]: trace },
      cwd: world.workspace,
    },
  );
  const origin = `http://127.0.0.1:${port}`;
  const deadline = Date.now() + NEVER;
  for (;;) {
    const up = await fetch(`${origin}/healthz`).then(
      (response) => response.ok,
      () => false,
    );
    if (up) break;
    if (server.exitCode !== null || Date.now() > deadline)
      throw new Error("the large run's server never answered");
    await new Promise((wake) => setTimeout(wake, 100));
  }
  // The budget's "fresh server that has answered one sidebar read".
  await fetch(`${origin}/api/v2/runs`);
  return { origin, server };
}

/** The first answer, pared to what a mark and the complete comparison read. */
interface Answer {
  readonly initial: { readonly snapshot: { readonly visible: Visible } };
}

type Json = Record<string, unknown>;
interface Complete {
  readonly detail: Json;
  readonly timeline: { readonly spans: readonly Json[] };
  readonly nodeTimeline: { readonly spans: readonly Json[] };
}

const urlOf = (
  run: string,
  view: (typeof FIRST_VIEWS)[number],
  node: string,
) =>
  view === "node"
    ? `/?run=${encodeURIComponent(run)}&view=graph&node=${encodeURIComponent(node)}`
    : `/?run=${encodeURIComponent(run)}&view=${view}`;

/** The first answer's POST as `SCREEN_OBSERVER` timed it, set with the answer. */
const postTimingSchema = z.object({
  at: z.number().nonnegative(),
  done: z.number().nonnegative(),
});

async function firstViewReading(
  browser: Browser,
  world: LargeWorld,
  port: number,
  view: (typeof FIRST_VIEWS)[number],
  complete: Complete,
  cachedContext?: BrowserContext,
  run = world.run,
  /** Run on the page before it navigates, so it sees every frame the page does. */
  beforeOpening?: (page: Page, context: BrowserContext) => Promise<void>,
): Promise<{
  reading: Reading;
  state: ScreenState | undefined;
  context: BrowserContext;
  page: Page;
  server: ChildProcess;
}> {
  // The server's own split of the `POST`, off a trace of its own.
  const trace = join(
    world.workspace,
    `first-view-${view}-${Date.now()}-${process.hrtime.bigint()}.jsonl`,
  );
  const { origin, server } = await serveLarge(world, port, trace);
  const context =
    cachedContext ??
    (await browser.newContext({ viewport: { width: 1440, height: 900 } }));
  const page = await context.newPage();
  await page.addInitScript(SCREEN_OBSERVER);
  if (beforeOpening !== undefined) await beforeOpening(page, context);
  // The POST's start and end as the page's fetch saw them (`SCREEN_OBSERVER`), on
  // the clock its marks are taken on: milliseconds from navigation start.
  let posted: { at: number; done: number; body: string } | undefined;
  await page.goto(`${origin}${urlOf(run, view, world.busiestNode)}`, {
    waitUntil: "commit",
  });
  const deadline = Date.now() + NEVER;
  let mark: ScreenState | undefined;
  let answer: Answer | undefined;
  while (Date.now() < deadline) {
    if (answer === undefined) {
      const text = await page.evaluate("window.__firstAnswer");
      if (typeof text === "string") {
        posted = {
          ...postTimingSchema.parse(await page.evaluate("window.__firstPost")),
          body: text,
        };
        answer = {
          initial: { snapshot: { visible: visibleOf(JSON.parse(text)) } },
        };
      }
    }
    if (answer !== undefined) {
      const { visible } = answer.initial.snapshot;
      const states = z
        .array(screenStateSchema)
        .parse(await page.evaluate("window.__firstScreen ?? []"));
      mark = states.find(
        (state) =>
          checkScreen(view, visible, state, world.busiestNode).length === 0,
      );
      if (mark !== undefined) break;
    }
    await page.waitForTimeout(50);
  }
  if (mark === undefined) {
    // Said as the reading gives up rather than at the end: a measurement whose
    // every reading fails can outlast its caller's deadline, which keeps only
    // what was already written.
    const states = z
      .array(screenStateSchema)
      .parse(await page.evaluate("window.__firstScreen ?? []"));
    const last = states.findLast((state) => state.first) ?? states.at(-1);
    const unmet =
      answer === undefined
        ? ["no first answer arrived"]
        : last === undefined
          ? ["no screen was drawn"]
          : checkScreen(
              view,
              answer.initial.snapshot.visible,
              last,
              world.busiestNode,
            );
    console.error(
      `read-latency: the ${view} view of ${run} reached no first-useful-screen mark in ${NEVER / 1000} s; its last ${last?.first === true ? "first-screen " : ""}state of ${states.length}: ${unmet.slice(0, 12).join("; ")}`,
    );
  }
  const posted2 = posted;
  const body = posted2?.body ?? "";
  const load = hostLoad();
  const reading: Reading = {
    seconds: mark === undefined ? null : mark.at / 1000,
    navigation_to_post_s: posted2 === undefined ? null : posted2.at / 1000,
    post_s: posted2 === undefined ? null : (posted2.done - posted2.at) / 1000,
    answer_to_mark_s:
      mark === undefined || posted2 === undefined
        ? null
        : (mark.at - posted2.done) / 1000,
    server: serverSplitOf(trace),
    first_answer_bytes: Buffer.byteLength(body),
    first_answer_gzipped: gzipSync(body).length,
    checked: {
      screen_against_answer: mark !== undefined && answer !== undefined,
      answer_against_complete:
        answer !== undefined &&
        checkAnswer(
          answer.initial.snapshot.visible,
          view === "node"
            ? { detail: complete.detail, timeline: complete.nodeTimeline }
            : { detail: complete.detail, timeline: complete.timeline },
          view === "overall" ? "run" : view === "node" ? "node" : undefined,
        ).length === 0,
    },
    host_load: load,
  };
  return { reading, state: mark, context, page, server };
}

/** The first `subscribe` line a server's trace holds: its first answer's split. */
const subscribeTraceSchema = z.object({
  subscribe: z.unknown(),
  heads_ms: z.number().nullable(),
  fetch_ms: z.number().nullable(),
  fetched: z.number().int().nullable(),
  records: z.number().int().nullable(),
  index_ms: z.number().nullable(),
  detail_ms: z.number().nullable(),
  timeline_ms: z.number().nullable(),
  answer_ms: z.number(),
  serialize_ms: z.number(),
  bytes: z.number().int(),
});

function serverSplitOf(trace: string): ServerSplit {
  const line = readFileSync(trace, "utf8")
    .split("\n")
    .filter((text) => text.includes('"subscribe"'))
    .map((text) => subscribeTraceSchema.parse(JSON.parse(text)))[0];
  if (line === undefined)
    throw new Error(`the server traced no first answer to ${trace}`);
  const s = (ms: number | null) => (ms === null ? null : ms / 1000);
  return {
    heads_s: s(line.heads_ms),
    fetch_s: s(line.fetch_ms),
    fetched_records: line.fetched,
    records: line.records,
    index_s: s(line.index_ms),
    detail_s: s(line.detail_ms),
    timeline_s: s(line.timeline_ms),
    answer_s: line.answer_ms / 1000,
    serialize_s: line.serialize_ms / 1000,
    bytes: line.bytes,
  };
}

const median = (values: number[]): number => {
  const sorted = [...values].sort((a, b) => a - b);
  return sorted[Math.floor(sorted.length / 2)] ?? 0;
};

/** The server's peak resident set, from the kernel's own accounting. */
function peakRssMb(pid: number): number {
  const status = readFileSync(`/proc/${pid}/status`, "utf8");
  const match = /VmHWM:\s+(\d+) kB/u.exec(status);
  return match === null ? 0 : Number(match[1]) / 1024;
}

const completeSchema = z.looseObject({
  run: z.looseObject({ state: z.string() }),
  graph: z.looseObject({ node_status: z.record(z.string(), z.string()) }),
});
const timelineSchema = z.looseObject({
  spans: z.array(z.record(z.string(), z.unknown())),
});

/**
 * `run`'s complete documents, read once by their own server before any timing; a
 * node's timeline is read where `node` names one.
 */
async function readComplete(
  world: LargeWorld,
  port: number,
  run = world.run,
  node = world.busiestNode,
) {
  const { origin, server } = await serveLarge(world, port);
  try {
    const root = `${origin}/api/v2/runs/${encodeURIComponent(run)}`;
    const read = async (path: string): Promise<unknown> =>
      (await fetch(`${root}${path}`)).json();
    // Each document is its own whole read, and nothing here is timed, so the
    // three are taken together: 59 s one after another and 32 s at once here.
    const [detail, timeline, nodeTimeline] = await Promise.all([
      read("").then((body) => {
        // The contract's own schema holds every member the comparisons read.
        liveRunDetailSchema.parse(body);
        return completeSchema.parse(body);
      }),
      read("/timeline?scope=run").then((body) => {
        runTimelineSchema.parse(body);
        return timelineSchema.parse(body);
      }),
      node === ""
        ? Promise.resolve({ spans: [] })
        : read(`/timeline?scope=node&node=${encodeURIComponent(node)}`).then(
            (body) => {
              runTimelineSchema.parse(body);
              return timelineSchema.parse(body);
            },
          ),
    ]);
    return { detail, timeline, nodeTimeline, spans: timeline.spans };
  } finally {
    await stopServing(server);
  }
}

async function restArrived(
  world: LargeWorld,
  port: number,
  browser: Browser,
  complete: Complete,
) {
  const measure = async (
    view: (typeof FIRST_VIEWS)[number],
    pages?: HistoryPages,
  ) => {
    // Listening from before the page navigates: the rest of a small run is
    // published within moments of its first answer, so a listener attached once
    // the first screen was found missed it whenever the runner was slow to look
    // (`rest-arrived.spec.ts` holds that).
    let heard: RestListener | undefined;
    const listen = async (page: Page, context: BrowserContext) => {
      heard = await listenForRest(page, context);
    };
    const opened = await firstViewReading(
      browser,
      world,
      port,
      view,
      complete,
      undefined,
      world.run,
      listen,
    );
    // The mark is taken; the observer that found it, which reads the whole screen
    // on every change, is stopped so it does not slow the page it times.
    await opened.page.evaluate("window.__firstScreenStop?.()");
    // The history page before the rest is published is read on this opening,
    // which a fourth whole read of the run would otherwise be spent on.
    if (pages !== undefined) await pages.before(opened.page);
    if (heard === undefined) throw new Error(`${view} opened with no listener`);
    const listener = heard;
    const at = await restArrivedAt(opened.page, view, listener);
    const seconds =
      opened.state === undefined || at === null
        ? null
        : (at - opened.state.at) / 1000;
    if (pages !== undefined && at !== null) await pages.after(opened.page);
    const peak = peakRssMb(opened.server.pid ?? 0);
    await opened.context.close();
    await stopServing(opened.server);
    return { seconds, framesBytes: listener.framesBytes(), peak };
  };
  const overall = await measure("overall");
  if (overall.seconds === null)
    throw new Error("Overall's loading values never arrived");
  const graph = await measure("graph");
  const pages = historyPages(world, port, complete);
  const node = await measure("node", pages);
  return {
    rest: {
      overall_s: overall.seconds,
      graph_s: graph.seconds,
      node_s: node.seconds,
      patch_frame_bytes: overall.framesBytes,
      server_peak_rss_mb: Math.max(overall.peak, graph.peak, node.peak),
      complete: true as const,
    },
    history: pages.result(),
  };
}

interface HistoryPages {
  /** Reads a page while the rest is still loading on `page`. */
  readonly before: (page: Page) => Promise<void>;
  /** Reads one once the rest has arrived on `page`. */
  readonly after: (page: Page) => Promise<void>;
  readonly result: () => {
    /** `null` only on a host's run whose rest arrived before a page was asked for. */
    node_before_rest_s: number | null;
    node_after_rest_s: number;
    overall_span_page_s: number | null;
    slowest_s: number;
    rows_read_after: number;
  };
}

/**
 * A page of the busiest node's history from the paged route, as the client
 * requests it — `GET .../timeline/events?scope=node&node=<busiest>&limit=100` —
 * from the server the rest-arrived reading holds: one page while the rest is still
 * loading and one after, then Overall's span page. The view itself now reads the
 * node whole through its stream, which `dag-ui-node-timeline-complete-seconds`
 * times; the paged route stays for other readers, and this is its page (manager
 * ruling `a11`). A corpus whose rest arrived first is refused; a host's run may be
 * small enough that its rest does, and has no page before it.
 */
function historyPages(
  world: LargeWorld,
  port: number,
  complete: Complete,
): HistoryPages {
  const generated = world.facts !== undefined;
  const root = `http://127.0.0.1:${port}/api/v2/runs/${encodeURIComponent(world.run)}`;
  let before: number | null | undefined;
  let after: number | undefined;
  let rowsAfter = 0;
  let overallSpan: number | null = null;
  const pageRead = async () => {
    const asked = Date.now();
    const answer = await fetch(
      `${root}/timeline/events?scope=node&node=${encodeURIComponent(world.busiestNode)}&limit=100`,
    );
    const body = await answer.text();
    const seconds = (Date.now() - asked) / 1000;
    expect(answer.ok, `the busiest node's page: ${body}`).toBe(true);
    const rows = z
      .object({ rows: z.array(z.unknown()) })
      .parse(JSON.parse(body)).rows.length;
    return { seconds, rows };
  };
  return {
    async before(page) {
      // The "before" reading is only that while the rest is still loading.
      if ((await page.getByText(HISTORY_LOADING).count()) === 0) {
        if (generated)
          throw new Error(
            "the rest of the run arrived before the first page was asked for",
          );
        before = null;
        return;
      }
      before = (await pageRead()).seconds;
    },
    async after(page) {
      await expect(page.getByText(HISTORY_LOADING)).toHaveCount(0, {
        timeout: 600_000,
      });
      const read = await pageRead();
      after = read.seconds;
      rowsAfter = read.rows;
      // Overall's span page, as the client's own request reads it.
      const dispatch = complete.timeline.spans.find(
        (span) => span.kind === "node",
      );
      if (dispatch !== undefined) {
        const asked = Date.now();
        const answer = await fetch(
          `${root}/timeline/events?scope=run&node=${encodeURIComponent(String(dispatch.node_id))}&span=${encodeURIComponent(String(dispatch.id))}&limit=100`,
        );
        await answer.text();
        overallSpan = (Date.now() - asked) / 1000;
      }
    },
    result() {
      if (before === undefined || after === undefined)
        throw new Error("the busiest node's history pages were never read");
      return {
        node_before_rest_s: before,
        node_after_rest_s: after,
        overall_span_page_s: overallSpan,
        slowest_s: Math.max(before ?? after, after),
        rows_read_after: rowsAfter,
      };
    },
  };
}

/**
 * What a page installs before it loads to time the busiest node's complete load:
 * the view's probe (`NodeTimelineView.tsx`'s `useNodeLoadProbe`), told after each
 * commit which records the chart's data and the event list hold, and a watch on
 * the node panel. The complete mark is the first moment the panel says nothing is
 * loading — the chart no longer busy, and no Still loading, Partial — loading or
 * Load earlier rows in it — and both hold every record `expected` names. The node
 * read's start line is read off a copy of its body, for the server's split.
 */
function nodeLoadObserver(expected: readonly string[]) {
  const want = new Set(expected);
  const marks = {
    first_render: null as number | null,
    partial: null as number | null,
    complete: null as number | null,
    held: { chart: 0, list: 0 },
    split: null as unknown,
  };
  let held: { chart: readonly string[]; list: readonly string[] } = {
    chart: [],
    list: [],
  };
  const counted = (ids: readonly string[]) => {
    const has = new Set(ids);
    let found = 0;
    for (const id of want) if (has.has(id)) found += 1;
    return found;
  };
  const look = () => {
    if (marks.complete !== null) return;
    const now = performance.now();
    const chart = document.querySelector('section[aria-label="Node timeline"]');
    const list = document.querySelector(
      'section[aria-label="Node transcript"]',
    );
    if (
      marks.first_render === null &&
      (list?.querySelector("article") ?? null) !== null
    )
      marks.first_render = now;
    // Read narrowly while the node loads: this runs on every change the page makes,
    // and reading the whole panel's text each time would slow the load it times.
    if (
      marks.partial === null &&
      (chart?.querySelector('[role="status"]')?.textContent ?? "").includes(
        "Partial — loading",
      )
    )
      marks.partial = now;
    if (chart?.getAttribute("aria-busy") !== "false") return;
    const said = chart.textContent ?? "";
    if (
      said.includes("Still loading") ||
      said.includes("Partial — loading") ||
      (list?.textContent ?? "").includes("Load earlier rows")
    )
      return;
    const inChart = counted(held.chart);
    const inList = counted(held.list);
    if (inChart < want.size || inList < want.size) return;
    marks.complete = now;
    marks.held = { chart: inChart, list: inList };
  };
  Object.assign(window, {
    __nodeLoad: marks,
    __nodeLoadProbe: (now: typeof held) => {
      held = now;
      look();
    },
  });
  const fetched = window.fetch.bind(window);
  window.fetch = async (input, init) => {
    const response = await fetched(input, init);
    const url =
      typeof input === "string"
        ? input
        : input instanceof URL
          ? input.href
          : input.url;
    if (url.includes("/timeline/node-stream") && response.body !== null) {
      const reader = response
        .clone()
        .body?.pipeThrough(new TextDecoderStream())
        .getReader();
      void (async () => {
        let text = "";
        for (;;) {
          const read = await reader?.read();
          if (read === undefined || read.done) return;
          text += read.value;
          const end = text.indexOf("\n");
          if (end >= 0) {
            marks.split = JSON.parse(text.slice(0, end)).split;
            await reader?.cancel();
            return;
          }
        }
      })();
    }
    return response;
  };
  const start = () => {
    new MutationObserver(look).observe(document.documentElement, {
      childList: true,
      subtree: true,
      attributes: true,
      characterData: true,
    });
    setInterval(look, 50);
  };
  if (document.documentElement === null)
    document.addEventListener("DOMContentLoaded", start);
  else start();
}

const nodeLoadSchema = z.object({
  first_render: z.number().nullable(),
  partial: z.number().nullable(),
  complete: z.number().nullable(),
  held: z.object({ chart: z.number(), list: z.number() }),
  split: z
    .object({ heads_s: z.number(), fetch_s: z.number(), build_s: z.number() })
    .nullable(),
});

const resourceSchema = z.array(
  z.object({
    transfer: z.number(),
    decoded: z.number(),
    ttfb_ms: z.number(),
  }),
);

/**
 * The busiest node's Timeline opened three times, each on a fresh server with the
 * bundle in the HTTP cache, and read until its chart and event list each hold every
 * record of the node's complete timeline document with no loading, partial or Load
 * earlier mark in the node panel: `dag-ui-node-timeline-complete-seconds`.
 */
async function nodeTimelineComplete(
  browser: Browser,
  world: LargeWorld,
  port: number,
  complete: Complete,
): Promise<LargeRun["node_timeline_complete"]> {
  const expected = [
    ...new Set(
      complete.nodeTimeline.spans.flatMap((span) =>
        z
          .array(z.object({ id: z.string(), record_id: z.string().optional() }))
          .parse(span.events)
          .map((event) => event.record_id ?? event.id),
      ),
    ),
  ];
  const context = await browser.newContext({
    viewport: { width: 1440, height: 900 },
  });
  try {
    const open = async () => {
      const { origin, server } = await serveLarge(world, port);
      const page = await context.newPage();
      await page.addInitScript(nodeLoadObserver, expected);
      await page.goto(
        `${origin}${urlOf(world.run, "node", world.busiestNode)}`,
        {
          waitUntil: "commit",
        },
      );
      return { page, server };
    };
    // A primer that leaves the bundle in this context's HTTP cache. It is closed only
    // once loaded: a page closed as its navigation commits has not fetched the bundle
    // yet, and Chromium can leave that `close()` unanswered for good, which with no
    // timeout on this project held a host measurement until its caller killed it.
    const primer = await open();
    await primer.page.waitForLoadState("load");
    await primer.page.close();
    await stopServing(primer.server);
    const readings: LargeRun["node_timeline_complete"]["readings"] = [];
    for (let index = 0; index < 3; index += 1) {
      const { page, server } = await open();
      await expect
        .poll(() => page.evaluate("window.__nodeLoad?.complete ?? null"), {
          timeout: NEVER,
          message: "the busiest node's timeline never held every record",
        })
        .not.toBeNull();
      const marks = nodeLoadSchema.parse(
        await page.evaluate("window.__nodeLoad"),
      );
      const resources = resourceSchema.parse(
        await page.evaluate(`performance
          .getEntriesByType("resource")
          .filter((entry) => entry.name.includes("/timeline/node-stream"))
          .map((entry) => ({
            transfer: entry.transferSize,
            decoded: entry.decodedBodySize,
            ttfb_ms: entry.responseStart - entry.requestStart,
          }))`),
      );
      const toSeconds = (ms: number | null) =>
        ms === null ? null : seconds(ms);
      readings.push({
        seconds: toSeconds(marks.complete),
        first_render_s: toSeconds(marks.first_render),
        partial_s: toSeconds(marks.partial),
        requests: resources.length,
        bytes_decoded: resources.reduce((sum, each) => sum + each.decoded, 0),
        bytes_on_wire: resources.reduce((sum, each) => sum + each.transfer, 0),
        server: {
          ttfb_s: toSeconds(resources[0]?.ttfb_ms ?? null),
          heads_s: marks.split?.heads_s ?? null,
          fetch_s: marks.split?.fetch_s ?? null,
          build_s: marks.split?.build_s ?? null,
        },
        held: { expected: expected.length, ...marks.held },
        host_load: hostLoad(),
      });
      await page.close();
      await stopServing(server);
    }
    const taken = readings.flatMap((reading) =>
      reading.seconds === null ? [] : [reading.seconds],
    );
    return { readings, median_s: median(taken) };
  } finally {
    await context.close();
  }
}

async function statusRead(world: LargeWorld, port: number) {
  const { origin, server } = await serveLarge(world, port);
  try {
    const timed = async (run: string) => {
      const started = Date.now();
      const response = await fetch(
        `${origin}/api/v2/runs/${encodeURIComponent(run)}/status`,
      );
      await response.text();
      expect(response.ok, `status of ${run}`).toBe(true);
      return (Date.now() - started) / 1000;
    };
    // A host's root names no small run of its own, so only its run is read.
    const small = world.smallRun === "" ? null : await timed(world.smallRun);
    const large = await timed(world.run);
    const starts = existsSync(world.standInLog)
      ? readFileSync(world.standInLog, "utf8").split("\n").filter(Boolean)
          .length
      : 0;
    return {
      small_s: small,
      large_s: large,
      slowest_s: Math.max(small ?? large, large),
      checkpoint_bytes: statSync(
        join(world.runsRoot, world.run, "checkpoint.json"),
      ).size,
      stand_in_starts: starts,
    };
  } finally {
    await stopServing(server);
  }
}

/**
 * How long a person waits for a refused edit's complete text: for the run's
 * newest and oldest refusal, three times each on a fresh page, from the real press
 * of its row in Overall's event list until the detail shows every line of the
 * text the engine kept — read through the release server's artifact route — with
 * that request's response time and bytes and the time from its response to the
 * text rendered, all on the page's own clock.
 */
async function refusalDetail(
  world: LargeWorld,
  port: number,
  browser: Browser,
  refusals: z.infer<typeof largeFactsSchema>["large"]["refusals"],
): Promise<LargeRun["refusal_detail"]> {
  const { origin, server } = await serveLarge(world, port);
  const context = await browser.newContext();
  try {
    const read = async (refusal: z.infer<typeof refusalFactSchema>) => {
      const expected: string = JSON.parse(readFileSync(refusal.kept, "utf8"));
      const readings: LargeRun["refusal_detail"]["newest"]["readings"][number][] =
        [];
      for (let reading = 0; reading < 3; reading += 1) {
        const page = await context.newPage();
        await page.goto(`${origin}/?run=${world.run}&view=overall`);
        const events = page.getByRole("region", { name: "Run events" });
        await page
          .getByRole("button", { name: "Load the run's own records" })
          .click({ timeout: NEVER });
        // llmlint: ignore[e2e_uses_accessible_selectors] the row is found by the record it reads, which every refusal of the world shares a summary pattern with; `data-row-id` is the list's own key for it.
        const row = events.locator(`article[data-row-id="${refusal.record}"]`);
        await expect(row).toBeAttached({ timeout: NEVER });
        // The press and the moment the last line is on screen, on the page's clock.
        await page.evaluate(
          ({ record, text }) => {
            const timing = window as unknown as {
              __refusal?: { pressed?: number; shown?: number };
            };
            timing.__refusal = {};
            const button = document.querySelector(
              `article[data-row-id="${record}"] button`,
            );
            button?.addEventListener(
              "click",
              () => {
                const held = timing.__refusal ?? {};
                held.pressed = performance.now();
                const look = () => {
                  const shown = document.querySelector(
                    '[aria-label="Timeline item detail"] .refusal-text',
                  )?.textContent;
                  if (shown === text) held.shown = performance.now();
                  else requestAnimationFrame(look);
                };
                requestAnimationFrame(look);
              },
              { capture: true, once: true },
            );
          },
          { record: refusal.record, text: expected },
        );
        await row.getByRole("button").click();
        const taken = await page.waitForFunction(
          () => {
            const held = (
              window as unknown as {
                __refusal?: { pressed?: number; shown?: number };
              }
            ).__refusal;
            if (held?.pressed === undefined || held.shown === undefined)
              return undefined;
            const fetched = performance
              .getEntriesByType("resource")
              .find((entry) => entry.name.includes("/artifacts/")) as
              | PerformanceResourceTiming
              | undefined;
            return {
              seconds: (held.shown - held.pressed) / 1000,
              response_s:
                fetched === undefined
                  ? 0
                  : (fetched.responseEnd - fetched.requestStart) / 1000,
              bytes: fetched?.decodedBodySize ?? 0,
              render_s:
                fetched === undefined
                  ? 0
                  : Math.max(0, held.shown - fetched.responseEnd) / 1000,
            };
          },
          undefined,
          { timeout: NEVER },
        );
        readings.push((await taken.jsonValue()) as (typeof readings)[number]);
        await page.close();
      }
      return {
        record: refusal.record,
        lines: refusal.lines,
        readings,
        median_s: median(readings.map(({ seconds }) => seconds)),
      };
    };
    const newest = await read(refusals.newest);
    const oldest = await read(refusals.oldest);
    return {
      refusals: refusals.records,
      newest,
      oldest,
      slowest_s: Math.max(newest.median_s, oldest.median_s),
    };
  } finally {
    await context.close();
    await stopServing(server);
  }
}

/** What the release server's request trace says of a read made on a worker. */
const workTraceSchema = z.looseObject({
  request: z.string(),
  work_ms: z.number().nonnegative(),
});

/**
 * How long a person waits for a change's diff: from the real press of its line in
 * Overall's event list until the lines that fill the drawer's first screen are drawn
 * with their highlighting, three times on a fresh page — with the request, the
 * server's own time reading the change out of its history, the drawing, and the
 * bytes sent.
 */
async function diffOpen(
  world: LargeWorld,
  port: number,
  browser: Browser,
  change: z.infer<typeof largeFactsSchema>["large"]["openedChange"],
): Promise<LargeRun["diff_open"]> {
  const trace = join(world.workspace, "requests.trace");
  const { origin, server } = await serveLarge(
    world,
    port,
    trace,
    "ONEPIPELINE_UI_REQUEST_TRACE",
  );
  const context = await browser.newContext();
  const historyReads = () =>
    readFileSync(trace, "utf8")
      .split("\n")
      .filter((line) => line.includes("/file-changes/"))
      .flatMap((line) => {
        const read = workTraceSchema.safeParse(JSON.parse(line));
        return read.success ? [read.data.work_ms / 1000] : [];
      });
  try {
    const readings: LargeRun["diff_open"]["readings"][number][] = [];
    for (let reading = 0; reading < 3; reading += 1) {
      const page = await context.newPage();
      await page.goto(`${origin}/?run=${world.run}&view=overall`);
      const events = page.getByRole("region", { name: "Run events" });
      await page
        .getByRole("button", { name: "Load the run's own records" })
        .click({ timeout: NEVER });
      // llmlint: ignore[e2e_uses_accessible_selectors] the row is found by the record it reads, which every generated change of the world shares a name pattern with; `data-row-id` is the list's own key for it.
      const row = events.locator(`article[data-row-id="${change.record}"]`);
      await expect(row).toBeAttached({ timeout: NEVER });
      // The press and the first screen drawn, both on the page's clock.
      const open = row.getByRole("button");
      await open.evaluate((button) => {
        const timing = window as unknown as {
          __diff?: { pressed?: number; drawn?: number };
        };
        timing.__diff = {};
        // llmlint: ignore-block[e2e_uses_accessible_selectors] the reading ends at the frame that holds the first screen highlighted, so it is looked for inside the page on each frame, where there is no role locator; the highlighting is a colour and has no accessible name.
        const filled = () => {
          const lines = [
            ...document.querySelectorAll(
              '[aria-label="File change"] .diff-row-added, [aria-label="File change"] .diff-row-removed',
            ),
          ].filter((line) => {
            const box = line.getBoundingClientRect();
            return box.bottom > 0 && box.top < window.innerHeight;
          });
          // Every changed line on screen holds its highlighted pieces.
          return (
            lines.length > 0 &&
            lines.every(
              (line) =>
                line.querySelector('[role="cell"]:last-child span[class]') !==
                null,
            )
          );
        };
        // llmlint: ignore-end[e2e_uses_accessible_selectors]
        button.addEventListener(
          "click",
          () => {
            const held = timing.__diff ?? {};
            held.pressed = performance.now();
            const look = () => {
              if (filled()) held.drawn = performance.now();
              else requestAnimationFrame(look);
            };
            requestAnimationFrame(look);
          },
          { capture: true, once: true },
        );
      });
      await open.click();
      const taken = await page.waitForFunction(
        () => {
          const held = (
            window as unknown as {
              __diff?: { pressed?: number; drawn?: number };
            }
          ).__diff;
          const fetched = performance
            .getEntriesByType("resource")
            .find((entry) => entry.name.includes("/file-changes/")) as
            | PerformanceResourceTiming
            | undefined;
          if (
            held?.pressed === undefined ||
            held.drawn === undefined ||
            fetched === undefined
          )
            return undefined;
          return {
            seconds: (held.drawn - held.pressed) / 1000,
            request_s: (fetched.responseEnd - fetched.requestStart) / 1000,
            draw_s: Math.max(0, held.drawn - fetched.responseEnd) / 1000,
            bytes_on_wire: fetched.encodedBodySize,
            bytes_decoded: fetched.decodedBodySize,
          };
        },
        undefined,
        { timeout: NEVER },
      );
      const figures = (await taken.jsonValue()) as Omit<
        (typeof readings)[number],
        "history_read_s"
      >;
      const read = historyReads()[reading];
      if (read === undefined)
        throw new Error(`the server traced no read of ${change.id}`);
      readings.push({ ...figures, history_read_s: read });
      await page.close();
    }
    return { readings, median_s: median(readings.map((one) => one.seconds)) };
  } finally {
    await context.close();
    await stopServing(server);
  }
}

/**
 * What one measurement holds. A generated corpus fills every figure, which the
 * large-run telemetry's schema requires; a host's run may leave the two this
 * names `null`, as `historyPages` and `statusRead` say.
 */
type Measured = Omit<
  LargeRun,
  "first_view" | "history_page" | "status" | "refusal_detail" | "diff_open"
> & {
  /** Nor a change the world sized for this, so it opens none. */
  readonly diff_open?: LargeRun["diff_open"];
  /** A host's run holds no refusals the world wrote, so it reads none. */
  readonly refusal_detail?: LargeRun["refusal_detail"];
  /** A host's measurement of one run reads no relayed run. */
  readonly first_view: z.infer<typeof firstViewSchema>;
  readonly history_page: Omit<
    LargeRun["history_page"],
    "node_before_rest_s"
  > & {
    readonly node_before_rest_s: number | null;
  };
  readonly status: Omit<LargeRun["status"], "small_s"> & {
    readonly small_s: number | null;
  };
};

async function measureLargeRun(browser: Browser): Promise<Measured> {
  const world = buildLargeWorld();
  const port = await freePort();
  try {
    const hostStart = hostLoad();
    const complete = await readComplete(world, port);
    // The relayed run's own documents, which its Overall is held to; none on a host.
    const relayedComplete =
      world.relayedRun === ""
        ? undefined
        : await readComplete(world, port, world.relayedRun, "");
    const first: Partial<
      Record<(typeof MEASURED_VIEWS)[number], LargeRun["first_view"]["graph"]>
    > = {};
    let overallBytes = 0;
    for (const measured of MEASURED_VIEWS) {
      // `relayed_overall` is Overall's screen on the relayed run, against that
      // run's documents; every other view is its own screen on the large run.
      const relayed = measured === "relayed_overall";
      if (relayed && relayedComplete === undefined) continue;
      const view = relayed ? "overall" : measured;
      const run = relayed ? world.relayedRun : world.run;
      const against = relayed && relayedComplete ? relayedComplete : complete;
      // A primer that leaves the bundle in this context's HTTP cache. It is a
      // new context on a fresh server, so its reading is the cold-cache one.
      const primer = await firstViewReading(
        browser,
        world,
        port,
        view,
        against,
        undefined,
        run,
      );
      await primer.page.close();
      await stopServing(primer.server);
      const readings: Reading[] = [];
      for (let index = 0; index < 3; index += 1) {
        const taken = await firstViewReading(
          browser,
          world,
          port,
          view,
          against,
          primer.context,
          run,
        );
        readings.push(taken.reading);
        await taken.page.close();
        await stopServing(taken.server);
      }
      let small: number | null = null;
      if (world.smallRun !== "" && view !== "node" && !relayed) {
        const tiny = await firstViewReading(
          browser,
          world,
          port,
          view,
          complete,
          primer.context,
          world.smallRun,
        );
        small = tiny.reading.seconds;
        await tiny.page.close();
        await stopServing(tiny.server);
      }
      await primer.context.close();
      const taken = readings.flatMap((reading) =>
        reading.seconds === null ? [] : [reading.seconds],
      );
      first[measured] = {
        readings,
        median_s: taken.length === 3 ? median(taken) : null,
        cold_cache: primer.reading,
        // Every reading is taken on a fresh server with the bundle cached, so
        // the first of the three is that reading rather than a fourth like it.
        fresh_server: readings[0] ?? primer.reading,
        small_run_s: small,
      };
      if (measured === "overall")
        overallBytes = readings[0]?.first_answer_bytes ?? 0;
    }
    const taken = (view: (typeof MEASURED_VIEWS)[number]) => {
      const measured = first[view];
      if (measured === undefined) throw new Error(`no ${view} view was read`);
      return measured;
    };
    const read = MEASURED_VIEWS.filter((view) => first[view] !== undefined);
    const medians = read.map((view) => taken(view).median_s ?? Infinity);
    const slowestIndex = medians.indexOf(Math.max(...medians));
    const firstView: Measured["first_view"] = {
      graph: taken("graph"),
      overall: taken("overall"),
      node: taken("node"),
      ...(first.relayed_overall === undefined
        ? {}
        : { relayed_overall: first.relayed_overall }),
      slowest_view: read[slowestIndex] ?? "graph",
      slowest_s: medians[slowestIndex] ?? 0,
    };
    const nodeComplete = await nodeTimelineComplete(
      browser,
      world,
      port,
      complete,
    );
    const { rest, history } = await restArrived(world, port, browser, complete);
    const status = await statusRead(world, port);
    const refusals = world.facts?.large.refusals;
    const refusal =
      refusals === undefined
        ? undefined
        : await refusalDetail(world, port, browser, refusals);
    const change = world.facts?.large.openedChange;
    const diff =
      change === undefined
        ? undefined
        : await diffOpen(world, port, browser, change);
    const unread: Record<string, number> = {};
    const corpus =
      world.facts === undefined
        ? unread
        : readCorpusDrivers(world, {
            graph: complete.detail.graph,
            spans: complete.spans,
            firstAnswerBytes: overallBytes,
          });
    return {
      corpus,
      first_view: firstView,
      rest_arrived: rest,
      history_page: history,
      node_timeline_complete: nodeComplete,
      status,
      ...(refusal === undefined ? {} : { refusal_detail: refusal }),
      ...(diff === undefined ? {} : { diff_open: diff }),
      host_load: { start: hostStart, end: hostLoad() },
    };
  } finally {
    world.writer?.kill("SIGTERM");
    rmSync(world.workspace, { recursive: true, force: true });
  }
}

if (HOST_RUNS_ROOT !== undefined)
  test("one run's first screens, as this host holds them", async ({
    browser,
  }) => {
    // `measure-run.mjs` names the file and prints it, so the runner's own
    // report never shares a stream with the figures.
    if (HOST_OUTPUT === undefined)
      throw new Error(
        "a host measurement needs READ_LATENCY_OUTPUT to write to",
      );
    const measured = await measureLargeRun(browser);
    writeFileSync(
      HOST_OUTPUT,
      `${JSON.stringify({ run: HOST_RUN, node: HOST_NODE, ...measured }, null, 2)}\n`,
    );
    // Written first, so a run whose screens went wrong still leaves its figures to
    // read; it is a failure all the same.
    firstViewSchema.parse(measured.first_view);
  });

const BATCH_BODY = "What this batched question asks of a person.";

/** One choice a batched question offers, by position. */
const choiceFor = (at: number) => ({
  id: `option-${at}`,
  title: `Option ${at}`,
  description: `Why option ${at} would do.`,
});

/** One batch sent from a filtered tab, watched in it and in an unfiltered one. */
async function measureBatch(browser: Browser, world: World, grown: string) {
  const { origin, server } = await serveFresh(world, grown, "batch");
  const context = await browser.newContext();
  try {
    const titles: string[] = [];
    const ids: string[] = [];
    for (let index = 0; index < workload.batch_questions; index += 1) {
      const key = `batch-${index}`;
      const choices =
        index < workload.batch_with_choices
          ? Array.from({ length: workload.batch_choices_each }, (_, at) =>
              choiceFor(at),
            )
          : [];
      ids.push(
        await raise(
          world,
          key,
          "question",
          WRITTEN_PRIORITY,
          BATCH_BODY,
          choices,
        ),
      );
      titles.push(titleOf(key));
    }
    const last = titles.at(-1) ?? "";
    const openTab = async (filtered: boolean) => {
      const tab = await context.newPage();
      await tab.goto(`${origin}/human-items`);
      const list = actionItemList(tab);
      await expect(
        list.getByRole("article", { name: last, exact: true }),
      ).toBeVisible({
        timeout: NEVER,
      });
      if (filtered) {
        await tab
          .getByRole("group", { name: "Filter action items" })
          .getByLabel("Priority", { exact: true })
          .selectOption(WRITTEN_PRIORITY);
        await expect(
          list.getByRole("heading", { name: "Critical" }),
        ).toHaveCount(0, { timeout: NEVER });
      }
      return tab;
    };
    const unfiltered = await openTab(false);
    const filtered = await openTab(true);
    await observe(unfiltered);
    await observe(filtered);
    const heard: Record<"unfiltered" | "filtered", number> = {
      unfiltered: 0,
      filtered: 0,
    };
    unfiltered.on("request", () => {
      heard.unfiltered += 1;
    });
    filtered.on("request", () => {
      heard.filtered += 1;
    });
    const batches: unknown[] = [];
    filtered.on("request", (request) => {
      if (new URL(request.url()).pathname === "/api/human-items/answers")
        batches.push(request.postDataJSON());
    });

    const list = actionItemList(filtered);
    for (const [index, title] of titles.entries()) {
      const shown = list.getByRole("article", { name: title, exact: true });
      if (index < workload.batch_with_choices)
        await shown
          .getByRole("button", {
            name: choiceFor(index % 3).title,
            exact: true,
          })
          .click();
      else
        await shown
          .getByRole("textbox", { name: `Answer: ${title}`, exact: true })
          .fill(`Typed answer ${index}`);
    }
    const bar = filtered.getByRole("button", {
      name: `Send ${workload.batch_questions} answers`,
    });
    await expect(bar).toBeEnabled({ timeout: NEVER });
    const start = hostLoad();
    const responded = filtered.waitForResponse(
      (response) =>
        new URL(response.url()).pathname === "/api/human-items/answers",
    );
    const pressed_at_ms = Date.now();
    await bar.click();
    await responded;
    const response_s = seconds(Date.now() - pressed_at_ms);
    const leftOf = (rendered: Rendered) =>
      titles.map((title) => rendered.gone[title]);
    const emptied = (rendered: Rendered) =>
      leftOf(rendered).every((at) => at !== undefined);
    for (const tab of [unfiltered, filtered])
      await expect
        .poll(async () => emptied(await renderedOn(tab)), { timeout: NEVER })
        .toBe(true);
    const committed_at_ms = statSync(world.journal).mtimeMs;
    const end = hostLoad();

    // Behaviour: one request, every answer as drafted, neither list holds any.
    expect(batches).toHaveLength(1);
    const { answers } = z
      .object({
        answers: z.array(
          z.object({
            id: z.string(),
            choice: z.string().optional(),
            text: z.string().optional(),
          }),
        ),
      })
      .parse(batches[0]);
    expect(answers).toHaveLength(workload.batch_questions);
    let answered = 0;
    for (const [index, id] of ids.entries()) {
      const shown = z
        .object({
          item: z.object({
            state: z.string(),
            resolution: z.object({
              choice: z.string().nullable().optional(),
              text: z.string().nullable(),
            }),
          }),
        })
        .parse(JSON.parse(await humanItems(world, ["show", id, "--json"])));
      expect(shown.item.state).toBe("answered");
      if (index < workload.batch_with_choices)
        expect(shown.item.resolution.choice).toBe(`option-${index % 3}`);
      else expect(shown.item.resolution.text).toBe(`Typed answer ${index}`);
      answered += 1;
    }
    const tabOf = async (tab: Page, name: "unfiltered" | "filtered") => {
      const rendered = await renderedOn(tab);
      const left_at_ms = Math.max(
        ...leftOf(rendered).map((at) => at ?? Number.POSITIVE_INFINITY),
      );
      const stillListed = await actionItemList(tab)
        .getByRole("heading", { level: 3 })
        .allTextContents();
      return {
        lag_s: (left_at_ms - pressed_at_ms) / 1000,
        left_at_ms,
        requests: heard[name],
        still_listed: stillListed.filter((title) => titles.includes(title))
          .length,
      };
    };
    const tabs = {
      unfiltered: await tabOf(unfiltered, "unfiltered"),
      filtered: await tabOf(filtered, "filtered"),
    };
    expect(tabs.unfiltered.requests).toBe(0);
    for (const name of ["unfiltered", "filtered"] as const)
      expect(tabs[name].still_listed).toBe(0);
    return {
      questions: workload.batch_questions,
      with_choices: workload.batch_with_choices,
      choices_each: workload.batch_choices_each,
      requests: batches.length,
      answers_in_request: answers.length,
      answered,
      pressed_at_ms,
      committed_at_ms,
      response_s,
      tabs,
      host_load: { start, end },
    };
  } finally {
    await context.close();
    await stopServing(server);
  }
}

/**
 * The large run's figures, which `dag-ui-read-latency:test-large` records apart
 * from Action items', for `budgets-large` to read.
 */
test("a large run's first screens, the rest, its history and its status, at real size", async ({
  browser,
}) => {
  test.skip(HOST_RUNS_ROOT !== undefined, "a host measurement reads one run");
  const large_run = await measureLargeRun(browser);
  const git = (args: string[]) =>
    execFileSync("git", args, { cwd: REPO, encoding: "utf8" }).trim();
  const telemetry = largeTelemetrySchema.parse({
    schema_version: 6,
    recorded_at: new Date().toISOString(),
    commit: git(["rev-parse", "HEAD"]),
    dirty: git(["status", "--porcelain"]) !== "",
    large_run,
  });
  mkdirSync(join(import.meta.dirname, "telemetry"), { recursive: true });
  writeFileSync(LARGE_TELEMETRY, `${JSON.stringify(telemetry, null, 2)}\n`);
});

test("Action items follows the CLI's writes on the stream it already holds, filtered or not", async ({
  browser,
}) => {
  test.skip(HOST_RUNS_ROOT !== undefined, "a host measurement reads one run");
  const world = buildWorld();
  try {
    const grown = await growJournal(world);
    // The workload's runs are warmed: one sidebar read writes each run's summary
    // cache, which a server over a fresh copy of them otherwise spends its first
    // answer on, past the client's deadline on a loaded host.
    {
      const warm = await serveFresh(world, grown, "warm");
      const read = await fetch(`${warm.origin}/api/v2/subscriptions`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ view: { type: "sidebar" } }),
      });
      if (!read.ok) throw new Error(`the warming read answered ${read.status}`);
      await stopServing(warm.server);
    }
    const measureOn = async (name: "unfiltered" | "filtered") => {
      const context = await browser.newContext();
      const page = await context.newPage();
      const measured = await measurePage(page, world, grown, name);
      await context.close();
      return measured;
    };
    const human_items = {
      unfiltered: await measureOn("unfiltered"),
      filtered: await measureOn("filtered"),
    };
    const batch = await measureBatch(browser, world, grown);
    // Nothing of Action items' world is served while the budget views are timed.
    const start = hostLoad();
    // llmlint: ignore[expensive_tests_stay_behind_their_own_edge] the approved budget's command reads this figure from `telemetry/read-latency.json`, which this one test writes whole; and a target of its own would hash the same bundle, server and harness as this one, so a change to Action items would select both.
    const views = await measureBudgetViews(browser, freePort);
    const budgets = { views, host_load: { start, end: hostLoad() } };
    // Nor any of theirs while llmlint's are.
    const from = hostLoad();
    // llmlint: ignore[expensive_tests_stay_behind_their_own_edge] as the budget views above it: the approved budget's command reads this figure from the one `telemetry/read-latency.json` this test writes whole.
    const llmlintViews = await measureLlmlintViews(browser, freePort);
    const llmlint = {
      views: llmlintViews,
      host_load: { start: from, end: hostLoad() },
    };
    const git = (args: string[]) =>
      execFileSync("git", args, { cwd: REPO, encoding: "utf8" }).trim();
    const telemetry = telemetrySchema.parse({
      schema_version: 4,
      recorded_at: new Date().toISOString(),
      commit: git(["rev-parse", "HEAD"]),
      dirty: git(["status", "--porcelain"]) !== "",
      workload: {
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
      },
      human_items,
      batch,
      budgets,
      llmlint,
    });
    mkdirSync(join(import.meta.dirname, "telemetry"), { recursive: true });
    writeFileSync(TELEMETRY, `${JSON.stringify(telemetry, null, 2)}\n`);
    // Every write rendered with no reload and no click, on the one stream.
    for (const name of ["unfiltered", "filtered"] as const) {
      expect(human_items[name].lag.never_shown).toBe(0);
      expect(human_items[name].connections_opened).toBe(0);
    }
  } finally {
    rmSync(world.workspace, { recursive: true, force: true });
  }
});
