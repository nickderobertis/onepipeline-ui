/**
 * A host whose human items are real: the action-items journeys' world.
 *
 * Nothing here writes a human item. Runs are launched by the provisioned
 * `onepipeline` CLI of the release the server links — its own `start`, scheduler
 * and driver over plans of `kind: human` steps kept on a GitHub board — and items are
 * raised by that CLI as the sessions that own them, through a configured
 * design-review phase where a review completes through an approval authority.
 * The server then reads and writes the one journal the engine keeps beneath the
 * runs root, under the same host-local configuration, and every task is projected
 * onto a tracker. Two processes outside the engine stand in for what a host
 * reaches beyond it: the GitHub board (`tests/support/github_board.py`, a loopback
 * answering the requests onetaskgraph's `github-projects` source sends) and the
 * approval authority, a command a host configures, which here keeps the current
 * version of each design document and the approval records it wrote.
 *
 * The world outlives the server: `serveRebuilt` starts a new server over the same
 * journal (and a fresh board, whose address the configuration is rewritten to), so
 * a journey can stop the server, change what it acts as, and start it again.
 *
 * A world is built once per run and copied for every later journey that asks for
 * it (see {@link DAG_UI_E2E_WORLD_TEMPLATES}): the copy is the built workspace byte for byte,
 * at the same path, with the board resumed from the state it had then.
 */

import { execFileSync, spawn } from "node:child_process";
import {
  cpSync,
  existsSync,
  mkdirSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { dirname, isAbsolute, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { z } from "zod";
import { graphRecordsFor, SUPERVISOR_SESSION } from "./runs.mjs";
import { thisHost } from "./this-host.mjs";

const REPO_ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "../../..");
const ENGINE = join(
  REPO_ROOT,
  ".tools",
  "bin",
  process.platform === "win32" ? "onepipeline.exe" : "onepipeline",
);
const BOARD = join(REPO_ROOT, "tests", "support", "github_board.py");
/** What `start` settles with, as far as a world reads it. */
const settlementSchema = z.looseObject({ run_id: z.string().min(1) });
/** The engine's mutation receipt, as far as a world reads it. */
const receiptSchema = z.looseObject({
  item: z.looseObject({ item: z.looseObject({ id: z.string().min(1) }) }),
});
/** `human-items list --json`, as far as a world reads it. */
const listedSchema = z.array(
  z.looseObject({
    item: z.looseObject({ id: z.string().min(1), dedup_key: z.string() }),
  }),
);
/** A line of the journal, as far as moving its schema version back reads it. */
const predatableSchema = z.looseObject({
  payload: z.looseObject({
    item_id: z.string().min(1),
    schema_version: z.number().int(),
    resolution: z.looseObject({ provenance: z.string().optional() }).nullish(),
    by: z.looseObject({ provenance: z.string().optional() }).nullish(),
  }),
});
/** A line of the journal, as far as restamping reads it. */
const journalEventSchema = z.looseObject({
  ts: z.string(),
  payload: z.looseObject({
    item: z.looseObject({
      id: z.string().min(1),
      created_at: z.string(),
      updated_at: z.string(),
    }),
  }),
});
/**
 * The instant a capture names (`capture-clock.ts`), if this start is one. The other
 * half of `runs.mjs`'s corpus clock, which the engine's own stamps cannot read.
 */
const NAMED_NOW = z.iso
  .datetime()
  .transform((instant) => Date.parse(instant))
  .optional()
  .parse(process.env.DAG_UI_FIXTURE_NOW);
/** How far apart a restamped journal's events are. */
const RESTAMPED_EVENT_GAP_MS = 60_000;

/**
 * Put a world's journal on the clock a capture names.
 *
 * The engine stamps every event from the wall clock and has no way to be told
 * otherwise, and an item's detail prints when it was raised, so a capture of a
 * world as the engine wrote it differs from the next capture of the same build.
 * Each event takes its place in the journal instead of the moment it was written,
 * which keeps the order everything sorts by. Without a named instant the journal
 * stays as the engine wrote it. The index is a fold of the old bytes, so it goes
 * with them and the next read folds the restamped journal.
 */
// llmlint: ignore-block[tests_mirror_real_usage] the events are the real CLI's, read by the real server; only their stamps move, for the reason the comment above gives, and only when the screenshot tier names an instant.
function restampJournal(workspace) {
  if (NAMED_NOW === undefined) return;
  const journal = join(paths(workspace).runs, "human-items", "events.ndjson");
  const lines = readFileSync(journal, "utf8").trimEnd().split("\n");
  const raisedAt = new Map();
  const restamped = lines.map((line, index) => {
    const event = journalEventSchema.parse(JSON.parse(line));
    const { item } = event.payload;
    const stamp = new Date(
      NAMED_NOW - (lines.length - index) * RESTAMPED_EVENT_GAP_MS,
    ).toISOString();
    if (!raisedAt.has(item.id)) raisedAt.set(item.id, stamp);
    event.ts = stamp;
    item.created_at = raisedAt.get(item.id);
    item.updated_at = stamp;
    return JSON.stringify(event);
  });
  writeFileSync(journal, `${restamped.join("\n")}\n`);
  rmSync(join(dirname(journal), "index.json"), { force: true });
}
// llmlint: ignore-end[tests_mirror_real_usage]

/** What a built world keeps beside itself to be served again. */
const builtSchema = z.object({
  token: z.string().min(1),
  world: z.object({
    ids: z.record(z.string(), z.string()),
    runs: z.record(z.string(), z.string()),
    plans: z.record(z.string(), z.string()),
    sessions: z.array(z.string()).optional(),
  }),
});

/**
 * Where built worlds are kept for the rest of a run, one directory per world, when
 * the caller names one: `DAG_UI_E2E_WORLD_TEMPLATES` in the environment, an absolute path.
 *
 * A template spares each journey rebuilding an identical world through the engine's
 * CLI. A copy is what that build wrote, so a journey over it starts from
 * the same journal, board and configuration. It is the same bytes only at the same
 * path — a run's journal names its own directory — so a template is used only by
 * the workspace it was built in, and rebuilt once it is older than
 * {@link TEMPLATE_MS}, so no journey reads a world much older than a fresh one.
 */
const DAG_UI_E2E_WORLD_TEMPLATES = z
  .string()
  .refine(isAbsolute, "DAG_UI_E2E_WORLD_TEMPLATES is an absolute path")
  .optional()
  .parse(process.env.DAG_UI_E2E_WORLD_TEMPLATES);
/** How long a built world is copied rather than built again. */
const TEMPLATE_MS = 10 * 60_000;
/** What a template records about the build it holds. */
const templateSchema = z.object({
  workspace: z.string().min(1),
  builtAt: z.number(),
});

/** The template `name` built in `workspace` and still young enough, if any. */
function usableTemplate(name, workspace) {
  if (DAG_UI_E2E_WORLD_TEMPLATES === undefined) return undefined;
  const dir = join(DAG_UI_E2E_WORLD_TEMPLATES, name);
  const about = join(dir, "template.json");
  if (!existsSync(about)) return undefined;
  const held = templateSchema.parse(JSON.parse(readFileSync(about, "utf8")));
  if (held.workspace !== workspace || Date.now() - held.builtAt > TEMPLATE_MS)
    return undefined;
  return join(dir, "files");
}

/** Keep what was just built in `workspace` as the template for `name`. */
function keepTemplate(name, workspace, builtAt) {
  if (DAG_UI_E2E_WORLD_TEMPLATES === undefined) return;
  const dir = join(DAG_UI_E2E_WORLD_TEMPLATES, name);
  rmSync(dir, { recursive: true, force: true });
  // The board's address is its own process's; every start publishes a new one.
  const endpoint = join(paths(workspace).board, "endpoint");
  cpSync(workspace, join(dir, "files"), {
    recursive: true,
    filter: (source) => source !== endpoint,
  });
  writeFileSync(
    join(dir, "template.json"),
    JSON.stringify({ workspace, builtAt }),
  );
}

/** The login a manager session acts on behalf of. */
export const USER = "operator";
/** A second owner whose items share the host-wide queue. */
export const OTHER_SESSION = "other-session";
/** What marks a workspace as holding a world already built. */
const BUILT = "human-items-world.json";
/** The file naming the session the next server acts as. */
export const ACTING = "acting-session";

/** The approval authority a design review completes through (its header says how). */
const APPROVAL_AUTHORITY = join(
  REPO_ROOT,
  "tests",
  "support",
  "approval_authority.py",
);

function sleep(ms) {
  Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, ms);
}

