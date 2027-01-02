/**
 * The recorded run directories the browser journeys are driven against.
 *
 * These are the files `onepipeline` itself records — a launch record, a plan, the
 * run's own recorded result, and the merged event store — so the server under test
 * reads them through the SDK exactly as it reads an operator's own runs. Nothing here
 * doubles the read API: it writes what an executor would have written and leaves the
 * projection entirely to the server.
 *
 * `serve-fixture.mjs` is the entry point; this module is only the corpus, so a journey
 * that changes what is being served (`settleDashboard`, `removeRun`, `growTranscript`)
 * appends to the same journals the initial build wrote, as an executor appends to them.
 */

import { execFileSync } from "node:child_process";
import {
  appendFileSync,
  cpSync,
  existsSync,
  mkdirSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { dirname, isAbsolute, join, resolve } from "node:path";
import { z } from "zod";
import { appendLines } from "../load/journal.ts";
import { initDomain } from "./domain-store.mjs";
import { refusalRecords } from "./refusal-records.mjs";
import { thisHost } from "./this-host.mjs";

/** The in-flight run every graph, node and timeline journey opens. */
export const LIVE_RUN = "dag-ui-live";
/** A settled run, so the navigation has a second launching session to group. */
export const HISTORY_RUN = "dag-ui-history";
/**
 * The history run's settled worker session, spelled `{stream}.{member}` because
 * that is how a session is joined to the report its settlement stored.
 */
const JUDGED_SESSION = `a-recording-host-${HISTORY_RUN}.worker`;
/** The artifact id that session's settlement recorded for its report. */
const JUDGED_REPORT_ARTIFACT = `report-a-recording-host-${HISTORY_RUN}`;
/**
 * What a stacked panel of two judges decided on that session's second turn, in the
 * panel's list order and onejudge's own words.
 */
const JUDGED_DECISIONS = [
  {
    judge: "reviewer",
    kind: "oneharness",
    decision: "continue",
    reason: "the archive exists, but nothing says where it went",
  },
  {
    judge: "lint",
    kind: "llmlint",
    decision: "done",
    reason: "llmlint found nothing to raise over the diff",
  },
];
/**
 * The report that session's member stored: two turns, the second of which no
 * record relayed, and the panel's decisions on it — a schema-12 onejudge report,
 * which is what the read API links.
 */
const JUDGED_REPORT = `${JSON.stringify(
  {
    schema_version: 12,
    transcript: {
      messages: [
        { role: "user", content: "Archive the release." },
        { role: "assistant", content: "Archived the release" },
        { role: "user", content: "Say where the archive went." },
        { role: "assistant", content: "The archive is under releases/." },
      ],
    },
    completion_reason: "the archive exists and says where it is",
    judge_decisions: [{ turn: 2, decisions: JUDGED_DECISIONS }],
    control: null,
    supervisor_control: null,
  },
  null,
  2,
)}\n`;
/** A settled run holding the outcomes only a recorded result carries. */
export const OUTCOMES_RUN = "dag-ui-outcomes";
/**
 * A run holding finished work for releases, as `onepipeline` 0.95 settles it: one
 * node held unlanded on its origin, one held as a draft change request.
 */
export const AWAITING_RUN = "dag-ui-awaiting";
/** That run's node whose finished branch is held unlanded: `complete-but-held`. */
export const HELD_NODE = "adopt";
/** That run's node whose change request is held as a draft: `complete-but-draft`. */
export const DRAFT_NODE = "pin";
/** The producer both held nodes await a release of, as its normalized origin. */
export const AWAITED_PRODUCER = "github.com/example/engine";
/** The second producer the draft node awaits, so its card counts one more. */
export const AWAITED_SECOND_PRODUCER = "github.com/example/schemas";
/** A run whose result was recorded with no authoritative journal behind it. */
export const LEGACY_RUN = "dag-ui-legacy";
/** A second run of the *same* launching session as {@link LIVE_RUN}. */
export const SIBLING_RUN = "dag-ui-sibling";
/** A run with no launching session recorded at all. */
export const UNATTRIBUTED_RUN = "dag-ui-unattributed";
/**
 * The run the supervising journeys write to: launched by the session the served
 * API acts as, so the acting session owns it, and still being driven from another
 * host, so nothing here can adopt it. Its channel starts empty and every surface,
 * claim and reply on it is earned through the served routes.
 */
export const SUPERVISED_RUN = "dag-ui-supervised";
/**
 * A run another session owns, still driven elsewhere: the one a stop is refused
 * on, naming that owner, and forced only behind the confirm that names it.
 */
export const ELSEWHERE_RUN = "dag-ui-elsewhere";
/**
 * A run the acting session owns whose driver is proved gone — recorded on **this**
 * host under a pid nothing can be holding — so the engine reads it as one nothing
 * is driving and an adoption may take it over. Its graph is one human action
 * with two agent nodes behind it: the first adoption settles the action as
 * waiting and lets go with nothing dispatched, and the one after the attestation
 * dispatches the agent nodes, each to a harness stand-in rather than a model.
 */
export const ADOPTABLE_RUN = "dag-ui-adoptable";
/** The human action that run holds, which the driver settles as waiting. */
export const ADOPTABLE_ACTION = "approve";
/**
 * The adoptable run's two agent nodes, both behind its human action, so the first
 * adoption dispatches neither and the one after the attestation dispatches both —
 * under whatever graph overrides the channel left them by then. The first is
 * given a list of its own; the second plans a stale one that is cleared, so it
 * composes the run-wide list alone.
 */
export const OVERRIDDEN_NODE = "overridden";
export const CLEARED_NODE = "cleared";
/**
 * The oneharness configs a dispatch of the adoptable run can be composed with,
 * each naming a harness stand-in of its own that answers in its own words — so
 * which one a dispatch ran under is read back off its transcript. `planned` is
 * the node-scope graph's own; the rest are only ever reached by an override.
 */
export const OVERRIDE_CONFIGS = ["planned", "stale", "run-wide", "own"];
/** What the stand-in a config names answers, which its transcript records. */
export const ranUnder = (config) => `ran under the ${config} config`;
/** Where the adoptable run's graph, configs and stand-ins are written. */
export const overridesDir = (workspace) => join(workspace, "overrides");
/** The override entry that points the worker member at one of those configs. */
export const configSet = (workspace, config) =>
  `members.worker.oneharness_config=${join(overridesDir(workspace), `${config}.toml`)}`;
/**
 * The session the served API acts as, and the one the supervising runs were
 * launched by. Distinct from the two sessions the rest of the corpus is launched
 * under so the runs the acting session owns — and so the unwatched report — are
 * exactly the two above.
 */
export const SUPERVISOR_SESSION = "claude-code-supervising-session";
/**
 * The projects the runs were launched against, as the qualified ids the launch
 * record carries. Every run not named in `projectOf` recorded none, and the
 * server lists those under the `(no project)` group.
 */
export const OBSERVATORY_PROJECT = "local-md:observatory";
export const ARCHIVE_PROJECT = "local-md:archive";
export const SUPERVISION_PROJECT = "local-md:supervision";
/** A run whose plan is written and whose journal is still empty. */
export const EVENTLESS_RUN = "dag-ui-eventless";
/** One node whose recorded work is hundreds of dispatched sessions. */
export const BUSY_RUN = "dag-ui-busy";
/** How many of those sessions the busy node recorded. */
export const BUSY_SESSIONS = 200;
/** One of them ran long enough that its own turns are paged too. */
export const BUSY_LONG_SESSION = "engineer-sweep-7";
/** How many turns that one recorded. */
export const BUSY_LONG_TURNS = 30;
/**
 * More than one API page of cheap records, so paging is the real cursor boundary.
 *
 * Sized so the whole corpus is fifty-two runs — two past the page — which is the
 * count the paging journeys read the second page in at; a run added to the corpus
 * comes out of this number rather than moving that count.
 */
export const PAGE_RUNS = 40;

/**
 * A run whose graphs declared members named by nothing built into this repository.
 *
 * Its observer graph declared `ticker` and `sentinel` — in that order, which is
 * neither the alphabet's nor one any table here could produce — and its node graph
 * declared `reviser` and `drafter`: the first node ran both, in that order, and the
 * second ran `drafter` again. What the browser draws for it is one lane per word
 * the payload serves, in the payload's order, beside the engine's own run-level
 * row: the proof that the lanes are the run's and not this app's.
 */
export const NAMED_RUN = "dag-ui-named";
/** That run's members, in the order the payload serves them. */
export const NAMED_ROLES = ["ticker", "sentinel", "reviser", "drafter"];
/**
 * The two nodes: the first ran the node graph's two members in the declared
 * order, the second ran `drafter` alone, so one word is served twice.
 */
export const NAMED_NODES = ["drafted", "redrafted"];

/**
 * The members this host's own graphs declare, which every other run here ran
 * under: the observer graph's `monitor` and `check-in`, and the node graph's
 * `worker`, `llmlint` and the `pr-author` its drafting step dispatches. No
 * `judge`: the judge is one party of the `worker` member rather than a member of
 * its own, so its records carry the worker's word and the `judge` transport.
 *
 * Declared per run rather than assumed by the server: a session's `agent_role` is
 * served only where a record of the run's own graph names its member, so a fixture
 * that wrote no such record would be served every session with no role at all.
 */
const HOST_MEMBERS = ["monitor", "check-in", "worker", "llmlint", "pr-author"];

/**
 * Where the graph records the served API reads a run's declared members from are
 * kept: beside the runs root, never under it, because every directory under a runs
 * root is a claim to be a run. `serve-fixture.mjs` points the server here through
 * `ONEAGENTGRAPH_STATE_DIR`, the variable the engine itself reads.
 */
export const GRAPH_RECORDS_DIR = "oneagentgraph";

/** The graph records kept beside `root`. */
export function graphRecordsFor(root) {
  return join(dirname(root), GRAPH_RECORDS_DIR);
}

/**
 * How many consecutive rows of one kind the reading collapses at.
 *
 * Declared here because the corpus is written *around* it — one node records one
 * short of it and one records exactly it — and a journey that asserts the boundary
 * reads the same number rather than a literal of its own.
 */
export const COLLAPSE_THRESHOLD = 4;
/** The node that records one short of that, of everything. */
export const NARROW_NODE = "narrow";
/** The node that records exactly it, of everything. */
export const WIDE_NODE = "wide";
/** The node whose reading is a long list of uniform rows and nothing else. */
export const DENSE_NODE = "dense";
/** The node held on a release nobody had published, and then for a reason this build has no wording for. */
export const ADOPTING_NODE = "adopting";
/** What it was waiting for the release of. */
export const ADOPTING_AWAITS = "sdk";
/**
 * A hold reason written by an engine newer than the app reading it.
 *
 * The engine owns that vocabulary and releases on its own schedule, so a corpus of
 * only recognised reasons can never put a reader in the state a real store will:
 * a node held by two things where the app can name one, reading as held by one.
 * This is the entry that does — and a journey asserts the app names it rather than
 * quietly drawing a hold with nothing in it.
 */
export const UNREAD_HOLD_KIND = "budget";
/** How many of them: comfortably more than a screen's worth at any supported size. */
export const DENSE_RECORDS = 40;

/** The node the live run's scheduler held behind other work before dispatching it. */
export const QUEUE_BEHIND_NODE = "remote-open";
/**
 * What was ahead of it each time the engine wrote a hold for it.
 *
 * A hold is written when it begins and again whenever what holds the node
 * *changes*, so three nodes finishing one at a time are three records naming three
 * shrinking sets — which is the shape the timeline draws as successive spans.
 */
export const QUEUE_AHEAD = [
  ["foundation", "dashboard", "local-direct"],
  ["dashboard", "local-direct"],
  ["local-direct"],
];
/** The node held for reasons that are not concurrency, and never released. */
export const QUEUE_HELD_NODE = "queued";
/** The decision point holding that node's subtree, as the engine spells one. */
export const QUEUE_DECISION_REFERENCE = "surface:1";
/** A node the run has said nothing at all about, which is not the same state. */
export const QUEUE_QUIET_NODE = "followup";

/** The change request the live run's first node published. */
export const FOUNDATION_PR = "https://example.invalid/changes/12";
/** The commit it merged as. No url beside it: the host owns that and records none. */
export const FOUNDATION_COMMIT = "5f3c8a1204e7b96d3fa8c05e17d2b649a08c7e31";
/** The change request the node behind the host's checks left open. */
export const REMOTE_OPEN_PR = "https://example.invalid/changes/13";
/**
 * A kind written by a producer newer than the app reading it.
 *
 * A store of only recognised kinds can never put a reader in the state a real one
 * routinely does, so this is the record that does: `onevcs` reclaiming a worktree,
 * spelled with words no category rule names. Published in the facts below because a
 * journey asserts what the app draws for it.
 */
export const UNFILED_KIND = "worktree-pruned";

/**
 * The host's own observer binding, raising surfaces under kinds of its own and
 * applying edits under an author of its own.
 *
 * Surface kinds and channel authors are open words in the engine: it declares and
 * acts on `check-in` and `finding`, raises `edit-applied` when an author other than
 * the planner applies an edit, and relays every other well-formed kind a host
 * defines unchanged; an author is whatever the launch's bus configuration declared.
 * So this is a word naming no member, no persona and no built-in kind, and what the
 * journey over it proves is that the app draws a surface or an edit it has never
 * heard of the way it draws every other — never that one host's words are on a
 * list. Published in the facts below because the journey asserts what was drawn.
 */
export const SENTINEL_AUTHOR = "sentinel";
/** The non-blocking kind that binding raises, and what it said. */
export const SENTINEL_KIND = "sentinel";
export const SENTINEL_MESSAGE = "the gate went red twice on the same hunk";
/** The blocking kind it raises, and what it asked. */
export const SENTINEL_LOST_KIND = "sentinel-lost";
export const SENTINEL_LOST_MESSAGE =
  "the sentinel stopped answering; park the node or carry on?";
/** The engine's own report of that author's applied edit. */
export const EDIT_APPLIED_MESSAGE = `${SENTINEL_AUTHOR} applied an edit: amend local-direct`;

/**
 * The release the foundation node's landed work went out in.
 *
 * Recorded with **no node label at all**, exactly as `onevcs` records one: a
 * release is observed long after the dispatch that produced the work has settled
 * and outside any session of it, so what joins it to the node is
 * {@link FOUNDATION_COMMIT} and nothing else.
 */
export const FOUNDATION_RELEASE_VERSION = "0.13.0";
/** What that release published. */
export const FOUNDATION_RELEASE_TARGET = "crate";
/** The sibling the foundation node was held on before it could start. */
export const RELEASE_DEP_IDENTITY = "github.com/example/sdk";
/** The version of it the node was waiting for, on both of its targets. */
export const RELEASE_DEP_VERSION = "1.4.0";
/** The commit that release carried, which is not this run's own merge. */
export const RELEASE_DEP_COMMIT = "0f1e2d3c4b5a69788796a5b4c3d2e1f001122334";
/** What a person had to go and do before the node's second wait could clear. */
export const HUMAN_RELEASE_ACTION =
  "publish the npm wrapper from the tagged release";
/** Who said they had done it. */
export const HUMAN_RELEASE_ACTOR = "a-recording-host";
/**
 * The third target the node was held on, whose human step the run recorded no
 * action for — the wait a reader must still be able to tell needs a person.
 */
export const RELEASE_UNSPOKEN_TARGET = "wheel";

/** The identity every publication of this fixture queues on. */
const IDENTITY = "github.com/example/repo";
/** The command `onevcs` records for the gate that is git's own hook. */
const PRE_PUSH_COMMAND = "the repository's pre-push hook";

/** The launching sessions behind the runs, never served raw. */
const CODEX_SESSION = "codex-top-session";
const CLAUDE_SESSION = "claude-code-top-session";

/** The agent-graph sessions the live run's dashboard node dispatched. */
export const WORKER_SESSION = "engineer-dashboard";
/** The session the run's first node's dispatch ran under. */
export const FOUNDATION_SESSION = "3f9a1c2e-0b77-4d21-9a6e-5c8f0a1b2c3d";
/** The judge over that dispatch: the worker's own word under the judge transport. */
export const JUDGE_SESSION = "you-are-a-strict-careful-evaluator";
/** The lint member's session: the `llmlint` member the host's graph declares. */
export const LINT_SESSION = "llmlint-dashboard";
export const CHECK_IN_SESSION = "5d2e4f18-9c3a-4b66-82bb-7e4f3a1c8d25";
/** The run's own driving session, recorded at no node. */
export const ORCHESTRATOR_SESSION = "1b7c5a90-2d4e-4f11-93cc-8f5a2b0d9e36";
/** The run's own check-in, recorded beside it at no node either. */
export const RUN_CHECK_IN_SESSION = "9f2a6b31-7c48-4d09-a5ee-3b1d8e6f4a52";
/** The session the node with no out-of-band turn control is talking in. */
export const ORPHAN_SESSION = "4d0f6b32-8c15-4a09-b2ee-7f1c3d5a6e28";

/**
 * The two planner notes the live run carries, and what the run made of each.
 *
 * The words are the producing libraries' own: `oneagentgraph` writes the reason a
 * delivery did not land onto the `turn-interrupted` it publishes for every attempt,
 * and `onepipeline` records where the note actually went as the `delivery` on the
 * `context-added` operation its `edit-committed` compiled.
 */
export const LIVE_NOTE = "check the transcript pane at phone width too";
export const DEFERRED_NOTE = "measure the cold start too";
export const NO_CONTROL_REASON =
  "the member's run has no out-of-band turn control to serve the request";

/** The verification log one node left behind, and one that was swept. */
export const GATE_ARTIFACT = "artifact-foundation-gate";
export const MISSING_ARTIFACT = "artifact-swept-gate";
/** The pre-push hook's own log, and the log the host's failing check stored. */
export const HOOK_ARTIFACT = "artifact-remote-open-hook";
export const CHECK_ARTIFACT = "artifact-published-smoke";
/** The report the foundation node's member settled with. */
export const REPORT_ARTIFACT = "report-a-recording-host-dag-ui-live";
/**
 * A settlement naming a report this run kept no copy of.
 *
 * Named for the member rather than for a stream, because this fixture writes one
 * merged stream where a real run has one per producing process.
 */
export const UNRETAINED_REPORT = "report-missing-artifact-worker";

/**
 * The oneharness invocation the dashboard node's worker made.
 *
 * Its bytes are the one thing not under the run (`src/AGENTS.md`), so this
 * fixture writes them somewhere else entirely and points at that. The id is the
 * history record's own, which is what the pointer names it by.
 */
export const HARNESS_SESSION_ARTIFACT = "01a00d0f-c094-7660-b26c-8a53baaf9c3b";
/**
 * An invocation the store no longer holds: the pointer names the store this
 * fixture wrote and a history id no record in it carries.
 */
export const SWEPT_HARNESS_SESSION = "01a00d0f-c094-7660-b26c-000000000000";
/**
 * Two ids no route can be asked for. The envelope constrains none of an id's
 * characters, so one carrying a separator is a reference a reader is still shown
 * and a request nothing may be turned into.
 */
export const UNASKABLE_REPORT = "report/local-direct/worker";
export const UNASKABLE_HARNESS_SESSION = "01a00d0f/c094/7660/b26c/1";
/** What that conversation ended on, which is what an operator opens it to read. */
export const HARNESS_SESSION_TEXT =
  "wired the dashboard to the read API and left the rail alone";
/** The project layer of the store, as oneharness slugs a project directory. */
const HARNESS_PROJECT = "tmp-dag-ui-e2e-project";
/** The session file inside it, as oneharness names one: name, instant, pid. */
const HARNESS_SESSION_FILE = "engineer-dashboard-20260817T001158Z-3163805";
/** The directory the harness ran in, which every record and pointer line names. */
const HARNESS_CWD = "/tmp/dag-ui-e2e/project";
/**
 * The live run's observer session, and the sibling run's one worker: two more
 * sessions the store holds, each named by a pointer line and nothing else — no
 * envelope relays them, which is what the agents listing exists to show.
 */
const OBSERVER_SESSION_FILE = "monitor-20260817T001100Z-3163800";
export const OBSERVER_HISTORY_ID = "01a00d0f-c094-7660-b26c-8a53baaf9c00";
const SIBLING_SESSION_FILE = "worker-sibling-20260817T000500Z-3163700";
export const SIBLING_HISTORY_ID = "01a00d0f-c094-7660-b26c-8a53baaf9c01";
/** What the sibling's worker said, which opening its entry on the project page reads. */
export const SIBLING_SESSION_TEXT = "ran beside the dashboard work and settled";
/**
 * The live run's review-reply drafting of the dashboard's first attempt: a
 * session the pointer names and the agents listing groups under its own scope.
 */
const REPLIER_SESSION_FILE = "replier-dashboard-20260817T001200Z-3163810";
const REPLIER_HISTORY_ID = "01a00d0f-c094-7660-b26c-8a53baaf9c02";

/**
 * One oneharness history record, in the line format that library writes.
 *
 * This is the second place in the repository that spells another crate's file
 * format, and for the same reason `retainReport` above spells the first: a
 * `.mjs` fixture cannot link the crate that owns it. What holds the two together
 * is the Rust side — `tests/support/harness_history.rs` writes this store through
 * `oneharness_core`'s own `HistoryWriter` and `tests/e2e/server.rs` reads it back
 * through the served route — plus the journey below, which stops finding this
 * conversation the moment either side moves.
 */
function harnessSessionRecord(
  historyId = HARNESS_SESSION_ARTIFACT,
  session = HARNESS_SESSION_FILE,
  text = HARNESS_SESSION_TEXT,
  recordedAt = "2026-08-17T00:11:58Z",
  finishedAt = null,
) {
  return `${JSON.stringify({
    type: "run",
    schema_version: "1.1",
    history_id: historyId,
    session,
    name: session.replace(/-\d{8}T\d{6}Z-\d+$/u, ""),
    project: HARNESS_CWD,
    timestamp: recordedAt,
    harness: "claude-code",
    variant: "alternate",
    harness_id: "claude-code:alternate",
    model: "a-model",
    prompt: "wire the dashboard to the read API",
    permission_mode: "default",
    status: "ok",
    exit_code: 0,
    duration_ms:
      finishedAt === null
        ? 4200
        : Date.parse(finishedAt) - Date.parse(recordedAt),
    ...(finishedAt === null
      ? {}
      : {
          started_at: recordedAt,
          model_ms: Date.parse(finishedAt) - Date.parse(recordedAt),
          tool_ms: 0,
        }),
    finished_at: finishedAt,
    text,
    text_source: "json:result",
    usage: {
      input_tokens: 1200,
      output_tokens: 340,
      cache_read_tokens: 800,
      cache_write_tokens: 120,
      cost_usd: 0.42,
    },
    session_id: "54e7ad34-ce6d-4979-8b4d-531b88026e15",
    failure_kind: null,
  })}\n`;
}

/**
 * Write that store beside the runs root rather than inside it.
 *
 * Beside, because that is where it really is: oneharness keeps its history under
 * the operator's own state directory and no run owns it. Returning the directory
 * is what lets the pointer name it — the reader takes the store from the record
 * and has no configuration of its own for it.
 */
function writeHarnessHistory(root) {
  const dir = join(root, "..", "oneharness-history");
  mkdirSync(join(dir, HARNESS_PROJECT), { recursive: true });
  const path = join(dir, HARNESS_PROJECT, `${HARNESS_SESSION_FILE}.jsonl`);
  writeFileSync(path, harnessSessionRecord());
  for (const [id, session, text] of [
    [OBSERVER_HISTORY_ID, OBSERVER_SESSION_FILE, "nothing has been quiet"],
    [SIBLING_HISTORY_ID, SIBLING_SESSION_FILE, SIBLING_SESSION_TEXT],
  ]) {
    writeFileSync(
      join(dir, HARNESS_PROJECT, `${session}.jsonl`),
      harnessSessionRecord(id, session, text),
    );
  }
  return { dir, bytes: readFileSync(path).length };
}

/**
 * One line of a run's pointer file, in the shape `oneharness-core`'s
 * `HistoryPointer` writes and its reader re-checks: the store, the project slug,
 * the session stem and the file they compose into, the session's name and
 * working directory, the harness identity in both spellings, when the harness
 * run began, and the labels the engine stamped the launch with.
 *
 * The third place this repository spells another crate's line format, for the
 * reason `harnessSessionRecord` gives; what holds it is the Rust side, where
 * `tests/support/fixture_run.rs` builds the same line through that crate's own
 * constructors and `tests/e2e/server.rs` reads a writer's own back. A line the
 * reader refuses is counted as skipped, which the journey over this file holds
 * to zero.
 */
function pointerLine(store, session, historyId, harnessId, started, labels) {
  const [harness, variant] = harnessId.split(":");
  return `${JSON.stringify({
    schema_version: "1.0",
    history_id: historyId,
    history_dir: store,
    history_project: HARNESS_PROJECT,
    history_session: session,
    history_file: join(store, HARNESS_PROJECT, `${session}.jsonl`),
    name: session.replace(/-\d{8}T\d{6}Z-\d+$/u, ""),
    project: HARNESS_CWD,
    harness,
    ...(variant === undefined ? {} : { variant }),
    harness_id: harnessId,
    started,
    labels,
  })}\n`;
}

/**
 * The labels the engine stamps on a launch under `runId`, key by key as its
 * `compose_labels` renders them: the run, the project, the scope, and for a
 * node's dispatch the node and the attempt — with the repository's own `role`
 * surviving beside them.
 */
function agentLabels(runId, scope, node, attempt) {
  return {
    ...(node === undefined
      ? {}
      : { "onepipeline.attempt": String(attempt), "onepipeline.node": node }),
    "onepipeline.project": projectOf(runId),
    "onepipeline.run_id": runId,
    "onepipeline.scope": scope,
    role: "engineer",
  };
}

/**
 * The run's pointer file, `oneharness-sessions.jsonl` under its root: one line
 * per harness run every oneharness under the run's launches began, which is
 * the whole of what the agents routes read. Written beside the run's journal
 * because that is where the engine has every launch write it.
 */
function writePointerFile(dir, lines) {
  writeFileSync(join(dir, "oneharness-sessions.jsonl"), lines.join(""));
}

/**
 * That report, as onejudge writes one: a ruling per acceptance criterion, the
 * follow-ups the worker surfaced, and why the member stopped.
 *
 * Longer than one screen on purpose — a real one is a transcript's worth of
 * verdicts — so the panel's bounded reading and the control that opens the rest
 * are driven by a document that really needs them.
 */
const FOUNDATION_REPORT = `${JSON.stringify(
  {
    schema_version: 8,
    control: null,
    verdicts: [
      {
        criterion: "the shared contracts are published",
        met: true,
        reason: "the earliest ruling this report recorded",
      },
      ...Array.from({ length: 60 }, (_, index) => ({
        criterion: `the route table answers request ${index}`,
        met: true,
        reason: "the contract tests cover it end to end",
      })),
      {
        criterion: "the follow-ups are surfaced",
        met: true,
        reason: "the last ruling this report recorded",
      },
    ],
    follow_ups: ["the gate logs onevcs stores are retained by nothing"],
    stopped_because: "every acceptance criterion was met",
  },
  null,
  2,
)}\n`;

/**
 * The instant this whole corpus is written relative to.
 *
 * Wall clock by default, which is what the browser journeys want: a run stamped a
 * few minutes before the read is a run the server reads as driven, and the journeys
 * assert against readings — "3 minutes ago", a driver that has not gone quiet — that
 * are only true of a corpus written just now.
 *
 * `DAG_UI_FIXTURE_NOW` replaces it with a named instant, and that is what the
 * screenshot tier sets. A capture screencomp gates on the content hash of has to be
 * byte-identical between two runs of one build, and every stamp below reaching the
 * browser through a real read means the wall clock is in the pixels: a relative
 * reading, a clock time, the width of a plotted segment. Naming the instant takes the
 * host's clock out of all three. `apps/dag-ui-e2e/capture-clock.ts` holds the instant
 * the tier names and why it is the one it is; nothing here chooses it.
 */
const CORPUS_NOW = (() => {
  const named = process.env.DAG_UI_FIXTURE_NOW;
  if (named === undefined) return Date.now();
  const parsed = Date.parse(named);
  if (!Number.isFinite(parsed)) {
    throw new Error(
      `DAG_UI_FIXTURE_NOW must be an instant Date.parse reads, not '${named}'`,
    );
  }
  return parsed;
})();

/** This corpus's own "now", so nothing below reads the host's clock directly. */
const now = () => CORPUS_NOW;

/**
 * How long before that instant the settled runs were recorded.
 *
 * An age rather than a calendar date, because the whole corpus has to move together:
 * a settled run pinned to a fixed date and a live run stamped from `now` drift apart
 * by a day for every day that passes, and under the named instant above they would
 * land decades apart — which the run list would show as an age in years and the
 * column formatter would spell with the year attached. Two months is what puts these
 * runs in the same year as the live one and still plainly behind it.
 */
const HISTORIC_AGE_MS = 59 * 24 * 60 * 60 * 1000;

/** The clock every recorded run but the live one is stamped from. */
const HISTORIC = now() - HISTORIC_AGE_MS;

const stamp = (millis) => new Date(millis).toISOString();

function writeJson(path, value) {
  writeFileSync(path, `${JSON.stringify(value, null, 2)}\n`);
}

/** Which project each run belongs to, or none. */
function projectOf(runId) {
  switch (runId) {
    case LIVE_RUN:
    case SIBLING_RUN:
    case BUSY_RUN:
    case NAMED_RUN:
      return OBSERVATORY_PROJECT;
    case HISTORY_RUN:
    case OUTCOMES_RUN:
    case AWAITING_RUN:
    case LEGACY_RUN:
      return ARCHIVE_PROJECT;
    // The adoptable run names no project: a driver writes a run's settlement
    // back to the project store it was launched from, and this fixture has no
    // store for it to write to — every attempt would be a surface on the run.
    case SUPERVISED_RUN:
    case ELSEWHERE_RUN:
      return SUPERVISION_PROJECT;
    default:
      return LAUNCHED_RUNS.find((run) => run.id === runId)?.project;
  }
}

/** One launch record, in the shape the SDK's `LaunchRecord` deserializes. */
function launch(runId, launcher, session, startedAt, pid) {
  const project = projectOf(runId);
  return {
    run_id: runId,
    // The project the plan came from, where the run was launched against one;
    // omitted where it was not, as the SDK omits it, which is what puts the run
    // under the `(no project)` group.
    ...(project === undefined ? {} : { project }),
    plan: "plan.json",
    graph: "graphs/dag-scope.yaml",
    launcher,
    session,
    pid,
    // A pid recorded on another host means nothing here, which is what keeps the
    // liveness verdict off whichever machine happens to run the browser tier.
    host: "a-recording-host",
    started_at: startedAt,
    heartbeat_interval: 1800,
    adoptions: 0,
  };
}

/**
 * A journal being written, one appended line at a time.
 *
 * The sequence is per stream and the merge order is `(ts, stream, seq)`, so a
 * journey that appends later events keeps counting from what the file already holds
 * rather than restarting and colliding with what it is extending.
 */
class Journal {
  constructor(dir, stream, startMillis) {
    this.path = join(dir, "events.jsonl");
    this.stream = stream;
    this.at = startMillis;
    this.lines = [];
    this.turns = new Map();
  }

  /** Move the clock on before the next event, in seconds. */
  advance(seconds) {
    this.at += seconds * 1000;
    return this;
  }

  /**
   * The next turn number for one session, which the producer counts per session
   * and 1-based.
   *
   * The number is what joins a turn's records to each other — its instruction, its
   * words, its cost — so two turns of one session must never share one.
   */
  nextTurn(session) {
    const next = (this.turns.get(session) ?? 0) + 1;
    this.turns.set(session, next);
    return next;
  }

  emit(source, kind, labels, payload = {}, artifacts = []) {
    this.lines.push(
      JSON.stringify({
        v: 1,
        ts: stamp(this.at),
        stream: this.stream,
        // Past any records held back from the file, which keep their own.
        seq: this.lines.length + (this.held ?? 0),
        source,
        kind,
        labels,
        payload,
        artifacts,
      }),
    );
    return this;
  }

  write() {
    writeFileSync(this.path, `${this.lines.join("\n")}\n`);
  }

  /**
   * Several streams as one store, in the order the SDK's own reader merges them:
   * `(ts, stream, seq)`. A graph run writes on a stream of its own, so a run whose
   * observer graph and node graph both relayed is two journals merged into one.
   */
  static writeMerged(path, journals) {
    const lines = journals.flatMap((journal) =>
      journal.lines.map((line, seq) => ({
        line,
        key: [JSON.parse(line).ts, journal.stream, seq],
      })),
    );
    lines.sort((left, right) =>
      left.key[0] === right.key[0]
        ? left.key[1] === right.key[1]
          ? left.key[2] - right.key[2]
          : left.key[1] < right.key[1]
            ? -1
            : 1
        : left.key[0] < right.key[0]
          ? -1
          : 1,
    );
    writeFileSync(path, `${lines.map(({ line }) => line).join("\n")}\n`);
  }
}

/**
 * Append one event to a journal an already-running server is serving.
 *
 * Appended, never rewritten, because that is how the engine writes a journal and
 * the server reads it on the change notification the write itself raises.
 * Rewriting the file whole truncates it first, so a read woken by that truncation
 * serves the run as having recorded nothing at all — a state no real run passes
 * through — and the view, told the node has no timeline, puts away the detail it
 * had open and reopens it at its beginning.
 */
function appendEvent(dir, source, kind, labels, payload = {}) {
  const path = join(dir, "events.jsonl");
  const existing = readFileSync(path, "utf8");
  const records = existing.split("\n").filter(Boolean);
  const seq = records.length;
  // Never stamped before the record it follows, as no writer appending to a
  // journal stamps one: a run whose last steps are timed a little past the
  // corpus's "now" would otherwise take a record that moves nothing it shows.
  const last = records.length
    ? Date.parse(JSON.parse(records[records.length - 1]).ts)
    : Number.NEGATIVE_INFINITY;
  const line = JSON.stringify({
    v: 1,
    ts: stamp(Math.max(now(), last + 1)),
    stream: `a-recording-host-${labels.run_id}`,
    seq,
    source,
    kind,
    labels,
    payload,
    artifacts: [],
  });
  // Through the one fixture writer, which leaves the append receipt the
  // engine's own writer would.
  appendLines(path, [line]);
}

/**
 * The run's own copy of one settlement's report, where the engine keeps it.
 *
 * `onepipeline` copies a member's report into the run as it ingests the
 * settlement and derives the name from that envelope — its stream and its
 * sequence — which is `RunPaths::report_for`, and the same derivation the read
 * API resolves the artifact through. This is the one place in the repository
 * that spells it, because a `.mjs` fixture cannot link the crate that owns it:
 * what holds the two sides together is the Rust round trip in
 * `tests/e2e/server.rs`, which writes through the published `report::retain` and
 * reads back through the served route, and the journey below, which stops
 * finding this report the moment either side moves.
 */
function retainReport(dir, stream, seq, report) {
  mkdirSync(join(dir, "reports"), { recursive: true });
  writeFileSync(join(dir, "reports", `${stream}-${seq}.json`), report);
}

function runDir(root, runId) {
  const dir = join(root, runId);
  mkdirSync(dir, { recursive: true });
  return dir;
}

/**
 * Record that one graph run declared `members`, as `oneagentgraph` records it.
 *
 * `graphRun` is the id that library minted for the run, which is the **stream**
 * every envelope it relayed carries — so a run written on one stream here is one
 * graph run to the server, and the words below are the whole of what says which
 * members it had. The shape is that library's own `record.json`, spelled here
 * because a `.mjs` fixture cannot link the crate that owns it; what holds the two
 * together is the served API, which refuses a record it cannot read and then serves
 * every session with no role, which the lane journeys stop finding.
 */
function declareGraph(root, graphRun, members) {
  const dir = join(graphRecordsFor(root), graphRun);
  mkdirSync(dir, { recursive: true });
  writeJson(join(dir, "record.json"), {
    schema_version: 3,
    run_id: graphRun,
    graph: "graphs/a-graph.yaml",
    name: graphRun,
    started_ms: HISTORIC,
    members: {},
    declared_members: members,
    refs: [],
    events_path: join(dir, "events.jsonl"),
  });
}

/** The stream every record of `runId` is written on, and so its graph run's id. */
function streamOf(runId) {
  return `a-recording-host-${runId}`;
}

/**
 * The live run's plan: one node per renderable state and kind.
 *
 * `dashboard` names a prerequisite in another run — a cross-DAG reference the graph
 * accepts and has no node to draw to — and the three gates below the failure are
 * *derived* rather than recorded, which is the half of the read model a plan with only
 * settled nodes never exercises.
 */
const LIVE_TASKS = [
  {
    id: "foundation",
    persona: "worker",
    task: "## What\nPrepare the shared contracts.\n\n## Acceptance criteria\nThe contract tests pass",
    repo: "example/repo",
    branch: "feature/foundation",
    base_branch: "main",
    title: "Prepare shared contracts",
    steps: [
      { id: "build", persona: "worker", task: "## What\nBuild and verify." },
      { id: "hand-over", kind: "human", task: "Hand the work over." },
    ],
  },
  {
    id: "local-direct",
    persona: "worker",
    task: "## What\nPublish directly from a local-first workflow.\n\n## Acceptance criteria\nThe commit reaches main",
  },
  {
    id: "remote-open",
    persona: "worker",
    task: "## What\nPublish an open change request.\n\n## Acceptance criteria\nThe branch and change request are visible",
  },
  {
    id: "missing-artifact",
    persona: "worker",
    task: "## What\nInspect a no-longer-readable verification artifact.\n\n## Acceptance criteria\nThe missing artifact is stated honestly",
  },
  {
    id: "dashboard",
    persona: "worker",
    deps: ["foundation", `run:${HISTORY_RUN}#archive`],
    task: "## What\nBuild the live dashboard.\n\n## Acceptance criteria\nUsers can inspect transcripts",
    context: "the reviewer asked for a changelog entry",
    max_turns: 12,
  },
  {
    id: "publish",
    persona: "pr-author",
    deps: ["dashboard"],
    task: "## What\nPublish the dashboard.\n\n## Acceptance criteria\nThe release is reachable",
  },
  {
    id: "approval",
    kind: "human",
    deps: ["publish"],
    task: "Wait for release approval.",
  },
  {
    id: "queued",
    persona: "worker",
    deps: ["approval"],
    task: "## What\nStart the queued follow-up.\n\n## Acceptance criteria\nThe follow-up starts",
  },
  {
    id: "abandoned",
    persona: "worker",
    deps: ["publish"],
    task: "## What\nClean up after the publish.\n\n## Acceptance criteria\nCleanup runs",
  },
  {
    id: "followup",
    persona: "worker",
    deps: ["dashboard"],
    task: "## What\nFollow the dashboard up.\n\n## Acceptance criteria\nThe follow-up lands",
  },
  {
    id: "obsolete",
    persona: "worker",
    task: "## What\nRetire the obsolete work.\n\n## Acceptance criteria\nThe work is cancelled",
  },
];

const livePlan = () => ({
  schema_version: 2,
  goal: { text: "Observe the live DAG safely" },
  name: "observe-live-run",
  concurrency: 3,
  tasks: LIVE_TASKS,
});

/**
 * One agent-graph turn, as the merged store relays one.
 *
 * Two records, because that is what `oneagentgraph` publishes: the turn opening
 * with the message it is answering, and the party's own words for it as they
 * arrive. A live dispatch has no report to read, so these are the whole of what
 * the app can show of one.
 */
function turn(
  journal,
  node,
  session,
  persona,
  message,
  model = "a-model",
  instruction = "Carry on with the plan.",
) {
  relayTurn(
    journal,
    { run_id: journal.runId, node, persona, session },
    session,
    instruction,
    message,
    model,
  );
}

/**
 * The two records one turn publishes, under labels the caller owns.
 *
 * The turn number is the join between them and is counted per session, which is
 * how the producer counts one.
 */
function relayTurn(
  journal,
  labels,
  session,
  instruction,
  message,
  model = "a-model",
) {
  const numbered = journal.nextTurn(session);
  journal.emit("agentgraph", "turn-started", labels, {
    turn: numbered,
    role: "assistant",
    instruction,
    started_at: stamp(journal.at),
    model,
  });
  journal.emit("agentgraph", "turn-message", labels, {
    turn: numbered,
    role: "assistant",
    text: message,
  });
}

function writeLiveRun(root, checkOrigin) {
  const dir = runDir(root, LIVE_RUN);
  mkdirSync(join(dir, "artifacts"), { recursive: true });
  // The oneharness store this run's worker wrote its conversation into. Outside
  // the run, and named by the record rather than by any setting of this server's.
  const harnessHistory = writeHarnessHistory(root);
  const plan = livePlan();
  writeJson(join(dir, "plan.json"), plan);

  // Stamped from the wall clock: the graph timeline plots the whole run on one
  // range, and a run pinned to a fixed calendar date stretches that range across the
  // days between it and now, collapsing every node to a hairline at one edge. Close
  // enough to now that the plotted range is mostly the run: it ends at the server's
  // `observed_at`, so dead time before the read is dead width every segment in every
  // row is squeezed into.
  const start = now() - 3 * 60 * 1000;
  writeJson(
    join(dir, "launch.json"),
    launch(LIVE_RUN, "codex", CODEX_SESSION, stamp(start), 4242),
  );

  const journal = new Journal(dir, streamOf(LIVE_RUN), start);
  journal.runId = LIVE_RUN;
  declareGraph(root, journal.stream, HOST_MEMBERS);
  const run = { run_id: LIVE_RUN };
  journal.emit("pipeline", "run-started", run, { plan });

  // The run's own driving session, opened well after the run started and before
  // the first node was dispatched: the stretch before it is silence the plot has to
  // draw, and a hairline of it is a segment nobody can read or reach. It is the
  // observer graph's `monitor` member, stamped as that library stamps it, and it
  // is served under that word.
  journal.advance(12);
  relayTurn(
    journal,
    {
      run_id: LIVE_RUN,
      member: "monitor",
      persona: "monitor",
      session: ORCHESTRATOR_SESSION,
    },
    ORCHESTRATOR_SESSION,
    "Carry on with the plan.",
    "Coordinating the execution frontier",
    "a-model",
  );
  // Held before it could start: this node needs the *released* sibling rather
  // than the work in it. Two entries, because the two waits are not the same
  // wait — the crate publishes itself and the npm wrapper needs a person, and
  // only the second carries the action somebody has to be told about.
  journal.advance(2).emit(
    "pipeline",
    "release-wait",
    { ...run, node: "foundation" },
    {
      node: "foundation",
      awaiting: [
        {
          dep: "sdk",
          identity: RELEASE_DEP_IDENTITY,
          target: "crate",
          style: "automated",
          since: stamp(journal.at),
          waited_seconds: 42,
          last_answer: "not-released",
        },
        {
          dep: "sdk",
          identity: RELEASE_DEP_IDENTITY,
          target: "npm",
          style: "human-step",
          action: HUMAN_RELEASE_ACTION,
          since: stamp(journal.at),
          waited_seconds: 42,
          last_answer: "awaiting-human-step",
        },
        {
          // The third is the same human step written by a producer that had no
          // action text to record for it: `action` is optional on the wire, and
          // a rule can name a person without naming what they do. A reader still
          // has to be told this one needs somebody, which is the whole reason it
          // is here rather than only in the schema.
          dep: "sdk",
          identity: RELEASE_DEP_IDENTITY,
          target: RELEASE_UNSPOKEN_TARGET,
          style: "human-step",
          since: stamp(journal.at),
          waited_seconds: 42,
          last_answer: "awaiting-human-step",
        },
      ],
    },
  );
  // The automated half answers itself. Neither `onevcs` record carries a node:
  // the release is the sibling's, and no session of this run is open on it.
  journal.advance(1).emit("vcs", "release-probed", run, {
    identity: RELEASE_DEP_IDENTITY,
    target: "crate",
    form: "registry-index",
    outcome: "released",
    version: RELEASE_DEP_VERSION,
    elapsed_ms: 412,
  });
  journal.emit("vcs", "release-observed", run, {
    identity: RELEASE_DEP_IDENTITY,
    target: "crate",
    style: "automated",
    version: RELEASE_DEP_VERSION,
    landing_commit: RELEASE_DEP_COMMIT,
  });
  journal.emit(
    "pipeline",
    "release-arrived",
    { ...run, node: "foundation" },
    {
      node: "foundation",
      dep: "sdk",
      identity: RELEASE_DEP_IDENTITY,
      target: "crate",
      style: "automated",
      version: RELEASE_DEP_VERSION,
    },
  );
  // The human half ends the only way it can: somebody did it and said so.
  journal.advance(1).emit("vcs", "release-acknowledged", run, {
    identity: RELEASE_DEP_IDENTITY,
    target: "npm",
    version: RELEASE_DEP_VERSION,
    landing_commit: RELEASE_DEP_COMMIT,
    actor: HUMAN_RELEASE_ACTOR,
    superseded: false,
  });
  journal.emit("vcs", "release-observed", run, {
    identity: RELEASE_DEP_IDENTITY,
    target: "npm",
    style: "human-step",
    version: RELEASE_DEP_VERSION,
    landing_commit: RELEASE_DEP_COMMIT,
  });
  journal.emit(
    "pipeline",
    "release-arrived",
    { ...run, node: "foundation" },
    {
      node: "foundation",
      dep: "sdk",
      identity: RELEASE_DEP_IDENTITY,
      target: "npm",
      style: "human-step",
      version: RELEASE_DEP_VERSION,
    },
  );
  // The step nobody wrote an action for is performed all the same, and observed
  // like any other: what the run did not record is what a person had to do, not
  // whether it happened.
  journal.advance(1).emit("vcs", "release-observed", run, {
    identity: RELEASE_DEP_IDENTITY,
    target: RELEASE_UNSPOKEN_TARGET,
    style: "human-step",
    version: RELEASE_DEP_VERSION,
    landing_commit: RELEASE_DEP_COMMIT,
  });
  journal.emit(
    "pipeline",
    "release-arrived",
    { ...run, node: "foundation" },
    {
      node: "foundation",
      dep: "sdk",
      identity: RELEASE_DEP_IDENTITY,
      target: RELEASE_UNSPOKEN_TARGET,
      style: "human-step",
      version: RELEASE_DEP_VERSION,
    },
  );
  // Every wait is over, so the versions go into the node's own context. Nothing
  // is running yet, so the note rides the dispatch rather than a turn.
  journal.advance(1).emit(
    "pipeline",
    "release-adopted",
    { ...run, node: "foundation" },
    {
      node: "foundation",
      delivery: "next",
      versions: [
        {
          identity: RELEASE_DEP_IDENTITY,
          target: "crate",
          version: RELEASE_DEP_VERSION,
        },
        {
          identity: RELEASE_DEP_IDENTITY,
          target: "npm",
          version: RELEASE_DEP_VERSION,
        },
        {
          identity: RELEASE_DEP_IDENTITY,
          target: RELEASE_UNSPOKEN_TARGET,
          version: RELEASE_DEP_VERSION,
        },
      ],
    },
  );
  journal.advance(1).emit("pipeline", "node-dispatched", {
    ...run,
    node: "foundation",
    persona: "worker",
  });
  // The branch this node worked on, opened and landed by `onevcs` and relayed into
  // the merged store under that library's own vocabulary — the kinds it really
  // emits, which are the recorded ends the server draws the publication between.
  journal.advance(1).emit(
    "vcs",
    "session-opened",
    { ...run, node: "foundation" },
    {
      token: "a-vcs-session-token",
      identity: IDENTITY,
      branch: "feature/foundation",
      base: "main",
      worktree: "/a/recorded/worktree",
    },
  );
  journal.advance(1);
  turn(
    journal,
    "foundation",
    FOUNDATION_SESSION,
    "worker",
    "Landed the route table",
  );
  journal
    .advance(4)
    .emit(
      "vcs",
      "push",
      { ...run, node: "foundation" },
      { branch: "feature/foundation", remote: "origin", accepted: true },
    );
  journal.advance(1).emit(
    "vcs",
    "change-opened",
    { ...run, node: "foundation" },
    {
      url: FOUNDATION_PR,
      host: "github",
      id: "12",
      base: "main",
      author: "a-recording-host",
    },
  );
  // A review of that change request answered in its threads before it merged:
  // one comment declined with a posted reply, and a drafting of the replies a
  // second comment was owed that posted nothing.
  journal.advance(1).emit(
    "pipeline",
    "review-reply-posted",
    { ...run, node: "foundation" },
    {
      comment: "review-7",
      disposition: "declined",
      url: `${FOUNDATION_PR}#discussion_r7`,
      commits: [],
    },
  );
  journal.advance(1).emit(
    "pipeline",
    "review-reply-not-drafted",
    { ...run, node: "foundation" },
    {
      comments: ["review-8"],
      ending: "failed",
      detail: "the reply drafter exited non-zero",
    },
  );
  journal
    .advance(1)
    .emit(
      "vcs",
      "change-merged",
      { ...run, node: "foundation" },
      { url: FOUNDATION_PR, sha: FOUNDATION_COMMIT },
    );
  journal.emit(
    "vcs",
    "merge-completed",
    { ...run, node: "foundation" },
    { identity: IDENTITY, sha: FOUNDATION_COMMIT, base: "main" },
  );
  // And the release that carried this node's own work, observed after the fact
  // and stamped with no node at all — which is why the served node item is joined
  // to it by the commit it landed as and never by a label.
  journal.advance(1).emit("vcs", "release-observed", run, {
    identity: IDENTITY,
    target: FOUNDATION_RELEASE_TARGET,
    style: "automated",
    version: FOUNDATION_RELEASE_VERSION,
    landing_commit: FOUNDATION_COMMIT,
  });
  // The record whose kind this build has never seen; see {@link UNFILED_KIND}.
  journal
    .advance(2)
    .emit(
      "vcs",
      UNFILED_KIND,
      { ...run, node: "foundation" },
      { worktree: "/a/recorded/worktree", reclaimed_bytes: 4096 },
    );
  // The member behind this node, settling with the report it wrote. Its sequence
  // is taken before the line is written because that is half of what names the
  // run's own copy of the report — see `retainReport`.
  const settled = journal.advance(2).lines.length;
  journal.emit(
    "agentgraph",
    "member-settled",
    { ...run, node: "foundation", member: "worker", persona: "worker" },
    {
      completed: true,
      verdict: [],
      completion_reason: null,
      // The producing library's own scratch. Displayed by nothing and opened by
      // nobody: the engine copied the document into this run as it ingested the
      // settlement, and every reader afterwards opens only that copy.
      report_path: "/a/producing/librarys/scratch/report.json",
    },
    [
      {
        id: REPORT_ARTIFACT,
        kind: "report",
        bytes: FOUNDATION_REPORT.length,
      },
    ],
  );
  // The plan gives this node a `hand-over` step of kind `human`, and this is what
  // that step records when a person does it.
  journal
    .advance(2)
    .emit(
      "pipeline",
      "human-attested",
      { ...run, node: "foundation", step: "hand-over" },
      { action: "handed the work over", actor: "a-recording-host" },
    );
  journal.advance(12).emit(
    "pipeline",
    "node-settled",
    { ...run, node: "foundation" },
    {
      status: "done",
      outcome: "merged",
      branch: "feature/foundation",
      change_url: FOUNDATION_PR,
      detail: "Gate completed successfully",
    },
    [{ id: GATE_ARTIFACT, kind: "log", bytes: 4096 }],
  );

  // Merged straight from a local workflow: no change was ever opened, so nothing
  // observed a check on it and the panel has to say so.
  journal.advance(1).emit("pipeline", "node-dispatched", {
    ...run,
    node: "local-direct",
    persona: "worker",
  });
  // Two records whose artifact ids no route can be asked for. An artifact id is
  // the producing library's own string and nothing on the envelope constrains
  // its characters, so one carrying a separator reaches a reader as the
  // reference it is — and the panel has to *state* it rather than turn it into a
  // request for some other route. Both kinds that fetch are driven, because a
  // guard that only one of them keeps is a guard the other has already lost.
  journal.advance(1).emit(
    "agentgraph",
    "member-settled",
    { ...run, node: "local-direct", member: "worker", persona: "worker" },
    {
      completed: true,
      verdict: [],
      completion_reason: null,
      report_path: "/a/producing/librarys/scratch/report.json",
    },
    [{ id: UNASKABLE_REPORT, kind: "report", bytes: 24 }],
  );
  journal.advance(1).emit(
    "agentgraph",
    "oneharness-session",
    { ...run, node: "local-direct", member: "worker", persona: "worker" },
    {
      role: "agent",
      turn: 1,
      identity: "claude-code:alternate",
      history_id: UNASKABLE_HARNESS_SESSION,
      history_dir: harnessHistory.dir,
      history_project: HARNESS_PROJECT,
      history_session: HARNESS_SESSION_FILE,
    },
    [{ id: UNASKABLE_HARNESS_SESSION, kind: "oneharness_session", bytes: 0 }],
  );
  // A host's observer binding raised two surfaces about this node under kinds of
  // its own — one that held the node's dependents until the planner answered it,
  // one that did not — and self-applied an edit under its own author, which the
  // engine reported back as an `edit-applied` surface naming that author. Every
  // one of them is a word the app has never heard of.
  journal.advance(1).emit(
    "pipeline",
    "planner-surface-queued",
    { ...run, node: "local-direct" },
    {
      kind: SENTINEL_KIND,
      message: SENTINEL_MESSAGE,
      source: SENTINEL_AUTHOR,
      blocking: false,
    },
  );
  journal.advance(1).emit(
    "pipeline",
    "planner-surfaced",
    { ...run, node: "local-direct" },
    {
      kind: SENTINEL_KIND,
      message: SENTINEL_MESSAGE,
      source: SENTINEL_AUTHOR,
      blocking: false,
      queued_at: journal.at,
    },
  );
  journal.advance(1).emit(
    "pipeline",
    "planner-surface-queued",
    { ...run, node: "local-direct" },
    {
      kind: SENTINEL_LOST_KIND,
      message: SENTINEL_LOST_MESSAGE,
      source: SENTINEL_AUTHOR,
      blocking: true,
    },
  );
  journal.advance(1).emit(
    "pipeline",
    "planner-surfaced",
    { ...run, node: "local-direct" },
    {
      kind: SENTINEL_LOST_KIND,
      message: SENTINEL_LOST_MESSAGE,
      source: SENTINEL_AUTHOR,
      blocking: true,
      queued_at: journal.at,
    },
  );
  journal.advance(1).emit(
    "pipeline",
    "edit-committed",
    { ...run, node: "local-direct" },
    {
      author: SENTINEL_AUTHOR,
      command: {
        op: "amend",
        id: "local-direct",
        text: "the bar is the p99, not the mean",
      },
      operations: [{ kind: "task-amended", node: "local-direct" }],
    },
  );
  journal.emit(
    "pipeline",
    "planner-surface-queued",
    { ...run, node: "local-direct" },
    {
      kind: "edit-applied",
      message: EDIT_APPLIED_MESSAGE,
      source: SENTINEL_AUTHOR,
      blocking: false,
    },
  );
  journal
    .advance(3)
    .emit(
      "pipeline",
      "node-settled",
      { ...run, node: "local-direct" },
      { status: "done", outcome: "merged", branch: "feature/local-direct" },
    );

  // Before any of it, the queue. The loop's own account of why a node it has not
  // settled is not running, written in the engine's own shape: one entry per reason
  // holding it at once under `reasons`, and what was let go under `released`. The
  // engine writes a hold when it begins and again whenever what holds the node
  // *changes*, so this node sitting behind three running nodes that finish one at a
  // time is three records naming three shrinking sets — which is what a real store
  // carries and what the timeline draws as three successive spans.
  for (const ahead of QUEUE_AHEAD) {
    journal
      .advance(2)
      .emit(
        "pipeline",
        "node-held",
        { ...run, node: QUEUE_BEHIND_NODE },
        { reasons: [{ kind: "concurrency", ahead, limit: 3 }] },
      );
  }
  journal.advance(2).emit(
    "pipeline",
    "node-unheld",
    { ...run, node: QUEUE_BEHIND_NODE },
    {
      released: [{ kind: "concurrency", ahead: QUEUE_AHEAD.at(-1), limit: 3 }],
    },
  );

  // The publication the operator's own bar is read from: the repository's pre-push
  // hook ran, the host is running the checks branch protection requires, and the
  // change is still open behind them. Every record here is one `onevcs` emits.
  journal.advance(1).emit("pipeline", "node-dispatched", {
    ...run,
    node: "remote-open",
    persona: "worker",
  });
  journal.advance(1).emit(
    "vcs",
    "session-opened",
    { ...run, node: "remote-open" },
    {
      token: "a-second-vcs-session-token",
      identity: IDENTITY,
      branch: "feature/remote-open",
      base: "main",
      worktree: "/a/recorded/worktree",
    },
  );
  journal.advance(1).emit(
    "vcs",
    "gate-started",
    { ...run, node: "remote-open" },
    {
      command: PRE_PUSH_COMMAND,
      comparison_remote: "origin",
      comparison_base: "main",
    },
  );
  journal.advance(2).emit(
    "vcs",
    "gate-verdict",
    { ...run, node: "remote-open" },
    {
      verdict: "pass",
      command: PRE_PUSH_COMMAND,
      output: "the pre-push hook accepted the branch",
      preserved_log: "/a/recorded/clone/pre-push.log",
    },
    [{ id: HOOK_ARTIFACT, kind: "log", bytes: 41 }],
  );
  journal
    .advance(1)
    .emit(
      "vcs",
      "push",
      { ...run, node: "remote-open" },
      { branch: "feature/remote-open", remote: "origin", accepted: true },
    );
  journal.advance(1).emit(
    "vcs",
    "change-opened",
    { ...run, node: "remote-open" },
    {
      url: REMOTE_OPEN_PR,
      host: "github",
      id: "13",
      base: "main",
      author: "a-recording-host",
    },
  );
  // Every transition of every check, which is what waiting on a host looks like:
  // one required check green, one still running, and an advisory one red with the
  // log that says why.
  for (const [name, required, from, status, conclusion, log] of [
    ["gate", true, null, "queued", null, undefined],
    ["gate", true, "queued", "completed", "success", undefined],
    [
      "published-smoke",
      false,
      "in_progress",
      "completed",
      "failure",
      CHECK_ARTIFACT,
    ],
    ["e2e", true, "queued", "in_progress", null, undefined],
    ["queued-check", false, null, "queued", null, undefined],
    ["skipped-check", true, "queued", "completed", "skipped", undefined],
  ]) {
    journal.advance(1).emit(
      "vcs",
      "change-check",
      { ...run, node: "remote-open" },
      {
        name,
        required,
        status,
        from_status: from,
        conclusion,
        // llmlint: ignore-block[contracts_have_one_source_or_a_drift_gate] onevcs 0.56.3 (Cargo.lock) declares no change-check payload schema to validate this fixture against. Its change-check-times golden fixes the time/conclusion names; url exercises the consumer's existing optional check-address slot, not a claim that every producer records it. Older absent/null metadata remains optional; host Check does not write the event and cannot supply a false gate.
        url: `${checkOrigin}/healthz?check=${name}`,
        // A finished check carries both of its own stamps, one still running
        // only the start — which is what its runtime so far is counted from —
        // and a queued one neither.
        ...(status === "completed"
          ? {
              started_at: stamp(journal.at - 4000),
              completed_at: stamp(journal.at),
            }
          : status === "in_progress"
            ? { started_at: stamp(journal.at - 2000) }
            : {}),
        // llmlint: ignore-end[contracts_have_one_source_or_a_drift_gate]
      },
      log === undefined ? [] : [{ id: log, kind: "log", bytes: 33 }],
    );
  }
  // The contention the merge queue met, timed by `onevcs` itself: thousands of
  // these is the normal shape, which is why the reading is a summary.
  for (const [waited, position] of [
    [1.5, 1],
    [3.25, 2],
    [7.5, 3],
  ]) {
    journal
      .advance(2)
      .emit(
        "vcs",
        "lock-wait",
        { ...run, node: "remote-open" },
        { identity: IDENTITY, elapsed: waited, queue_position: position },
      );
  }
  // The engine reading this node's own acceptance criteria off the branch it is
  // about to settle, which is the last thing it does before settling: one
  // criterion named a file and a literal, and the branch holds it. A record the
  // engine emits per criterion per settlement, so a reader meets these beside a
  // node's verdict rather than in place of it.
  journal.advance(1).emit(
    "pipeline",
    "criterion-checked",
    { ...run, node: "remote-open" },
    {
      criterion: "the published change names the branch it was cut from",
      file: "docs/contract.md",
      expected: "feature/remote-open",
      answer: "match",
    },
  );
  journal.advance(1).emit(
    "pipeline",
    "node-settled",
    { ...run, node: "remote-open" },
    {
      status: "done",
      outcome: "published",
      branch: "feature/remote-open",
      change_url: REMOTE_OPEN_PR,
    },
  );

  // A verification whose log the run recorded and something later swept: the id is
  // in the journal, and reading it finds nothing.
  journal.advance(1).emit("pipeline", "node-dispatched", {
    ...run,
    node: "missing-artifact",
    persona: "worker",
  });
  // And a member whose report the engine refused to retain, so the settlement
  // names a report the run holds no copy of. Nothing is written for it here,
  // which is exactly what that state is on disk.
  journal.advance(1).emit(
    "agentgraph",
    "member-settled",
    {
      ...run,
      node: "missing-artifact",
      member: "worker",
      persona: "worker",
    },
    {
      completed: true,
      verdict: [],
      completion_reason: null,
      report_path: "/a/producing/librarys/scratch/report.json",
    },
    [{ id: UNRETAINED_REPORT, kind: "report", bytes: 24 }],
  );
  // And an invocation whose conversation the history store no longer holds: the
  // pointer is in the journal and the record it names has been swept, which is
  // the ordinary end of a store nothing here owns or retains. Reading it has to
  // *say* so — the difference between "nothing was written down" and "something
  // was, and it is not there now" is what an operator decides where to look
  // next by.
  journal.advance(1).emit(
    "agentgraph",
    "oneharness-session",
    { ...run, node: "missing-artifact", member: "worker", persona: "worker" },
    {
      role: "agent",
      turn: 1,
      identity: "claude-code:alternate",
      history_id: SWEPT_HARNESS_SESSION,
      history_dir: harnessHistory.dir,
      history_project: HARNESS_PROJECT,
      history_session: HARNESS_SESSION_FILE,
    },
    [{ id: SWEPT_HARNESS_SESSION, kind: "oneharness_session", bytes: 0 }],
  );
  journal
    .advance(3)
    .emit(
      "pipeline",
      "node-settled",
      { ...run, node: "missing-artifact" },
      { status: "failed", detail: "log was removed before it could be read" },
      [{ id: MISSING_ARTIFACT, kind: "log", bytes: 24 }],
    );

  // The node every transcript journey opens: still running, with one session per
  // attributed role, and a step of its own that finished.
  journal.advance(2).emit("pipeline", "node-dispatched", {
    ...run,
    node: "dashboard",
    persona: "worker",
  });
  journal.advance(5);
  // Several turns each, because this is the node whose transcript the reading
  // journeys scroll: a rail short enough to fit its own region has no reading
  // position to move.
  // One session per party the dispatch ran under. The judge is the case the pair
  // exists for: the same member as the work it supervised — `worker`, the one
  // word the node graph declared for it — told apart from that work only by the
  // `judge` transport `oneagentgraph` stamps on its records, so the browser has
  // to draw it in the worker's lane and still let a reader tell which is which.
  for (const [session, member, persona, message, instruction, transport] of [
    [
      WORKER_SESSION,
      "worker",
      "worker",
      "Implementing the dashboard now",
      "Build the dashboard view.",
    ],
    [
      JUDGE_SESSION,
      "worker",
      "worker",
      "The transcript is accessible",
      "Read the transcript panel as a keyboard user would.",
      "judge",
    ],
    [
      WORKER_SESSION,
      "worker",
      "worker",
      "Wiring the run list to the read API",
      "Now wire the run list.",
    ],
    [
      CHECK_IN_SESSION,
      "check-in",
      "check-in",
      "Progress update sent",
      "Report where the node has got to.",
    ],
    [
      LINT_SESSION,
      "llmlint",
      "worker",
      "The diff reads as written",
      "Read the diff for what it says rather than what it does.",
    ],
    [
      WORKER_SESSION,
      "worker",
      "worker",
      "Rendering the node view",
      "Draw the node view next.",
    ],
    [
      JUDGE_SESSION,
      "worker",
      "worker",
      "The graph and the rail agree",
      "Check the graph against the rail.",
      "judge",
    ],
    [
      CHECK_IN_SESSION,
      "check-in",
      "check-in",
      "Second progress update sent",
      "Report again.",
    ],
  ]) {
    const numbered = journal.nextTurn(session);
    const labels = {
      ...run,
      node: "dashboard",
      member,
      persona,
      ...(transport === undefined ? {} : { role: transport }),
      session,
    };
    const startedAt = stamp(journal.at);
    journal.emit("agentgraph", "turn-started", labels, {
      turn: numbered,
      role: "assistant",
      instruction,
      started_at: startedAt,
      model: "a-model",
    });
    // What the party said while the turn ran, which is the only account of it any
    // reader has until the member settles and stores its report.
    journal.advance(1).emit("agentgraph", "turn-message", labels, {
      turn: numbered,
      role: "assistant",
      text: message,
    });
    // What that one turn consumed and the interval it ran over, keyed by the pair
    // the record that opened it carried.
    journal.advance(1).emit("agentgraph", "turn-completed", labels, {
      turn: numbered,
      role: "assistant",
      usage: {
        input_tokens: 1200,
        output_tokens: 340,
        cache_read_tokens: 800,
        cache_write_tokens: 120,
        cost_usd: 0.42,
      },
      started_at: startedAt,
      completed_at: stamp(journal.at),
    });
    journal.advance(8);
  }

  // The turn the planner redirected. It is open — a `turn-started` with nothing
  // closing it — which is what makes this node's turn one the run can address, and
  // the `turn-activity` after the interrupt is the worker doing what it was
  // redirected to do rather than what it had been doing.
  journal.advance(2).emit(
    "agentgraph",
    "turn-started",
    {
      ...run,
      node: "dashboard",
      member: "worker",
      persona: "worker",
      session: WORKER_SESSION,
    },
    { turn: 4 },
  );
  journal.advance(3).emit(
    "agentgraph",
    "turn-interrupted",
    {
      ...run,
      node: "dashboard",
      member: "worker",
      persona: "worker",
      session: WORKER_SESSION,
    },
    {
      member: "worker",
      delivered: true,
      input_bytes: Buffer.byteLength(LIVE_NOTE),
    },
  );
  journal.emit(
    "pipeline",
    "edit-committed",
    { ...run },
    {
      // `deliver` is absent because it was `auto`, which is what the SDK's own
      // `Command` omits: an edit that says nothing about delivery is exactly the
      // edit the live-edit table always described.
      command: { op: "context", id: "dashboard", note: LIVE_NOTE },
      operations: [
        {
          kind: "context-added",
          node: "dashboard",
          note: LIVE_NOTE,
          delivery: "live",
        },
      ],
    },
  );
  journal.advance(2).emit(
    "agentgraph",
    "turn-activity",
    {
      ...run,
      node: "dashboard",
      member: "worker",
      persona: "worker",
      session: WORKER_SESSION,
    },
    {
      kind: "tool_use",
      name: "Bash",
      detail: "npx playwright test --grep 'at 390x844'",
      truncated: false,
    },
  );

  // What the engine's overlay had every oneharness under this run's launches
  // append to the run's own pointer file: the observer's session, the
  // dashboard worker's — also relayed as the artifact below, so one session
  // opens from the timeline and from the agents listing to one record — and
  // the drafting of a reply to a review comment on that worker's draft.
  const relayed = journal.lines.map((line) => JSON.parse(line));
  const workerAt =
    relayed.find(
      (event) =>
        event.source === "agentgraph" &&
        event.labels.session === WORKER_SESSION,
    )?.ts ?? stamp(start);
  const observerAt =
    relayed.find(
      (event) =>
        event.source === "agentgraph" && event.labels.node === undefined,
    )?.ts ?? stamp(start);
  const replierAt = stamp(journal.at);
  for (const [id, session, text, at] of [
    [
      HARNESS_SESSION_ARTIFACT,
      HARNESS_SESSION_FILE,
      HARNESS_SESSION_TEXT,
      workerAt,
    ],
    [
      OBSERVER_HISTORY_ID,
      OBSERVER_SESSION_FILE,
      "nothing has been quiet",
      observerAt,
    ],
    [
      REPLIER_HISTORY_ID,
      REPLIER_SESSION_FILE,
      "the review reply is drafted",
      replierAt,
    ],
  ]) {
    writeFileSync(
      join(harnessHistory.dir, HARNESS_PROJECT, `${session}.jsonl`),
      harnessSessionRecord(
        id,
        session,
        text,
        at,
        id === OBSERVER_HISTORY_ID ? stamp(Date.parse(at) + 42_000) : null,
      ),
    );
  }
  harnessHistory.bytes = readFileSync(
    join(harnessHistory.dir, HARNESS_PROJECT, `${HARNESS_SESSION_FILE}.jsonl`),
  ).length;
  writePointerFile(dir, [
    pointerLine(
      harnessHistory.dir,
      OBSERVER_SESSION_FILE,
      OBSERVER_HISTORY_ID,
      "claude-code",
      observerAt,
      agentLabels(LIVE_RUN, "observer"),
    ),
    pointerLine(
      harnessHistory.dir,
      HARNESS_SESSION_FILE,
      HARNESS_SESSION_ARTIFACT,
      "claude-code:alternate",
      workerAt,
      agentLabels(LIVE_RUN, "node", "dashboard", 1),
    ),
    pointerLine(
      harnessHistory.dir,
      REPLIER_SESSION_FILE,
      REPLIER_HISTORY_ID,
      "claude-code",
      replierAt,
      agentLabels(LIVE_RUN, "review-reply", "dashboard", 1),
    ),
  ]);

  // Where that worker's conversation was actually written down. Published once
  // per oneharness invocation, carrying the pointer at the record and one
  // artifact naming it — and carrying **no** `session` label, because the
  // producer stamps that on its four turn kinds and on nothing else. The bytes
  // stay in the store `writeHarnessHistory` wrote; nothing is copied here.
  journal.advance(1).emit(
    "agentgraph",
    "oneharness-session",
    { ...run, node: "dashboard", member: "worker", persona: "worker" },
    {
      role: "agent",
      turn: 4,
      identity: "claude-code:alternate",
      session_id: "54e7ad34-ce6d-4979-8b4d-531b88026e15",
      history_id: HARNESS_SESSION_ARTIFACT,
      history_dir: harnessHistory.dir,
      history_project: HARNESS_PROJECT,
      history_session: HARNESS_SESSION_FILE,
    },
    [
      {
        id: HARNESS_SESSION_ARTIFACT,
        kind: "oneharness_session",
        bytes: harnessHistory.bytes,
      },
    ],
  );

  journal.emit("pipeline", "node-dispatched", {
    ...run,
    node: "publish",
    persona: "pr-author",
  });
  // What the dispatch below failed *of*: the member behind it stopped, so the node
  // settles with no settlement of its own to read.
  journal
    .advance(3)
    .emit(
      "agentgraph",
      "member-died",
      { ...run, node: "publish", member: "pr-author", persona: "pr-author" },
      { signal: "SIGKILL", detail: "the publication process stopped" },
    );
  journal.advance(1).emit(
    "pipeline",
    "node-settled",
    { ...run, node: "publish" },
    {
      status: "failed",
      // No outcome word: the dispatch itself failed, which is the classification
      // the server derives when a run names no category of its own.
      detail: "Deploy failed",
      error: "publication exited non-zero",
      exit_code: 2,
    },
  );
  // Waiting on a person: real recorded time, which the node timeline draws as its
  // own span rather than as silence.
  // The surface a person has to answer, and the subtree it is holding back until
  // they do — which is what `queued` below is waiting on.
  journal
    .advance(1)
    .emit(
      "pipeline",
      "decision-pending",
      { ...run, node: "approval" },
      { question: "Approve the release?", holding: ["queued"] },
    );
  journal.emit(
    "pipeline",
    "node-settled",
    { ...run, node: "approval" },
    { status: "waiting" },
  );
  // And what that surface is holding, from the held node's own side. Two reasons at
  // once — the dependency that has not settled and the decision point holding the
  // subtree — and then one, when the dependency settles and the decision is all that
  // is left. Nothing says either hold cleared, because neither has: this node is
  // still queued where the records stop.
  journal
    .advance(1)
    .emit(
      "pipeline",
      "node-held",
      { ...run, node: QUEUE_HELD_NODE },
      {
        reasons: [
          { kind: "dependencies", blocking: ["approval"] },
          { kind: "decision", reference: QUEUE_DECISION_REFERENCE },
        ],
      },
    )
    .advance(2)
    .emit(
      "pipeline",
      "node-held",
      { ...run, node: QUEUE_HELD_NODE },
      { reasons: [{ kind: "decision", reference: QUEUE_DECISION_REFERENCE }] },
    );
  journal.advance(1).emit("pipeline", "node-dispatched", {
    ...run,
    node: "obsolete",
    persona: "worker",
  });
  // A second session recorded at no node, late in the run: the run level is
  // not one conversation, so the plot has to tell two of them apart there — and
  // two open sessions that began together are one segment nobody can point at.
  journal.advance(1);
  turn(
    journal,
    undefined,
    RUN_CHECK_IN_SESSION,
    "check-in",
    "Progress reported",
  );
  journal.advance(1).emit(
    "pipeline",
    "node-settled",
    { ...run, node: "obsolete" },
    // The scheduler's own words, in `error` rather than in a lifecycle's `detail`:
    // what the executor records when a live drop or retry cancels a node.
    { status: "cancelled", error: "cancelled cooperatively" },
  );
  journal.write();

  retainReport(dir, journal.stream, settled, FOUNDATION_REPORT);
  writeFileSync(
    join(dir, "artifacts", GATE_ARTIFACT),
    `oldest verification output\n${"full verification output\n".repeat(220)}pre-push verification passed\n`,
  );
  writeFileSync(
    join(dir, "artifacts", HOOK_ARTIFACT),
    "the pre-push hook accepted the branch\n",
  );
  writeFileSync(
    join(dir, "artifacts", CHECK_ARTIFACT),
    "published-smoke could not reach the published wheel\n",
  );
  return dir;
}

/** One settled run, so the navigation has a second launching session to group. */
function writeHistoryRun(root) {
  const run = { run_id: HISTORY_RUN };
  const dir = runDir(root, HISTORY_RUN);
  const plan = {
    schema_version: 2,
    goal: { text: "Archive the release" },
    name: "archive",
    concurrency: 1,
    tasks: [
      {
        id: "archive",
        persona: "worker",
        task: "## What\nArchive the release.\n\n## Acceptance criteria\nThe archive exists",
      },
    ],
  };
  writeJson(join(dir, "plan.json"), plan);
  writeJson(
    join(dir, "launch.json"),
    launch(HISTORY_RUN, "claude-code", CLAUDE_SESSION, stamp(HISTORIC), 4243),
  );
  writeJson(join(dir, "result.json"), {
    run_id: HISTORY_RUN,
    state: "complete",
    ok: true,
    nodes: [{ id: "archive", status: "done", outcome: "merged" }],
  });
  const journal = new Journal(dir, streamOf(HISTORY_RUN), HISTORIC);
  declareGraph(root, journal.stream, HOST_MEMBERS);
  journal.emit("pipeline", "run-started", { run_id: HISTORY_RUN }, { plan });
  journal.advance(1).emit("pipeline", "node-dispatched", {
    ...run,
    node: "archive",
    persona: "worker",
  });
  journal.advance(2);
  relayTurn(
    journal,
    { ...run, node: "archive", persona: "worker", session: JUDGE_SESSION },
    JUDGE_SESSION,
    "Archive the release.",
    "Archived the release",
  );
  // The worker the panel judged: one turn relayed, and a settlement whose report
  // holds both turns and what each judge decided on the second.
  journal.advance(1);
  relayTurn(
    journal,
    {
      ...run,
      node: "archive",
      member: "worker",
      persona: "worker",
      session: JUDGED_SESSION,
    },
    JUDGED_SESSION,
    "Archive the release.",
    "Archived the release",
  );
  const settled = journal.advance(1).lines.length;
  journal.emit(
    "agentgraph",
    "member-settled",
    { ...run, node: "archive", member: "worker", persona: "worker" },
    {
      completed: true,
      verdict: [],
      completion_reason: "the archive exists and says where it is",
      report_path: "/a/producing/librarys/scratch/report.json",
    },
    [
      {
        id: JUDGED_REPORT_ARTIFACT,
        kind: "report",
        bytes: JUDGED_REPORT.length,
      },
    ],
  );
  journal
    .advance(4)
    .emit(
      "pipeline",
      "node-settled",
      { ...run, node: "archive" },
      { status: "done", outcome: "merged" },
    );
  journal.write();
  retainReport(dir, journal.stream, settled, JUDGED_REPORT);
}

/**
 * One settled run holding the outcomes its journal alone cannot carry.
 *
 * The result a driver writes as it closes out holds words no settlement carried,
 * so a status recorded there — and never journalled as a settlement — is
 * how a client meets `not-completed`, a word outside the served vocabulary, and a
 * failure with nothing recorded about why.
 */
function writeOutcomesRun(root) {
  const run = { run_id: OUTCOMES_RUN };
  const dir = runDir(root, OUTCOMES_RUN);
  // The order is the layout's: the fan below ranks children in plan order, and a
  // journey clicks `backfill`, so it sits in the middle of the fan rather than at
  // the top of the canvas under the view switcher.
  const ids = [
    "migrate",
    "verify",
    "rollback",
    "backfill",
    "stalled",
    "retry",
    "orphaned",
  ];
  const plan = {
    schema_version: 2,
    goal: { text: "Migrate the store" },
    name: "migrate",
    concurrency: 3,
    // A fan out of the first node rather than seven independent ones: the layout
    // ranks by dependency, so a graph with no edges is one rank as wide as the
    // canvas and every card in it lands under the view switcher. `orphaned` stays
    // outside the fan — it is the node recorded blocked with nothing recorded
    // about what blocks it, and a dependency would answer that for it.
    tasks: ids.map((id) => ({
      id,
      persona: "worker",
      task: `## What\n${id[0].toUpperCase()}${id.slice(1)} the store.\n\n## Acceptance criteria\nThe store is migrated`,
      ...(id === "migrate" || id === "orphaned" ? {} : { deps: ["migrate"] }),
    })),
  };
  writeJson(join(dir, "plan.json"), plan);
  writeJson(
    join(dir, "launch.json"),
    launch(OUTCOMES_RUN, "claude-code", CLAUDE_SESSION, stamp(HISTORIC), 4244),
  );
  writeJson(join(dir, "result.json"), {
    run_id: OUTCOMES_RUN,
    state: "failed",
    ok: false,
    nodes: [
      { id: "migrate", status: "failed" },
      {
        id: "backfill",
        status: "not-completed",
        detail: "step 'load' timed out",
      },
      // A status the served vocabulary does not hold, which must be reported as
      // unknown rather than mapped onto a neighbouring meaning.
      { id: "verify", status: "improvised" },
      { id: "rollback", status: "failed", outcome: "gate-failed" },
      // What the executor really records for a blocked node: the *human action*
      // refs holding it, which are `node/step` locators rather than plan nodes.
      { id: "stalled", status: "blocked", blocked_by: ["migrate/sign-off"] },
      // And one recorded blocked with nothing recorded about what blocks it — a
      // legacy result, or one whose gating dependency has since settled.
      { id: "orphaned", status: "blocked" },
      // A node whose two recorded texts are the same sentence: showing it twice
      // under two headings reads as two findings rather than one.
      {
        id: "retry",
        status: "failed",
        detail: "gate rejected the push",
        error: "gate rejected the push",
      },
    ],
  });
  const journal = new Journal(dir, streamOf(OUTCOMES_RUN), HISTORIC);
  declareGraph(root, journal.stream, HOST_MEMBERS);
  journal.emit("pipeline", "run-started", { run_id: OUTCOMES_RUN }, { plan });
  journal.advance(1).emit("pipeline", "node-dispatched", {
    ...run,
    node: "migrate",
    persona: "worker",
  });
  // Three manager notes the running turn took: two through the engine that says
  // how — one left to end as the planner asked, one interrupting the turn — and
  // one recorded before the engine said so, which carries no `turn` at all.
  // Stamped at the dispatch itself, so the run's own bounds are what they were
  // before these were recorded.
  const note = (text, turn) =>
    journal.emit(
      "pipeline",
      "edit-committed",
      { ...run, node: "migrate" },
      {
        author: "planner",
        command: {
          op: "note",
          id: "migrate",
          addressee: "worker",
          text,
          ...(turn === undefined
            ? {}
            : { deliver: "turn-end", delivery_timeout_seconds: 300 }),
        },
        operations: [
          {
            kind: "note-delivered",
            node: "migrate",
            addressee: "worker",
            text,
            reached: "worker",
            ...(turn === undefined ? {} : { turn }),
          },
        ],
        operation_kinds: ["note-delivered"],
      },
    );
  note("finish the table you are on before the index", "turn-end");
  note("stop: the index is on the wrong column", "interrupted");
  note("and keep the old column until the backfill reads it");
  journal
    .advance(2)
    .emit(
      "pipeline",
      "node-settled",
      { ...run, node: "migrate" },
      { status: "failed" },
    );
  journal.write();
}

/**
 * Finished work held for releases, in the `node-settled` records the engine writes.
 *
 * `engine` landed. `adopt` publishes `local-direct`, so its finished branch opens no
 * change request: it is kept on its origin and settles `complete-but-held` as
 * `held-for-release`, under the engine's own sentence naming the one release it
 * awaits. `pin` opened a change request held as a draft, settling
 * `complete-but-draft` as `change-draft` and awaiting two releases from two
 * producers — and its `detail` names neither, so whatever the view says it waits on
 * can only have come from the record's `awaiting`. `rollout`, behind both, has not
 * started: neither held node is settled.
 */
function writeAwaitingRun(root) {
  const run = { run_id: AWAITING_RUN };
  const dir = runDir(root, AWAITING_RUN);
  const task = (verb) =>
    `## What\n${verb} the engine.\n\n## Acceptance criteria\nThe engine is adopted`;
  const plan = {
    schema_version: 2,
    goal: { text: "Adopt the new engine" },
    name: "adopt-engine",
    concurrency: 3,
    tasks: [
      { id: "engine", persona: "worker", task: task("Ship") },
      {
        id: HELD_NODE,
        persona: "worker",
        task: task("Adopt"),
        deps: ["engine"],
      },
      {
        id: DRAFT_NODE,
        persona: "worker",
        task: task("Pin"),
        deps: ["engine"],
      },
      {
        id: "rollout",
        persona: "worker",
        task: task("Roll out"),
        deps: [HELD_NODE, DRAFT_NODE],
      },
    ],
  };
  writeJson(join(dir, "plan.json"), plan);
  writeJson(
    join(dir, "launch.json"),
    launch(AWAITING_RUN, "claude-code", CLAUDE_SESSION, stamp(HISTORIC), 4246),
  );
  const journal = new Journal(dir, streamOf(AWAITING_RUN), HISTORIC);
  declareGraph(root, journal.stream, HOST_MEMBERS);
  journal.emit("pipeline", "run-started", run, { plan });
  journal
    .advance(1)
    .emit(
      "pipeline",
      "node-dispatched",
      { ...run, node: "engine", persona: "worker" },
      { attempt: 1 },
    );
  journal.advance(30).emit(
    "pipeline",
    "node-settled",
    { ...run, node: "engine" },
    {
      status: "done",
      outcome: "merged",
      branch: "feature/engine",
      change_url: "https://example.invalid/changes/21",
      landing: "landed",
    },
  );
  for (const node of [HELD_NODE, DRAFT_NODE]) {
    journal
      .advance(1)
      .emit(
        "pipeline",
        "node-dispatched",
        { ...run, node, persona: "worker" },
        { attempt: 1 },
      );
  }
  const head = "9c41e07d2b5a8f36e1d0c4b7a29f58e3d6c1b0a4";
  journal.advance(40).emit(
    "pipeline",
    "node-settled",
    { ...run, node: HELD_NODE },
    {
      status: "complete-but-held",
      outcome: "held-for-release",
      branch: "feature/adopt",
      head,
      remote: "pushed",
      landing: "unlanded",
      detail: `complete, and held unlanded: awaiting the crate release of ${AWAITED_PRODUCER}, kept on feature/adopt at ${head} (pushed); it lands when that release arrives`,
      awaiting: [{ producer: AWAITED_PRODUCER, target: "crate" }],
    },
  );
  journal.advance(5).emit(
    "pipeline",
    "node-settled",
    { ...run, node: DRAFT_NODE },
    {
      status: "complete-but-draft",
      outcome: "change-draft",
      branch: "feature/pin",
      change_url: "https://example.invalid/changes/22",
      detail: "complete, and held as a draft until its pins can be released",
      awaiting: [
        { producer: AWAITED_PRODUCER, target: "crate" },
        { producer: AWAITED_SECOND_PRODUCER, target: "npm" },
      ],
    },
  );
  journal.write();
}

/**
 * A recorded result with no authoritative journal behind it at all.
 *
 * This is what a run predating the journal looks like on an operator's machine,
 * permanently: there is nothing to fold, so the run list has only the run's own
 * result to count, and its statuses are words the served vocabulary never closed.
 */
function writeLegacyRun(root) {
  const dir = runDir(root, LEGACY_RUN);
  const plan = {
    schema_version: 2,
    goal: { text: "Convert the legacy store" },
    name: "convert",
    concurrency: 1,
    tasks: [
      {
        id: "convert",
        persona: "worker",
        task: "## What\nConvert the legacy store.\n\n## Acceptance criteria\nThe store is converted",
      },
    ],
  };
  writeJson(join(dir, "plan.json"), plan);
  writeJson(
    join(dir, "launch.json"),
    launch(LEGACY_RUN, "claude-code", CLAUDE_SESSION, stamp(HISTORIC), 4245),
  );
  writeJson(join(dir, "result.json"), {
    run_id: LEGACY_RUN,
    state: "complete",
    ok: true,
    nodes: [{ id: "convert", status: "improvised" }],
  });
  writeFileSync(join(dir, "events.jsonl"), "");
}

/** A second run under the live run's launching session, whose driver then stopped. */
function writeSiblingRun(root) {
  const run = { run_id: SIBLING_RUN };
  const dir = runDir(root, SIBLING_RUN);
  const plan = {
    schema_version: 2,
    goal: { text: "Run beside the dashboard work" },
    name: "sibling",
    concurrency: 1,
    tasks: [
      {
        id: "sibling",
        persona: "worker",
        task: "## What\nRun beside the dashboard work.\n\n## Acceptance criteria\nThe sibling settles",
      },
    ],
  };
  writeJson(join(dir, "plan.json"), plan);
  writeJson(
    join(dir, "launch.json"),
    launch(SIBLING_RUN, "codex", CODEX_SESSION, stamp(HISTORIC), 4246),
  );
  // Later than every other recorded run but the live one, so the three runs of one
  // launching session are the three the list leads with — which is the order an
  // operator reads it in, and what the grouping journey opens on.
  const journal = new Journal(
    dir,
    streamOf(SIBLING_RUN),
    HISTORIC + 10 * 60 * 1000,
  );
  declareGraph(root, journal.stream, HOST_MEMBERS);
  journal.emit("pipeline", "run-started", { run_id: SIBLING_RUN }, { plan });
  journal.advance(1).emit("pipeline", "node-dispatched", {
    ...run,
    node: "sibling",
    persona: "worker",
  });
  // Ended any way but by finishing: the run reads back stopped, which is the one
  // state here outside the vocabulary the UI gives a meaning to.
  journal.advance(2).emit("pipeline", "run-stopped", { run_id: SIBLING_RUN });
  journal.write();
  // The one session its dispatch wrote, in the store beside the runs root — the
  // same store the live run's sessions are in, because one oneharness on one
  // host keeps one history — so the project's union reads across both runs.
  writePointerFile(dir, [
    pointerLine(
      join(root, "..", "oneharness-history"),
      SIBLING_SESSION_FILE,
      SIBLING_HISTORY_ID,
      "codex",
      "2026-08-17T00:05:00Z",
      agentLabels(SIBLING_RUN, "node", "sibling", 1),
    ),
  ]);
}

/**
 * The run the supervising journeys write to: two nodes, one settled and one still
 * running, driven from another host by the acting session's own launch. Not
 * settled, so a verdict-only reply is queued rather than refused; nothing on its
 * channel yet, so what the queue shows is what the journeys put there.
 */
function writeSupervisedRun(root, review = false) {
  const run = { run_id: SUPERVISED_RUN };
  const dir = runDir(root, SUPERVISED_RUN);
  // The registry a stop reads to establish what the run is running: a run
  // without one is refused every stop, because the engine will not signal what
  // it cannot list.
  mkdirSync(join(dir, "dispatches"), { recursive: true });
  const plan = {
    schema_version: 2,
    goal: { text: "Supervise the run from the browser" },
    name: "supervised",
    concurrency: 1,
    tasks: [
      ...(review ? ["review-draft", "review-draft-optional"] : []).map(
        (id) => ({
          id,
          persona: "worker",
          repo: "example/repo",
          branch: `feature/${id}`,
          base_branch: "main",
          title: "Review draft",
          task: "## What\nPrepare a review draft.\n\n## Acceptance criteria\nThe draft is ready for review",
        }),
      ),
      {
        id: "prepare",
        persona: "worker",
        task: "## What\nPrepare the ground.\n\n## Acceptance criteria\nThe ground is prepared",
      },
      {
        id: "build",
        persona: "worker",
        deps: ["prepare"],
        task: "## What\nBuild on it.\n\n## Acceptance criteria\nIt is built",
      },
    ],
  };
  writeJson(join(dir, "plan.json"), plan);
  // Written ten minutes ago rather than on the fixed calendar date, so the run
  // reads as driven rather than parked — a driver quiet for half an hour is read
  // as parked, and an adoption is offered on neither — and still after the live
  // run's last write, so the live run stays the newest activity the flat list
  // leads with and every journey that opens the first run served opens it.
  const start = now() - 10 * 60 * 1000;
  writeJson(
    join(dir, "launch.json"),
    launch(
      SUPERVISED_RUN,
      "claude-code",
      SUPERVISOR_SESSION,
      stamp(start),
      4251,
    ),
  );
  const journal = new Journal(dir, streamOf(SUPERVISED_RUN), start);
  declareGraph(root, journal.stream, HOST_MEMBERS);
  journal.emit("pipeline", "run-started", run, { plan });
  journal.advance(1).emit("pipeline", "node-dispatched", {
    ...run,
    node: "prepare",
    persona: "worker",
  });
  journal
    .advance(20)
    .emit(
      "pipeline",
      "node-settled",
      { ...run, node: "prepare" },
      { status: "done", outcome: "merged", branch: "feature/prepare" },
    );
  journal.advance(1).emit("pipeline", "node-dispatched", {
    ...run,
    node: "build",
    persona: "worker",
  });
  for (const node of review ? ["review-draft", "review-draft-optional"] : []) {
    const settlement = journal.advance(1);
    settlement.emit(
      "pipeline",
      "node-settled",
      { ...run, node },
      {
        status: "done",
        outcome: "draft",
        branch: `feature/${node}`,
        change_url: "https://github.com/example/repo/pull/1",
        landing: "draft",
      },
    );
  }
  journal.write();
}

/** A run another session owns, driven elsewhere: the one a stop is refused on. */
function writeElsewhereRun(root) {
  const run = { run_id: ELSEWHERE_RUN };
  const dir = runDir(root, ELSEWHERE_RUN);
  mkdirSync(join(dir, "dispatches"), { recursive: true });
  const plan = {
    schema_version: 2,
    goal: { text: "Keep running under somebody else" },
    name: "elsewhere",
    concurrency: 1,
    tasks: [
      {
        id: "elsewhere",
        persona: "worker",
        task: "## What\nRun under another session.\n\n## Acceptance criteria\nIt runs",
      },
    ],
  };
  writeJson(join(dir, "plan.json"), plan);
  const start = now() - 11 * 60 * 1000;
  writeJson(
    join(dir, "launch.json"),
    launch(ELSEWHERE_RUN, "codex", CODEX_SESSION, stamp(start), 4252),
  );
  const journal = new Journal(dir, streamOf(ELSEWHERE_RUN), start);
  declareGraph(root, journal.stream, HOST_MEMBERS);
  journal.emit("pipeline", "run-started", run, { plan });
  journal.advance(1).emit("pipeline", "node-dispatched", {
    ...run,
    node: "elsewhere",
    persona: "worker",
  });
  journal.write();
}

/**
 * A run nothing is driving, owned by the acting session, whose graph is one human
 * action and the two agent nodes it gates: what the adopt journey takes over and
 * the attest journey clears, and what the graph-override journey then edits and
 * adopts again, so that its agent nodes dispatch.
 *
 * Its launch record is the one the engine itself writes for a run being driven,
 * and its driver is proved gone rather than unknown: recorded on this host, under
 * a pid above the kernel's maximum on every platform this runs on, so the
 * engine's own liveness reads `DRIVER DEAD` and an adoption is offered. The
 * adopted driver is this repository's own binary at the engine's driver verb; it
 * needs the run's working directory and the node graph the record names, over
 * which the second adoption dispatches the agent nodes.
 */
function writeAdoptableRun(root, workspace) {
  const run = { run_id: ADOPTABLE_RUN };
  const dir = runDir(root, ADOPTABLE_RUN);
  mkdirSync(join(dir, "channel"), { recursive: true });
  mkdirSync(join(dir, "dispatches"), { recursive: true });
  const nodeGraph = writeOverrideConfigs(workspace);
  // Schema 3, where a node's `sets` begins. Each agent node names a persona the
  // node-scope graph's library ships, because a node an override list reaches is
  // validated as the whole dispatch it would be, and a direct node needs one.
  // Each states an `## Acceptance criteria` section too: the engine refuses to
  // adopt a run with a node it could still dispatch that has none (C6b).
  const plan = {
    schema_version: 3,
    goal: { text: "Get the change approved" },
    name: "adoptable",
    concurrency: 1,
    tasks: [
      { id: ADOPTABLE_ACTION, kind: "human", task: "Approve the change." },
      {
        id: OVERRIDDEN_NODE,
        persona: "engineer",
        deps: [ADOPTABLE_ACTION],
        task: "## What\nDispatch under the node's own override.\n\n## Acceptance criteria\n\n- The dispatch runs.\n",
      },
      {
        id: CLEARED_NODE,
        persona: "engineer",
        deps: [ADOPTABLE_ACTION],
        task: "## What\nDispatch under the run-wide override.\n\n## Acceptance criteria\n\n- The dispatch runs.\n",
        sets: [configSet(workspace, "stale")],
      },
    ],
  };
  writeJson(join(dir, "plan.json"), plan);
  const start = now() - 12 * 60 * 1000;
  // No observer graph: a record naming one is a graph the adopted driver would
  // launch, and this fixture has none to launch. The node graph is the one the
  // agent nodes dispatch over once the human action is attested.
  const record = launch(
    ADOPTABLE_RUN,
    "claude-code",
    SUPERVISOR_SESSION,
    stamp(start),
    0x7ffffff0,
  );
  delete record.graph;
  writeJson(join(dir, "launch.json"), {
    ...record,
    dir: workspace,
    node_graph: nodeGraph,
    host: thisHost(),
  });
  const journal = new Journal(dir, streamOf(ADOPTABLE_RUN), start);
  journal.emit("pipeline", "run-started", run, { plan });
  journal.write();
}

/**
 * The adoptable run's node-scope graph — one single-sided `worker` member, whose
 * turn is a library call of the binary that drives it — and one oneharness config
 * per name in {@link OVERRIDE_CONFIGS}, each selecting `claude-code` at a stand-in
 * that answers as that adapter expects and names its config in the answer.
 *
 * The harness program is the one thing standing in: the adopted driver, the
 * dispatch, the graph run and the config loader are all the engine the served
 * binary links.
 */
function writeOverrideConfigs(workspace) {
  const dir = overridesDir(workspace);
  mkdirSync(dir, { recursive: true });
  for (const config of OVERRIDE_CONFIGS) {
    const standin = join(dir, `harness-${config}`);
    const answer = JSON.stringify({
      type: "result",
      subtype: "success",
      is_error: false,
      result: ranUnder(config),
      session_id: `standin-${config}`,
    });
    writeFileSync(standin, `#!/bin/sh\nprintf '%s\\n' '${answer}'\n`, {
      mode: 0o755,
    });
    writeFileSync(
      join(dir, `${config}.toml`),
      `harnesses = ["claude-code"]\n\n[harness.claude-code]\nbin = ${JSON.stringify(standin)}\n`,
    );
  }
  const graph = join(dir, "node-scope.yaml");
  writeFileSync(
    graph,
    `version: 1\nname: node-scope\nmembers:\n  worker:\n    kind: oneharness\n    oneharness_config: ${JSON.stringify(join(dir, "planned.toml"))}\n`,
  );
  return graph;
}

/** One run with no launching session recorded, as every swept launch reads. */
function writeUnattributedRun(root) {
  const run = { run_id: UNATTRIBUTED_RUN };
  const dir = runDir(root, UNATTRIBUTED_RUN);
  const plan = {
    schema_version: 2,
    goal: { text: "Continue unattributed work" },
    name: "orphan",
    concurrency: 1,
    tasks: [
      {
        id: "orphan",
        persona: "worker",
        task: "## What\nContinue the unattributed work.\n\n## Acceptance criteria\nThe work continues",
      },
    ],
  };
  writeJson(join(dir, "plan.json"), plan);
  writeJson(
    join(dir, "launch.json"),
    // The empty session is what the SDK records when nothing named the launcher, and
    // a launcher outside the closed vocabulary a client switches on.
    launch(UNATTRIBUTED_RUN, "a-plain-shell", "", stamp(HISTORIC), 4247),
  );
  const journal = new Journal(dir, streamOf(UNATTRIBUTED_RUN), HISTORIC);
  declareGraph(root, journal.stream, HOST_MEMBERS);
  journal.emit(
    "pipeline",
    "run-started",
    { run_id: UNATTRIBUTED_RUN },
    { plan },
  );
  journal.advance(1).emit("pipeline", "node-dispatched", {
    ...run,
    node: "orphan",
    persona: "worker",
  });
  // The node running on a harness with no out-of-band turn control. The planner
  // pulled the lever here too, and `oneagentgraph` answered with the fact rather
  // than a failure — publishing the `turn-interrupted` it publishes for every
  // attempt, delivered or not — so the note could only ride this node's next
  // dispatch. It is this fixture's node that reads as *not* interruptible, which
  // is the reading a planner would otherwise have to assume for every node.
  journal.advance(1).emit(
    "agentgraph",
    "turn-started",
    {
      ...run,
      node: "orphan",
      member: "worker",
      persona: "worker",
      session: ORPHAN_SESSION,
    },
    { turn: 1 },
  );
  journal.advance(1).emit(
    "agentgraph",
    "turn-interrupted",
    {
      ...run,
      node: "orphan",
      member: "worker",
      persona: "worker",
      session: ORPHAN_SESSION,
    },
    {
      member: "worker",
      delivered: false,
      input_bytes: Buffer.byteLength(DEFERRED_NOTE),
      reason: NO_CONTROL_REASON,
    },
  );
  journal.emit(
    "pipeline",
    "edit-committed",
    { ...run },
    {
      command: { op: "context", id: "orphan", note: DEFERRED_NOTE },
      operations: [
        {
          kind: "context-added",
          node: "orphan",
          note: DEFERRED_NOTE,
          delivery: "deferred",
        },
      ],
    },
  );
  journal.write();
}

/**
 * One run whose launch is recorded and whose journal is still empty.
 *
 * The read API serves it with a null `last_event` and no graph at all. It has to
 * stay in the navigation beside the runs that do have events: the client validates
 * the run list in one parse, so a run this shape either renders with the rest or
 * takes every one of them down with it.
 */
function writeEventlessRun(
  root,
  runId = EVENTLESS_RUN,
  launcher = "a-plain-shell",
  session = "",
) {
  const dir = join(root, runId);
  mkdirSync(dir, { recursive: true });
  // The paging runs are launched by the *other* session: the codex session is the
  // one a journey counts tagged rows for, and forty-odd paging runs carrying it
  // would make that count a page size. The named eventless run records a launch
  // whose launcher is outside the closed vocabulary a client switches on and no
  // session at all — every run launched before the launcher was detected reads that
  // way — so its tag is the launch it does know rather than one shared name pooling
  // it with the runs that recorded none.
  writeJson(
    join(dir, "launch.json"),
    launch(runId, launcher, session, stamp(HISTORIC), 4248),
  );
  writeFileSync(join(dir, "events.jsonl"), "");
}

/**
 * One in-flight node whose recorded work is hundreds of dispatched sessions.
 *
 * This is the shape the node view exists for: a real node records far more sessions
 * than a reader can scan, so the rail has to group them rather than list one row per
 * conversation.
 */
function writeBusyRun(root) {
  const run = { run_id: BUSY_RUN };
  const dir = runDir(root, BUSY_RUN);
  const plan = {
    schema_version: 2,
    goal: { text: "Work a node that dispatches many sessions" },
    name: "sweep",
    concurrency: 1,
    tasks: [
      {
        id: "sweep",
        persona: "worker",
        task: "## What\nWork a node that dispatches many sessions.\n\n## Acceptance criteria\nEvery session settles",
      },
      {
        id: NARROW_NODE,
        persona: "worker",
        task: `## What\nRecord ${COLLAPSE_THRESHOLD - 1} of everything.\n\n## Acceptance criteria\nNothing collapses`,
      },
      {
        id: WIDE_NODE,
        persona: "worker",
        task: `## What\nRecord ${COLLAPSE_THRESHOLD} of everything.\n\n## Acceptance criteria\nEvery kind collapses`,
      },
      {
        id: DENSE_NODE,
        persona: "worker",
        task: `## What\nBe judged against ${DENSE_RECORDS} criteria.\n\n## Acceptance criteria\nEvery one of them is read`,
      },
      {
        id: ADOPTING_NODE,
        persona: "worker",
        task: "## What\nAdopt the published sibling.\n\n## Acceptance criteria\nThe adopted version is the released one",
      },
    ],
  };
  writeJson(join(dir, "plan.json"), plan);
  writeJson(
    join(dir, "launch.json"),
    launch(BUSY_RUN, "codex", CODEX_SESSION, stamp(HISTORIC), 4249),
  );
  const journal = new Journal(dir, streamOf(BUSY_RUN), HISTORIC);
  declareGraph(root, journal.stream, HOST_MEMBERS);
  journal.emit("pipeline", "run-started", { run_id: BUSY_RUN }, { plan });
  journal.advance(1).emit("pipeline", "node-dispatched", {
    ...run,
    node: "sweep",
    persona: "worker",
  });
  for (let index = 0; index < BUSY_SESSIONS; index += 1) {
    // Session ids are the conversation identifiers the read API validates, so they
    // are minted as bare path segments rather than as anything a route would refuse.
    const session = `engineer-sweep-${index}`;
    const turns = session === BUSY_LONG_SESSION ? BUSY_LONG_TURNS : 1;
    for (let step = 0; step < turns; step += 1) {
      journal.advance(1);
      relayTurn(
        journal,
        { ...run, node: "sweep", persona: "worker", session },
        session,
        `Sweep batch ${index}.`,
        `Swept batch ${index} (${step})`,
      );
    }
  }
  // The boundary the reading collapses at, from both sides and for both kinds of
  // row this list can hold. One node records one short of it and the other records
  // exactly it, each as a run of dispatched sessions and a run of journal records,
  // so a journey can ask whether the two kinds behave the same without holding two
  // different runs side by side.
  for (const [node, count] of [
    [NARROW_NODE, COLLAPSE_THRESHOLD - 1],
    [WIDE_NODE, COLLAPSE_THRESHOLD],
  ]) {
    journal.advance(1).emit("pipeline", "node-dispatched", {
      ...run,
      node,
      persona: "worker",
    });
    for (let index = 0; index < count; index += 1) {
      const session = `${node}-${index}`;
      journal.advance(1);
      relayTurn(
        journal,
        { ...run, node, persona: "worker", session },
        session,
        `Check ${index} of ${node}.`,
        `Checked ${index} of ${node}`,
      );
    }
    // The engine reading this node's acceptance criteria off the branch it settled
    // on: one record per criterion, which is a run of near-identical rows whenever a
    // node's bar has more than a couple of lines in it.
    for (let index = 0; index < count; index += 1) {
      journal.advance(1).emit(
        "pipeline",
        "criterion-checked",
        { ...run, node },
        {
          criterion: `criterion ${index} of ${node}`,
          file: "docs/contract.md",
          expected: `literal ${index}`,
          answer: "match",
        },
      );
    }
  }
  // A node whose bar is long: one `criterion-checked` per criterion, which is a
  // list of uniform rows and the shape the reading's density is read off. Nothing
  // else is recorded against it, so what a journey counts is rows of one kind.
  journal.advance(1).emit("pipeline", "node-dispatched", {
    ...run,
    node: DENSE_NODE,
    persona: "worker",
  });
  for (let index = 0; index < DENSE_RECORDS; index += 1) {
    journal.advance(1).emit(
      "pipeline",
      "criterion-checked",
      { ...run, node: DENSE_NODE },
      {
        criterion: `criterion ${index}`,
        file: "docs/contract.md",
        expected: `literal ${index}`,
        answer: "match",
      },
    );
  }
  // A node held for reasons that are neither concurrency nor a dependency: the
  // release of a sibling nobody has published yet, and then a reason written by an
  // engine newer than the app reading it. Both are real states of a run — the first
  // is what `release-wait` is the other half of, and the second is what every hold
  // looks like from a build one release behind.
  journal
    .advance(1)
    .emit("pipeline", "node-ready", { ...run, node: ADOPTING_NODE }, {});
  journal
    .advance(1)
    .emit(
      "pipeline",
      "node-held",
      { ...run, node: ADOPTING_NODE },
      { reasons: [{ kind: "release", awaiting: [ADOPTING_AWAITS] }] },
    )
    .advance(2)
    .emit(
      "pipeline",
      "node-held",
      { ...run, node: ADOPTING_NODE },
      { reasons: [{ kind: UNREAD_HOLD_KIND, ceiling: 4 }] },
    )
    .advance(2)
    .emit(
      "pipeline",
      "node-unheld",
      { ...run, node: ADOPTING_NODE },
      { released: [{ kind: UNREAD_HOLD_KIND, ceiling: 4 }] },
    )
    .advance(1)
    .emit("pipeline", "node-dispatched", {
      ...run,
      node: ADOPTING_NODE,
      persona: "worker",
    });
  journal.write();
}

/**
 * The run [`NAMED_RUN`] describes: two observers the observer graph declared under
 * words of its own, and two nodes run by the members its node graph declared.
 *
 * Every session here carries the member its graph declared, stamped as
 * `oneagentgraph` stamps one, and the declaration written beside the run is the
 * only thing that says those words are members: nothing in this repository names
 * `ticker`, `sentinel`, `reviser` or `drafter` anywhere else.
 */
function writeNamedRun(root) {
  const run = { run_id: NAMED_RUN };
  const dir = runDir(root, NAMED_RUN);
  const plan = {
    schema_version: 2,
    goal: { text: "Name the members" },
    name: "named",
    concurrency: 2,
    tasks: NAMED_NODES.map((id) => ({
      id,
      persona: "poet",
      task: `## What\nDraft ${id}.`,
    })),
  };
  writeJson(join(dir, "plan.json"), plan);
  // Two graph runs, each on a stream of its own, each with a record of its own
  // declaring what it ran: the observer graph the launch record names, and the
  // node graph the nodes' dispatches relayed on.
  const observerStream = `dag-scope-${NAMED_RUN}`;
  const nodeStream = `node-scope-${NAMED_RUN}`;
  writeJson(join(dir, "launch.json"), {
    ...launch(NAMED_RUN, "claude-code", CLAUDE_SESSION, stamp(HISTORIC), 4250),
    graph: "graphs/watch.yaml",
    // The `oneagentgraph` run the observer graph is, as the engine records it:
    // what the server reads the observer's declared members off.
    graph_run: observerStream,
    observer_runs: [observerStream],
  });
  declareGraph(root, observerStream, NAMED_ROLES.slice(0, 2));
  declareGraph(root, nodeStream, NAMED_ROLES.slice(2));
  const driver = new Journal(dir, streamOf(NAMED_RUN), HISTORIC);
  driver.emit("pipeline", "run-started", run, { plan });
  // The observers, at no node, `ticker` first: the order the run relayed them is
  // the order the payload serves them, and it is the reverse of the alphabet.
  const observers = new Journal(dir, observerStream, HISTORIC);
  observers.runId = NAMED_RUN;
  for (const member of NAMED_ROLES.slice(0, 2)) {
    observers.advance(1);
    relayTurn(
      observers,
      {
        ...run,
        member,
        persona: member,
        session: `${observerStream}.${member}`,
      },
      `${observerStream}.${member}`,
      `Watch the run as ${member}.`,
      `${member} is watching`,
    );
  }
  // The nodes, after the observers: the first ran the node graph's two members
  // in the order it declared them, the second ran `drafter` again.
  const nodes = new Journal(dir, nodeStream, HISTORIC);
  nodes.runId = NAMED_RUN;
  driver.advance(10);
  const [both, again] = NAMED_NODES;
  for (const [node, members] of [
    [both, NAMED_ROLES.slice(2)],
    [again, [NAMED_ROLES.at(-1)]],
  ]) {
    driver
      .advance(1)
      .emit("pipeline", "node-dispatched", { ...run, node, persona: "poet" });
    // The two clocks are one: the sessions run inside the dispatch that opened
    // them and the settlement follows the last of them.
    nodes.at = driver.at;
    for (const member of members) {
      const session = `${node}-${member}`;
      nodes.advance(1);
      relayTurn(
        nodes,
        { ...run, node, member, persona: "poet", session },
        session,
        `Work on ${node} as ${member}.`,
        `${member} worked on ${node}`,
      );
    }
    driver.at = nodes.at;
    driver
      .advance(1)
      .emit(
        "pipeline",
        "node-settled",
        { ...run, node },
        { status: "done", outcome: "drafted" },
      );
  }
  Journal.writeMerged(join(dir, "events.jsonl"), [driver, observers, nodes]);
}

/** The node of the history run whose dispatch declined the manager's note. */
const DECLINING_NODE = "archive";
/** The manager's note it declined, and why. */
const DECLINED_NOTE = "Keep the archive under fifty files.";
const DECLINE_REASON =
  "The archive already holds sixty files that the release notes link to.";

/**
 * Answers arrive out of question order, and the follow-up answer is the user's,
 * sent from the browser, where every other reply is the manager's and says
 * nothing of it. The dispatch of `archive` declined the manager's note, whose
 * surface carries its typed record, and two envelopes still wait for the reconciler:
 * one the user sent and one the manager sent, each carrying a note.
 * tests/contract.rs compares these records and filenames with the SDK's actual
 * channel writer so its storage cannot drift.
 */
export function channelFixtureRecords() {
  const surfaces = [0, 1, 2].map((id) => ({
    event: "queued",
    id,
    kind: "finding",
    source: "proposal",
    blocking: false,
    queued_at: now() - (4 - id) * 1000,
    correlation: `c-${String(id).padStart(32, "0")}`,
    message: `Question ${id} ${"long preview ".repeat(30)}\nQuestion final sentinel ${id}`,
  }));
  const declined = {
    event: "queued",
    id: 3,
    kind: "declined-ruling",
    source: "proposal",
    blocking: false,
    queued_at: now() - 1000,
    workstream: DECLINING_NODE,
    message: `node '${DECLINING_NODE}' declined the manager's note (ruling \`c0.0\`, reply 0).\n\nThe ruling:\n${DECLINED_NOTE}\n\nWhy it was declined:\n${DECLINE_REASON}`,
    declined_ruling: {
      node: DECLINING_NODE,
      ruling: "c0.0",
      provenance: "manager",
      kind: "note",
      reply: 0,
      text: DECLINED_NOTE,
      reason: DECLINE_REASON,
    },
  };
  const note = (text) => ({
    op: "note",
    id: DECLINING_NODE,
    addressee: "worker",
    text,
  });
  return {
    "surfaces.jsonl": [...surfaces, declined],
    "replies.jsonl": [1, 0, 2, 3].map((id, index) => ({
      id: index,
      at: now(),
      ...(id === 2
        ? {}
        : { correlation: surfaces[id === 3 ? 0 : id].correlation }),
      reply: {
        ...(id === 3 ? { provenance: "user" } : {}),
        completion: false,
        ...(id === 2
          ? {}
          : {
              message:
                id === 3
                  ? `Follow-up answer ${"long preview ".repeat(30)}\nFollow-up final sentinel`
                  : `Answer ${id} ${"long preview ".repeat(30)}\nAnswer final sentinel ${id}`,
            }),
      },
    })),
    // Envelope 0 carried the note `archive` declined, so the reconciler had
    // claimed and applied it; 1 and 2 still wait, past the cursor.
    "commands.jsonl": [
      { id: 0, author: "planner", commands: [note(DECLINED_NOTE)] },
      {
        id: 1,
        author: "planner",
        provenance: "user",
        commands: [note("Link the archive from the release notes too.")],
      },
      {
        id: 2,
        author: "planner",
        commands: [note("Hold the archive until the docs land.")],
      },
    ],
    "command-outcomes.jsonl": [
      {
        id: 0,
        applied: true,
        results: [{ index: 0, op: "note", outcome: "applied" }],
      },
    ],
    "commands-cursor.json": [1],
  };
}

function writeChannelRun(root) {
  const channel = join(root, HISTORY_RUN, "channel");
  mkdirSync(channel, { recursive: true });
  for (const [name, records] of Object.entries(channelFixtureRecords())) {
    writeFileSync(
      join(channel, name),
      `${records.map((record) => JSON.stringify(record)).join("\n")}\n`,
    );
  }
}

/** Write every run this fixture serves, oldest first. */
/**
 * The launching sessions the corpus's oneharness history records, by the ids
 * their runs' launch records name: one Claude Code session and two Codex ones,
 * and one more a run names whose history was never recorded.
 * `launching-sessions.json` is the one source, shared with the Rust journey that
 * records `launching-history/` through oneharness itself.
 */
const LAUNCHING_SESSIONS = z
  .object({
    "claude-code": z.tuple([z.string().min(1)]),
    codex: z.tuple([z.string().min(1), z.string().min(1)]),
    unrecorded: z.string().min(1),
    answers: z
      .array(
        z.object({
          session: z.string().min(1),
          item: z.string().min(1),
          text: z.string().min(1),
        }),
      )
      .min(1),
  })
  .parse(
    JSON.parse(
      readFileSync(
        new URL("./launching-sessions.json", import.meta.url),
        "utf8",
      ),
    ),
  );
const SESSION_S = LAUNCHING_SESSIONS["claude-code"][0];
const [SESSION_T, SESSION_U] = LAUNCHING_SESSIONS.codex;
const SESSION_V = LAUNCHING_SESSIONS.unrecorded;

/** The store those sessions were recorded into, copied into each workspace. */
const LAUNCHING_HISTORY = new URL("./launching-history", import.meta.url);

/** Where in a workspace the served API reads oneharness history from. */
export const launchingHistoryDir = (workspace) =>
  join(workspace, "launching-history");

/** The projects the session runs were launched against. */
export const LAUNCH_PROJECTS = {
  alpha: "local-md:alpha",
  beta: "local-md:beta",
  gamma: "local-md:gamma",
  delta: "local-md:delta",
};

/**
 * The root run of session S that runs are launched for, whose title is longer
 * than the sidebar has room for: its follow-ups runs' `labels.parent` names an
 * id of over 64 characters, which a label value holds since onepipeline 0.123.1
 * (`op-label-cap`) and `labels.json` records at schema version 2.
 */
const R1_RUN =
  "dag-ui-session-r1-whose-title-runs-on-past-what-one-sidebar-line-holds-so-the-row-cuts-it-short-and-the-header-keeps-it-whole";

/** The longest label value a `labels.json` at schema version 1 holds. */
const V1_LABEL_CHARS = 64;

/**
 * The runs the launching sessions launched, and the runs launched for them: each
 * with its project, launching session, kind, the run it was launched for, and
 * its launch and last activity as minutes into the corpus's session hour.
 *
 * Launch and activity orders are set apart on purpose: T2 is launched after
 * every run of S, while R1's last activity is later than any of T's or U's and
 * U1's later than T's; within S and T the newest-launched run (R2, T2) is not
 * the most recently active one; C1b is launched after C1 while C1 has the later
 * activity.
 */
const LAUNCHED_RUNS = [
  {
    key: "r1",
    id: R1_RUN,
    project: LAUNCH_PROJECTS.alpha,
    session: SESSION_S,
    launcher: "claude-code",
    kind: "main",
    start: 0,
    active: 300,
  },
  {
    key: "r2",
    id: "dag-ui-session-r2",
    project: LAUNCH_PROJECTS.beta,
    session: SESSION_S,
    launcher: "claude-code",
    kind: "planning",
    start: 10,
    active: 100,
  },
  {
    key: "c2",
    id: "dag-ui-session-c2",
    project: LAUNCH_PROJECTS.gamma,
    kind: "spikes",
    parent: "dag-ui-session-r2",
    start: 20,
    active: 110,
  },
  {
    key: "c3",
    id: "dag-ui-session-c3",
    project: LAUNCH_PROJECTS.gamma,
    kind: "follow-ups",
    parent: "dag-ui-session-c2",
    start: 25,
    active: 120,
  },
  {
    key: "c1",
    id: "dag-ui-session-c1",
    project: LAUNCH_PROJECTS.delta,
    kind: "follow-ups",
    parent: R1_RUN,
    start: 30,
    active: 200,
  },
  {
    key: "c1b",
    id: "dag-ui-session-c1b",
    project: LAUNCH_PROJECTS.delta,
    kind: "follow-ups",
    parent: R1_RUN,
    start: 40,
    active: 150,
  },
  {
    key: "t1",
    id: "dag-ui-session-t1",
    project: LAUNCH_PROJECTS.alpha,
    session: SESSION_T,
    launcher: "codex",
    start: 50,
    active: 250,
  },
  {
    key: "u1",
    id: "dag-ui-session-u1",
    project: LAUNCH_PROJECTS.beta,
    session: SESSION_U,
    launcher: "codex",
    start: 55,
    active: 280,
  },
  {
    key: "t2",
    id: "dag-ui-session-t2",
    project: LAUNCH_PROJECTS.alpha,
    session: SESSION_T,
    launcher: "codex",
    start: 60,
    active: 240,
  },
  {
    key: "w",
    id: "dag-ui-session-w",
    project: LAUNCH_PROJECTS.alpha,
    session: SESSION_V,
    launcher: "claude-code",
    start: 70,
    active: 90,
  },
  {
    key: "q",
    id: "dag-ui-session-q",
    project: LAUNCH_PROJECTS.alpha,
    start: 80,
    active: 95,
  },
  {
    key: "q_child",
    id: "dag-ui-session-q-child",
    project: LAUNCH_PROJECTS.alpha,
    kind: "follow-ups",
    parent: "dag-ui-session-q",
    start: 85,
    active: 96,
  },
  {
    key: "o",
    id: "dag-ui-session-o",
    project: LAUNCH_PROJECTS.gamma,
    parent: "dag-ui-session-gone",
    start: 90,
    active: 97,
  },
];

/** The hour the session runs were launched in: a day before the corpus's now. */
const SESSION_HOUR = now() - 24 * 60 * 60 * 1000;
const sessionMinute = (minutes) => stamp(SESSION_HOUR + minutes * 60 * 1000);

/**
 * The launching sessions' history and the runs they launched: what the sidebar
 * draws at its top, each session over the projects of its root runs and each
 * run over the runs launched for it.
 */
function writeLaunchedRuns(root, workspace) {
  cpSync(LAUNCHING_HISTORY, launchingHistoryDir(workspace), {
    recursive: true,
  });
  for (const run of LAUNCHED_RUNS) {
    const dir = runDir(root, run.id);
    const plan = {
      schema_version: 2,
      goal: { text: `Carry out ${run.key}` },
      // The plan name a project's group is shown by: its native id.
      name: run.project.slice(run.project.indexOf(":") + 1),
      concurrency: 1,
      tasks: [
        {
          id: "work",
          persona: "worker",
          task: `## What\nCarry out ${run.key}.\n\n## Acceptance criteria\nIt is carried out`,
        },
      ],
    };
    writeJson(join(dir, "plan.json"), plan);
    writeJson(
      join(dir, "launch.json"),
      launch(
        run.id,
        run.launcher ?? "a-plain-shell",
        run.session ?? "",
        sessionMinute(run.start),
        4260,
      ),
    );
    const journal = new Journal(
      dir,
      streamOf(run.id),
      SESSION_HOUR + run.start * 60 * 1000,
    );
    journal.emit("pipeline", "run-started", { run_id: run.id }, { plan });
    journal
      .advance((run.active - run.start) * 60)
      .emit("pipeline", "node-dispatched", {
        run_id: run.id,
        node: "work",
        persona: "worker",
      });
    journal.write();
    const labels = {
      ...(run.kind === undefined ? {} : { kind: run.kind }),
      ...(run.parent === undefined ? {} : { parent: run.parent }),
    };
    if (Object.keys(labels).length > 0)
      writeJson(join(dir, "labels.json"), {
        // Written at the lowest version that holds every value, as the
        // engine writes it.
        schema_version: Object.values(labels).some(
          (value) => [...value].length > V1_LABEL_CHARS,
        )
          ? 2
          : 1,
        labels,
        unlabel: [],
        set_at: "2026-10-22T00:00:00Z",
        set_by: { launcher: "journey", session: "journey" },
      });
  }
}

/** What a journey needs to know of the launching sessions and their runs. */
function launchedFacts() {
  const { prompt } = z
    .object({ prompt: z.string().min(1) })
    .parse(
      JSON.parse(
        readFileSync(
          new URL(
            "../../../tests/fixtures/hook-payloads/claude-code-user-prompt-submit.json",
            import.meta.url,
          ),
          "utf8",
        ),
      ),
    );
  return {
    runs: Object.fromEntries(LAUNCHED_RUNS.map((run) => [run.key, run.id])),
    started: Object.fromEntries(
      LAUNCHED_RUNS.map((run) => [run.key, sessionMinute(run.start)]),
    ),
    sessions: { s: SESSION_S, t: SESSION_T, u: SESSION_U, v: SESSION_V },
    projects: LAUNCH_PROJECTS,
    prompt,
    answer: LAUNCHING_SESSIONS.answers[0].text,
  };
}

export function buildRuns(
  root,
  workspace,
  review = false,
  checkOrigin = "http://127.0.0.1",
) {
  buildRecordedTimelines(root);
  mkdirSync(root, { recursive: true });
  writeSupervisedRun(root, review);
  writeElsewhereRun(root);
  writeAdoptableRun(root, workspace);
  writeEventlessRun(root);
  for (let index = 0; index < PAGE_RUNS; index += 1) {
    writeEventlessRun(
      root,
      `dag-ui-page-${String(index).padStart(2, "0")}`,
      "claude-code",
      CLAUDE_SESSION,
    );
  }
  writeBusyRun(root);
  writeUnattributedRun(root);
  writeHistoryRun(root);
  writeChannelRun(root);
  writeOutcomesRun(root);
  writeAwaitingRun(root);
  writeLegacyRun(root);
  writeSiblingRun(root);
  writeNamedRun(root);
  writeLiveRun(root, checkOrigin);
  writeLaunchedRuns(root, workspace);
  // Kinds among the projects, so the navigation's kind dropdown has something to
  // offer and its rows something to show.
  for (const [run, kind] of [
    [LIVE_RUN, "main"],
    [SIBLING_RUN, "planning"],
    [BUSY_RUN, "spikes"],
    [NAMED_RUN, "follow-ups"],
    [SUPERVISED_RUN, "main"],
    [ELSEWHERE_RUN, "field-research"],
  ])
    writeJson(join(root, run, "labels.json"), {
      schema_version: 1,
      labels: { kind },
      unlabel: [],
      set_at: "2026-10-22T00:00:00Z",
      set_by: { launcher: "journey", session: "journey" },
    });
}

/** Everything the fixture wrote, published beside the runs it serves. */
export function facts(workspace) {
  return {
    runs: {
      live: LIVE_RUN,
      history: HISTORY_RUN,
      outcomes: OUTCOMES_RUN,
      awaiting: AWAITING_RUN,
      legacy: LEGACY_RUN,
      sibling: SIBLING_RUN,
      unattributed: UNATTRIBUTED_RUN,
      eventless: EVENTLESS_RUN,
      busy: BUSY_RUN,
      named: NAMED_RUN,
      supervised: SUPERVISED_RUN,
      elsewhere: ELSEWHERE_RUN,
      adoptable: ADOPTABLE_RUN,
    },
    /**
     * The awaiting run's two held nodes, and the producers whose releases they
     * await: `held` one release of `producer`, `draft` that and one of
     * `second_producer`.
     */
    awaiting: {
      held: HELD_NODE,
      draft: DRAFT_NODE,
      producer: AWAITED_PRODUCER,
      second_producer: AWAITED_SECOND_PRODUCER,
    },
    /** The session the served API acts as, which owns the supervised runs. */
    supervisor_session: SUPERVISOR_SESSION,
    adoptable_action: ADOPTABLE_ACTION,
    /**
     * The adoptable run's graph overrides: its two agent nodes, the override entry
     * for each config, and what a dispatch under each answers.
     */
    overrides: {
      overridden_node: OVERRIDDEN_NODE,
      cleared_node: CLEARED_NODE,
      sets: Object.fromEntries(
        OVERRIDE_CONFIGS.map((config) => [
          config,
          configSet(workspace, config),
        ]),
      ),
      answers: Object.fromEntries(
        OVERRIDE_CONFIGS.map((config) => [config, ranUnder(config)]),
      ),
    },
    projects: {
      observatory: OBSERVATORY_PROJECT,
      archive: ARCHIVE_PROJECT,
      supervision: SUPERVISION_PROJECT,
    },
    launched: launchedFacts(),
    named: {
      roles: NAMED_ROLES,
      nodes: NAMED_NODES,
    },
    foundation_pr: FOUNDATION_PR,
    /**
     * What the pointer files name: how many sessions each recorded run's file
     * names — none for the history run, which has no file — and the project's
     * union over the observatory's runs; the dashboard worker's session, by
     * the history id its line carries and the words its record ends on; and
     * the sibling's, on the project page.
     */
    agents: {
      live: 3,
      sibling: 1,
      history: 0,
      observatory: 4,
      worker: {
        history_id: HARNESS_SESSION_ARTIFACT,
        node: "dashboard",
        text: HARNESS_SESSION_TEXT,
      },
      sibling_worker: {
        history_id: SIBLING_HISTORY_ID,
        node: "sibling",
        text: SIBLING_SESSION_TEXT,
      },
    },
    unfiled_kind: UNFILED_KIND,
    sentinel: {
      node: "local-direct",
      author: SENTINEL_AUTHOR,
      kind: SENTINEL_KIND,
      message: SENTINEL_MESSAGE,
      blocking_kind: SENTINEL_LOST_KIND,
      blocking_message: SENTINEL_LOST_MESSAGE,
      edit_applied_message: EDIT_APPLIED_MESSAGE,
    },
    collapse: {
      threshold: COLLAPSE_THRESHOLD,
      narrow_node: NARROW_NODE,
      wide_node: WIDE_NODE,
      dense_node: DENSE_NODE,
      dense_records: DENSE_RECORDS,
    },
    holds: {
      adopting_node: ADOPTING_NODE,
      awaits: ADOPTING_AWAITS,
      unread_kind: UNREAD_HOLD_KIND,
    },
    queue: {
      behind_node: QUEUE_BEHIND_NODE,
      ahead: QUEUE_AHEAD,
      held_node: QUEUE_HELD_NODE,
      decision_reference: QUEUE_DECISION_REFERENCE,
      quiet_node: QUEUE_QUIET_NODE,
    },
    sessions: {
      worker: WORKER_SESSION,
      lint: LINT_SESSION,
      foundation: FOUNDATION_SESSION,
      judge: JUDGE_SESSION,
      check_in: CHECK_IN_SESSION,
      run_check_in: RUN_CHECK_IN_SESSION,
      orchestrator: ORCHESTRATOR_SESSION,
      orphan: ORPHAN_SESSION,
    },
    redirection: {
      live_note: LIVE_NOTE,
      deferred_note: DEFERRED_NOTE,
      no_control_reason: NO_CONTROL_REASON,
    },
    remote_open_pr: REMOTE_OPEN_PR,
    foundation_commit: FOUNDATION_COMMIT,
    release: {
      version: FOUNDATION_RELEASE_VERSION,
      target: FOUNDATION_RELEASE_TARGET,
      identity: IDENTITY,
      dep_identity: RELEASE_DEP_IDENTITY,
      dep_version: RELEASE_DEP_VERSION,
      human_action: HUMAN_RELEASE_ACTION,
      human_actor: HUMAN_RELEASE_ACTOR,
      unspoken_target: RELEASE_UNSPOKEN_TARGET,
    },
    artifacts: {
      gate: GATE_ARTIFACT,
      missing: MISSING_ARTIFACT,
      hook: HOOK_ARTIFACT,
      check: CHECK_ARTIFACT,
      report: REPORT_ARTIFACT,
      unretained_report: UNRETAINED_REPORT,
      harness_session: HARNESS_SESSION_ARTIFACT,
      swept_harness_session: SWEPT_HARNESS_SESSION,
      unaskable_report: UNASKABLE_REPORT,
      unaskable_harness_session: UNASKABLE_HARNESS_SESSION,
    },
    harness_session_text: HARNESS_SESSION_TEXT,
    judged: {
      node: "archive",
      session: JUDGED_SESSION,
      // The transcript numbers its rows from zero, so the report's second turn is
      // served under `.1`.
      turn: `${JUDGED_SESSION}.1`,
      decisions: JUDGED_DECISIONS,
    },
  };
}

/**
 * Record real progress on the served live run, so the stream invalidates it.
 *
 * A journey calls this to change the state the server projects, exactly as a running
 * executor would: one appended authoritative event, no reaching into the server or
 * the client.
 */
export function settleDashboard(root) {
  appendEvent(
    join(root, LIVE_RUN),
    "pipeline",
    "node-settled",
    { run_id: LIVE_RUN, node: "dashboard" },
    { status: "done", outcome: "merged", detail: "Dashboard shipped" },
  );
}

/**
 * The bound `oneagentgraph` writes a tool summary under, in characters.
 *
 * A fixture that wrote a longer one would be recording something that library
 * cannot produce, which is the one thing these runs must never do.
 */
const ACTIVITY_DETAIL_CHARS = 160;

/**
 * Record one tool summary from inside the turn the dashboard is taking.
 *
 * `oneagentgraph` publishes these while the member works rather than when it is
 * done, which is what makes a watcher's live-activity reading possible at all.
 *
 * Both halves reach a journal a server is reading, so both are checked against
 * what that library would have written: a tool has a name, a summary has text,
 * and the text is within the bound the producer bounds it to.
 */
export function recordActivity(root, name, detail) {
  if (!/^[A-Za-z][A-Za-z0-9_.-]*$/.test(name)) {
    throw new Error(`'${name}' is not a tool name`);
  }
  if (detail.length === 0 || detail.length > ACTIVITY_DETAIL_CHARS) {
    throw new Error(
      `a tool summary is 1 to ${ACTIVITY_DETAIL_CHARS} characters, not ${detail.length}`,
    );
  }
  appendEvent(
    join(root, LIVE_RUN),
    "agentgraph",
    "turn-activity",
    {
      run_id: LIVE_RUN,
      node: "dashboard",
      member: "worker",
      persona: "worker",
      session: WORKER_SESSION,
    },
    {
      kind: "tool_use",
      name,
      detail,
      truncated: false,
      index: workerActivityCount(join(root, LIVE_RUN)),
    },
  );
}

/**
 * How many `turn-activity` records the dashboard's worker session has published:
 * the `index` the next one carries, as `oneagentgraph` numbers a session's activity.
 */
function workerActivityCount(dir) {
  return readFileSync(join(dir, "events.jsonl"), "utf8")
    .split("\n")
    .filter(Boolean)
    .map((line) => JSON.parse(line))
    .filter(
      (event) =>
        event.kind === "turn-activity" &&
        event.labels.session === WORKER_SESSION,
    ).length;
}

/** The two kinds `oneharness` streams an agent's own words under. */
const WORD_KINDS = ["message", "reasoning"];

/**
 * Record something the dashboard's worker said or reasoned from inside the turn
 * it is taking.
 *
 * `oneagentgraph` relays these as `turn-activity` under the word's own kind, in
 * the shape its worker's words take on the wire: no tool name, an empty summary,
 * no call identity, and the words as the output. The `index` is the record's
 * position among the activity the session has published, which is what that
 * library numbers within a turn.
 */
export function recordWords(root, kind, text) {
  if (!WORD_KINDS.includes(kind)) {
    throw new Error(`'${kind}' is not one of ${WORD_KINDS.join(", ")}`);
  }
  if (text.length === 0) {
    throw new Error("an agent's words are at least one character");
  }
  const dir = join(root, LIVE_RUN);
  const index = workerActivityCount(dir);
  appendEvent(
    dir,
    "agentgraph",
    "turn-activity",
    {
      run_id: LIVE_RUN,
      node: "dashboard",
      member: "worker",
      persona: "worker",
      session: WORKER_SESSION,
    },
    { kind, name: null, detail: "", output: text, index },
  );
}

/**
 * Keep the live run recording, for as long as it is asked to.
 *
 * What every other writer here cannot do: a run that is *still moving* while a
 * reader is opening it. The server invalidates a subscriber when the journal it is
 * watching has grown since the last poll, so a single append raises one
 * invalidation and a reader is never overtaken by one. This appends `count` records
 * `intervalMs` apart, which is what makes a stream invalidate faster than a read of
 * that run can complete — the state an operator's thirty-node graph is in the whole
 * time they are trying to open it.
 *
 * Records the same bounded tool summary `recordActivity` does, so what lands in the
 * journal is still only what `oneagentgraph` could have written.
 */
export async function churnLive(root, count, intervalMs) {
  if (!Number.isInteger(count) || count < 1 || count > 1000) {
    throw new Error(`a churn is 1 to 1000 records, not '${count}'`);
  }
  if (!Number.isInteger(intervalMs) || intervalMs < 1 || intervalMs > 5000) {
    throw new Error(`a churn interval is 1 to 5000 ms, not '${intervalMs}'`);
  }
  for (let index = 0; index < count; index += 1) {
    recordActivity(root, "Read", `churn record ${index + 1} of ${count}`);
    await new Promise((resolve) => setTimeout(resolve, intervalMs));
  }
}

/** Record turns onto the live dashboard's worker session until it has `turns`. */
export function growTranscript(root, turns) {
  const dir = join(root, LIVE_RUN);
  const recorded = readFileSync(join(dir, "events.jsonl"), "utf8")
    .split("\n")
    .filter(Boolean)
    .map((line) => JSON.parse(line))
    .filter(
      (event) =>
        event.labels?.session === WORKER_SESSION &&
        event.kind === "turn-started",
    ).length;
  for (let index = recorded; index < turns; index += 1) {
    const labels = {
      run_id: LIVE_RUN,
      node: "dashboard",
      persona: "worker",
      session: WORKER_SESSION,
    };
    // Numbered on from what the session has already recorded, because the number
    // is what joins a turn's own records to each other.
    const numbered = index + 1;
    appendEvent(dir, "agentgraph", "turn-started", labels, {
      turn: numbered,
      role: "assistant",
      instruction: "Keep going.",
      started_at: stamp(now()),
      model: "a-model",
    });
    appendEvent(dir, "agentgraph", "turn-message", labels, {
      turn: numbered,
      role: "assistant",
      text: `Dashboard turn ${index} arrived`,
    });
  }
}

/**
 * Take one recorded run out of the served root, as a sweep or an operator does.
 *
 * The identifier reaches a recursive delete, so it is validated the way the read API
 * validates one and the resolved target must still sit directly beneath the root — a
 * command line is an untrusted boundary even in a fixture.
 */
export function removeRun(root, runId) {
  if (!/^[A-Za-z0-9][A-Za-z0-9._-]*$/.test(runId)) {
    throw new Error(`'${runId}' is not a usable run id`);
  }
  removeServedRun(join(root, runId));
}

/** Remove the synthetic pagination rows, leaving the named journeys intact. */
export function removePageRuns(root) {
  for (let index = 0; index < PAGE_RUNS; index += 1) {
    removeServedRun(
      join(root, `dag-ui-page-${String(index).padStart(2, "0")}`),
    );
  }
}

/**
 * Delete a run directory the server may be writing into at that moment.
 *
 * A read of a run writes its `checkpoint.json` and `summary.json` back beside
 * the journal, and the page is still reading the runs a journey removes, so a
 * file can land between the delete emptying the directory and removing it.
 * That is `ENOTEMPTY`, which the retries answer; a run the delete never
 * finished would otherwise fail the journey removing it rather than the one
 * reading it.
 */
function removeServedRun(dir) {
  rmSync(dir, { recursive: true, force: true, maxRetries: 10, retryDelay: 50 });
}

/**
 * The shutdown corpus: what `dag-ui-shutdown.spec.ts` confirms real shutdowns
 * against, on a server of its own so no other journey reads what a shutdown
 * leaves behind — the `shutting-down.json` hold and the journal records.
 *
 * **Nothing here names a process a shutdown could signal**, except the one a
 * journey spawned for that purpose and names with `livePid`. Every launch record
 * is on another host, so the engine's teardown reads each driver as `elsewhere`
 * and signals nothing; there is no ownership lock; and a dispatch registry holds
 * an entry only for `livePid`, stamped with that process's own start token, on
 * this host. The one branch a run names is on an identity no registry holds —
 * and the server runs under an empty `ONEVCS_HOME` — so preserving it is
 * refused before any repository is touched: the report's incomplete case,
 * reached without a push.
 */
export const SHUTDOWN_RUNS = {
  /** The acting session's run with work in flight and a branch it cannot preserve. */
  mine: "shutdown-mine",
  /** The acting session's run with nothing live and nothing to push. */
  idle: "shutdown-idle",
  /** A run another session owns, which only the host's shutdown acts on. */
  elsewhere: "shutdown-elsewhere",
  /** A run that recorded no launching session, owned by nobody. */
  unattributed: "shutdown-unattributed",
};

/** The identity the in-flight run's branch names, which no registry holds. */
export const SHUTDOWN_IDENTITY = "unregistered-shutdown-fixture";
/** The branch its settled node left behind. */
export const SHUTDOWN_BRANCH = "feature/shutdown-kept";
/** The node whose dispatch a journey's own process stands for. */
export const SHUTDOWN_LIVE_NODE = "work";

/**
 * A process's start token as the engine reads it on Linux — field 22 of
 * `/proc/<pid>/stat`, after the parenthesised command — or `undefined` where
 * there is no such record. Spelled here because a `.mjs` fixture cannot link the
 * crate that owns it; a token that disagrees with the engine's reads as a pid the
 * host reissued, which the engine leaves alone, so a drift here fails the
 * journey that expects the dispatch killed rather than signalling anything else.
 */
function startToken(pid) {
  try {
    const stat = readFileSync(`/proc/${pid}/stat`, "utf8");
    const started = stat
      .slice(stat.lastIndexOf(")") + 1)
      .trim()
      .split(/\s+/u)[19];
    return started === undefined ? undefined : `linux-proc-stat:${started}`;
  } catch {
    return undefined;
  }
}

/** One run of the shutdown corpus. */
function writeShutdownRun(root, runId, launcher, session, tasks, record) {
  const dir = runDir(root, runId);
  mkdirSync(join(dir, "dispatches"), { recursive: true });
  const plan = {
    schema_version: 2,
    goal: { text: `Be put down by a shutdown: ${runId}` },
    name: runId,
    concurrency: 1,
    tasks,
  };
  writeJson(join(dir, "plan.json"), plan);
  const start = now() - 5 * 60 * 1000;
  writeJson(
    join(dir, "launch.json"),
    launch(runId, launcher, session, stamp(start), 4260),
  );
  const journal = new Journal(dir, streamOf(runId), start);
  declareGraph(root, journal.stream, HOST_MEMBERS);
  journal.emit("pipeline", "run-started", { run_id: runId }, { plan });
  record(journal, { run_id: runId }, dir);
  journal.write();
}

const shutdownTask = (id, extra = {}) => ({
  id,
  persona: "worker",
  task: `## What\nDo ${id}.\n\n## Acceptance criteria\n${id} is done`,
  ...extra,
});

/**
 * Write the shutdown corpus under `root`. `livePid`, when given, is a process
 * the journey started and will see ended: it is recorded as the in-flight
 * dispatch of {@link SHUTDOWN_RUNS.mine} on this host, under its own start
 * token, and refused when that token cannot be read — a registry entry with no
 * token is one the engine will not act on, and a journey expecting it killed
 * would be reading something else.
 */
export function buildShutdownRuns(root, livePid) {
  mkdirSync(root, { recursive: true });
  writeShutdownRun(
    root,
    SHUTDOWN_RUNS.mine,
    "claude-code",
    SUPERVISOR_SESSION,
    [
      shutdownTask("kept", { repo: SHUTDOWN_IDENTITY }),
      shutdownTask(SHUTDOWN_LIVE_NODE, { deps: ["kept"] }),
    ],
    (journal, run, dir) => {
      journal.advance(1).emit("pipeline", "node-dispatched", {
        ...run,
        node: "kept",
        persona: "worker",
      });
      journal
        .advance(20)
        .emit(
          "pipeline",
          "node-settled",
          { ...run, node: "kept" },
          { status: "done", branch: SHUTDOWN_BRANCH },
        );
      journal.advance(1).emit("pipeline", "node-dispatched", {
        ...run,
        node: SHUTDOWN_LIVE_NODE,
        persona: "worker",
      });
      if (livePid === undefined) return;
      const started = startToken(livePid);
      if (started === undefined)
        throw new Error(
          `pid ${livePid} has no start token this host will give, so it cannot be recorded as a dispatch the engine will act on`,
        );
      writeJson(join(dir, "dispatches", `${livePid}-0.json`), {
        node: SHUTDOWN_LIVE_NODE,
        pid: livePid,
        host: thisHost(),
        dispatched_at: stamp(journal.at),
        started,
      });
    },
  );
  writeShutdownRun(
    root,
    SHUTDOWN_RUNS.idle,
    "claude-code",
    SUPERVISOR_SESSION,
    [shutdownTask("rest")],
    () => undefined,
  );
  writeShutdownRun(
    root,
    SHUTDOWN_RUNS.elsewhere,
    "codex",
    CODEX_SESSION,
    [shutdownTask("theirs")],
    (journal, run) => {
      journal.advance(1).emit("pipeline", "node-dispatched", {
        ...run,
        node: "theirs",
        persona: "worker",
      });
    },
  );
  writeShutdownRun(
    root,
    SHUTDOWN_RUNS.unattributed,
    "a-plain-shell",
    "",
    [shutdownTask("nobodys")],
    () => undefined,
  );
}

/** What the shutdown corpus wrote, published beside it as `facts()` is beside the main one. */
export function shutdownFacts() {
  return {
    runs: SHUTDOWN_RUNS,
    identity: SHUTDOWN_IDENTITY,
    branch: SHUTDOWN_BRANCH,
    live_node: SHUTDOWN_LIVE_NODE,
  };
}

/** The one run of the held-turn corpus below. */
export const HELD_TURN_RUN = "dag-ui-held-turn";
/** Its one agent node, whose first turn the harness double holds open. */
export const HELD_TURN_NODE = "resolve";
/**
 * The project it was launched from, in a `local-md` store of its own: an
 * adopted driver reads a run's plan source before it dispatches anything, and
 * one with no store to read holds its ready node queued indefinitely.
 */
const HELD_TURN_PROJECT = "local-md:held-turn";

/**
 * The held-turn harness double and the two-party graph it is dispatched over,
 * as `tests/e2e/server.rs` installs them for its own held turn and pins this
 * copy to: the `oneharness_core` documents each turn answers with, and the
 * double's program with its directory left as `placeholder`.
 */
const HELD_TURN_HARNESS = JSON.parse(
  readFileSync(new URL("./held-turn-harness.json", import.meta.url), "utf8"),
);

/** Where the held-turn corpus keeps everything that is not a run. */
const heldTurnDir = (workspace) => join(workspace, "held-turn");

/**
 * What the read API and the driver a journey adopts the held-turn run with are
 * both started under, as the Rust journey starts its own: the harness double in
 * place of `oneharness`, a heartbeat short enough that the member's liveness
 * moves while a journey watches it, and a reply wait longer than the hold, all
 * inside the workspace rather than the host's.
 */
export function heldTurnEnvironment(workspace) {
  const dir = heldTurnDir(workspace);
  return {
    ONEAGENTGRAPH_ONEHARNESS_BIN: join(dir, "harness-double", "oneharness"),
    ONEAGENTGRAPH_STATE_DIR: join(dir, "oneagentgraph-state"),
    ONEAGENTGRAPH_HEARTBEAT_TIMEOUT: "8",
    ONEPIPELINE_NODE_SCRATCH_DIR: join(dir, "scratch"),
    ONEPIPELINE_REPLY_TIMEOUT_SECONDS: "120",
    ONEPIPELINE_PROJECT_DIR: dir,
    XDG_STATE_HOME: join(dir, "xdg-state"),
    // Nor the operator's plan-store user layer, cache or `onevcs` state: a
    // private source declared there holds every task the driver could
    // dispatch on asking it.
    XDG_CONFIG_HOME: join(dir, "config"),
    XDG_CACHE_HOME: join(dir, "cache"),
    ONEVCS_HOME: join(workspace, "onevcs-home"),
  };
}

/**
 * Write the held-turn corpus under `root`: one run nothing is driving, owned by
 * the acting session, whose one agent node an adoption dispatches over a
 * two-party (`kind: onejudge`) member — the only kind with a conversation for a
 * live note to wait in — whose every turn is the harness double's. The double
 * holds the first agent turn open on `turn.go` and again on `turn.settle`, files
 * a journey writes into {@link heldTurnFacts}'s `fakes`.
 *
 * Its driver is proved gone the way the adoptable run's is: recorded on this host
 * under a pid above the kernel's maximum. A corpus of its own, because a turn
 * held open in the main corpus would be a run every other journey reads moving.
 */
export function buildHeldTurnRuns(root, workspace) {
  mkdirSync(root, { recursive: true });
  const dir = heldTurnDir(workspace);
  const fakes = join(dir, "harness-double");
  mkdirSync(fakes, { recursive: true });
  mkdirSync(join(dir, "scratch"), { recursive: true });
  for (const [name, text] of Object.entries(HELD_TURN_HARNESS.graph))
    writeFileSync(join(dir, name), text);
  // The store, configured where the engine discovers a run's: the
  // `onetaskgraph.yaml` in its working directory.
  const [source, project] = HELD_TURN_PROJECT.split(":");
  const store = join(dir, "plan-project-store");
  mkdirSync(join(store, "projects"), { recursive: true });
  writeFileSync(
    join(dir, "onetaskgraph.yaml"),
    `sources:\n  ${source}:\n    plugin: local-md\n    config:\n      root: ${JSON.stringify(store)}\n`,
  );
  writeFileSync(
    join(store, "projects", `${project}.md`),
    '---\ntitle: "Held turn"\n---\n\n',
  );
  for (const [name, text] of Object.entries(HELD_TURN_HARNESS.files))
    writeFileSync(join(fakes, name), text);
  writeFileSync(
    join(fakes, "oneharness"),
    HELD_TURN_HARNESS.program.replaceAll(HELD_TURN_HARNESS.placeholder, fakes),
    { mode: 0o700 },
  );
  const run = { run_id: HELD_TURN_RUN };
  const runPath = runDir(root, HELD_TURN_RUN);
  mkdirSync(join(runPath, "channel"), { recursive: true });
  mkdirSync(join(runPath, "dispatches"), { recursive: true });
  // A persona the node-scope graph's library ships, because the engine refuses
  // a note to a direct agent node with none, and an `## Acceptance criteria`
  // section, because it refuses to adopt a run with a node lacking one (C6b).
  const plan = {
    schema_version: 2,
    goal: { text: "Hold a turn open" },
    name: "held-turn",
    concurrency: 1,
    tasks: [
      {
        id: HELD_TURN_NODE,
        persona: "engineer",
        task: "## What\nDo the work the graph dispatches.\n\n## Acceptance criteria\n\n- The work is done.\n",
      },
    ],
  };
  writeJson(join(runPath, "plan.json"), plan);
  const start = now() - 12 * 60 * 1000;
  const record = launch(
    HELD_TURN_RUN,
    "claude-code",
    SUPERVISOR_SESSION,
    stamp(start),
    0x7ffffff0,
  );
  delete record.graph;
  writeJson(join(runPath, "launch.json"), {
    ...record,
    project: HELD_TURN_PROJECT,
    dir,
    node_graph: join(dir, "node-scope.yaml"),
    host: thisHost(),
  });
  const journal = new Journal(runPath, streamOf(HELD_TURN_RUN), start);
  journal.emit("pipeline", "run-started", run, {
    plan,
    graph: null,
    dir,
    heartbeat_interval: 1800,
  });
  journal.write();
}

/** What the held-turn corpus wrote, published beside it as `facts()` is beside the main one. */
export function heldTurnFacts(workspace) {
  return {
    run: HELD_TURN_RUN,
    node: HELD_TURN_NODE,
    session: SUPERVISOR_SESSION,
    // The host the run's driver is recorded on, which an adoption has to be
    // made on to prove that driver gone.
    host: thisHost(),
    fakes: join(heldTurnDir(workspace), "harness-double"),
    environment: heldTurnEnvironment(workspace),
  };
}

/** The one run of the preserve corpus below. */
export const PRESERVE_RUN = "dag-ui-preserve";
/** Its node whose plan stated `publish: "preserve"`. */
export const PRESERVE_NODE = "keep";
/** Its node published the default way, which landed. */
export const PRESERVE_LANDED_NODE = "land";
/** The branch the kept node's work is on. */
export const PRESERVE_BRANCH = "feature/keep";
/** The commit that branch stands at. */
export const PRESERVE_HEAD = "2b3c4d5e6f708192a3b4c5d6e7f8091a2b3c4d5e";
/** The commit the landed node's work merged as. */
export const PRESERVE_LANDED_COMMIT =
  "3c4d5e6f708192a3b4c5d6e7f8091a2b3c4d5e6f";
/** The version that commit went out in. */
export const PRESERVE_LANDED_VERSION = "0.14.0";

/**
 * Write the preserve corpus under `root`: one settled run of two lifecycle nodes
 * on one identity, as `onepipeline` 0.61 settles them. `land` publishes the
 * default way and merges; `keep` states `publish: "preserve"`, so at closeout its
 * branch is put on its origin and it settles `done` as `preserved`, naming the
 * branch, the commit it stands at and what the push found to do — and no landing.
 *
 * A corpus of its own rather than a run in the main one, because every run there
 * is counted by the run list, the project cards and the paging journeys, and
 * photographed by the gallery: a run added there would move pictures this
 * change has nothing to say about.
 */
export function buildPreservedRuns(root) {
  mkdirSync(root, { recursive: true });
  const run = { run_id: PRESERVE_RUN };
  const dir = runDir(root, PRESERVE_RUN);
  const lifecycle = (id, extra) => ({
    id,
    persona: "worker",
    repo: IDENTITY,
    title: `${id[0].toUpperCase()}${id.slice(1)} the change`,
    task: `## What\n${id[0].toUpperCase()}${id.slice(1)} the change.\n\n## Acceptance criteria\nThe change is handled`,
    ...extra,
  });
  const plan = {
    schema_version: 3,
    goal: { text: "Keep one change and land the other" },
    name: PRESERVE_RUN,
    concurrency: 2,
    tasks: [
      lifecycle(PRESERVE_LANDED_NODE, {}),
      lifecycle(PRESERVE_NODE, { publish: "preserve" }),
    ],
  };
  writeJson(join(dir, "plan.json"), plan);
  const start = now() - 5 * 60 * 1000;
  writeJson(
    join(dir, "launch.json"),
    launch(PRESERVE_RUN, "claude-code", CLAUDE_SESSION, stamp(start), 4261),
  );
  const journal = new Journal(dir, streamOf(PRESERVE_RUN), start);
  declareGraph(root, journal.stream, HOST_MEMBERS);
  journal.emit("pipeline", "run-started", run, { plan });
  for (const node of [PRESERVE_LANDED_NODE, PRESERVE_NODE]) {
    journal.advance(1).emit("pipeline", "node-ready", { ...run, node });
    journal
      .advance(1)
      .emit(
        "pipeline",
        "node-dispatched",
        { ...run, node, persona: "worker" },
        { attempt: 1, persona: "worker" },
      );
    journal.advance(1).emit(
      "vcs",
      "session-opened",
      { ...run, node },
      {
        token: `a-vcs-session-token-${node}`,
        identity: IDENTITY,
        branch: `feature/${node}`,
        base: "main",
        worktree: `/a/recorded/worktree/${node}`,
      },
    );
  }
  const landed = { ...run, node: PRESERVE_LANDED_NODE };
  journal.advance(5).emit("vcs", "change-merged", landed, {
    url: "https://example.invalid/changes/9",
    sha: PRESERVE_LANDED_COMMIT,
  });
  journal.emit("vcs", "merge-completed", landed, {
    identity: IDENTITY,
    sha: PRESERVE_LANDED_COMMIT,
    base: "main",
  });
  // The release that carried the landed work, joined to its node by the commit
  // it merged as: the one thing a reader is shown for landed work that a kept
  // branch, which merged as nothing, can never be.
  journal.advance(1).emit("vcs", "release-observed", run, {
    identity: IDENTITY,
    target: FOUNDATION_RELEASE_TARGET,
    style: "automated",
    version: PRESERVE_LANDED_VERSION,
    landing_commit: PRESERVE_LANDED_COMMIT,
  });
  journal.advance(1).emit("pipeline", "node-settled", landed, {
    status: "done",
    outcome: "merged",
    branch: `feature/${PRESERVE_LANDED_NODE}`,
    change_url: "https://example.invalid/changes/9",
    landing: "landed",
  });
  // The settlement the engine's lifecycle writes for a kept branch, field for
  // field: nothing was drafted or published, and no `landing` is recorded
  // because nothing was asked to land.
  journal.advance(1).emit(
    "pipeline",
    "node-settled",
    { ...run, node: PRESERVE_NODE },
    {
      status: "done",
      outcome: "preserved",
      branch: PRESERVE_BRANCH,
      head: PRESERVE_HEAD,
      remote: "pushed",
      detail: `kept on ${PRESERVE_BRANCH} at ${PRESERVE_HEAD} (pushed): pushed to origin. Nothing was drafted or published, and the branch does not land`,
    },
  );
  journal.write();
}

/** What the preserve corpus wrote, published beside it as `facts()` is beside the main one. */
export function preservedFacts() {
  return {
    run: PRESERVE_RUN,
    node: PRESERVE_NODE,
    landed_node: PRESERVE_LANDED_NODE,
    branch: PRESERVE_BRANCH,
    head: PRESERVE_HEAD,
    landed_commit: PRESERVE_LANDED_COMMIT,
    landed_version: PRESERVE_LANDED_VERSION,
  };
}

/**
 * The review-loop corpus: one run `onepipeline` 0.79 journals for a stacked change
 * set taken over from another host and taken through review — continued from the
 * store, reworked, restacked, resumed, retitled, answered and declined, and
 * readjusted as its root landed, with the issues each landing closed handed to the
 * plan store, until a later host superseded its driver.
 *
 * The records are one document, `review-loop.json`, which `tests/e2e/server.rs`
 * serves through every read route from the same file, so the run the view renders
 * here is the run that journey holds each record of to being served.
 */
const REVIEW_LOOP = JSON.parse(
  readFileSync(join(import.meta.dirname, "review-loop.json"), "utf8"),
);

/**
 * Write the review-loop corpus under `root`: its launch record, the plan its
 * `run-started` carried, and its records a second apart on the corpus's stream,
 * stamped from the historic clock as every settled run here is.
 */
export function buildReviewLoopRuns(root) {
  mkdirSync(root, { recursive: true });
  const runId = REVIEW_LOOP.run_id;
  const dir = runDir(root, runId);
  const [started] = REVIEW_LOOP.records;
  writeJson(join(dir, "plan.json"), started.payload.plan);
  writeJson(join(dir, "launch.json"), {
    ...REVIEW_LOOP.launch,
    started_at: stamp(HISTORIC),
  });
  const journal = new Journal(dir, REVIEW_LOOP.stream, HISTORIC);
  for (const [index, record] of REVIEW_LOOP.records.entries()) {
    const labels = {
      run_id: runId,
      ...(record.node === undefined ? {} : { node: record.node }),
    };
    journal
      .advance(index === 0 ? 0 : 1)
      .emit(record.source, record.kind, labels, record.payload);
  }
  journal.write();
  // The two launches `docs` was given: its dispatch, and the reply drafter the
  // review pass launched for its comments — the scope a reader is shown the
  // drafting of a review reply under.
  const store = join(root, "..", "oneharness-history");
  mkdirSync(join(store, HARNESS_PROJECT), { recursive: true });
  writePointerFile(dir, [
    pointerLine(
      store,
      "worker-docs-20260817T000100Z-3163900",
      "01a00d0f-c094-7660-b26c-8a53baaf9d00",
      "claude-code",
      stamp(HISTORIC + 10_000),
      agentLabels(runId, "node", REVIEW_LOOP_NODE, 1),
    ),
    pointerLine(
      store,
      "review-reply-docs-20260817T000200Z-3163901",
      "01a00d0f-c094-7660-b26c-8a53baaf9d01",
      "claude-code",
      stamp(HISTORIC + 70_000),
      agentLabels(runId, "review-reply", REVIEW_LOOP_NODE, 1),
    ),
  ]);
}

/** The review-loop node whose comments a reply drafter was launched for. */
const REVIEW_LOOP_NODE = "docs";

/** What the review-loop corpus wrote, published beside it as `facts()` is beside the main one. */
export function reviewLoopFacts() {
  return { run: REVIEW_LOOP.run_id, replied_node: REVIEW_LOOP_NODE };
}

/**
 * The command-steps corpus: six `kind: command` nodes the engine ran itself —
 * two `done`, one `failed` with `command-failed`, one `failed` with
 * `command-timed-out`, one never started, and one its guard found not needed,
 * settled `done` with outcome `not-needed` — and two refused live edits, one of
 * them the run's plan-edit hook's.
 *
 * The records are one document, `command-steps.json`, which `tests/e2e/server.rs`
 * writes through the engine's own envelope and serves from the same file, so the
 * run the view renders here is the run that journey holds the read API to.
 */
/**
 * A command node's id names its log file (`commands/<id>.log`), so the engine
 * holds it to one portable file name; the corpus is held to the same.
 */
const commandId = z
  .string()
  .regex(/^[A-Za-z0-9._-]+$/u)
  .refine((id) => id !== "." && id !== "..");
const COMMAND_STEPS = z
  .object({
    run_id: z.string().regex(/^[A-Za-z0-9._-]+$/u),
    stream: z.string().min(1),
    hook: z.string().min(1),
    launch: z.record(z.string(), z.unknown()),
    logs: z.record(commandId, z.string()),
    log_padding: z.record(
      commandId,
      z.object({
        text: z.string().min(1),
        repeat: z.number().int().positive().max(1_000_000),
      }),
    ),
    records: z
      .array(
        z.object({
          source: z.literal("pipeline"),
          kind: z.string().min(1),
          node: commandId.optional(),
          // A log named relative to the run is one of the run's command or
          // guard logs; an absolute one is another host's, and is never written
          // here.
          payload: z
            .object({
              log: z
                .string()
                .refine(
                  (log) =>
                    isAbsolute(log) ||
                    /^(commands|guards)\/[A-Za-z0-9._-]+\.log$/u.test(log),
                )
                .optional(),
            })
            .catchall(z.unknown()),
        }),
      )
      .min(1),
  })
  .parse(
    JSON.parse(
      readFileSync(join(import.meta.dirname, "command-steps.json"), "utf8"),
    ),
  );

/**
 * Write the command-steps corpus under `root`: its launch record, its plan, each
 * command's log under the run (after any `log_padding` the corpus names for it),
 * and its records a second apart.
 */
export function buildCommandStepsRuns(root) {
  mkdirSync(root, { recursive: true });
  const runId = COMMAND_STEPS.run_id;
  const dir = runDir(root, runId);
  const [started] = COMMAND_STEPS.records;
  writeJson(join(dir, "plan.json"), started.payload.plan);
  writeJson(join(dir, "launch.json"), {
    ...COMMAND_STEPS.launch,
    started_at: stamp(HISTORIC),
  });
  mkdirSync(join(dir, "commands"), { recursive: true });
  for (const [node, said] of Object.entries(COMMAND_STEPS.logs)) {
    const padding = COMMAND_STEPS.log_padding[node];
    const before =
      padding === undefined ? "" : padding.text.repeat(padding.repeat);
    writeFileSync(join(dir, "commands", `${node}.log`), `${before}${said}`);
  }
  const journal = new Journal(dir, COMMAND_STEPS.stream, HISTORIC);
  for (const [index, record] of COMMAND_STEPS.records.entries()) {
    const labels = {
      run_id: runId,
      ...(record.node === undefined ? {} : { node: record.node }),
    };
    // A log named relative to the run is named by its path under the run, as the
    // engine writes it; an absolute one — a start on another host — as written.
    const payload =
      typeof record.payload.log === "string" && !isAbsolute(record.payload.log)
        ? { ...record.payload, log: join(dir, record.payload.log) }
        : record.payload;
    journal
      .advance(index === 0 ? 0 : 1)
      .emit(record.source, record.kind, labels, payload);
  }
  journal.write();
}

/**
 * One refused live edit appended to `journal` in the engine's own records
 * (`refusal-records.mjs`): the `edit-rejected`, the reconciler surface raised for
 * it, and — where `refusal.read` gives the seconds after which the planner read
 * that surface — its `planner-surfaced`.
 */
export function emitRefusal(journal, dir, refusal) {
  const { rejected, raised, surfaced } = refusalRecords(
    dir,
    {
      stream: journal.stream,
      seq: journal.lines.length,
      run: { run_id: journal.runId },
    },
    refusal,
  );
  journal.emit(
    "pipeline",
    "edit-rejected",
    rejected.labels,
    rejected.payload,
    rejected.artifacts,
  );
  journal.emit(
    "pipeline",
    "planner-surface-queued",
    raised.labels,
    raised.payload,
  );
  if (refusal.read !== undefined)
    journal
      .advance(refusal.read)
      .emit("pipeline", "planner-surfaced", surfaced.labels, {
        ...surfaced.payload,
        queued_at: journal.at,
      });
  return journal;
}

/** The refusals corpus's run. */
export const REFUSALS_RUN = "dag-ui-refusals";

/** The plan-edit hook the refusals run launched with. */
const REFUSAL_HOOK = "scripts/plan-edit-hook.sh";

/**
 * What the reviewer the plan-edit hook ran wrote on stderr refusing `review`'s
 * amendment: several lines, each a finding, every one of which the detail shows.
 */
export const REFUSAL_FINDINGS = [
  "The amended task no longer states what review must prove.",
  "  - Acceptance criteria: none survive the amendment.",
  "  - The task names no journey a reviewer could run.",
  "  - It drops the budget the original task held review to.",
  "Restore at least one criterion a reviewer can check, then send it again.",
].join("\n");

/** The first stdout line the hook wrote, which is the refusal's summary line. */
const REFUSAL_HOOK_LINE =
  "the amendment leaves review with no acceptance criteria";

/**
 * The refusals run: a three-node plan that settled, and three edits it refused,
 * written in the engine's own record shapes — a plan-edit hook's refusal of the
 * planner's amendment, whose complete refusal runs to several lines; an edit the
 * engine itself refused the monitor, naming the node it concerned; and a second
 * hook refusal of the planner whose stderr ran past the engine's read bound — each
 * beside the reconciler surface it raised, the first two read by the planner — and,
 * once the last node settled, three more of the monitor's and the planner's naming it, which lie
 * past every bar the node's and the run's timelines draw. A
 * fourth refusal is the shape the engine wrote before it summarised refusals, with
 * no `summary`, `node` or `full_reason`, at no node and with no surface.
 */
export function buildRefusalsRuns(root) {
  mkdirSync(root, { recursive: true });
  const runId = REFUSALS_RUN;
  const dir = runDir(root, runId);
  const plan = {
    schema_version: 2,
    goal: { text: "Ship the widget release" },
    name: "refusals",
    concurrency: 1,
    tasks: [
      {
        id: "build",
        persona: "worker",
        task: "## What\nBuild the widgets.\n\n## Acceptance criteria\nThe build passes",
      },
      {
        id: "review",
        persona: "worker",
        deps: ["build"],
        task: "## What\nReview the build.\n\n## Acceptance criteria\nA reviewer approves",
      },
      {
        id: "ship",
        persona: "worker",
        deps: ["review"],
        task: "## What\nShip it.\n\n## Acceptance criteria\nThe release is served",
      },
    ],
  };
  writeJson(join(dir, "plan.json"), plan);
  writeJson(join(dir, "launch.json"), {
    ...launch(runId, "claude-code", CLAUDE_SESSION, stamp(HISTORIC), 4245),
    plan_edit_hook: { command: [REFUSAL_HOOK], timeout_seconds: 600 },
  });
  const journal = new Journal(dir, streamOf(runId), HISTORIC);
  journal.runId = runId;
  declareGraph(root, journal.stream, HOST_MEMBERS);
  const run = { run_id: runId };
  journal.emit("pipeline", "run-started", run, {
    plan,
    graph: null,
    dir: "/a-recording-host/workspace",
    heartbeat_interval: 1800,
  });
  for (const node of ["build", "review", "ship"]) {
    journal
      .advance(2)
      .emit(
        "pipeline",
        "node-dispatched",
        { ...run, node, persona: "worker" },
        { attempt: 1, persona: "worker" },
      );
    journal
      .advance(30)
      .emit(
        "pipeline",
        "node-settled",
        { ...run, node },
        { status: "done", outcome: "merged" },
      );
    if (node === "build") {
      // Before the engine summarised a refusal: the record alone, at no node.
      journal.advance(1).emit("pipeline", "edit-rejected", run, {
        author: "planner",
        command: {
          op: "decline",
          id: "build",
          comments: [
            { id: "c-21", url: "https://example.invalid/changes/21#c-21" },
          ],
          reason: "",
        },
        reason: "refused: decline: node 'build': the reason cannot be blank",
        envelope: 1,
        index: 0,
        refusal: { kind: "blank-reason", node: "build" },
      });
      journal.advance(2);
      emitRefusal(journal, dir, {
        author: "planner",
        command: {
          op: "amend",
          id: "review",
          text: "Review the build by reading it.",
        },
        node: "review",
        reason: `refused: amend: the plan-edit hook \`${REFUSAL_HOOK}\` refused node 'review', so none of this reply's edits were applied: ${REFUSAL_FINDINGS}`,
        summary: `amend of node 'review': ${REFUSAL_HOOK_LINE}`,
        full: REFUSAL_FINDINGS,
        envelope: 2,
        index: 0,
        surface: 0,
        read: 3,
      });
      journal.advance(2);
      emitRefusal(journal, dir, {
        author: "monitor",
        command: { op: "cancel", id: "build" },
        node: "build",
        reason:
          "refused: cancel: node 'build' has settled and cannot be cancelled",
        summary: "cancel: node 'build' has settled and cannot be cancelled",
        full: "refused: cancel: node 'build' has settled and cannot be cancelled",
        envelope: 3,
        index: 0,
        surface: 1,
        read: 4,
      });
    }
    if (node === "review") {
      const cut = `${"x".repeat(80)}\n`.repeat(64 * 13);
      journal.advance(2);
      emitRefusal(journal, dir, {
        author: "planner",
        command: {
          op: "amend",
          id: "ship",
          text: "Ship it now.",
        },
        node: "ship",
        reason: `refused: amend: the plan-edit hook \`${REFUSAL_HOOK}\` refused node 'ship', so none of this reply's edits were applied: ${cut.slice(0, 3600)}`,
        summary:
          "amend of node 'ship': the reviewer's log ran past what the engine reads",
        full: cut.slice(0, 64 * 1024),
        truncated: true,
        envelope: 4,
        index: 0,
        surface: 2,
      });
    }
    if (node === "ship") {
      // After the last node settled, the monitor and the planner each tried to
      // change it: records past every bar either timeline draws, at the node and
      // the run, and no two alike back to back.
      const cancel = "cancel: node 'ship' has settled and cannot be cancelled";
      const amend =
        "amend: node 'ship' has settled done, so nothing would read the amendment";
      for (const [attempt, [author, command, said]] of [
        ["monitor", { op: "cancel", id: "ship" }, cancel],
        ["planner", { op: "amend", id: "ship", text: "Ship it again." }, amend],
        ["monitor", { op: "cancel", id: "ship" }, cancel],
      ].entries()) {
        journal.advance(20);
        emitRefusal(journal, dir, {
          author,
          command,
          node: "ship",
          reason: `refused: ${said}`,
          summary: said,
          full: `refused: ${said}`,
          envelope: 5 + attempt,
          index: 0,
          surface: 3 + attempt,
        });
      }
    }
  }
  journal.write();
  writeJson(join(dir, "result.json"), {
    run_id: runId,
    state: "complete",
    ok: true,
    nodes: ["build", "review", "ship"].map((id) => ({
      id,
      status: "done",
      outcome: "merged",
    })),
  });
}

export function refusalsFacts() {
  return {
    run: REFUSALS_RUN,
    findings: REFUSAL_FINDINGS.split("\n"),
    hook_line: REFUSAL_HOOK_LINE,
  };
}

/**
 * The engine's records of one recorded corpus — the event-list corpus of loops,
 * surfaces, edits and commands, or the corpus holding one record of every kind —
 * as one run under `root`: its launch, its plan, the logs its command steps
 * name, and its records, each `gap` seconds (one by default) after the last.
 *
 * `tests/contract.rs` holds every engine record of both to the payload document
 * the linked engine registers for its kind.
 */
const RECORDED_CORPUS = z.object({
  run_id: z.string().regex(/^[A-Za-z0-9._-]+$/u),
  stream: z.string().min(1),
  node: z.string().min(1).optional(),
  launch: z.record(z.string(), z.unknown()),
  logs: z.record(commandId, z.string()).optional(),
  records: z
    .array(
      z.object({
        source: z.enum(["pipeline", "agentgraph", "vcs"]),
        kind: z.string().min(1),
        node: commandId.optional(),
        gap: z.number().nonnegative().optional(),
        payload: z.record(z.string(), z.unknown()),
      }),
    )
    .min(1),
});

/** One recorded corpus, as {@link buildRecordedCorpus} writes it. */
export function recordedCorpus(name) {
  return RECORDED_CORPUS.parse(
    JSON.parse(readFileSync(join(import.meta.dirname, `${name}.json`), "utf8")),
  );
}

function buildRecordedCorpus(root, corpus) {
  const dir = runDir(root, corpus.run_id);
  const [started] = corpus.records;
  writeJson(join(dir, "plan.json"), started.payload.plan);
  writeJson(join(dir, "launch.json"), {
    ...corpus.launch,
    started_at: stamp(HISTORIC),
  });
  mkdirSync(join(dir, "commands"), { recursive: true });
  for (const [node, said] of Object.entries(corpus.logs ?? {}))
    writeFileSync(join(dir, "commands", `${node}.log`), said);
  const journal = new Journal(dir, corpus.stream, HISTORIC);
  for (const [index, record] of corpus.records.entries()) {
    const labels = {
      run_id: corpus.run_id,
      ...(record.node === undefined ? {} : { node: record.node }),
    };
    const payload =
      typeof record.payload.log === "string" && !isAbsolute(record.payload.log)
        ? { ...record.payload, log: join(dir, record.payload.log) }
        : record.payload;
    journal
      .advance(index === 0 ? 0 : (record.gap ?? 1))
      .emit(record.source, record.kind, labels, payload);
  }
  journal.write();
}

/**
 * The skill-links corpus: a run whose skills-bearing nodes each take one shape
 * of the links a dispatch records — dispatched twice with links each time, once,
 * links from an earlier dispatch only, one unlinked reason each, never
 * dispatched, and naming no skills — and a run recorded before the engine linked
 * skills at all.
 *
 * The records are one document, `skill-links.json`, which `tests/contract.rs`
 * writes through the engine's own envelope and `SkillsLinked` and serves from the
 * same file, so the runs the Task tab renders here are the runs those contract
 * tests hold the read API to.
 */
const SKILL_LINKS = z
  .object({
    runs: z
      .array(
        z.object({
          run_id: z.string().regex(/^[A-Za-z0-9._-]+$/u),
          stream: z.string().min(1),
          launch: z.record(z.string(), z.unknown()),
          records: z
            .array(
              z.object({
                source: z.literal("pipeline"),
                kind: z.string().min(1),
                node: z.string().min(1).optional(),
                payload: z.record(z.string(), z.unknown()),
              }),
            )
            .min(1),
        }),
      )
      .min(1),
  })
  .parse(
    JSON.parse(
      readFileSync(join(import.meta.dirname, "skill-links.json"), "utf8"),
    ),
  );

/** Write every run of the skill-links corpus under `root`, records a second apart. */
export function buildSkillLinksRuns(root) {
  mkdirSync(root, { recursive: true });
  for (const run of SKILL_LINKS.runs) {
    const dir = runDir(root, run.run_id);
    const [started] = run.records;
    writeJson(join(dir, "plan.json"), started.payload.plan);
    writeJson(join(dir, "launch.json"), {
      ...run.launch,
      started_at: stamp(HISTORIC),
    });
    const journal = new Journal(dir, run.stream, HISTORIC);
    for (const [index, record] of run.records.entries()) {
      const labels = {
        run_id: run.run_id,
        ...(record.node === undefined ? {} : { node: record.node }),
      };
      journal
        .advance(index === 0 ? 0 : 1)
        .emit(record.source, record.kind, labels, record.payload);
    }
    journal.write();
  }
}

/** The skill-links corpus's runs, by what each holds. */
export function skillLinksFacts() {
  const [recorded, unrecorded] = SKILL_LINKS.runs;
  return { run: recorded?.run_id, unrecorded: unrecorded?.run_id };
}

/** The event-list corpus and the every-kind corpus, as two runs under `root`. */
export function buildEventListRuns(root) {
  mkdirSync(root, { recursive: true });
  buildRecordedCorpus(root, recordedCorpus("event-list"));
  buildRecordedCorpus(root, recordedCorpus("every-kind"));
}

export function eventListFacts() {
  const list = recordedCorpus("event-list");
  const every = recordedCorpus("every-kind");
  return { run: list.run_id, every: every.run_id, every_node: every.node };
}

/** The message-drawer corpus: one run holding a channel message of each kind. */
export function buildMessageDrawerRuns(root) {
  mkdirSync(root, { recursive: true });
  buildRecordedCorpus(root, recordedCorpus("message-drawer"));
}

export function messageDrawerFacts() {
  return { run: recordedCorpus("message-drawer").run_id };
}

export function commandStepsFacts() {
  return {
    run: COMMAND_STEPS.run_id,
    hook: COMMAND_STEPS.hook,
    logs: COMMAND_STEPS.logs,
  };
}

/**
 * A run shaped like the large ones a measurement on a real host found three views
 * failing on, at the size a journey can afford.
 *
 * - Its id and one node's id together run past the identifier limit, so the key
 *   a dispatch is grouped by cannot be formed for that node, and that node's
 *   harness launch has no recorded end: the run-scope timeline serves that span
 *   with no `dispatch_id` at all, never a `null`.
 * - `LARGE_RUN_VIEWS.history` holds a long unbroken run of `change-check`
 *   records behind its latest window, so a page read back lands wholly inside one
 *   collapsed run; only the records before that run are anything else.
 * - `LARGE_RUN_VIEWS.offGraph` recorded work under this run and is on no graph:
 *   the plan never named it, as a node a live edit replaced is named by none,
 *   and the run's closing result names it `cancelled`;
 *   `LARGE_RUN_VIEWS.unrecorded` is off the graph and named by no result.
 * - `LARGE_RUN_VIEWS.onlyChecks` recorded nothing but checks, so reading its
 *   history back to the start never shows another row.
 */
export const LARGE_RUN_VIEWS = {
  run: "Keep-every-view-of-a-long-run-whole-however-long-its-name-grows--and-open-each-node-it-recorded-work-for",
  history: "checks",
  unkeyed: "harness-outlived-its-dispatch-key",
  offGraph: "replaced-before-the-graph-settled",
  /** Off the graph too, and named by no result: nothing records its status. */
  unrecorded: "dropped-with-no-result",
  /** A node whose whole history is checks: read back, it shows nothing new. */
  onlyChecks: "only-checks",
  /**
   * The checks behind the history node's latest window: more than a page holds,
   * so the page read back lands wholly among them.
   */
  checks: 400,
  /**
   * The varied rows before the checks: more than the rest of the page that
   * reaches past the checks, so the reading gains rows with history still left.
   */
  earliest: 250,
  /** The varied rows after them, fewer than the latest window holds. */
  tail: 20,
  historyId: "01a00d0f-c094-7660-b26c-8a53baaf9e00",
};

/**
 * Record one of three ordinary repository kinds for each {@link squareFree}
 * letter. Each is written as its own literal call, which is how
 * `packages/timeline-categories` reads the kinds this corpus writes.
 */
function emitVaried(journal, letter, labels) {
  const payload = { remote: "origin" };
  if (letter === 0) journal.advance(1).emit("vcs", "fetch", labels, payload);
  else if (letter === 1)
    journal.advance(1).emit("vcs", "push", labels, payload);
  else journal.advance(1).emit("vcs", "lock-acquired", labels, payload);
}

/**
 * `length` letters of three in which no sequence of any length is ever repeated
 * back to back — the word Thue built from the Thue–Morse sequence, counting the
 * ones between consecutive zeros — so the event list, which collapses any
 * back-to-back repeat into one block, collapses none of them.
 */
function squareFree(length) {
  const morse = (n) => {
    let ones = 0;
    for (let bits = n; bits > 0; bits >>= 1) ones += bits & 1;
    return ones % 2;
  };
  const letters = [];
  let run = 0;
  for (let n = 1; letters.length < length; n += 1) {
    if (morse(n) === 0) {
      letters.push(run);
      run = 0;
    } else run += 1;
  }
  return letters;
}

/** Write the large-run views corpus under `root`: one settled run. */
export function buildLargeRunViews(root) {
  mkdirSync(root, { recursive: true });
  const {
    run: runId,
    history,
    unkeyed,
    offGraph,
    unrecorded,
  } = LARGE_RUN_VIEWS;
  const { dir, journal } = plannedRun(
    root,
    runId,
    [
      [history, "Wait out the required checks"],
      [unkeyed, "Run under a name too long to key"],
      [LARGE_RUN_VIEWS.onlyChecks, "Record nothing but checks"],
    ],
    HISTORIC,
  );
  // The result the driver wrote as it closed out, which still names the node
  // a live edit took off the graph, in the words the run recorded for it.
  writeJson(join(dir, "result.json"), {
    run_id: runId,
    state: "complete",
    ok: false,
    nodes: [
      { id: history, status: "done", outcome: "merged" },
      { id: unkeyed, status: "done", outcome: "merged" },
      {
        id: offGraph,
        status: "cancelled",
        outcome: "task-failed-change-open",
        superseded_by: unkeyed,
      },
    ],
  });
  const run = { run_id: runId };
  const node = (id) => ({ ...run, node: id });
  journal.advance(1).emit("pipeline", "node-dispatched", {
    ...node(history),
    persona: "worker",
  });
  // The records before the run of checks, in an order that never repeats back
  // to back, so none collapse: what a reader paging back reaches.
  const varied = squareFree(LARGE_RUN_VIEWS.earliest + LARGE_RUN_VIEWS.tail);
  for (let index = 0; index < LARGE_RUN_VIEWS.earliest; index += 1)
    emitVaried(journal, varied[index], node(history));
  for (let index = 0; index < LARGE_RUN_VIEWS.checks; index += 1) {
    journal.advance(1).emit("vcs", "change-check", node(history), {
      name: `check ${index}`,
      required: false,
      status: "completed",
      conclusion: "success",
      state: "success",
    });
  }
  // Never repeating back to back either, so none of the latest rows collapse.
  for (let index = 0; index < LARGE_RUN_VIEWS.tail; index += 1)
    emitVaried(
      journal,
      varied[LARGE_RUN_VIEWS.earliest + index],
      node(history),
    );
  journal.advance(1).emit("pipeline", "node-settled", node(history), {
    status: "done",
    outcome: "merged",
    branch: "feature/checks",
  });
  journal.advance(1).emit("pipeline", "node-dispatched", {
    ...node(unkeyed),
    persona: "worker",
  });
  journal.advance(1).emit("pipeline", "node-settled", node(unkeyed), {
    status: "done",
    outcome: "merged",
    branch: "feature/unkeyed",
  });
  // Work recorded for a node the plan never named.
  journal.advance(1).emit("pipeline", "node-dispatched", {
    ...node(offGraph),
    persona: "worker",
  });
  const member = {
    ...node(offGraph),
    member: "worker",
    persona: "worker",
    session: `${streamOf(runId)}.worker`,
  };
  journal.advance(1).emit("agentgraph", "member-started", member, {});
  journal.advance(1).emit("agentgraph", "turn-started", member, {
    turn: 1,
    role: "assistant",
    instruction: "Carry on with the plan.",
    model: "a-model",
  });
  journal.advance(1).emit("agentgraph", "turn-completed", member, {
    turn: 1,
    role: "assistant",
  });
  journal.advance(1).emit("vcs", "push", node(offGraph), { remote: "origin" });
  journal.advance(1).emit("pipeline", "node-settled", node(offGraph), {
    status: "failed",
    detail: "replaced by a live edit",
  });
  journal
    .advance(1)
    .emit("vcs", "push", { ...node(unrecorded) }, { remote: "origin" });
  for (let index = 0; index < LARGE_RUN_VIEWS.checks; index += 1) {
    journal
      .advance(1)
      .emit("vcs", "change-check", node(LARGE_RUN_VIEWS.onlyChecks), {
        name: `check ${index}`,
        required: false,
        status: "completed",
        conclusion: "success",
        state: "success",
      });
  }
  journal.write();
  // The unkeyed node's launch, with no history file behind it: a harness record
  // with no recorded finish.
  const store = join(root, "..", "oneharness-history");
  mkdirSync(join(store, HARNESS_PROJECT), { recursive: true });
  writePointerFile(dir, [
    pointerLine(
      store,
      "worker-unkeyed-20260817T000100Z-3163902",
      LARGE_RUN_VIEWS.historyId,
      "claude-code",
      stamp(
        HISTORIC +
          (LARGE_RUN_VIEWS.earliest + LARGE_RUN_VIEWS.checks + 30) * 1000,
      ),
      agentLabels(runId, "node", unkeyed, 1),
    ),
  ]);
}

/** What the large-run views corpus wrote, published beside it. */
export function largeRunViewsFacts() {
  return LARGE_RUN_VIEWS;
}

/** The recorded timeline and its stop-boundary recovery variants. */
function buildRecordedTimelines(root) {
  const original = JSON.parse(
    readFileSync(new URL("./timeline-recorded.json", import.meta.url), "utf8"),
  );
  writeRecordedTimeline(root, original);
  // A replay with harness-only records proves they cannot consume graph idle.
  const harnesses = structuredClone(original);
  harnesses.run_id = `${original.run_id}-harnesses`;
  harnesses.launch.run_id = harnesses.run_id;
  for (const record of harnesses.records) {
    record.labels["onepipeline.run_id"] = harnesses.run_id;
    if (record.source !== "agentgraph") record.labels.run_id = harnesses.run_id;
  }
  writeRecordedTimeline(root, harnesses);
  const historyStore = join(root, "..", "timeline-harness-history");
  mkdirSync(join(historyStore, HARNESS_PROJECT), { recursive: true });
  const observerStart = stamp(Date.parse(original.records[0].ts) + 1000);
  const workerStart = original.records.find(
    (record) => record.kind === "node-dispatched",
  ).ts;
  const pointers = [];
  for (const [name, id, scope, started, finished] of [
    [
      "timeline-observer",
      "01a00d0f-c094-7660-b26c-8a53baaf9e01",
      "observer",
      observerStart,
      stamp(Date.parse(observerStart) + 42_000),
    ],
    [
      "timeline-worker",
      "01a00d0f-c094-7660-b26c-8a53baaf9e02",
      "node",
      workerStart,
      null,
    ],
  ]) {
    const session = `${name}-20261013T000000Z-1`;
    writeFileSync(
      join(historyStore, HARNESS_PROJECT, `${session}.jsonl`),
      harnessSessionRecord(
        id,
        session,
        `${name} transcript`,
        started,
        finished,
      ),
    );
    pointers.push(
      pointerLine(
        historyStore,
        session,
        id,
        "claude-code",
        started,
        agentLabels(
          harnesses.run_id,
          scope,
          scope === "node" ? original.node : undefined,
          scope === "node" ? 1 : undefined,
        ),
      ),
    );
  }
  writePointerFile(join(root, harnesses.run_id), pointers);
  const retries = JSON.parse(
    readFileSync(new URL("./timeline-retries.json", import.meta.url), "utf8"),
  );
  writeRecordedTimeline(root, retries);
  // Producer-stamped progress boundaries are hidden by the real planner
  // profile; gate milestones remain, while all graph activity is excluded.
  const filtered = structuredClone(retries);
  filtered.run_id = `${retries.run_id}-filtered`;
  filtered.launch.run_id = filtered.run_id;
  for (const record of filtered.records) {
    record.labels["onepipeline.run_id"] = filtered.run_id;
    if (record.source !== "agentgraph") record.labels.run_id = filtered.run_id;
    if (["node-dispatched", "node-settled"].includes(record.kind))
      record.labels.significance = "progress";
    if (record.kind === "gate-run") record.labels.significance = "milestone";
  }
  writeRecordedTimeline(root, filtered);
  for (const terminal of original.terminations) {
    const corpus = structuredClone(original);
    corpus.run_id = `${original.run_id}-${terminal.kind}`;
    corpus.launch.run_id = corpus.run_id;
    const end = corpus.records.find(
      (record) => record.kind === "node-settled",
    ).ts;
    corpus.records = corpus.records.filter(
      (record) =>
        ![
          "node-settled",
          "member-settled",
          "graph-settled",
          "session-closed",
        ].includes(record.kind),
    );
    corpus.records.push({
      v: 2,
      ts: end,
      stream: "recorded-termination",
      seq: 0,
      source: "pipeline",
      kind: terminal.kind,
      payload: terminal.payload,
      labels: { run_id: corpus.run_id },
      artifacts: [],
    });
    for (const [index, late] of corpus.late_records.entries()) {
      corpus.records.push({
        v: 2,
        ts: "2026-10-15T10:25:01.000Z",
        stream: "recorded-termination",
        seq: index + 1,
        source: "pipeline",
        kind: late.kind,
        payload: late.payload,
        labels: { run_id: corpus.run_id },
        artifacts: [],
      });
    }
    for (const record of corpus.records) {
      record.labels["onepipeline.run_id"] = corpus.run_id;
      if (record.source === "pipeline" || record.source === "vcs")
        record.labels.run_id = corpus.run_id;
    }
    if (terminal.kind === "run-stopped") {
      const clipped = structuredClone(corpus);
      clipped.run_id = `${original.run_id}-clipping`;
      clipped.launch.run_id = clipped.run_id;
      const gate = original.records.find(
        (record) => record.kind === "gate-run",
      );
      for (const [index, id] of ["late-gate-a", "late-gate-b"].entries()) {
        const record = structuredClone(gate);
        record.stream = "recorded-late-work";
        record.seq = index;
        record.ts = `2026-10-15T10:25:0${index + 2}.000Z`;
        record.artifacts = [{ id, kind: "log", bytes: 0 }];
        clipped.records.push(record);
      }
      const close = structuredClone(
        original.records.find((record) => record.kind === "session-closed"),
      );
      close.stream = "recorded-late-work";
      close.seq = 2;
      close.ts = "2026-10-15T10:25:04.000Z";
      clipped.records.push(close);
      for (const record of clipped.records) {
        record.labels["onepipeline.run_id"] = clipped.run_id;
        if (record.source !== "agentgraph")
          record.labels.run_id = clipped.run_id;
      }
      writeRecordedTimeline(root, clipped);
    }
    writeRecordedTimeline(root, corpus);
  }
}

/** Write producer timestamps and identities without renumbering the journal. */
function writeRecordedTimeline(root, corpus) {
  const dir = join(root, corpus.run_id);
  mkdirSync(dir, { recursive: true });
  writeJson(join(dir, "plan.json"), corpus.plan);
  writeJson(join(dir, "launch.json"), corpus.launch);
  writeFileSync(
    join(dir, "events.jsonl"),
    `${corpus.records.map((record) => JSON.stringify(record)).join("\n")}\n`,
  );
  for (const record of corpus.records) {
    if (record.kind === "member-started")
      declareGraph(root, record.stream, [record.labels.member]);
  }
}

/** A converged failure with a driver proved gone on this host, for header journeys. */
export function writeFailedHeaderRun(root) {
  const runId = "dag-ui-header-failed";
  const dir = runDir(root, runId);
  const plan = {
    schema_version: 2,
    goal: { text: "Show an ended failure" },
    concurrency: 1,
    tasks: [
      {
        id: "failed",
        persona: "worker",
        task: "## What\nExercise a failure.\n\n## Acceptance criteria\nThe failure is recorded.",
      },
    ],
  };
  writeJson(join(dir, "plan.json"), plan);
  writeJson(join(dir, "launch.json"), {
    ...launch(runId, "codex", CODEX_SESSION, stamp(HISTORIC), 0x7ffffff0),
    host: thisHost(),
  });
  writeJson(join(dir, "result.json"), {
    run_id: runId,
    state: "failed",
    ok: false,
    nodes: [{ id: "failed", status: "failed" }],
  });
  const journal = new Journal(dir, streamOf(runId), HISTORIC);
  journal.emit("pipeline", "run-started", { run_id: runId }, { plan });
  journal.advance(1).emit("pipeline", "node-dispatched", {
    run_id: runId,
    node: "failed",
    persona: "worker",
  });
  journal
    .advance(1)
    .emit(
      "pipeline",
      "node-settled",
      { run_id: runId, node: "failed" },
      { status: "failed" },
    );
  journal.write();
  return runId;
}

/** The project-centric corpus's run whose name and kind outgrow their row. */
const LONG_NAMED_RUN =
  "a-run-whose-name-is-far-longer-than-any-navigation-row-can-show";

/** A project's six kinds, a copy-origin main, an ungrouped run and an ended legacy run. */
export function buildProjectCentricRuns(root) {
  mkdirSync(root, { recursive: true });
  const project = "local-md:project-centric";
  const kinds = [
    "planning",
    "spikes",
    "main",
    "finalize",
    "design",
    "follow-ups",
  ];
  for (const [index, kind] of kinds.entries()) {
    const run = `project-${kind}`;
    writeEventlessRun(root, run, "claude-code", SUPERVISOR_SESSION);
    const dir = join(root, run);
    const record = launch(
      run,
      "claude-code",
      SUPERVISOR_SESSION,
      stamp(HISTORIC + index * 1000),
      4248,
    );
    Object.assign(record, {
      project: kind === "main" ? "local-md:board-copy" : project,
      labels: { kind },
      ...(kind === "main" ? { project_origin: project } : { group: project }),
    });
    writeJson(join(dir, "launch.json"), record);
    const journal = new Journal(dir, streamOf(run), HISTORIC + index * 1000);
    journal.emit("pipeline", "run-started", { run_id: run }, {});
    journal.write();
  }
  for (const [id, started, activity] of [
    ["order-tied-a", HISTORIC, HISTORIC],
    ["order-tied-b", HISTORIC, HISTORIC],
    ["order-tied-active", HISTORIC, HISTORIC + 1000],
    ["order-undated-old", undefined, HISTORIC],
    ["order-undated-active", undefined, HISTORIC + 1000],
  ]) {
    writeEventlessRun(root, id);
    const recordPath = join(root, id, "launch.json");
    const record = launch(id, "a-plain-shell", "", undefined, 4248);
    Object.assign(record, {
      group: "local-md:ordering",
      ...(started === undefined ? {} : { started_at: stamp(started) }),
    });
    writeJson(recordPath, record);
    const journal = new Journal(join(root, id), streamOf(id), activity);
    journal.emit("pipeline", "run-started", { run_id: id }, {});
    journal.write();
  }
  // A name and a tag longer than a row: the row keeps them aligned on its one line.
  writeEventlessRun(root, LONG_NAMED_RUN);
  writeJson(join(root, LONG_NAMED_RUN, "launch.json"), {
    ...launch(LONG_NAMED_RUN, "a-plain-shell", "", stamp(HISTORIC), 4248),
    labels: { kind: "a-very-long-kind-of-run-that-outgrows-its-tag" },
    group: "local-md:long-names",
  });
  writeEventlessRun(root, "project-ungrouped");
  writeEventlessRun(root, "project-unfamiliar");
  const unfamiliar = join(root, "project-unfamiliar", "launch.json");
  writeJson(unfamiliar, {
    ...launch("project-unfamiliar", "a-plain-shell", "", stamp(HISTORIC), 4248),
    labels: { kind: "field-research" },
    group: "local-md:another-project",
  });
  // No labels or group were recorded at launch. The fixture entry point invokes
  // the pinned engine's label verb after this ended journal has been written.
  writeEventlessRun(root, "project-before-labels");
  const dir = join(root, "project-before-labels");
  const journal = new Journal(
    dir,
    streamOf("project-before-labels"),
    HISTORIC - 10000,
  );
  journal.emit(
    "pipeline",
    "run-started",
    { run_id: "project-before-labels" },
    {},
  );
  journal
    .advance(1)
    .emit(
      "pipeline",
      "run-stopped",
      { run_id: "project-before-labels" },
      { forced: false },
    );
  journal.write();
}

/**
 * Two runs each labelled as launched for the other, and one labelled as
 * launched for itself: loops no launcher means.
 */
const PARENT_LOOP = {
  project: "local-md:parent-loop",
  runs: ["loop-first", "loop-second"],
  self: "loop-self",
};

/**
 * A runs root whose two runs' `labels.parent` name each other, and a third's
 * names itself, as a relabel gone wrong would leave them: what the sidebar must
 * still draw, each run once.
 */
export function buildParentLoopRuns(root) {
  mkdirSync(root, { recursive: true });
  const [first, second] = PARENT_LOOP.runs;
  for (const [index, [run, parent]] of [
    [first, second],
    [second, first],
    [PARENT_LOOP.self, PARENT_LOOP.self],
  ].entries()) {
    writeEventlessRun(root, run, "claude-code", SUPERVISOR_SESSION);
    const dir = join(root, run);
    const record = launch(
      run,
      "claude-code",
      SUPERVISOR_SESSION,
      stamp(HISTORIC + index * 1000),
      4248,
    );
    Object.assign(record, { project: PARENT_LOOP.project });
    writeJson(join(dir, "launch.json"), record);
    const journal = new Journal(dir, streamOf(run), HISTORIC + index * 1000);
    journal.emit("pipeline", "run-started", { run_id: run }, {});
    journal.write();
    writeJson(join(dir, "labels.json"), {
      schema_version: 1,
      labels: { parent },
      unlabel: [],
      set_at: "2026-10-22T00:00:00Z",
      set_by: { launcher: "journey", session: "journey" },
    });
  }
}

/** What the parent-loop journey reads of its corpus. */
export function parentLoopFacts() {
  return {
    project: "parent-loop",
    runs: PARENT_LOOP.runs,
    self: PARENT_LOOP.self,
  };
}

/**
 * The launched-runs corpus: one planning run whose command step launched a run
 * twice — a first try that ended and the one now at work — with a run launched in
 * turn by a step of that one, and the runs that name a parent some other way.
 */
const LAUNCHED = {
  project: "local-md:seat-booking",
  parent: "seat-booking-planning",
  step: "spikes",
  newest: "seat-booking-spikes",
  newestSteps: ["compare", "measure", "report"],
  earlier: "seat-booking-spikes-first-try",
  /** Launched by the newest child's own step. */
  grandchild: "seat-booking-load-test",
  grandchildStep: "measure",
  /** Launched when the parent ended, so by no step of it. */
  hooked: "seat-booking-follow-ups",
  /** Recorded before the engine said what launched a run: its label alone names one. */
  labelled: "seat-booking-legacy",
  /** Launched by a run nobody holds any more. */
  orphan: "seat-booking-orphan",
  gone: "seat-booking-removed",
  loop: ["seat-booking-loop-one", "seat-booking-loop-two"],
};

export function launchedRunsFacts() {
  return LAUNCHED;
}

/** Write the launched-runs corpus under `root`. */
export function buildLaunchedRuns(root) {
  mkdirSync(root, { recursive: true });
  const minute = 60 * 1000;
  // Driven from another host, so what was written in the last minutes is at work;
  // or launched here by a process that is gone, so what is not finished ended.
  const launchedAt = (minutesAgo, here = false) => ({
    start: now() - minutesAgo * minute,
    here,
  });
  const chain = (...ids) =>
    ids.map((id, index) => ({
      id,
      persona: "worker",
      ...(index === 0 ? {} : { deps: [ids[index - 1]] }),
      task: readableTask(`Do ${id}.`),
    }));
  const run = (id, { when, kind, launchedBy, parent, tasks }, record) => {
    const journal = readableRun(root, id, tasks, when);
    record?.(journal);
    journal.write();
    const dir = join(root, id);
    const path = join(dir, "launch.json");
    writeJson(path, {
      ...z
        .record(z.string(), z.unknown())
        .parse(JSON.parse(readFileSync(path, "utf8"))),
      project: LAUNCHED.project,
      labels: {
        ...(kind === undefined ? {} : { kind }),
        ...(parent === undefined ? {} : { parent }),
      },
      ...(launchedBy === undefined ? {} : { launched_by: launchedBy }),
    });
  };
  const { parent, step, newest, newestSteps } = LAUNCHED;
  const byStep = { run_id: parent, node_id: step };

  run(
    parent,
    {
      when: launchedAt(12),
      kind: "planning",
      tasks: [
        { id: "brief", persona: "worker", task: readableTask("Brief it.") },
        {
          id: step,
          kind: "command",
          command: ["planctl", "launch", newest, "--wait"],
          deps: ["brief"],
          task: "Run the spikes and wait for them.",
        },
        {
          id: "finalize",
          persona: "worker",
          deps: [step],
          task: readableTask("Finalize the plan."),
        },
      ],
    },
    (journal) => {
      readableNode(journal, parent, "brief", "done");
      readableNode(journal, parent, step);
    },
  );
  run(
    LAUNCHED.earlier,
    {
      when: launchedAt(11, true),
      kind: "spikes",
      launchedBy: byStep,
      tasks: chain("compare", "measure"),
    },
    (journal) => {
      readableNode(journal, LAUNCHED.earlier, "compare", "done");
      readableNode(journal, LAUNCHED.earlier, "measure", "failed", {
        detail: "the load generator never started",
      });
    },
  );
  run(
    newest,
    {
      when: launchedAt(8),
      kind: "spikes",
      launchedBy: byStep,
      tasks: chain(...newestSteps),
    },
    (journal) => {
      readableNode(journal, newest, newestSteps[0], "done");
      readableNode(journal, newest, newestSteps[1]);
    },
  );
  run(
    LAUNCHED.grandchild,
    {
      when: launchedAt(6),
      kind: "load",
      launchedBy: { run_id: newest, node_id: LAUNCHED.grandchildStep },
      tasks: chain("load"),
    },
    (journal) => readableNode(journal, LAUNCHED.grandchild, "load"),
  );
  const others = [
    [LAUNCHED.hooked, { launchedBy: { run_id: parent } }],
    [LAUNCHED.labelled, { parent }],
    [LAUNCHED.orphan, { launchedBy: { run_id: LAUNCHED.gone, node_id: step } }],
    [LAUNCHED.loop[0], { parent: LAUNCHED.loop[1] }],
    [LAUNCHED.loop[1], { parent: LAUNCHED.loop[0] }],
  ];
  for (const [index, [id, named]] of others.entries())
    run(
      id,
      {
        when: launchedAt(60 + index),
        kind: "follow-ups",
        tasks: chain("work"),
        ...named,
      },
      (journal) => readableNode(journal, id, "work", "done"),
    );
}

export function projectCentricFacts() {
  return {
    project: "local-md:project-centric",
    kinds: ["planning", "spikes", "main", "finalize", "design", "follow-ups"],
    longNamedRun: LONG_NAMED_RUN,
  };
}

/**
 * One plan's runs as a host that plans, spikes and follows up on it records
 * them: the main run launched from the plan's project by session S, its planning
 * run launched from the planner's own project into the plan's group (`--group`)
 * by session T — the plan's newest root run — a spikes run launched for the
 * planning run, a follow-ups run launched for the main run, a run with no kind
 * and no recorded session, and a run waiting on a person. Each run's id starts
 * with the plan's name, but the planning run's, which starts with its own.
 *
 * `arrival` is a newer root run of the plan launched by S, written beside the
 * runs root rather than in it: a journey moves it in to have it arrive.
 */
const PLAN_NAVIGATION = {
  project: "local-md:approval-board",
  name: "approval-board",
  planner: { project: "local-md:planner", name: "planner" },
  runs: {
    main: "approval-board-main",
    planning: "planner-approval-board",
    spikes: "approval-board-spikes",
    followUps: "approval-board-follow-ups",
    noKind: "approval_board--adhoc",
    waiting: "approval-board",
  },
  arrival: "approval-board-main-2",
};

/** The plan-navigation corpus's newest root run, held back until a journey moves it in. */
export const planNavigationArrivals = (workspace) =>
  join(workspace, "arrivals");

/**
 * Write one run of the plan-navigation corpus: its plan, its launch, its labels
 * and a journal that leaves it in the state `shape` names, `minutes` after the
 * corpus's hour began.
 */
function writePlanNavigationRun(root, run) {
  const dir = runDir(root, run.id);
  const project = run.project ?? PLAN_NAVIGATION.project;
  const human = run.shape === "waiting";
  const plan = {
    schema_version: 3,
    goal: { text: `Carry out ${run.id}` },
    name: run.name ?? PLAN_NAVIGATION.name,
    concurrency: 1,
    tasks: human
      ? [{ id: "approve", kind: "human", task: "Approve the change." }]
      : [{ id: "work", persona: "worker", task: readableTask("Do it.") }],
  };
  writeJson(join(dir, "plan.json"), plan);
  const start =
    run.minutes === undefined
      ? now() - 60 * 1000
      : now() - 3 * 60 * 60 * 1000 + run.minutes * 60 * 1000;
  // Driven here by a pid the kernel never gives out, so its driver is proved
  // gone; anywhere else, how recently it wrote is all that says it is driven.
  const here = ["waiting", "failed", "driver-dead"].includes(run.shape);
  writeJson(join(dir, "launch.json"), {
    ...launch(
      run.id,
      run.session === undefined ? "a-plain-shell" : run.session.launcher,
      run.session?.key ?? "",
      stamp(start),
      here ? 0x7ffffff0 : 4260,
    ),
    project,
    ...(here ? { host: thisHost() } : {}),
    ...(run.group === undefined ? {} : { group: run.group }),
  });
  const journal = new Journal(dir, streamOf(run.id), start);
  journal.emit("pipeline", "run-started", { run_id: run.id }, { plan });
  if (run.shape === "complete") readableNode(journal, run.id, "work", "done");
  else if (run.shape === "failed")
    readableNode(journal, run.id, "work", "failed", { detail: "it broke" });
  else if (run.shape === "stopped") {
    readableNode(journal, run.id, "work");
    journal.advance(2).emit("pipeline", "run-stopped", { run_id: run.id });
  } else if (run.shape === "running") {
    // Written a minute ago, from another host: driven, and at work.
    journal.at = now() - 60 * 1000;
    readableNode(journal, run.id, "work");
  } else if (!human) readableNode(journal, run.id, "work");
  journal.write();
  const labels = {
    ...(run.kind === undefined ? {} : { kind: run.kind }),
    ...(run.parent === undefined ? {} : { parent: run.parent }),
  };
  if (Object.keys(labels).length > 0)
    writeJson(join(dir, "labels.json"), {
      schema_version: 1,
      labels,
      unlabel: [],
      set_at: "2026-10-22T00:00:00Z",
      set_by: { launcher: "journey", session: "journey" },
    });
}

/**
 * Write the plan-navigation corpus: the plan's runs under `root`, the
 * launching sessions' history beside it, and its newer root run under
 * {@link planNavigationArrivals}.
 */
export function buildPlanNavigationRuns(root, workspace) {
  mkdirSync(root, { recursive: true });
  cpSync(LAUNCHING_HISTORY, launchingHistoryDir(workspace), {
    recursive: true,
  });
  const s = { key: SESSION_S, launcher: "claude-code" };
  const t = { key: SESSION_T, launcher: "codex" };
  const { runs, planner } = PLAN_NAVIGATION;
  for (const run of [
    { id: runs.main, kind: "main", session: s, minutes: 0, shape: "complete" },
    {
      id: runs.followUps,
      kind: "follow-ups",
      parent: runs.main,
      session: s,
      minutes: 10,
      shape: "running",
    },
    { id: runs.noKind, minutes: 20, shape: "idle" },
    {
      id: runs.waiting,
      kind: "review",
      session: s,
      minutes: 30,
      shape: "waiting",
    },
    {
      id: runs.planning,
      kind: "planning",
      project: planner.project,
      name: planner.name,
      group: PLAN_NAVIGATION.project,
      session: t,
      minutes: 40,
      shape: "stopped",
    },
    {
      id: runs.spikes,
      kind: "spikes",
      parent: runs.planning,
      session: t,
      minutes: 50,
      shape: "failed",
    },
  ])
    writePlanNavigationRun(root, run);
  writePlanNavigationRun(planNavigationArrivals(workspace), {
    id: PLAN_NAVIGATION.arrival,
    kind: "main",
    session: s,
    shape: "driver-dead",
  });
}

/** What the plan-navigation journeys read of their corpus. */
export function planNavigationFacts() {
  return {
    ...PLAN_NAVIGATION,
    sessions: { main: SESSION_S, planning: SESSION_T },
  };
}

/**
 * The run whose turns are read whole from their transcripts, and the run recorded
 * before references whose sessions are read the best way each can be.
 */
export const TRANSCRIPTS_RUN = "dag-ui-transcripts";
export const TRANSCRIPTS_LEGACY_RUN = "dag-ui-transcripts-legacy";

/**
 * The real sessions this corpus's history store is built from: recorded on an
 * operator's host, trimmed and redacted (`tests/fixtures/history/README.md`).
 */
const RECORDED_HISTORY = new URL(
  "../../../tests/fixtures/history/",
  import.meta.url,
);
const RECORDED_JUDGE = {
  project: "home-operator-projects-ai-orchestrator",
  session:
    "design-doc-1791501848591-2551400-worker-judge-20261008T232956Z-2575155",
};

/** The last words of every text a journey reads to its end. */
export const TRANSCRIPT_SENTINELS = {
  instruction:
    "The whole instruction ends with this sentence, after the bound.",
  output: "The whole output ends with this line, past sixty-four KiB.",
  report: "The whole report ends with this sentence, past four thousand.",
  reportHead: "The report opens with this sentence.",
  session: "The whole drafting prompt ends with this sentence.",
  log: "The gate log ends with this line.",
};

/** The gate log the reported node stored, longer than a log is served as. */
export const TRANSCRIPT_LOG = "artifact-transcripts-gate";

/** One recorded session's lines, as the fixture file holds them. */
function recordedLines({ project, session }) {
  return readFileSync(
    new URL(`${project}/${session}.jsonl`, RECORDED_HISTORY),
    "utf8",
  )
    .split("\n")
    .filter(Boolean)
    .map((line) => JSON.parse(line));
}

/** When the recorded judge turn began, as its session's name says. */
const RECORDED_JUDGE_STARTED = Date.parse("2026-10-08T23:29:56Z");

/**
 * A recorded event as far into a run begun at `started` as it was into its own: the
 * recording's measured times are a day of their own, and a conversation draws each
 * call at the time its history measured.
 */
function onClockOf(started, event) {
  const moved = (at) =>
    stamp(Date.parse(at) - RECORDED_JUDGE_STARTED + Date.parse(started));
  return {
    ...event,
    ...(event.started_at ? { started_at: moved(event.started_at) } : {}),
    ...(event.finished_at ? { finished_at: moved(event.finished_at) } : {}),
  };
}

/** `text`, grown past `bytes` with `filler`, ending on `sentinel`. */
function grown(text, filler, bytes, sentinel) {
  let whole = `${text}\n`;
  while (Buffer.byteLength(whole) < bytes) whole += filler;
  return `${whole}\n${sentinel}`;
}

/**
 * One invocation of the recorded judge turn, re-addressed and re-sized, as the
 * current oneharness writes one: an opening `run-started` line carrying the whole
 * prompt, then each event as it happened, then — for one that closed — the
 * closing line. The prompt and the read's output are grown past the recorder's
 * old bounds so a reader can be shown they arrive whole.
 */
function writeSession(store, { session, historyId, started, closed, prompt }) {
  const recorded = recordedLines(RECORDED_JUDGE);
  const close = recorded.find((line) => line.type === "run");
  const lines = [
    {
      type: "run-started",
      schema_version: "1.11",
      history_id: historyId,
      harness_id: close.harness_id,
      prompt,
      started,
    },
    ...recorded
      .filter((line) => line.type === "event")
      .map((line) => ({
        ...line,
        run_id: historyId,
        event: {
          ...onClockOf(started, line.event),
          output:
            line.event.index === 1
              ? grown(
                  line.event.output,
                  "test result: ok. 1 passed; 0 failed; 0 ignored\n",
                  70 * 1024,
                  TRANSCRIPT_SENTINELS.output,
                )
              : line.event.output,
        },
      })),
    ...(closed ? [{ ...close, history_id: historyId, session, prompt }] : []),
  ];
  const dir = join(store, RECORDED_JUDGE.project);
  mkdirSync(dir, { recursive: true });
  const path = join(dir, `${session}.jsonl`);
  writeFileSync(
    path,
    `${lines.map((line) => JSON.stringify(line)).join("\n")}\n`,
  );
  return path;
}

/** A narrating worker's message, at index 8 of its recorded transcript. */
const USAGE_LIMIT_WORDS = "You've hit your weekly limit · resets Mon 9:00 AM";

/**
 * What a narrating worker's invocation recorded, in oneharness's own event shape:
 * the recorded judge turn's three calls, with the agent's own words between them —
 * a thought before the first, a remark after it, a thought before the third — and
 * the recorded closing message last. Each carries the run-wide `index` its words
 * and calls share, which is the order a transcript has to show them in.
 */
const NARRATED_WORDS = {
  0: {
    kind: "reasoning",
    output: "Reading the design document before anything else.",
  },
  3: {
    kind: "message",
    output: "The document is there; checking the branch next.",
  },
  6: {
    kind: "reasoning",
    output: "Bash is disabled here, so the tasks are listed with Glob.",
  },
  // A conversation item read off the transcript rather than as a record's fields.
  8: {
    kind: "message",
    output: USAGE_LIMIT_WORDS,
  },
};

function narratedEvents() {
  const recorded = recordedLines(RECORDED_JUDGE)
    .filter((line) => line.type === "event")
    .map((line) => line.event);
  const calls = recorded.filter((event) => event.kind !== "message");
  const closing = recorded.filter((event) => event.kind === "message");
  const events = [];
  let call = 0;
  for (
    let index = 0;
    events.length < calls.length + Object.keys(NARRATED_WORDS).length;
    index += 1
  ) {
    const words = NARRATED_WORDS[index];
    events.push(
      words === undefined
        ? { ...calls[call++], index }
        : { name: null, input: null, ...words, index },
    );
  }
  for (const message of closing)
    events.push({ ...message, index: events.length });
  return events;
}

/**
 * The order a narrating turn's words and calls happened in, by kind and name; a
 * call and the result answering it are one entry. The last is the closing message.
 */
export const NARRATED_ORDER = narratedEvents()
  .filter((event) => event.kind !== "tool_result")
  .map((event) =>
    event.kind === "tool_call" ? `tool:${event.name}` : event.kind,
  );

/** [`writeSession`], for an invocation that narrated as it worked. */
function writeNarratedSession(
  store,
  { session, historyId, started, closed, prompt },
) {
  const close = recordedLines(RECORDED_JUDGE).find(
    (line) => line.type === "run",
  );
  const event = recordedLines(RECORDED_JUDGE).find(
    (line) => line.type === "event",
  );
  const lines = [
    {
      type: "run-started",
      schema_version: "1.11",
      history_id: historyId,
      harness_id: close.harness_id,
      prompt,
      started,
    },
    ...narratedEvents().map((recorded) => ({
      ...event,
      run_id: historyId,
      event: onClockOf(started, recorded),
    })),
    ...(closed ? [{ ...close, history_id: historyId, session, prompt }] : []),
  ];
  const dir = join(store, RECORDED_JUDGE.project);
  mkdirSync(dir, { recursive: true });
  writeFileSync(
    join(dir, `${session}.jsonl`),
    `${lines.map((line) => JSON.stringify(line)).join("\n")}\n`,
  );
}

/** A `transcript` reference, as `oneagentgraph` 0.8 writes one. */
function transcriptAt(store, session, historyId, extra = {}) {
  return {
    history_dir: store,
    history_project: RECORDED_JUDGE.project,
    history_session: session,
    history_id: historyId,
    ...extra,
  };
}

/** The recorded judge turn's long prompt, grown past the old bound. */
const longPrompt = (sentinel) =>
  grown(
    recordedLines(RECORDED_JUDGE).find((line) => line.type === "run").prompt,
    "Read the whole plan out of the plan store, then land each node in order. ",
    6 * 1024,
    sentinel,
  );

/** The history ids and session files this corpus's store holds. */
export const TRANSCRIPT_SESSIONS = {
  died: {
    session: "node-scope-1792900000000-4400-worker-skill-20261024T000000Z-4401",
    historyId: "01a17000-0000-7000-8000-000000000001",
  },
  removed: {
    session: "node-scope-1792900000000-4400-worker-skill-20261024T000100Z-4402",
    historyId: "01a17000-0000-7000-8000-000000000002",
  },
  drafted: {
    session: "pr-author-1792900000001-4400-20261024T000200Z-4403",
    historyId: "01a17000-0000-7000-8000-000000000003",
  },
  live: {
    session: "node-scope-1792900000002-4400-worker-skill-20261024T000300Z-4404",
    historyId: "01a17000-0000-7000-8000-000000000004",
  },
  narrated: {
    session: "node-scope-1792900000003-4400-worker-skill-20261024T000400Z-4405",
    historyId: "01a17000-0000-7000-8000-000000000005",
  },
  narratedLive: {
    session: "node-scope-1792900000004-4400-worker-skill-20261024T000500Z-4406",
    historyId: "01a17000-0000-7000-8000-000000000006",
  },
  legacy: {
    session: "node-scope-1792800000000-4500-worker-skill-20261020T000000Z-4501",
    historyId: "01a16000-0000-7000-8000-000000000001",
  },
};

/** The relayed session ids, `{stream}.{member}`. */
const TRANSCRIPT_STREAM = "node-scope-1792900000000-4400";
const DRAFTED_STREAM = "pr-author-1792900000001-4400";
const LIVE_STREAM = "node-scope-1792900000002-4400";
const NARRATED_STREAM = "node-scope-1792900000003-4400";
const NARRATED_LIVE_STREAM = "node-scope-1792900000004-4400";

/** The tasks the transcripts run plans: what a reader opens each one for. */
const TRANSCRIPT_TASKS = [
  ["died", "A worker that died mid-turn, read whole from its history file."],
  ["drafted", "A change request drafter's standalone harness session."],
  ["reported", "A worker whose report is longer than a preview."],
  ["live", "A worker still in its turn."],
  ["narrated", "A settled worker that talked and reasoned between its calls."],
  ["narrated-live", "A worker talking and reasoning between its calls."],
];

/** The tasks the legacy run plans, one per reading a cut copy can get. */
const LEGACY_TASKS = [
  ["reported", "A member whose stored report holds the whole turn."],
  ["historied", "A member with no report, whose history file the run names."],
  ["neither", "A member with no report and no history file."],
];

function plannedRun(root, runId, tasks, start) {
  const dir = runDir(root, runId);
  const plan = {
    schema_version: 2,
    goal: { text: "Read every turn whole" },
    name: runId,
    concurrency: tasks.length,
    tasks: tasks.map(([id, what]) => ({
      id,
      persona: "worker",
      task: `## What\n${what}\n\n## Acceptance criteria\nIt is read whole`,
    })),
  };
  writeJson(join(dir, "plan.json"), plan);
  writeJson(
    join(dir, "launch.json"),
    launch(runId, "claude-code", CLAUDE_SESSION, stamp(start), 4243),
  );
  const journal = new Journal(dir, streamOf(runId), start);
  journal.runId = runId;
  journal.emit("pipeline", "run-started", { run_id: runId }, { plan });
  return { dir, journal };
}

/** The corpus the transcript journeys read, under `root`. */
export function buildTranscriptRuns(root) {
  mkdirSync(root, { recursive: true });
  const store = join(root, "..", "transcript-history");
  const start = now() - 10 * 60 * 1000;
  const S = TRANSCRIPT_SESSIONS;
  const instruction = longPrompt(TRANSCRIPT_SENTINELS.instruction);

  writeSession(store, {
    ...S.died,
    started: stamp(start),
    closed: false,
    prompt: instruction,
  });
  // A turn whose history file was there and is gone: written, then removed, as a
  // store that lost it leaves it.
  rmSync(
    writeSession(store, {
      ...S.removed,
      started: stamp(start),
      closed: true,
      prompt: instruction,
    }),
  );
  writeSession(store, {
    ...S.drafted,
    started: stamp(start),
    closed: true,
    prompt: longPrompt(TRANSCRIPT_SENTINELS.session),
  });
  writeSession(store, {
    ...S.live,
    started: stamp(start),
    closed: false,
    prompt: instruction,
  });

  const { dir, journal } = plannedRun(
    root,
    TRANSCRIPTS_RUN,
    TRANSCRIPT_TASKS,
    start,
  );
  const run = { run_id: TRANSCRIPTS_RUN };
  const recorded = recordedLines(RECORDED_JUDGE).filter(
    (line) => line.type === "event",
  );
  // A session's records go on the graph run's own stream where one is given,
  // which is what a settlement has to be on to spell the session it settles.
  const relayedSession = (
    stream,
    node,
    member,
    at,
    { on = journal, events = recorded, model, usage } = {},
  ) => {
    const labels = {
      ...run,
      node,
      member,
      persona: member,
      session: `${stream}.${member}`,
    };
    journal
      .advance(1)
      .emit("pipeline", "node-dispatched", { ...run, node, persona: member });
    on.at = journal.at;
    on.advance(1).emit("agentgraph", "member-started", labels, {});
    const startedAt = stamp(on.at);
    on.advance(1).emit("agentgraph", "turn-started", labels, {
      transcript: transcriptAt(store, at.session, at.historyId),
      turn: 1,
      role: "assistant",
      started_at: startedAt,
      ...(model === undefined ? {} : { model }),
    });
    for (const line of events) {
      on.advance(1).emit("agentgraph", "turn-activity", labels, {
        transcript: transcriptAt(store, at.session, at.historyId, {
          index: line.event.index,
          ...(line.event.tool_call_id
            ? { tool_call_id: line.event.tool_call_id }
            : {}),
        }),
        kind: line.event.kind,
        name: line.event.name,
        ...(line.event.tool_call_id
          ? { tool_call_id: line.event.tool_call_id }
          : {}),
        index: line.event.index,
      });
    }
    if (usage !== undefined)
      on.advance(1).emit("agentgraph", "turn-completed", labels, {
        turn: 1,
        role: "assistant",
        usage,
        started_at: startedAt,
        completed_at: stamp(on.at),
      });
    return labels;
  };

  // A worker that died in its second turn: its first read whole off a file that
  // never closed, its second pointing at a file the store no longer holds.
  const died = relayedSession(TRANSCRIPT_STREAM, "died", "worker", S.died);
  journal.advance(1).emit("agentgraph", "turn-started", died, {
    transcript: transcriptAt(store, S.removed.session, S.removed.historyId),
    turn: 2,
    role: "assistant",
    started_at: stamp(journal.at),
  });
  journal.advance(2).emit(
    "agentgraph",
    "member-died",
    { ...run, node: "died", member: "worker", persona: "worker" },
    {
      signal: "SIGKILL",
      detail: "the worker's process stopped mid-turn",
    },
  );
  journal.advance(1).emit(
    "pipeline",
    "node-settled",
    { ...run, node: "died" },
    {
      status: "failed",
      detail: "the worker died",
    },
  );

  // A drafter's standalone invocation, pointed at and never relayed turn by turn.
  journal.advance(1).emit("pipeline", "node-dispatched", {
    ...run,
    node: "drafted",
    persona: "pr-author",
  });
  journal.advance(1).emit(
    "agentgraph",
    "oneharness-session",
    { ...run, node: "drafted", member: "pr-author", persona: "pr-author" },
    {
      role: "agent",
      turn: 1,
      identity: "claude-code:alternate",
      history_id: S.drafted.historyId,
      history_dir: store,
      history_project: RECORDED_JUDGE.project,
      history_session: S.drafted.session,
    },
    [{ id: S.drafted.historyId, kind: "oneharness_session", bytes: 0 }],
  );
  journal.advance(1).emit(
    "pipeline",
    "node-settled",
    { ...run, node: "drafted" },
    {
      status: "done",
      outcome: "published",
    },
  );

  // A settled worker whose report is longer than the old preview.
  journal.advance(1).emit("pipeline", "node-dispatched", {
    ...run,
    node: "reported",
    persona: "worker",
  });
  const report = `${JSON.stringify(
    {
      schema_version: 8,
      control: null,
      verdicts: [
        {
          criterion: "it is read whole",
          met: true,
          reason: grown(
            TRANSCRIPT_SENTINELS.reportHead,
            "Every criterion was read against the branch it names. ",
            6000,
            TRANSCRIPT_SENTINELS.report,
          ),
        },
      ],
      usage: {},
    },
    null,
    2,
  )}\n`;
  const settled = journal.advance(1).lines.length;
  journal.emit(
    "agentgraph",
    "member-settled",
    { ...run, node: "reported", member: "worker", persona: "worker" },
    { completed: true, verdict: [], completion_reason: "it is read whole" },
    [
      {
        id: `report-${journal.stream}-reported`,
        kind: "report",
        bytes: report.length,
      },
    ],
  );
  journal.advance(1).emit(
    "pipeline",
    "node-settled",
    { ...run, node: "reported" },
    {
      status: "done",
      outcome: "merged",
      detail: "Gate completed successfully",
    },
    [{ id: TRANSCRIPT_LOG, kind: "log", bytes: 0 }],
  );

  // A worker still in its turn, whose history file the journey grows.
  relayedSession(LIVE_STREAM, "live", "worker", S.live);

  // Two workers that talked and reasoned between their calls: one settled, whose
  // report keeps only its tool activity, as onejudge's does, and one still in
  // its turn.
  const narrated = narratedEvents().map((event) => ({ event }));
  const narratedGraph = new Journal(dir, NARRATED_STREAM, journal.at);
  // Each invocation begins with its turn, so its calls are inside it.
  writeNarratedSession(store, {
    ...S.narrated,
    started: stamp(narratedGraph.at),
    closed: true,
    prompt: instruction,
  });
  // Its turn names its model and closes with what it used, so the conversation
  // view draws a turn whole: its model chip and its token chips.
  relayedSession(NARRATED_STREAM, "narrated", "worker", S.narrated, {
    on: narratedGraph,
    events: narrated,
    model: "a-model",
    usage: { input_tokens: 1200, output_tokens: 340 },
  });
  const narratedReport = `${JSON.stringify({
    schema_version: 12,
    transcript: {
      messages: [
        { role: "user", content: instruction },
        {
          role: "assistant",
          content: narrated.at(-1).event.output,
          events: narrated
            .map(({ event }) => event)
            .filter((event) => event.kind.startsWith("tool_"))
            .map(({ kind, name, input, output, index, tool_call_id }) => ({
              kind,
              name,
              input,
              output,
              index,
              tool_call_id,
            })),
        },
      ],
    },
    completion_reason: "it is read whole",
    control: null,
    supervisor_control: null,
  })}\n`;
  const narratedSettled = narratedGraph.advance(1).lines.length;
  narratedGraph.emit(
    "agentgraph",
    "member-settled",
    { ...run, node: "narrated", member: "worker", persona: "worker" },
    { completed: true, verdict: [], completion_reason: "it is read whole" },
    [
      {
        id: `report-${NARRATED_STREAM}`,
        kind: "report",
        bytes: narratedReport.length,
      },
    ],
  );
  journal.at = narratedGraph.at;
  journal
    .advance(1)
    .emit(
      "pipeline",
      "node-settled",
      { ...run, node: "narrated" },
      { status: "done", outcome: "merged" },
    );
  const narratedLiveGraph = new Journal(dir, NARRATED_LIVE_STREAM, journal.at);
  writeNarratedSession(store, {
    ...S.narratedLive,
    started: stamp(narratedLiveGraph.at),
    closed: false,
    prompt: instruction,
  });
  relayedSession(
    NARRATED_LIVE_STREAM,
    "narrated-live",
    "worker",
    S.narratedLive,
    { on: narratedLiveGraph, events: narrated },
  );
  journal.at = narratedLiveGraph.at;
  Journal.writeMerged(journal.path, [
    journal,
    narratedGraph,
    narratedLiveGraph,
  ]);
  retainReport(dir, journal.stream, settled, report);
  retainReport(dir, NARRATED_STREAM, narratedSettled, narratedReport);
  // A gate log longer than the end of it a log is served as.
  mkdirSync(join(dir, "artifacts"), { recursive: true });
  writeFileSync(
    join(dir, "artifacts", TRANSCRIPT_LOG),
    grown(
      "the first line the gate printed",
      "test result: ok. 1 passed; 0 failed; 0 ignored\n",
      80 * 1024,
      TRANSCRIPT_SENTINELS.log,
    ),
  );

  buildLegacyTranscriptRun(root, store, start);
}

/**
 * A run recorded before references: every turn record carries the recorder's
 * cut copy and flag, and nothing points at a transcript. One member left a
 * report; one left none but its history file is named by the run; one left
 * neither.
 */
function buildLegacyTranscriptRun(root, store, start) {
  const S = TRANSCRIPT_SESSIONS;
  const whole = longPrompt(TRANSCRIPT_SENTINELS.instruction);
  writeSession(store, {
    ...S.legacy,
    started: stamp(start),
    closed: true,
    prompt: whole,
  });
  const { dir, journal } = plannedRun(
    root,
    TRANSCRIPTS_LEGACY_RUN,
    LEGACY_TASKS,
    start,
  );
  const run = { run_id: TRANSCRIPTS_LEGACY_RUN };
  // The recorder kept a text's head, cut on a character boundary.
  const bound = 4096;
  const cut = (text) =>
    Buffer.from(text)
      .subarray(0, bound)
      .toString("utf8")
      .replace(/\uFFFD$/u, "");
  const sessions = [];
  let reported;
  for (const [index, [node]] of LEGACY_TASKS.entries()) {
    // Each member is a graph run of its own, on a stream of its own, and its
    // session id is spelled from that stream.
    const graph = new Journal(
      dir,
      `node-scope-179280000000${index}-4500`,
      journal.at,
    );
    sessions.push(graph);
    const member = { ...run, node, member: "worker", persona: "worker" };
    journal
      .advance(1)
      .emit("pipeline", "node-dispatched", { ...run, node, persona: "worker" });
    graph.at = journal.at;
    graph.advance(1).emit(
      "agentgraph",
      "turn-started",
      { ...member, session: `${graph.stream}.worker` },
      {
        turn: 1,
        role: "assistant",
        instruction: cut(whole),
        instruction_truncated: true,
        started_at: stamp(graph.at),
      },
    );
    if (node === "neither") {
      // Everything else the recorder cut of this turn, with nothing whole of
      // any of it: its reply's head, its call's summary and its output's tail.
      const labels = { ...member, session: `${graph.stream}.worker` };
      graph.advance(1).emit("agentgraph", "turn-activity", labels, {
        kind: "tool_call",
        name: "Bash",
        detail: "just check --all-targets ".repeat(10).slice(0, 160),
        truncated: true,
        tool_call_id: "toolu_01LegacyCutCall",
        index: 0,
      });
      graph.advance(1).emit("agentgraph", "turn-activity", labels, {
        kind: "tool_result",
        name: "Bash",
        detail: "",
        output: "test result: ok. 1 passed\n".repeat(200).slice(-bound),
        output_truncated: true,
        tool_call_id: "toolu_01LegacyCutCall",
        index: 1,
      });
      graph.advance(1).emit("agentgraph", "turn-message", labels, {
        turn: 1,
        role: "assistant",
        text: cut("Landed every node in order. ".repeat(300)),
        truncated: true,
      });
    }
    if (node === "historied") {
      graph.advance(1).emit(
        "agentgraph",
        "oneharness-session",
        member,
        {
          role: "agent",
          turn: 1,
          identity: "claude-code:alternate",
          history_id: S.legacy.historyId,
          history_dir: store,
          history_project: RECORDED_JUDGE.project,
          history_session: S.legacy.session,
        },
        [{ id: S.legacy.historyId, kind: "oneharness_session", bytes: 0 }],
      );
    }
    if (node === "reported") {
      reported = { stream: graph.stream, seq: graph.lines.length };
      graph
        .advance(1)
        .emit(
          "agentgraph",
          "member-settled",
          member,
          { completed: true, verdict: [], completion_reason: "landed" },
          [{ id: `report-${graph.stream}`, kind: "report", bytes: 0 }],
        );
    }
    journal.at = graph.at;
  }
  Journal.writeMerged(journal.path, [journal, ...sessions]);
  retainReport(
    dir,
    reported.stream,
    reported.seq,
    `${JSON.stringify({
      schema_version: 12,
      transcript: {
        messages: [
          { role: "user", content: whole },
          { role: "assistant", content: "landed every node in order" },
        ],
      },
      completion_reason: "landed",
      control: null,
      supervisor_control: null,
    })}\n`,
  );
}

/** What the transcript journeys need to know about the corpus they read. */
export function transcriptFacts() {
  return {
    run: TRANSCRIPTS_RUN,
    legacyRun: TRANSCRIPTS_LEGACY_RUN,
    sentinels: TRANSCRIPT_SENTINELS,
    sessions: TRANSCRIPT_SESSIONS,
    log: TRANSCRIPT_LOG,
    project: RECORDED_JUDGE.project,
    conversations: {
      died: `${TRANSCRIPT_STREAM}.worker`,
      live: `${LIVE_STREAM}.worker`,
      narrated: `${NARRATED_STREAM}.worker`,
      narratedLive: `${NARRATED_LIVE_STREAM}.worker`,
    },
    narratedOrder: NARRATED_ORDER,
    usageLimit: USAGE_LIMIT_WORDS,
    drafted: DRAFTED_STREAM,
  };
}

/**
 * The sealed journeys' run: an unsealed node, then two nodes sealed in one
 * confidentiality domain, then an unsealed node still running.
 *
 * Each sealed node is written as a sealed dispatch leaves one. Its conversation
 * is encrypted into the domain's store with the domain key (`domain-store.mjs`, in
 * oneharness's own format). The run's `sealed/<node>.sessions.json` names the
 * domain, its configuration and the history id. Its journal records carry only
 * their shape and the domain — kind, tool category, character count, usage, timing
 * — as `oneagentgraph`'s `sealed::outward` leaves them. The words are synthetic
 * canaries, so a journey can search every page for them: they reach the browser
 * only through the unseal route, for the domain's key.
 */
export const SEALED_RUN = "dag-ui-sealed";
const SEALED_DOMAIN = "vault";
const SEALED_OPEN_NODE = "outline-change";
const SEALED_NODES = [
  {
    id: "vault-intake",
    stream: "node-scope-1792900000008-4400",
    history: "01a17000-0000-7000-8000-0000000000a1",
    canaries: {
      instruction: "CANARY-QZ7-INTAKE-INSTRUCTION",
      input: "CANARY-QZ7-INTAKE-TOOL-INPUT",
      output: "CANARY-QZ7-INTAKE-TOOL-OUTPUT",
      message: "CANARY-QZ7-INTAKE-MESSAGE",
      file: "CANARY-QZ7-INTAKE-FILE-NAME",
      diff: "CANARY-QZ7-INTAKE-DIFF-LINE",
    },
  },
  {
    id: "vault-reconcile",
    stream: "node-scope-1792900000009-4400",
    history: "01a17000-0000-7000-8000-0000000000a2",
    canaries: {
      instruction: "CANARY-QZ7-RECONCILE-INSTRUCTION",
      input: "CANARY-QZ7-RECONCILE-TOOL-INPUT",
      output: "CANARY-QZ7-RECONCILE-TOOL-OUTPUT",
      message: "CANARY-QZ7-RECONCILE-MESSAGE",
      file: "CANARY-QZ7-RECONCILE-FILE-NAME",
      diff: "CANARY-QZ7-RECONCILE-DIFF-LINE",
    },
  },
];
const SEALED_OPEN_WORDS = "Outlined the schema change in three steps.";
let sealedKey;

/** One sealed node's conversation as oneharness records it in its history. */
function sealedHistory({ canaries }) {
  return [
    {
      type: "run-started",
      prompt: `Reconcile the records in scope. ${canaries.instruction}`,
    },
    {
      type: "event",
      event: {
        kind: "reasoning",
        output: "Reading the export before merging.",
      },
    },
    {
      type: "event",
      event: {
        kind: "tool_call",
        name: "Bash",
        input: { command: `cat intake/${canaries.input}.csv` },
      },
    },
    {
      type: "event",
      event: {
        kind: "tool_result",
        name: "Bash",
        output: `row 1: ${canaries.output}`,
      },
    },
    {
      type: "event",
      event: { kind: "tool_call", name: "Read", input: { path: "schema.sql" } },
    },
    {
      type: "event",
      event: {
        kind: "files_changed",
        input: {
          files: [
            {
              path: `intake/${canaries.file}.ts`,
              old_path: null,
              status: "modified",
              added: 1,
              removed: 0,
              omitted: null,
            },
          ],
          files_total: 1,
          added: 1,
          removed: 0,
          tool_call_ids: [],
          unavailable: null,
        },
        output: `diff --git a/intake/${canaries.file}.ts b/intake/${canaries.file}.ts
--- a/intake/${canaries.file}.ts
+++ b/intake/${canaries.file}.ts
@@ -1 +1,2 @@
 export const rows = 1;
+export const added = "${canaries.diff}";
`,
      },
    },
    {
      type: "event",
      event: { kind: "message", output: `Merged them. ${canaries.message}` },
    },
  ]
    .map((line) => `${JSON.stringify(line)}\n`)
    .join("");
}

export function buildSealedRuns(root) {
  mkdirSync(root, { recursive: true });
  const workspace = resolve(root, "..");
  const domainRoot = join(workspace, `domain-${SEALED_DOMAIN}`);
  const config = join(workspace, "sealed.oneharness.toml");
  const store = initDomain({
    name: SEALED_DOMAIN,
    root: domainRoot,
    keyFile: join(workspace, `${SEALED_DOMAIN}.key`),
    configFile: config,
  });
  sealedKey = store.keyHex;
  const dir = runDir(root, SEALED_RUN);
  mkdirSync(join(dir, "sealed"), { recursive: true });
  for (const node of SEALED_NODES) {
    store.put("history", node.history, sealedHistory(node));
    writeJson(join(dir, "sealed", `${node.id}.sessions.json`), {
      domain: SEALED_DOMAIN,
      config,
      history_ids: [node.history],
    });
  }
  const task = (id, what, deps) => ({
    id,
    persona: "worker",
    ...(deps === undefined ? {} : { deps }),
    task: `## What\n${what}\n\n## Acceptance criteria\nIt lands`,
  });
  const plan = {
    schema_version: 2,
    goal: { text: "Add the source column to the intake schema" },
    name: SEALED_RUN,
    concurrency: 1,
    tasks: [
      task(SEALED_OPEN_NODE, "Outline the schema change."),
      task("vault-intake", "Read the intake export.", [SEALED_OPEN_NODE]),
      task("vault-reconcile", "Reconcile the records.", ["vault-intake"]),
      task("publish-docs", "Document the new column.", ["vault-reconcile"]),
    ],
  };
  writeJson(join(dir, "plan.json"), plan);
  const start = now() - 10 * 60 * 1000;
  writeJson(
    join(dir, "launch.json"),
    launch(SEALED_RUN, "claude-code", CLAUDE_SESSION, stamp(start), 4243),
  );
  const journal = new Journal(dir, streamOf(SEALED_RUN), start);
  const run = { run_id: SEALED_RUN };
  const member = (node, stream) => ({
    ...run,
    node,
    member: "worker",
    persona: "worker",
    session: `${stream}.worker`,
  });
  journal.emit("pipeline", "run-started", run, { plan });
  journal
    .advance(1)
    .emit(
      "pipeline",
      "node-dispatched",
      { ...run, node: SEALED_OPEN_NODE },
      { persona: "worker", attempt: 1 },
    );
  const openStream = new Journal(
    dir,
    "node-scope-1792900000007-4400",
    journal.at,
  );
  const open = member(SEALED_OPEN_NODE, openStream.stream);
  const openStarted = stamp(openStream.advance(1).at);
  openStream
    .emit("agentgraph", "turn-started", open, {
      turn: 1,
      role: "assistant",
      started_at: openStarted,
      instruction: "Outline the schema change.",
    })
    .advance(20)
    .emit("agentgraph", "turn-activity", open, {
      kind: "message",
      index: 0,
      output: SEALED_OPEN_WORDS,
    })
    .emit("agentgraph", "turn-message", open, {
      turn: 1,
      role: "assistant",
      text: SEALED_OPEN_WORDS,
    })
    .advance(1)
    .emit("agentgraph", "turn-completed", open, {
      turn: 1,
      role: "assistant",
      usage: { input_tokens: 900, output_tokens: 120 },
      started_at: openStarted,
      finished_at: stamp(openStream.at),
    });
  journal.at = openStream.at;
  journal
    .advance(2)
    .emit(
      "pipeline",
      "node-settled",
      { ...run, node: SEALED_OPEN_NODE },
      { status: "done", outcome: "merged" },
    );
  const streams = [journal, openStream];
  const domain = SEALED_DOMAIN;
  for (const node of SEALED_NODES) {
    journal
      .advance(1)
      .emit(
        "pipeline",
        "node-dispatched",
        { ...run, node: node.id },
        { persona: "worker", attempt: 1, domain },
      );
    const graph = new Journal(dir, node.stream, journal.at);
    const labels = member(node.id, node.stream);
    const startedAt = stamp(graph.advance(1).at);
    graph.emit("agentgraph", "turn-started", labels, {
      turn: 1,
      role: "assistant",
      started_at: startedAt,
      instruction: "",
      domain,
    });
    const shaped = [
      { kind: "reasoning", chars: 34 },
      { kind: "tool_call", category: "shell", chars: 52 },
      { kind: "tool_result", category: "shell", chars: 40 },
      { kind: "tool_call", category: "read", chars: 21 },
      { kind: "files_changed", chars: 312 },
      { kind: "message", chars: 38 },
    ];
    shaped.forEach((shape, index) => {
      graph.advance(9).emit("agentgraph", "turn-activity", labels, {
        ...shape,
        index,
        name: "",
        detail: "",
        output: "",
        domain,
      });
    });
    graph
      .emit("agentgraph", "turn-message", labels, {
        turn: 1,
        role: "assistant",
        text: "",
        chars: 38,
        domain,
      })
      .advance(2)
      .emit("agentgraph", "turn-completed", labels, {
        turn: 1,
        role: "assistant",
        usage: { input_tokens: 18_400, output_tokens: 2_310 },
        started_at: startedAt,
        finished_at: stamp(graph.at),
        domain,
      });
    streams.push(graph);
    journal.at = graph.at;
    journal
      .advance(2)
      .emit(
        "pipeline",
        "node-settled",
        { ...run, node: node.id },
        { status: "done", outcome: "merged" },
      );
  }
  journal
    .advance(1)
    .emit(
      "pipeline",
      "node-dispatched",
      { ...run, node: "publish-docs" },
      { persona: "worker", attempt: 1 },
    );
  Journal.writeMerged(journal.path, streams);
}

/** What the sealed journeys need to know about the corpus they read. */
export function sealedFacts() {
  return {
    run: SEALED_RUN,
    domain: SEALED_DOMAIN,
    openNode: SEALED_OPEN_NODE,
    openWords: SEALED_OPEN_WORDS,
    nodes: SEALED_NODES.map(({ id, history, canaries }) => ({
      id,
      // The id an unsealed change at this place would be opened by.
      change: `${history}.4`,
      canaries: Object.values(canaries),
    })),
    // The domain key as the view's form takes it: for the journeys that type it,
    // and the captures that hold it already. Written only beside the corpus.
    key: sealedKey,
  };
}

/**
 * The readability journeys' corpus: one run for each of the eight words a run's
 * state is shown in, each reached the way the engine reaches it, and a run whose
 * nodes cover every kind a card's pill names, a reason line, a change request on
 * GitHub with its checks, and a task written as a document.
 *
 * A run is undriven when its launch names this host and a pid above the kernel's
 * maximum, so the engine proves its driver gone; one launched on another host and
 * quiet for half an hour is parked, and one written in the last minutes is active.
 */
export const READABILITY = {
  states: {
    Complete: "readable-complete",
    Failed: "readable-failed",
    Stopped: "readable-stopped",
    Unfinished: "readable-unfinished",
    "Waiting on you": "readable-waiting",
    // The longest run id the read API admits, so it is also the header's longest
    // title: 128 characters.
    "Driver dead":
      "readable-driver-dead-with-the-longest-run-id-the-read-api-admits-so-the-header-truncates-it-beside-its-badge-and-the-updates-128",
    Idle: "readable-idle",
    Running: "readable-running",
  },
  /**
   * A title of 28 characters, the longest the bar keeps on one line at 1440 CSS px
   * beside a state, a failure count and Stop.
   */
  oneLineTitle: "readable-one-line-title-28ch",
  /** The running run's nodes, each a kind a card names, and what they show. */
  cards: {
    agent: "work",
    failed: "build",
    blocked: "deploy",
    command: "compile",
    human: "approve",
    changeByRepo: "publish",
    changeBySteps: "docs",
    commandWithRepo: "package",
    humanWithRepo: "sign-off",
  },
  pr: "https://github.com/example/widgets/pull/769",
  prId: "widgets#769",
  /** A run that has recorded nothing, so it has no progress to date. */
  noProgress: "readable-no-progress",
};

const READABLE_TASK = `## What

Move the widgets service onto the new storage engine, and keep the old reader
working until every caller has moved.

The reader, the writer and the migration command change. The public API does not.

### Scope

- Add the engine behind a feature switch.
- Port the writer first, then the reader.

### Out of scope

Dashboards and alerting stay as they are.

## Acceptance criteria

- The migration command copies every record and reports the count.
`;

const readableTask = (what) =>
  `## What\n${what}\n\n## Acceptance criteria\n\n- It is done.\n`;

/** One run of the readability corpus, its plan and launch written, its journal begun. */
function readableRun(root, runId, tasks, { start, here }) {
  const dir = runDir(root, runId);
  const plan = {
    schema_version: 3,
    goal: { text: `Read ${runId} at a glance` },
    name: runId,
    concurrency: 2,
    tasks,
  };
  writeJson(join(dir, "plan.json"), plan);
  const record = launch(
    runId,
    "claude-code",
    SUPERVISOR_SESSION,
    stamp(start),
    0x7ffffff0,
  );
  writeJson(
    join(dir, "launch.json"),
    here ? { ...record, host: thisHost() } : record,
  );
  const journal = new Journal(dir, streamOf(runId), start);
  journal.emit("pipeline", "run-started", { run_id: runId }, { plan });
  return journal;
}

/** Dispatch `node` and, where `status` is named, settle it so. */
function readableNode(journal, runId, node, status, settled = {}) {
  journal.advance(1).emit("pipeline", "node-dispatched", {
    run_id: runId,
    node,
    persona: "worker",
  });
  if (status !== undefined)
    journal
      .advance(1)
      .emit(
        "pipeline",
        "node-settled",
        { run_id: runId, node },
        { status, ...settled },
      );
}

const two = (first, second) => [
  { id: first, persona: "worker", task: readableTask(`Do ${first}.`) },
  {
    id: second,
    persona: "worker",
    deps: [first],
    task: readableTask(`Do ${second}.`),
  },
];

/** Write the readability corpus under `root`. */
export function buildReadabilityRuns(root) {
  mkdirSync(root, { recursive: true });
  const { states } = READABILITY;
  const old = { start: HISTORIC, here: false };
  const dead = { start: HISTORIC, here: true };

  // Every node done: the graph is complete whoever drives it.
  let journal = readableRun(root, states.Complete, two("draft", "review"), old);
  readableNode(journal, states.Complete, "draft", "done");
  readableNode(journal, states.Complete, "review", "done");
  journal.write();

  // Nothing drives it and a node failed: it ended failed.
  journal = readableRun(root, states.Failed, two("draft", "review"), dead);
  readableNode(journal, states.Failed, "draft", "done");
  readableNode(journal, states.Failed, "review", "failed", {
    detail: "the review found the draft wrong",
  });
  journal.write();

  // A recorded stop: it ended stopped.
  journal = readableRun(root, states.Stopped, two("draft", "review"), old);
  readableNode(journal, states.Stopped, "draft");
  journal
    .advance(2)
    .emit("pipeline", "run-stopped", { run_id: states.Stopped });
  journal.write();

  // Nothing drives it, nothing failed, and nothing is left that could move.
  journal = readableRun(root, states.Unfinished, two("draft", "review"), dead);
  readableNode(journal, states.Unfinished, "draft", "done");
  readableNode(journal, states.Unfinished, "review", "cancelled", {
    detail: "the work was called off",
  });
  journal.write();

  // Nothing drives it, and a person's decision holds it.
  journal = readableRun(
    root,
    states["Waiting on you"],
    [
      { id: "approve", kind: "human", task: "Approve the change." },
      {
        id: "ship",
        persona: "worker",
        deps: ["approve"],
        task: readableTask("Ship it."),
      },
    ],
    dead,
  );
  journal.write();

  // Its driver went while it had work it could still move.
  journal = readableRun(
    root,
    states["Driver dead"],
    two("draft", "review"),
    dead,
  );
  readableNode(journal, states["Driver dead"], "draft");
  journal.write();

  // Driven from another host and quiet since: parked.
  journal = readableRun(root, states.Idle, two("draft", "review"), old);
  readableNode(journal, states.Idle, "draft");
  journal.write();

  writeEventlessRun(
    root,
    READABILITY.noProgress,
    "claude-code",
    SUPERVISOR_SESSION,
  );

  // Driven, written minutes ago, one node failed and another at work.
  const recent = { start: now() - 5 * 60 * 1000, here: false };
  writeReadableCards(root, states.Running, recent);
  writeReadableCards(root, READABILITY.oneLineTitle, recent);
}

/** The running run: one node of each kind a card names, and a published change. */
function writeReadableCards(root, runId, when) {
  const { cards, pr } = READABILITY;
  const journal = readableRun(
    root,
    runId,
    [
      { id: cards.agent, persona: "worker", task: READABLE_TASK },
      { id: cards.failed, persona: "worker", task: readableTask("Build it.") },
      {
        id: cards.blocked,
        persona: "worker",
        deps: [cards.failed],
        task: readableTask("Deploy it."),
      },
      {
        id: cards.command,
        kind: "command",
        command: ["bun", "run", "build"],
        deps: [cards.agent],
        task: "Compile the site.",
      },
      {
        id: cards.human,
        kind: "human",
        deps: [cards.agent],
        task: "Approve the release.",
      },
      {
        id: cards.changeByRepo,
        persona: "worker",
        repo: "example/widgets",
        task: readableTask("Publish the change."),
      },
      {
        id: cards.changeBySteps,
        persona: "worker",
        deps: [cards.agent],
        task: readableTask("Write the docs."),
        steps: [{ id: "write", persona: "worker", task: "Write them." }],
      },
      // A declared kind wins over a change's shape.
      {
        id: cards.commandWithRepo,
        kind: "command",
        command: ["bun", "run", "pack"],
        repo: "example/widgets",
        deps: [cards.agent],
        task: "Pack the release.",
      },
      {
        id: cards.humanWithRepo,
        kind: "human",
        repo: "example/widgets",
        deps: [cards.agent],
        task: "Sign the release off.",
      },
    ],
    when,
  );
  const run = { run_id: runId };
  readableNode(journal, runId, cards.agent);
  // What the working node was last seen doing: the run bar's last-activity line,
  // long enough that the bar has to truncate it.
  journal.advance(2).emit(
    "agentgraph",
    "turn-activity",
    {
      ...run,
      node: cards.agent,
      member: "worker",
      persona: "worker",
      session: `worker-${cards.agent}`,
    },
    {
      kind: "tool_use",
      name: "Bash",
      detail:
        "cargo test --locked --all-targets -p widgets -- writer:: reader:: migration:: --test-threads=1",
      truncated: false,
    },
  );
  readableNode(journal, runId, cards.failed, "failed", {
    detail: "the build exited non-zero",
  });
  readableNode(journal, runId, cards.changeByRepo);
  const node = { ...run, node: cards.changeByRepo };
  journal.advance(1).emit("vcs", "change-opened", node, {
    url: pr,
    host: "github",
    id: "769",
    base: "main",
    author: "a-recording-host",
  });
  // A check of each standing, required and optional: passed, failed, running,
  // queued, skipped and neutral.
  for (const [name, required, status, conclusion] of [
    ["lint", true, "completed", "success"],
    ["unit", false, "completed", "success"],
    ["e2e", true, "completed", "failure"],
    ["build", true, "in_progress", null],
    ["deploy-preview", false, "queued", null],
    ["docs", false, "completed", "skipped"],
    ["audit", false, "completed", "neutral"],
  ]) {
    journal.advance(1).emit("vcs", "change-check", node, {
      name,
      required,
      status,
      conclusion,
      ...(status === "completed"
        ? {
            started_at: stamp(journal.at - 4000),
            completed_at: stamp(journal.at),
          }
        : status === "in_progress"
          ? { started_at: stamp(journal.at - 2000) }
          : {}),
    });
  }
  journal.advance(1).emit("pipeline", "node-settled", node, {
    status: "done",
    outcome: "published",
    branch: "feature/publish",
    change_url: pr,
  });
  journal.write();
}

export function readabilityFacts() {
  return READABILITY;
}

// The conversation-focus corpus: every kind of row and span that opens a
// conversation, in the record shapes a host's runs carry — the agent's own
// `turn-started`, `turn-activity`, `turn-message` and `turn-completed` pointing at
// their oneharness history, the supervisor's three beside them on the worker's
// own session (`role: user`, its message `origin: supervisor`), no message
// carrying a reference in the journal, `oneharness-session` records beside each
// invocation, and a member that settled with a report holding the judge's rows.
// `dag-ui-conversation-focus.spec.ts` opens each one and holds what is marked.

export const FOCUS_RUN = "dag-ui-conversation-focus";
/** How many turns the long, live worker conversation has. */
const FOCUS_TURNS = 32;
/** Its turn holding at least fifty tool calls, with a reasoning item past index 80. */
const FOCUS_BUSY_TURN = 20;
const FOCUS_BUSY_CALLS = 50;
const FOCUS_BUSY_REASONING = 84;
/** Its turn whose prompt runs to several screens. */
const FOCUS_LONG_PROMPT_TURN = 24;
/** Its turn whose reasoning item runs to several screens, at that index. */
const FOCUS_LONG_REASONING_TURN = 26;
const FOCUS_LONG_REASONING_INDEX = 3;
/** The settled, judged dispatch's turns. */
const FOCUS_REVIEW_TURNS = 3;
const FOCUS_STREAMS = {
  panels: "node-scope-1793000000000-4600",
  gapped: "node-scope-1793000000001-4601",
  reviewed: "node-scope-1793000000002-4602",
  drafted: "pr-author-1793000000003-4603",
  observer: "dag-scope-1793000000004-4604",
  stopped: "node-scope-1793000000005-4605",
};
const FOCUS_PROJECT = "home-operator-projects-observatory";
const FOCUS_AREAS = [
  "the run list",
  "the node header",
  "the graph legend",
  "the timeline axis",
  "the event drawer",
  "the transcript panel",
  "the release badge",
  "the history controls",
];
const focusArea = (turn) => FOCUS_AREAS[(turn - 1) % FOCUS_AREAS.length];
const focusPrompt = (turn) =>
  turn === FOCUS_LONG_PROMPT_TURN
    ? [
        `Turn ${turn - 1} is in. This one is a long brief, read it all before you start.`,
        ...Array.from(
          { length: 90 },
          (_, line) =>
            `${line + 1}. For ${focusArea(line + 1)}, check its spacing, its contrast and its keyboard path, and say which you changed.`,
        ),
      ].join("\n\n")
    : turn === 1
      ? "## What\nTidy the observatory's panels one at a time, committing each.\n\nStart with the run list."
      : `Good. Turn ${turn - 1} is in. Now move on to ${focusArea(turn)}, and keep each commit to one panel.`;
const focusAnswer = (turn) =>
  `Turn ${turn} done: ${focusArea(turn)} is tidied and committed as one change; the panel's tests pass.`;
const focusHistoryId = (kind, n) =>
  `01a18000-0000-7000-8000-${String(kind * 1000 + n).padStart(12, "0")}`;

/** What one agent turn did, in the order its harness reported it. */
function focusEvents(turn) {
  const id = (n) => `toolu_focus_${String(turn).padStart(2, "0")}_${n}`;
  const call = (index, n, name, input) => ({
    kind: "tool_call",
    name,
    input,
    output: null,
    index,
    tool_call_id: id(n),
    status: "completed",
  });
  const result = (index, n, name, output) => ({
    kind: "tool_result",
    name,
    input: null,
    output,
    index,
    tool_call_id: id(n),
    status: "completed",
  });
  const words = (index, kind, output) => ({
    kind,
    name: null,
    input: null,
    output,
    index,
    tool_call_id: null,
  });
  const area = focusArea(turn);
  if (turn === FOCUS_BUSY_TURN) {
    // Fifty calls, call and result each an entry, with the reasoning item a reader
    // clicks sitting among them past index 80.
    const events = [];
    let index = 0;
    for (let n = 1; n <= FOCUS_BUSY_CALLS; n += 1) {
      if (index === FOCUS_BUSY_REASONING)
        events.push(
          words(
            index++,
            "reasoning",
            "I'm resolving the merge conflict in the panel's stylesheet: both sides changed the gap, and the newer value is the one the design asks for, so I keep theirs and drop mine.",
          ),
        );
      events.push(
        call(index++, n, "Read", {
          file_path: `apps/dag-ui/src/panels/part-${n}.tsx`,
        }),
      );
      events.push(
        result(index++, n, "Read", `1\texport const part${n} = ${n};`),
      );
    }
    events.push(words(index, "message", focusAnswer(turn)));
    return events;
  }
  return [
    words(
      0,
      "reasoning",
      `Reading the prompt: this turn is about ${area}. I'll look at its component first.`,
    ),
    call(1, 1, "Read", {
      file_path: `apps/dag-ui/src/panels/panel-${turn}.tsx`,
    }),
    result(
      2,
      1,
      "Read",
      `1\texport function Panel${turn}() {\n2\t  return <section aria-label="${area}" />;\n3\t}`,
    ),
    words(
      FOCUS_LONG_REASONING_INDEX,
      "reasoning",
      turn === FOCUS_LONG_REASONING_TURN
        ? Array.from(
            { length: 70 },
            (_, line) =>
              `Step ${line + 1}: weighing whether ${focusArea(line + 1)} shares the spacing token this panel uses, and what changing it here would move there.`,
          ).join("\n\n")
        : `The component for ${area} is small; tightening its spacing.`,
    ),
    call(4, 2, "Bash", { command: `git commit -am "style: tidy ${area}"` }),
    result(
      5,
      2,
      "Bash",
      `[focus ${turn}abc] style: tidy ${area}\n 1 file changed, 3 insertions(+), 2 deletions(-)`,
    ),
    words(
      6,
      "message",
      `Committed; checking nothing else in ${area} needs the same change.`,
    ),
    words(7, "message", focusAnswer(turn)),
  ];
}

/** One invocation's oneharness history file, as the harness writes it. */
function writeFocusHistory(
  store,
  { session, historyId, started, prompt, events, text },
) {
  const harness = {
    harness: "claude-code",
    variant: "alternate",
    harness_id: "claude-code:alternate",
  };
  const lines = [
    {
      type: "run-started",
      schema_version: "1.11",
      history_id: historyId,
      harness_id: harness.harness_id,
      prompt,
      started,
    },
    ...events.map((event) => ({
      type: "event",
      schema_version: "1.9",
      run_id: historyId,
      ...harness,
      event,
      session_name: session,
    })),
    {
      type: "run",
      schema_version: "1.2",
      history_id: historyId,
      session,
      name: session,
      labels: {},
      project: "/home/operator/projects/observatory",
      timestamp: started,
      ...harness,
      model: "a-model",
      prompt,
      permission_mode: "default",
      status: "ok",
      exit_code: 0,
      duration_ms: 42000,
      finished_at: null,
      observed_tool_ms: 800,
      text,
      text_source: "stream-json:result",
      usage: {
        input_tokens: 2400,
        output_tokens: 610,
        cache_read_tokens: 18000,
        cache_write_tokens: 900,
      },
      session_id: historyId,
      failure_kind: null,
    },
  ];
  const dir = join(store, FOCUS_PROJECT);
  mkdirSync(dir, { recursive: true });
  writeFileSync(
    join(dir, `${session}.jsonl`),
    `${lines.map((line) => JSON.stringify(line)).join("\n")}\n`,
  );
}

const FOCUS_USAGE = {
  input_tokens: 2400,
  output_tokens: 610,
  cache_read_tokens: 18000,
  cache_write_tokens: 900,
  cost_usd: 0.31,
};

/**
 * One member's records on its own graph run's stream, as `oneagentgraph` relays
 * them for a host: every turn a history file, every record pointing at it.
 */
class FocusMember {
  constructor({ store, stream, node, member, persona, kind, start }) {
    this.store = store;
    this.journal = new Journal(join(store, "..", "unused"), stream, start);
    this.session = `${stream}.${member}`;
    this.kind = kind;
    this.histories = 0;
    this.labels = {
      run_id: stream,
      ...(node === undefined ? {} : { node }),
      member,
      persona,
      "onepipeline.run_id": FOCUS_RUN,
      ...(node === undefined ? {} : { "onepipeline.node": node }),
      "onepipeline.persona": persona,
      session: this.session,
    };
    this.unsessioned = Object.fromEntries(
      Object.entries(this.labels).filter(([key]) => key !== "session"),
    );
  }

  /** A history file for one invocation, and the reference its records carry. */
  history(prompt, events, text) {
    this.histories += 1;
    const historyId = focusHistoryId(this.kind, this.histories);
    const session = `${this.session.replaceAll(".", "-")}-${String(this.histories).padStart(2, "0")}`;
    writeFocusHistory(this.store, {
      session,
      historyId,
      started: stamp(this.journal.at),
      prompt,
      events,
      text,
    });
    return {
      historyId,
      at: (extra = {}) => ({
        history_dir: this.store,
        history_project: FOCUS_PROJECT,
        history_session: session,
        history_id: historyId,
        ...extra,
      }),
    };
  }

  /** The `oneharness-session` record the engine writes beside an invocation. */
  invoked(role, turn, written) {
    this.journal.advance(1).emit(
      "agentgraph",
      "oneharness-session",
      this.unsessioned,
      {
        role,
        turn,
        identity: "claude-code:alternate",
        history_id: written.historyId,
        history_dir: this.store,
        history_project: FOCUS_PROJECT,
        history_session: written.at().history_session,
      },
      [{ id: written.historyId, kind: "oneharness_session", bytes: 0 }],
    );
  }

  /**
   * One agent turn: started, its activity, its answer and its close — any of
   * which may be left out, for a turn the journal has not relayed whole.
   */
  agentTurn(turn, { started = true, message = true, completed = true } = {}) {
    const events = focusEvents(turn);
    const written = this.history(focusPrompt(turn), events, focusAnswer(turn));
    const startedAt = stamp(this.journal.at);
    if (started) {
      this.invoked("agent", turn, written);
      this.journal.advance(1).emit("agentgraph", "turn-started", this.labels, {
        transcript: written.at(),
        turn,
        role: "assistant",
        started_at: startedAt,
        origin: turn === 1 ? "task" : "supervisor",
      });
      // Every entry, the final message too: the engine relays the answer as an
      // activity like any other, though the transcript serves it as the answer.
      for (const event of events)
        this.journal
          .advance(1)
          .emit("agentgraph", "turn-activity", this.labels, {
            transcript: written.at({
              index: event.index,
              ...(event.tool_call_id
                ? { tool_call_id: event.tool_call_id }
                : {}),
            }),
            kind: event.kind,
            name: event.name,
            ...(event.tool_call_id ? { tool_call_id: event.tool_call_id } : {}),
            index: event.index,
          });
    }
    if (message)
      this.journal.advance(2).emit("agentgraph", "turn-message", this.labels, {
        transcript: written.at(),
        turn,
        role: "assistant",
      });
    if (completed)
      this.journal
        .advance(1)
        .emit("agentgraph", "turn-completed", this.labels, {
          turn,
          role: "assistant",
          usage: FOCUS_USAGE,
          started_at: startedAt,
          finished_at: stamp(this.journal.at),
        });
  }

  /**
   * The supervisor's invocation judging agent turn `turn`, on the worker's own
   * session: its message, where it writes one, is the next turn's prompt.
   */
  supervisorTurn(turn, { message = true, completed = true } = {}) {
    const said = focusPrompt(turn + 1);
    const written = this.history(
      `The worker's turn ${turn} ended: ${focusAnswer(turn)} Judge it, and write its next prompt.`,
      [
        {
          kind: "message",
          name: null,
          input: null,
          output: said,
          index: 0,
          tool_call_id: null,
        },
      ],
      said,
    );
    const startedAt = stamp(this.journal.at);
    this.invoked("judge", turn, written);
    this.journal.advance(1).emit("agentgraph", "turn-started", this.labels, {
      transcript: written.at(),
      turn,
      role: "user",
      started_at: startedAt,
    });
    if (message)
      this.journal.advance(1).emit("agentgraph", "turn-message", this.labels, {
        transcript: written.at(),
        turn,
        role: "user",
        origin: "supervisor",
      });
    if (completed)
      this.journal
        .advance(1)
        .emit("agentgraph", "turn-completed", this.labels, {
          turn,
          role: "user",
          usage: {
            input_tokens: 900,
            output_tokens: 80,
            cache_read_tokens: 4000,
          },
          started_at: startedAt,
          finished_at: stamp(this.journal.at),
        });
  }

  started() {
    this.journal
      .advance(1)
      .emit("agentgraph", "member-started", this.unsessioned, {});
  }

  /** Records past the journal as written, held back for a journey to append. */
  hold(write) {
    const from = this.journal.lines.length;
    write();
    const held = this.journal.lines.splice(from);
    this.journal.held = (this.journal.held ?? 0) + held.length;
    return held;
  }
}

/** The report a settled, judged member stores: its turns, and the judge's rows. */
function focusReviewReport(started) {
  const turns = Array.from({ length: FOCUS_REVIEW_TURNS }, (_, at) => at + 1);
  const link = (role, turn) => ({
    session_id: `01a18000-0000-7000-9000-${String(turn).padStart(12, "0")}`,
    role,
    turn_index: turn,
    started_at: stamp(started + turn * 60_000),
    finished_at: stamp(started + turn * 60_000 + 20_000),
  });
  return `${JSON.stringify({
    schema_version: 12,
    transcript: {
      messages: turns.flatMap((turn) => [
        { role: "user", content: focusPrompt(turn) },
        { role: "assistant", content: focusAnswer(turn) },
      ]),
    },
    completion_reason: "every panel is tidied",
    control: null,
    supervisor_control: null,
    telemetry: {
      wall_ms: 400_000,
      agent: {},
      judge: {},
      orchestration_ms: 1_000,
      sessions: turns.flatMap((turn) => [
        link("agent", turn),
        link("judge", turn),
      ]),
      // What each judge invocation ran on and consumed, which is what gives a
      // judge turn the end a supervisor's close opens.
      attribution: turns.map((turn) => ({
        role: "judge",
        turn_index: turn,
        ran: "codex:judge",
        fell_through: [],
        candidates: [
          {
            harness: "codex",
            harness_id: "codex:judge",
            variant: "judge",
            model: "a-judge-model",
            status: "ok",
            available: true,
            ran: true,
            failure_kind: null,
            exit_code: 0,
            duration_ms: 20_000,
            usage: {
              input_tokens: 51_204,
              output_tokens: 311,
              cache_read_tokens: 20_480,
            },
          },
        ],
      })),
    },
  })}\n`;
}

const FOCUS = {
  run: FOCUS_RUN,
  turns: FOCUS_TURNS,
  busyTurn: FOCUS_BUSY_TURN,
  busyReasoning: FOCUS_BUSY_REASONING,
  longPromptTurn: FOCUS_LONG_PROMPT_TURN,
  longReasoningTurn: FOCUS_LONG_REASONING_TURN,
  longReasoningIndex: FOCUS_LONG_REASONING_INDEX,
  reviewTurns: FOCUS_REVIEW_TURNS,
  sessions: Object.fromEntries(
    Object.entries(FOCUS_STREAMS).map(([node, stream]) => [
      node,
      `${stream}.${node === "drafted" ? "pr-author" : node === "observer" ? "monitor" : "worker"}`,
    ]),
  ),
  /** The records each live dispatch has not relayed yet, which a journey appends. */
  pending: "focus-pending.json",
};

export function buildConversationFocusRuns(root) {
  mkdirSync(root, { recursive: true });
  const store = join(root, "..", "focus-history");
  const start = now() - 50 * 60 * 1000;
  const { dir, journal } = plannedRun(
    root,
    FOCUS_RUN,
    [
      ["panels", "Tidy the observatory's panels, one commit each."],
      [
        "gapped",
        "A dispatch whose journal relayed a turn ahead of the one before it.",
      ],
      ["reviewed", "A dispatch a supervisor judged and settled."],
      ["drafted", "Draft the change request for the panels branch."],
      ["stopped", "A dispatch whose node failed before its next turn started."],
    ],
    start,
  );
  const run = { run_id: FOCUS_RUN };
  const member = (node, kind, start, persona = "engineer") =>
    new FocusMember({
      store,
      stream: FOCUS_STREAMS[node],
      node: node === "observer" ? undefined : node,
      member:
        node === "drafted"
          ? "pr-author"
          : node === "observer"
            ? "monitor"
            : "worker",
      persona,
      kind,
      start,
    });
  declareGraph(root, FOCUS_STREAMS.panels, ["worker"]);
  declareGraph(root, FOCUS_STREAMS.gapped, ["worker"]);
  declareGraph(root, FOCUS_STREAMS.reviewed, ["worker"]);
  declareGraph(root, FOCUS_STREAMS.drafted, ["pr-author"]);
  declareGraph(root, FOCUS_STREAMS.observer, ["monitor"]);
  declareGraph(root, FOCUS_STREAMS.stopped, ["worker"]);
  const pending = {};

  // The run's observer, at no node: a run-level session.
  const observer = member("observer", 9, start + 2_000, "monitor");
  observer.started();
  observer.agentTurn(1);

  // A long worker conversation, still running: every turn judged by the supervisor,
  // whose last message is the prompt of a turn the worker has not started.
  for (const node of ["panels", "gapped", "reviewed", "drafted", "stopped"])
    journal
      .advance(1)
      .emit("pipeline", "node-dispatched", { ...run, node, persona: "worker" });
  const panels = member("panels", 1, start + 5_000);
  panels.started();
  for (let turn = 1; turn <= FOCUS_TURNS; turn += 1) {
    panels.agentTurn(turn);
    panels.supervisorTurn(turn);
  }
  pending.next = {
    stream: FOCUS_STREAMS.panels,
    lines: panels.hold(() =>
      panels.agentTurn(FOCUS_TURNS + 1, { message: false, completed: false }),
    ),
  };

  // A live dispatch whose journal relayed turn 4 before turn 3's records: turn 3 is
  // an answer alone, so turn 4 sits at turn 3's place until turn 3's records land.
  const gapped = member("gapped", 2, start + 6_000);
  gapped.started();
  gapped.agentTurn(1);
  gapped.supervisorTurn(1);
  gapped.agentTurn(2);
  gapped.supervisorTurn(2);
  // Turn 3's records, written in place but held back from the journal below.
  const third = gapped.hold(() => gapped.agentTurn(3, { message: false }));
  gapped.journal.advance(1).emit("agentgraph", "turn-message", gapped.labels, {
    transcript: JSON.parse(third[0]).payload.transcript ?? {},
    turn: 3,
    role: "assistant",
  });
  gapped.agentTurn(4, { message: false, completed: false });
  pending.gap = { stream: FOCUS_STREAMS.gapped, lines: third };

  // A dispatch the supervisor judged and settled, with a report holding the
  // judge's rows, so its judge conversation is served — and an answer naming a
  // turn past every one its report and its turn records hold.
  const reviewed = member("reviewed", 3, start + 7_000);
  reviewed.started();
  for (let turn = 1; turn <= FOCUS_REVIEW_TURNS; turn += 1) {
    reviewed.agentTurn(turn);
    reviewed.supervisorTurn(turn, { message: turn < FOCUS_REVIEW_TURNS });
  }
  const lost = reviewed.history(
    focusPrompt(FOCUS_REVIEW_TURNS + 1),
    [],
    "a lost answer",
  );
  reviewed.journal
    .advance(1)
    .emit("agentgraph", "turn-message", reviewed.labels, {
      transcript: lost.at(),
      turn: FOCUS_REVIEW_TURNS + 1,
      role: "assistant",
    });
  const settledAt = reviewed.journal.advance(2).lines.length;
  reviewed.journal.emit(
    "agentgraph",
    "member-settled",
    reviewed.unsessioned,
    {
      completed: true,
      verdict: [],
      completion_reason: "every panel is tidied",
      report_path: "/a/producing/librarys/scratch/report.json",
    },
    [{ id: `report-${FOCUS_STREAMS.reviewed}`, kind: "report", bytes: 0 }],
  );
  retainReport(
    dir,
    FOCUS_STREAMS.reviewed,
    settledAt,
    focusReviewReport(start + 7_000),
  );

  // A change request drafter's session, beside the harness record of its run.
  const drafted = member("drafted", 4, start + 8_000, "pr-author");
  drafted.started();
  drafted.agentTurn(1, { message: false });
  drafted.journal
    .advance(1)
    .emit("agentgraph", "member-settled", drafted.unsessioned, {
      completed: true,
      verdict: [],
      completion_reason: "drafted",
    });

  // A dispatch whose node failed after the supervisor wrote the next prompt and
  // before the worker started it, with no settlement from the member: only the
  // node's own end says no later read will bring that turn.
  const stopped = member("stopped", 5, start + 9_000);
  stopped.started();
  stopped.agentTurn(1);
  stopped.supervisorTurn(1);

  journal
    .advance(2990)
    .emit(
      "pipeline",
      "node-settled",
      { ...run, node: "stopped" },
      { status: "failed", outcome: "the harness exited" },
    );
  journal
    .advance(10)
    .emit(
      "pipeline",
      "node-settled",
      { ...run, node: "reviewed" },
      { status: "done", outcome: "merged" },
    );
  journal
    .advance(1)
    .emit(
      "pipeline",
      "node-settled",
      { ...run, node: "drafted" },
      { status: "done", outcome: "published" },
    );
  Journal.writeMerged(journal.path, [
    journal,
    observer.journal,
    panels.journal,
    gapped.journal,
    reviewed.journal,
    drafted.journal,
    stopped.journal,
  ]);
  writeJson(join(root, "..", FOCUS.pending), pending);
}

export function conversationFocusFacts() {
  return FOCUS;
}

// The run-state corpus: one run launched on this host under a driver the journey
// started, so the engine's own liveness reading — that driver's pid and start
// token, and how long the journal has been quiet — moves as the journey drives it.
// `dag-ui-run-state.spec.ts` holds the run's badge to each move.

/** The run whose driver the run-state journey parks, resumes and ends. */
export const RUN_STATE_RUN = "dag-ui-run-state";

/** The node its driver has at work, so nothing waits on a person. */
const RUN_STATE_NODE = "draft";

/**
 * Write the run-state corpus under `root`: the run, launched on this host by
 * `driverPid` under the start token the engine proves that pid by, its one node
 * dispatched just now. Refused for a pid with no start token, which the engine
 * would read as a driver it cannot prove rather than the live one asked for.
 */
export function buildRunStateRuns(root, driverPid) {
  const started = startToken(driverPid);
  if (started === undefined)
    throw new Error(
      `pid ${driverPid} has no start token this host will give, so it cannot be recorded as the run's driver`,
    );
  mkdirSync(root, { recursive: true });
  const dir = runDir(root, RUN_STATE_RUN);
  const plan = {
    schema_version: 3,
    goal: { text: "Show how the run is being driven, as it changes" },
    name: RUN_STATE_RUN,
    concurrency: 1,
    tasks: [
      {
        id: RUN_STATE_NODE,
        persona: "worker",
        task: readableTask("Draft it."),
      },
    ],
  };
  writeJson(join(dir, "plan.json"), plan);
  // The wall clock, not the corpus's: the engine judges a quiet journal against
  // the time it reads it at, which is what this run is for.
  const at = Date.now();
  writeJson(join(dir, "launch.json"), {
    ...launch(
      RUN_STATE_RUN,
      "claude-code",
      SUPERVISOR_SESSION,
      stamp(at),
      driverPid,
    ),
    host: thisHost(),
    started,
  });
  const journal = new Journal(dir, streamOf(RUN_STATE_RUN), at);
  journal.emit("pipeline", "run-started", { run_id: RUN_STATE_RUN }, { plan });
  readableNode(journal, RUN_STATE_RUN, RUN_STATE_NODE);
  journal.write();
}

export function runStateFacts() {
  return { run: RUN_STATE_RUN, node: RUN_STATE_NODE };
}

/** What a journal line must hold for its session's activity to be counted. */
const journalEntrySchema = z.object({
  kind: z.string(),
  labels: z.object({ session: z.string().optional() }).passthrough(),
});

/**
 * Record the run-state run's worker at work, stamped as the record is written:
 * the write a parked run resumes on, a tool summary as `oneagentgraph` relays one,
 * numbered after the session's activity so far.
 */
export function recordDriverWrite(root) {
  const dir = join(root, RUN_STATE_RUN);
  const session = `${streamOf(RUN_STATE_RUN)}.worker`;
  const index = readFileSync(join(dir, "events.jsonl"), "utf8")
    .split("\n")
    .filter(Boolean)
    .map((line) => journalEntrySchema.parse(JSON.parse(line)))
    .filter(
      (event) =>
        event.kind === "turn-activity" && event.labels.session === session,
    ).length;
  appendEvent(
    dir,
    "agentgraph",
    "turn-activity",
    {
      run_id: RUN_STATE_RUN,
      node: RUN_STATE_NODE,
      member: "worker",
      persona: "worker",
      session,
    },
    {
      kind: "tool_use",
      name: "Read",
      detail: "plan.json",
      truncated: false,
      index,
    },
  );
}

// The judge-turns corpus: one node dispatched four times, every dispatch's worker
// turns judged by a supervisor and the dispatch by a verdict judge, each judge call
// leaving the oneharness history record this host's judges leave — codex rulings in
// the JSON their prompts ask for, a claude-code verdict judge in Markdown — and each
// settled dispatch a report naming them. The fourth dispatch is not on disk when the
// server starts: `judgeTurnsStep` writes it a step at a time, its supervisor's
// history record growing while the journal says nothing, as a judge at work does.
// `dag-ui-judge-turns.spec.ts` and `dag-ui-judge-events.spec.ts` read it.

export const JUDGE_TURNS_RUN = "dag-ui-judge-turns";
const JT_NODE = "judged";
const JT_STREAMS = [
  "node-scope-1794000000001-4701",
  "node-scope-1794000000002-4702",
  "node-scope-1794000000003-4703",
  "node-scope-1794000000004-4704",
];
const JT_PROJECT = "home-operator-projects-observatory";
const JT_HARNESS = {
  codex: { harness: "codex", variant: "primary", harness_id: "codex:primary" },
  claude: {
    harness: "claude-code",
    variant: "alternate",
    harness_id: "claude-code:alternate",
  },
};
const jtHistoryId = (dispatch, n) =>
  `01a19000-0000-7000-8000-${String(dispatch * 1000 + n).padStart(12, "0")}`;

/** One tool event as a traced harness records it, with its bounds and outcome. */
function jtTimed(event, id, status, at) {
  return {
    ...event,
    ...(id === null ? {} : { tool_call_id: id }),
    started_at: stamp(at),
    finished_at: stamp(at + 100),
    duration_ms: 100,
    status,
  };
}

/**
 * The claude-code verdict judge's calls whose input names no command, each with
 * the one value its row shows: `[tool, input]`, the input a string or one key.
 */
const JT_READ_INPUTS = [
  ["Skill", "review-checklist"],
  ["Read", { file_path: "apps/dag-ui/src/panels/part-1.tsx" }],
  ["LS", { path: "apps/dag-ui/src/panels" }],
  ["Grep", { pattern: "tidy part" }],
  ["WebSearch", { query: "playwright toHaveCount" }],
  ["WebFetch", { url: "https://example.invalid/brief" }],
];

/** What a supervisor's or verdict judge's call recorded, by its ruling. */
function jtJudgeEvents({ dispatch, turn, ruling, harness, ids = true, at }) {
  const id = (n) => (ids ? `call_jt_${dispatch}_${turn}_${n}` : null);
  if (harness === "claude")
    return [
      {
        kind: "message",
        name: null,
        input: null,
        output: "Reading the diff first.",
        index: 0,
      },
      jtTimed(
        {
          kind: "tool_call",
          name: "Bash",
          input: {
            command: "git diff --stat HEAD~1",
            description: "Show what the last commit changed",
          },
          output: null,
          index: 1,
        },
        `toolu_jt_${dispatch}_${turn}_1`,
        "completed",
        at,
      ),
      jtTimed(
        {
          kind: "tool_result",
          name: "Bash",
          input: null,
          output: " 2 files changed, 14 insertions(+)",
          index: 2,
        },
        `toolu_jt_${dispatch}_${turn}_1`,
        "completed",
        at,
      ),
      {
        kind: "reasoning",
        name: null,
        input: null,
        output:
          "The change is the one asked for; the status tool settles the tree.",
        index: 3,
      },
      jtTimed(
        {
          kind: "tool_call",
          name: "git_status",
          input: {},
          output: null,
          index: 4,
        },
        `toolu_jt_${dispatch}_${turn}_2`,
        "failed",
        at,
      ),
      jtTimed(
        {
          kind: "tool_result",
          name: "git_status",
          input: null,
          output:
            "<tool_use_error>Error: No such tool available: git_status</tool_use_error>",
          index: 5,
        },
        `toolu_jt_${dispatch}_${turn}_2`,
        "failed",
        at,
      ),
      // One call per input a row reads its one line from other than a command:
      // a bare string, then each key it falls back to.
      ...JT_READ_INPUTS.flatMap(([name, input], n) => [
        jtTimed(
          { kind: "tool_call", name, input, output: null, index: 6 + 2 * n },
          `toolu_jt_${dispatch}_${turn}_${3 + n}`,
          "completed",
          at,
        ),
        jtTimed(
          {
            kind: "tool_result",
            name,
            input: null,
            output: "ok",
            index: 7 + 2 * n,
          },
          `toolu_jt_${dispatch}_${turn}_${3 + n}`,
          "completed",
          at,
        ),
      ]),
      {
        kind: "message",
        name: null,
        input: null,
        output: ruling,
        index: 6 + 2 * JT_READ_INPUTS.length,
      },
    ];
  const call = (index, n, command) =>
    ids
      ? jtTimed(
          {
            kind: "tool_call",
            name: "command_execution",
            input: { command: `/bin/bash -lc '${command}'` },
            output: null,
            index,
          },
          id(n),
          "completed",
          at,
        )
      : {
          kind: "tool_call",
          name: "command_execution",
          input: { command: `/bin/bash -lc '${command}'` },
          output: null,
          index,
        };
  const result = (index, n, output) =>
    ids
      ? jtTimed(
          {
            kind: "tool_result",
            name: "command_execution",
            input: null,
            output,
            index,
          },
          id(n),
          "completed",
          at,
        )
      : {
          kind: "tool_result",
          name: "command_execution",
          input: null,
          output,
          index,
        };
  return [
    {
      kind: "reasoning",
      name: null,
      input: null,
      output: `Checking turn ${turn}'s commit against the brief.`,
      index: 0,
    },
    call(1, 1, "git log -1 --stat"),
    result(2, 1, `commit ${dispatch}${turn}abc style: tidy part ${turn}`),
    {
      kind: "message",
      name: null,
      input: null,
      output: `Turn ${turn}'s commit is there.`,
      index: 3,
    },
    call(4, 2, "git status --short"),
    result(5, 2, ""),
    { kind: "message", name: null, input: null, output: ruling, index: 6 },
  ];
}

/** A history record's lines, as oneharness writes them, closed or still running. */
function jtHistoryLines({
  session,
  historyId,
  started,
  prompt,
  events,
  text,
  harness,
  labels,
}) {
  const who = JT_HARNESS[harness];
  const head = [
    {
      type: "run-started",
      schema_version: "1.11",
      history_id: historyId,
      harness_id: who.harness_id,
      prompt,
      started: stamp(started),
    },
    ...events.map((event) => ({
      type: "event",
      schema_version: "1.10",
      run_id: historyId,
      ...who,
      event,
      session_name: session.replace(/-\d{8}T\d{6}Z-\d+$/u, ""),
    })),
  ];
  if (text === null) return head;
  return [
    ...head,
    {
      type: "run",
      schema_version: "1.1",
      history_id: historyId,
      session,
      name: session,
      labels,
      project: "/home/operator/projects/observatory",
      timestamp: stamp(started + 20_000),
      ...who,
      model: harness === "codex" ? "a-judge-model" : "a-model",
      prompt,
      permission_mode: "read-only",
      status: "ok",
      exit_code: 0,
      duration_ms: 20_000,
      started_at: stamp(started),
      finished_at: stamp(started + 20_000),
      model_ms: 16_000,
      tool_ms: 300,
      time_to_first_token_ms: 2_000,
      text,
      text_source:
        harness === "codex" ? "json:codex-agent-message" : "stream-json:result",
      usage: {
        input_tokens: 51_204,
        output_tokens: 311,
        cache_read_tokens: 20_480,
        cache_write_tokens: null,
        cost_usd: null,
      },
      session_id: historyId,
      failure_kind: null,
    },
  ];
}

/** One dispatch's member: its records, its history records, its judge calls. */
class JudgedDispatch {
  constructor({
    store,
    dispatch,
    start,
    run = JUDGE_TURNS_RUN,
    node = JT_NODE,
    stream = JT_STREAMS[dispatch - 1],
  }) {
    this.store = store;
    this.dispatch = dispatch;
    this.run = run;
    this.node = node;
    this.stream = stream;
    this.session = `${this.stream}.worker`;
    this.journal = new Journal(join(store, "..", "unused"), this.stream, start);
    this.histories = 0;
    this.judgeCalls = [];
    this.labels = {
      run_id: this.stream,
      node,
      member: "worker",
      persona: "engineer",
      "onepipeline.run_id": run,
      "onepipeline.node": node,
      "onepipeline.persona": "engineer",
      session: this.session,
    };
    this.unsessioned = Object.fromEntries(
      Object.entries(this.labels).filter(([key]) => key !== "session"),
    );
  }

  /** Where the next history record goes, and the reference records carry. */
  located(side) {
    this.histories += 1;
    const historyId = jtHistoryId(this.dispatch, this.histories);
    const session = `${this.stream}-worker-${side}-20261128T1800${String(this.histories).padStart(2, "0")}Z-${4700 + this.histories}`;
    const path = join(this.store, JT_PROJECT, `${session}.jsonl`);
    return {
      historyId,
      session,
      path,
      at: (extra = {}) => ({
        history_dir: this.store,
        history_project: JT_PROJECT,
        history_session: session,
        history_id: historyId,
        ...extra,
      }),
    };
  }

  write(path, lines) {
    mkdirSync(join(this.store, JT_PROJECT), { recursive: true });
    writeFileSync(
      path,
      `${lines.map((line) => JSON.stringify(line)).join("\n")}\n`,
    );
  }

  invoked(role, turn, written, identity) {
    this.journal.advance(1).emit(
      "agentgraph",
      "oneharness-session",
      this.unsessioned,
      {
        role,
        turn,
        identity,
        history_id: written.historyId,
        history_dir: this.store,
        history_project: JT_PROJECT,
        history_session: written.session,
      },
      [{ id: written.historyId, kind: "oneharness_session", bytes: 0 }],
    );
  }

  started() {
    this.journal
      .advance(1)
      .emit("agentgraph", "member-started", this.unsessioned, {});
  }

  /**
   * One worker turn, its activity relayed record by record. `loop` repeats a
   * check and the reasoning after it that many times between reading the part
   * and committing it: the same two rows each pass, which the list draws as one
   * repeat block. `reads` more distinct files are read before it, so a turn can
   * hold more rows than a group shows at first. `calls` replaces every event but
   * the closing message with the ones it builds from the turn's start, and
   * `harness` names who ran the turn.
   */
  workerTurn(turn, { loop = 0, reads = 0, calls, harness = "claude" } = {}) {
    const written = this.located("skill");
    const startedAt = this.journal.at;
    const id = (n) => `toolu_jt_worker_${this.dispatch}_${turn}_${n}`;
    const message = {
      kind: "message",
      name: null,
      input: null,
      output: `Part ${turn} is tidied and committed.`,
    };
    const made = calls?.(startedAt);
    const events = (
      made === undefined
        ? [
            {
              kind: "reasoning",
              name: null,
              input: null,
              output: `Part ${turn}: reading its component first.`,
            },
            jtTimed(
              {
                kind: "tool_call",
                name: "Read",
                input: { file_path: `apps/dag-ui/src/parts/part-${turn}.tsx` },
                output: null,
              },
              id(1),
              "completed",
              startedAt,
            ),
            jtTimed(
              {
                kind: "tool_result",
                name: "Read",
                input: null,
                output: `1\texport const part${turn} = ${turn};`,
              },
              id(1),
              "completed",
              startedAt,
            ),
            ...Array.from({ length: reads }, (_, n) => [
              jtTimed(
                {
                  kind: "tool_call",
                  name: "Read",
                  input: {
                    file_path: `apps/dag-ui/src/parts/part-${turn}-${n}.tsx`,
                  },
                  output: null,
                },
                id(`read_${n}`),
                "completed",
                startedAt,
              ),
              jtTimed(
                {
                  kind: "tool_result",
                  name: "Read",
                  input: null,
                  output: `1\texport const piece${n} = ${n};`,
                },
                id(`read_${n}`),
                "completed",
                startedAt,
              ),
            ]).flat(),
            ...Array.from({ length: loop }, (_, pass) => [
              jtTimed(
                {
                  kind: "tool_call",
                  name: "Bash",
                  input: { command: "just check" },
                  output: null,
                },
                id(`check_${pass}`),
                "completed",
                startedAt,
              ),
              jtTimed(
                {
                  kind: "tool_result",
                  name: "Bash",
                  input: null,
                  output: "error: part two still fails its check",
                },
                id(`check_${pass}`),
                "completed",
                startedAt,
              ),
              {
                kind: "reasoning",
                name: null,
                input: null,
                output: "The check still fails; running it again.",
              },
            ]).flat(),
            jtTimed(
              {
                kind: "tool_call",
                name: "Bash",
                input: { command: `git commit -am "style: tidy part ${turn}"` },
                output: null,
              },
              id(2),
              "completed",
              startedAt,
            ),
            jtTimed(
              {
                kind: "tool_result",
                name: "Bash",
                input: null,
                output: `[jt ${turn}abc] style: tidy part ${turn}`,
              },
              id(2),
              "completed",
              startedAt,
            ),
            message,
          ]
        : [...made, message]
    ).map((event, index) => ({ ...event, index }));
    this.write(
      written.path,
      jtHistoryLines({
        session: written.session,
        historyId: written.historyId,
        started: startedAt,
        prompt:
          turn === 1
            ? "## What\nTidy each part, one commit each."
            : `Now tidy part ${turn}.`,
        events,
        text: events.at(-1).output,
        harness,
        labels: {},
      }),
    );
    this.invoked("agent", turn, written, JT_HARNESS[harness].harness_id);
    this.journal.advance(1).emit("agentgraph", "turn-started", this.labels, {
      transcript: written.at(),
      turn,
      role: "assistant",
      started_at: stamp(startedAt),
      origin: turn === 1 ? "task" : "supervisor",
    });
    for (const event of events)
      this.journal.advance(1).emit("agentgraph", "turn-activity", this.labels, {
        transcript: written.at({
          index: event.index,
          ...(event.tool_call_id ? { tool_call_id: event.tool_call_id } : {}),
        }),
        kind: event.kind,
        name: event.name,
        ...(event.tool_call_id ? { tool_call_id: event.tool_call_id } : {}),
        index: event.index,
      });
    this.journal.advance(1).emit("agentgraph", "turn-message", this.labels, {
      transcript: written.at(),
      turn,
      role: "assistant",
    });
    this.journal.advance(1).emit("agentgraph", "turn-completed", this.labels, {
      turn,
      role: "assistant",
      usage: FOCUS_USAGE,
      started_at: stamp(startedAt),
      finished_at: stamp(this.journal.at),
    });
  }

  /** The labels onejudge stamps on a judge call. */
  judgeLabels(role, turn) {
    return {
      agent_role: "judge",
      judge: "oneharness",
      "onepipeline.node": this.node,
      "onepipeline.run_id": this.run,
      role,
      session: this.session,
      turn: String(turn),
    };
  }

  /**
   * A supervisor's ruling on worker turn `turn`: its history record, its
   * `oneharness-session` record and its three journal records. `missing` leaves
   * no history record behind, and its message carries the copy a record made
   * before references did. `open` stops after the turn's start, the history
   * record written as far as `upTo` events and no further.
   */
  supervisorTurn(
    turn,
    ruling,
    { harness = "codex", missing = false, open = false, upTo } = {},
  ) {
    const written = this.located("user");
    const startedAt = this.journal.at;
    const events = jtJudgeEvents({
      dispatch: this.dispatch,
      turn,
      ruling,
      harness,
      at: startedAt,
    });
    const prompt = `The worker's turn ${turn} ended: Part ${turn} is tidied and committed. Judge it.`;
    const labels = this.judgeLabels("supervisor", turn);
    const call = {
      role: "supervisor",
      turn,
      written,
      harness,
      events,
      prompt,
      labels,
      startedAt,
      ruling,
      missing,
    };
    this.judgeCalls.push(call);
    if (!missing)
      this.write(
        written.path,
        jtHistoryLines({
          session: written.session,
          historyId: written.historyId,
          started: startedAt,
          prompt,
          events: open ? events.slice(0, upTo) : events,
          text: open ? null : ruling,
          harness,
          labels,
        }),
      );
    this.invoked("judge", turn, written, JT_HARNESS[harness].harness_id);
    this.journal.advance(1).emit("agentgraph", "turn-started", this.labels, {
      ...(missing ? { text: prompt } : { transcript: written.at() }),
      turn,
      role: "user",
      started_at: stamp(startedAt),
    });
    if (open) return call;
    this.journal.advance(20).emit("agentgraph", "turn-message", this.labels, {
      ...(missing ? { text: ruling } : { transcript: written.at() }),
      turn,
      role: "user",
      origin: "supervisor",
    });
    this.journal.advance(1).emit("agentgraph", "turn-completed", this.labels, {
      turn,
      role: "user",
      usage: {
        input_tokens: 51_204,
        output_tokens: 311,
        cache_read_tokens: 20_480,
      },
      started_at: stamp(startedAt),
      finished_at: stamp(this.journal.at),
    });
    return call;
  }

  /** The verdict judge's call: a history record alone, as on this host. */
  verdictJudge(
    ruling,
    {
      harness = "codex",
      ids = true,
      prompt = "You are a strict, careful evaluator of an AI assistant's behavior.",
    } = {},
  ) {
    const written = this.located("judge");
    const startedAt = this.journal.advance(5).at;
    const events = jtJudgeEvents({
      dispatch: this.dispatch,
      turn: 9,
      ruling,
      harness,
      ids,
      at: startedAt,
    });
    const labels = this.judgeLabels("judge", 1);
    this.write(
      written.path,
      jtHistoryLines({
        session: written.session,
        historyId: written.historyId,
        started: startedAt,
        prompt,
        events,
        text: ruling,
        harness,
        labels,
      }),
    );
    const call = {
      role: "judge",
      turn: 1,
      written,
      harness,
      events,
      prompt,
      labels,
      startedAt,
      ruling,
    };
    this.judgeCalls.push(call);
    this.journal.advance(20);
    return call;
  }

  /** The report the settlement stores, naming every judge call's record. */
  report(workerTurns, verdicts, { messages = true } = {}) {
    const link = (role, index, at, historyId) => ({
      session_id: `${role}-${index}-${this.stream}`,
      role,
      turn_index: index,
      started_at: stamp(at),
      finished_at: stamp(at + 20_000),
      ...(historyId ? { history_id: historyId } : {}),
    });
    const sessions = Array.from({ length: workerTurns }, (_, n) =>
      link("agent", n + 1, this.journal.at, undefined),
    );
    const attribution = [];
    const processes = [
      { role: "agent", op: "respond", program: "claude", pid: 4700 },
    ];
    this.judgeCalls.forEach((call, place) => {
      const index =
        call.role === "supervisor"
          ? call.turn
          : this.judgeCalls.filter((c) => c.role === "supervisor").length + 1;
      sessions.push(
        link("judge", index, call.startedAt, call.written.historyId),
      );
      const who = JT_HARNESS[call.harness];
      attribution.push({
        role: "judge",
        turn_index: index,
        ran: who.harness_id,
        fell_through: [],
        history_file: call.written.path,
        candidates: [
          {
            harness: who.harness,
            harness_id: who.harness_id,
            variant: who.variant,
            model: "a-judge-model",
            status: "ok",
            available: true,
            ran: true,
            failure_kind: null,
            exit_code: 0,
            duration_ms: 20_000,
            history_id: call.written.historyId,
            usage: {
              input_tokens: 51_204,
              output_tokens: 311,
              cache_read_tokens: 20_480,
            },
          },
        ],
      });
      processes.push({
        role: "judge",
        op: call.role === "supervisor" ? "supervisor" : "judge",
        program: who.harness,
        pid: 4800 + place,
      });
    });
    return `${JSON.stringify({
      schema_version: 14,
      transcript: {
        messages: Array.from({ length: messages ? workerTurns : 0 }, (_, n) => [
          { role: "user", content: `Tidy part ${n + 1}.` },
          {
            role: "assistant",
            content: `Part ${n + 1} is tidied and committed.`,
          },
        ]).flat(),
      },
      verdicts: verdicts.map(({ criterion, value, reason }) => ({
        criterion,
        kind: "boolean",
        verdict: { value, reason },
      })),
      completion_reason: "every part is tidied",
      telemetry: {
        wall_ms: 400_000,
        agent: {},
        judge: {},
        orchestration_ms: 1_000,
        sessions,
        attribution,
      },
      processes,
      control: null,
      supervisor_control: null,
    })}\n`;
  }

  /** The member settling, with the report the run keeps. */
  settle(dir, workerTurns, verdicts, options) {
    const report = this.report(workerTurns, verdicts, options);
    const seq = this.journal.advance(2).lines.length;
    this.journal.emit(
      "agentgraph",
      "member-settled",
      this.unsessioned,
      {
        completed: true,
        verdict: verdicts.map(({ criterion, value, reason }) => ({
          criterion,
          kind: "boolean",
          verdict: { value, reason },
        })),
        completion_reason: "every part is tidied",
        report_path: "/a/producing/librarys/scratch/report.json",
      },
      [{ id: `report-${this.stream}`, kind: "report", bytes: 0 }],
    );
    retainReport(dir, this.stream, seq, report);
  }

  /** The pointer-file line the engine writes as a judge call begins. */
  pointerLine(call) {
    const who = JT_HARNESS[call.harness];
    return JSON.stringify({
      schema_version: "1.0",
      history_id: call.written.historyId,
      history_dir: this.store,
      history_project: JT_PROJECT,
      history_session: call.written.session,
      history_file: call.written.path,
      name: `${this.stream}-worker-user`,
      project: "/home/operator/projects/observatory",
      ...who,
      started: stamp(call.startedAt).replace(/\.\d{3}Z$/u, "Z"),
      labels: call.labels,
    });
  }
}

const JT_CRITERIA = (met) => [
  {
    criterion: "every change is committed",
    value: true,
    reason: "the tree is clean",
  },
  {
    criterion: "the tests cover the change",
    value: met,
    reason: met ? "each part has its journey" : "no journey drives part three",
  },
];

/** What the judge-turns journeys are told about the corpus, and the steps they take. */
const JUDGE_TURNS = {
  run: JUDGE_TURNS_RUN,
  node: JT_NODE,
  sessions: JT_STREAMS.map((stream) => `${stream}.worker`),
  /** The newest settled dispatch's worker turns, and the steps the live one takes. */
  newestTurns: 3,
  steps: "judge-turns-steps.json",
};

export function buildJudgeTurnsRuns(root) {
  mkdirSync(root, { recursive: true });
  const store = join(root, "..", "judge-history");
  const start = now() - 50 * 60 * 1000;
  const { dir, journal } = plannedRun(
    root,
    JUDGE_TURNS_RUN,
    [[JT_NODE, "Tidy each part of the observatory, one commit each."]],
    start,
  );
  const run = { run_id: JUDGE_TURNS_RUN };
  for (const stream of JT_STREAMS) declareGraph(root, stream, ["worker"]);
  const dispatched = (attempt, retry) => {
    if (retry)
      journal
        .advance(1)
        .emit(
          "pipeline",
          "retry-requested",
          { ...run, node: JT_NODE },
          { reason: "the verdict judge found the criteria not met" },
        );
    journal
      .advance(1)
      .emit(
        "pipeline",
        "node-dispatched",
        { ...run, node: JT_NODE, persona: "engineer" },
        { attempt, persona: "engineer" },
      );
  };

  // Dispatch 1: a codex supervisor, and a codex verdict judge whose calls carry
  // no identity of their own; criteria met, then retried for a failed check.
  dispatched(1, false);
  const first = new JudgedDispatch({
    store,
    dispatch: 1,
    start: journal.at + 1_000,
  });
  first.started();
  first.workerTurn(1);
  first.supervisorTurn(
    1,
    '{"completion":false,"message":"Commit part two as well."}',
  );
  first.workerTurn(2);
  first.supervisorTurn(
    2,
    '{"completion":true,"reason":"Both parts are committed and the tree is clean."}',
  );
  first.verdictJudge(
    '{"value":true,"reason":"Both parts are committed and every check passes."}',
    { ids: false },
  );
  first.settle(dir, 2, JT_CRITERIA(true));
  journal.at = first.journal.at + 5_000;

  // Dispatch 2: a claude-code verdict judge answering in Markdown, with a call
  // whose result failed; its member settles with a criterion not met.
  dispatched(2, true);
  const second = new JudgedDispatch({
    store,
    dispatch: 2,
    start: journal.at + 1_000,
  });
  second.started();
  second.workerTurn(1);
  second.supervisorTurn(
    1,
    '{"completion":true,"reason":"Part one is committed."}',
  );
  // A ruling on a worker turn the worker's transcript holds none of, which the
  // read API serves with no `rules_on`.
  second.supervisorTurn(
    2,
    '{"completion":false,"message":"Part two is not started."}',
  );
  second.verdictJudge(
    "**Verdict: not met.** Part one is committed, but no journey drives it yet.",
    { harness: "claude" },
  );
  second.settle(dir, 1, JT_CRITERIA(false));
  journal.at = second.journal.at + 5_000;

  // Dispatch 3, the newest on disk: three worker turns, a ruling on each — the
  // second's history record lost — and a codex verdict judge.
  dispatched(3, true);
  const third = new JudgedDispatch({
    store,
    dispatch: 3,
    start: journal.at + 1_000,
  });
  third.started();
  third.workerTurn(1);
  // Its first ruling is a codex judge's remarks and then the ruling on a line of
  // its own, and its last one is wrapped in a code fence: each still reads as its
  // sentence wherever it is shown (`readRuling`, `packages/dag-model`).
  third.supervisorTurn(
    1,
    'Part one is in; part two is next.\n{"completion":false,"message":"Tidy part two next."}',
  );
  // Turn 2 reads six more files, then runs its check three times over before
  // committing: one loop, drawn as one repeat block of its two rows, past the
  // eight rows its group shows at first.
  third.workerTurn(2, { reads: 6, loop: 3 });
  third.supervisorTurn(
    2,
    '{"completion":false,"message":"Part three is still untouched."}',
    { missing: true },
  );
  third.workerTurn(3);
  third.supervisorTurn(
    3,
    '```json\n{"completion":true,"reason":"All three parts are committed."}\n```',
  );
  third.verdictJudge(
    '{"value":false,"reason":"No journey drives part three."}',
  );
  third.settle(dir, 3, JT_CRITERIA(false));

  // Dispatch 4, written by `judgeTurnsStep`: retried, one worker turn, and a
  // supervisor still at work on it — every record held back from the journal,
  // stamped after everything the journal holds.
  journal.at = third.journal.at + 60_000;
  const from = journal.lines.length;
  dispatched(4, true);
  const live = journal.lines.splice(from);
  journal.held = (journal.held ?? 0) + live.length;
  const fourth = new JudgedDispatch({
    store,
    dispatch: 4,
    start: journal.at + 1_000,
  });
  const opened = fourth.hold(() => {
    fourth.started();
    fourth.workerTurn(1);
  });
  const supervising = fourth.supervisorTurnHeld(
    '{"completion":true,"reason":"Part one is committed again."}',
  );
  Journal.writeMerged(journal.path, [
    journal,
    first.journal,
    second.journal,
    third.journal,
  ]);
  writeJson(join(root, "..", JUDGE_TURNS.steps), {
    journal: journal.path,
    pointer: join(dir, "oneharness-sessions.jsonl"),
    dispatch: { lines: [...live, ...opened, ...supervising.begun] },
    supervisor: supervising.files,
    rule: { lines: supervising.ended },
  });
}

JudgedDispatch.prototype.hold = function hold(write) {
  const from = this.journal.lines.length;
  write();
  const held = this.journal.lines.splice(from);
  this.journal.held = (this.journal.held ?? 0) + held.length;
  return held;
};

/**
 * The live supervisor's call, staged rather than written: the journal records
 * that open it and close it, and its history record's lines in the order the
 * judge writes them — begun with its reasoning, then each call and message.
 */
JudgedDispatch.prototype.supervisorTurnHeld = function supervisorTurnHeld(
  ruling,
) {
  const written = this.located("user");
  const startedAt = this.journal.at + 1_000;
  const events = jtJudgeEvents({
    dispatch: this.dispatch,
    turn: 1,
    ruling,
    harness: "codex",
    at: startedAt,
  });
  const prompt =
    "The worker's turn 1 ended: Part 1 is tidied and committed. Judge it.";
  const labels = this.judgeLabels("supervisor", 1);
  const call = {
    role: "supervisor",
    turn: 1,
    written,
    harness: "codex",
    events,
    prompt,
    labels,
    startedAt,
    ruling,
  };
  const lines = jtHistoryLines({
    session: written.session,
    historyId: written.historyId,
    started: startedAt,
    prompt,
    events,
    text: ruling,
    harness: "codex",
    labels,
  });
  const begun = this.hold(() => {
    this.journal.at = startedAt;
    this.invoked("judge", 1, written, "codex:primary");
    this.journal.advance(1).emit("agentgraph", "turn-started", this.labels, {
      transcript: written.at(),
      turn: 1,
      role: "user",
      started_at: stamp(startedAt),
    });
  });
  const ended = this.hold(() => {
    this.journal.advance(20).emit("agentgraph", "turn-message", this.labels, {
      transcript: written.at(),
      turn: 1,
      role: "user",
      origin: "supervisor",
    });
    this.journal.advance(1).emit("agentgraph", "turn-completed", this.labels, {
      turn: 1,
      role: "user",
      started_at: stamp(startedAt),
      finished_at: stamp(this.journal.at),
    });
  });
  return {
    begun,
    ended,
    files: {
      path: written.path,
      pointer: this.pointerLine(call),
      // The record as it grows: begun with its first event, then one event at a
      // time, then closed.
      lines: lines.map((line) => JSON.stringify(line)),
      events: events.map((event) => ({
        index: event.index,
        kind: event.kind,
        output: event.output,
      })),
    },
  };
};

export function judgeTurnsFacts() {
  return JUDGE_TURNS;
}

// The event-order corpus: one live run whose node was dispatched twice, the second
// dispatch's worker still in its first turn. Others record throughout: checks the
// node made inside a worker's turn, inside a ruling and between the two dispatches,
// and records of the run's own beside every one of them — two of them made at the
// instant of the record before. The run is long enough that neither the node's list
// nor the run's fits a screen. `dag-ui-event-order.spec.ts` reads it and appends to it.

const EVENT_ORDER = {
  run: "dag-ui-event-order",
  node: "woven",
  streams: ["node-scope-1794000000021-4721", "node-scope-1794000000022-4722"],
};

export function buildEventOrderRuns(root) {
  mkdirSync(root, { recursive: true });
  const { run: runId, node, streams } = EVENT_ORDER;
  const store = join(root, "..", "event-order-history");
  const start = now() - 20 * 60 * 1000;
  const { dir, journal } = plannedRun(
    root,
    runId,
    [[node, "Weave the two halves together."]],
    start,
  );
  for (const stream of streams) declareGraph(root, stream, ["worker"]);
  const run = { run_id: runId };
  // A word for each list, since every other letter of one can repeat.
  const nodeLetters = squareFree(40);
  const runLetters = squareFree(40);
  // One record of the node's and one of the run's, `seconds` after `from`.
  const others = (from, seconds) => {
    for (const second of seconds) {
      journal.at = from + second * 1_000 - 1_000;
      emitVaried(journal, nodeLetters.shift(), { ...run, node });
      journal.at -= 1_000;
      emitVaried(journal, runLetters.shift(), run);
    }
  };
  const dispatched = (attempt) =>
    journal
      .advance(1)
      .emit(
        "pipeline",
        "node-dispatched",
        { ...run, node, persona: "engineer" },
        { attempt, persona: "engineer" },
      );
  const dispatch = (n) =>
    new JudgedDispatch({
      store,
      dispatch: n,
      start: journal.at + 1_000,
      run: runId,
      node,
      stream: streams[n - 1],
    });

  dispatched(1);
  const first = dispatch(1);
  first.started();
  const turnAt = first.journal.at;
  first.workerTurn(1, { reads: 4 });
  const rulingAt = first.journal.at;
  first.supervisorTurn(
    1,
    '{"completion":false,"message":"Weave the second half as well."}',
  );
  first.workerTurn(2);
  first.supervisorTurn(
    2,
    '{"completion":true,"reason":"Both halves are woven."}',
  );
  first.settle(dir, 2, JT_CRITERIA(false));
  const settledAt = first.journal.at;
  // Inside the worker's turn, inside the ruling, then after the dispatch settled.
  others(turnAt, [6, 9]);
  others(rulingAt, [8, 14]);
  others(settledAt, [3, 5, 9]);

  journal
    .advance(1)
    .emit(
      "pipeline",
      "retry-requested",
      { ...run, node },
      { reason: "a criterion was not met" },
    );
  dispatched(2);
  const second = dispatch(2);
  second.started();
  const liveAt = second.journal.at;
  second.workerTurn(1, { reads: 40 });
  // Still in that turn: its commit, its last words and its end have not been written.
  second.journal.lines.splice(-6);
  others(
    liveAt,
    Array.from({ length: 24 }, (_, n) => 5 + n * 3),
  );
  Journal.writeMerged(journal.path, [journal, first.journal, second.journal]);
}

/** What the event-order journey is told: its run, and the session still at work. */
export function eventOrderFacts() {
  const { run, node, streams } = EVENT_ORDER;
  return { run, node, stream: streams[1], session: `${streams[1]}.worker` };
}

// The readable-tools corpus: one judged dispatch whose worker turns hold every
// shape a tool row is read in — a claude-code `Bash` call with a description and
// one without, an `Edit`, and a codex `command_execution` of several hundred
// characters wrapped in the shell codex records it under — and whose verdict
// judge was handed a prompt of thousands of lines, as a judge reading a whole
// transcript is. `dag-ui-readable-tools.spec.ts` reads it.

const RT_RUN = "dag-ui-readable-tools";
const RT_NODE = "readable";
const RT_STREAM = "node-scope-1794000000011-4711";

/** The claude-code turn's calls: what each collapsed row is to read. */
const RT_CLAUDE_CALLS = {
  described: {
    command: "just check --affected-by readable-rows",
    description: "Run the affected checks",
  },
  bare: { command: "git status --short" },
  edit: {
    file_path: "apps/dag-ui/src/parts/readable.tsx",
    old_string: "export const readable = false;",
    new_string: "export const readable = true;",
  },
};

/** The codex call's command, unwrapped: well past one line at any width. */
const RT_CODEX_COMMAND = [
  "for part in apps/dag-ui/src/parts/*.tsx; do",
  'printf "checking %s\\n" "$part";',
  'grep -n "export const" "$part" | sed -e "s/export const //" -e "s/ = .*//";',
  "done;",
  "npx vitest run apps/dag-ui/src/parts --reporter=dot --silent",
  "--coverage.enabled=false --pool=threads --poolOptions.threads.singleThread",
  "&& npx tsc -p apps/dag-ui/tsconfig.json --noEmit --pretty false",
  "&& node node_modules/@biomejs/biome/bin/biome check apps/dag-ui/src/parts",
  "--diagnostic-level=error --max-diagnostics=50",
  '&& echo "every part reads, types and lints cleanly"',
].join(" ");

/** The verdict judge's prompt: a transcript of thousands of lines, then the ask. */
const RT_JUDGE_PROMPT_LINES = 2_400;

function rtJudgePrompt() {
  return [
    "Judge the transcript below against each criterion.",
    "",
    ...Array.from(
      { length: RT_JUDGE_PROMPT_LINES },
      (_, n) =>
        `${n + 1}. The worker read part ${n % 7} and kept its tree clean.`,
    ),
    "",
    "Answer as JSON.",
  ].join("\n");
}

function rtClaudeCalls(at) {
  const id = (n) => `toolu_rt_${n}`;
  const pair = (n, name, input, output) => [
    jtTimed(
      { kind: "tool_call", name, input, output: null },
      id(n),
      "completed",
      at,
    ),
    jtTimed(
      { kind: "tool_result", name, input: null, output },
      id(n),
      "completed",
      at,
    ),
  ];
  return [
    ...pair(1, "Bash", RT_CLAUDE_CALLS.described, "every check passed"),
    ...pair(
      2,
      "Bash",
      RT_CLAUDE_CALLS.bare,
      " M apps/dag-ui/src/parts/readable.tsx",
    ),
    ...pair(3, "Edit", RT_CLAUDE_CALLS.edit, "The file has been updated."),
  ];
}

function rtCodexCalls(at) {
  const input = {
    command: `/bin/bash -lc '${RT_CODEX_COMMAND.replaceAll("'", "'\\''")}'`,
  };
  return [
    jtTimed(
      { kind: "tool_call", name: "command_execution", input, output: null },
      "call_rt_codex",
      "completed",
      at,
    ),
    jtTimed(
      {
        kind: "tool_result",
        name: "command_execution",
        input: null,
        output: "every part reads, types and lints cleanly",
      },
      "call_rt_codex",
      "completed",
      at,
    ),
  ];
}

const READABLE_TOOLS = {
  run: RT_RUN,
  node: RT_NODE,
  session: `${RT_STREAM}.worker`,
  claude: RT_CLAUDE_CALLS,
  codexCommand: RT_CODEX_COMMAND,
  judgePromptLines: RT_JUDGE_PROMPT_LINES,
  verdict: "Every part reads, types and lints cleanly.",
};

export function buildReadableToolsRuns(root) {
  mkdirSync(root, { recursive: true });
  const store = join(root, "..", "readable-history");
  const start = now() - 30 * 60 * 1000;
  const { dir, journal } = plannedRun(
    root,
    RT_RUN,
    [[RT_NODE, "Make every part readable, one commit each."]],
    start,
  );
  declareGraph(root, RT_STREAM, ["worker"]);
  journal
    .advance(1)
    .emit(
      "pipeline",
      "node-dispatched",
      { run_id: RT_RUN, node: RT_NODE, persona: "engineer" },
      { attempt: 1, persona: "engineer" },
    );
  const member = new JudgedDispatch({
    store,
    dispatch: 1,
    start: journal.at + 1_000,
    run: RT_RUN,
    node: RT_NODE,
    stream: RT_STREAM,
  });
  member.started();
  member.workerTurn(1, { calls: rtClaudeCalls });
  member.supervisorTurn(
    1,
    '{"completion":false,"message":"Now check every part in one command."}',
  );
  member.workerTurn(2, { calls: rtCodexCalls, harness: "codex" });
  member.supervisorTurn(
    2,
    '{"completion":true,"reason":"Every part is checked."}',
  );
  member.verdictJudge(
    JSON.stringify({ value: true, reason: READABLE_TOOLS.verdict }),
    { prompt: rtJudgePrompt() },
  );
  // A report holding no transcript of its own, so the worker's turns are read
  // from their history records, every call in them.
  member.settle(dir, 2, JT_CRITERIA(true), { messages: false });
  Journal.writeMerged(journal.path, [journal, member.journal]);
}

export function readableToolsFacts() {
  return READABLE_TOOLS;
}

/** The live dispatch's steps, as `buildJudgeTurnsRuns` wrote them. */
const judgeTurnsStepsSchema = z.object({
  journal: z.string().min(1),
  pointer: z.string().min(1),
  dispatch: z.object({ lines: z.array(z.string()) }),
  rule: z.object({ lines: z.array(z.string()) }),
  supervisor: z.object({
    path: z.string().min(1),
    pointer: z.string().min(1),
    lines: z.array(z.string()).min(3),
  }),
});

/** How many of the supervisor's history lines the steps so far have written. */
const judgeTurnsProgressSchema = z.object({
  lines: z.number().int().nonnegative(),
});

/**
 * Take one step of the live dispatch: `dispatch` relays its opening and the
 * supervisor's start and names the supervisor's call on the pointer file, its
 * history record holding the run's start and first event; `judge N` writes the
 * record's next N events, with nothing in the journal; `rule` closes the record
 * and relays the ruling's message and end.
 */
export function judgeTurnsStep(root, step) {
  const steps = judgeTurnsStepsSchema.parse(
    JSON.parse(readFileSync(join(root, "..", JUDGE_TURNS.steps), "utf8")),
  );
  const progress = join(root, "..", "judge-turns-progress.json");
  const written = existsSync(progress)
    ? judgeTurnsProgressSchema.parse(JSON.parse(readFileSync(progress, "utf8")))
        .lines
    : 0;
  const record = steps.supervisor;
  const writeTo = (count) => {
    mkdirSync(dirname(record.path), { recursive: true });
    appendFileSync(
      record.path,
      record.lines
        .slice(written, count)
        .map((line) => `${line}\n`)
        .join(""),
    );
    writeJson(progress, { lines: count });
  };
  const [verb, count] = step.split(":");
  if (verb === "dispatch") {
    appendLines(steps.journal, steps.dispatch.lines);
    writeTo(2);
    appendFileSync(steps.pointer, `${record.pointer}\n`);
  } else if (verb === "judge") {
    const more = count === undefined ? 1 : Number(count);
    if (!Number.isInteger(more) || more < 1)
      throw new Error(
        `'${step}' names no number of events: write 'judge:N' for N of 1 or more`,
      );
    writeTo(Math.min(written + more, record.lines.length - 1));
  } else if (verb === "rule") {
    writeTo(record.lines.length);
    appendLines(steps.journal, steps.rule.lines);
  } else {
    throw new Error(`'${step}' is not a step of the live dispatch`);
  }
}

// The turn-times corpus, which `dag-ui-turn-times.spec.ts` reads: one judged worker
// under Claude Code and one under Codex, each of three turns with a start and a
// length of its own, the third still running until `turnTimesStep` settles both; and
// a run recorded before records named their transcripts. Every command, file and
// reply is invented.

const TT_RUN = "dag-ui-turn-times";
const TT_BEFORE_RUN = "dag-ui-turn-times-before";
const TT_STEPS = "turn-times-steps.json";

/**
 * How long after the journal's clock a history file's measurement of the same call
 * is: far enough that a drawn time says which of the two it was read from.
 */
const TT_JOURNAL_LAG = 2_000;

/**
 * The turns of each worker. A call runs `from`–`to` seconds into its turn, and `by`
 * says which record times it: `history` measured both; `length` is Codex's call the
 * history measured only the length of; `journal` is a call no history times. `omitted`
 * is one the member's readable report does not hold (issue #941), and `unnamed` one
 * it holds under no call id. `until` is how far
 * into its turn the running third turn has got.
 */
const TT_WORKERS = [
  {
    node: "claude-worker",
    harness: "claude",
    stream: "node-scope-1794000000021-4721",
    turns: [
      {
        seconds: 94,
        said: [4, "Reading the telescope's schedule first."],
        reply: "The schedule is read and its check passes.",
        calls: [
          { name: "Read", from: 6, to: 9, by: "history" },
          { name: "Bash", from: 14, to: 61, by: "history" },
        ],
      },
      {
        seconds: 41,
        reply: "The mirror's schedule is written.",
        calls: [
          { name: "Write", from: 5, to: 8, by: "journal" },
          { name: "Grep", from: 11, to: 30, by: "journal", omitted: true },
        ],
      },
      {
        seconds: 73,
        until: 40,
        reply: "Every dome is scheduled.",
        calls: [
          { name: "Glob", from: 7, to: 19, by: "journal" },
          { name: "Edit", from: 32, to: 55, by: "journal" },
        ],
      },
    ],
  },
  {
    node: "codex-worker",
    harness: "codex",
    stream: "node-scope-1794000000022-4722",
    turns: [
      {
        seconds: 58,
        said: [3, "Listing the lenses before cleaning any."],
        reply: "The lenses are listed.",
        calls: [
          {
            name: "list_lenses",
            from: 8,
            to: 35,
            by: "history",
            unnamed: true,
          },
          { name: "read_lens", from: 38, to: 44, by: "history" },
        ],
      },
      {
        seconds: 127,
        reply: "Both lenses are clean.",
        calls: [
          { name: "clean_lens", from: 12, to: 74, by: "length" },
          {
            name: "check_lens",
            from: 80,
            to: 103,
            by: "history",
            omitted: true,
          },
        ],
      },
      {
        seconds: 66,
        until: 36,
        reply: "The lenses are back in the dome.",
        calls: [
          { name: "mount_lens", from: 9, to: 28, by: "length" },
          { name: "test_lens", from: 31, to: 52, by: "history" },
        ],
      },
    ],
  },
];

/** A worker whose turns run on a schedule, their records split where it is read live. */
class ScheduledDispatch extends JudgedDispatch {
  constructor({ worker, ...options }) {
    super({ ...options, node: worker.node, stream: worker.stream });
    this.worker = worker;
    this.messages = [];
    /** What the settling step writes: history lines, by file. */
    this.later = [];
    this.expected = { turns: [], calls: [] };
  }

  callId(turn, position) {
    return `${this.worker.harness === "codex" ? "item" : "toolu"}_${this.worker.node}_${turn}_${position + 1}`;
  }

  /** The history's events of one turn, each with the moment it was written. */
  scheduledEvents(turn, { said, reply, calls, seconds }, startedAt) {
    const words = (output, after) => ({
      at: startedAt + after * 1_000,
      event: { kind: "message", name: null, input: null, output },
    });
    const events = said === undefined ? [] : [words(said[1], said[0])];
    calls.forEach(({ name, from, to, by }, position) => {
      const start = startedAt + from * 1_000;
      const end = startedAt + to * 1_000;
      const identity = {
        name,
        tool_call_id: this.callId(turn, position),
      };
      const times =
        by === "history"
          ? {
              started_at: stamp(start),
              finished_at: stamp(end),
              duration_ms: end - start,
            }
          : by === "length"
            ? { duration_ms: end - start }
            : {};
      const input = { target: `observatory/${name.toLowerCase()}.txt` };
      const output = `${name} finished`;
      // Codex reports a call once, when it is over; Claude Code reports the call as
      // it begins and what it returned as a record of its own.
      if (this.worker.harness === "codex")
        events.push({
          at: end,
          event: {
            kind: "tool_call",
            ...identity,
            input,
            output,
            status: "completed",
            ...times,
          },
        });
      else
        events.push(
          {
            at: start,
            event: {
              kind: "tool_call",
              ...identity,
              input,
              output: null,
              ...times,
            },
          },
          {
            at: end,
            event: {
              kind: "tool_result",
              ...identity,
              input: null,
              output,
              ...times,
            },
          },
        );
    });
    events.push(words(reply, seconds - 1));
    return events
      .sort((left, right) => left.at - right.at)
      .map(({ at, event }, index) => ({ at, event: { ...event, index } }));
  }

  scheduledTurn(turn, scheduled) {
    const { seconds, reply, calls, until } = scheduled;
    const written = this.located("skill");
    this.journal.advance(1);
    const startedAt = this.journal.at;
    const finishedAt = startedAt + seconds * 1_000;
    const cut = until === undefined ? finishedAt : startedAt + until * 1_000;
    const who = JT_HARNESS[this.worker.harness];
    const prompt =
      turn === 1
        ? "## What\nLook after the observatory."
        : `Now part ${turn} of the observatory.`;
    const events = this.scheduledEvents(turn, scheduled, startedAt);
    const lines = jtHistoryLines({
      session: written.session,
      historyId: written.historyId,
      started: startedAt,
      prompt,
      events: events.map(({ event }) => event),
      text: reply,
      harness: this.worker.harness,
      labels: {},
    });
    Object.assign(lines.at(-1), {
      timestamp: stamp(finishedAt),
      duration_ms: seconds * 1_000,
      finished_at: stamp(finishedAt),
    });
    const early = 1 + events.filter(({ at }) => at <= cut).length;
    this.write(
      written.path,
      until === undefined ? lines : lines.slice(0, early),
    );
    if (until !== undefined)
      this.later.push({
        path: written.path,
        lines: lines.slice(early).map((line) => JSON.stringify(line)),
      });

    this.invoked("agent", turn, written, who.harness_id);
    this.journal.at = startedAt;
    this.journal.emit("agentgraph", "turn-started", this.labels, {
      transcript: written.at(),
      turn,
      role: "assistant",
      started_at: stamp(startedAt),
      origin: turn === 1 ? "task" : "supervisor",
    });
    // The journal's clock reads a history-measured call late, so a bar drawn at the
    // measured time was not drawn from the journal.
    const measured = new Set(
      calls.flatMap(({ by }, position) =>
        by === "history" ? [this.callId(turn, position)] : [],
      ),
    );
    const relay = ({ at, event }) => {
      this.journal.at =
        at + (measured.has(event.tool_call_id) ? TT_JOURNAL_LAG : 0);
      this.journal.emit("agentgraph", "turn-activity", this.labels, {
        transcript: written.at({
          index: event.index,
          ...(event.tool_call_id ? { tool_call_id: event.tool_call_id } : {}),
        }),
        kind: event.kind,
        name: event.name,
        ...(event.tool_call_id ? { tool_call_id: event.tool_call_id } : {}),
        index: event.index,
        ...(event.status ? { status: event.status } : {}),
      });
    };
    events.filter(({ at }) => at <= cut).forEach(relay);
    const close = () => {
      events.filter(({ at }) => at > cut).forEach(relay);
      this.journal.at = finishedAt - 1_000;
      this.journal.emit("agentgraph", "turn-message", this.labels, {
        transcript: written.at(),
        turn,
        role: "assistant",
      });
      this.journal.at = finishedAt;
      this.journal.emit("agentgraph", "turn-completed", this.labels, {
        turn,
        role: "assistant",
        usage: FOCUS_USAGE,
        started_at: stamp(startedAt),
        finished_at: stamp(finishedAt),
      });
    };
    const held = until === undefined ? [] : this.hold(close);
    if (until === undefined) close();

    // The member's readable report: the tool activity onejudge kept, less what it
    // dropped.
    const idsWhere = (which) =>
      new Set(
        calls.flatMap((call, position) =>
          call[which] ? [this.callId(turn, position)] : [],
        ),
      );
    const omitted = idsWhere("omitted");
    const unnamed = idsWhere("unnamed");
    this.messages.push(
      { role: "user", content: prompt },
      {
        role: "assistant",
        content: reply,
        events: events
          .map(({ event }) => event)
          .filter(
            ({ kind, tool_call_id }) =>
              kind !== "message" && !omitted.has(tool_call_id),
          )
          .map(({ kind, name, input, output, index, tool_call_id }) => ({
            kind,
            name,
            input,
            output,
            index,
            ...(unnamed.has(tool_call_id) ? {} : { tool_call_id }),
          })),
      },
    );
    this.expected.turns.push({
      turn,
      startedAt: stamp(startedAt),
      seconds,
      // The last thing the running turn recorded.
      ...(until === undefined
        ? {}
        : {
            runningSeconds:
              (Math.max(
                ...events.filter(({ at }) => at <= cut).map(({ at }) => at),
              ) -
                startedAt) /
              1_000,
          }),
      reply,
      repliedAt: stamp(finishedAt - 1_000),
    });
    calls.forEach(({ name, from, to }, position) => {
      const codex = this.worker.harness === "codex";
      this.expected.calls.push({
        id: this.callId(turn, position),
        turn,
        name,
        startedAt: stamp(startedAt + from * 1_000),
        seconds: to - from,
        running:
          until === undefined || to <= until
            ? "finished"
            : from <= until && !codex
              ? "in-flight"
              : "unrecorded",
      });
    });
    return held;
  }

  /** The report, with the worker's own transcript as onejudge writes one. */
  report(...given) {
    const report = JSON.parse(super.report(...given));
    report.transcript.messages = this.messages;
    // Only the judge's sessions are linked, as in every report on this host.
    report.telemetry.sessions = report.telemetry.sessions.filter(
      ({ role }) => role === "judge",
    );
    return `${JSON.stringify(report)}\n`;
  }

  /** The member settling, held back: its record and the report the run will keep. */
  settledLater() {
    const report = this.report(this.worker.turns.length, JT_CRITERIA(true));
    this.journal.advance(2);
    const seq = this.journal.lines.length + (this.journal.held ?? 0);
    const lines = this.hold(() =>
      this.journal.emit(
        "agentgraph",
        "member-settled",
        this.unsessioned,
        {
          completed: true,
          completion_reason: "the observatory is looked after",
          report_path: "/a/producing/librarys/scratch/report.json",
        },
        [{ id: `report-${this.stream}`, kind: "report", bytes: 0 }],
      ),
    );
    return { lines, report: { stream: this.stream, seq, text: report } };
  }
}

let turnTimes;

export function buildTurnTimesRuns(root) {
  mkdirSync(root, { recursive: true });
  const store = join(root, "..", "turn-times-history");
  const { dir, journal } = plannedRun(
    root,
    TT_RUN,
    TT_WORKERS.map(({ node }) => [node, "Look after the observatory."]),
    now() - 20 * 60 * 1000,
  );
  const members = TT_WORKERS.map((worker, place) => {
    declareGraph(root, worker.stream, ["worker"]);
    journal
      .advance(1)
      .emit(
        "pipeline",
        "node-dispatched",
        { run_id: TT_RUN, node: worker.node, persona: "engineer" },
        { attempt: 1, persona: "engineer" },
      );
    const member = new ScheduledDispatch({
      store,
      dispatch: place + 1,
      start: journal.at + 1_000,
      run: TT_RUN,
      worker,
    });
    member.started();
    const [first, second, third] = worker.turns;
    member.scheduledTurn(1, first);
    member.supervisorTurn(1, '{"completion":false,"message":"Go on."}');
    member.scheduledTurn(2, second);
    member.supervisorTurn(2, '{"completion":false,"message":"Finish it."}');
    const held = member.scheduledTurn(3, third);
    const settled = member.settledLater();
    return {
      member,
      lines: [...held, ...settled.lines],
      report: settled.report,
    };
  });
  Journal.writeMerged(journal.path, [
    journal,
    ...members.map(({ member }) => member.journal),
  ]);
  writeJson(join(root, "..", TT_STEPS), {
    dir,
    journal: journal.path,
    lines: members.flatMap(({ lines }) => lines),
    histories: members.flatMap(({ member }) => member.later),
    reports: members.map(({ report }) => report),
  });
  turnTimes = {
    run: TT_RUN,
    workers: members.map(({ member }) => ({
      node: member.worker.node,
      session: member.session,
      harness: JT_HARNESS[member.worker.harness].harness_id,
      ...member.expected,
    })),
    before: writeRunBeforeReferences(root),
  };
}

/**
 * A run recorded before turn records named their transcripts: each record holds a
 * copy of its text, no history file is named by any, and the report holds one call
 * the journal never relayed.
 */
function writeRunBeforeReferences(root) {
  const node = "before";
  const stream = "node-scope-1793000000001-4731";
  const session = `${stream}.worker`;
  const { dir, journal } = plannedRun(
    root,
    TT_BEFORE_RUN,
    [[node, "Sweep the dome."]],
    now() - 3 * 60 * 60 * 1000,
  );
  declareGraph(root, stream, ["worker"]);
  journal
    .advance(1)
    .emit(
      "pipeline",
      "node-dispatched",
      { run_id: TT_BEFORE_RUN, node, persona: "engineer" },
      { attempt: 1, persona: "engineer" },
    );
  const relayed = new Journal(dir, stream, journal.at + 1_000);
  const unsessioned = {
    run_id: stream,
    node,
    member: "worker",
    persona: "engineer",
    "onepipeline.run_id": TT_BEFORE_RUN,
    "onepipeline.node": node,
    "onepipeline.persona": "engineer",
  };
  const labels = { ...unsessioned, session };
  relayed.emit("agentgraph", "member-started", unsessioned, {});
  const startedAt = relayed.advance(1).at;
  const instruction = "Sweep the dome, then say it is swept.";
  const reply = "The dome is swept.";
  const at = (seconds, kind, payload) => {
    relayed.at = startedAt + seconds * 1_000;
    relayed.emit("agentgraph", kind, labels, payload);
  };
  at(0, "turn-started", {
    turn: 1,
    role: "assistant",
    instruction,
    started_at: stamp(startedAt),
  });
  at(9, "turn-activity", {
    kind: "tool_call",
    name: "sweep_floor",
    detail: '{"target":"dome/floor"}',
    tool_call_id: "before_1",
    index: 0,
  });
  at(33, "turn-activity", {
    kind: "tool_result",
    name: null,
    detail: "",
    output: "swept",
    tool_call_id: "before_1",
    index: 1,
  });
  // One finished record for the whole call, as Codex relays one: its end, and no
  // length anywhere.
  at(47, "turn-activity", {
    kind: "tool_call",
    name: "sweep_stairs",
    detail: '{"target":"dome/stairs"}',
    output: "swept",
    status: "completed",
    tool_call_id: "before_2",
    index: 2,
  });
  at(51, "turn-message", { turn: 1, role: "assistant", text: reply });
  at(52, "turn-completed", {
    turn: 1,
    role: "assistant",
    usage: FOCUS_USAGE,
    started_at: stamp(startedAt),
    finished_at: stamp(startedAt + 52_000),
  });
  const call = (index, name, target, id, output) => ({
    kind: "tool_call",
    name,
    input: { target },
    output,
    index,
    tool_call_id: id,
  });
  const seq = relayed.advance(2).lines.length;
  relayed.emit(
    "agentgraph",
    "member-settled",
    unsessioned,
    {
      completed: true,
      completion_reason: "the dome is swept",
      report_path: "/a/producing/librarys/scratch/report.json",
    },
    [{ id: `report-${stream}`, kind: "report", bytes: 0 }],
  );
  retainReport(
    dir,
    stream,
    seq,
    `${JSON.stringify({
      schema_version: 14,
      transcript: {
        messages: [
          { role: "user", content: instruction },
          {
            role: "assistant",
            content: reply,
            events: [
              call(0, "sweep_floor", "dome/floor", "before_1", "swept"),
              call(2, "sweep_stairs", "dome/stairs", "before_2", "swept"),
              call(3, "lock_door", "dome/door", "before_3", "locked"),
            ],
          },
        ],
      },
      verdicts: [],
      completion_reason: "the dome is swept",
      telemetry: null,
      processes: [],
      control: null,
      supervisor_control: null,
    })}\n`,
  );
  Journal.writeMerged(journal.path, [journal, relayed]);
  return {
    run: TT_BEFORE_RUN,
    node,
    session,
    turn: { startedAt: stamp(startedAt), seconds: 52 },
    spanned: {
      name: "sweep_floor",
      startedAt: stamp(startedAt + 9_000),
      seconds: 24,
    },
    ended: { name: "sweep_stairs", at: stamp(startedAt + 47_000) },
    untimed: { name: "lock_door", id: "before_3" },
  };
}

export function turnTimesFacts() {
  return turnTimes;
}

const turnTimesStepsSchema = z.object({
  dir: z.string().min(1),
  journal: z.string().min(1),
  lines: z.array(z.string()).min(1),
  histories: z.array(
    z.object({ path: z.string().min(1), lines: z.array(z.string()).min(1) }),
  ),
  reports: z.array(
    z.object({
      stream: z.string().min(1),
      seq: z.number().int().nonnegative(),
      text: z.string().min(1),
    }),
  ),
});

/** End both workers' running turns and settle their members, as their graphs would. */
export function turnTimesStep(root) {
  const steps = turnTimesStepsSchema.parse(
    JSON.parse(readFileSync(join(root, "..", TT_STEPS), "utf8")),
  );
  for (const { path, lines } of steps.histories)
    appendFileSync(path, lines.map((line) => `${line}\n`).join(""));
  for (const { stream, seq, text } of steps.reports)
    retainReport(steps.dir, stream, seq, text);
  appendLines(steps.journal, steps.lines);
}

// The file-changes corpus, which `dag-ui-file-changes.spec.ts` reads: one worker whose
// turns changed files while one call, several calls and no call ran, whose last turn
// is still running until `fileChangesStep` has it edit a file with a real shell
// command in a real git worktree and then settles it. Every path and word is invented.

const FC_RUN = "dag-ui-file-changes";
const FC_NODE = "payment-form";
const FC_STATE = "file-changes-state.json";
const FC_WORKTREE = "file-changes-worktree";
const FC_ONLY_CALL = "bun run format";
const FC_CALLS = ["bun run generate-totals", "bun run tidy-imports"];
/** A line of each recorded diff, which no list may carry. */
const FC_DIFF_LINE = "the-diff-alone-says-this";
/** A file the live turn's shell command edits, among the others it touches. */
const FC_LIVE_FILES = [
  "card-field.ts",
  "totals.ts",
  "receipt.ts",
  "currency.ts",
  "address-lines.ts",
  "expiry-date.ts",
  "submit-button.ts",
  "form-errors.ts",
];
const FC_LIVE_COMMAND = `sed -i 's/quiet/${FC_DIFF_LINE}/' src/*.ts`;

const FC_PATCH = `diff --git a/src/payment/card-field.ts b/src/payment/card-field.ts
--- a/src/payment/card-field.ts
+++ b/src/payment/card-field.ts
@@ -1,6 +1,7 @@
 // Groups a card number as it is typed.
-export const label = "Card no";
+export const label = "Card number";
+// ${FC_DIFF_LINE}
 export function group(digits: string): string {
   const kept = digits.slice(0, 16);
-  return kept.replace(/(.{4})/g, "$1 ");
+  return kept.replace(/(.{4})(?=.)/g, "$1 ");
 }
`;
const FC_TOTALS_PATCH = `diff --git a/src/payment/totals.ts b/src/payment/totals.ts
--- a/src/payment/totals.ts
+++ b/src/payment/totals.ts
@@ -1,2 +1,3 @@
 export const cents = 100;
+export const ${FC_DIFF_LINE.replaceAll("-", "_")} = "${FC_DIFF_LINE}";
 export const free = 0;
`;

const fcFile = (path, added, removed, over = {}) => ({
  path,
  old_path: null,
  status: "modified",
  added,
  removed,
  omitted: null,
  ...over,
});

/** One change as `oneharness` records it. */
function fcChange({
  files = [],
  during = [],
  patch = null,
  unavailable = null,
}) {
  const sum = (key) =>
    files.reduce((total, file) => total + (file[key] ?? 0), 0);
  return {
    kind: "files_changed",
    name: null,
    input: {
      files,
      files_total: files.length,
      added: sum("added"),
      removed: sum("removed"),
      tool_call_ids: during,
      unavailable,
    },
    output: patch,
  };
}

const fcCall = (id, command) => ({
  kind: "tool_call",
  name: "Bash",
  input: { command },
  output: null,
  tool_call_id: id,
});
const fcResult = (id) => ({
  kind: "tool_result",
  name: "Bash",
  input: null,
  output: "done",
  status: "completed",
  tool_call_id: id,
});

/** A worker whose history and journal hold the changes its turns made. */
class ChangingWorker extends JudgedDispatch {
  /** One turn: each event `after` seconds into it, closed unless `open`. */
  changingTurn(turn, scheduled, { reply, open = false, historyOff = false }) {
    const written = this.located("skill");
    this.journal.advance(1);
    const startedAt = this.journal.at;
    const at = (after) => startedAt + after * 1_000;
    const events = [
      ...scheduled,
      ...(open
        ? []
        : [
            [
              scheduled.at(-1)[0] + 2,
              { kind: "message", name: null, input: null, output: reply },
            ],
          ]),
    ].map(([after, event], index) => ({
      after,
      event: {
        ...event,
        started_at: stamp(
          at(event.kind === "files_changed" ? after - 1 : after),
        ),
        finished_at: stamp(at(after)),
        index,
      },
    }));
    this.write(
      written.path,
      jtHistoryLines({
        session: written.session,
        historyId: written.historyId,
        started: startedAt,
        prompt: `## What\nLook after the payment form, part ${turn}.`,
        events: events.map(({ event }) => event),
        text: open ? null : reply,
        harness: "claude",
        labels: {},
      }),
    );
    this.invoked("agent", turn, written, JT_HARNESS.claude.harness_id);
    this.journal.at = startedAt;
    this.journal.emit("agentgraph", "turn-started", this.labels, {
      transcript: written.at(),
      turn,
      role: "assistant",
      started_at: stamp(startedAt),
      origin: turn === 1 ? "task" : "supervisor",
    });
    // A change recorded with history off: that it happened, and nowhere to read it.
    if (historyOff)
      this.journal.emit("agentgraph", "turn-activity", this.labels, {
        kind: "files_changed",
        name: null,
        detail: "",
      });
    for (const { after, event } of events) {
      this.journal.at = at(after);
      this.journal.emit(
        "agentgraph",
        "turn-activity",
        this.labels,
        fcRelayed(written.at(), event),
      );
    }
    if (!open) {
      this.journal.advance(1);
      for (const [kind, payload] of fcTurnEnd(
        turn,
        written.at(),
        startedAt,
        this.journal.at,
      ))
        this.journal.emit("agentgraph", kind, this.labels, payload);
    }
    return { written, startedAt, next: events.length };
  }
}

/** What the journal relays of one history event: where it is, and never its content. */
function fcRelayed(transcript, event) {
  return {
    transcript: { ...transcript, index: event.index },
    kind: event.kind,
    name: event.name,
    detail: "",
    ...(event.tool_call_id ? { tool_call_id: event.tool_call_id } : {}),
    index: event.index,
  };
}

const fcTurnEnd = (turn, transcript, startedAt, endedAt) => [
  ["turn-message", { transcript, turn, role: "assistant" }],
  [
    "turn-completed",
    {
      turn,
      role: "assistant",
      usage: FOCUS_USAGE,
      started_at: stamp(startedAt),
      finished_at: stamp(endedAt),
    },
  ],
];

const fcGit = (cwd, ...args) =>
  execFileSync(
    "git",
    [
      "-c",
      "user.name=Worker",
      "-c",
      "user.email=worker@example.invalid",
      ...args,
    ],
    { cwd, encoding: "utf8" },
  );

let fileChanges;

export function buildFileChangeRuns(root) {
  mkdirSync(root, { recursive: true });
  const workspace = join(root, "..");
  const store = join(workspace, "file-changes-history");
  const worktree = join(workspace, FC_WORKTREE);
  mkdirSync(join(worktree, "src"), { recursive: true });
  for (const name of FC_LIVE_FILES)
    writeFileSync(
      join(worktree, "src", name),
      `// The ${name} part of the form.\nexport const tone = "quiet";\n`,
    );
  fcGit(worktree, "init", "--quiet");
  fcGit(worktree, "add", "-A");
  fcGit(worktree, "commit", "--quiet", "-m", "The payment form");

  const { journal } = plannedRun(
    root,
    FC_RUN,
    [[FC_NODE, "Look after the payment form."]],
    now() - 10 * 60 * 1000,
  );
  // The run's own session, whose tool call stands beside a change in the run's list.
  const own = { run_id: FC_RUN, member: "check-in", session: "run-check-in" };
  journal
    .advance(2)
    .emit("agentgraph", "turn-started", own, {
      turn: 1,
      role: "assistant",
      instruction: "Look at the run.",
      started_at: stamp(journal.at),
    })
    .advance(1)
    .emit("agentgraph", "turn-activity", own, {
      kind: "tool_call",
      name: "Bash",
      detail: '{"command":"onepipeline status"}',
      tool_call_id: "run_1",
      index: 0,
    })
    .emit(
      "pipeline",
      "node-dispatched",
      { run_id: FC_RUN, node: FC_NODE, persona: "engineer" },
      { attempt: 1, persona: "engineer" },
    );
  const stream = "node-scope-1795000000031-4731";
  declareGraph(root, stream, ["worker"]);
  const worker = new ChangingWorker({
    store,
    dispatch: 1,
    start: journal.at + 1_000,
    run: FC_RUN,
    node: FC_NODE,
    stream,
  });
  worker.started();
  const first = worker.changingTurn(
    1,
    [
      [3, fcCall("only", FC_ONLY_CALL)],
      [
        9,
        fcChange({
          during: ["only"],
          patch: FC_PATCH,
          files: [
            fcFile("src/payment/card-field.ts", 3, 2),
            fcFile("art/card-front.png", null, null, { omitted: "binary" }),
            fcFile("data/statement.json", 9000, 0, {
              status: "added",
              omitted: "too_large",
            }),
            fcFile("docs/later.md", 4, 0, {
              status: "added",
              omitted: "session_limit",
            }),
          ],
        }),
      ],
      [12, fcResult("only")],
      [14, fcCall("several-1", FC_CALLS[0])],
      [15, fcCall("several-2", FC_CALLS[1])],
      [
        20,
        fcChange({
          during: ["several-1", "several-2"],
          patch: FC_TOTALS_PATCH,
          files: [fcFile("src/payment/totals.ts", 1, 0)],
        }),
      ],
      [22, fcResult("several-1")],
      [23, fcResult("several-2")],
      // Counted, and none of its lines kept.
      [26, fcChange({ files: [fcFile("src/payment/receipt.ts", 7, 1)] })],
      // Nothing could be recorded, met twice and said once.
      [28, fcChange({ unavailable: "too_slow" })],
      [30, fcChange({ unavailable: "too_slow" })],
    ],
    { reply: "The form is formatted." },
  );
  const lost = worker.changingTurn(
    2,
    [
      [3, fcCall("lost", "bun run lint --fix")],
      [
        6,
        fcChange({
          during: ["lost"],
          patch: FC_TOTALS_PATCH,
          files: [fcFile("src/payment/lost.ts", 1, 0)],
        }),
      ],
      [8, fcResult("lost")],
    ],
    { reply: "The form is linted." },
  );
  rmSync(lost.written.path);
  worker.journal.at = now() - 60_000;
  const live = worker.changingTurn(3, [[2, fcCall("live", FC_LIVE_COMMAND)]], {
    open: true,
    historyOff: true,
  });
  Journal.writeMerged(journal.path, [journal, worker.journal]);
  writeJson(join(workspace, FC_STATE), {
    journal: journal.path,
    history: live.written.path,
    historyId: live.written.historyId,
    historySession: live.written.session,
    transcript: live.written.at(),
    labels: worker.labels,
    stream,
    seq: worker.journal.lines.length,
    index: live.next,
    startedAt: live.startedAt,
    settling: { stream: journal.stream, seq: journal.lines.length },
  });
  const id = (turn, index) => `${turn.written.historyId}.${index}`;
  const older = writeRunBeforeReferences(root);
  fileChanges = {
    run: FC_RUN,
    node: FC_NODE,
    session: worker.session,
    worktree,
    diffLine: FC_DIFF_LINE,
    onlyCall: FC_ONLY_CALL,
    calls: FC_CALLS,
    liveCommand: FC_LIVE_COMMAND,
    liveFiles: FC_LIVE_FILES,
    changes: {
      oneCall: id(first, 1),
      severalCalls: id(first, 5),
      noContent: id(first, 8),
      lost: id(lost, 1),
      live: id(live, live.next),
    },
    older: { run: older.run, node: older.node, session: older.session },
  };
}

export function fileChangeFacts() {
  return fileChanges;
}

const fileChangesStateSchema = z.object({
  journal: z.string().min(1),
  history: z.string().min(1),
  historyId: z.string().min(1),
  historySession: z.string().min(1),
  transcript: z.record(z.string(), z.string()),
  labels: z.record(z.string(), z.string()),
  stream: z.string().min(1),
  seq: z.number().int().nonnegative(),
  index: z.number().int().nonnegative(),
  startedAt: z.number(),
  settling: z.object({
    stream: z.string().min(1),
    seq: z.number().int().nonnegative(),
  }),
});

/**
 * One step of the live turn: `edit` has the worker's shell command edit its worktree
 * and records what git says changed, as `oneharness` does while the call runs; `settle`
 * ends the turn and its node and removes the worktree.
 */
export function fileChangesStep(root, step) {
  const workspace = join(root, "..");
  const path = join(workspace, FC_STATE);
  const state = fileChangesStateSchema.parse(
    JSON.parse(readFileSync(path, "utf8")),
  );
  const at = Date.now();
  const record = (stream, seq, source, kind, labels, payload) =>
    JSON.stringify({
      v: 1,
      ts: stamp(at),
      stream,
      seq,
      source,
      kind,
      labels,
      payload,
      artifacts: [],
    });
  const relay = (kind, payload) => {
    state.seq += 1;
    return record(
      state.stream,
      state.seq - 1,
      "agentgraph",
      kind,
      state.labels,
      payload,
    );
  };
  const line = (entry) => `${JSON.stringify(entry)}\n`;
  const lines = (events, text) =>
    jtHistoryLines({
      session: state.historySession,
      historyId: state.historyId,
      started: state.startedAt,
      prompt: "",
      events,
      text,
      harness: "claude",
      labels: {},
    }).slice(1);
  if (step === "edit") {
    const worktree = join(workspace, FC_WORKTREE);
    execFileSync("bash", ["-c", FC_LIVE_COMMAND], { cwd: worktree });
    const counted = fcGit(worktree, "diff", "--numstat").trim().split("\n");
    const events = [
      fcChange({
        during: ["live"],
        patch: fcGit(worktree, "diff"),
        files: counted.map((row) => {
          const [added, removed, file] = row.split("\t");
          return fcFile(file, Number(added), Number(removed));
        }),
      }),
      fcResult("live"),
    ].map((event, place) => ({
      ...event,
      index: state.index + place,
      started_at: stamp(at - 500),
      finished_at: stamp(at),
    }));
    state.index += events.length;
    appendFileSync(state.history, lines(events, null).map(line).join(""));
    appendLines(
      state.journal,
      events.map((event) =>
        relay("turn-activity", fcRelayed(state.transcript, event)),
      ),
    );
  } else if (step === "settle") {
    appendFileSync(
      state.history,
      lines([], "The form's tone is set.").map(line).join(""),
    );
    appendLines(state.journal, [
      ...fcTurnEnd(3, state.transcript, state.startedAt, at).map(
        ([kind, payload]) => relay(kind, payload),
      ),
      record(
        state.settling.stream,
        state.settling.seq,
        "pipeline",
        "node-settled",
        { run_id: FC_RUN, node: FC_NODE },
        { status: "done", outcome: "merged" },
      ),
    ]);
    rmSync(join(workspace, FC_WORKTREE), { recursive: true });
  } else {
    throw new Error(`'${step}' is not a step of the file-changes corpus`);
  }
  writeJson(path, state);
}
