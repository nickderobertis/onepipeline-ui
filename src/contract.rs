//! The wire contract: route table, response envelope, identifiers, and queries.
//!
//! Every item here is named by `docs/contract.md`. `tests/contract.rs`
//! reconciles the two, so a route added to one and not the other fails the gate.

use std::fmt;
use std::fs;
use std::path::{Component, Path, PathBuf};

use onepipeline::human_items::HumanItemFilter;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::ApiError;
use crate::filter::FilterSpec;

/// The API version every path under `/api/v2` and every envelope carries.
pub const API_VERSION: u32 = 2;

/// The telemetry schema version every payload is served at.
///
/// Schema-version discipline: a payload shape change bumps this, and the
/// envelope carries it on every response so a client can refuse a version it
/// does not understand rather than mis-read it. Schema 10 was the version that
/// began carrying `dispatch_id` (see [`DispatchId`]).
///
/// **Schema 11 made every unmeasured timing absent.** Under 10 each of the eight
/// `*_seconds`, the four `*_model_ms`, `idle_orchestration_ms`,
/// `unattributed_ms`, `wall_ms` and every fraction was a required number, so a
/// lane nothing measured was served `0` and read as a measurement — a run whose
/// judge chain never reported looked like one whose judge cost nothing. Under 11
/// each of them is `null` when no record measured it, which is a breaking change
/// in the only direction that matters: a client that read a number now finds a
/// null, and one that reads 11 knows the difference between free and unknown.
///
/// **Schema 12 says, per node in flight, whether its turn can be redirected.**
/// `node_control` carries one entry for every node recorded as `running` and for
/// no other — so a planner deciding between correcting a node and cancelling it
/// reads the answer instead of assuming the expensive one. Under 11 there was no
/// entry to read and the safe reading of an absent one was "cannot", which is
/// the wrong default for every node that can.
///
/// **Schema 13 is the removal of rounds.** Execution in the onepipeline SDK is
/// continuous and dependency-driven: a node dispatches the moment its
/// dependencies settle, nothing batches them, and the deprecated `round` label
/// is stamped by nothing. So the payload's `rounds` array — with its per-round
/// `round` number, per-round plan and per-round result — is replaced by one
/// [`graph`](https://github.com/nickderobertis/onepipeline-ui/blob/main/docs/contract.md)
/// object describing the run's whole continuous state, no `round` field survives
/// anywhere in a response, and `phase` names a continuous phase rather than
/// `driving-round`. A client reading 12 must not read a 13 payload: the array it
/// indexed is gone, not renamed.
///
/// **Schema 14 is the transcript a dispatch really had.** A conversation turn is
/// assembled from the settled member's stored onejudge report rather than from
/// the journal envelopes alone, which carry almost none of what a transcript is:
/// `user` is the prompt the simulated user gave and never the dispatch's persona
/// name, `assistant` is the reply that turn wrote, a tool call carries the
/// observation it returned, and `usage` and `durationMs` are what *that turn's*
/// own invocation spent and took rather than the run's total or nothing at all.
/// `startedAt` and `finishedAt` are that turn's agent-side bounds where the
/// report holds them, and both `null` where it does not — never a bound recorded
/// against the judge. The same removal fixes every recorded usage figure the
/// payload carries: the six keys this crate read a usage record by were spelled
/// the way a type nothing writes declares them, so every served cost and token
/// count was `null`. A client reading 13 sees the same fields it always did and
/// reads a persona name where a prompt now is.
///
/// **Schema 15 is what the run list stops hiding.** The payload gains two
/// optional companions to `runs` and `next_cursor` — `unreadable`, one entry per
/// run root the reader refused, carrying that root's path and the reader's own
/// reason for refusing it, and `missing`, the run ids a named selection asked
/// about and did not find — and the route gains the [`RunSelection`] those ids
/// come from. Both arrays are **absent** rather than empty when there is nothing
/// to report, and every field 14 served is served with the same meaning, so a
/// client written against 14 reads a 15 payload unchanged. The version moves
/// because a client that has never seen `unreadable` is a client reading a run
/// list that may be shorter than the host — which is exactly the silence this
/// version ends: a run the API cannot serve is now reported rather than omitted,
/// and a silent omission is indistinguishable from a server with nothing to say.
///
/// **Schema 16 is what each judge of a stacked panel decided.** A conversation
/// turn a panel judged gains `judges`, one `{judge, kind, decision, reason}` per
/// judge in the panel's order, read from the stored report's `judge_decisions` or,
/// for a session with no report, from its `judge-decided` records. It is absent
/// rather than empty on a turn nothing decided on, and every field 15 served is
/// served with the same meaning. The version moves because a client that has
/// never seen `judges` reads a stacked panel's dispatch as though no judge had
/// said anything about any turn of it.
///
/// **Schema 17 opens the `agent_role` vocabulary.** Under 16 a session's
/// `agent_role` — on a run's session links and on a conversation's attribution
/// — was one of five words this crate kept, and a member a run recorded under
/// any other name was mapped onto one of them or dropped. Under 17 it is the
/// **member name the run recorded for the session**, served exactly where one
/// of the run's own recorded graph declarations — the observer graph's or a
/// node graph's — names that member: a host's `monitor` is served as `monitor`
/// and a member named `sentinel` as `sentinel`. A session stamped with a member
/// no declaration names, or with none and a persona none names, is served no
/// `agent_role`; a conversation's attribution may therefore carry none, where
/// 16 defaulted it to `worker`. The word is held to `oneagentgraph`'s own
/// member-name grammar and to nothing narrower, and the version moves because a
/// client that switched on the closed vocabulary exhaustively misreads an open
/// one.
///
/// **Schema 18 is what a run-list row says about where a run belongs and
/// whether anything is waiting on it.** Four additive fields on every row:
/// `project`, the qualified project id the run was launched with, absent where
/// its summary recorded none; `project_name`, the plan's name as recorded,
/// absent where none was; `liveness`, the SDK's own word for how the run is
/// being driven, read through `views::liveness_of` over the bounded summary;
/// and `unread_surfaces`, the surfaces the run raised that nobody has read,
/// counted off its channel. Every field 17 served is served with
/// the same meaning and the same value; the version moves because a client
/// that has never seen `liveness` reads a run holding an unanswered question
/// as one nothing is happening to, and one that has never seen `project`
/// cannot group the list the way `onepipeline runs` does. The invalidation
/// frames of the event stream name the `project` of the run that moved beside
/// its `run_id`, on the same terms.
///
/// **Schema 19 is the agent count.** The run detail's `run` and each project
/// group gain `agent_count`: how many oneharness sessions the corresponding
/// agents route answers, read off the run's own pointer file — `0` for a run
/// with none, absent only where the file is there and could not be read.
/// Every field 18 served is served with the same meaning and the same value;
/// the version moves because a client that has never seen the field reads a
/// run a dozen agents ran under as one nothing was launched for.
///
/// **Schema 20 is shutting runs down, and knowing which of them are yours
/// first.** Two verb routes answer the engine's host shutdown report —
/// `{scope, root, grace_seconds, forced, complete, runs, not_pushed,
/// not_pushed_unread, rendered}` — and `GET /api/v2/unwatched` gains
/// `session_key`, the acting session under the key a run-list row names its
/// launcher's session by, **absent** for an unattributed server rather than
/// `null`. Every field 19 served is served with the same meaning and the same
/// value; the version moves because a client that has never seen `session_key`
/// cannot tell this session's runs from another's before it acts on them, and
/// would name a colleague's run as its own in a confirm.
///
/// **Schema 21 is a run's graph overrides.** A plan task gains `sets`, the
/// node's ordered `PATH=VALUE` list as the engine's fold holds it after every
/// accepted `set-node-sets`, and the graph gains `run_node_sets`, the run-wide
/// list every future node dispatch composes before a node's own — the latest
/// accepted `set-run-node-sets`, or the launch's list where none was. Both are
/// omitted when empty. Every field 20 served is served with the same meaning and
/// the same value; the version moves because a client that has never seen the
/// lists shows a node about to dispatch under another model or harness config
/// as one dispatching under the graph as written.
/// Schema 22 adds the exact timeline `event_id` to each live-activity entry.
/// Schema 23 separates observed checks’ conclusions and remote URLs and retains
/// the producer’s optional start and finish timestamps.
///
/// **Schema 25 is pushed changes.** A tab subscribes to the sidebar and at most
/// one visible run view (`POST /api/v2/subscriptions`) and its stream carries
/// trimmed sidebar rows and patches of the payloads it already holds, never a
/// whole one; and the run detail's `run` gains `live_activity`, what each node
/// was last seen doing, so the header's activity line is patched with the rest.
/// Every field 24 served is served with the same meaning and the same value; the
/// version moves because a client written against 24 re-reads whole payloads on
/// every change and has never seen `live_activity`.
///
/// The same subscription carries Action items as one more view, without moving
/// the version: `{type: "human-items", filter?, item?}` answers a `visible` of
/// `{type: "human-items", items, detail}`, where `items` is what
/// `GET /api/human-items` answers under that filter and `detail` what
/// `GET /api/human-items/{id}` answers for `item`, or `null` where none was asked
/// for or the item no longer reads, and its stream carries the
/// `human-items.patch` frame `{ops}` under `detail.patch`'s rules, patching that
/// `visible`. No client written against 25 asks for that view, and no payload one
/// reads changes.
///
/// **Schema 26 is every turn read whole from its transcript.** A conversation's
/// prompts, replies, words and tool calls are read through the engine's
/// `views::transcript` resolver out of the history file each turn record points
/// at, so a run recorded with references serves no cut flag at all, and a
/// reference that resolves to nothing serves `transcript unavailable: <path>:
/// <why>` in the text's place. A live tool event gains `toolCallId` where the
/// harness minted one; a live-activity entry gains `description`, the
/// resolver's one line for the call; an `oneharness_session` artifact gains
/// `turns`, the invocation read whole as one conversation turn, and
/// `unavailable` where it could not be read; a transcript or report artifact is
/// served whole rather than as its tail. Every other field 25 served is served
/// with the same meaning; the version moves because a client written against 25
/// shows a cut prompt as the whole of one and has never seen `description`.
///
/// **Schema 27 is finished work held for a release.** The node-status vocabulary
/// gains the engine's `complete-but-draft` — a node whose change request is held
/// as a draft, served `unknown` before — and `complete-but-held`, a node whose
/// finished branch is kept unlanded on its origin, each served as itself in every
/// view of a node and in `node_states`. A node's result gains `awaiting`, the
/// `[{producer, target}]` releases its settlement still awaits, absent where the
/// record carried none. Every other field 26 served is served with the same
/// meaning; the version moves because a client written against 26 switches on a
/// vocabulary that holds neither word.
///
/// **Schema 28 is a run's progressive opening.** A subscription's first answer for
/// a run view is served from a selective read and carries `progress`: `sidebar`
/// is `null` and the rows arrive as the stream's first frame, `sidebar.snapshot`;
/// `run.turns` may be `{"loading": true}`; a timeline span carries no whole
/// `events`; `telemetry` carries `as_of`; `GET .../timeline/events` serves the
/// rows a span's list leaves out. `docs/contract.md` states what each view holds.
///
/// **Schema 29 is a run's command steps and refused edits.** A plan task's and a
/// node result's `kind` may be `command` — a node the engine runs itself, served
/// with the plan's `command` argv and `timeout_seconds` — whose result carries the
/// `log` its last `command-started` named; `graph.rejected_edits` lists each
/// `edit-rejected` record. A client written against 28 refuses the new kind.
///
/// **Schema 30 is a turn's words in their place.** A conversation turn and a
/// harness session's turn carry `agentEvents`, `[{index, kind, text}]` with `kind`
/// `message` or `reasoning`, in index order and absent where the turn said
/// nothing, numbered on the index its `tools` carry; `assistant` is the reply the
/// turn closed with alone and `reasoning` is `null`. A settled member's words are
/// read from the oneharness history file the journal names for the turn. A client
/// written against 29 shows a turn's reply and loses everything it said before.
///
/// **Schema 31 is the judge's turns, transcribed and tied to the work they ruled
/// on** (plan `a0`). A judge conversation's turns are read from the oneharness
/// history record each call wrote and carry `judge`, `{kind, rules_on?}`; a
/// worker turn carries `judged_by`, absent where no judge turn names it; a tool
/// entry read from a history record carries its `status` and `toolCallId`; and
/// a dispatch still running serves its supervisor turns as a judge conversation.
/// `docs/contract.md` states the rule that ties the two. A client written
/// against 30 shows an empty judge turn and cannot reach a ruling from its turn.
///
/// **Schema 32 is the session that launched a run.** Every sidebar row carries
/// `session`, `{key, launcher}` for a run whose launching session's history the
/// server's oneharness history directory holds and `null` otherwise, and
/// `parent`, the run id the run's effective `labels.parent` names or `null`.
/// The conversation route serves the reserved id
/// [`LAUNCHING_SESSION_CONVERSATION`]. Every field 31 served is served unchanged;
/// a client written against 31 refuses a row carrying fields it does not know.
///
/// **Schema 33 is what a sidebar row needs to draw a run's state and its
/// project's name.** Every sidebar row's `nodes` gains `waiting`, the count of
/// the run's nodes waiting on a person from the same projection the other counts
/// come from, and its `group` gains `own`, whether the run's launched project is
/// its effective group. Every field 32 served is served unchanged.
///
/// **Schema 34 is what a node's change did to its repository's budgets**, on
/// routes of its own (`docs/contract.md`, "Budgets"). Every field 33 served is
/// served unchanged, and no run payload carries a budget field.
///
/// **Schema 35 is what llmlint decided in a judge's session**, on routes of its own
/// (`docs/contract.md`, "llmlint results"). Every field 34 served is served
/// unchanged, and no run payload carries an llmlint result.
///
/// **Schema 36 is the step that launched a run.** A sidebar row's `parent` is the
/// run its `labels.parent` names, else the run the engine recorded as having
/// launched it (`RunSummary::launched_by`), and every row gains `parent_node`, the
/// node of that run that launched it, or `null`. Every other field 35 served is
/// served unchanged; a client written against 35 refuses a row carrying a field it
/// does not know.
///
/// **Schema 37 is when each turn and each tool call ran.** A call carries
/// `startedAt`, `finishedAt` and `durationMs` where recorded and `timingSource`,
/// which of oneharness's history, the journal or neither they came from; a turn
/// serves every call any record of it holds, names the harness that ran it, and
/// says when its words were said. Every other field 36 served is unchanged.
///
/// **Schema 38 is the files a turn changed.** A conversation turn carries
/// `fileChanges`, each change's summary and what ran while it was seen and never
/// its diff, which `GET /api/v2/runs/{run}/file-changes/{id}` alone answers; an
/// unsealed node's items gain the kind `files_changed`. Every field 37 served is
/// unchanged.
pub const TELEMETRY_SCHEMA_VERSION: u32 = 38;