/** The variables a process of this world must not inherit from its caller. */
export function foreignVariables() {
  return [
    ...Object.keys(process.env).filter((name) =>
      name.startsWith("ONETASKGRAPH_"),
    ),
    "ONEPIPELINE_CONFIG",
    "ONEPIPELINE_LAUNCHER_SESSION",
    "ONEPIPELINE_WAKE_BUDGET",
  ];
}

/** Where everything of the world under `workspace` lives. */
function paths(workspace) {
  return {
    runs: join(workspace, "runs"),
    config: join(workspace, "config"),
    intents: join(workspace, "intents"),
    work: join(workspace, "work"),
    board: join(workspace, "github-board"),
    seed: join(workspace, "github-board-seed.json"),
    keys: join(workspace, "design-keys.json"),
    approvals: join(workspace, "approvals.ndjson"),
    requests: join(workspace, "approval-requests.ndjson"),
    graph: join(workspace, "node-scope.yaml"),
    state: join(workspace, "state"),
    history: join(workspace, "user-words-history"),
  };
}

/**
 * The oneharness history of the session a manager relays the user's words
 * from: what the user said in it, recorded through oneharness itself by
 * `tests/e2e/launching_session.rs` from `user-words.json`. The engine holds an
 * answer recorded as the user's (`--as user`) to these turns.
 */
const USER_WORDS_HISTORY = new URL("./user-words-history", import.meta.url);

/** The environment every process of the world runs in, as a plain object. */
export function worldEnvironment(workspace, token) {
  const at = paths(workspace);
  return {
    XDG_CONFIG_HOME: at.config,
    XDG_STATE_HOME: at.state,
    CACHE_BOARD_TOKEN: token,
    HOSTNAME: thisHost(),
    USER,
    ONEPIPELINE_RUNS_DIR: at.runs,
    ONEPIPELINE_NODE_GRAPH: at.graph,
    // No step of any run here can reach a model, however its holds resolve.
    ONEPIPELINE_ONEAGENTGRAPH_BIN: "false",
    ONEAGENTGRAPH_STATE_DIR: graphRecordsFor(at.runs),
    ONEHARNESS_HISTORY_DIR: at.history,
  };
}

/** `onepipeline ARGS…` in the world, as `session` (a manager acting for the user). */
export function engine(workspace, token, args, session) {
  const env = { ...process.env };
  for (const name of foreignVariables()) delete env[name];
  Object.assign(env, worldEnvironment(workspace, token));
  if (session !== undefined) env.ONEPIPELINE_LAUNCHER_SESSION = session;
  return execFileSync(ENGINE, args, {
    cwd: paths(workspace).work,
    env,
    encoding: "utf8",
    stdio: ["ignore", "pipe", "pipe"],
  });
}

/**
 * Start the loopback board over `dir`; answers its process and address. With
 * `resume`, it holds the state the board last saved in `dir` rather than the seed's.
 */
function startBoard(dir, seed, token, resume = false) {
  mkdirSync(dir, { recursive: true });
  const endpoint = join(dir, "endpoint");
  // A world served again still holds the endpoint its last board published,
  // which names a port nothing listens on any more: wait for this board's own.
  rmSync(endpoint, { force: true });
  // llmlint: ignore[e2e_not_mocked] GitHub is the external tracker these journeys may double; the loopback answers only the requests the github-projects source sends, and everything of onepipeline under test is real.
  const board = spawn(
    "python3",
    [BOARD, dir, seed, ...(resume ? ["--resume"] : [])],
    {
      env: { ...process.env, CACHE_BOARD_TOKEN: token },
      stdio: ["ignore", "ignore", "inherit"],
    },
  );
  // However this process ends, the board it started ends with it.
  process.on("exit", () => board.kill("SIGKILL"));
  const deadline = Date.now() + 10_000;
  while (!existsSync(endpoint)) {
    if (board.exitCode !== null) throw new Error("the loopback board exited");
    if (Date.now() > deadline)
      throw new Error("the loopback board did not listen");
    sleep(20);
  }
  return { board, url: readFileSync(endpoint, "utf8") };
}

function writeConfiguration(workspace, endpoint) {
  const at = paths(workspace);
  mkdirSync(join(at.config, "onepipeline"), { recursive: true });
  writeFileSync(
    join(at.config, "onepipeline", "config.yaml"),
    [
      "human_items:",
      "  enabled: true",
      "  task_source: board",
      "  approval_adapters:",
      "    approve-design:",
      `      command: ["python3", ${JSON.stringify(APPROVAL_AUTHORITY)}, ${JSON.stringify(at.keys)}, ${JSON.stringify(at.approvals)}]`,
      `      undo: ["python3", ${JSON.stringify(APPROVAL_AUTHORITY)}, "--undo", ${JSON.stringify(at.keys)}, ${JSON.stringify(at.approvals)}]`,
      // The same authority with no undo declared: what it approves stays approved.
      "    approve-final:",
      `      command: ["python3", ${JSON.stringify(APPROVAL_AUTHORITY)}, ${JSON.stringify(at.keys)}, ${JSON.stringify(at.approvals)}]`,
      // The same authority again, keeping every request it was given: the
      // adapter a plan's own human step names (`approval` below).
      "    approve-plan:",
      `      command: ["python3", ${JSON.stringify(APPROVAL_AUTHORITY)}, "--requests", ${JSON.stringify(at.requests)}, ${JSON.stringify(at.keys)}, ${JSON.stringify(at.approvals)}]`,
      `      undo: ["python3", ${JSON.stringify(APPROVAL_AUTHORITY)}, "--requests", ${JSON.stringify(at.requests)}, "--undo", ${JSON.stringify(at.keys)}, ${JSON.stringify(at.approvals)}]`,
      "  hooks:",
      "    - phase: design-review",
      "      kind: task",
      '      title: "{{ title }}"',
      '      body: "{{ body }}"',
      "      priority: high",
      "      block: {scope: nothing}",
      "      approval: {adapter: approve-design}",
      "    - phase: final-review",
      "      kind: task",
      '      title: "{{ title }}"',
      '      body: "{{ body }}"',
      "      priority: high",
      "      block: {scope: nothing}",
      "      approval: {adapter: approve-final}",
      "",
    ].join("\n"),
  );
  // The plan store is the checkout's own, where both a launch and the server
  // — which is started in that checkout — discover it.
  writeFileSync(
    join(at.work, "onetaskgraph.yaml"),
    [
      "sources:",
      "  board:",
      "    plugin: github-projects",
      "    task_projection:",
      `      host: ${JSON.stringify(thisHost())}`,
      `      directory: ${JSON.stringify(at.intents)}`,
      "      project: human",
      "    config:",
      "      owner: generic",
      "      project_number: 1",
      "      repository: generic/approval",
      "      token_env: CACHE_BOARD_TOKEN",
      `      endpoint: ${endpoint}/graphql`,
      "      status_mapping:",
      "        todo: Todo",
      "        queued: Queued",
      "        in-progress: In Progress",
      "        unknown: Needs Attention",
      "        done: Done",
      "        cancelled: Canceled",
      "      priority_mapping:",
      "        urgent: Urgent",
      "        high: High",
      "        medium: Medium",
      "        low: Low",
      "",
    ].join("\n"),
  );
}

