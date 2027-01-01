import { readFileSync } from "node:fs";
import { join } from "node:path";

import { describe, expect, test } from "vitest";

import {
  DEFAULT_EVENT_CATEGORY,
  EVENT_CATEGORIES,
  EVENT_TYPES,
  type EventCategory,
  type EventType,
  eventCategory,
  eventCategoryLabel,
  eventType,
  eventTypeLabel,
  eventTypesNamed,
  isEventType,
  ROW_KINDS,
  rowKindWord,
  type TypedRow,
} from "./index.js";

/** A file of this repository, by its path from the root. */
const repoFile = (path: string): string =>
  readFileSync(join(import.meta.dirname, "../../..", path), "utf8");

/**
 * The wire vocabulary a run store holds, and what each kind is read as.
 *
 * A copy, because nothing a browser can read declares it; `apps/dag-ui/AGENTS.md`
 * has why, and which side each gate sits on. Two of them hold these keys:
 * `tests/contract.rs` fails when `onepipeline` or `oneagentgraph` declares a kind
 * they do not have, and the second test below fails when the served store writes
 * one.
 *
 * So a producer's new kind lands here because the crate's gate demands it — the
 * pattern `apps/dag-ui/AGENTS.md` sets for a vocabulary this app copies — and the
 * entry is this package's decision, not the producer's concept: the producer owns
 * the kind, this package the category it reads under.
 *
 * The *category* is not gated and cannot be — which of the eleven a kind reads
 * under is a decision rather than a fact about the producer — so a kind reaching
 * either gate is one nobody has decided yet, not a defect. An unrecognized kind
 * draws under an explicit default and always did.
 *
 * Kinds no current producer declares stay: a run store is append-only, and one
 * written by last year's engine is still one a reader opens.
 */