/// The conversation id the conversation route reserves for the session that
/// launched the run: the person's own harness session, read from the oneharness
/// history the server's process resolves.
pub const LAUNCHING_SESSION_CONVERSATION: &str = "launching-session";

/// The timeline payload's own schema version, carried beside the API's.
///
/// It moves independently of [`TELEMETRY_SCHEMA_VERSION`] because it says which
/// *meaning* of the span list this is: version 1 served the role pair only on a
/// `dispatch` span, so a client could read "carries roles" as "is a dispatch".
/// Version 2 served it on a `scope=run` rollup too, naming the category the
/// rollup summarizes, and that inference no longer held.
///
/// **Version 3 serves a rollup that is not a dispatch at all.** A `rollup` span
/// may now carry no roles and stand for the waits a node's publication spent
/// blocked on a lock, named by the kind it summarizes — so under 2 a client
/// could read every rollup as a category of dispatches, and under 3 it must read
/// the label.
///
/// **Version 4 carries the redirection a record was.** A timeline event produced
/// by a `turn-interrupted` or by an `edit-committed` that added context to a node
/// carries `redirection`, which says whether the running turn took the note and
/// why it did not. Under 3 the event was served as its kind and its stamp alone,
/// so a turn whose behaviour changed mid-flight read as a worker inexplicably
/// switching tasks.
///
/// **Version 5 is continuous.** Under 4 the top of a `scope=run` timeline was one
/// span per round, every span carried the `round` it belonged to, and every span
/// id was numbered by one. There are no rounds: the run itself is the single root
/// span, no span carries a `round`, and every id is keyed by what it identifies —
/// `node.ID`, `dispatch.SESSION`, `publication.ID` — rather than by a round that
/// does not exist. Version 5 is also where a span may be **filtered**: the events
/// a span carries are the ones `?filter=` admitted, while the span itself, its
/// bounds and its status stay what the run recorded.
///
/// **Version 6 is what one lane was doing, and when.** Under 5 every `dispatch`
/// span of a node carried the node's own bounds and every `rollup` the node's
/// dispatch and settlement, so a node dispatched three times served three spans
/// over one identical interval and a drafting turn that took a minute was drawn
/// across the four hours of work it drafted for. Each is now bounded by the
/// attempt that ran it: every session of an attempt opens at that attempt's
/// `node-dispatched`, and each closes at the earliest of the next dispatch, the
/// settlement, the `session-closed` and the session's own end. A `publication`
/// opens where publication work begins rather than where the dispatch's worktree
/// was cut — under 5 it began at the worktree and a node that never published
/// was drawn publishing for its whole life — and the worktree going away closes
/// it, behind a merge, a conflict or an opened change. And a span's `agent_role`
/// is read from the `member` the run recorded for the session rather than from
/// its persona, so a session dispatched under a persona a host invented is
/// served in its own category rather than dropped from the reading. No span kind
/// and no role word moved: `member` `monitor` is served as the `orchestrator` it
/// already shares a lane with.
///
/// **Schema 7 carries the release a record was about.** An event produced by one
/// of the six release kinds — `release-probed`, `release-acknowledged`,
/// `release-observed`, `release-wait`, `release-arrived` and `release-adopted` —
/// carries `release`, which is that record's own fields and nothing defaulted:
/// the identity, target, style and version where it named them, the awaiting
/// entries a wait was held on, and the versions an adoption wrote. Additive and
/// optional exactly as `redirection` was in 4 — every other event is byte-for-byte
/// what 6 served — but a client that reads a `release-wait` and finds no `release`
/// on it can only draw four different waits as one word, which is the reading this
/// version exists to have fixed. A node held on a **person** is the one a reader
/// has to be able to pick out, and it is picked out by the `action` that entry
/// carries and no automated entry does.
/// **Schema 8 draws what a ready node was waiting for.** Under 7 the interval
/// between a node becoming ready and its dispatch was empty — which reads as the
/// harness having done nothing, when what really happened is that the node was
/// queued behind the operator's own other work. A node the engine recorded a hold
/// for now serves a **`queued`** span per hold, carrying `reasons`: one entry per
/// thing holding it at that moment, each naming its `kind` and that kind's own
/// fields. Because the engine writes a hold on transition only, a node behind
/// three running nodes serves three successive spans naming three shrinking sets,
/// ending where the hold cleared and the dispatch followed. Additive exactly as
/// `release` was in 7 — every other span and every event is byte-for-byte what 7
/// served — and a run recorded before the engine wrote any of this serves no
/// `queued` span at all, because a span drawn from a guess cannot be told from one
/// the run recorded.
///
/// **Schema 9 carries what a surface said.** An event produced by a
/// `planner-surface-queued` or a `planner-surfaced` carries **`surface`** —
/// `{kind?, message?, source?, blocking?}` — each present exactly where the
/// record carried it, on the discipline `release` keeps. Under 8 a surface was
/// its kind and its stamp alone, so a reader could see that something was raised
/// and not what, by whom, or whether anything waited on the answer. The `kind`
/// and the `source` are **open** words served as recorded: the engine relays any
/// well-formed surface kind a host defines and any author its bus configuration
/// declared, and the one closed list this build refuses to keep is a list of
/// them. Additive exactly as `release` was in 7 — every other span and every
/// event is byte-for-byte what 8 served.
///
/// **Schema 10 opens the `agent_role` vocabulary, as telemetry schema 17 does
/// for the same field elsewhere.** Under 9 a `dispatch` or `rollup` span's
/// `agent_role` was one of five words this crate kept, and the observer's
/// `monitor` member was served as `orchestrator`. Under 10 it is the member
/// name the run recorded for the session, served where the run's own recorded
/// graph declarations name that member — so the lanes a client draws are the
/// run's members under the run's own words, one per distinct role a payload
/// serves, in the order it serves them. A session stamped with a member no
/// declaration names, or with none and a persona none names, carries no
/// `agent_role`. The `run` span the engine's own driving is drawn under keeps
/// its kind and its label: it is the engine's lane, not a member's. The word
/// is held to `oneagentgraph`'s member-name grammar and to nothing narrower.
///
/// **Schema 11 carries where a change request's review stood.** `onevcs` opens
/// every remote change request as a draft while its required checks run, watches
/// them, and then lifts the draft, lifts it early because the checks skip drafts
/// and nothing is in progress on the pushed head, or keeps it a draft for its
/// own user's review. An event produced by a
/// `change-check`, `change-drafted`, `draft-lifted`, `draft-lifted-early`,
/// `draft-kept-for-review` or `checks-settled` carries **`review`**, that record's
/// own fields — `name`, `required` and `state` on a check, where `state` is the
/// check's `onevcs` state and a skipped check is `skipped` and never `passed`;
/// `kind` and `base` on a draft; `awaited`, `grace_seconds` and `warned` on an
/// early lift; `head`, `verdict` and `skipped` on a settlement — each present
/// exactly where the record carried it, on the discipline `release` keeps. And a
/// `publication` whose change was left open closes where the run's watch of it
/// ended — the last such settlement or lift — rather than at the moment it was
/// opened. Additive as `surface` was in 9: every other event, and every span of a
/// run that recorded none of those, is byte-for-byte what 10 served.
///
/// **Schema 12 says how a live turn took a note.** The engine that links here
/// can leave a party's running turn to end rather than interrupt it, and records
/// which it did as `turn` — `interrupted` or `turn-end` — on a `worker` or
/// `supervisor` disposition. A `redirection` read off such a record carries it
/// beside `reached`; one written before the field existed carries none. Every
/// other event is byte-for-byte what 11 served.
///
/// **Schema 13 reads execution records by identity and their own clock.**
/// Repeated producer identities count once, event arrays use record timestamps,
/// session lanes use their own records, and post-execution commands remain
/// markers. Producer identity, journal order, per-kind facts and harness launch
/// scope are served separately from transcript addresses.
///
/// **Schema 14 describes every turn record in one line.** A `turn-started`,
/// `turn-message` or `turn-activity` event gains `description`: the engine
/// resolver's one line for the entry the record points at — a shell call's
/// command, a file tool's verb and path, a search's pattern, a message's first
/// line — or its `transcript unavailable` line. A `turn-activity` event gains
/// `tool`, `{index, tool_call_id?, turn?}`, and the conversation `reference` of
/// the turn it was published inside: where it sits in that conversation. Every
/// other event is byte-for-byte what 13 served.
/// **Version 15 carries each check's requirement label and recorded URL.**
/// The label is the engine vocabulary's own rendering of the required flag.
///
/// **Schema 16 serves every payload field, and what a surface came to.** An
/// event's `fields` are every key of its record's payload, under the record's
/// own wire key and with the record's own value — nested objects and lists
/// included — leaving out only a value that says nothing (`null`, `""`, `[]`,
/// `{}`) and a `source: vcs` record's session `token`; 15 served a per-kind
/// selection of them under English labels. An event whose record names a surface
/// gains `surface_id`, a `planner-surface-queued`, `planner-surfaced` or
/// `planner-replied` gains the `correlation` it carried, and every record of a
/// surface — a `planner-replied` reached through the correlation it echoes —
/// gains `surface_state`, the surface folded over the whole reading, whatever
/// the filter.
///
/// **Version 17 names a refused edit's complete refusal.** The reference
/// vocabulary gains `refusal`, read from the engine's artifact kind
/// `edit-rejected-full-reason`; an artifact the engine kept under the run's
/// reports directory is named on the wire by its file name, which the artifact
/// route resolves against the run's own envelopes and serves a refusal by whole,
/// as its text. A client written against 16 refuses the new reference word.
///
/// **Schema 18 names the conversation item a turn-level row stands for.** Every
/// `turn-message`, and every supervisor (`role: user`) `turn-started`,
/// `turn-message` and `turn-completed`, carries the conversation `reference` of
/// the conversation it opens, and every turn-level row and conversation span
/// gains `conversation_item`, `{conversation, turn, part}`: the turn of that
/// conversation it is and which part of it — `prompt`, `answer` or `end` —
/// computed from the record's own session and turn number rather than from
/// whether the transcript holds that turn yet, with `gap: true` where the row at
/// that position records a different turn. Additive: every field 17 served is
/// served unchanged.
///
/// **`20` says which files a turn changed.** A `turn-activity` of the kind
/// `files_changed` carries `file_change`, the change's summary and never its diff.
pub const TIMELINE_SCHEMA_VERSION: u32 = 20;

