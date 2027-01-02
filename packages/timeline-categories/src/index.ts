/**
 * The category vocabulary a journal record is read under, and the rules that file
 * one.
 *
 * A package rather than a module of the app because two projects hold it: the app
 * draws a glyph per category, and `dag-ui-e2e`'s journeys count the scheme — "one
 * record of every category is drawn" is counted against `EVENT_CATEGORIES`, and a
 * journey carrying its own copy of that list passes while the app grows a category
 * nobody draws. The drawing stays in the app: there is no React, no icon set and
 * no DOM here.
 */

/**
 * What one journal record *is*, in few enough categories to be scanned rather than
 * read.
 *
 * A node's timeline draws one marker per journal record, and with a single glyph on
 * all of them the plot answers only "something happened here" — the reader has to
 * open each one to find the one that matters, which is the opposite of what a
 * timeline is for. A category is the coarse answer a glyph can carry.
 *
 * The vocabulary is derived from the kinds the run store actually holds — four
 * separately versioned producers, currently 70-odd kinds between them — and
 * deliberately smaller than they are: `pr-created`, `change-opened` and
 * `publication-finished` are three producers' spellings of one act, and a scheme
 * that drew them differently would be three glyphs the reader has to learn for one
 * thing. Several of these words are the ones the lane legend and the transcript's
 * eyebrow already use, so this is the same vocabulary applied to records rather
 * than a second one beside it.
 */
export const EVENT_CATEGORIES = [
  "recovery",
  "failure",
  "human",
  "planning",
  "contention",
  "verification",
  "publication",
  "repository",
  "session",
  "lifecycle",
  "activity",
] as const;

/**
 * One category, as a type.
 *
 * Derived from the list rather than declared beside it: the list is what a
 * consumer counts and what the app's glyph table is keyed by, so a category added
 * to it is one the app fails to compile until it has a glyph of its own, and there
 * is one place to add it.
 */
export type EventCategory = (typeof EVENT_CATEGORIES)[number];

/**
 * The category a kind no rule and no exception names is read as.
 *
 * Every producer here is released on its own schedule, so an unrecognized kind is
 * the *expected* case rather than a defect: this is the honest answer to "a record
 * happened and this build does not know what it was", and it has a glyph of its own
 * so it never borrows a neighbour's meaning or draws as nothing at all.
 */
export const DEFAULT_EVENT_CATEGORY: EventCategory = "activity";

/**
 * The category as a word, for the readings that have no room to draw its glyph.
 *
 * Capitalized off the vocabulary rather than tabled beside it: every category is one
 * lower-case word already chosen to be the word a reader would use, so a second table
 * would be the same eleven words with somewhere new to drift from.
 */
export function eventCategoryLabel(category: EventCategory): string {
  return category.charAt(0).toUpperCase() + category.slice(1);
}

/**
 * Which words of a wire kind decide its category, most specific reading first.
 *
 * Rules over the string rather than a lookup of every kind, because the four
 * producers are versioned separately from this app: a table of 70-odd entries would
 * need a new line the first time any of them shipped a kind, and would be stale
 * until someone noticed. The words are matched whole against the kind's own
 * hyphen-separated parts, so `merge` cannot be found inside some unrelated kind that
 * merely spells it.
 *
 * The order is the rule, not an accident of authorship: a record's **outcome** is
 * read before its **subject**, because the outcome is what a reader scans a timeline
 * for. That is what puts `publication-failed` with the failures rather than with the
 * publications, `conflict-resolution-started` with the recoveries rather than with
 * the failures its `conflict` names, and `merge-gate-coverage` with the verifications
 * rather than with the merges.
 */