const CORPUS: Readonly<Record<string, EventCategory>> = {
  // `pipeline` — the orchestrator's own record of a run.
  "run-started": "lifecycle",
  "run-stopped": "lifecycle",
  "driver-adopted": "lifecycle",
  // llmlint: ignore-block[code_lands_in_the_domain_that_owns_it] the engine owns these event kinds; this package owns their display categories. `tests/contract.rs::the_browser_files_every_kind_those_libraries_declare` failed naming both when the pin moved to 0.69.0, requiring these corpus entries. Moving this category decision to the engine would put it outside the package that supplies the browser glyph vocabulary.
  "driver-taken-over": "lifecycle",
  "driver-superseded": "lifecycle",
  // llmlint: ignore-end[code_lands_in_the_domain_that_owns_it]
  // A driver's account of how it let go of the run: the other end of the
  // driving an adoption begins, and no node's work.
  // llmlint: ignore[code_lands_in_the_domain_that_owns_it] the producer owns the kind and this package owns the category it reads under; this corpus is where that decision is pinned, as the doc comment above `CORPUS` states. `tests/contract.rs::the_browser_files_every_kind_those_libraries_declare` named this kind when the engine pin moved to onepipeline 0.60.0, which declares it, and demands an entry here for it.
  "driver-exited": "lifecycle",
  "node-ready": "lifecycle",
  "node-dispatched": "lifecycle",
  "node-settled": "lifecycle",
  // A dispatch that ended before any work began, for the host's reason rather
  // than the node's, hands the node back to the queue: the run doing it again
  // rather than a step of the node's life.
  "node-requeued": "recovery",
  "boundary-retried": "recovery",
  // The engine's request that a settled node run again (`edits.rs`), which the
  // event list files under the Session group of the dispatch it opens.
  "retry-requested": "recovery",
  "edit-committed": "repository",
  "command-accepted": "planning",
  // A `kind: command` node's command starting and ending: the node's own unit of
  // work, opened, run and closed, the way a member's session is.
  // llmlint: ignore-block[code_lands_in_the_domain_that_owns_it] the engine owns these kinds and this package owns their category; `tests/contract.rs::the_browser_files_every_kind_those_libraries_declare` reconciles CORPUS against the linked `onepipeline::event::PIPELINE_KINDS`, and it failed naming exactly these two kinds when the pin moved to 0.106.3.
  "command-started": "session",
  "command-exited": "session",
  // llmlint: ignore-end[code_lands_in_the_domain_that_owns_it]
  // A node's guard starting, and the verdict it reached: a gate on the node.
  // llmlint: ignore-block[code_lands_in_the_domain_that_owns_it] `tests/contract.rs::the_browser_files_every_kind_those_libraries_declare` requires every kind the linked `onepipeline::event::PIPELINE_KINDS` declares to appear in CORPUS, and it failed naming exactly these two when the pin moved to 0.114.0; this file's per-kind suppressions above record the same for each earlier addition.
  "guard-started": "verification",
  "guard-evaluated": "verification",
  // llmlint: ignore-end[code_lands_in_the_domain_that_owns_it]
  // A reworked draft's worker started in a new conversation rather than the one its
  // earlier dispatch held: the opening of the node's session, as a member's start is.
  // llmlint: ignore[code_lands_in_the_domain_that_owns_it] the engine owns the kind and this package owns the category it reads under; `tests/contract.rs::the_browser_files_every_kind_those_libraries_declare` reconciles CORPUS against the linked `onepipeline::event::PIPELINE_KINDS`, and it failed naming exactly this kind when the pin moved to 0.124.0.
  "conversation-fresh": "session",
  "planner-surface-queued": "planning",
  // A surface a bus hook kept off the run's channel: the exchange with the
  // planner, like the queueing it stands in for.
  // llmlint: ignore[code_lands_in_the_domain_that_owns_it] the engine owns the kind and this package owns the category it reads under; `tests/contract.rs::the_browser_files_every_kind_those_libraries_declare` reconciles CORPUS against the linked `onepipeline::event::PIPELINE_KINDS` and refuses a declared kind with no entry here, so the row cannot live in the producer.
  "planner-surface-dropped": "planning",
  "planner-surfaced": "planning",
  "planner-replied": "planning",
  "decision-pending": "planning",
  "decision-cleared": "planning",
  "note-shown": "planning",
  "completion-requested": "lifecycle",
  "concurrent-acknowledged": "contention",
  // llmlint: ignore-block[code_lands_in_the_domain_that_owns_it] the producer owns the kind and this package owns the category it reads under; this corpus is where that decision is pinned, as the doc comment above `CORPUS` states. `tests/contract.rs::the_browser_files_every_kind_those_libraries_declare` named this kind when the engine pin moved to onepipeline 0.55.0, which declares it, and demands an entry here for it.
  "concurrent-deferred": "contention",
  // llmlint: ignore-end[code_lands_in_the_domain_that_owns_it]
  "quiet-worker": "contention",
  "node-held": "contention",
  "node-unheld": "contention",
  "criterion-checked": "verification",
  "cross-dag-satisfied": "lifecycle",
  "upstream-modified": "lifecycle",
  "round-started": "lifecycle",
  "round-finished": "lifecycle",
  "round-budget-exceeded": "failure",
  "body-not-drafted": "publication",
  // llmlint: ignore-block[code_lands_in_the_domain_that_owns_it] The engine owns these event kinds, while this package owns the browser's category decisions. `tests/contract.rs::the_browser_files_every_kind_those_libraries_declare` requires corpus entries for all four; the corpus pins their meanings and the exception table implements that presentation vocabulary, which no producer draws.
  "change-retitled": "publication",
  "title-unverified": "verification",
  "node-restack-started": "repository",
  "node-restacked": "repository",
  // llmlint: ignore-end[code_lands_in_the_domain_that_owns_it]
  // A host read of a draft's review comments, about the publication under review.
  // llmlint: ignore[code_lands_in_the_domain_that_owns_it] the engine owns this kind and this package owns its category; `tests/contract.rs::the_browser_files_every_kind_those_libraries_declare` reconciles CORPUS against the linked `onepipeline::event::PIPELINE_KINDS`, so the copy cannot drift, and it failed naming exactly this kind when the pin moved to 0.71.
  "review-comments-read": "publication",
  // A reply to a review comment posted on the draft, or a drafting that posted none.
  // llmlint: ignore-block[code_lands_in_the_domain_that_owns_it] the engine owns these kinds and this package owns their category; `tests/contract.rs::the_browser_files_every_kind_those_libraries_declare` reconciles CORPUS against the linked `onepipeline::event::PIPELINE_KINDS`, so the copy cannot drift, and it failed naming exactly these two kinds when the pin moved to 0.78.0.
  "review-reply-posted": "publication",
  "review-reply-not-drafted": "publication",
  // llmlint: ignore-end[code_lands_in_the_domain_that_owns_it]
  // A manager landing's lifecycle, a draft's change request landing, being
  // absorbed, closed or reopened, the store's closure of the issues a landing
  // closed, and the readjustment that follows a landing.
  // llmlint: ignore-block[code_lands_in_the_domain_that_owns_it] the engine owns these kinds and this package owns their category; `tests/contract.rs::the_browser_files_every_kind_those_libraries_declare` reconciles CORPUS against the linked `onepipeline::event::PIPELINE_KINDS`, so the copy cannot drift, and it failed naming exactly these kinds when the pin moved to 0.72.
  "landing-registered": "publication",
  "landing-drafting": "publication",
  "landing-started": "publication",
  "landing-finished": "publication",
  "landing-refused": "failure",
  "landing-died": "failure",
  "landing-closures": "publication",
  "node-landed": "publication",
  "node-absorbed": "publication",
  "stack-landed-out-of-order": "publication",
  "change-closed": "publication",
  "change-reopened": "publication",
  "node-readjusted": "repository",
  "node-checks-read": "verification",
  "readjust-read-failed": "failure",
  // llmlint: ignore-end[code_lands_in_the_domain_that_owns_it]
  // A run-end hook is the run's own boundary: it fires once the driver has let
  // go of the run, and what it reports is that the run ended one way or another.
  "run-hook-fired": "lifecycle",
  "run-hook-finished": "lifecycle",
  "run-hook-withheld": "lifecycle",
  // An operator moved one of the run's launch-recorded hooks onto a replacement,
  // because the one its launch named can no longer run: the run doing it
  // differently from here on, which is what a recovery is.
  // llmlint: ignore[code_lands_in_the_domain_that_owns_it] the engine owns this kind and this package owns its category; `tests/contract.rs::the_browser_files_every_kind_those_libraries_declare` reconciles CORPUS against the linked `onepipeline::event::PIPELINE_KINDS`, and it failed naming exactly this kind when the pin moved to 0.128.0.
  "hook-migrated": "recovery",
  // A plan-store request the board refused, rate-limited or never answered: a
  // read the run's store could not make, as `readjust-read-failed` is one.
  // llmlint: ignore[code_lands_in_the_domain_that_owns_it] the engine owns this kind and this package owns its category; `tests/contract.rs::the_browser_files_every_kind_those_libraries_declare` reconciles CORPUS against the linked `onepipeline::event::PIPELINE_KINDS`, and it failed naming exactly this kind when the pin moved to 0.129.2.
  "store-request-unanswered": "failure",
  // Which `SKILL.md` a dispatch's worker received: part of the node's dispatch.
  // llmlint: ignore[code_lands_in_the_domain_that_owns_it] the engine owns this kind and this package owns its category; `tests/contract.rs::the_browser_files_every_kind_those_libraries_declare` reconciles CORPUS against the linked `onepipeline::event::PIPELINE_KINDS`, and it failed naming exactly this kind when the pin moved to 0.134.0.
  "skills-linked": "lifecycle",
  // A question, proposal, reply or draft a sealed process sent, held by its
  // domain's export check until a cleared person acts: a wait, as `node-held` is.
  // llmlint: ignore[code_lands_in_the_domain_that_owns_it] the engine owns this kind and this package owns its category; `tests/contract.rs::the_browser_files_every_kind_those_libraries_declare` reconciles CORPUS against the linked `onepipeline::event::PIPELINE_KINDS`, and it failed naming exactly this kind when the pin moved to 0.141.5.
  "send-held": "contention",
  // The run's home marked `done` through the store at its success close-out:
  // the run's own ending reaching its plan, like a run-end hook, and no node's work.
  // llmlint: ignore[code_lands_in_the_domain_that_owns_it] the engine owns this kind and this package owns its category; `tests/contract.rs::the_browser_files_every_kind_those_libraries_declare` reconciles CORPUS against the linked `onepipeline::event::PIPELINE_KINDS`, so the copy cannot drift, and it failed naming exactly this kind when the pin moved to 0.80.1.
  "home-status": "lifecycle",
  // The driver's own sweep over the harness identity pool — housekeeping of the
  // run's driving, like an adoption, and no node's work.
  "pool-maintenance": "lifecycle",
  // A host shutdown putting the run down mid-flight: one record per live
  // dispatch it acted on, and one for the run once its teardown and pushes are
  // done — the run's driving ending, like a stop, and no node's work.
  "dispatch-stopped": "lifecycle",
  "host-shutdown": "lifecycle",
  // What the engine did to branches rather than to a node: the earlier attempts a
  // landed lineage superseded, and the finished branches a sweep retired.
  // llmlint: ignore-block[code_lands_in_the_domain_that_owns_it] the producer owns the kinds and this package owns the category they read under; this corpus is where that decision is pinned, as the doc comment above `CORPUS` states. `tests/contract.rs::the_browser_files_every_kind_those_libraries_declare` named exactly these two kinds when the engine pin moved to the release that declares them, and demands an entry here for each.
  "branches-superseded": "repository",
  "branches-retired": "repository",
  // llmlint: ignore-end[code_lands_in_the_domain_that_owns_it]
  // `agentgraph` — the members and turns under each node.
  "graph-started": "lifecycle",
  "graph-settled": "lifecycle",
  "member-started": "session",
  "member-settled": "session",
  "member-died": "failure",
  "member-heartbeat": "session",
  "pre-turn-context": "session",
  "turn-started": "session",
  "turn-message": "session",
  "turn-completed": "session",
  "turn-activity": "session",
  "judge-decided": "verification",
  // A judge-only run's verdict on its member's bar: a judge ruling on the work,
  // as one judge of a panel deciding on a turn is.
  // llmlint: ignore[code_lands_in_the_domain_that_owns_it] `oneagentgraph` owns this kind and this package owns its category; `tests/contract.rs::the_browser_files_every_kind_those_libraries_declare` matches `oneagentgraph::event::EventKind` with no wildcard, and it failed to compile naming exactly this kind when the engine pin moved to 0.128.0, which links `oneagentgraph` 0.18.0.
  "judge-verdict": "verification",
  "turn-interrupted": "recovery",
  // A manager's note offered to a running conversation, and one taken back
  // before any turn read it: the planner and the run talking.
  // llmlint: ignore-block[code_lands_in_the_domain_that_owns_it] `oneagentgraph` owns these kinds and this package owns their category; `tests/contract.rs::the_browser_files_every_kind_those_libraries_declare` matches `oneagentgraph::event::EventKind` with no wildcard, and it failed naming exactly these two kinds when the engine pin moved to 0.80.1, which links `oneagentgraph` 0.6.0.
  "note-admitted": "planning",
  "note-withdrawn": "planning",
  // llmlint: ignore-end[code_lands_in_the_domain_that_owns_it]
  "fallback-advanced": "recovery",
  "cron-fired": "recovery",
  "cron-reset": "recovery",
  "oneharness-session": "session",
  // How a continuing run's member starts its agent side — the earlier conversation
  // continued, compacted first, or a fresh one: the opening of a member's session.
  // llmlint: ignore[code_lands_in_the_domain_that_owns_it] `oneagentgraph` owns this kind and this package owns its category; `tests/contract.rs::the_browser_files_every_kind_those_libraries_declare` matches `oneagentgraph::event::EventKind` with no wildcard, and it failed to compile naming exactly this kind when the engine pin moved to 0.124.0, which links `oneagentgraph` 0.14.0.
  "conversation-continued": "session",
  // One side of a held member's conversation compacted, or could not be: a fact
  // about the member's session, between two of its turns.
  // llmlint: ignore[code_lands_in_the_domain_that_owns_it] `oneagentgraph` owns this kind and this package owns its category; `tests/contract.rs::the_browser_files_every_kind_those_libraries_declare` matches `oneagentgraph::event::EventKind` with no wildcard, and it failed to compile naming exactly this kind when the engine pin moved to 0.128.0, which links `oneagentgraph` 0.18.0.
  "conversation-compacted": "session",
  // `vcs` — the workspace, the branch, and the change.
  "session-opened": "session",
  "session-closed": "session",
  fetch: "repository",
  push: "repository",
  published: "publication",
  "gate-started": "verification",
  "gate-verdict": "verification",
  "lock-wait": "contention",
  "lock-acquired": "contention",
  "merge-queued": "publication",
  "merge-completed": "publication",
  "change-opened": "publication",
  // A publication that found its change request open and resumed it at its checks.
  // llmlint: ignore[code_lands_in_the_domain_that_owns_it] `onevcs` owns this kind and this package owns the category it reads under.
  "publication-resumed": "publication",
  "change-check": "verification",
  // llmlint: ignore-block[code_lands_in_the_domain_that_owns_it] This package owns category decisions; tests/contract.rs::the_browser_files_every_kind_those_libraries_declare holds the kinds to their producers.
  "check-failed": "failure",
  "checks-unfollowed": "verification",
  // llmlint: ignore-end[code_lands_in_the_domain_that_owns_it]
  "change-merged": "publication",
  "sync-conflict": "failure",
  // The releases, across the two producers that record them: `onevcs` probes,
  // acknowledges and observes, `onepipeline` holds a node, sees the release arrive
  // and adopts the versions. The wait is the one filed apart from the rest, because
  // what a reader scans a stalled run for is the wait rather than what it is for.
  "release-probed": "publication",
  "release-acknowledged": "publication",
  "release-observed": "publication",
  "release-wait": "contention",
  "release-arrived": "publication",
  "release-adopted": "publication",
  // Records written before any producer stamped a `source` on them.
  "setup-finished": "lifecycle",
  "step-started": "lifecycle",
  "step-settled": "lifecycle",
  "pr-checks-observed": "verification",
  "node-added": "lifecycle",
  "node-started": "lifecycle",
  "branch-discovered": "repository",
  "merge-gate-coverage": "verification",
  "edge-added": "lifecycle",
  "node-failed": "failure",
  "verification-started": "verification",
  "verification-finished": "verification",
  "pr-drafting-started": "publication",
  "pr-drafting-finished": "publication",
  "publication-finished": "publication",
  "pr-drafting-fallback": "recovery",
  "pr-created": "publication",
  "publication-failed": "failure",
  "pr-merged": "publication",
  "cleanup-deferred": "lifecycle",
  // Dispatch scratch removed or kept at an ending: housekeeping, like the
  // deferred cleanup above.
  // llmlint: ignore-block[code_lands_in_the_domain_that_owns_it] the engine owns these event kinds; this package owns their display categories. `tests/contract.rs::the_browser_files_every_kind_those_libraries_declare` failed naming both when the pin moved to 0.74.1, requiring these corpus entries.
  "scratch-removed": "lifecycle",
  "scratch-retained": "lifecycle",
  // llmlint: ignore-end[code_lands_in_the_domain_that_owns_it]
  "human-waiting": "human",
  "conflict-resolution-started": "recovery",
  "conflict-resolution-finished": "recovery",
  "human-attested": "human",
  "edit-rejected": "failure",
};