/// The largest run-list page any request can ask for.
///
/// A bound rather than a limit anyone will meet: it exists so a crafted `limit`
/// cannot turn one request into an unbounded read of every recorded run.
pub const RUNS_PAGE_LIMIT: usize = 50;

/// What a first answer's `detail` holds of a complete one, as `a.b` paths with
/// `*` for each element or key: the one declaration of it. A field joins only
/// where the first screen draws it and a journey holds it equal to the complete
/// document.
pub const DETAIL_FIRST_KEPT: &[&str] = &[
    "run.run_id",
    "run.state",
    "run.phase",
    "run.last_event",
    "run.timing.wall_seconds",
    "run.nodes.*.node",
    "run.nodes.*.status",
    "run.nodes.*.outcome",
    "run.nodes.*.failure",
    "graph.last_seq",
    "graph.run_id",
    "graph.plan.goal",
    "graph.plan.tasks.*.id",
    "graph.plan.tasks.*.kind",
    "graph.plan.tasks.*.name",
    "graph.plan.tasks.*.deps",
    "graph.plan.tasks.*.repo",
    "graph.plan.tasks.*.steps",
    "graph.node_status",
    "graph.node_gated_by",
    "graph.node_control",
    "graph.result",
    "graph.node_results.*.blocked_by",
    "graph.node_results.*.awaiting",
    "graph.node_results.*.outcome",
    "graph.node_results.*.error",
    "graph.node_results.*.detail",
];

/// What a first answer's `detail` marks loading, as `{"loading": true}` and named
/// in `progress.loading`: a value a selective read cannot give.
pub const DETAIL_FIRST_LOADING: &[&str] = &["run.turns"];

/// What `timeline.progress.loading` names on Overall until the rest arrives.
pub const SPANS_HARNESS_LOADING: &str = "spans[harness_scope]";

/// How many of a node's latest rows its timeline view holds, across all its
/// spans: each span lists only those of them that are its own.
pub const NODE_WINDOW_EVENTS: usize = 40;

/// The rows a page of `GET .../timeline/events` holds by default.
pub const TIMELINE_EVENTS_PAGE: usize = 100;

/// The most rows one page may hold.
pub const TIMELINE_EVENTS_PAGE_MAX: usize = 500;

/// The most rows one `rows` line of `GET .../timeline/node-stream` holds.
pub const NODE_STREAM_ROWS_PER_LINE: usize = 1_000;

/// One line of `GET .../timeline/node-stream`'s `application/x-ndjson` body, which
/// is a [`Start`](Self::Start), then [`Rows`](Self::Rows) lines newest first, then
/// [`End`](Self::End) — or, once the start line is written, an [`Error`](Self::Error)
/// that ends the body in its place.
///
/// Declared once here; `packages/dag-model`'s `nodeStreamLineSchema` mirrors it,
/// and reads the golden `tests/fixtures/run-timeline-node-stream.json` this
/// crate's journey pins from the real route, so the two cannot part silently.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum NodeStreamLine {
    /// How many rows the body lists, and where the server spent its time.
    Start {
        /// Every row the `rows` lines that follow hold together.
        total: usize,
        /// The server's time on the read, in seconds.
        split: NodeStreamSplit,
    },
    /// At most [`NODE_STREAM_ROWS_PER_LINE`] rows, each a `timeline/events` row.
    Rows {
        /// The rows, newest first, continuing the line before.
        rows: Vec<Value>,
    },
    /// Every row was sent.
    End,
    /// The read failed after its start line; nothing follows.
    Error {
        /// What failed, for a reader.
        message: String,
    },
}

/// Where the node stream's server time went, in seconds: the run's heads read, the
/// fetch of the node's records by their handles, and building its rows.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodeStreamSplit {
    /// [`onepipeline::views::RunView::heads`] over the run.
    pub heads_s: f64,
    /// [`onepipeline::journal::fetch`] of the node's own records.
    pub fetch_s: f64,
    /// Building the node's timeline and its rows.
    pub build_s: f64,
}

/// The routes `docs/contract.md` defines, as axum path templates.
pub mod routes {
    /// Liveness that never touches run storage.
    pub const HEALTHZ: &str = "/healthz";
    /// The run list, with session attribution.
    pub const RUNS: &str = "/api/v2/runs";
    /// One run's detail.
    pub const RUN: &str = "/api/v2/runs/{run}";
    /// One run's timeline, at run or node scope.
    pub const RUN_TIMELINE: &str = "/api/v2/runs/{run}/timeline";
    /// One page of a run's timeline rows, on demand.
    pub const RUN_TIMELINE_EVENTS: &str = "/api/v2/runs/{run}/timeline/events";
    /// Every row of one node's own timeline, streamed as newline-delimited JSON.
    pub const RUN_TIMELINE_NODE_STREAM: &str = "/api/v2/runs/{run}/timeline/node-stream";
    /// One conversation of one run.
    pub const RUN_CONVERSATION: &str = "/api/v2/runs/{run}/conversations/{id}";
    /// One recorded artifact of one run.
    pub const RUN_ARTIFACT: &str = "/api/v2/runs/{run}/artifacts/{id}";
    /// One change a turn made to its files, its diff included.
    pub const RUN_FILE_CHANGE: &str = "/api/v2/runs/{run}/file-changes/{id}";
    /// The server-sent event stream: a subscription's changes under
    /// `?subscription=`, and otherwise the invalidation stream, which opens with
    /// a fresh snapshot.
    pub const EVENTS: &str = "/api/v2/events";
    /// The runs grouped by project, as `verbs::runs` groups them.
    pub const PROJECTS: &str = "/api/v2/projects";
    /// One project's group.
    pub const PROJECT: &str = "/api/v2/projects/{project}";
    /// A plan's registered outputs: `verbs::plan_outputs`, asked once per request.
    pub const PROJECT_OUTPUTS: &str = "/api/v2/projects/{project}/outputs";
    /// End the run and its dispatch tree: `verbs::stop`.
    pub const RUN_STOP: &str = "/api/v2/runs/{run}/stop";
    /// Shut down the entire host through the SDK.
    pub const SHUTDOWN: &str = "/api/v2/shutdown";
    /// Which of the acting session's runs nothing is watching: `verbs::Unwatched::within`,
    /// under the wake budget the server's environment sets.
    pub const UNWATCHED: &str = "/api/v2/unwatched";
    /// Every live dispatch on this host: `verbs::host`.
    pub const HOST: &str = "/api/v2/host";
    /// One run's folded standing: `verbs::status`.
    pub const RUN_STATUS: &str = "/api/v2/runs/{run}/status";
    /// Per-node outcomes with their evidence: `verbs::results`.
    pub const RUN_RESULTS: &str = "/api/v2/runs/{run}/results";
    /// What every run is for: `verbs::goals` given no run.
    pub const GOALS: &str = "/api/v2/goals";
    /// What one run is for: `verbs::goals` given one.
    pub const RUN_GOALS: &str = "/api/v2/runs/{run}/goals";
    /// A dispatched turn's tools and reasoning: `verbs::transcript`.
    pub const RUN_TRANSCRIPT: &str = "/api/v2/runs/{run}/transcript";
    /// The run's timing and usage document: `verbs::telemetry`.
    pub const RUN_TELEMETRY: &str = "/api/v2/runs/{run}/telemetry";
    /// Every oneharness session the run's launches wrote: `verbs::agents`.
    pub const RUN_AGENTS: &str = "/api/v2/runs/{run}/agents";
    /// The sessions one node's dispatches wrote: `verbs::agents` at node scope.
    pub const RUN_NODE_AGENTS: &str = "/api/v2/runs/{run}/nodes/{node}/agents";
    /// `POST` — a sealed node's whole conversation, for a body carrying its
    /// domain's key; the one route that ever answers with a sealed node's content.
    pub const RUN_NODE_UNSEALED: &str = "/api/v2/runs/{run}/nodes/{node}/unsealed";
    /// The union over a project's runs: `verbs::project_agents`.
    pub const PROJECT_AGENTS: &str = "/api/v2/projects/{project}/agents";
    /// What each node's change did to its repository's budgets, and the largest
    /// of what the run did.
    pub const RUN_BUDGETS: &str = "/api/v2/runs/{run}/budgets";
    /// One page of the budgets one node's change measured.
    pub const RUN_NODE_BUDGETS: &str = "/api/v2/runs/{run}/nodes/{node}/budgets";
    /// Which run's node landed each commit asked about.
    pub const COMMIT_NODES: &str = "/api/v2/commit-nodes";
    /// Where onebudgetspec's own routes are mounted, unenveloped.
    pub const BUDGETS: &str = "/api/v2/budgets";
    /// Every path under [`BUDGETS`], as the contract writes it.
    pub const BUDGETS_ANY: &str = "/api/v2/budgets/...";
    /// The llmlint run one session of a run was a judge of.
    pub const RUN_LLMLINT: &str = "/api/v2/runs/{run}/llmlint";
    /// Where llmlint-ui's own routes are mounted, unenveloped and removing nothing.
    pub const LLMLINT: &str = "/api/v2/llmlint";
    /// Every path under [`LLMLINT`], as the contract writes it.
    pub const LLMLINT_ANY: &str = "/api/v2/llmlint/...";
    /// Create a subscription to the sidebar and at most one visible run view,
    /// answered with its initial snapshot.
    pub const SUBSCRIPTIONS: &str = "/api/v2/subscriptions";
    /// Retire a subscription: its reads and its stream end.
    pub const SUBSCRIPTION: &str = "/api/v2/subscriptions/{subscription}";
    /// The host-wide human-item list (`GET`), and raising one (`POST`):
    /// the engine store's `query` and `apply(Raise)`.
    pub const HUMAN_ITEMS: &str = "/api/human-items";
    /// One human item and every step it blocks.
    pub const HUMAN_ITEM: &str = "/api/human-items/{id}";
    /// `POST`: answer several questions as one batch.
    pub const HUMAN_ITEM_ANSWERS: &str = "/api/human-items/answers";
    /// Answer an open question: `apply(Answer)`.
    pub const HUMAN_ITEM_ANSWER: &str = "/api/human-items/{id}/answer";
    /// Complete an open task, design reviews included: `apply(Complete)`.
    pub const HUMAN_ITEM_COMPLETE: &str = "/api/human-items/{id}/complete";
    /// Dismiss an open item, with an optional reason: `apply(Dismiss)`.
    pub const HUMAN_ITEM_DISMISS: &str = "/api/human-items/{id}/dismiss";
    /// Take a completed or dismissed item's resolution back: `apply(Reopen)`.
    pub const HUMAN_ITEM_REOPEN: &str = "/api/human-items/{id}/reopen";
    /// Comment on a completed item, or state a dismissed item's reason, after
    /// the fact: `apply(Note)`.
    pub const HUMAN_ITEM_NOTE: &str = "/api/human-items/{id}/note";