const CATEGORY_RULES: readonly (readonly [EventCategory, readonly string[]])[] =
  [
    // Course corrections: the run noticing something and doing it differently. `cron`
    // is here because a scheduled fire is how a stalled member is nudged, which is the
    // same act as advancing a fallback rather than a lifecycle step of its own.
    // `requeued` is a dispatch handed back to the queue before any work began:
    // the run doing it again, which is the same act as a retry.
    [
      "recovery",
      [
        "retry",
        "retried",
        // llmlint: ignore[contracts_have_one_source_or_a_drift_gate] the producer declares this kind and a drift gate reconciles this table to that declaration: `tests/contract.rs::the_browser_files_every_kind_those_libraries_declare` reads `onepipeline::event::PIPELINE_KINDS` and matches `oneagentgraph::event::EventKind` with no wildcard, and fails naming every kind those libraries declare that this package files no category for. Removing this word's entry from the corpus makes that test fail naming `node-requeued` exactly; the entry exists because the gate demanded it, so this is the reconciled copy rather than a second source.
        // llmlint: ignore[code_lands_in_the_domain_that_owns_it] the producer owns the kind and this package owns the category, which are different facts. `src/index.test.ts` says so where it declares the gate: the category "is not gated and cannot be — which of the eleven a kind reads under is a decision rather than a fact about the producer". Keeping that decision with the producer would put it where nothing draws it, and this shared table is the domain that owns it — the app draws a glyph per category and `dag-ui-e2e` counts the scheme against the same list.
        // llmlint: ignore[changed_behavior_has_e2e] the category decision is pinned by the corpus rather than a journey, uniformly for every kind this table files. `apps/dag-ui-e2e/AGENTS.md` records that split: a journey counts the scheme against `EVENT_CATEGORIES` and must not restate the vocabulary, because "a journey holding its own copy of `EVENT_CATEGORIES` passes while the app grows a category nobody draws". A per-kind journey would be exactly that copy. What the browser tier proves is the drawing, which adding this word does not change.
        "requeued",
        "fallback",
        "resolution",
        "interrupted",
        "cron",
      ],
    ],
    // `refused` is an attempted act the host turned down — a manager landing's
    // forwarded verb ending non-zero — which a reader scans for as a failure.
    [
      "failure",
      ["failed", "died", "rejected", "refused", "exceeded", "conflict"],
    ],
    ["human", ["human"]],
    // `note` is a manager's note reaching a running conversation — the planner and
    // the run talking, whichever party of the conversation it reached.
    ["planning", ["planner", "decision", "note"]],
    // `lock-wait` alone is most of the records this store holds, so what a reader sees
    // most is this category — kept apart from the sessions for exactly that reason.
    // `wait` is the word itself rather than any one producer's kind: a node held on
    // a lock and a node held on a dependency's release are the same thing to a
    // reader scanning for why nothing is moving. It sits before the publications so
    // `release-wait` reads as the wait it is rather than as the release it is for.
    // `held` and `unheld` are the engine's own account of why a node it has not
    // settled is not running — one reason per entry — which is the same question a
    // reader scanning for contention came with, so they read here rather than as a
    // lifecycle step of the node they are about. `send-held` is a sealed process's
    // message held by its domain's export check, waiting on a person the same way.
    ["contention", ["lock", "concurrent", "quiet", "wait", "held", "unheld"]],
    // `check` and `checks` are both here because the producers spell the same act
    // both ways — `onevcs` writes one `change-check` per check it observed, the
    // older unattributed records a single `pr-checks-observed` — and a word is
    // matched whole, so one spelling does not reach the other.
    // `judge` is a judge ruling on the work — one judge of a stacked panel deciding on
    // one turn is a verification of that turn, the same act as a gate's verdict.
    // `guard` is a node's guard asking whether the node is needed at all, before any
    // of its work starts: a gate on the node, and its verdict is the gate's.
    [
      "verification",
      ["verification", "gate", "check", "checks", "coverage", "judge", "guard"],
    ],
    // `release` joins this line rather than opening a twelfth category: publishing a
    // crate and merging the change that will be in it are one act to a reader
    // scanning a run, and a glyph they had to learn to tell apart would be the
    // legend this scheme exists not to be. The wait is the exception above, because
    // a wait is what a reader scans for.
    [
      "publication",
      [
        "pr",
        "publication",
        "published",
        "release",
        "merge",
        "merged",
        "change",
        "drafting",
        // A manager landing, and a draft found landed on its root, are the
        // publication reaching its base: the same act as a merge.
        "landing",
        "landed",
      ],
    ],
    // `branches` because a word is matched whole: the engine's records of the branches
    // a landed lineage superseded and of the finished ones a sweep retired are about
    // branches as surely as a discovered one is.
    // llmlint: ignore[code_lands_in_the_domain_that_owns_it] the producer owns the kinds and this package owns the category, which are different facts. `src/index.test.ts` says so where it declares the gate: the category "is not gated and cannot be — which of the eleven a kind reads under is a decision rather than a fact about the producer". These rules are where that decision is made, and `branches` is a word of the rule rather than a kind: it files both of the kinds `tests/contract.rs::the_browser_files_every_kind_those_libraries_declare` named when the engine pin moved to the release that declares them.
    ["repository", ["edit", "fetch", "push", "branch", "branches", "commit"]],
    // Both an agent's conversation and a workspace session: each is a unit of work
    // that was opened, ran, and closed, and the reader meets them the same way.
    ["session", ["turn", "member", "session", "heartbeat", "conversation"]],
    // `cross` and `upstream` are the cross-DAG edges: a dependency on another run
    // resolving, or that run moving on afterwards. Both are facts about the shape
    // of the graph rather than about work, which is what the rest of this line is.
    [
      "lifecycle",
      [
        "run",
        "graph",
        "node",
        "round",
        "step",
        "edge",
        "setup",
        "cleanup",
        "driver",
        "cross",
        "upstream",
      ],
    ],
  ];