/**
 * A kind no rule and no exception names — invented here, and deliberately not one
 * the corpus holds, because the whole point is what happens to a word this build has
 * never seen. Its shape is a plausible one: a producer that grew a throttle would
 * spell it about like this.
 */
const FUTURE_KIND = "capacity-throttled";

/**
 * Every kind the run store the browser journeys are served holds, and the one it
 * writes on purpose for the app not to recognise.
 *
 * Read out of the fixture as text rather than by importing it: that module writes a
 * run directory when it is evaluated, and building one per run of this suite to read
 * a couple of dozen strings is not what a unit test is for. It is the same reading
 * `src/test/dag-ui-doc.test.ts` takes of the gallery's surface list.
 */
function servedStore(): { kinds: readonly string[]; unknown: string } {
  const source = repoFile("apps/dag-ui-e2e/fixtures/runs.mjs");
  // A kind is written either as the literal it is or as a constant that module
  // declares, and both reach the store, so both are read here.
  const declared = new Map(
    [...source.matchAll(/^export const ([A-Z_]+) = "([a-z0-9-]+)";$/gm)].map(
      ([, name, value]) => [name, value],
    ),
  );
  const emitted = [
    ...source.matchAll(/\bemit\(\s*"[a-z]+",\s*(?:"([a-z0-9-]+)"|([A-Z_]+))/gs),
  ].map(([, literal, named]) => literal ?? declared.get(named ?? ""));
  const unknown = declared.get("UNFILED_KIND");
  // Every reading here is of a call or a declaration shape, so a fixture rewritten
  // in another shape would otherwise gate nothing at all.
  expect(emitted.length).toBeGreaterThan(0);
  expect(emitted).not.toContain(undefined);
  expect(unknown).toBeDefined();
  return {
    kinds: [...new Set(emitted.filter((kind) => kind !== undefined))],
    unknown: unknown ?? "",
  };
}

/**
 * The word each category reads as where there is no room to draw its glyph.
 *
 * Written out rather than derived from the function under test, for the reason the
 * glyph expectations in `dag-ui.spec.ts` are: an expectation computed the way the
 * implementation computes it agrees with any rule at all, including one that stopped
 * capitalizing or started abbreviating. Keyed by the closed vocabulary, so a category
 * added to the scheme fails to compile until it has been given a word here too.
 */
const EXPECTED_CATEGORY_WORD: Readonly<Record<EventCategory, string>> = {
  recovery: "Recovery",
  failure: "Failure",
  human: "Human",
  planning: "Planning",
  contention: "Contention",
  verification: "Verification",
  publication: "Publication",
  repository: "Repository",
  session: "Session",
  lifecycle: "Lifecycle",
  activity: "Activity",
};

describe("the category one journal record is read under", () => {
  test("files every kind the run store holds", () => {
    expect(
      Object.fromEntries(
        Object.keys(CORPUS).map((kind) => [kind, eventCategory(kind)]),
      ),
    ).toEqual(CORPUS);
  });

  test("files every kind the served store writes bar the unknown one", () => {
    // What the two producers that declare nothing a reader can reach are gated
    // against: a record reaching the app for real with no category decided for it.
    // The one exception is named rather than counted, so a producer shipping a kind
    // cannot be absorbed by the fixture's own unrecognized record going missing.
    const store = servedStore();
    expect(store.kinds.filter((kind) => !(kind in CORPUS))).toEqual([
      store.unknown,
    ]);
  });

  test("names every category for the readings that cannot draw it", () => {
    // A marker's hover reading says which category the glyph beside it came from,
    // which is the one thing the plot itself says only as a picture.
    expect(
      Object.fromEntries(
        EVENT_CATEGORIES.map((category) => [
          category,
          eventCategoryLabel(category),
        ]),
      ),
    ).toEqual(EXPECTED_CATEGORY_WORD);
    // Told apart in words as well as in drawings: two categories that read the same
    // are one category to a reader the glyph told nothing.
    expect(new Set(Object.values(EXPECTED_CATEGORY_WORD)).size).toBe(
      EVENT_CATEGORIES.length,
    );
  });

  test("reads a kind no rule and no exception names as the default", () => {
    // Every producer is released on its own schedule, so an unrecognized kind is
    // the expected case rather than a defect: it is filed as one category of its
    // own rather than as whichever neighbour its words happened to brush. What
    // that category is *drawn* as is the app's, and is held in its own suite.
    expect(eventCategory(FUTURE_KIND)).toBe(DEFAULT_EVENT_CATEGORY);
    expect(EVENT_CATEGORIES).toContain(DEFAULT_EVENT_CATEGORY);
  });
});

describe("event types", () => {
  test("every type has a label, and a row of each is filed under it", () => {
    const rows: readonly [TypedRow, EventType][] = [
      [{ kind: "planner-surface-queued" }, "surface"],
      [{ kind: "check-failed", surface: true }, "surface"],
      [{ kind: "planner-replied" }, "reply"],
      [{ kind: "planner-replied", surface: true }, "surface"],
      [{ kind: "edit-committed" }, "edit"],
      [{ kind: "edit-committed", note: true }, "note"],
      [{ kind: "edit-rejected" }, "edit"],
      [{ kind: "note-shown" }, "note"],
      [{ kind: "human-attested" }, "human"],
      [{ kind: "human-wait", span: true }, "human"],
      [{ kind: "command-started" }, "command"],
      [{ kind: "node-requeued" }, "recovery"],
      [{ kind: "check-failed" }, "failure"],
      [{ kind: "decision-pending" }, "planning"],
      [{ kind: "node-held" }, "contention"],
      [{ kind: "queued", span: true }, "contention"],
      [{ kind: "gate-run" }, "verification"],
      [{ kind: "pr-created" }, "publication"],
      [{ kind: "session-opened" }, "session-record"],
      [{ kind: "dispatch", span: true }, "session-record"],
      [{ kind: "turn-activity", activity: "tool_call" }, "tool"],
      [{ kind: "turn-activity", activity: "tool_result" }, "tool"],
      [{ kind: "turn-activity", activity: "message" }, "message"],
      [{ kind: "turn-message" }, "message"],
      [{ kind: "turn-activity", activity: "reasoning" }, "reasoning"],
      [{ kind: "turn-activity", activity: "files_changed" }, "file-change"],
      [{ kind: "push" }, "repository"],
      [{ kind: "node-settled" }, "lifecycle"],
      [{ kind: "worktree-pruned" }, "activity"],
    ];
    for (const [row, type] of rows) expect(eventType(row)).toBe(type);
    expect(new Set(rows.map(([, type]) => type))).toEqual(new Set(EVENT_TYPES));
    for (const type of EVENT_TYPES) {
      expect(eventTypeLabel(type)).toMatch(/^[A-Z]/u);
      expect(isEventType(type)).toBe(true);
    }
    expect(new Set(EVENT_TYPES.map(eventTypeLabel)).size).toBe(
      EVENT_TYPES.length,
    );
    expect(isEventType("detailed")).toBe(false);
  });

  test("the row kinds are filtered under their own names, never under Session lifecycle", () => {
    expect(ROW_KINDS.map(eventTypeLabel)).toEqual([
      "Tool call",
      "Message",
      "Reasoning",
      "File changes",
      "Session",
    ]);
    expect(ROW_KINDS.map(rowKindWord)).toEqual([
      "Tool",
      "Message",
      "Reasoning",
      "Change",
      "Session",
    ]);
    // `session` is no type of its own any more: every record it filed is one of
    // four, so an address that hid it hides those four, and no file change.
    expect(isEventType("session")).toBe(false);
    expect(eventTypesNamed(["session", "surface", "detailed"])).toEqual([
      "tool",
      "message",
      "reasoning",
      "session-record",
      "surface",
    ]);
    expect(eventTypesNamed(["reasoning"])).toEqual(["reasoning"]);
  });

  test("a span kind nothing names reads as the run's lifecycle, never as nothing", () => {
    expect(eventType({ kind: "something-new", span: true })).toBe("lifecycle");
  });
});