const STATUS_OPTIONS = [
  "Todo",
  "Queued",
  "In Progress",
  "Needs Attention",
  "Done",
  "Canceled",
];

/**
 * The board every world's plans live on: `plans` maps each plan's name to its
 * steps, `{id, title, deps, priority, body, question, choices, approval}`, every
 * one a `kind:
 * human` issue of the plan — and `human`, the project projected tasks of no plan
 * are filed under. Its issues are what the board serves when it starts.
 */
function boardSeed(plans, createdPrefix) {
  let number = 0;
  const issue = (title, content, metadata, parent, blockedBy) => ({
    number: ++number,
    title,
    content,
    metadata,
    status: "Todo",
    state: "OPEN",
    reason: null,
    parent,
    ...(blockedBy.length > 0 ? { blocked_by: blockedBy } : {}),
  });
  const issues = {
    human: issue("Human work", "## Plan\n- Work for people.", {}, null, []),
  };
  for (const [name, steps] of Object.entries(plans)) {
    issues[name] = issue(
      name,
      "",
      {
        "onepipeline.schema_version": 3,
        "onepipeline.concurrency": 4,
        "onepipeline.goal": { text: `Deliver ${name}` },
      },
      null,
      [],
    );
    for (const step of steps) {
      const body = step.body ?? `Do ${step.id}.`;
      issues[`${name}-${step.id}`] = issue(
        step.title,
        body,
        {
          "onepipeline.id": step.id,
          "onepipeline.kind": "human",
          "onetaskgraph.repositories": [],
          "onepipeline.human_item": {
            kind: step.question ? "question" : "task",
            priority: step.priority ?? "low",
            title: step.title,
            body,
            ...(step.choices === undefined ? {} : { choices: step.choices }),
            ...(step.approval === undefined ? {} : { approval: step.approval }),
          },
        },
        name,
        (step.deps ?? []).map((dep) => `${name}-${dep}`),
      );
    }
  }
  return {
    repository: "generic/approval",
    options: STATUS_OPTIONS,
    issues,
    ...(createdPrefix === undefined ? {} : { created_prefix: createdPrefix }),
  };
}

/**
 * The run `start` launched, driven until it waits on a person.
 *
 * Since onepipeline 0.116 the attached launch hands the run to a retained driver
 * that waits on the decision and moves the run on once a person makes it, so a
 * journey that answers a step sees the steps it frees raised after it. The
 * driver ends with the world: `fixture-server.ts` stops each run it holds before
 * the workspace is removed.
 */
function start(workspace, token, plan) {
  const printed = engine(
    workspace,
    token,
    ["start", plan, "--attach"],
    SUPERVISOR_SESSION,
  );
  const last = printed
    .split("\n")
    .reverse()
    .find((line) => line.startsWith("{"));
  if (last === undefined) throw new Error(`start printed ${printed}`);
  const run = settlementSchema.parse(JSON.parse(last)).run_id;
  letGo(workspace, run);
  return run;
}

/**
 * End the driver an attached `start` hands `run` to as it returns, leaving the
 * run waiting on its people with nothing driving it — the state a driver lost
 * to its host leaves. That driver goes on raising and re-projecting the items
 * each answer releases in its own time, so a world that is built once and
 * copied for later journeys lets it go: what the world holds is then what the
 * journeys' own requests made of it. `SIGKILL`, so it journals nothing on its
 * way out.
 */
function letGo(workspace, run) {
  const journal = join(paths(workspace).runs, run, "events.jsonl");
  const deadline = Date.now() + 60_000;
  const handedTo = () =>
    readFileSync(journal, "utf8")
      .split("\n")
      .filter((line) => line.startsWith("{"))
      .map((line) => JSON.parse(line))
      .filter((record) => record.kind === "driver-adopted")
      .map((record) => record.payload.pid)
      .at(-1);
  let pid = handedTo();
  while (pid === undefined) {
    if (Date.now() > deadline)
      throw new Error(`nothing took ${run} over from the attached start`);
    sleep(20);
    pid = handedTo();
  }
  process.kill(pid, "SIGKILL");
  const alive = () => {
    try {
      process.kill(pid, 0);
      return true;
    } catch {
      return false;
    }
  };
  while (alive()) {
    if (Date.now() > deadline)
      throw new Error(`the driver of ${run} outlived SIGKILL`);
    sleep(20);
  }
}

function raise(workspace, token, session, input) {
  const path = join(workspace, `raise-${input.dedup_key}.json`);
  writeFileSync(
    path,
    JSON.stringify({ schema_version: 1, approval: null, ...input }),
  );
  const receipt = receiptSchema.parse(
    JSON.parse(
      engine(
        workspace,
        token,
        ["human-items", "raise", "--input", path],
        session,
      ),
    ),
  );
  return receipt.item.item.id;
}

/** Raise a design review through a configured phase; answers its id. */
function raiseDesign(
  workspace,
  token,
  { dedup, title, body, owner, copy, key, phase = "design-review" },
) {
  const path = join(workspace, `design-${dedup}.json`);
  writeFileSync(
    path,
    JSON.stringify({
      owner,
      dedup_key: dedup,
      vars: { title, body },
      approval: { board_copy: copy, key },
    }),
  );
  const receipt = receiptSchema.parse(
    JSON.parse(
      engine(
        workspace,
        token,
        ["human-items", "raise", "--phase", phase, "--context", path],
        owner.session,
      ),
    ),
  );
  return receipt.item.item.id;
}

/** The id of the item the engine raised for `run`'s human step `node`. */
function stepItem(workspace, token, run, node) {
  const found = listedSchema
    .parse(
      JSON.parse(
        engine(workspace, token, [
          "human-items",
          "list",
          "--json",
          "--run",
          run,
        ]),
      ),
    )
    .find(({ item }) => item.dedup_key === `run:${run}#${node}`);
  if (found === undefined)
    throw new Error(`the engine raised no item for ${run}'s step ${node}`);
  return found.item.id;
}

function owner(run = null, plan = null, session = SUPERVISOR_SESSION) {
  return { session, run, plan };
}