/**
 * The kinds the rules above would misfile, and nothing else.
 *
 * Each of these is a pipeline record whose words no rule names — they would land in
 * the default category, which is the right answer for a kind this build has never
 * seen and the wrong one for a kind it has. Adding their words to a rule instead
 * would be a rule that generalises to nothing.
 */
const CATEGORY_EXCEPTIONS: Readonly<Record<string, EventCategory>> = {
  // A change request's title changed; the record concerns its publication.
  // llmlint: ignore-block[code_lands_in_the_domain_that_owns_it] The engine owns these event kinds, while this package owns the browser's category decisions. `tests/contract.rs::the_browser_files_every_kind_those_libraries_declare` requires corpus entries for all four; the corpus pins their meanings and the exception table implements that presentation vocabulary, which no producer draws.
  "change-retitled": "publication",
  // The requested title could not be verified on the remote change request.
  "title-unverified": "verification",
  // Restacking moves a dependent branch onto its reworked ancestor's head.
  "node-restack-started": "repository",
  "node-restacked": "repository",
  // llmlint: ignore-end[code_lands_in_the_domain_that_owns_it]
  // A host read of a draft change request's review comments: a fact about the
  // publication under review, like its retitling, and none of its words names a rule.
  // llmlint: ignore[code_lands_in_the_domain_that_owns_it] the engine owns this kind and this package owns its category; `tests/contract.rs::the_browser_files_every_kind_those_libraries_declare` reconciles CORPUS against the linked `onepipeline::event::PIPELINE_KINDS`, so the copy cannot drift, and it failed naming exactly this kind when the pin moved to 0.71.
  "review-comments-read": "publication",
  // A reply posted to one review comment, or a drafting of a rework's replies
  // that posted nothing: the publication under review answered, or still owed an
  // answer, like a body that could not be drafted. No word of either names a rule.
  // llmlint: ignore-block[code_lands_in_the_domain_that_owns_it] the engine owns these kinds and this package owns their category; `tests/contract.rs::the_browser_files_every_kind_those_libraries_declare` reconciles CORPUS against the linked `onepipeline::event::PIPELINE_KINDS`, so the copy cannot drift.
  "review-reply-posted": "publication",
  "review-reply-not-drafted": "publication",
  // llmlint: ignore-end[code_lands_in_the_domain_that_owns_it]
  // A draft merged into another node's branch lands with that node: it is the
  // publication reaching a base, like a merge, though no word of it says so.
  // A draft brought onto its placement after a neighbour landed is a branch
  // moved, the same act as a restack.
  // llmlint: ignore-block[code_lands_in_the_domain_that_owns_it] the engine owns these kinds and this package owns their category; `tests/contract.rs::the_browser_files_every_kind_those_libraries_declare` reconciles CORPUS against the linked `onepipeline::event::PIPELINE_KINDS`, so the copy cannot drift, and it failed naming exactly these kinds when the pin moved to 0.72.
  "node-absorbed": "publication",
  "node-readjusted": "repository",
  // llmlint: ignore-end[code_lands_in_the_domain_that_owns_it]
  // An operator moved one of the run's launch-recorded hooks onto a replacement,
  // because the one its launch named can no longer run: the run doing it
  // differently from here on, which is what a recovery is. Neither word names a
  // rule, and `run-hook-fired` is filed by its `run`, not by its `hook`.
  // llmlint: ignore[code_lands_in_the_domain_that_owns_it] the engine owns this kind and this package owns its category; `tests/contract.rs::the_browser_files_every_kind_those_libraries_declare` reconciles the corpus this table is held to against the linked `onepipeline::event::PIPELINE_KINDS`, and it failed naming exactly this kind when the pin moved to 0.128.0.
  "hook-migrated": "recovery",
  // A plan-store request the board refused, rate-limited or never answered: a
  // read the run's store could not make, as `readjust-read-failed` is one. None
  // of its words names an outcome the failure rule reads.
  // llmlint: ignore[code_lands_in_the_domain_that_owns_it] the engine owns this kind and this package owns its category; `tests/contract.rs::the_browser_files_every_kind_those_libraries_declare` reconciles the corpus this table is held to against the linked `onepipeline::event::PIPELINE_KINDS`, and it failed naming exactly this kind when the pin moved to 0.129.2.
  "store-request-unanswered": "failure",
  // Which `SKILL.md` a dispatch's worker received for each skill its node requires,
  // journalled as the dispatch starts: part of the node's dispatch, as
  // `node-dispatched` is. Neither `skills` nor `linked` names a rule.
  // llmlint: ignore[code_lands_in_the_domain_that_owns_it] the engine owns this kind and this package owns its category; `tests/contract.rs::the_browser_files_every_kind_those_libraries_declare` reconciles the corpus this table is held to against the linked `onepipeline::event::PIPELINE_KINDS`, and it failed naming exactly this kind when the pin moved to 0.134.0.
  "skills-linked": "lifecycle",
  // Asking a run to complete is a boundary of the run, not a plan being edited.
  "completion-requested": "lifecycle",
  // A command the run accepted that committed nothing a reader folds — a finding
  // raised to the planner's surface, or a completion requested — is the planner
  // and the run talking, which is what the rest of that line is. Neither of its
  // words names a rule, and `edit-committed`, the other half of the same split,
  // is filed under the edit it made rather than under the exchange.
  "command-accepted": "planning",
  // A `kind: command` node's command started, and how it ended: the node's own
  // unit of work opened, run and closed, which is what a session is to a reader.
  // `command` is not a rule word because `command-accepted` above is the planner
  // and the run talking, and `started` and `exited` name no rule.
  // llmlint: ignore-block[code_lands_in_the_domain_that_owns_it] the engine owns these kinds and this package owns their category; `tests/contract.rs::the_browser_files_every_kind_those_libraries_declare` reconciles CORPUS against the linked `onepipeline::event::PIPELINE_KINDS`, so the copy cannot drift, and it failed naming exactly these two kinds when the pin moved to 0.106.3.
  // llmlint: ignore-block[changed_behavior_has_e2e] the category decision is pinned by the corpus rather than a journey, uniformly for every kind this table files. `apps/dag-ui-e2e/AGENTS.md` records that split: a journey counts the scheme against `EVENT_CATEGORIES` and must not restate the vocabulary. What the browser tier proves is the drawing, which filing these two kinds does not change.
  "command-started": "session",
  "command-exited": "session",
  // llmlint: ignore-end[changed_behavior_has_e2e]
  // llmlint: ignore-end[code_lands_in_the_domain_that_owns_it]
  // The PR body could not be drafted, which is a fact about the publication.
  "body-not-drafted": "publication",
  // One acceptance criterion ruled on. `checked` is not `check`, and a word is
  // matched whole — and adding it to the verification rule would be adding a
  // word that names this kind and no other, which is what this table is for.
  "criterion-checked": "verification",
  // The driver's sweep over the harness identity pool: housekeeping of the run's
  // driving, like an adoption, and no node's work. Neither of its words names a
  // rule, and neither generalises to one.
  // llmlint: ignore[contracts_have_one_source_or_a_drift_gate] the producer declares this kind and a drift gate reconciles this table to that declaration: `tests/contract.rs::the_browser_files_every_kind_those_libraries_declare` reads `onepipeline::event::PIPELINE_KINDS` and matches `oneagentgraph::event::EventKind` with no wildcard, and fails naming every kind those libraries declare that this package files no category for. Removing this entry from the corpus makes that test fail naming `pool-maintenance` exactly; the entry exists because the gate demanded it, so this is the reconciled copy rather than a second source.
  // llmlint: ignore[code_lands_in_the_domain_that_owns_it] the producer owns the kind and this package owns the category, which are different facts. `src/index.test.ts` says so where it declares the gate: the category "is not gated and cannot be — which of the eleven a kind reads under is a decision rather than a fact about the producer". This table is the one place that decision is made, and an exception is where a kind goes whose words name no rule — which is a statement about this build's rules, not about the producer.
  // llmlint: ignore[changed_behavior_has_e2e] the category decision is pinned by the corpus rather than a journey, uniformly for every kind this table files. `apps/dag-ui-e2e/AGENTS.md` records that split: a journey counts the scheme against `EVENT_CATEGORIES` and must not restate the vocabulary, because "a journey holding its own copy of `EVENT_CATEGORIES` passes while the app grows a category nobody draws". A per-kind journey would be exactly that copy. What the browser tier proves is the drawing, which adding this exception does not change.
  "pool-maintenance": "lifecycle",
  // A host shutdown's two records: one per live dispatch it acted on, saying how
  // that dispatch was asked and how it ended, and one per run it put down, after
  // its teardown and its pushes. Both are the run being put down mid-flight to be
  // picked up again — the same boundary of the run's driving `run-stopped` and
  // `driver-adopted` are — and no node's work. `stopped`, `dispatch`, `host` and
  // `shutdown` name no rule, and none of them generalises to one: `stopped` alone
  // says nothing of whose stop it was.
  // llmlint: ignore-block[contracts_have_one_source_or_a_drift_gate] the producer declares these kinds and a drift gate reconciles this table to that declaration: `tests/contract.rs::the_browser_files_every_kind_those_libraries_declare` reads `onepipeline::event::PIPELINE_KINDS` and fails naming every kind it declares that this package files no category for — it named exactly these two when the engine pin moved to the release that declares them, so these entries are the reconciled copy rather than a second source.
  // llmlint: ignore-block[code_lands_in_the_domain_that_owns_it] the producer owns the kind and this package owns the category, which are different facts. `src/index.test.ts` says so where it declares the gate: the category "is not gated and cannot be — which of the eleven a kind reads under is a decision rather than a fact about the producer". This table is the one place that decision is made.
  // llmlint: ignore-block[changed_behavior_has_e2e] the category decision is pinned by the corpus rather than a journey, uniformly for every kind this table files. `apps/dag-ui-e2e/AGENTS.md` records that split: a journey counts the scheme against `EVENT_CATEGORIES` and must not restate the vocabulary. What the browser tier proves is the drawing, which filing these two kinds does not change.
  "dispatch-stopped": "lifecycle",
  "host-shutdown": "lifecycle",
  // llmlint: ignore-end[changed_behavior_has_e2e]
  // llmlint: ignore-end[code_lands_in_the_domain_that_owns_it]
  // llmlint: ignore-end[contracts_have_one_source_or_a_drift_gate]
  // A dispatch's scratch removed at its success, or measured and kept at any
  // other ending: housekeeping of the dispatch's ending, like a deferred
  // cleanup, and no node's work. `scratch`, `removed` and `retained` name no
  // rule, and none generalises to one.
  // llmlint: ignore-block[code_lands_in_the_domain_that_owns_it] the engine owns these kinds and this package owns their category; `tests/contract.rs::the_browser_files_every_kind_those_libraries_declare` reconciles CORPUS against the linked `onepipeline::event::PIPELINE_KINDS`, so the copy cannot drift, and it failed naming exactly these two kinds when the pin moved to 0.74.1.
  // llmlint: ignore-block[changed_behavior_has_e2e] the category decision is pinned by the corpus rather than a journey, uniformly for every kind this table files. `apps/dag-ui-e2e/AGENTS.md` records that split: a journey counts the scheme against `EVENT_CATEGORIES` and must not restate the vocabulary. What the browser tier proves is the drawing, which filing these two kinds does not change.
  "scratch-removed": "lifecycle",
  "scratch-retained": "lifecycle",
  // llmlint: ignore-end[changed_behavior_has_e2e]
  // llmlint: ignore-end[code_lands_in_the_domain_that_owns_it]
  // The run's home marked `done` through the store once the run settled: the
  // run's own ending reaching its plan, like a run-end hook, and no node's work.
  // Neither `home` nor `status` names a rule, and neither generalises to one.
  // llmlint: ignore-block[code_lands_in_the_domain_that_owns_it] the engine owns this kind and this package owns its category; `tests/contract.rs::the_browser_files_every_kind_those_libraries_declare` reconciles CORPUS against the linked `onepipeline::event::PIPELINE_KINDS`, so the copy cannot drift, and it failed naming exactly this kind when the pin moved to 0.80.1.
  // llmlint: ignore-block[changed_behavior_has_e2e] the category decision is pinned by the corpus rather than a journey, uniformly for every kind this table files. `apps/dag-ui-e2e/AGENTS.md` records that split: a journey counts the scheme against `EVENT_CATEGORIES` and must not restate the vocabulary. What the browser tier proves is the drawing, which filing this kind does not change.
  "home-status": "lifecycle",
  // llmlint: ignore-end[changed_behavior_has_e2e]
  // llmlint: ignore-end[code_lands_in_the_domain_that_owns_it]
};