    /// The HTTP method a route answers.
    ///
    /// A read is a `GET`, and a verb that writes to the run — stops it or
    /// shuts the host down — is a `POST`, so nothing a
    /// browser prefetches or a proxy retries can act on a run. Creating a
    /// subscription is a `POST` too, and retiring one a `DELETE`: both change
    /// what this process reads for a tab, and neither touches a run.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Method {
        /// A read.
        Get,
        /// A write to the run, or the creation of a subscription.
        Post,
        /// The retirement of a subscription.
        Delete,
        /// Whatever a mounted router answers at its own paths.
        Any,
    }

    impl Method {
        /// The method as `docs/contract.md` spells it before the path.
        #[must_use]
        pub const fn as_str(self) -> &'static str {
            match self {
                Self::Get => "GET",
                Self::Post => "POST",
                Self::Delete => "DELETE",
                Self::Any => "*",
            }
        }
    }

    /// One route: the method it answers and its path template.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Route {
        /// The method.
        pub method: Method,
        /// The path template, as axum reads it and as the contract writes it.
        pub path: &'static str,
    }

    const fn get(path: &'static str) -> Route {
        Route {
            method: Method::Get,
            path,
        }
    }

    const fn post(path: &'static str) -> Route {
        Route {
            method: Method::Post,
            path,
        }
    }

    const fn delete(path: &'static str) -> Route {
        Route {
            method: Method::Delete,
            path,
        }
    }

    const fn mounted(path: &'static str) -> Route {
        Route {
            method: Method::Any,
            path,
        }
    }

    /// How many routes the contract defines.
    pub const COUNT: usize = 44;

    /// Every route above with its method, in the order `docs/contract.md`
    /// lists them.
    pub const TABLE: [Route; COUNT] = [
        get(HEALTHZ),
        get(RUNS),
        get(RUN),
        get(RUN_TIMELINE),
        get(RUN_TIMELINE_EVENTS),
        get(RUN_TIMELINE_NODE_STREAM),
        get(RUN_CONVERSATION),
        get(RUN_ARTIFACT),
        get(RUN_FILE_CHANGE),
        get(EVENTS),
        get(PROJECTS),
        get(PROJECT),
        get(PROJECT_OUTPUTS),
        post(RUN_STOP),
        post(SHUTDOWN),
        get(UNWATCHED),
        get(HOST),
        get(RUN_STATUS),
        get(RUN_RESULTS),
        get(GOALS),
        get(RUN_GOALS),
        get(RUN_TRANSCRIPT),
        get(RUN_TELEMETRY),
        get(RUN_AGENTS),
        get(RUN_NODE_AGENTS),
        post(RUN_NODE_UNSEALED),
        get(PROJECT_AGENTS),
        // llmlint: ignore-block[code_lands_in_the_domain_that_owns_it] this table is the served contract's one list of routes, in `docs/contract.md`'s order: `tests/contract.rs` holds the document, the README index and the router to it, so a budget route declared anywhere else would be one they cannot see.
        get(RUN_BUDGETS),
        get(RUN_NODE_BUDGETS),
        get(COMMIT_NODES),
        mounted(BUDGETS_ANY),
        // llmlint: ignore-end[code_lands_in_the_domain_that_owns_it]
        // llmlint: ignore-block[code_lands_in_the_domain_that_owns_it] as the budget routes above: this table is the served contract's one list of routes, which `tests/contract.rs` holds the document, the README index and the router to, so an llmlint route declared anywhere else would be one they cannot see.
        get(RUN_LLMLINT),
        mounted(LLMLINT_ANY),
        // llmlint: ignore-end[code_lands_in_the_domain_that_owns_it]
        post(SUBSCRIPTIONS),
        delete(SUBSCRIPTION),
        get(HUMAN_ITEMS),
        post(HUMAN_ITEMS),
        get(HUMAN_ITEM),
        post(HUMAN_ITEM_ANSWERS),
        post(HUMAN_ITEM_ANSWER),
        post(HUMAN_ITEM_COMPLETE),
        post(HUMAN_ITEM_DISMISS),
        post(HUMAN_ITEM_REOPEN),
        post(HUMAN_ITEM_NOTE),
    ];

    /// Every route's path, in the same order — read off [`TABLE`] rather than
    /// listed twice.
    pub const ALL: [&str; COUNT] = {
        let mut all = [""; COUNT];
        let mut index = 0;
        while index < COUNT {
            all[index] = TABLE[index].path;
            index += 1;
        }
        all
    };
}

/// A commit, as `GET /api/v2/commit-nodes` is asked about one: its whole hash in
/// lowercase hexadecimal, 40 digits of SHA-1 or 64 of SHA-256.
///
/// Whole, because it is compared against the hash a landing recorded and an
/// abbreviation could name two.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct CommitSha(String);

impl TryFrom<String> for CommitSha {
    type Error = ApiError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::try_from(value.as_str())
    }
}

impl From<CommitSha> for String {
    fn from(sha: CommitSha) -> Self {
        sha.0
    }
}

impl CommitSha {
    /// The most commits one request asks about: far past what one budget's
    /// history shows at once.
    pub const MOST: usize = 200;

    /// The hash.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The most rows one page of a node's budgets holds.
pub const NODE_BUDGETS_PAGE_MAX: u32 = 500;

impl TryFrom<&str> for CommitSha {
    type Error = ApiError;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        let digits = value
            .bytes()
            .all(|digit| matches!(digit, b'0'..=b'9' | b'a'..=b'f'));
        if !digits || !matches!(value.len(), 40 | 64) {
            return Err(ApiError::InvalidRequest(
                "sha must be a commit's whole hash: 40 or 64 lowercase hexadecimal digits"
                    .to_owned(),
            ));
        }
        Ok(Self(value.to_owned()))
    }
}

/// A confidentiality domain's key, as the body of
/// `POST /api/v2/runs/{run}/nodes/{node}/unsealed` carries it: the domain's
/// 32-byte key as 64 hexadecimal digits — what `xxd -p -c 32` prints for the
/// domain's key file.
///
/// Constructible only through [`TryFrom`], and never formatted: its `Debug`
/// prints no byte of it, and a value it refuses is refused without being quoted,
/// so neither a log line nor an error body can carry a key.
#[derive(Clone)]
pub struct DomainKeyText(oneharness_core::io::confidentiality::DomainKey);

impl DomainKeyText {
    /// The key, for the engine to open the domain's store with.
    #[must_use]
    pub fn key(&self) -> &oneharness_core::io::confidentiality::DomainKey {
        &self.0
    }
}

impl std::fmt::Debug for DomainKeyText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DomainKeyText(..)")
    }
}

impl TryFrom<&str> for DomainKeyText {
    type Error = ApiError;

    fn try_from(text: &str) -> Result<Self, Self::Error> {
        let refused = || {
            ApiError::InvalidRequest(
                "the body's `key` is not a domain key: 64 hexadecimal digits".to_owned(),
            )
        };
        let digits = text.as_bytes();
        if digits.len() != 64 {
            return Err(refused());
        }
        let mut bytes = [0_u8; 32];
        for (byte, pair) in bytes.iter_mut().zip(digits.as_chunks::<2>().0) {
            let nibble = |digit: u8| char::from(digit).to_digit(16);
            let (Some(high), Some(low)) = (nibble(pair[0]), nibble(pair[1])) else {
                return Err(refused());
            };
            *byte = u8::try_from(high * 16 + low).map_err(|_| refused())?;
        }
        Ok(Self(
            oneharness_core::io::confidentiality::DomainKey::from_bytes(bytes),
        ))
    }
}

/// The response body of `GET /healthz`.
///
/// Deliberately not an [`Envelope`]: liveness must answer without reading run
/// storage, so it carries no schema version to read one from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Health {
    /// The one state a served `/healthz` can be in.
    pub status: HealthStatus,
    /// The `onepipeline` release this binary links, from that crate's own
    /// `VERSION` and never from a literal here.
    ///
    /// A host that pins the engine writing a run store and separately pins this
    /// reader of it has nothing else to prove the two are the same release, so
    /// the reader says which one it is rather than leaving it assumed.
    pub onepipeline_version: Release,
}

/// A validated release identifier: `MAJOR.MINOR.PATCH`, with the pre-release and
/// build metadata cargo allows after it.
///
/// Constructed only through [`TryFrom<&str>`], so a `Health` a client parses
/// cannot carry a release nobody could have published — the comparison a host
/// makes against it is only worth making if both sides are releases.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Release(String);

impl Release {
    /// The `onepipeline` release this binary links.
    ///
    /// The SDK's own package version, which cargo will not build without, so the
    /// check cannot fail — the same footing [`POLL_INTERVAL_MS`] is on.
    ///
    /// [`POLL_INTERVAL_MS`]: crate::store::POLL_INTERVAL_MS
    #[must_use]
    pub fn linked() -> Self {
        Self::try_from(onepipeline::VERSION).expect("the SDK's own package version is a release")
    }

    /// The release as it is served.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<&str> for Release {
    type Error = InvalidRelease;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        match check_release(value) {
            Ok(()) => Ok(Self(value.to_owned())),
            Err(reason) => Err(InvalidRelease(reason)),
        }
    }
}

impl TryFrom<String> for Release {
    type Error = InvalidRelease;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::try_from(value.as_str())
    }
}

impl From<Release> for String {
    fn from(value: Release) -> Self {
        value.0
    }
}

/// What a string that is not a [`Release`] is refused with.
///
/// Its own type rather than an [`ApiError`] arm: no route parses one, so a
/// refusal here is not a status a client is served.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("not a release: {0}")]
pub struct InvalidRelease(String);

/// The longest release identifier this crate accepts.
const RELEASE_MAX_LEN: usize = 64;

/// Whether a string is a release, by the semantic-version grammar cargo
/// publishes under: `MAJOR.MINOR.PATCH`, each a number without a leading zero,
/// then optional `-PRE` and `+BUILD` metadata of dot-separated identifiers.
///
/// Strict rather than permissive on purpose. The point of the type is that a
/// host comparing two of these is comparing releases, and a validator that
/// admitted `01.2.3` would have this crate assert an invariant its name claims
/// and its values do not keep.
fn check_release(value: &str) -> Result<(), String> {
    if value.len() > RELEASE_MAX_LEN {
        return Err(format!("must be at most {RELEASE_MAX_LEN} characters"));
    }
    // Build metadata comes off first: it is the last part and it may itself
    // contain `-`, so a pre-release cannot be found until it is gone.
    let (rest, build) = match value.split_once('+') {
        Some((rest, build)) => (rest, Some(build)),
        None => (value, None),
    };
    let (core, pre) = match rest.split_once('-') {
        Some((core, pre)) => (core, Some(pre)),
        None => (rest, None),
    };
    let components: Vec<&str> = core.split('.').collect();
    if components.len() != 3 {
        return Err("must be MAJOR.MINOR.PATCH".to_owned());
    }
    // Bounded to what cargo's own version components are, not merely to digits:
    // a number no registry could have published is a release nobody could be
    // running, and it must be refused at the parse rather than carried.
    if !components
        .iter()
        .copied()
        .all(|component| is_numeric_identifier(component) && component.parse::<u64>().is_ok())
    {
        return Err(
            "every component of MAJOR.MINOR.PATCH must be a number without a leading zero, \
             within the range cargo publishes"
                .to_owned(),
        );
    }
    if let Some(pre) = pre {
        for identifier in pre.split('.') {
            if !is_alphanumeric_identifier(identifier) {
                return Err(
                    "every pre-release identifier must be ASCII letters, digits or '-'".to_owned(),
                );
            }
            if identifier.chars().all(|c| c.is_ascii_digit()) && !is_numeric_identifier(identifier)
            {
                return Err(
                    "a numeric pre-release identifier must not have a leading zero".to_owned(),
                );
            }
        }
    }
    if let Some(build) = build {
        for identifier in build.split('.') {
            if !is_alphanumeric_identifier(identifier) {
                return Err(
                    "every build identifier must be ASCII letters, digits or '-'".to_owned(),
                );
            }
        }
    }
    Ok(())
}