const QUEUE_PLANS = {
  "plan-a": [
    {
      id: "region",
      title: "Which region should the canary run in?",
      question: true,
      priority: "high",
      body: "The canary needs a region before deploy starts. us-east has more traffic; eu-west matches the incident report.",
    },
    { id: "build", title: "Build the release binaries", deps: ["region"] },
    { id: "test", title: "Run the release journeys", deps: ["build"] },
    { id: "lint", title: "Lint the changed files", deps: ["region"] },
    { id: "package", title: "Package the wheels", deps: ["region"] },
    { id: "publish", title: "Publish to the registries", deps: ["region"] },
  ],
  // Kept on the board, never launched: the plan a plan hold and a review name.
  "plan-b": [
    { id: "docs", title: "Rewrite the operator guide" },
    { id: "screens", title: "Photograph every surface", deps: ["docs"] },
  ],
};

/** The queue every journey but the long-body ones reads. */
function buildQueue(workspace, token, thirdOwner = SUPERVISOR_SESSION) {
  const planA = "board:plan-a";
  const runA = start(workspace, token, planA);
  const ids = {};
  ids.region = stepItem(workspace, token, runA, "region");
  ids.build = raise(workspace, token, SUPERVISOR_SESSION, {
    dedup_key: "build-service",
    kind: "task",
    title: "Restore the build service",
    body: "The shared build service stopped answering. Restart it on the build host and confirm one cached build finishes.",
    priority: "urgent",
    owner: owner(),
    block: { scope: "host" },
  });
  ids.export = raise(workspace, token, SUPERVISOR_SESSION, {
    dedup_key: "legacy-export",
    kind: "question",
    title: "Keep the legacy export format?",
    body: "Two teams still read the legacy CSV export. Dropping it simplifies the writer; keeping it costs one more test suite.",
    priority: "low",
    owner: owner(null, "board:plan-b"),
    block: { scope: "plan", plan: "board:plan-b" },
  });
  ids.cache = raise(workspace, token, thirdOwner, {
    dedup_key: "warm-cache",
    kind: "question",
    title: "Should retries reuse the warm cache?",
    body: "Retries currently start cold and take eight minutes. Reusing the warm cache is faster but can hide a stale artifact.",
    priority: "urgent",
    owner: owner(null, null, thirdOwner),
    block: { scope: "nothing" },
  });
  ids.design = raiseDesign(workspace, token, {
    dedup: "action-items-design",
    title: "Review the action-items design",
    body: "Read the action-items design document and complete this task once its layout and keyboard flow look right to you.",
    owner: owner(runA, planA),
    copy: "docs/design/action-items.md",
    key: "sha256:5d1c0a",
  });
  ids.dashboard = raiseDesign(workspace, token, {
    dedup: "dashboard-layout",
    title: "Review the dashboard layout",
    body: "Read the dashboard design document and complete this task when the column widths and empty states read clearly.",
    owner: owner(null, "board:plan-b"),
    copy: "docs/design/dashboard.md",
    key: "sha256:91aa07",
  });
  // The dashboard document moved on after its review was raised.
  writeFileSync(
    paths(workspace).keys,
    JSON.stringify({
      "docs/design/action-items.md": "sha256:5d1c0a",
      "docs/design/dashboard.md": "sha256:c4e2f9",
    }),
  );
  ids.other = raise(workspace, token, OTHER_SESSION, {
    dedup_key: "deploy-credentials",
    kind: "task",
    title: "Rotate the deploy credentials",
    body: "Rotate the expiring deploy credentials before Friday and record the new expiry date on the release checklist page.",
    priority: "urgent",
    owner: owner(null, null, OTHER_SESSION),
    block: { scope: "nothing" },
  });
  ids.answered = raise(workspace, token, SUPERVISOR_SESSION, {
    dedup_key: "changelog-section",
    kind: "question",
    title: "Which changelog section holds the fix?",
    body: "The fix touches both the reader and the launcher. Say which changelog section the release notes should list it under.",
    priority: "medium",
    owner: owner(runA, planA),
    block: { scope: "nothing" },
  });
  engine(
    workspace,
    token,
    ["human-items", "answer", ids.answered, "--text", "Fixes"],
    SUPERVISOR_SESSION,
  );
  ids.dismissed = raise(workspace, token, SUPERVISOR_SESSION, {
    dedup_key: "flaky-screenshots",
    kind: "task",
    title: "Re-run the flaky screenshot job",
    body: "The screenshot job failed once on a timeout. Re-run it and close this task if the second attempt passes cleanly.",
    priority: "low",
    owner: owner(),
    block: { scope: "nothing" },
  });
  engine(
    workspace,
    token,
    ["human-items", "dismiss", ids.dismissed],
    SUPERVISOR_SESSION,
  );
  return { ids, runs: { a: runA }, plans: { a: planA, b: "board:plan-b" } };
}

const LONG_PLANS = {
  "plan-a": [
    { id: "prepare", title: "Prepare the release" },
    { id: "build", title: "Build the release binaries", deps: ["prepare"] },
    { id: "test", title: "Run the release journeys", deps: ["prepare"] },
    { id: "rebase", title: "Rebase the release branch", deps: ["prepare"] },
    { id: "retag", title: "Retag the release", deps: ["rebase"] },
  ],
};

/** The long-body world: one long body among short ones, and sources of every shape. */
function buildLong(workspace, token) {
  const planA = "board:plan-a";
  const runA = start(workspace, token, planA);
  const sentence =
    "This task gathers every follow-up the release review left open so that nothing is lost between sessions. ";
  const ids = {};
  ids.short = raise(workspace, token, SUPERVISOR_SESSION, {
    dedup_key: "build-service",
    kind: "task",
    title: "Restore the build service",
    body: "The shared build service stopped answering. Restart it on the build host and confirm one cached build finishes.",
    priority: "urgent",
    owner: owner(),
    block: { scope: "host" },
  });
  ids.long = raise(workspace, token, SUPERVISOR_SESSION, {
    dedup_key: "release-follow-ups",
    kind: "task",
    title: "Work through the release review follow-ups",
    body: `${sentence.repeat(40)}The final words are: ship the reviewed release.`,
    priority: "high",
    owner: owner(runA, planA),
    block: { scope: "plan", plan: planA },
  });
  ids.region = raise(workspace, token, SUPERVISOR_SESSION, {
    dedup_key: "canary-region",
    kind: "question",
    title: "Which region should the canary run in?",
    body: "The canary needs a region before deploy starts. us-east has more traffic; eu-west matches the incident report.",
    priority: "medium",
    owner: owner(),
    block: { scope: "nothing" },
  });
  ids.export = raise(workspace, token, SUPERVISOR_SESSION, {
    dedup_key: "legacy-export",
    kind: "question",
    title: "Keep the legacy export format?",
    body: "Two teams still read the legacy CSV export. Dropping it simplifies the writer; keeping it costs one more test suite.",
    priority: "low",
    owner: owner(runA, planA),
    block: { scope: "nothing" },
  });
  ids.planOnly = raise(workspace, token, SUPERVISOR_SESSION, {
    dedup_key: "shared-fixtures",
    kind: "question",
    title: "Which plan owns the shared fixtures?",
    body: "The fixtures moved out of every run. Say which plan keeps them so its owner reviews changes to them.",
    priority: "low",
    owner: owner(null, "board:plan-c"),
    block: { scope: "nothing" },
  });
  ids.runOnly = raise(workspace, token, SUPERVISOR_SESSION, {
    dedup_key: "flaky-runner",
    kind: "task",
    title: "File the flaky-runner report",
    body: "Collect the three runner timeouts from this run and file them with the infrastructure tracker today.",
    priority: "low",
    owner: owner(runA),
    block: { scope: "nothing" },
  });
  ids.oneStep = raise(workspace, token, SUPERVISOR_SESSION, {
    dedup_key: "release-base",
    kind: "task",
    title: "Pick the release branch's base",
    body: "The release branch can rebase onto main or onto last week's tag. Pick one so the rebase step can run.",
    priority: "low",
    owner: owner(runA, planA),
    block: { scope: "work", run: runA, node: "rebase" },
  });
  ids.prepare = stepItem(workspace, token, runA, "prepare");
  return { ids, runs: { a: runA }, plans: { a: planA } };
}

