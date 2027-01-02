#!/usr/bin/env node
/**
 * Serve this repository's own read API over a recorded run fixture, or change what an
 * already-running one is serving.
 *
 * The browser journeys drive the shipped UI against the actual `onepipeline-api serve`
 * process, so the app's fetch and SSE paths, the telemetry client, and the read model
 * are all exercised for real. What this fabricates is only what a browser test cannot
 * afford to earn: the recorded run directory an orchestration would have written,
 * which `runs.mjs` writes in the SDK's own on-disk shape.
 *
 * Everything lands in a fresh workspace the caller names and `e2e/global-teardown.ts`
 * removes, so a browser run never reads or writes the operator's own runs.
 *
 * Usage:
 *   serve-fixture.mjs --workspace DIR --port N [--origin-port M] [--ui]
 *                                                  (N may be 0 beside --origin-port:
 *                                                  the read API names the port it
 *                                                  took, and the corpus links to M)
 *                     [--shutdown-corpus [--live-dispatch-pid PID]
 *                      | --preserved-corpus | --review-corpus
 *                      | --review-loop-corpus | --command-steps-corpus
 *                      | --refusals-corpus | --event-list-corpus
 *                      | --message-drawer-corpus
 *                      | --conversation-focus-corpus
 *                      | --judge-turns-corpus | --readable-tools-corpus
 *                      | --event-order-corpus
 *                      | --transcripts-corpus | --turn-times-corpus
 *                      | --file-changes-corpus
 *                      | --held-turn-corpus | --large-run-views-corpus
 *                      | --node-timeline-corpus
 *                      | --readability-corpus | --human-items-world NAME
 *                      | --plan-navigation-corpus | --budgets-corpus
 *                      | --launched-runs-corpus
 *                      | --run-state-corpus --live-driver-pid PID]
 *                                                  build the fixture and serve it,
 *                                                  the browser view beside it with --ui;
 *                                                  the shutdown journeys' own runs
 *                                                  with --shutdown-corpus, the
 *                                                  kept-branch journey's with
 *                                                  --preserved-corpus, and the
 *                                                  reworked stack's with
 *                                                  --review-loop-corpus, the
 *                                                  command steps' with
 *                                                  --command-steps-corpus, the
 *                                                  refused edits' with
 *                                                  --refusals-corpus, the
 *                                                  conversation focus's with
 *                                                  --conversation-focus-corpus, the
 *                                                  event lists' with
 *                                                  --event-list-corpus, a run of
 *                                                  every kind of channel message
 *                                                  with --message-drawer-corpus,
 *                                                  and the
 *                                                  held turn's with
 *                                                  --held-turn-corpus, and the
 *                                                  large-run views' with
 *                                                  --large-run-views-corpus, a
 *                                                  busy node's whole-timeline load
 *                                                  with --node-timeline-corpus, the
 *                                                  readability journeys' with
 *                                                  --readability-corpus; the
 *                                                  action-items journeys' with
 *                                                  --human-items-world, a host
 *                                                  whose items and runs the
 *                                                  engine itself raised
 *                                                  (`human-items-world.mjs`);
 *                                                  the run-state badge's with
 *                                                  --run-state-corpus, a run on
 *                                                  this host driven by PID; one
 *                                                  plan's runs across sessions,
 *                                                  and its registered outputs,
 *                                                  with --plan-navigation-corpus;
 *                                                  a run whose step launched others
 *                                                  with --launched-runs-corpus;
 *                                                  an empty host whose budget
 *                                                  results a journey publishes
 *                                                  with --budgets-corpus
 *   serve-fixture.mjs --workspace DIR --settle-dashboard | --remove-run ID
 *                     | --remove-page-runs | --grow-worker-session N
 *                     | --record-activity NAME --activity-detail TEXT
 *                     | --record-words KIND --words-text TEXT
 *                     | --judge-turns-step dispatch|judge:N|rule
 *                     | --settle-turn-times
 *                     | --file-changes-step edit|settle
 *                     | --record-driver-write
 *                     | --churn-live N --churn-interval MS
 *   serve-fixture.mjs --stall --port N [--refuse-port N]
 */

import { execFileSync, spawn } from "node:child_process";
import {
  constants,
  copyFileSync,
  existsSync,
  linkSync,
  mkdirSync,
  renameSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import {
  basename,
  delimiter,
  dirname,
  isAbsolute,
  join,
  resolve,
} from "node:path";
import { fileURLToPath } from "node:url";
import { buildLoadCorpus } from "../load/corpus.mjs";
import {
  FIXTURE_FACTS_NAME,
  SERVED_FROM_NAME,
  SERVING_PID_NAME,
} from "./facts-file.ts";
import harnessBinaries from "./harness-binaries.json" with { type: "json" };
import { humanItemsWorld } from "./human-items-world.mjs";
import { ENGINE, planId, writePlanHost } from "./plan-outputs-world.mjs";
import {
  buildCommandStepsRuns,
  buildConversationFocusRuns,
  buildEventListRuns,
  buildEventOrderRuns,
  buildFileChangeRuns,
  buildHeldTurnRuns,
  buildJudgeTurnsRuns,
  buildLargeRunViews,
  buildLaunchedRuns,
  buildMessageDrawerRuns,
  buildParentLoopRuns,
  buildPlanNavigationRuns,
  buildPreservedRuns,
  buildProjectCentricRuns,
  buildReadabilityRuns,
  buildReadableToolsRuns,
  buildRefusalsRuns,
  buildReviewLoopRuns,
  buildRunStateRuns,
  buildRuns,
  buildSealedRuns,
  buildShutdownRuns,
  buildSkillLinksRuns,
  buildTranscriptRuns,
  buildTurnTimesRuns,
  churnLive,
  commandStepsFacts,
  conversationFocusFacts,
  eventListFacts,
  eventOrderFacts,
  facts,
  fileChangeFacts,
  fileChangesStep,
  graphRecordsFor,
  growTranscript,
  heldTurnEnvironment,
  heldTurnFacts,
  judgeTurnsFacts,
  judgeTurnsStep,
  largeRunViewsFacts,
  launchedRunsFacts,
  launchingHistoryDir,
  messageDrawerFacts,
  overridesDir,
  parentLoopFacts,
  planNavigationFacts,
  preservedFacts,
  projectCentricFacts,
  readabilityFacts,
  readableToolsFacts,
  recordActivity,
  recordDriverWrite,
  recordWords,
  refusalsFacts,
  removePageRuns,
  removeRun,
  reviewLoopFacts,
  runStateFacts,
  SUPERVISOR_SESSION,
  sealedFacts,
  settleDashboard,
  shutdownFacts,
  skillLinksFacts,
  transcriptFacts,
  turnTimesFacts,
  turnTimesStep,
} from "./runs.mjs";
import { thisHost } from "./this-host.mjs";

/**
 * What every directory this script may delete is named with.
 *
 * `playwright.config.ts` and the journeys make theirs with
 * `mkdtempSync(join(tmpdir(), "dag-ui-e2e-…"))`, so this is the whole of what a
 * `--workspace` may be — and the check below is what keeps a recursive delete
 * inside this tier's own scratch rather than anywhere in a shared temp root.
 */
const WORKSPACE_PREFIX = "dag-ui-e2e-";

const REPO_ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "../../..");