/** The hyphen-separated words of one wire kind, which the rules match against. */
function words(kind: string): readonly string[] {
  return kind
    .toLowerCase()
    .split("-")
    .filter((word) => word.length > 0);
}

/** The category one journal record's wire kind is read under. */
export function eventCategory(kind: string): EventCategory {
  const excepted = CATEGORY_EXCEPTIONS[kind];
  if (excepted !== undefined) return excepted;
  const parts = words(kind);
  const matched = CATEGORY_RULES.find(([, tokens]) =>
    tokens.some((token) => parts.includes(token)),
  );
  return matched?.[0] ?? DEFAULT_EVENT_CATEGORY;
}

/**
 * The types an event list can be narrowed to, one per row, in the order the
 * filter offers them.
 *
 * Coarser than a wire kind and finer than a glyph's category where a reader
 * filters for it: the six message kinds a run's channel carries — what it raised
 * to somebody, what came back, the edits and commands it was sent, the notes it
 * showed, what a person resolved, and the commands it ran itself — are types of
 * their own, and every other row reads under the glyph category it is already
 * drawn with. So every row has exactly one type, and the list a journey counts
 * is this one.
 */
/**
 * The kinds a dispatch's rows are read under, in place of the one `session`
 * category every record of a conversation used to share: a tool call with its
 * result folded on, a message, a reasoning step, a change to files, and the
 * session's own lifecycle.
 *
 * One list rather than five words scattered over the app, because three things
 * read it — the event-type filter, each row's label, and each turn's per-kind
 * counts — and a kind added to one and not the others is a row the filter cannot
 * hide or a count that never matches the rows under it. Whose turn a row belongs
 * to is its group's header, never its kind: a judge's tool call is a `tool` row.
 */