const UNDO_PLANS = {
  "plan-u": [
    {
      id: "signoff",
      title: "Sign off the release notes",
      priority: "high",
      body: "Read the drafted release notes and complete this step once they say what shipped.",
    },
  ],
};

/**
 * What can and cannot be taken back: a plain task, a design review whose
 * authority declares an undo, one whose authority declares none, and the item
 * standing for a run's human step.
 */
function buildUndo(workspace, token) {
  const plan = "board:plan-u";
  const run = start(workspace, token, plan);
  const ids = {};
  ids.step = stepItem(workspace, token, run, "signoff");
  ids.plain = raise(workspace, token, SUPERVISOR_SESSION, {
    dedup_key: "flaky-runner",
    kind: "task",
    title: "File the flaky-runner report",
    body: "Collect the three runner timeouts from this week and file them with the infrastructure tracker.",
    priority: "medium",
    owner: owner(),
    block: { scope: "nothing" },
  });
  ids.certificate = raise(workspace, token, SUPERVISOR_SESSION, {
    dedup_key: "staging-certificate",
    kind: "task",
    title: "Rotate the staging certificate",
    body: "The staging certificate expires on Friday. Rotate it and record the new expiry on the checklist.",
    priority: "low",
    owner: owner(),
    block: { scope: "nothing" },
  });
  ids.design = raiseDesign(workspace, token, {
    dedup: "action-items-design",
    title: "Review the action-items design",
    body: "Read the action-items design document and complete this task once its layout and keyboard flow look right to you.",
    owner: owner(),
    copy: "docs/design/action-items.md",
    key: "sha256:5d1c0a",
  });
  ids.final = raiseDesign(workspace, token, {
    dedup: "final-release-notes",
    title: "Approve the final release notes",
    body: "Approve the release notes as published; the publisher keeps every approval it records.",
    owner: owner(),
    copy: "docs/release/notes.md",
    key: "sha256:aa11b2",
    phase: "final-review",
  });
  writeFileSync(
    paths(workspace).keys,
    JSON.stringify({
      "docs/design/action-items.md": "sha256:5d1c0a",
      "docs/release/notes.md": "sha256:aa11b2",
    }),
  );
  return { ids, runs: { a: run }, plans: { a: plan } };
}

/**
 * Everything a task's markdown may carry, harmless and hostile alike: formatted
 * and bare links, a table — one column, so a regular and a bold cell of the same
 * words lie in boxes of one size — bold text, raw HTML that would run script,
 * a `javascript:` link and a remote image.
 */
const MARKDOWN_HAZARDS = [
  "**Ship the reviewed release** once the [release checklist](https://example.org/checklist) is green; the runbook is at https://example.org/runbook.",
  "",
  "| Words |",
  "| --- |",
  "| Ship it |",
  "| **Ship it** |",
  "",
  '<script>window.__otgScript = "ran"</script>',
  '<img src="https://images.example.org/broken.png" onerror="window.__otgOnerror = \'ran\'">',
  "",
  "[Run the cleanup](javascript:window.__otgLink='ran') and look at ![the rollout diagram](https://images.example.org/diagram.png).",
].join("\n");

/** A task whose prose and acceptance criteria both carry every hazard. */
export const MARKDOWN_BODY = `${MARKDOWN_HAZARDS}\n\n## Acceptance criteria\n\n${MARKDOWN_HAZARDS}`;

const MARKDOWN_PLANS = {
  "plan-md": [
    {
      id: "notes",
      title: "Publish the release notes",
      priority: "high",
      body: MARKDOWN_BODY,
    },
  ],
};

/** A run whose human step's task is markdown, and its item beside it. */
function buildMarkdown(workspace, token) {
  const plan = "board:plan-md";
  const run = start(workspace, token, plan);
  const ids = { notes: stepItem(workspace, token, run, "notes") };
  return { ids, runs: { a: run }, plans: { a: plan } };
}

/** Where every realistic item says it came from: a long run and plan of its own. */
const REALISTIC_RUN = "brief-action-items-ui-2026-11-06-spikes";
const REALISTIC_PLAN = "local-md:action-items-ui-2026-11-06";

/**
 * Six action items as a host really carries them — four tasks and two
 * questions, Critical to Low, with long titles, long sources, bulleted bodies
 * and long unbroken URLs — the visual spike's workload, raised through the
 * engine.
 */
const REALISTIC = [
  {
    dedup_key: "approve-design",
    kind: "task",
    priority: "urgent",
    title:
      "Approve the design document for action-items-ui-2026-11-06: cards, one-click resolve and the navigation rework",
    body: "Read [the design document](https://github.com/nickderobertis/ai-orchestrator/blob/main/.plans/documents/action-items-ui-2026-11-06-design.md) and approve it. **Five nodes wait on this.** The one high-cost decision is the journal rollout:\n\n- one engine release, not two\n- `just runs` must show no driver from before the pin\n- a server not restarted answers every human-items route unavailable",
  },
  {
    dedup_key: "navigation-default",
    kind: "question",
    priority: "urgent",
    title: "Should the navigation default to every 30 seconds or to live?",
    body: "Live keeps the list current but **rows jump while you read**; 30 seconds holds them still and shows a waiting count. See the [ruling](https://github.com/nickderobertis/onepipeline-ui/pull/649).",
  },
  {
    dedup_key: "restart-dag-ui",
    kind: "task",
    priority: "high",
    title:
      "Restart dag-ui so it links the engine that keeps copied design-document references working",
    body: "After `onepipeline-api` 0.69.0 is on the host, restart the service and confirm `/healthz` reports the pinned release. Until then: https://github.com/nickderobertis/onepipeline-ui/blob/main/docs/contract.md#a-very-long-anchor-that-has-no-break-opportunity-anywhere-along-its-length",
  },
  {
    dedup_key: "rotate-pypi-token",
    kind: "task",
    priority: "high",
    title: "Rotate PYPI_TOKEN to an account-scoped token",
    body: "A token scoped to the old project **cannot create** `onepipeline-api-cli`. Replace it in the [repository secrets](https://github.com/nickderobertis/onepipeline-ui/settings/secrets/actions), then re-run the failed release job.",
  },
  {
    dedup_key: "follow-ups-board",
    kind: "task",
    priority: "medium",
    title:
      "Review the follow-ups board for run brief-dag-run-load-speed-2026-11-06 before the sibling plan lands",
    body: "Four drafts are unverified. The [board](https://github.com/users/nickderobertis/projects/7) lists them with the run that drafted each.",
  },
  {
    dedup_key: "retired-cli",
    kind: "question",
    priority: "low",
    title: "Keep the retired onepipeline-ui-cli package listed on PyPI?",
    body: "npm and PyPI still serve it at 0.1.0. Nothing publishes it again.",
  },
];

function buildRealistic(workspace, token) {
  const ids = {};
  for (const input of REALISTIC)
    ids[input.dedup_key] = raise(workspace, token, SUPERVISOR_SESSION, {
      ...input,
      owner: owner(REALISTIC_RUN, REALISTIC_PLAN),
      block: { scope: "nothing" },
    });
  return { ids, runs: {}, plans: {} };
}