/**
 * A plan's four registered outputs, every one linked from its front matter, the
 * spike report edited after its review.
 */
const PROJECT_CENTRIC_OUTPUTS = [
  {
    file: "design",
    template: "design-doc",
    description: "The plan's design, approved before it is built.",
    title: "The design",
    url: "https://docs.example.com/project-centric/design",
  },
  {
    file: "spike",
    template: "spike-report",
    description: "What a spike found.",
    title: "What the spike found",
    url: "https://docs.example.com/project-centric/spike",
    editedAfterReview: true,
  },
  {
    file: "rollout",
    template: "rollout-plan",
    description: "How the change reaches every host.",
    title: "The rollout",
    url: "https://docs.example.com/project-centric/rollout",
  },
  {
    file: "retro",
    template: "retrospective",
    description: "What the plan taught, once it landed.",
    title: "The retrospective",
    url: "https://docs.example.com/project-centric/retro",
  },
];

/**
 * Where a server over `workspace` traces its requests: one file per fixture
 * workspace under the e2e project's `test-results/request-traces/`.
 */
function requestTraceFor(workspace) {
  const directory = join(
    REPO_ROOT,
    "apps/dag-ui-e2e/test-results/request-traces",
  );
  mkdirSync(directory, { recursive: true });
  return join(directory, `${basename(workspace)}.jsonl`);
}

/** Where `workspace`'s repositories publish their budget results. */
const publishedDir = (workspace) => join(workspace, "published");

/**
 * Report a failure and stop, under the same exit-code contract the crate serves:
 * `2` is a usage error — the caller asked for something this cannot mean — and
 * `70` is this side failing at something it was asked to do correctly. A server
 * binary that was never built is the second, and telling a Playwright run which of
 * the two it hit is the difference between fixing the invocation and fixing the tree.
 */
function stop(code, message, action) {
  process.stderr.write(`serve-fixture: ${message}\nACTION: ${action}\n`);
  process.exit(code);
}

/** A usage error: the invocation cannot mean anything this script can do. */
function die(message, action) {
  stop(2, message, action);
}

/**
 * The target root this fixture serves from: `target/dag-ui-api`, the artifact
 * directory `dag-ui:build-api-server` builds into and no other build names, or
 * `CARGO_TARGET_DIR` when the caller names another root of the same layout.
 *
 * Not `target/` itself: every debug build in an Nx run writes `target/debug`.
 * `CARGO_TARGET_DIR` is how a journey points a fixture at a retained copy or an
 * unbuilt tree, resolved from the repository root as cargo would. Validated
 * rather than trusted, like every other input here: this value chooses the path
 * this script spawns, and one that is set but empty is a mistyped export rather
 * than a directory — resolved, it would name the repository root and be reported
 * as a tree that was never built, sending a reader to fix the wrong thing.
 */
function targetRoot() {
  const configured = process.env.CARGO_TARGET_DIR;
  if (configured === undefined) {
    return join(REPO_ROOT, "target", "dag-ui-api");
  }
  if (configured.trim() === "") {
    die(
      "CARGO_TARGET_DIR is set to an empty path",
      "unset CARGO_TARGET_DIR, or set it to the directory cargo was told to build into",
    );
  }
  return resolve(REPO_ROOT, configured);
}

/**
 * The compiled server this fixture serves through — located, never built.
 *
 * Compiling here would put a debug build inside the readiness window Playwright
 * gives a `webServer`, and that window is budgeted for a process binding a port.
 * A warm `target/` hides it; a cold one on a CI runner, sharing the cargo lock
 * with the sibling task compiling the crate's own tests, spends minutes there and
 * Playwright reports the one thing that was not wrong — a server that would not
 * start. So the build is a step of its own, `dag-ui:build-api-server`, which
 * `dag-ui:test` and `dag-ui:bootstrap` depend on, and its absence is answered
 * here in milliseconds rather than waited out.
 */
function serverBinary() {
  const directory = join(targetRoot(), "debug");
  // Both names cargo gives that binary, looked for rather than chosen from the
  // platform: what is on disk is what this has to spawn, and asking the disk is
  // one path a run on any OS takes — where branching on `process.platform` would
  // leave the branch the browser tier does not run on unproven.
  const binary = ["onepipeline-api", "onepipeline-api.exe"]
    .map((name) => join(directory, name))
    .find(existsSync);
  if (binary === undefined) {
    stop(
      70,
      `no read API binary in ${directory}`,
      "run 'npx nx run dag-ui:build-api-server' from the repository root — the browser tier builds it in a step of its own, before any server starts",
    );
  }
  return binary;
}