/// A semantic-version numeric identifier: digits, and no leading zero unless the
/// whole of it is one.
fn is_numeric_identifier(value: &str) -> bool {
    !value.is_empty()
        && value.chars().all(|c| c.is_ascii_digit())
        && (value.len() == 1 || !value.starts_with('0'))
}

/// A semantic-version metadata identifier: non-empty, ASCII letters, digits and
/// `-`. A second `+` fails here, which is what keeps `1.2.3+one+two` out.
fn is_alphanumeric_identifier(value: &str) -> bool {
    !value.is_empty() && value.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// The only status `/healthz` reports: a process that could not answer serves
/// nothing at all, so "not ok" is unrepresentable rather than unhandled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HealthStatus {
    /// The process is serving.
    Ok,
}

/// A successful response: the schema-version preamble plus the payload.
///
/// The payload is flattened, so `{"api_version": 2, ..., "runs": [...]}` is one
/// object rather than a nested envelope — the shape the existing v2 clients
/// already read.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Envelope<T> {
    /// The major API version, always [`API_VERSION`] when this crate serves it.
    // llmlint: ignore-block[invalid_states_unrepresentable] this type parses as well as serves, and a version it does not know must survive being read to be named in the refusal.
    pub api_version: u32,
    /// The payload's telemetry schema version, always [`TELEMETRY_SCHEMA_VERSION`]
    /// when this crate serves it.
    pub telemetry_schema_version: u32,
    // llmlint: ignore-end[invalid_states_unrepresentable]
    /// When the server read the state this payload describes, as RFC 3339.
    // llmlint: ignore[invalid_states_unrepresentable] a date-time type re-renders the instant, and the fixtures pin this envelope byte for byte.
    pub observed_at: String,
    /// The endpoint's own payload, sourced from the onepipeline SDK.
    #[serde(flatten)]
    pub payload: T,
}

/// A failed response. Every route serves this shape on every non-2xx status.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorEnvelope {
    /// The machine-readable code and the human-readable message.
    pub error: ErrorBody,
}

/// The body of an [`ErrorEnvelope`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorBody {
    /// A stable code a client can branch on, e.g. `run_not_found`.
    // llmlint: ignore[invalid_states_unrepresentable] [`ApiError`] is the enum tying a code to its status; this is the wire form, where a code a newer server introduced must survive parsing.
    pub code: String,
    /// A message safe to show a user: never a path or record contents.
    pub message: String,
}

/// The closed `event:` vocabulary `GET /api/v2/events` names its frames with.
///
/// Closed because a client dispatches on it: an event name it does not know is
/// a frame it silently drops, so a name added here has to be added there too.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SseEvent {
    /// The run list, as it stands right now. The first frame of every
    /// connection, so a reconnecting client never sits on state it missed.
    #[serde(rename = "snapshot")]
    Snapshot,
    /// One run's recorded state moved; the client refetches its detail.
    #[serde(rename = "run.changed")]
    RunChanged,
    /// One watched run's transcripts moved.
    #[serde(rename = "conversation.changed")]
    ConversationChanged,
    /// A watched run reported from *inside* a turn: `oneagentgraph` publishes a
    /// bounded tool summary as the turn runs rather than when it is done, so
    /// there is something in flight to say.
    #[serde(rename = "activity.changed")]
    ActivityChanged,
    /// A run left the runs root; the client stops polling it.
    #[serde(rename = "run.removed")]
    RunRemoved,
}

impl SseEvent {
    /// The name this event is written as in an SSE `event:` line.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Snapshot => "snapshot",
            Self::RunChanged => "run.changed",
            Self::ConversationChanged => "conversation.changed",
            Self::ActivityChanged => "activity.changed",
            Self::RunRemoved => "run.removed",
        }
    }
}

/// One frame of `GET /api/v2/events`.
///
/// The first frame of every connection is a fresh snapshot, so a client that
/// reconnects never has to reconcile against state it missed. `data` is a bare
/// [`Value`] because only the snapshot carries an [`Envelope`]: an invalidation
/// names the run that moved and nothing else, so the client refetches rather
/// than reconciling a second copy of the state model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EventFrame {
    /// The server-issued cursor, monotonically increasing from zero within a
    /// connection; a client resumes with it as `Last-Event-ID`.
    pub id: u64,
    /// Which kind of frame this is.
    pub event: SseEvent,
    /// The frame's payload.
    pub data: Value,
}

/// The query of `GET /api/v2/runs/{run}/transcript`: the one node asked for.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TranscriptQuery {
    /// The node, or every node with a record.
    pub node: Option<NodeId>,
}

/// The body of `POST /api/v2/runs/{run}/stop`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StopRequest {
    /// Stop a run another session owns, naming the owner. Omitted, `false`.
    #[serde(default)]
    pub force: bool,
}

/// The body of `POST /api/human-items/{id}/answer`.
///
/// The answer alone: the actor is the acting session, never the body's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HumanItemAnswerRequest {
    /// The picked choice's id, or none.
    // llmlint: ignore[invalid_states_unrepresentable] the engine's `HumanItemAction::Answer` declares flat optional `choice` and `text`, and its `apply` refuses an answer naming neither, a blank text or a choice the question does not offer in its own words; a type here that refused first would restate the engine's rule in this crate's words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub choice: Option<String>,
    /// The person's own words, or none.
    // llmlint: ignore[invalid_states_unrepresentable] as `choice` above: the rule over the pair is the engine's, stated at its `apply`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// The body of `POST /api/human-items/answers`: the engine's own batch entries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HumanItemAnswersRequest {
    /// One entry per item; `HumanItems::answer_batch` refuses a malformed list.
    pub answers: Vec<onepipeline::human_items::HumanItemBatchAnswer>,
}

/// The body of `POST /api/human-items/{id}/complete`: nothing.
///
/// Completion takes no approval, board copy or key — a design review completes
/// with the reference the item stored when it was raised.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HumanItemCompleteRequest {}

/// The body of `POST /api/human-items/{id}/dismiss`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HumanItemDismissRequest {
    /// Why. Absent, `null` or blank is no reason, as the engine reads it.
    #[serde(default)]
    pub reason: Option<String>,
}

/// The body of `POST /api/human-items/{id}/reopen`: nothing.
///
/// A reopen takes no actor and no reason; an approval it takes back is undone
/// by the configured adapter's own undo, which the item names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HumanItemReopenRequest {}

/// The body of `POST /api/human-items/{id}/note`.
///
/// The note alone: a completed item's comment or a dismissed item's reason,
/// replacing the stored one. The actor is the server's, never the body's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HumanItemNoteRequest {
    /// The note. Blank once trimmed is the engine's refusal.
    // llmlint: ignore[invalid_states_unrepresentable] the engine's `HumanItemAction::Note` declares its text a `String` and its own decoder and `apply` refuse a blank one in their own words; a type here that refused first would restate the engine's rule in this crate's words.
    pub text: String,
}

/// Which runs `POST /api/v2/shutdown` acts on.
///
/// The host is the only scope this API accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ShutdownScope {
    /// Every run under the runs root, whoever owns it.
    Host,
}

/// The body of `POST /api/v2/shutdown`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShutdownRequest {
    /// Which runs. Required: a shutdown that named none is refused before
    /// anything is signalled, as the engine's own verb refuses one.
    pub scope: ShutdownScope,
    /// How long, in integer seconds, to allow dispatches to end themselves.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grace: Option<u64>,
    /// Skip the interrupt and wait. Omitted, false.
    #[serde(default)]
    pub force: bool,
}

/// A validated qualified project id: `<source>:<native>`.
///
/// The source is one of onetaskgraph's, under [`SOURCE_GRAMMAR`](Self::SOURCE_GRAMMAR),
/// and the native id is a non-empty bare token carrying no separator — the
/// same characters a run id may. Constructed only through [`TryFrom<&str>`], on
/// the same terms every other `{...}` a route interpolates is: the wire carries
/// it path-encoded, the router decodes it, and this is what the decoded segment
/// has to be before it is compared against any group.
///
/// The grammar is quoted from `docs/contract.md`, which quotes it from the
/// decision that fixed this route. onetaskgraph is no direct dependency of this
/// crate: it arrives only transitively, as the store the linked engine compiles
/// in, so there is no declaration here to import. The contract text is the one
/// source, and `tests/contract.rs` holds this copy to it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ProjectId(String);

impl ProjectId {
    /// The separator between the source and the native id.
    pub const SEPARATOR: char = ':';

    /// The grammar a source name is held to, as the contract spells it.
    pub const SOURCE_GRAMMAR: &'static str = "^[a-z0-9][a-z0-9-]*$";

    /// The id as the engine records it on a launch and a summary.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<&str> for ProjectId {
    type Error = ApiError;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        let Some((source, native)) = value.split_once(Self::SEPARATOR) else {
            return Err(ApiError::InvalidProjectId(
                "must be <source>:<native>".to_owned(),
            ));
        };
        let source_ok = source
            .chars()
            .next()
            .is_some_and(|first| first.is_ascii_lowercase() || first.is_ascii_digit())
            && source
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
        if !source_ok {
            return Err(ApiError::InvalidProjectId(format!(
                "the source must match {}",
                Self::SOURCE_GRAMMAR
            )));
        }
        if native.contains(Self::SEPARATOR) {
            return Err(ApiError::InvalidProjectId(
                "the native id must not carry a second ':'".to_owned(),
            ));
        }
        check_identifier(native)
            .map_err(|reason| ApiError::InvalidProjectId(format!("the native id {reason}")))?;
        Ok(Self(value.to_owned()))
    }
}

impl TryFrom<String> for ProjectId {
    type Error = ApiError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::try_from(value.as_str())
    }
}

impl From<ProjectId> for String {
    fn from(value: ProjectId) -> Self {
        value.0
    }
}

impl fmt::Display for ProjectId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The query of `GET /api/v2/runs`.
///
/// `docs/contract.md` names no query on this route. These three are the paging
/// and filtering surface the copied frontend already reads, kept here so the
/// server's answer is bounded whatever a caller asks for; see AGENTS.md for the
/// amendment they are proposed under.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RunsQuery {
    /// A page of the whole list, in the order most recent activity leads.
    Page(RunsPage),
    /// The runs this request **named**, and no others.
    ///
    /// A variant rather than a field beside the paging, because the two are
    /// answers to different questions and each one's fields mean nothing to the
    /// other: a selection answers exactly the runs named, with no cursor and no
    /// settled filter. Carried together they would be a request whose halves
    /// disagree about what was asked, and something would have to decide which
    /// half won — silently, on every request that sent both.
    Selected(RunSelection),
}

impl Default for RunsQuery {
    fn default() -> Self {
        Self::Page(RunsPage::default())
    }
}

impl RunsQuery {
    /// The page this query asks for, or `None` when it names runs instead.
    #[must_use]
    pub fn paging(&self) -> Option<&RunsPage> {
        match self {
            Self::Page(page) => Some(page),
            Self::Selected(_) => None,
        }
    }

    /// The runs this query named, or `None` when it asks for a page.
    #[must_use]
    pub fn selection(&self) -> Option<&RunSelection> {
        match self {
            Self::Selected(selection) => Some(selection),
            Self::Page(_) => None,
        }
    }
}