/**
 * The toasts the gallery photographs beyond a plain resolve: a design review whose
 * document moved on, which the engine refuses and replaces, and one whose authority
 * declares no undo. Owned by the acting session, so every word on the page is the
 * same in every build of this world.
 */
function buildGalleryStates(workspace, token) {
  const ids = {};
  ids.dashboard = raiseDesign(workspace, token, {
    dedup: "dashboard-layout",
    title: "Review the dashboard layout",
    body: "Read the dashboard design document and complete this task when the column widths and empty states read clearly.",
    owner: owner(),
    copy: "docs/design/dashboard.md",
    key: "sha256:91aa07",
  });
  ids.final = raiseDesign(workspace, token, {
    dedup: "final-release-notes",
    title: "Approve the final release notes",
    body: "Approve the release notes as published; the publisher keeps every approval it records.",
    owner: owner(),
    copy: "docs/release/notes.md",
    key: "sha256:aa11b2",
    phase: "final-review",
  });
  writeFileSync(
    paths(workspace).keys,
    JSON.stringify({
      "docs/design/dashboard.md": "sha256:c4e2f9",
      "docs/release/notes.md": "sha256:aa11b2",
    }),
  );
  return { ids, runs: {}, plans: {} };
}

/** The manager sessions the sessions world is raised across. */
export const SESSIONS = Array.from({ length: 10 }, (_, n) => `manager-${n}`);

/** Ten manager sessions, each with a task and a question of its own. */
function buildSessions(workspace, token) {
  const ids = {};
  const priorities = ["urgent", "high", "medium", "low"];
  SESSIONS.forEach((session, n) => {
    ids[`${session}-task`] = raise(workspace, token, session, {
      dedup_key: `${session}-task`,
      kind: "task",
      title: `Sign off ${session}'s release notes`,
      body: `Read the release notes ${session} drafted and complete this task once they say what shipped.`,
      priority: priorities[n % 4],
      owner: owner(null, null, session),
      block: { scope: "nothing" },
    });
    ids[`${session}-question`] = raise(workspace, token, session, {
      dedup_key: `${session}-question`,
      kind: "question",
      title: `Which day should ${session} ship?`,
      body: `${session} is ready to ship on Tuesday or Thursday; say which day suits the release train.`,
      priority: priorities[(n + 1) % 4],
      owner: owner(null, null, session),
      block: { scope: "nothing" },
    });
  });
  return { ids, runs: {}, plans: {}, sessions: SESSIONS };
}

/** One task whose tracker reference is too long for a card's chip. */
function buildLongTracker(workspace, token) {
  return {
    ids: {
      tracked: raise(workspace, token, SUPERVISOR_SESSION, {
        dedup_key: "long-tracker",
        kind: "task",
        title: "Carry a very long tracker reference",
        body: "Nothing else about this task is long.",
        priority: "medium",
        owner: owner(),
        block: { scope: "nothing" },
      }),
    },
    runs: {},
    plans: {},
  };
}

/**
 * Write the events about each of `ids` as an engine of event schema version 1
 * wrote them: the version that predates provenance, under which every event is
 * the manager's. Only the version moves, and only on events that name no party
 * already — which every manager's event of version 2 is — so what the page
 * reads is the record a released engine left behind. The index is a fold of the
 * old bytes, so it goes with them, as a restamp's does.
 */
// llmlint: ignore-block[tests_mirror_real_usage] the events are the real CLI's, read by the real server; only their schema version moves, back to the one the released engine wrote, because no engine of this release writes one and the page must still read every journal written before it.
function predateProvenance(workspace, ids) {
  const journal = join(paths(workspace).runs, "human-items", "events.ndjson");
  const lines = readFileSync(journal, "utf8").trimEnd().split("\n");
  const rewritten = lines.map((line) => {
    const event = predatableSchema.parse(JSON.parse(line));
    if (!ids.includes(event.payload.item_id)) return line;
    const named = [event.payload.resolution, event.payload.by].some(
      (party) => party?.provenance !== undefined,
    );
    if (named)
      throw new Error(
        `an event about ${event.payload.item_id} names a party, which no version 1 event does`,
      );
    event.payload.schema_version = 1;
    return JSON.stringify(event);
  });
  writeFileSync(journal, `${rewritten.join("\n")}\n`);
  rmSync(join(dirname(journal), "index.json"), { force: true });
}
// llmlint: ignore-end[tests_mirror_real_usage]

/**
 * Rulings each party made, for the page to say whose they were: items the
 * manager's CLI raised and, with no `--as`, answered, completed or dismissed;
 * two whose every event is of the version that predates provenance; and two
 * left open for a journey to answer and complete through the page.
 */
function buildProvenance(workspace, token) {
  const raised = (dedup, kind, title, body) =>
    raise(workspace, token, SUPERVISOR_SESSION, {
      dedup_key: dedup,
      kind,
      title,
      body,
      priority: "medium",
      owner: owner(),
      block: { scope: "nothing" },
    });
  const ids = {
    answer: raised(
      "provenance-answer",
      "question",
      "Which region should the canary run in?",
      "The canary can run in eu-west or us-east; say which one the release train should use.",
    ),
    history: raised(
      "provenance-history",
      "task",
      "File the flaky-runner report",
      "Write up the flaky runner's last three failures and complete this task once it is filed.",
    ),
    legacy: raised(
      "provenance-legacy",
      "task",
      "Rotate the staging certificate",
      "Rotate the staging certificate before it expires and complete this task once it is live.",
    ),
    answered: raised(
      "provenance-answered",
      "question",
      "Keep the legacy export format?",
      "Some consumers still read the legacy export; say whether to keep writing it.",
    ),
    legacyAnswered: raised(
      "provenance-legacy-answered",
      "question",
      "Should retries reuse the warm cache?",
      "A retry could reuse the warm build cache or start cold; say which.",
    ),
    completed: raised(
      "provenance-completed",
      "task",
      "Restore the build service",
      "Bring the build service back and complete this task once builds pass again.",
    ),
    dismissed: raised(
      "provenance-dismissed",
      "task",
      "Re-run the flaky screenshot job",
      "Re-run the screenshot job that failed overnight and complete this task once it passes.",
    ),
  };
  const manager = (args) => engine(workspace, token, args, SUPERVISOR_SESSION);
  manager([
    "human-items",
    "answer",
    ids.answered,
    "--text",
    "Keep it for one more release.",
  ]);
  manager(["human-items", "answer", ids.legacyAnswered, "--text", "Reuse it."]);
  manager(["human-items", "complete", ids.completed]);
  manager([
    "human-items",
    "dismiss",
    ids.dismissed,
    "--reason",
    "Superseded by the nightly job.",
  ]);
  predateProvenance(workspace, [ids.legacy, ids.legacyAnswered]);
  return { ids, runs: {}, plans: {} };
}

/**
 * The rulings the gallery photographs, every one recorded by the CLI so its
 * stamps move with the capture clock: a task the user completed and noted —
 * `--as user` records what the page's routes record — that the manager then
 * reopened and completed again with no `--as`, a question the user answered
 * and one the manager answered — and one task still open, for the list to
 * open on.
 */