/**
 * The server binary under a name in `workspace` that nothing but this tier writes.
 *
 * Keep the fixture server's executable independent of cargo's output path,
 * which concurrent build and test targets can replace while the server runs.
 *
 * A copy rather than a hard link, though a link would be free: a link cannot cross
 * filesystems, and a checkout whose temporary directory is on another one — this
 * host's — would need a second path a journey cannot choose to run. A clone where
 * the filesystem can share the blocks gets one rather than a copy.
 *
 * Unless `binary` is such a copy already, kept by the fixture server every later one
 * is pointed at: nothing writes to that file again and it lies in the same temporary
 * directory, so it is linked. Each later server used to copy its hundreds of
 * megabytes over, seconds of every journey that starts one.
 *
 * Copied beside the name and renamed over it rather than written through it. A
 * persistent corpus's workspace already holds the copy its last start made, and
 * Linux refuses to open for writing a file anything is still executing
 * (`ETXTBSY`); a rename replaces only the name, so a process still running the
 * old copy keeps it and this start serves the new one.
 */
function privateBinary(binary, workspace) {
  // Keep Cargo's debug layout so later fixture servers can use this retained
  // copy as their target root instead of revisiting Cargo's mutable output.
  const directory = join(workspace, "debug");
  mkdirSync(directory, { recursive: true });
  const staged = join(directory, basename(binary));
  if (existsSync(join(dirname(dirname(binary)), SERVED_FROM_NAME))) {
    // Never a rename over it: renaming one of a file's names to another does nothing.
    rmSync(staged, { force: true });
    linkSync(binary, staged);
    return staged;
  }
  const copying = `${staged}.${process.pid}.staging`;
  copyFileSync(binary, copying, constants.COPYFILE_FICLONE);
  renameSync(copying, staged);
  return staged;
}

/**
 * Accept connections on `port` and never answer them.
 *
 * A read that is in flight is the only way to observe a loading view, and a browser
 * reaches that state only while a real request is outstanding. This is a network
 * condition, not a stand-in for the API: it serves nothing and answers nothing, so the
 * app's own request stays pending exactly as it would against a wedged server.
 *
 * With `--refuse-port`, a second port is *taken* and every connection to it is
 * dropped the moment it arrives. Taken rather than left free, because a free port
 * is one a concurrent run's API server could bind, and this journey would then be
 * quietly driving a reachable API; dropped rather than answered, because what the
 * app must meet is a read that fails.
 */
async function stall(port, refusePort) {
  // Said before anything is taken, because a line that only appears on success
  // cannot tell a run that took neither port from one that never ran at all —
  // and those are the two shapes behind a `webServer` that Playwright can only
  // report as `Timed out waiting 120000ms`. This one says the process reached
  // its own first statement; the two below say each port became its own.
  process.stdout.write(
    `serve-fixture: taking 127.0.0.1:${port} to stall${
      refusePort === undefined ? "" : `, 127.0.0.1:${refusePort} to refuse`
    }\n`,
  );
  const held = [];
  if (refusePort !== undefined) {
    const reservation = createServer();
    // Node has no bind-only primitive, so this holds the port the only way a
    // process can — by listening on it — and destroys whatever arrives before a
    // byte is exchanged. What the browser meets is a connection that closes on
    // it, which is a failed read either way; what matters is that nothing else on
    // this host can take the port while the journey needs it unreachable.
    reservation.on("connection", (socket) => socket.destroy());
    await bound(reservation, refusePort, "refusing");
    held.push(reservation);
  }
  const listener = createServer((socket) => {
    // Held open, never written to and never closed: closing would let the client fail
    // fast, which is the opposite of what this proves.
    held.push(socket);
  });
  await bound(listener, port, "stalling on");
  held.push(listener);
  // Nothing resolves this: the process lives until Playwright stops it.
  return new Promise(() => {});
}

/**
 * Take `port` on loopback for `purpose`, say so, or stop saying which port and why.
 *
 * Said out loud, one line per port, for the same reason the read API says which
 * address it bound: this is the only server the browser tier starts that answers
 * nothing when it is working, so a run that waited for it and gave up could not
 * tell a port it never took from one it took and held — Playwright reports a
 * `webServer` that did not become ready as a bare timeout naming neither the
 * server nor the reason. Two ports, two lines, in the order they are taken, so
 * the log says how far this got and not merely that it did not finish.
 *
 * The `stalling on` line is also this server's *readiness*, which
 * `playwright.config.ts` waits for: a port answering a connection says only that
 * something on this host is listening there, where the line says that this
 * process is, and that both of its ports are its own.
 *
 * A `net.Server` reports a port it could not take by emitting `error`, and an
 * `error` nothing is listening for is an uncaught exception — a stack trace and
 * an exit code outside this script's contract, for the one failure a reader can
 * act on. `2`, as the read API answers the same failure: the caller named an
 * address and the host will not give it, which is a usage error rather than this
 * side failing at something it could have done.
 */
function bound(server, port, purpose) {
  return new Promise((listening) => {
    server.once("error", (refused) => {
      die(
        `cannot start ${purpose} 127.0.0.1:${port}: ${refused.message}`,
        "give this run a free port — playwright.config.ts asks the kernel for one per run, so a port taken between that answer and this bind is what this reports",
      );
    });
    server.listen(port, "127.0.0.1", () => {
      process.stdout.write(`serve-fixture: ${purpose} 127.0.0.1:${port}\n`);
      listening();
    });
  });
}

/**
 * Build the fixture in `workspace` and serve it on a loopback port — and, with
 * `ui`, the browser view the binary embeds beside it, on the same port.
 *
 * That is the origin `dag-ui-served.spec.ts` opens: the view and the API from
 * one `onepipeline-api serve --ui`, with nothing in front of it. The API is the
 * same either way, which every other journey holds through the Vite preview
 * proxying to this same server.
 *
 * `corpus` is which runs: `build` writes them under the runs root, and `facts`
 * is what they publish about themselves beside it.
 */