export const ROW_KINDS = [
  "tool",
  "message",
  "reasoning",
  // llmlint: ignore[code_lands_in_the_domain_that_owns_it] this package owns the browser's row kinds and their words, which the filter, each row and each turn's counts all read from this one list; a kind declared elsewhere is a row the filter cannot hide.
  "file-change",
  "session-record",
] as const;

export type RowKind = (typeof ROW_KINDS)[number];

/** The word each kind's label reads, before its glyph's colour says it again. */
const ROW_KIND_WORDS: Readonly<Record<RowKind, string>> = {
  tool: "Tool",
  message: "Message",
  reasoning: "Reasoning",
  "file-change": "Change",
  "session-record": "Session",
};

/** The word a row of one kind is labelled with: `TOOL`, `MESSAGE`, … once styled. */
export function rowKindWord(kind: RowKind): string {
  return ROW_KIND_WORDS[kind];
}

/** Whether an event type is one of the row kinds. */
export function isRowKind(value: string): value is RowKind {
  return (ROW_KINDS as readonly string[]).includes(value);
}

export const EVENT_TYPES = [
  "surface",
  "reply",
  "edit",
  "note",
  "human",
  "command",
  ...ROW_KINDS,
  ...EVENT_CATEGORIES.filter(
    (category) => category !== "human" && category !== "session",
  ),
] as const;