/// Which page of the run list to serve.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct RunsPage {
    /// Whether to list runs whose graph has completed. Off by default: the list
    /// is a supervision surface, and finished work is not what needs attention.
    #[serde(default)]
    pub include_settled: bool,
    /// How many rows to serve.
    #[serde(default)]
    pub limit: PageLimit,
    /// The `next_cursor` of the previous page; the list resumes after it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<RunId>,
}

impl RunsPage {
    /// The page size this query actually gets: never zero, never unbounded.
    #[must_use]
    pub fn size(&self) -> usize {
        self.limit.get()
    }
}

/// A named-run selection: which runs `GET /api/v2/runs` answers about, rather
/// than which page of them.
///
/// On the **existing** route rather than a new one, because the ordering rule a
/// row is served in has to live in one place — a second route would be a second
/// copy of it to drift. It answers the same row shape in the same order.
///
/// **Comma-separated, with no escaping rule.** A run id on this wire is already
/// validated as a bare name — ASCII letters, digits, `-`, `_` and `.` — so a
/// comma cannot occur inside one and there is nothing to escape.
///
/// Bounded by [`RUNS_PAGE_LIMIT`], the same maximum a page is clamped to, and a
/// larger selection is **refused** rather than truncated: a caller that named
/// sixty runs and was served fifty has no way to tell which ten it did not
/// learn about, where a refusal says so.
///
/// Repeats are dropped, first mention winning, so a selection answers one row
/// per run named. The bound is checked against what was *asked for* rather than
/// against what survives that: sixty names is a request for sixty runs however
/// many of them are the same one.
///
/// Constructed only through [`RunSelection::parse`] or [`TryFrom<Vec<RunId>>`],
/// so a selection this server would not serve cannot be built and then read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Vec<RunId>", into = "Vec<RunId>")]
pub struct RunSelection(Vec<RunId>);

impl RunSelection {
    /// What separates two run ids in the query string.
    pub const SEPARATOR: char = ',';

    /// The selection `?select=` names, or the contract's refusal of what was
    /// sent.
    ///
    /// # Errors
    ///
    /// [`ApiError::InvalidRunId`] for a name that is not a usable run id, and
    /// [`ApiError::InvalidRequest`] for a selection naming nothing at all or
    /// more runs than a page serves.
    pub fn parse(raw: &str) -> Result<Self, ApiError> {
        // `?select=` with nothing after it is a caller asking about no runs, not
        // a caller naming a run whose id happens to be empty — and the two are
        // told apart here, because the second reading answers "invalid run id:
        // must not be empty" to somebody who wrote no id at all.
        if raw.is_empty() {
            return Err(Self::names_nothing());
        }
        let named: Vec<RunId> = raw
            .split(Self::SEPARATOR)
            .map(RunId::try_from)
            .collect::<Result<_, _>>()?;
        Self::try_from(named)
    }

    /// The refusal a selection naming no run at all is answered with.
    ///
    /// One wording for the two ways in — the query string, and a deserialized
    /// [`RunsQuery`] — because a caller has no way to tell which of them it
    /// crossed.
    fn names_nothing() -> ApiError {
        ApiError::InvalidRequest("select names no run; leave it off to list every run".to_owned())
    }

    /// The runs named, in the order they were named, each once.
    #[must_use]
    pub fn named(&self) -> &[RunId] {
        &self.0
    }
}

impl TryFrom<Vec<RunId>> for RunSelection {
    type Error = ApiError;

    fn try_from(named: Vec<RunId>) -> Result<Self, Self::Error> {
        if named.is_empty() {
            return Err(Self::names_nothing());
        }
        if named.len() > RUNS_PAGE_LIMIT {
            return Err(ApiError::InvalidRequest(format!(
                "select names {} runs, and this route serves at most {RUNS_PAGE_LIMIT}",
                named.len()
            )));
        }
        let mut once: Vec<RunId> = Vec::with_capacity(named.len());
        for run in named {
            if !once.contains(&run) {
                once.push(run);
            }
        }
        Ok(Self(once))
    }
}

impl From<RunSelection> for Vec<RunId> {
    fn from(selection: RunSelection) -> Self {
        selection.0
    }
}

/// A run-list page size: never zero, never more than [`RUNS_PAGE_LIMIT`].
///
/// A bare `usize` would let a query carry a page size the server never serves,
/// leaving whoever reads `limit` next as the only thing between a caller and an
/// unbounded read. Constructed only by clamping, so the bound is the type's and
/// an out-of-range `?limit=` is still answered with a page rather than refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "usize", into = "usize")]
pub struct PageLimit(usize);

impl PageLimit {
    /// The page size a caller asking for `requested` rows actually gets.
    #[must_use]
    pub fn clamping(requested: usize) -> Self {
        Self(requested.clamp(1, RUNS_PAGE_LIMIT))
    }

    /// How many rows this page serves.
    #[must_use]
    pub fn get(self) -> usize {
        self.0
    }
}

impl Default for PageLimit {
    fn default() -> Self {
        Self(RUNS_PAGE_LIMIT)
    }
}

impl From<usize> for PageLimit {
    fn from(requested: usize) -> Self {
        Self::clamping(requested)
    }
}

impl From<PageLimit> for usize {
    fn from(limit: PageLimit) -> Self {
        limit.0
    }
}

/// The query of `GET /api/v2/events`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct EventsQuery {
    /// Watch one run rather than the whole root. Only a watched run's
    /// transcripts are polled — each poll is a separate read, affordable for one
    /// detail view and not for every run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_id: Option<RunId>,
    /// Continue the cursor sequence from a frame this process already issued.
    ///
    /// It only continues the numbering: the connection still opens with a fresh
    /// snapshot, because no event history is retained to replay from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<u64>,
    /// Which events this connection is watching for; see [`FilterSpec`].
    ///
    /// The stream *invalidates* rather than restating state, so a filter here
    /// decides which movements are worth announcing: a run whose only new
    /// records the filter excludes has not moved as far as this connection is
    /// concerned, and its subscriber is not woken to refetch a detail that would
    /// come back unchanged. What the connection then refetches is filtered by
    /// the same spec on the detail route, which is what keeps the two agreeing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter: Option<FilterSpec>,
}

/// The query of `GET /api/v2/runs/{run}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunQuery {
    /// Whether to serve the run's transcripts.
    ///
    /// Defaults to `true`. Opting out is a size lever, not a schema change: the
    /// `conversations` field stays present and required, just empty, for a
    /// client that reads the timeline instead of refetching every transcript.
    #[serde(default = "yes")]
    pub include_conversations: bool,
    /// Which events this reading carries; see [`FilterSpec`].
    ///
    /// It shapes the response and never the run: the node statuses, settlements
    /// and counts a detail carries are folded from the whole journal whatever
    /// this says, and what it narrows is the records served beside them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter: Option<FilterSpec>,
}

fn yes() -> bool {
    true
}

/// The query of `GET /api/v2/runs/{run}/timeline`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimelineQuery {
    /// Which items to serve.
    #[serde(flatten)]
    pub scope: TimelineScope,
    /// Which events the served spans carry; see [`FilterSpec`].
    ///
    /// A span's own bounds and status are what the run recorded and are never
    /// narrowed — a filter that could hide a node from its own timeline would be
    /// a reader's attention deciding what the run did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter: Option<FilterSpec>,
}

/// A span's id as a timeline names it, as `?span=` carries it: not a path
/// segment, because the engine names spans with `.` and `:` freely, but bounded
/// and free of control characters.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SpanId(String);

impl SpanId {
    /// The id as served.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<&str> for SpanId {
    type Error = ApiError;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        if value.is_empty() || value.len() > 1024 || value.chars().any(char::is_control) {
            return Err(ApiError::InvalidRequest(
                "span must be 1 to 1024 bytes with no control character".to_owned(),
            ));
        }
        Ok(Self(value.to_owned()))
    }
}

impl fmt::Display for SpanId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Where a page of rows resumes: strictly older than this row, so an append
/// between pages neither repeats nor skips one. Opaque on the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct PageCursor {
    /// The row's epoch milliseconds.
    pub at: i128,
    /// The row's place in the journal.
    pub order: u64,
}

impl PageCursor {
    /// The cursor as the wire spells it.
    #[must_use]
    pub fn encode(self) -> String {
        format!("{}.{}", self.at, self.order)
    }
}

impl TryFrom<&str> for PageCursor {
    type Error = ApiError;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        let refused =
            || ApiError::InvalidRequest(format!("cursor {value:?} is not one this server issued"));
        let (at, order) = value.split_once('.').ok_or_else(refused)?;
        Ok(Self {
            at: at.parse().map_err(|_| refused())?,
            order: order.parse().map_err(|_| refused())?,
        })
    }
}

/// Which rows a page of `GET .../timeline/events` reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PageOwner {
    /// The run's own spans.
    Run,
    /// One node's span on the run timeline.
    RunNode(NodeId),
    /// One node's own timeline.
    Node(NodeId),
}

/// The validated query of `GET .../timeline/events`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimelineEventsQuery {
    /// Whose rows.
    pub owner: PageOwner,
    /// One span of them, whose whole fields the answer then adds.
    pub span: Option<SpanId>,
    /// Older than this row, or the newest page.
    pub cursor: Option<PageCursor>,
    /// Rows at or after this instant, epoch milliseconds.
    pub from: Option<i128>,
    /// Rows at or before this instant, epoch milliseconds.
    pub to: Option<i128>,
    /// Which rows, as `?filter=` elsewhere.
    pub filter: Option<FilterSpec>,
    /// How many rows at most.
    pub limit: EventsPageLimit,
}

/// How many rows a page of `GET .../timeline/events` holds: at least one and at
/// most [`TIMELINE_EVENTS_PAGE_MAX`], so a caller that skips the HTTP parser
/// cannot ask for an empty or unbounded page either.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EventsPageLimit(usize);

impl EventsPageLimit {
    /// How many rows this page holds.
    #[must_use]
    pub fn get(self) -> usize {
        self.0
    }
}

impl Default for EventsPageLimit {
    fn default() -> Self {
        Self(TIMELINE_EVENTS_PAGE)
    }
}

impl TryFrom<usize> for EventsPageLimit {
    type Error = ApiError;

    fn try_from(requested: usize) -> Result<Self, Self::Error> {
        if requested == 0 || requested > TIMELINE_EVENTS_PAGE_MAX {
            return Err(ApiError::InvalidRequest(format!(
                "limit must be between 1 and {TIMELINE_EVENTS_PAGE_MAX}"
            )));
        }
        Ok(Self(requested))
    }
}

/// What a timeline request is scoped to.
///
/// `scope` selects the variant and `node` belongs to exactly one of them, so
/// `scope=node` with no node — and `scope=run` with one — are both
/// unrepresentable rather than validated after the fact.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "scope", rename_all = "lowercase")]
pub enum TimelineScope {
    /// `?scope=run` — the run's own items.
    Run,
    /// `?scope=node&node=ID` — one node's items.
    Node {
        /// The node whose timeline to serve.
        node: NodeId,
    },
}