async function serve(workspace, port, ui, corpus) {
  // A persistent corpus is served again as it was left, so a journey can stop
  // its server and start another over the same state.
  if (corpus.persistent !== true)
    rmSync(workspace, { recursive: true, force: true });
  mkdirSync(workspace, { recursive: true });
  const runsRoot = join(workspace, "runs");
  corpus.build(runsRoot);
  // The `onevcs` state this server reads and writes, empty and inside the
  // workspace. A shutdown pushes every branch a run names through `onevcs` and
  // lists every other unpublished branch it knows of; left to the default, that
  // is the operator's own registry — their identities, their checkouts, their
  // origins. Empty, every identity is one no registry holds, so a preservation
  // is refused before any repository is touched.
  const onevcsHome = join(workspace, "onevcs-home");
  mkdirSync(onevcsHome, { recursive: true });
  writeFileSync(
    join(workspace, FIXTURE_FACTS_NAME),
    `${JSON.stringify(corpus.facts(), null, 2)}\n`,
  );

  // Who to stop, and wait for, before the workspace is removed: Playwright stops
  // its web servers only after the global teardown has run.
  writeFileSync(join(workspace, SERVING_PID_NAME), `${process.pid}\n`);
  const source = serverBinary();
  // Which build this server came from, for the journey that holds it to the one
  // `dag-ui:build-api-server` made.
  writeFileSync(join(workspace, SERVED_FROM_NAME), `${source}\n`);
  const binary = privateBinary(source, workspace);
  // The fixture server uses the explicit session below; a dispatch host's wake
  // promise and session belong to its own runs.
  const fixtureEnvironment = { ...process.env };
  // Match tests/support/serving.rs: omit every PATH directory containing a
  // registered harness. tests/contract.rs holds this corpus to the linked SDK.
  // Keep node available even when it shares a directory with a host's adapters.
  const utilityBin = join(workspace, "utility-bin");
  mkdirSync(utilityBin, { recursive: true });
  // A persistent corpus's workspace already holds the link its last start made.
  rmSync(join(utilityBin, "node"), { force: true });
  symlinkSync(process.execPath, join(utilityBin, "node"));
  fixtureEnvironment.PATH = [
    utilityBin,
    ...(process.env.PATH ?? "")
      .split(delimiter)
      .filter(
        (dir) => !harnessBinaries.some((bin) => existsSync(join(dir, bin))),
      ),
  ].join(delimiter);
  // User configuration can name a provider by absolute path too. Give this
  // server its own empty user config; explicit engine-dispatch configs remain
  // the fixture's real subprocess doubles.
  const providerConfig = join(workspace, "provider-config.toml");
  writeFileSync(providerConfig, "");
  fixtureEnvironment.ONEHARNESS_CONFIG = providerConfig;
  // Copilot's quota reader uses HTTP credentials instead of an executable.
  delete fixtureEnvironment.COPILOT_GITHUB_TOKEN;
  delete fixtureEnvironment.GH_TOKEN;
  delete fixtureEnvironment.GITHUB_TOKEN;
  delete fixtureEnvironment.ONEPIPELINE_WAKE_BUDGET;
  delete fixtureEnvironment.ONEPIPELINE_LAUNCHER_SESSION;
  // Nor the operator's own configuration: their `human_items` and plan-store
  // settings are their host's, and a corpus that wants some names its own.
  delete fixtureEnvironment.ONEPIPELINE_CONFIG;
  // Nor which template root registers a plan's outputs: a corpus whose plans
  // have outputs names its own.
  delete fixtureEnvironment.ONEPIPELINE_TEMPLATE_ROOT;
  fixtureEnvironment.XDG_CONFIG_HOME = join(workspace, "config");
  // Where budget results come from: a directory of this workspace, through the
  // provider program the crate's own journeys use. Without it a page that shows a
  // run's budgets would have onebudgetspec ask GitHub. It holds nothing until a
  // budget journey publishes to it.
  const published = publishedDir(workspace);
  mkdirSync(published, { recursive: true });
  const budgetsConfig = join(workspace, "config", "onebudgetspec");
  mkdirSync(budgetsConfig, { recursive: true });
  writeFileSync(
    join(budgetsConfig, "config.yaml"),
    JSON.stringify({
      provider: [
        process.execPath,
        join(REPO_ROOT, "tests/support/budget-provider.mjs"),
        published,
      ],
    }),
  );
  // What llmlint and llmlint-test recorded on this host, and the programs that add to
  // it, are the operator's: a journey over llmlint's results names its own.
  const absent = join(workspace, "llmlint", "no-such-program");
  for (const [name, value] of Object.entries({
    LLMLINT_HISTORY_DIR: join(workspace, "llmlint", "history"),
    LLMLINT_HISTORY_DISCOVERY: "[]",
    LLMLINT_TEST_HISTORY__DIR: join(workspace, "llmlint", "suites"),
    LLMLINT_TEST_HISTORY__DISCOVERY: "[]",
    LLMLINT_UI_LLMLINT_TEST: absent,
    LLMLINT_UI_ONEVCS: absent,
  }))
    fixtureEnvironment[name] = process.env[`FIXTURE_${name}`] ?? value;
  // What a corpus's own world must not inherit from this caller: the action-
  // items world's plan-store sources and host configuration are its own.
  for (const name of corpus.removeEnvironment ?? [])
    delete fixtureEnvironment[name];
  const server = spawn(
    binary,
    [
      "serve",
      "--runs-root",
      runsRoot,
      "--bind",
      `127.0.0.1:${port}`,
      // A quarter of the default: the live-update journeys wait for the stream to
      // notice a change on disk, and that wait is the slowest part of each of them.
      "--poll-interval-ms",
      // The compressed hour still crosses the real sidebar's ten-poll
      // coalescing window for each update, without spending an hour on it.
      args["project-outputs-hour"] ? "5" : "125",
      // The session the server acts as: the one the supervising runs were
      // launched by, so a stop on one of them is the owner's and a stop on any
      // other run is refused naming its owner — and the unwatched report is
      // about exactly those runs.
      ...((corpus.session?.() ?? SUPERVISOR_SESSION)
        ? ["--session", corpus.session?.() ?? SUPERVISOR_SESSION]
        : []),
      // The binary `dag-ui:build-api-server` compiled after `dag-ui:build`, so
      // the view it embeds is the bundle every other origin here previews.
      ...(ui ? ["--ui"] : []),
      // How long the view keeps a confidentiality domain's key, for the journey
      // that holds the page to a lifetime other than the default.
      ...(args["domain-key-ttl-days"] === undefined
        ? []
        : ["--domain-key-ttl-days", args["domain-key-ttl-days"]]),
    ],
    {
      stdio: ["ignore", "inherit", "inherit"],
      // The checkout a corpus's server works in, when it names one: where the
      // action-items world's plan store is configured.
      ...(corpus.cwd === undefined ? {} : { cwd: corpus.cwd }),
      // Where `runs.mjs` kept the graph records the server reads a run's declared
      // members from: the same variable the engine and `oneagentgraph` read,
      // pointed at this workspace's rather than at the operator's own. The host
      // name is pinned to what the fixture wrote as this host, so the run
      // recorded as driven here is read as driven here.
      env: {
        ...fixtureEnvironment,
        ONEAGENTGRAPH_STATE_DIR: graphRecordsFor(runsRoot),
        HOSTNAME: thisHost(),
        ONEVCS_HOME: corpus.unresolvedWorkspaces ? "" : onevcsHome,
        // Where a fixture engine dispatch runs, and where its harness
        // turn records itself: named inside the workspace, because the defaults
        // are this server's working directory — the app's checkout — and the
        // operator's own oneharness history, behind a lock every turn on the
        // host shares.
        ONEPIPELINE_PROJECT_DIR: overridesDir(workspace),
        // Every request this server answers, with how long its read waited for
        // a worker and how long it took: kept under `test-results/`, which a
        // failed test-linux uploads, so a read a journey waited on can be told
        // apart as queued in the server or slow in itself.
        ONEPIPELINE_UI_REQUEST_TRACE: requestTraceFor(workspace),
        XDG_STATE_HOME: join(workspace, "state"),
        // Confine any library cache writes to this fixture's workspace.
        XDG_CACHE_HOME: join(workspace, "cache"),
        // What a corpus's own runs are driven under, which the server reads
        // beside them: the held-turn corpus's harness double and reply wait.
        ...corpus.environment,
      },
    },
  );
  const stop = () => server.kill("SIGTERM");
  process.on("SIGTERM", stop);
  process.on("SIGINT", stop);
  return new Promise((resolveExit) => {
    server.on("exit", async (code) => {
      // What the corpus started beside the server ends before this does, so
      // whoever removes the workspace after this exits removes it whole.
      await corpus.cleanup?.();
      resolveExit(code ?? 0);
    });
  });
}