export type EventType = (typeof EVENT_TYPES)[number];

/** The type every record of a conversation was read under before the split. */
const RETIRED_SESSION_TYPE = "session";

/** The kinds that type was split into; a change to files was not recorded then. */
const SPLIT_FROM_SESSION: readonly RowKind[] = ROW_KINDS.filter(
  (kind) => kind !== "file-change",
);

/**
 * What a word an address carries reads as now: the types it names, the retired
 * `session` type standing for all four kinds it was split into, so a filter a
 * reader kept from before the split keeps hiding exactly the rows it hid.
 */
export function eventTypesNamed(words: readonly string[]): EventType[] {
  const named = new Set<EventType>();
  for (const word of words) {
    if (word === RETIRED_SESSION_TYPE)
      for (const kind of SPLIT_FROM_SESSION) named.add(kind);
    else if (isEventType(word)) named.add(word);
  }
  return [...named];
}

/** What each event type is called in the filter, where its word alone is not enough. */
const EVENT_TYPE_LABELS: Readonly<Partial<Record<EventType, string>>> = {
  surface: "Surfaces and questions",
  reply: "Replies",
  edit: "Edits and commands",
  note: "Notes",
  human: "Human items",
  command: "Command steps",
  tool: "Tool call",
  message: "Message",
  reasoning: "Reasoning",
  // llmlint: ignore[code_lands_in_the_domain_that_owns_it] this package owns the browser's row kinds and their words, which the filter, each row and each turn's counts all read from this one list; a kind declared elsewhere is a row the filter cannot hide.
  "file-change": "File changes",
  "session-record": "Session",
};