/// Declare a validated identifier newtype: the path- and query-segment trust
/// boundary every route's `{...}` placeholder crosses.
macro_rules! identifier {
    ($name:ident, $what:literal, $invalid:ident) => {
        #[doc = concat!("A validated ", $what, ".")]
        ///
        /// Constructed only through [`TryFrom<&str>`], which rejects anything
        /// that is not a bare path segment — so an identifier can never carry a
        /// separator or a traversal into whatever storage the server reads.
        #[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(try_from = "String", into = "String")]
        pub struct $name(String);

        impl $name {
            /// The identifier as it appears in the URL.
            #[must_use]
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl TryFrom<&str> for $name {
            type Error = ApiError;

            fn try_from(value: &str) -> Result<Self, Self::Error> {
                match check_identifier(value) {
                    Ok(()) => Ok(Self(value.to_owned())),
                    Err(reason) => Err(ApiError::$invalid(reason)),
                }
            }
        }

        impl TryFrom<String> for $name {
            type Error = ApiError;

            fn try_from(value: String) -> Result<Self, Self::Error> {
                Self::try_from(value.as_str())
            }
        }

        impl From<$name> for String {
            fn from(value: $name) -> Self {
                value.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

identifier!(RunId, "run identifier", InvalidRunId);
identifier!(NodeId, "node identifier", InvalidNodeId);
identifier!(
    ConversationId,
    "conversation identifier",
    InvalidConversationId
);
identifier!(ArtifactId, "artifact identifier", InvalidArtifactId);
identifier!(FileChangeId, "file-change identifier", InvalidFileChangeId);
identifier!(DispatchId, "dispatch identifier", InvalidDispatchId);
identifier!(HumanItemId, "human-item identifier", InvalidHumanItemId);

impl FileChangeId {
    /// The change recorded as event `index` of the invocation `history_id`, each
    /// unique to the store it is in, so a reader treats the id as opaque.
    pub(crate) fn of(history_id: &str, index: u64) -> String {
        format!("{history_id}.{index}")
    }

    /// The invocation and the event index this names, or `None` for an id no
    /// change was ever served under.
    pub(crate) fn event(&self) -> Option<(&str, u64)> {
        let (invocation, index) = self.0.rsplit_once('.')?;
        Some((invocation, index.parse().ok()?))
    }
}

/// The wire's closed reference vocabulary: what the record a reference sits on
/// points at.
///
/// A closed set rather than the producing library's own string, because it
/// decides two things that must never disagree — the word served beside the
/// reference, and *where* `payload::artifact` reads that artifact's bytes from.
/// The browser client declares the same set as `timelineReferenceKindSchema`,
/// and `tests/contract.rs` reconciles the two.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReferenceKind {
    /// A recorded transcript, served by the conversation route.
    Conversation,
    /// A log the producing library stored beside the run.
    GateLog,
    /// The report a settled member left, which the run keeps its own copy of.
    WorkerReport,
    /// A session in the oneharness history store.
    OneharnessSession,
    /// A change request on the host.
    Pr,
    /// A refused edit's complete refusal, which the engine kept beside the run.
    Refusal,
}

impl ReferenceKind {
    /// Every word the vocabulary holds, in the order the contract lists them.
    ///
    /// The list is what the drift gate reads: a variant added here without being
    /// added to the client's own copy fails that gate rather than reaching a
    /// reader as a word their model rejects.
    pub const ALL: [Self; 6] = [
        Self::Conversation,
        Self::GateLog,
        Self::WorkerReport,
        Self::OneharnessSession,
        Self::Pr,
        Self::Refusal,
    ];

    /// The producing library's own word for an artifact, read onto this
    /// vocabulary. Anything unrecognized is a log, which is what the producing
    /// libraries store.
    #[must_use]
    pub fn of(kind: &str) -> Self {
        match kind {
            "conversation" => Self::Conversation,
            "worker_report" | "report" => Self::WorkerReport,
            "oneharness_session" | "session" => Self::OneharnessSession,
            "pr" => Self::Pr,
            "edit-rejected-full-reason" => Self::Refusal,
            _ => Self::GateLog,
        }
    }

    /// The word the wire carries for it.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Conversation => "conversation",
            Self::GateLog => "gate_log",
            Self::WorkerReport => "worker_report",
            Self::OneharnessSession => "oneharness_session",
            Self::Pr => "pr",
            Self::Refusal => "refusal",
        }
    }
}

/// One directory or file name a producer's payload named, checked before
/// anything joins it to a path.
///
/// The other trust boundary this crate has. An identifier above crosses it from
/// a request; this one crosses it from a *record* — the `history_project` and
/// `history_session` an `oneharness-session` event names, which together locate
/// a transcript inside the oneharness history store on this host. A record is
/// external input exactly as a URL is: the producing library promises a bare
/// name, and a payload that carries anything else is refused rather than joined,
/// because joining it is how a read surface is made to open a file nobody asked
/// for.
///
/// Constructed only through [`TryFrom<&str>`], so a `String` read off a payload
/// cannot reach a `Path::join` without having passed through here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathSegment(String);

impl PathSegment {
    /// The name, as the store holds it.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<&str> for PathSegment {
    type Error = String;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        check_segment(value, SEGMENT_MAX_LEN)?;
        Ok(Self(value.to_owned()))
    }
}

/// The directory a producer's record *named* as its store, held to the shape the
/// producer publishes one in.
///
/// The other half of the [`PathSegment`] boundary. `oneagentgraph` publishes a
/// history pointer **only** for a file already in oneharness's own layout: an
/// absolute path, with no component that climbs. Checked here rather than taken
/// on the producer's word, because a relative store resolves against whatever
/// directory this process happens to be serving from and a `..` inside one is
/// the same traversal a bare name is checked for.
///
/// **It certifies how a record spelled a path and nothing about this host.** The
/// name is still only what a record claimed: the directory may not exist, may
/// hold no store, and every component of it may be a symlink onto somewhere
/// else. Nothing may open a file on the strength of this type — a path earns
/// that only from [`StoreRoot::confine`], which is why this one is named for the
/// claim rather than for a root. It is deliberately the type that reads no
/// filesystem: the store a record names *no* store for is oneharness's own
/// default, which never passes through here, so a host-level check made here
/// would be one the store most records resolve to never takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamedStore(String);

impl NamedStore {
    /// The directory, as the record named it.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<&str> for NamedStore {
    type Error = String;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        let path = Path::new(value);
        if !path.is_absolute() {
            return Err("must be an absolute path".to_owned());
        }
        if path
            .components()
            .any(|part| matches!(part, Component::ParentDir | Component::CurDir))
        {
            return Err("must have no component that climbs".to_owned());
        }
        Ok(Self(value.to_owned()))
    }
}

/// A history store this process has read, as this host really holds it.
///
/// The trusted root, and the only thing in this crate that lets a file outside
/// the runs root be opened. It exists only once [`fs::canonicalize`] has
/// resolved the directory — the rule [`crate::cli::RunsRoot`] already follows for
/// the runs root — so what it holds is where the kernel actually arrives, with
/// every symlink, `.` and `..` along the way already resolved.
///
/// Canonical rather than lexical because of what stands between a pointer and a
/// file: oneharness's own reader joins the project directory and the session
/// file a pointer names onto the store, and either component can be a symlink
/// planted by anything that can write into the store. A check on how a
/// path is *spelled* says nothing about where opening it lands, so the proof is
/// made against the resolved path on both sides or it is not a proof.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreRoot(PathBuf);

impl StoreRoot {
    /// The store at `dir`, or `None` when this host holds no directory there.
    ///
    /// Resolved and then *looked up*, so the type cannot be inhabited by a path
    /// that is merely spelled well — a file, or a name nothing answers to, is
    /// not a root anything may be confined to. A store that is not there is an
    /// artifact with no readable bytes, which is the answer a pointer at a store
    /// this host does not hold has always had.
    ///
    /// Never opened: a session is reached by the project and file its pointer
    /// names, and the store around it — a host's whole history — is not this
    /// reader's to open, let alone list.
    #[must_use]
    pub fn read(dir: &Path) -> Option<Self> {
        let resolved = fs::canonicalize(dir).ok()?;
        fs::metadata(&resolved)
            .ok()?
            .is_dir()
            .then_some(Self(resolved))
    }

    /// Where `path` — a path the store's own reader produced from this root —
    /// really lands, which is what decides whether it may be opened.
    #[must_use]
    pub fn confine(&self, path: &Path) -> Confined {
        match fs::canonicalize(path) {
            Ok(resolved) if resolved.starts_with(&self.0) => {
                Confined::Under(ConfinedPath(resolved))
            }
            Ok(_) => Confined::Escaped,
            Err(_) => Confined::Missing,
        }
    }
}

/// A path [`StoreRoot::confine`] resolved and found beneath its store.
///
/// The proof, rather than a note that one was taken: the field is private, so
/// `confine` is the only code in the crate that can fill it and no caller
/// anywhere can hand a reader an unchecked path wearing this type. That is the
/// whole reason it exists instead of a bare `PathBuf` — a guarantee a caller can
/// forge is worse than none, because the next reader is entitled to trust it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfinedPath(PathBuf);

impl ConfinedPath {
    /// Where the path really lands, which is the one to open.
    #[must_use]
    pub fn as_path(&self) -> &Path {
        &self.0
    }
}

/// What a [`StoreRoot`] made of a path named beneath it.
///
/// Three answers and not two, because "there is nothing there" and "there is
/// something there and it is not yours" are different facts about the host and
/// only one of them is worth an operator's attention. Both are the same `404` to
/// a reader — the contract answers an artifact whose bytes this server will not
/// serve one way — so the distinction is kept here, where the caller can log the
/// refusal it must never put on the wire.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Confined {
    /// It lands beneath the store, and this is where. Opening *this* path rather
    /// than the one it came from is the point: it holds no symlink left for the
    /// open itself to follow back out.
    Under(ConfinedPath),
    /// It lands outside the store that named it. Nothing may open it, and
    /// nothing may say on the wire where it went.
    Escaped,
    /// It lands nowhere this process can resolve — the name is a dangling link,
    /// a loop, or a file that went away between being listed and being read.
    /// Not a refusal: a refusal is a statement about a path that resolved, and
    /// this one did not.
    Missing,
}

/// The longest identifier any route accepts.
///
/// A bound rather than a limit anyone will meet: it exists so an unbounded
/// query string cannot become an unbounded allocation or log line.
const IDENTIFIER_MAX_LEN: usize = 128;

/// The longest name a checked path segment may carry.
///
/// Looser than an identifier because it bounds a *file name* rather than a URL
/// segment: oneharness composes a session name out of a member's own name, a
/// timestamp and a pid, and nothing upstream caps the first. 255 is what the
/// file systems underneath this hold a single component to, so a longer name
/// names no file anywhere and there is nothing to gain by joining it.
const SEGMENT_MAX_LEN: usize = 255;

/// Why `value` is not a usable identifier, or `Ok(())` when it is.
fn check_identifier(value: &str) -> Result<(), String> {
    check_segment(value, IDENTIFIER_MAX_LEN)
}

/// Why `value` is not a bare name, or `Ok(())` when it is.
///
/// One rule, two bounds. The character set is the whole of what makes a value
/// safe to join: no separator on any platform, no drive letter, no wildcard, no
/// NUL — and a leading `.` refused, which also refuses `.`, `..`, and the dot
/// files a store keeps its own index in.
fn check_segment(value: &str, max_len: usize) -> Result<(), String> {
    if value.is_empty() {
        return Err("must not be empty".to_owned());
    }
    if value.len() > max_len {
        return Err(format!("must be at most {max_len} characters"));
    }
    if !value
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        return Err("must use only ASCII letters, digits, '-', '_', and '.'".to_owned());
    }
    if value.starts_with('.') {
        return Err("must not start with '.'".to_owned());
    }
    Ok(())
}

/// How many emitted frames a subscription keeps for a reconnect to replay.
///
/// `docs/contract.md`'s bound: the latest frames, plus the cursor before the
/// oldest of them. A cursor older than that boundary is answered with a reset.
/// `tests/contract.rs` holds the contract's wording of it to this.
pub const RETAINED_FRAMES: usize = 4096;

/// How long a disconnected subscription keeps recording its changes before it
/// expires. A connected stream never expires, however quiet it is.
/// `tests/contract.rs` holds the contract's wording of it to this.
pub const DISCONNECTED_GRACE: std::time::Duration = std::time::Duration::from_secs(120);

/// A subscription's id: an opaque UUID this process minted.
///
/// Parsed rather than carried as text, so a path segment or a body field that
/// is not one is refused before any subscription is looked up by it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SubscriptionId(uuid::Uuid);

impl SubscriptionId {
    /// A fresh id.
    #[must_use]
    pub fn mint() -> Self {
        Self(uuid::Uuid::new_v4())
    }
}