/**
 * The node-timeline journeys' workload, in `load/corpus.mjs`'s `workload.json` shape:
 * a live run of 5,000 records whose busiest node holds 3,200 of them.
 */
const NODE_TIMELINE_WORKLOAD = {
  runs: 2,
  projects: 1,
  other_live_runs: 0,
  stopped_runs: 0,
  open_live_run_records_at_start: 30,
  settled_big_records: 40,
  settled_small_records: 40,
  large: {
    state: "live",
    records: 5_000,
    journal_bytes: 1,
    streams: 20,
    ordinary_spans: 20,
    session_records: 29,
    harness_spans: 20,
    checkpoint_bytes: 20_000,
    busiest_node_records: 3_200,
    off_graph_node_records: 100,
  },
};

function parseArgs(argv) {
  const flags = new Set([
    "--settle-dashboard",
    "--remove-page-runs",
    "--stall",
    "--ui",
    "--shutdown-corpus",
    "--budgets-corpus",
    "--unresolved-workspaces",
    "--preserved-corpus",
    "--project-centric-corpus",
    "--project-outputs-hour",
    "--plan-navigation-corpus",
    "--parent-loop-corpus",
    "--launched-runs-corpus",
    "--live-updates-corpus",
    "--transcripts-corpus",
    "--sealed-corpus",
    "--skill-links-corpus",
    "--review-corpus",
    "--review-loop-corpus",
    "--command-steps-corpus",
    "--refusals-corpus",
    "--conversation-focus-corpus",
    "--judge-turns-corpus",
    "--readable-tools-corpus",
    "--turn-times-corpus",
    "--file-changes-corpus",
    "--settle-turn-times",
    "--event-order-corpus",
    "--event-list-corpus",
    "--message-drawer-corpus",
    "--held-turn-corpus",
    "--large-run-views-corpus",
    "--node-timeline-corpus",
    "--readability-corpus",
    "--run-state-corpus",
    "--record-driver-write",
  ]);
  const valued = new Set([
    "--workspace",
    "--port",
    "--remove-run",
    "--grow-worker-session",
    "--churn-live",
    "--churn-interval",
    "--record-activity",
    "--activity-detail",
    "--record-words",
    "--words-text",
    "--refuse-port",
    "--origin-port",
    "--live-dispatch-pid",
    "--live-driver-pid",
    "--human-items-world",
    "--judge-turns-step",
    "--file-changes-step",
    "--domain-key-ttl-days",
  ]);
  const out = {};
  for (let index = 0; index < argv.length; index += 1) {
    const name = argv[index];
    if (flags.has(name)) {
      out[name.slice(2)] = true;
      continue;
    }
    if (!valued.has(name)) {
      die(
        `unknown option ${name}`,
        `pass one of ${[...flags, ...valued].join(", ")}`,
      );
    }
    const value = argv[index + 1];
    if (value === undefined || value.startsWith("--")) {
      die(`${name} needs a value`, `give ${name} a value`);
    }
    out[name.slice(2)] = value;
    index += 1;
  }
  return out;
}

const args = parseArgs(process.argv.slice(2));

