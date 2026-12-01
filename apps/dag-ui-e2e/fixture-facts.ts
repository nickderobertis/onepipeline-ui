import { readFileSync } from "node:fs";
import { join } from "node:path";
import { z } from "zod";
import { FIXTURE_FACTS_NAME } from "./fixtures/facts-file";
import { FIXTURE_WORKSPACE } from "./playwright.config";

/**
 * What the fixture wrote, read from the file it publishes beside its runs.
 *
 * `e2e/fixtures/runs.mjs` is the one source of these ids; naming them again
 * in a spec would be a second one that drifts the moment the fixture changes.
 */
const fixtureSchema = z.object({
  runs: z.object({
    live: z.string().min(1),
    history: z.string().min(1),
    outcomes: z.string().min(1),
    awaiting: z.string().min(1),
    legacy: z.string().min(1),
    sibling: z.string().min(1),
    unattributed: z.string().min(1),
    eventless: z.string().min(1),
    busy: z.string().min(1),
    named: z.string().min(1),
    /**
     * The three runs the supervising journeys act on: one the acting session
     * owns and something else drives, one another session owns, and one the
     * acting session owns that nothing drives.
     */
    supervised: z.string().min(1),
    elsewhere: z.string().min(1),
    adoptable: z.string().min(1),
  }),
  /**
   * The awaiting run's two held nodes and the producers whose releases they
   * await.
   */
  awaiting: z.object({
    held: z.string().min(1),
    draft: z.string().min(1),
    producer: z.string().min(1),
    second_producer: z.string().min(1),
  }),
  /** The session the served API acts as, which owns the supervised runs. */
  supervisor_session: z.string().min(1),
  /** The one human action the adoptable run holds. */
  adoptable_action: z.string().min(1),
  /**
   * The adoptable run's graph overrides: its two agent nodes, the override
   * entry pointing its worker at each config, and what a dispatch under each
   * config answers.
   */
  overrides: z.object({
    overridden_node: z.string().min(1),
    cleared_node: z.string().min(1),
    sets: z.record(z.string(), z.string().min(1)),
    answers: z.record(z.string(), z.string().min(1)),
  }),
  /** The qualified project ids the runs were launched against. */
  projects: z.object({
    observatory: z.string().min(1),
    archive: z.string().min(1),
    supervision: z.string().min(1),
  }),
  /**
   * The launching sessions the corpus's oneharness history records and the runs
   * they launched, by their keys in `runs.mjs`: the session ids their launch
   * records name, when each run was launched, the projects, and the words the
   * Claude Code session's first prompt and its item answer were.
   */
  launched: z.object({
    runs: z.record(z.string(), z.string().min(1)),
    started: z.record(z.string(), z.string().min(1)),
    sessions: z.object({
      s: z.string().min(1),
      t: z.string().min(1),
      u: z.string().min(1),
      v: z.string().min(1),
    }),
    projects: z.record(z.string(), z.string().min(1)),
    prompt: z.string().min(1),
    answer: z.string().min(1),
  }),
  foundation_pr: z.string().min(1),
  /**
   * What the recorded runs' pointer files name: the sessions per run — none for
   * a run with no file — the project's union, and the two sessions a journey
   * opens to their transcripts, by the history id each line carries.
   */
  agents: z.object({
    live: z.number().int().nonnegative(),
    sibling: z.number().int().nonnegative(),
    history: z.literal(0),
    observatory: z.number().int().positive(),
    worker: z.object({
      history_id: z.string().min(1),
      node: z.string().min(1),
      text: z.string().min(1),
    }),
    sibling_worker: z.object({
      history_id: z.string().min(1),
      node: z.string().min(1),
      text: z.string().min(1),
    }),
  }),
  /**
   * The run whose graphs declared members named by nothing built in: the words
   * its payload serves, in the order it serves them, and the nodes its node
   * graph's member ran under — so the journey over its lanes reads the run's own
   * vocabulary rather than naming one of its own.
   */
  named: z.object({
    roles: z.array(z.string().min(1)).min(2),
    nodes: z.array(z.string().min(1)).min(2),
  }),
  /** The one kind the store holds that this build has no category rule for. */
  unfiled_kind: z.string().min(1),
  /**
   * A host's own observer binding on the live run: the author it applies edits
   * under, the two surface kinds it raises — one blocking, one not — with what
   * each said, and the engine's own report of its applied edit. Words naming no
   * member, no persona and no built-in kind, so the journey over them proves the
   * app draws what it has never heard of.
   */
  sentinel: z.object({
    node: z.string().min(1),
    author: z.string().min(1),
    kind: z.string().min(1),
    message: z.string().min(1),
    blocking_kind: z.string().min(1),
    blocking_message: z.string().min(1),
    edit_applied_message: z.string().min(1),
  }),
  /**
   * The boundary the reading collapses a run of consecutive rows at, and the two
   * nodes the corpus is written around it: one records one short of it and one
   * records exactly it, each as a run of dispatched sessions and a run of journal
   * records.
   */
  collapse: z.object({
    threshold: z.number().int().min(2),
    narrow_node: z.string().min(1),
    wide_node: z.string().min(1),
    /** A node whose reading is a long list of uniform rows and nothing else. */
    dense_node: z.string().min(1),
    dense_records: z.number().int().min(20),
  }),
  /**
   * The two hold reasons no other run in this corpus carries: a node waiting on a
   * sibling's release, and a node held for a reason written by an engine newer
   * than the app reading it — which every hold looks like from a build one release
   * behind, and which must reach a reader as its own reason rather than as a hold
   * with nothing in it.
   */
  holds: z.object({
    adopting_node: z.string().min(1),
    awaits: z.string().min(1),
    unread_kind: z.string().min(1),
  }),
  /**
   * What the live run's scheduler recorded about the nodes it was not running:
   * the node it held behind other work and what was ahead of it each time that
   * changed, the node held for reasons that are not concurrency, and a node the
   * run said nothing at all about — which is the state a queued span must never
   * be invented for.
   */
  queue: z.object({
    behind_node: z.string().min(1),
    ahead: z.array(z.array(z.string().min(1)).min(1)).min(2),
    held_node: z.string().min(1),
    decision_reference: z.string().min(1),
    quiet_node: z.string().min(1),
  }),
  remote_open_pr: z.string().min(1),
  foundation_commit: z.string().min(1),
  /**
   * The release the foundation node's work went out in, and the sibling release
   * that node was held on before it could start — including the action a person
   * had to perform, which is the wait a reader has to be able to pick out.
   */
  release: z.object({
    version: z.string().min(1),
    target: z.string().min(1),
    identity: z.string().min(1),
    dep_identity: z.string().min(1),
    dep_version: z.string().min(1),
    human_action: z.string().min(1),
    human_actor: z.string().min(1),
    /** The human step the run named a person for but no action. */
    unspoken_target: z.string().min(1),
  }),
  sessions: z.object({
    worker: z.string().min(1),
    lint: z.string().min(1),
    foundation: z.string().min(1),
    judge: z.string().min(1),
    check_in: z.string().min(1),
    run_check_in: z.string().min(1),
    orchestrator: z.string().min(1),
    orphan: z.string().min(1),
  }),
  /** The two planner notes the live run carries, and the words it refused one with. */
  redirection: z.object({
    live_note: z.string().min(1),
    deferred_note: z.string().min(1),
    no_control_reason: z.string().min(1),
  }),
  artifacts: z.object({
    gate: z.string().min(1),
    missing: z.string().min(1),
    hook: z.string().min(1),
    check: z.string().min(1),
    report: z.string().min(1),
    unretained_report: z.string().min(1),
    /** By its history id: its bytes are in oneharness's store, not the run's. */
    harness_session: z.string().min(1),
    swept_harness_session: z.string().min(1),
    /** These two carry a separator, so no route can be asked for them. */
    unaskable_report: z.string().min(1),
    unaskable_harness_session: z.string().min(1),
  }),
  harness_session_text: z.string().min(1),
  /**
   * The history run's settled session whose report a panel of two judges decided
   * on: the node it ran at, its id, the id of the turn the decisions belong to, and
   * the decisions themselves in the panel's order.
   */
  judged: z.object({
    node: z.string().min(1),
    session: z.string().min(1),
    turn: z.string().min(1),
    decisions: z
      .array(
        z.object({
          judge: z.string().min(1),
          kind: z.string().min(1),
          decision: z.string().min(1),
          reason: z.string().min(1),
        }),
      )
      .length(2),
  }),
});

export type FixtureFacts = z.infer<typeof fixtureSchema>;

let cached: FixtureFacts | undefined;

/**
 * What a fixture server published about the runs it built in `workspace` — the
 * tier's own, or one a journey started over a workspace of its own.
 */
export function fixtureIn(workspace: string): FixtureFacts {
  return fixtureSchema.parse(
    JSON.parse(readFileSync(join(workspace, FIXTURE_FACTS_NAME), "utf8")),
  );
}

/** Everything the fixture published about the runs it is serving. */
export function fixture(): FixtureFacts {
  if (cached === undefined) {
    cached = fixtureIn(FIXTURE_WORKSPACE);
  }
  return cached;
}

/** Every run the fixture wrote, and nothing else. */
export function runs(): FixtureFacts["runs"] {
  return fixture().runs;
}