impl TryFrom<&str> for SubscriptionId {
    type Error = ApiError;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        canonical_uuid(value).map(Self).ok_or_else(|| {
            ApiError::InvalidSubscription(format!("{value:?} is not a subscription id"))
        })
    }
}

impl fmt::Display for SubscriptionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.hyphenated().fmt(f)
    }
}

impl Serialize for SubscriptionId {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

/// A UUID written the one way this process writes one: lowercase and hyphenated.
///
/// One spelling only, so two strings naming the same subscription or epoch are
/// the same string — a cursor compared as text and a cursor compared as a UUID
/// cannot disagree.
fn canonical_uuid(value: &str) -> Option<uuid::Uuid> {
    let parsed = uuid::Uuid::try_parse(value).ok()?;
    (parsed.hyphenated().to_string() == value).then_some(parsed)
}

/// One position in a server's frame sequence: `<epoch UUID>:<sequence>`.
///
/// The epoch is chosen when the server starts, so a cursor names the process
/// that issued it, and the sequence increases across every frame and snapshot
/// boundary that process issues — with gaps, because other subscriptions take
/// numbers too.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct EventId {
    /// The issuing process's epoch.
    pub epoch: uuid::Uuid,
    /// The position in its sequence.
    pub seq: u64,
}

impl EventId {
    /// A fresh epoch, for a starting server.
    #[must_use]
    pub fn fresh_epoch() -> uuid::Uuid {
        uuid::Uuid::new_v4()
    }
}

impl TryFrom<&str> for EventId {
    type Error = ApiError;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        let refused = || ApiError::InvalidSubscription(format!("{value:?} is not an event id"));
        let (epoch, seq) = value.split_once(':').ok_or_else(refused)?;
        let epoch = canonical_uuid(epoch).ok_or_else(refused)?;
        // An unsigned decimal, written the one way: no sign, no leading zero.
        if seq.is_empty()
            || !seq.bytes().all(|byte| byte.is_ascii_digit())
            || (seq.len() > 1 && seq.starts_with('0'))
        {
            return Err(refused());
        }
        let seq = seq.parse::<u64>().map_err(|_| refused())?;
        Ok(Self { epoch, seq })
    }
}

impl fmt::Display for EventId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.epoch.hyphenated(), self.seq)
    }
}

impl Serialize for EventId {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

/// Which timeline a subscription's view reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ViewScope {
    /// The whole run (the Overall view).
    Run,
    /// One node's work (a node's timeline tab).
    Node(NodeId),
}

/// What one subscription shows besides the sidebar: nothing, or one visible
/// run view.
///
/// The Graph view selects `detail`, Overall `timeline` at run scope, a node's
/// timeline `timeline` at node scope, and Action items `human-items`. The
/// Host page and a page with no run open select `sidebar` alone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubscriptionView {
    /// The sidebar alone.
    Sidebar,
    /// The run's detail.
    Detail {
        /// The run.
        run_id: RunId,
        /// Which events the detail carries, under the detail route's grammar
        /// and default.
        filter: Option<FilterSpec>,
    },
    /// The run's timeline, with the detail beside it for the header and graph
    /// state already on screen.
    Timeline {
        /// The run.
        run_id: RunId,
        /// The run or one node.
        scope: ViewScope,
        /// Which events both carry.
        filter: Option<FilterSpec>,
    },
    // llmlint: ignore-block[code_lands_in_the_domain_that_owns_it] the subscription protocol is one closed contract, `docs/contract.md`'s, whose views this enum declares; the plan names this enum as what gains the view, and its selectors and records stay the engine's and `src/human_items.rs`'s.
    /// The host's human items: no run, and every item this filter selects.
    HumanItems {
        /// The selectors `GET /api/human-items` takes, with that route's
        /// meaning: the default selects every open item.
        filter: HumanItemFilter,
        /// The item whose detail the view carries beside the list.
        item: Option<HumanItemId>,
    },
    // llmlint: ignore-end[code_lands_in_the_domain_that_owns_it]
}

impl SubscriptionView {
    /// Read a view off a request body, refusing any member the contract does
    /// not name and any combination it does not allow.
    ///
    /// # Errors
    ///
    /// `400 invalid_subscription` for a malformed view: an unknown `type`, a
    /// missing or extra member, a `scope` other than `run` or `node`, a node scope
    /// naming no node or a run scope naming one, or a filter or id that does not
    /// parse — a human-item selector the engine's own `HumanItemFilter` does not
    /// declare, or a value its vocabulary does not hold, among them.
    pub fn parse(value: &Value) -> Result<Self, ApiError> {
        let refused = |why: &str| ApiError::InvalidSubscription(format!("the view {why}"));
        let object = value
            .as_object()
            .ok_or_else(|| refused("is not an object"))?;
        let allow = |members: &[&str]| -> Result<(), ApiError> {
            match object.keys().find(|key| !members.contains(&key.as_str())) {
                Some(extra) => Err(refused(&format!("takes no member {extra:?}"))),
                None => Ok(()),
            }
        };
        let text = |name: &str| -> Result<Option<&str>, ApiError> {
            match object.get(name) {
                None => Ok(None),
                Some(Value::String(text)) => Ok(Some(text.as_str())),
                Some(_) => Err(refused(&format!(
                    "names {name} as something other than a string"
                ))),
            }
        };
        let run_id = || -> Result<RunId, ApiError> {
            let run = text("run_id")?.ok_or_else(|| refused("names no run_id"))?;
            RunId::try_from(run).map_err(|error| refused(&error.to_string()))
        };
        let filter = || -> Result<Option<FilterSpec>, ApiError> {
            text("filter")?
                .map(|spec| FilterSpec::parse(spec).map_err(|error| refused(&error.to_string())))
                .transpose()
        };
        match text("type")? {
            Some("sidebar") => {
                allow(&["type"])?;
                Ok(Self::Sidebar)
            }
            Some("detail") => {
                allow(&["type", "run_id", "filter"])?;
                Ok(Self::Detail {
                    run_id: run_id()?,
                    filter: filter()?,
                })
            }
            Some("timeline") => {
                allow(&["type", "run_id", "scope", "node", "filter"])?;
                let scope = match (text("scope")?, text("node")?) {
                    (Some("run"), None) => ViewScope::Run,
                    (Some("node"), Some(node)) => ViewScope::Node(
                        NodeId::try_from(node).map_err(|error| refused(&error.to_string()))?,
                    ),
                    (Some("node"), None) => return Err(refused("scopes to a node and names none")),
                    (Some("run"), Some(_)) => {
                        return Err(refused("covers the whole run and names a node"))
                    }
                    _ => return Err(refused("names a scope other than run or node")),
                };
                Ok(Self::Timeline {
                    run_id: run_id()?,
                    scope,
                    filter: filter()?,
                })
            }
            Some("human-items") => {
                allow(&["type", "filter", "item"])?;
                Ok(Self::HumanItems {
                    filter: object
                        .get("filter")
                        .map(|filter| {
                            serde_json::from_value(filter.clone()).map_err(|error| {
                                refused(&format!("names a human-item filter that {error}"))
                            })
                        })
                        .transpose()?
                        .unwrap_or_default(),
                    item: text("item")?
                        .map(|item| {
                            HumanItemId::try_from(item).map_err(|error| refused(&error.to_string()))
                        })
                        .transpose()?,
                })
            }
            Some(other) => Err(refused(&format!("names an unknown type {other:?}"))),
            None => Err(refused("names no type")),
        }
    }

    /// The run this view reads, or `None` for a view of no run.
    #[must_use]
    pub fn run_id(&self) -> Option<&RunId> {
        match self {
            Self::Sidebar | Self::HumanItems { .. } => None,
            Self::Detail { run_id, .. } | Self::Timeline { run_id, .. } => Some(run_id),
        }
    }

    /// The view as it is served back: the same members, with the filter in its
    /// normalized spelling and omitted where none was asked for. A human-item
    /// filter that selects by nothing is the one no filter asks for.
    #[must_use]
    pub fn to_json(&self) -> Value {
        let filtered = |mut value: Value, filter: &Option<FilterSpec>| {
            if let Some(filter) = filter {
                value["filter"] = Value::String(filter.as_query_value());
            }
            value
        };
        match self {
            Self::Sidebar => serde_json::json!({ "type": "sidebar" }),
            Self::Detail { run_id, filter } => filtered(
                serde_json::json!({ "type": "detail", "run_id": run_id }),
                filter,
            ),
            Self::Timeline {
                run_id,
                scope: ViewScope::Run,
                filter,
            } => filtered(
                serde_json::json!({ "type": "timeline", "run_id": run_id, "scope": "run" }),
                filter,
            ),
            Self::Timeline {
                run_id,
                scope: ViewScope::Node(node),
                filter,
            } => filtered(
                serde_json::json!({ "type": "timeline", "run_id": run_id, "scope": "node", "node": node }),
                filter,
            ),
            Self::HumanItems { filter, item } => {
                let mut value = serde_json::json!({ "type": "human-items" });
                if *filter != HumanItemFilter::default() {
                    value["filter"] = serde_json::json!(filter);
                }
                if let Some(item) = item {
                    value["item"] = serde_json::json!(item);
                }
                value
            }
        }
    }
}

/// How a subscription comes to be: fresh, in place of another, or recreated
/// after the one a tab held was lost — the three a body can say, and never two
/// of them at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubscribeOrigin {
    /// A tab subscribing for the first time.
    Fresh,
    /// The subscription this one replaces, retired once this one is made.
    Replaces(SubscriptionId),
    /// The last frame applied, when recreating a subscription the server no
    /// longer has; answered with a reset rather than a snapshot.
    Resume(EventId),
}

/// The body of `POST /api/v2/subscriptions`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubscribeRequest {
    /// What the tab shows.
    pub view: SubscriptionView,
    /// Whether it is fresh, a replacement, or a recreation.
    pub origin: SubscribeOrigin,
}

impl SubscribeRequest {
    /// Read the body, refusing what the contract does not name.
    ///
    /// # Errors
    ///
    /// `400 invalid_subscription` for a body that is not JSON, names a member
    /// beside `view`, `replaces` and `resume`, carries both `replaces` and
    /// `resume`, or carries an id or a view that does not parse.
    pub fn parse(body: &str) -> Result<Self, ApiError> {
        let value: Value = serde_json::from_str(body).map_err(|error| {
            ApiError::InvalidSubscription(format!("the body is not JSON: {error}"))
        })?;
        let object = value
            .as_object()
            .ok_or_else(|| ApiError::InvalidSubscription("the body is not an object".to_owned()))?;
        if let Some(extra) = object
            .keys()
            .find(|key| !["view", "replaces", "resume"].contains(&key.as_str()))
        {
            return Err(ApiError::InvalidSubscription(format!(
                "the body takes no member {extra:?}"
            )));
        }
        let text = |name: &str| -> Result<Option<&str>, ApiError> {
            match object.get(name) {
                None => Ok(None),
                Some(Value::String(text)) => Ok(Some(text.as_str())),
                Some(_) => Err(ApiError::InvalidSubscription(format!(
                    "{name} is not a string"
                ))),
            }
        };
        let replaces = text("replaces")?
            .map(SubscriptionId::try_from)
            .transpose()?;
        let resume = text("resume")?.map(EventId::try_from).transpose()?;
        let origin = match (replaces, resume) {
            (None, None) => SubscribeOrigin::Fresh,
            (Some(replaced), None) => SubscribeOrigin::Replaces(replaced),
            (None, Some(resumed)) => SubscribeOrigin::Resume(resumed),
            (Some(_), Some(_)) => {
                return Err(ApiError::InvalidSubscription(
                    "replaces and resume are mutually exclusive".to_owned(),
                ))
            }
        };
        let view =
            SubscriptionView::parse(object.get("view").ok_or_else(|| {
                ApiError::InvalidSubscription("the body names no view".to_owned())
            })?)?;
        Ok(Self { view, origin })
    }
}