// One change per invocation. The dispatch below is a chain, so a second action
// would be silently dropped by the first branch that matched — and a caller who
// asked for two changes and got one is reading a run that recorded something
// they never asked for, which is the whole failure this script's guards exist to
// prevent. `--activity-detail` is not counted: it is the other half of
// `--record-activity`, and arriving alone is already its own refusal — as is
// `--words-text`, the other half of `--record-words`.
const ACTIONS = [
  "stall",
  "settle-dashboard",
  "remove-page-runs",
  "remove-run",
  "grow-worker-session",
  "churn-live",
  "record-activity",
  "record-words",
  "record-driver-write",
  "judge-turns-step",
  "settle-turn-times",
  "file-changes-step",
];
const asked = ACTIONS.filter((action) => args[action] !== undefined);
if (args.ui && asked.length > 0) {
  die(
    `--ui serves; it means nothing beside --${asked[0]}`,
    "pass --ui with --workspace and --port alone",
  );
}
if (args["shutdown-corpus"] && asked.length > 0) {
  die(
    `--shutdown-corpus serves; it means nothing beside --${asked[0]}`,
    "pass --shutdown-corpus with --workspace, --port and --ui alone",
  );
}
if (args["preserved-corpus"] && asked.length > 0) {
  die(
    `--preserved-corpus serves; it means nothing beside --${asked[0]}`,
    "pass --preserved-corpus with --workspace, --port and --ui alone",
  );
}
if (
  args["review-corpus"] &&
  (asked.length > 0 || args["shutdown-corpus"] || args["preserved-corpus"])
) {
  die(
    "--review-corpus serves its own corpus",
    "pass --review-corpus with --workspace, --port and --ui alone",
  );
}
if (
  args["review-loop-corpus"] &&
  (asked.length > 0 ||
    args["shutdown-corpus"] ||
    args["preserved-corpus"] ||
    args["review-corpus"])
) {
  die(
    "--review-loop-corpus serves its own corpus",
    "pass --review-loop-corpus with --workspace, --port and --ui alone",
  );
}
if (
  args["held-turn-corpus"] &&
  (asked.length > 0 ||
    args["shutdown-corpus"] ||
    args["preserved-corpus"] ||
    args["review-corpus"] ||
    args["review-loop-corpus"])
) {
  die(
    "--held-turn-corpus serves its own corpus",
    "pass --held-turn-corpus with --workspace, --port and --ui alone",
  );
}
if (
  args["large-run-views-corpus"] &&
  (asked.length > 0 ||
    args["shutdown-corpus"] ||
    args["preserved-corpus"] ||
    args["review-corpus"] ||
    args["review-loop-corpus"] ||
    args["held-turn-corpus"])
) {
  die(
    "--large-run-views-corpus serves its own corpus",
    "pass --large-run-views-corpus with --workspace, --port and --ui alone",
  );
}
if (
  args["node-timeline-corpus"] &&
  (asked.length > 0 ||
    args["shutdown-corpus"] ||
    args["preserved-corpus"] ||
    args["review-corpus"] ||
    args["review-loop-corpus"] ||
    args["held-turn-corpus"] ||
    args["large-run-views-corpus"])
) {
  die(
    "--node-timeline-corpus serves its own corpus",
    "pass --node-timeline-corpus with --workspace, --port and --ui alone",
  );
}
if (args["shutdown-corpus"] && args["preserved-corpus"]) {
  die(
    "--shutdown-corpus and --preserved-corpus are two corpora",
    "pass one of them, or neither for the main corpus",
  );
}
if (args["live-dispatch-pid"] !== undefined && !args["shutdown-corpus"]) {
  die(
    "--live-dispatch-pid names a dispatch of the shutdown corpus",
    "pass it beside --shutdown-corpus",
  );
}
if (
  (args["run-state-corpus"] === true) !==
    (args["live-driver-pid"] !== undefined) ||
  (args["run-state-corpus"] && asked.length > 0)
) {
  die(
    "--run-state-corpus serves a run driven by --live-driver-pid, and each needs the other",
    "pass --run-state-corpus with --live-driver-pid, --workspace, --port and --ui alone",
  );
}
if (asked.length > 1) {
  die(
    `${asked.map((action) => `--${action}`).join(" and ")} are more than one change`,
    "run this once per change, so each one is the change the caller asked for",
  );
}
/**
 * One port option, checked before anything binds or connects to it. `0` only
 * where `anyFree`: the read API binds it and names the port the kernel gave it,
 * which is the one choice nothing else can take before the server holds it.
 */
function portOf(value, name, anyFree = false) {
  const port = Number(value);
  const lowest = anyFree ? 0 : 1;
  if (!Number.isInteger(port) || port < lowest || port > 65535) {
    die(
      `'${value}' is not a port`,
      `pass ${name} a number between ${lowest} and 65535`,
    );
  }
  return port;
}