function buildProvenanceGallery(workspace, token) {
  const raised = (dedup, kind, title, body) =>
    raise(workspace, token, SUPERVISOR_SESSION, {
      dedup_key: dedup,
      kind,
      title,
      body,
      priority: "high",
      owner: owner(),
      block: { scope: "nothing" },
    });
  const ids = {
    history: raised(
      "gallery-history",
      "task",
      "File the flaky-runner report",
      "Write up the flaky runner's last three failures and complete this task once the report is filed with the infrastructure team.",
    ),
    userAnswered: raised(
      "gallery-user-answered",
      "question",
      "Which region should the canary run in?",
      "The canary can run in eu-west or us-east; say which one the release train should use.",
    ),
    managerAnswered: raised(
      "gallery-manager-answered",
      "question",
      "Keep the legacy export format?",
      "Some consumers still read the legacy export; say whether to keep writing it.",
    ),
    open: raised(
      "gallery-open",
      "task",
      "Rotate the staging certificate",
      "Rotate the staging certificate before it expires and complete this task once it is live.",
    ),
  };
  const as = (args, party) =>
    engine(
      workspace,
      token,
      party === undefined ? args : [...args, "--as", party],
      SUPERVISOR_SESSION,
    );
  as(["human-items", "complete", ids.history], "user");
  as(
    ["human-items", "note", ids.history, "--text", "Filed as INFRA-212."],
    "user",
  );
  as(["human-items", "reopen", ids.history]);
  as(["human-items", "complete", ids.history]);
  as(["human-items", "answer", ids.userAnswered, "--text", "eu-west"], "user");
  as([
    "human-items",
    "answer",
    ids.managerAnswered,
    "--text",
    "Keep it for one more release.",
  ]);
  return { ids, runs: {}, plans: {} };
}

/**
 * A launched plan whose two `kind: human` steps a person resolves from Action
 * items: a question offering choices, and a task.
 */
const ATTEST_PLANS = {
  release: [
    {
      id: "columns",
      title: "Which export columns ship?",
      question: true,
      priority: "high",
      body: "The export writer is ready. Pick the columns it ships with.",
      choices: [
        {
          id: "keep",
          title: "Keep the v1 columns",
          description: "Every reader keeps working.",
        },
        {
          id: "drop",
          title: "Drop the v1 columns",
          description: "The writer gets simpler.",
        },
      ],
    },
    {
      id: "signoff",
      title: "Sign off the release notes",
      priority: "high",
      body: "Read the release notes and complete this once they are right.",
    },
  ],
};

function buildAttest(workspace, token) {
  const plan = "board:release";
  const run = start(workspace, token, plan);
  return {
    ids: {
      columns: stepItem(workspace, token, run, "columns"),
      signoff: stepItem(workspace, token, run, "signoff"),
    },
    runs: { release: run },
    plans: { release: plan },
  };
}

/** The document a plan's approval step approves, and the version it stands at. */
const PLAN_DESIGN = {
  copy: "docs/design/export-writer.md",
  key: "sha256:7e0b41",
};

/**
 * A launched plan whose design is approved from Action items: a `kind: human`
 * question that names the configured `approve-plan` adapter and the document
 * version it approves, so its Approve choice records through that adapter and
 * reopening it runs the adapter's undo — beside an ordinary human step of the
 * same plan.
 */
const APPROVAL_PLANS = {
  design: [
    {
      id: "approve-design",
      title: "Approve the export writer design",
      question: true,
      priority: "high",
      body: "Read the export writer design as it stands, then approve it or ask for changes.",
      choices: [
        {
          id: "approve",
          title: "Approve",
          description: "The design is right as it stands.",
        },
        {
          id: "revise",
          title: "Ask for changes",
          description: "Say what to change before it is approved.",
        },
      ],
      approval: {
        adapter: "approve-plan",
        board_copy: PLAN_DESIGN.copy,
        key: PLAN_DESIGN.key,
        choice: "approve",
      },
    },
    {
      id: "signoff",
      title: "Sign off the release notes",
      priority: "medium",
      body: "Read the release notes and complete this once they are right.",
    },
  ],
};

/** The approval world: the plan above launched, and two ordinary items beside it. */
function buildApproval(workspace, token) {
  writeFileSync(
    paths(workspace).keys,
    JSON.stringify({ [PLAN_DESIGN.copy]: PLAN_DESIGN.key }),
  );
  const plan = "board:design";
  const run = start(workspace, token, plan);
  return {
    ids: {
      approval: stepItem(workspace, token, run, "approve-design"),
      signoff: stepItem(workspace, token, run, "signoff"),
      build: raise(workspace, token, SUPERVISOR_SESSION, {
        dedup_key: "build-service",
        kind: "task",
        title: "Restore the build service",
        body: "The shared build service stopped answering. Restart it on the build host and confirm one cached build finishes.",
        priority: "urgent",
        owner: owner(),
        block: { scope: "host" },
      }),
      export: raise(workspace, token, SUPERVISOR_SESSION, {
        dedup_key: "legacy-export",
        kind: "question",
        title: "Keep the legacy export format?",
        body: "Two teams still read the legacy CSV export. Dropping it simplifies the writer; keeping it costs one more test suite.",
        priority: "low",
        owner: owner(run, plan),
        block: { scope: "nothing" },
      }),
    },
    runs: { design: run },
    plans: { design: plan },
  };
}

/**
 * A launched plan of one `kind: human` step, which the expiry journeys settle
 * through the engine's own driver: the run whose node and ending their items'
 * conditions name.
 */
const EXPIRY_PLANS = {
  retire: [
    {
      id: "migrate",
      title: "Run the schema migration",
      priority: "high",
      body: "Run the migration on the staging database and complete this once it reports done.",
    },
  ],
};

function buildExpiry(workspace, token) {
  const plan = "board:retire";
  const run = start(workspace, token, plan);
  return {
    ids: { migrate: stepItem(workspace, token, run, "migrate") },
    runs: { retire: run },
    plans: { retire: plan },
  };
}

/**
 * Sweep the store once through the engine's own read: every condition that holds
 * now is expired, and every check that is due runs.
 */
function sweep(workspace, token) {
  engine(workspace, token, ["human-items", "list", "--json"]);
}

/**
 * A check script under the world's own `checks/` directory, run as
 * `sh <name>.sh` from there: `body` is the shell it runs.
 */
function checkScript(workspace, name, body) {
  const dir = join(workspace, "checks");
  mkdirSync(dir, { recursive: true });
  writeFileSync(join(dir, `${name}.sh`), `${body}\n`);
  return { when: "check", command: ["sh", `${name}.sh`], cwd: dir };
}

/**
 * One open item and one the engine expired, and nothing else: the page's default
 * view, its Expired state and the expired treatment beside an open card.
 */
function buildExpiryStates(workspace, token) {
  const ids = {};
  ids.open = raise(workspace, token, SUPERVISOR_SESSION, {
    dedup_key: "rotate-signing-key",
    kind: "task",
    title: "Rotate the release signing key",
    body: "The signing key expires next month. Rotate it and record the new fingerprint.",
    priority: "high",
    owner: owner(),
    block: { scope: "nothing" },
  });
  ids.expired = raise(workspace, token, SUPERVISOR_SESSION, {
    dedup_key: "free-capture-disk",
    kind: "task",
    title: "Free space on /mnt/capture before the nightly capture writes to it",
    body: "The capture volume is at 97%. Remove old captures until it has room.",
    priority: "high",
    owner: owner(),
    block: { scope: "nothing" },
    expiry: [
      checkScript(
        workspace,
        "disk-free",
        `printf '{"expired": true, "reason": "the disk has space again"}'`,
      ),
    ],
  });
  sweep(workspace, token);
  return { ids, runs: {}, plans: {} };
}