/** The event type as the filter names it. */
export function eventTypeLabel(type: EventType): string {
  const named = EVENT_TYPE_LABELS[type];
  if (named !== undefined) return named;
  return isEventCategory(type)
    ? eventCategoryLabel(type)
    : `${type.charAt(0).toUpperCase()}${type.slice(1)}`;
}

/** Whether an event type is one of the glyph categories, read under its word. */
function isEventCategory(value: string): value is EventCategory {
  return (EVENT_CATEGORIES as readonly string[]).includes(value);
}

/** Whether a word read off an address is one of the types. */
export function isEventType(value: string): value is EventType {
  return (EVENT_TYPES as readonly string[]).includes(value);
}

/** The kinds a surface is made of: raised, read, dropped, and the records written beside one. */
const SURFACE_KINDS: ReadonlySet<string> = new Set([
  "planner-surface-queued",
  "planner-surfaced",
  "planner-surface-dropped",
  "quiet-worker",
]);

/** The kinds a live edit or a submitted command is recorded under, with its outcome. */
const EDIT_KINDS: ReadonlySet<string> = new Set([
  "edit-committed",
  "edit-rejected",
  "command-accepted",
]);

/** The kinds a `kind: command` node's own command is recorded under. */
const COMMAND_KINDS: ReadonlySet<string> = new Set([
  "command-started",
  "command-exited",
]);