if (args.stall) {
  // The stall server prints the port it was given rather than the one it took,
  // and Playwright waits for that line by number, so it is always given one.
  const port = portOf(args.port ?? 8765, "--port");
  const refuse =
    args["refuse-port"] === undefined
      ? undefined
      : portOf(args["refuse-port"], "--refuse-port");
  await stall(port, refuse);
} else {
  const port = portOf(args.port ?? 8765, "--port", true);
  // The port the server's origin is on, which the corpus links its checks to:
  // its own, unless something in front of it holds the origin and relays to
  // it — as `fixture-server.ts` does, so a restart never gives its port up.
  // A server told to take any port has no origin to link to until it is told.
  if (port === 0 && args["origin-port"] === undefined) {
    die(
      "--port 0 needs --origin-port",
      "pass --origin-port the port the server will be reached on",
    );
  }
  const originPort =
    args["origin-port"] === undefined
      ? port
      : portOf(args["origin-port"], "--origin-port");
  if (args.workspace === undefined) {
    die(
      "--workspace is required",
      "pass --workspace the fixture directory to use",
    );
  }
  // An absolute path, because this one is removed and rebuilt: a relative
  // workspace resolves against whatever directory the caller happened to be in,
  // and the directory this deletes must be the one Playwright chose.
  if (!isAbsolute(args.workspace)) {
    die(
      `'${args.workspace}' is not an absolute path`,
      "pass --workspace the absolute fixture directory Playwright recorded",
    );
  }
  // And one this script is allowed to own. Absolute is not enough in front of a
  // recursive delete: `serve` removes the whole directory before rebuilding it,
  // so an absolute path that is somebody else's — a home directory, a source
  // tree, `/` — is exactly the argument that must not be honoured.
  //
  // The bound is this tier's own directories rather than the temp root, which is
  // shared with every other program on the host: a workspace is a *direct child*
  // of the temp root named `dag-ui-e2e-…`, which is what every caller makes with
  // `mkdtempSync`. Anything else under `/tmp` belongs to somebody, and a nested
  // path would let one caller's argument delete inside another's workspace.
  const workspace = resolve(args.workspace);
  const temporary = resolve(tmpdir());
  const own =
    dirname(workspace) === temporary &&
    basename(workspace).startsWith(WORKSPACE_PREFIX);
  if (!own) {
    die(
      `'${args.workspace}' is not a ${join(temporary, `${WORKSPACE_PREFIX}*`)} directory`,
      "pass --workspace a fixture directory this tier made, as playwright.config.ts and the journeys create them",
    );
  }
  const runsRoot = join(workspace, "runs");
  // The writers guard their own inputs — a run id that reaches a recursive
  // delete, a tool summary that reaches a journal a server is reading — and they
  // do it by throwing. Every one of those is the caller having asked for
  // something this cannot mean, so it is reported as the usage error it is
  // rather than as a stack trace and an undocumented exit code.
  try {
    if (args["settle-dashboard"]) {
      settleDashboard(runsRoot);
    } else if (args["remove-page-runs"]) {
      removePageRuns(runsRoot);
    } else if (args["remove-run"] !== undefined) {
      removeRun(runsRoot, args["remove-run"]);
    } else if (args["grow-worker-session"] !== undefined) {
      const turns = Number(args["grow-worker-session"]);
      if (!Number.isInteger(turns) || turns < 1) {
        die(
          `'${args["grow-worker-session"]}' is not a turn count`,
          "pass --grow-worker-session the whole number of turns to record up to",
        );
      }
      growTranscript(runsRoot, turns);
    } else if (args["churn-live"] !== undefined) {
      // Both halves, because a churn is a count *and* a spacing: a count with no
      // spacing would be one burst the server sees as a single change, which is
      // the opposite of what a caller asking for a churn is asking for.
      if (args["churn-interval"] === undefined) {
        die(
          "--churn-live needs --churn-interval",
          "pass --churn-interval the milliseconds between records",
        );
      }
      await churnLive(
        runsRoot,
        Number(args["churn-live"]),
        Number(args["churn-interval"]),
      );
    } else if (args["churn-interval"] !== undefined) {
      die(
        "--churn-interval needs --churn-live",
        "pass --churn-live the number of records to append",
      );
    } else if (args["record-activity"] !== undefined) {
      // Both halves or neither, checked in both directions: a tool summary is
      // the tool's name *and* what it was given, and the half of it that arrived
      // alone is a mistyped command rather than a request to serve.
      if (args["activity-detail"] === undefined) {
        die(
          "--record-activity needs --activity-detail",
          "pass --activity-detail the summary the tool call carried",
        );
      }
      recordActivity(
        runsRoot,
        args["record-activity"],
        args["activity-detail"],
      );
    } else if (args["activity-detail"] !== undefined) {
      die(
        "--activity-detail needs --record-activity",
        "pass --record-activity the name of the tool the summary came from",
      );
    } else if (args["judge-turns-step"] !== undefined) {
      // One step of the judge-turns corpus's live dispatch: its opening, its
      // supervisor's history record growing, or its ruling.
      judgeTurnsStep(runsRoot, args["judge-turns-step"]);
    } else if (args["settle-turn-times"]) {
      turnTimesStep(runsRoot);
    } else if (args["file-changes-step"] !== undefined) {
      fileChangesStep(runsRoot, args["file-changes-step"]);
    } else if (args["record-words"] !== undefined) {
      // Both halves or neither, as a tool summary is: a word's kind and what was
      // said, and the half that arrived alone is a mistyped command.
      if (args["words-text"] === undefined) {
        die(
          "--record-words needs --words-text",
          "pass --words-text what the agent said or reasoned",
        );
      }
      recordWords(runsRoot, args["record-words"], args["words-text"]);
    } else if (args["record-driver-write"]) {
      recordDriverWrite(runsRoot);
    } else if (args["words-text"] !== undefined) {
      die(
        "--words-text needs --record-words",
        "pass --record-words message or reasoning",
      );
    } else {
      let corpus = {
        build: (runsRoot) =>
          buildRuns(
            runsRoot,
            workspace,
            args["review-corpus"] === true,
            `http://127.0.0.1:${originPort}`,
          ),
        facts: () => facts(workspace),
        // The oneharness history the launching sessions were recorded into,
        // which the server reads the sidebar's sessions and their
        // conversations from: this workspace's copy, never the operator's.
        environment: { ONEHARNESS_HISTORY_DIR: launchingHistoryDir(workspace) },
      };
      if (args["parent-loop-corpus"]) {
        // Two runs whose parent labels name each other.
        corpus = { build: buildParentLoopRuns, facts: parentLoopFacts };
      } else if (args["launched-runs-corpus"]) {
        // A run whose step launched two others, and the runs around them.
        corpus = { build: buildLaunchedRuns, facts: launchedRunsFacts };
      } else if (args["project-centric-corpus"]) {
        // The plan host the server is started in: the project-centric plan's
        // four registered outputs, every one linked and one edited after its
        // review, and the ordering plan, which has none.
        const host = join(workspace, "plan-host");
        corpus = {
          build: (root) => {
            buildProjectCentricRuns(root);
            writePlanHost(host, {
              "project-centric": PROJECT_CENTRIC_OUTPUTS,
              ordering: [],
            });
            execFileSync(
              ENGINE,
              [
                "label",
                "project-before-labels",
                "--label",
                "kind=spike-brief",
                "--group",
                "local-md:overlay-project",
              ],
              {
                env: { ...process.env, ONEPIPELINE_RUNS_DIR: root },
                stdio: "pipe",
              },
            );
          },
          facts: () => ({
            ...projectCentricFacts(),
            outputs: {
              plan: planId("project-centric"),
              listed: PROJECT_CENTRIC_OUTPUTS,
              empty: planId("ordering"),
              // A source the host's store does not configure: the engine
              // refuses the listing.
              refused: "github:other",
            },
          }),
          cwd: host,
          environment: {
            ONEPIPELINE_TEMPLATE_ROOT: join(host, "template-host"),
          },
        };
      } else if (args["plan-navigation-corpus"]) {
        const host = join(workspace, "plan-host");
        corpus = {
          build: (root) => {
            buildPlanNavigationRuns(root, workspace);
            writePlanHost(host, {
              "approval-board": PROJECT_CENTRIC_OUTPUTS.slice(0, 2),
            });
          },
          facts: planNavigationFacts,
          cwd: host,
          environment: {
            ONEHARNESS_HISTORY_DIR: launchingHistoryDir(workspace),
            ONEPIPELINE_TEMPLATE_ROOT: join(host, "template-host"),
          },
        };
      } else if (args["transcripts-corpus"]) {
        // Turns read whole from their transcripts: a history store beside the
        // runs root, built from sessions recorded on a real host.
        corpus = { build: buildTranscriptRuns, facts: transcriptFacts };
      } else if (args["sealed-corpus"]) {
        // Two nodes sealed in one confidentiality domain, their conversations
        // encrypted into the domain's store beside the runs root.
        corpus = { build: buildSealedRuns, facts: sealedFacts };
      } else if (args["live-updates-corpus"]) {
        // The load corpus's shapes at the journeys' size: a live run, other
        // live runs, stopped and settled runs, as `load/corpus.mjs` writes them.
        let written;
        corpus = {
          build: (root) => {
            written = buildLoadCorpus(root, "journey");
          },
          facts: () => written,
        };
      } else if (args["preserved-corpus"]) {
        corpus = { build: buildPreservedRuns, facts: preservedFacts };
      } else if (args["review-loop-corpus"]) {
        corpus = { build: buildReviewLoopRuns, facts: reviewLoopFacts };
      } else if (args["skill-links-corpus"]) {
        // Skills-bearing nodes in every shape of the links their dispatches
        // recorded, and a run recorded before the engine linked skills.
        corpus = { build: buildSkillLinksRuns, facts: skillLinksFacts };
      } else if (args["command-steps-corpus"]) {
        corpus = { build: buildCommandStepsRuns, facts: commandStepsFacts };
      } else if (args["conversation-focus-corpus"]) {
        corpus = {
          build: buildConversationFocusRuns,
          facts: conversationFocusFacts,
        };
      } else if (args["budgets-corpus"]) {
        // Nothing yet: each budget journey writes its own runs and results, and
        // goes on writing them while this serves (`budget-world.ts`).
        corpus = {
          build: (root) => mkdirSync(root),
          facts: () => ({ published: publishedDir(workspace), runs: runsRoot }),
        };
      } else if (args["refusals-corpus"]) {
        corpus = { build: buildRefusalsRuns, facts: refusalsFacts };
      } else if (args["judge-turns-corpus"]) {
        corpus = { build: buildJudgeTurnsRuns, facts: judgeTurnsFacts };
      } else if (args["readable-tools-corpus"]) {
        corpus = { build: buildReadableToolsRuns, facts: readableToolsFacts };
      } else if (args["turn-times-corpus"]) {
        corpus = { build: buildTurnTimesRuns, facts: turnTimesFacts };
      } else if (args["file-changes-corpus"]) {
        corpus = { build: buildFileChangeRuns, facts: fileChangeFacts };
      } else if (args["event-order-corpus"]) {
        corpus = { build: buildEventOrderRuns, facts: eventOrderFacts };
      } else if (args["event-list-corpus"]) {
        corpus = { build: buildEventListRuns, facts: eventListFacts };
      } else if (args["message-drawer-corpus"]) {
        corpus = { build: buildMessageDrawerRuns, facts: messageDrawerFacts };
      } else if (args["large-run-views-corpus"]) {
        corpus = { build: buildLargeRunViews, facts: largeRunViewsFacts };
      } else if (args["node-timeline-corpus"]) {
        // The large run's shape from `load/corpus.mjs`, at a size a journey reads
        // whole: one live run whose busiest node holds every record family,
        // turns whose opening and close share a row id among them.
        let written;
        corpus = {
          build: (root) => {
            const workload = join(workspace, "node-timeline-workload.json");
            writeFileSync(workload, JSON.stringify(NODE_TIMELINE_WORKLOAD));
            written = buildLoadCorpus(root, workload);
          },
          facts: () => ({
            run: written.openLiveRun,
            node: written.large.busiestNode,
          }),
        };
      } else if (args["readability-corpus"]) {
        corpus = { build: buildReadabilityRuns, facts: readabilityFacts };
      } else if (args["held-turn-corpus"]) {
        corpus = {
          build: (root) => buildHeldTurnRuns(root, workspace),
          facts: () => heldTurnFacts(workspace),
          environment: heldTurnEnvironment(workspace),
        };
      } else if (args["human-items-world"] !== undefined) {
        // A host whose human items the engine itself raised and keeps: runs
        // launched and items raised by the provisioned CLI, served over the
        // journal they wrote. Built once; a later start serves the same world.
        corpus = humanItemsWorld(workspace, args["human-items-world"]);
      } else if (args["run-state-corpus"]) {
        const driver = Number(args["live-driver-pid"]);
        if (!Number.isInteger(driver) || driver < 1) {
          die(
            `'${args["live-driver-pid"]}' is not a pid`,
            "pass --live-driver-pid the pid of a process this caller started",
          );
        }
        corpus = {
          build: (runsRoot) => buildRunStateRuns(runsRoot, driver),
          facts: runStateFacts,
        };
      } else if (args["shutdown-corpus"]) {
        const pid = args["live-dispatch-pid"];
        const livePid = pid === undefined ? undefined : Number(pid);
        if (
          livePid !== undefined &&
          (!Number.isInteger(livePid) || livePid < 1)
        ) {
          die(
            `'${pid}' is not a pid`,
            "pass --live-dispatch-pid the pid of a process this caller started",
          );
        }
        corpus = {
          build: (runsRoot) => buildShutdownRuns(runsRoot, livePid),
          facts: shutdownFacts,
        };
      }
      corpus.unresolvedWorkspaces = args["unresolved-workspaces"] === true;
      process.exit(await serve(workspace, port, args.ui === true, corpus));
    }
  } catch (refused) {
    die(
      refused instanceof Error ? refused.message : String(refused),
      "give the command a value the recorded run could really have held",
    );
  }
}