/**
 * Expiry as the gallery photographs it: open items that will expire on a time and
 * on a check whose last run failed, and items the engine expired by their checks.
 * Every word is fixed, and the open item's time is hours after the build or the
 * instant a capture names, so no build or capture expires it.
 */
function buildExpiryGallery(workspace, token) {
  const ids = {};
  const at = new Date((NAMED_NOW ?? Date.now()) + 5 * 3_600_000).toISOString();
  ids.window = raise(workspace, token, SUPERVISOR_SESSION, {
    dedup_key: "hold-release-window",
    kind: "question",
    title: "Hold the release window for v0.86.0?",
    body: "The release pull request is green. Hold the window, or let the next one take it.",
    priority: "urgent",
    owner: owner(),
    block: { scope: "nothing" },
    expiry: [{ when: "time", at, reason: "The release window has passed" }],
  });
  ids.failing = raise(workspace, token, SUPERVISOR_SESSION, {
    dedup_key: "free-capture-disk",
    kind: "task",
    title: "Free space on /mnt/capture before the nightly capture writes to it",
    body: "The capture volume is at 97%. Remove old captures until it has room.",
    priority: "high",
    owner: owner(),
    block: { scope: "nothing" },
    expiry: [
      {
        ...checkScript(
          workspace,
          "capture-free",
          "echo 'df: /mnt/capture: No such file or directory' >&2\nexit 1",
        ),
        interval_seconds: 600,
      },
    ],
  });
  ids.disk = raise(workspace, token, SUPERVISOR_SESSION, {
    dedup_key: "free-build-disk",
    kind: "task",
    title: "Free space on the build host before the next release build",
    body: "The build volume is nearly full.",
    priority: "high",
    owner: owner(),
    block: { scope: "nothing" },
    expiry: [
      checkScript(
        workspace,
        "build-free",
        `printf '{"expired": true, "reason": "the disk has space again"}'`,
      ),
    ],
  });
  ids.merged = raise(workspace, token, SUPERVISOR_SESSION, {
    dedup_key: "review-release-pr",
    kind: "question",
    title: "Should the release pull request wait for the docs fix?",
    body: "The docs fix is one review away.",
    priority: "medium",
    owner: owner(),
    block: { scope: "nothing" },
    expiry: [
      {
        ...checkScript(workspace, "pr-merged", `printf '{"expired": true}'`),
        reason: "The release pull request merged",
      },
    ],
  });
  sweep(workspace, token);
  return { ids, runs: {}, plans: {} };
}

const WORLDS = {
  sessions: { plans: {}, build: buildSessions },
  queue: { plans: QUEUE_PLANS, build: buildQueue },
  hostwide: {
    plans: QUEUE_PLANS,
    build: (workspace, token) => buildQueue(workspace, token, "third-owner"),
  },
  long: { plans: LONG_PLANS, build: buildLong },
  undo: { plans: UNDO_PLANS, build: buildUndo },
  markdown: { plans: MARKDOWN_PLANS, build: buildMarkdown },
  realistic: { plans: {}, build: buildRealistic },
  "gallery-states": { plans: {}, build: buildGalleryStates },
  "long-tracker": {
    plans: {},
    build: buildLongTracker,
    createdPrefix: "VERY-LONG-TRACKER-REFERENCE-".repeat(3),
  },
  provenance: { plans: {}, build: buildProvenance },
  "provenance-gallery": { plans: {}, build: buildProvenanceGallery },
  attest: { plans: ATTEST_PLANS, build: buildAttest },
  approval: { plans: APPROVAL_PLANS, build: buildApproval },
  expiry: { plans: EXPIRY_PLANS, build: buildExpiry },
  "expiry-states": { plans: {}, build: buildExpiryStates },
  "expiry-gallery": { plans: {}, build: buildExpiryGallery },
};

/**
 * The corpus `serve-fixture.mjs` serves for the world `name`: built once into the
 * workspace, served again over the same journal by every later start of it.
 */
export function humanItemsWorld(workspace, name) {
  // An own key only: `constructor` or `__proto__` would otherwise read as a world.
  const kind = Object.hasOwn(WORLDS, name) ? WORLDS[name] : undefined;
  if (kind === undefined)
    throw new Error(
      `'${name}' is not a human-items world; name one of ${Object.keys(WORLDS).join(", ")}`,
    );
  const at = paths(workspace);
  const built = join(workspace, BUILT);
  // A template is copied in before anything reads the workspace, so from here a
  // copied world is one served again, its board aside.
  const template = existsSync(built)
    ? undefined
    : usableTemplate(name, workspace);
  if (template !== undefined) cpSync(template, workspace, { recursive: true });
  const kept = existsSync(built)
    ? builtSchema.parse(JSON.parse(readFileSync(built, "utf8")))
    : undefined;
  const token = kept?.token ?? `token-${process.pid}-${Date.now()}`;
  let board;
  let world;
  return {
    persistent: kept !== undefined,
    build: () => {
      for (const dir of [at.runs, at.intents, at.work, at.state])
        mkdirSync(dir, { recursive: true });
      cpSync(USER_WORDS_HISTORY, at.history, { recursive: true });
      writeFileSync(
        at.seed,
        JSON.stringify(boardSeed(kind.plans, kind.createdPrefix)),
      );
      // A copied world's board resumes what the build left on it; a world served
      // again starts its board from the seed, as it always has.
      const started = startBoard(
        at.board,
        at.seed,
        token,
        template !== undefined,
      );
      board = started.board;
      writeConfiguration(workspace, started.url);
      if (kept !== undefined) {
        world = kept.world;
        return;
      }
      writeFileSync(at.keys, "{}");
      writeFileSync(
        at.graph,
        "version: 1\nname: node-scope\nmembers:\n  worker:\n    kind: oneharness\n    oneharness_config: ./child.toml\n",
      );
      writeFileSync(join(workspace, ACTING), SUPERVISOR_SESSION);
      const builtAt = Date.now();
      world = kind.build(workspace, token);
      restampJournal(workspace);
      writeFileSync(built, JSON.stringify({ token, world }));
      keepTemplate(name, workspace, builtAt);
    },
    facts: () => ({
      ...world,
      workspace,
      token,
      engine: ENGINE,
      approvals: at.approvals,
      requests: at.requests,
      keys: at.keys,
      journal: join(at.runs, "human-items"),
      board: join(at.board, "state.json"),
      acting: join(workspace, ACTING),
      // The session every run of the world is launched as, which is the one the
      // engine lets end it.
      launcher: SUPERVISOR_SESSION,
      cwd: at.work,
      environment: worldEnvironment(workspace, token),
      removed: foreignVariables(),
    }),
    session: () => readFileSync(join(workspace, ACTING), "utf8").trim(),
    cwd: at.work,
    environment: worldEnvironment(workspace, token),
    removeEnvironment: foreignVariables(),
    // Answers once the board has exited, so nothing of it writes into the
    // workspace after its server is gone.
    cleanup: () =>
      new Promise((resolveExit) => {
        if (
          board === undefined ||
          board.exitCode !== null ||
          board.signalCode !== null
        )
          return resolveExit();
        board.once("exit", () => resolveExit());
        board.kill("SIGTERM");
      }),
  };
}