/** What a row is, as far as its type is decided. */
export interface TypedRow {
  /** A journal record's wire kind, or a span's kind. */
  readonly kind: string;
  /** Whether the row is a span rather than a journal record. */
  readonly span?: boolean;
  /** Whether the record belongs to a surface: it raised, read or answered one. */
  readonly surface?: boolean;
  /** Whether the record is a note delivered into, or deferred from, a running turn. */
  readonly note?: boolean;
  /**
   * What a `turn-activity` holds, in the producer's word: `tool_call`,
   * `tool_result`, `message`, `reasoning` or `files_changed`. The kind alone says only that the
   * agent did something inside its turn.
   */
  readonly activity?: string;
}

/**
 * The span kinds and the type each is read under. A session is the agent's own
 * work; everything else is read under the category its records would be.
 */
const SPAN_TYPES: Readonly<Record<string, EventType>> = {
  dispatch: "session-record",
  "pr-drafting": "session-record",
  queued: "contention",
  rollup: "contention",
  verification: "verification",
  publication: "publication",
  "conflict-resolution": "publication",
  "human-wait": "human",
  step: "lifecycle",
  node: "lifecycle",
  run: "lifecycle",
};

/** The one type a row is read under. */
export function eventType(row: TypedRow): EventType {
  if (row.span === true) return SPAN_TYPES[row.kind] ?? "lifecycle";
  if (row.surface === true || SURFACE_KINDS.has(row.kind)) return "surface";
  if (row.kind === "planner-replied") return "reply";
  if (row.note === true || row.kind === "note-shown") return "note";
  if (EDIT_KINDS.has(row.kind)) return "edit";
  if (COMMAND_KINDS.has(row.kind)) return "command";
  if (row.kind === "turn-activity") {
    if (row.activity === "files_changed") return "file-change";
    return row.activity === "message" || row.activity === "reasoning"
      ? row.activity
      : "tool";
  }
  if (row.kind === "turn-message") return "message";
  const category = eventCategory(row.kind);
  return category === "session" ? "session-record" : category;
}

/**
 * How long a node's timeline loads before its chart draws what has arrived and is
 * marked partial, in milliseconds: the `dag-ui-node-timeline-complete-seconds`
 * budget's threshold (`apps/dag-ui-e2e/read-latency/large-run/budgets.yaml`), so a
 * node that loads within its budget is never marked.
 *
 * Here rather than in the app because the journeys that hold the mark run a
 * controlled clock past exactly this delay, and a copy of it would pass while the
 * app's moved.
 */
export const NODE_TIMELINE_PARTIAL_DELAY_MS = 7_000;
