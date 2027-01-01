# Engine dependency history

Historical reasons for engine upgrades. Run driving belongs to the pinned engine CLI;
this read API serves its records and channel verbs. Current pin constraints live in
[Cargo.toml](../Cargo.toml).

0.51.0 links the onetaskgraph store (`onetaskgraph-core` and its plugins)
where earlier releases spawned an `onetaskgraph` executable, so the driver an
adoption retains reads and projects a run's plan store in process. That family
arrives only through this line, pinned exactly by the engine, and this crate's
own source names none of it.
Its github-projects and linear plugins reach reqwest's native TLS, so a build
of this crate compiles OpenSSL from source through `openssl-src` and needs
`make` beside a C compiler — why visual-docs.yml's capture job installs it.

0.52.0 adds host-owned task templates: `start` resolves a `template_root` and
`require_rendered` (launch-config schema 12), holds the plan to them, and
retains both in the launch record. Adoption reloads no plan from the store and
runs no rendered-only check, so a CLI-driven run keeps what its launch
recorded, and nothing here reads either setting.

0.52.1 lands a change to an item the run's landed baseline
(`writeback-landed.json`) already holds through a targeted update naming only
the fields that changed, where 0.52.0 copied the project. A CLI-driven
run's driver is this line's copy of the engine, so it spends only on what
changed once this moves; this crate reads neither that file nor the
projection record.

0.53.0 delivers a manager's live note off the run's single writer: a note
waiting on a turn that takes it only as it ends no longer holds the run's
journal, so the turn's work and its member's heartbeat go on being recorded
and the run goes on reading as live. It also names, in a `checks-failed`
re-dispatch, the commit the node's branch is published at and requires new
commits on top of it, and adds `onepipeline status --no-providers` and
`watch --log PATH`, CLI shapes a host can allowlist, which nothing here
calls. 0.53.1 links the onetaskgraph release that gives a copied
project's tasks destination-scoped ids. A CLI-driven run is driven by this
line's copy of the engine, so it carries each of these once this moves;
`a_note_waiting_on_an_adopted_runs_held_turn_leaves_the_run_journalling_and_live`
holds the first through the pinned CLI driver and reply route.

0.53.2 has a closing driver finish the identity its maintenance sweep is on
and stop before the next, journalling the pass as cut short, and answers a
blocking decision about a node a committed retry or drop removed rather than
leaving it pending. 0.53.3 links the onetaskgraph release whose store answers
text, metadata and origin queries with GitHub's own search rather than reading
the whole board for each, and whose copies record where an item was copied to
and follow that link on every later copy. A CLI-driven run's driver is
this line's copy of the engine, so its sweep stops, its stale decisions clear
and its board checks and copies spend only on what they ask once this moves.
This crate serves the journal, the decisions and the results those write
through the linked SDK as it finds them, and names neither a board query nor a
copy.

0.54.0 links the onevcs release whose idle retirement pass records each
branch's verdict and reuses it while that branch's inputs are unchanged, reads
the remote's refs in bulk rather than one query per branch, and asks no
existence or ancestry question twice. A CLI-driven run's driver is this
line's copy of the engine, so its idle sweep re-derives only the verdicts
whose branches moved once this moves. The `branches-retired` record reads as
it did, since it never said how a verdict was reached, and this crate serves
it as the journal holds it. It also adds a stop guard that holds a session's
owed runs to a wake budget, a hook surface nothing here calls, and with it a
closure rule that does reach this crate: a run a 0.54 driver drove is owed
until it is closed — stopped, given a verdict whose `completion` is true, or
acknowledged — rather than once its graph completes. A CLI-driven run is
driven by this line's copy of the engine, so `GET /api/v2/unwatched` goes on
reporting it after its graph settles until one of those closes it; the route
forwards the verb's answer unfiltered. The Host surface can read that report;
the run header does not display it.

0.55.0 links oneagentgraph 0.5.4, onejudge 0.17.0 and oneharness-core 0.21.0,
whose streams carry what an agent *said* beside what it did: a turn's
`turn-activity` and its report's harness history now hold `message` and
`reasoning` entries under those kinds as well as tool calls and observations.
A conversation turn serves them as its `assistant` and `reasoning` rather
than as tool events (`src/payload.rs`, `Words`). It also journals
`concurrent-deferred` when a launch's cross-DAG dependency acknowledges the
holder it waits on, and its `watch` wakes on every planner surface and ends
with a `blocking` flag on its `returned` frame. Watching a run is an engine
CLI action, outside this API.

0.56.0 lets a repository's template layer extend the host's and replace only
the blocks it names, recording the layers it resolved through as a `chain` on
`templates::ResolvedTemplate`; this crate serves no template route and reads
no template. It links oneagentgraph 0.5.5, onejudge 0.17.1 and oneharness-core
0.24.0, whose history is indexed in dated pointer segments under `.index.d/`:
recording a run appends to its day's segment and reads no index and walks no
store, so a run this line's engine drives costs the same however much history
the host holds. The session artifact route resolves a session by its own
project and file and nothing else; `serves a recorded session without
reading an index or walking the history store` holds both halves under a
trace. `read_session_display` returns typed entries rather than JSON values,
so a harness session artifact is picked out as the `Record` entry whose
`history_id` it names — an in-flight run, which carries no such id, was never
one — and serialized as before. A CLI-driven run's driver is this line's
copy of the engine, so its templates resolve through those layers once this
moves.

0.57.0 links the onevcs 0.36 release whose publication opens every remote
lifecycle change request as a draft and watches its required checks under
every policy — `change-open` included, so red checks there are now a
`checks-failed` retry rather than an open change. A green `change-open` change
whose approvals are required stays a draft for its own user's review, and the
node settles `done` with the outcome `change-review-draft` and its change
request URL, which `graph.node_results` and the node's publication serve as
they serve a `change-open` settlement. That release journals `change-drafted`
with `kind: "awaiting-checks"`, `checks-settled` (`passed`, or
`passed-with-skipped`), `draft-lifted-early` and `draft-kept-for-review`, and
classifies each `change-check` into a `state` in which a skipped check is never
a passed one; timeline schema 11 serves each as a `review`, and
`a_green_change_kept_a_draft_for_review_is_served_done_with_its_change_request`
holds them. A CLI-driven run's driver is this line's copy of the engine,
so its publications follow that lifecycle once this moves.

0.57.1 changes only the engine's own tests. 0.57.2 links onetaskgraph 0.2.54,
whose `github-projects` store sends a board's text, metadata, project-name and
comment-activity searches in pages of twenty and sends a further page only
while the caller still needs rows, so a caller's limit bounds what is fetched
as well as what is returned; and 0.2.53, whose copy keeps a rendered
document's recorded body digest true of the rendering once it rewrites that
document's references. A CLI-driven run's driver is this line's copy of
the engine, so its board reads spend only on the pages their answer needs once
this moves. This crate names neither a board search nor a copy, and its
`onetaskgraph-*` requirements below move with this line so the lock links the
one copy of that family the engine pins.

0.57.3 links onevcs 0.37, which opens a session continuing a branch whose
moved base conflicts with it by leaving the merge in progress for the session
to conclude, and says so in an optional `conflict` on `session-opened` — the
unmerged `paths`, the `base_commit` merged in and the `branch_tip` before it —
with no new kind. The engine dispatches the worker into that session with a
merge-resolution criterion and raises `session-conflict` only once its
publication budget is spent. A CLI-driven run's driver is this line's
copy of the engine, so its conflicts go back to the worker once this moves.
This crate reads no conflict and serves the record as journalled;
`a_session_opened_on_a_conflicted_merge_is_served_as_the_engine_journalled_it`
holds that through the event, channel and timeline routes.

0.57.3 also makes a correlated verdict the ruling on the question it names,
whether the run is live or settled: `POST /api/v2/runs/{run}/channel/reply?correlation=C`
delivers it to that question's listener through the bus's binding on a
settled run too, answering the engine's `delivered` receipt, and never journals
it as the run's `completion-requested`, however its `completion` is spelled; a
correlation the run never raised is refused. The route's request and receipt
shapes are unchanged, and
`a_correlated_verdict_on_a_settled_run_reaches_its_listener_and_requests_no_completion`
holds it.

0.60.0 runs one plan across its home project and the member projects the home
names at `onetaskgraph.members`, each naming its home at
`onetaskgraph.member_of`, and links onetaskgraph 0.2.57, which carries that
membership, repository routing that files a task into the member project of
the source its repository routes to, and the Linear plugin's `status_mapping`.
A CLI-driven run's driver is this line's copy of the engine, so once this
moves it reads a plan across its home and member projects in different
sources, holds a dependency between two of them as one edge of one graph, and
writes each settlement back where its task lives: the task record of a
member's task names its own `source`, and the landed baseline names each
item's destination in that source.
`an_adopted_run_settles_a_plan_spanning_two_sources_where_each_task_lives`
holds that through the pinned CLI driver and read API. This crate reads no
membership, and its `onetaskgraph-*` requirements below move with this line.

Between 0.57.3 and 0.60.0 the engine journals `driver-exited`, a driver's
account of how it let go of a run, which the browser files under `lifecycle`
beside `driver-adopted`; reads an undriven run's ending off its run-end hook
verdict, so a run whose one human action is outstanding reads `PAUSED` where it
read `DRIVER DEAD` and a stopped one `ENDED stopped`, words `state` serves as
the engine spells them; and gives `drop` an optional `reason`, which the
browser's reply schema carries. A row's `state` is now read through
`views::standing_word_of`, the bounded twin of the fold's `liveness_word`, so
the row and the fold still give one word for one run.

0.60.1 reads a live, quiet driver as `PARKED` — a run that is driven, never one
nothing drives — which `RUN_LIVENESS_NOTHING_DRIVING` in the browser already
excludes, and requires nothing else of this crate. With it, `state` serves
`ended-failed` for a graph that converged with a node `failed` while its
`liveness` stays the driver's `DRIVER DEAD`;
`a_run_that_ended_is_served_as_ended_beside_its_driver_liveness` holds the
endings to the CLI, and `tests/contract.rs`'s
`a_row_read_from_the_summary_is_the_row_a_fold_produces` holds the row to the
fold over a failed, a stopped and a paused run.

0.60.1 also publishes a schema for every pipeline payload, registered under
`agent.pipeline.<kind>@2` in `payload::registry()` and named per kind by
`payload::schema_of`. Every pipeline record an e2e journey serves is held to
it once its server stops (`tests/support/journal_schema.rs`), so a fixture
written by hand cannot drift from what the engine journals. Holding them to it
showed `release-adopted` spells its next-dispatch delivery `next`, never
`deferred`.

0.60.2 lets a cancel or a retry interrupt a publication watch, so a
publication can settle `cancelled`, holds behind a live note only the
commands naming its node, and publishes an out-of-band landing under its
owning node's title. 0.60.3 links onevcs 0.40 and onetaskgraph 0.2.58, and
0.60.4 names a died dispatch's landing rather than its retired branch when its
work landed. This crate serves each as the engine renders or journals it, and
maps none of their words. A CLI-driven run's driver is this line's copy
of the engine, so it carries each of these once this moves; the dev-only
`onevcs` and `onetaskgraph-*` requirements move with it.

0.61.0 adds a lifecycle node's `publish: "preserve"`: at closeout its branch is
put on its identity's origin and it settles `done` as `preserved`, carrying
`branch`, `head` and `remote` and no `landing`. It also adds `telemetry RUN
--changes`, which this crate does not serve. Nothing here enumerates an
outcome, so the word is served as journalled, and a node's publication reads
`merged` only off a merge record or the `merged` outcome, so a kept branch is
never served as landed;
`a_node_its_plan_kept_is_served_done_with_its_branch_and_head_and_never_landed`
holds that through the run and results routes. It links onevcs 0.42, which the
dev-only `onevcs` requirement moves with.

0.61.1 links an engine that accepts a `reparent` of a waiting, unattested
`kind: human` approval and re-gates it behind its new prerequisites, clearing
its recorded wait; every other recorded node, and an `attest` followed by a
`reparent` of one approval in a single envelope, is still refused.
Replies posted through this API are applied by this copy of the engine;
no route or response changes.
`a_waiting_approval_reparented_onto_unfinished_work_is_no_longer_offered_for_attestation`
holds it through the reply, status and attest routes.

0.62.0 links an engine whose kept (`publish: "preserve"`) nodes may depend on
kept nodes and start from the branch their dependency kept: a kept node's
session opens on the branch its same-repository kept base dependency settled,
so a harness one spike builds is the start of every spike that depends on it,
and a plan giving such a node a second answer — its own `base_branch`, or kept
dependencies on separate stacking chains — is refused. A CLI-driven run
uses the pinned engine, so this changes which plans
such a run accepts and where it cuts their sessions, and no route or
response; `a_kept_node_that_depends_on_a_kept_node_starts_from_the_branch_it_kept`
and `a_kept_node_naming_its_own_base_beside_a_kept_dependency_is_refused_and_keeps_nothing`
hold both through the pinned CLI driver and run route over a bare origin. It links
onetaskgraph 0.3.2, which the dev-only `onetaskgraph-*` requirements move with.

0.63.0 links an engine whose write-back worker keeps one onetaskgraph store
for its lifetime, ending each attempt through that store's plugin-agnostic
command boundary and rebuilding it when its configuration changes, a call is
cancelled, or a source could not be built, and whose embedded store takes
onetaskgraph 0.3.2's one `status_mapping` grammar scoped by item kind across
`github-projects` and `linear`: a category maps to one name or to a name per
kind, so a Linear project is written its own project status. A status a source
names nothing for, for that kind, is refused rather than guessed, so a store a
CLI-driven run writes back to that wrote a status before — a `linear`
source with no mapping — now refuses it. This crate configures no store and
changes no route or response. It still links onetaskgraph 0.3.2, which the
dev-only `onetaskgraph-*` requirements now name exactly.

0.63.1 links onetaskgraph 0.3.6, whose document copy rewrites task
locations carrying a fragment while preserving that fragment. The real
local-md store journey in tests/plan_copy.rs holds this adoption.

0.63.2 links onetaskgraph 0.3.9, whose store carries a record's image assets
with it across every copy, so a plan's design document keeps its screenshots
on the board copy a user approves. A CLI-driven run's driver is this
line's copy of the engine, so it carries them once this moves. This crate
serves no asset and changes no route or response; the dev-only
`onetaskgraph-*` requirements move with this line.

0.63.6 links onevcs 0.43 and onetaskgraph 0.3.10. 0.63.5 lets a cancel
preempt a live note its node has not answered, and 0.63.6 replays the
commands a dead driver claimed, so an adoption leaves no claimed envelope
without an outcome. Each `edit-committed` and `command-accepted` now names
the `envelope` it came in. A CLI-driven run's driver is this line's copy
of the engine, so it carries both fixes once this moves. The timeline still
serves an edit as `{author, redirection}`. The dev-only
`onevcs` and `onetaskgraph-*` requirements move
with this line.

0.63.7 links onetaskgraph 0.3.11, whose store gains `onetaskgraph project
graph`, the verb that prints a plan's dependency graph. Nothing here calls it:
the move is so the `onepipeline-api` a host pins links the same engine as its
`onepipeline` pin. This crate changes no route or response; the dev-only
`onetaskgraph-*` requirements move with this line.

0.64.0 links onejudge 0.19 and oneagentgraph 0.5.6. onejudge gives every
judge one evidence contract whatever its mode, so a read-only harness judge
is no longer told never to use its shell; oneagentgraph's schema 10 passes a
`kind: onejudge` member's `judge_settings` and each judge's `settings` through
to onejudge untouched. The `onejudge`, `oneagentgraph` and `oneharness-core`
requirements above move with it to the versions its own lock resolves.
The engine CLI drives runs; this crate reads their records. The dev-only
`onetaskgraph-*` requirements stay at 0.3.11, which this release still pins.

0.65.0 links onetaskgraph 0.4.0, a new minor of the store. Its
`github-projects` source takes `metadata_fields`, each entry projecting one
caller metadata value onto a board text field so a board can filter on it,
and its store checks that block against the plugin's schema when it reads the
configuration — so a host whose `followups` source names
`metadata_fields: [{field: Host, key: orchestrator.follow-up, path: [host]}]`
is read by this line's copy of the engine where the earlier store refused the
whole file as naming an unknown field. It also carries 0.3.12's item
classification: a task created through the store declares who may read it,
and a private one is written only to a destination verified private. A
CLI-driven run's driver reads the host's store configuration through
this copy, so it accepts that source once this moves.
This crate changes no route or response;
the dev-only `onetaskgraph-*` requirements move with this line.

0.66.0 adds flows: `onepipeline flow run` holds a launched program that is
not itself a run under the runs root's `.flows` directory, a run `start`ed
inside one records it as the launch record's `flow`, and `unwatched` counts a
qualifying watch of a live flow as watching the runs launched in it — and
reports a live flow nothing watches as a row of its own, `flow <id>`, which
`GET /api/v2/unwatched` serves beside the run rows, unfiltered, as it serves
every row of that verb. A CLI-driven run's driver is this line's copy of
the engine, so a host can hold its view and its engine to the release that
knows flows once this moves. Run discovery passes over `.flows`.
This crate adds no route and changes no response shape.

0.68.0 enforces the repository publication boundary, linking onevcs 0.46,
which the dev-only `onevcs` requirement moves with. A node's clearance is the
stricter of its task's classification and the visibility `onevcs` holds for
the repositories it names; in a plan mixing a private node with a public one,
an ordinary dependency of public work on private work is refused at load and
at every live edit, and the one way across is an export edge, whose public
consumer starts from a neutral export of one directory. The reply route's
edits use this line's copy of the engine, so its boundary holds here.
0.67.0, which this passes
through, stacks a landing node on its unlanded same-repository parents. This
crate adds no route and changes no response shape.

0.68.1 links onevcs 0.48, which the dev-only `onevcs` requirement moves with.
A `change-auto` or `change-direct` publication that times out with auto-merge
armed is read again within its budget and settles `done` on its landing,
recording the armed change and how many reads it took, rather than sending
its worker back onto work already heading for merge; red checks, exhausted
reads and an unarmed timeout retry as before. This reader serves the records
the engine CLI writes. This crate adds no route and changes no response shape.
Since 0.56.0 its `unwatched` reads `ONEPIPELINE_WAKE_BUDGET`, so
`GET /api/v2/unwatched` asks `verbs::Unwatched::within` under the budget
`verbs::WakeBudget::from_environment` reads from the server's own environment
rather than `verbs::unwatched`, which asks under none; the route and its
shape are unchanged, and
`unwatched_asks_under_the_wake_budget_the_servers_environment_sets` and
`an_owed_run_that_converged_with_a_failure_is_unwatched_until_it_is_closed`
hold it to the CLI.
0.69.0 reads the host without opening whole runs and proves a stopped
pre-registry dispatch gone when its last stop signalled workers and no
adoption followed. `host_reports_a_live_dispatch_and_proves_a_signalled_pre_registry_run_gone`
holds that rendering and a teardown refusal over HTTP.
0.70.0 carries the native unpublished verdict and links onevcs 0.48.1.
The reader links that engine without adding a route or verb.
0.70.1 links onevcs 0.49.0 and onetaskgraph 0.6.0. That onevcs's retirement
keeps open and closed-unmerged change requests and ignores other
repositories' records; that onetaskgraph's plan store carries comments and
caches remote reads. A CLI-driven run is driven by this copy of the
engine, so its retirement uses that release and its driver loads that same
cache configuration; this crate changes no route or response. The test-only
`onevcs` and `onetaskgraph-*` requirements below move with it to the releases
its own lock resolves. This changes the engine types carried by
ApiError::from_engine and the other engine-typed public items.
0.71.1 links onevcs 0.50.1's boundary, which accepts a repository's root
workspace members, so a CLI-driven run's driver publishes such a
repository the way every other dispatch on the host does once this moves.
0.71.0, which this passes through, brings review comments into a run with
their state read from the host. This crate changes no route or response; the
test-only `onevcs` requirement below moves with it to the release its lock
resolves. This changes the engine types carried by ApiError::from_engine and
the other engine-typed public items.
0.72.0 supervises manager-started landings through flows and links onevcs
0.51.2's operation-scoped reader and the significance its producer stamps, so
a CLI-driven run's driver relays the same audience the CLI does once this
moves. Its filter grammar gains `significance` and its `planner` profile reads
it, so `?filter=` accepts that matcher and `planner` is the engine's shipped
profile; the lock follows its own to oneagentgraph 0.5.7. No route is added;
the test-only `onevcs` requirement below moves with it to the release its lock
resolves. This changes the engine types carried by
ApiError::from_engine and the other engine-typed public items.
0.73.0 links onetaskgraph 0.7.0, whose store caches remote plan reads for a
dispatched driver the way a standalone board read does. No
route is added and this crate keeps no cache of its own; the test-only
`onetaskgraph-*` requirements below move with it to the release its lock
resolves. This changes the engine types carried by ApiError::from_engine and
the other engine-typed public items.
0.75.0 and the siblings it links read YAML through serde-saphyr, so no libyaml
translation is left in this graph or in the engine CLI's driver. The engine
dispatches nothing until it has read its project's claim off the store.
0.78.0 is the engine whose harness core launches Codex with plugins off; a
host holds this reader to the engine it pins, so it adopts that only once this
moves. Its reply grammar gains `decline` and its agent scopes `review-reply`,
which the browser's gated copies follow, and its reconciler refuses by kind
as `Error::Rejected`, which `ApiError::from_engine` serves as `422 refused`.
It also stacks, reworks, continues and readjusts drafts from review, so a
CLI-driven run's driver does what the CLI's does, and those records
render here rather than being refused. It links onetaskgraph 0.7.3, whose
loader leaves a source no layer gives a `plugin` unconfigured rather than
refusing the whole configuration, so a CLI-driven run's driver reads its
store on a host whose user layer only routes sources a repository's own
`onetaskgraph.yaml` defines. The dev-only `onevcs` and `onetaskgraph-*`
requirements below move with it to the releases its lock resolves. This
changes the engine types carried by ApiError::from_engine and the other
engine-typed public items.
0.79.0 hands the store the GitHub issues each landing closes and journals what
it did as `landing-closures`, and links onetaskgraph 0.8.0, whose store names a
closed item's status after its closure — `Done` when completed, `Cancelled`
otherwise — and whose `task copy` takes `--status`. A CLI-driven run's
driver is this copy of the engine, so its landings move the cards they close
and its plan reads follow those closures once this moves; this crate serves the
record as journalled and adds no status rule. It links onevcs 0.56.3, whose
`publication-resumed` kind is relayed to the browser. The dev-only `onevcs` and
`onetaskgraph-*` requirements below move with it to the releases its lock
resolves. This changes the engine types carried by ApiError::from_engine and
the other engine-typed public items.
0.79.1 reads the shapes the onevcs 0.56.3 and onetaskgraph 0.8.0 it already
linked carry: a publication held on `Unavailability::HostVisibility` settles
as that unavailable check, a held node's `workspace-wait` names each idle slot
`WorkspaceCapacity::ineligible` lists and why, and a copy the destination
answered malformed is refused as `EngineError::CopyDestinationUncertain`,
naming its destination. A host holds this reader to the engine it pins, so a
CLI-driven run's driver says and refuses those the way the CLI's does
only once this moves; this crate serves each as journalled, matches on none
of them, and changes no route, sibling release or MSRV.
0.80.1 marks a run's home — the plan project it launched from — `done` through
the store once the run settles successfully, journals what the store answered
as `home-status`, and links onetaskgraph 0.9.0, whose store gains
`set_project_status` and names each closure item's `kind`. A CLI-driven
run's driver is this copy of the engine, so its plan's home card reads done
once this moves; this crate serves the record as journalled and adds no status
rule. It also links oneagentgraph 0.6.0 and onejudge 0.20.0, whose
`note-admitted` and `note-withdrawn` kinds, `withdraw-note` reply op and
note `delivery_timeout_seconds` the browser files and validates and offers
no control for. The `oneagentgraph`, `onejudge` and dev-only
`onetaskgraph-*` requirements move with it to the releases its lock resolves.
This changes the engine types carried by ApiError::from_engine and the other
engine-typed public items.
0.80.2 takes a note back while a turn is still running: `withdraw-note`
reaches a note waiting in its live conversation as well as one carried to the
next dispatch, and records `note-withdrawn` naming where it was. With 0.80.1's
`turn-end` delivery and the `turn` its `worker` and `supervisor` dispositions
record, it is the engine a CLI-driven run's driver must link for a
manager's note from the browser to be held and withdrawn the way the CLI's
is; this crate relays both ops unchanged through the reply route and serves
`turn` as timeline schema 12's `redirection.turn`. It links oneagentgraph
0.7.0, so that requirement moves with it to the one release the lock
resolves. This changes the engine types carried by ApiError::from_engine and
the other engine-typed public items.
0.81.0 links onetaskgraph 0.9.2, whose board copy reaches the destination
faster and spends less of the shared board token. A host holds the plan-store
CLI, the engine and this reader to one linked store release, so a copy or
approval on the host is fast only once this moves; this crate serves what
the engine journals and changes no route. The dev-only `onetaskgraph-*`
requirements below move with it to the release its lock resolves. This
changes the engine types carried by ApiError::from_engine and the other
engine-typed public items.
0.82.0 is the engine a host launches a Linear-homed plan with. It links the
same onetaskgraph 0.9.2 as 0.81.0: the release whose copy records a Linear
item's `body_digest` over what Linear stored rather than what was rendered,
and homes a private plan in its private source. A host holds its launch and
this reader to one engine, so only once this moves does a CLI-driven run
of a plan copied into Linear load its tasks under the rendered-only check the
way the host's own launch does, against the digest of what Linear stored, and
write back into that private home. 0.82.0 also names a run by its public id
on every plan store not declared private, which this crate serves no field
of. No route or MSRV changes, and the dev-only `onevcs` and `onetaskgraph-*`
requirements already name the releases its lock resolves. This changes the
engine types carried by ApiError::from_engine and the other engine-typed
public items.
0.84.0 is the engine whose runs carry labels. It serves each run's effective
labels — those recorded at launch with any `labels.json` overlay the `label`
verb wrote laid over them — and resolves the group a run belongs to, through a
board copy's origin where one exists, so `/api/v2/runs` rows and
`/api/v2/projects` groups carry `labels` and `group` under telemetry schema 24.
It also exposes a run's recorded launch time, the structured host reading
`/api/v2/host` serves beside its text, and the telemetry document run detail
carries. A reply that queues a note now finishes once the note is queued rather
than once it is delivered (onepipeline #1094). It links the same onetaskgraph
0.9.2, onevcs 0.56.3 and oneagentgraph 0.7.0 as 0.82.0. This changes the
engine types carried by ApiError::from_engine and the other engine-typed
public items.
0.84.1 links oneharness-core 0.28.8 and oneagentgraph 0.7.1, carrying the
shared Codex app-server cleanup fix (oneharness#1520). The lock follows the
engine release's own resolution. Browser adoption remains removed under the
current contract; this binary reads runs driven by the engine CLI. This
changes the engine types carried by ApiError::from_engine and the other
engine-typed public items.
0.85.0 is the engine whose `RunView` refreshes in place: `refresh` reads,
parses and folds only the records appended since the view last read, answering
`Unchanged`, `Appended { first }` or `Reread`, and a refreshed view equals a
fresh `open`. The read API's subscriptions keep each subscribed run's view
current with it and build their patches from the appended records, rather than
re-reading the whole journal per change. `RunView` gained a private field, so
the timeline's canonical store is read through the crate's own `payload::Run`
rather than a rebuilt view. It links onetaskgraph 0.10.0, so the dev-only
`onetaskgraph-*` requirements move to that release with it. This changes the
engine types carried by ApiError::from_engine and the other engine-typed
public items.
0.86.0 links onetaskgraph 0.11.0 (through 0.10.0), the plan-store release
whose copy binds to an existing destination task the caller names, keeps a
destination item's status on update when asked, and copies named members into
an existing project without reading or writing the project — the cheaper calls
a plan copy and approval on the host make. A host holds its plan-store CLI, the
engine and this reader to one store release, so the dev-only `onetaskgraph-*`
requirements move to 0.11.0 with it, and the journeys' direct `CopyRequest`s
name the new `status_policy` (`Source`, the earlier behaviour) and
`target_task` (none). Its `RunView` gains a private refresh cursor and can no
longer be built field by field, so the timeline route canonicalizes repeated
records in the view's own events and restores them before returning; nothing
it serves changes. It links the same onevcs 0.56.3 and oneagentgraph 0.7.1 as
0.84.1, and no route or MSRV changes. This changes the engine types carried by
ApiError::from_engine and the other engine-typed public items, and
`payload::timeline` now takes the view mutably.
0.87.0 is the released engine this branch's live updates were built against
(engine-incremental-read): its `RunView::refresh` and `Refreshed` are 0.86.0's,
and its writeback copies a run's members into an existing destination project
with a members-only copy, falling back to a full copy only for a routed
destination that has no member project yet. It links the same onetaskgraph
0.11.0, onevcs 0.56.3 and oneagentgraph 0.7.1, and no route or MSRV changes.
The timeline reads its canonical events through the crate's `payload::Run`, so
`payload::timeline` takes the view by shared reference again. This changes the
engine types carried by ApiError::from_engine and the other engine-typed public
items.
0.87.1 is engine-incremental-read's published release, which this branch
adopts in place of 0.87.0. Its library source is 0.87.0's: the release differs
only in its version and in the engine's own test harness, so the linked
dependencies, routes, MSRV and every served payload are unchanged beyond the
release `/healthz` reports. This changes the engine types carried by
ApiError::from_engine and the other engine-typed public items.
0.89.0 is engine-transcript-refs' published release. It links oneagentgraph
0.8.0, whose turn records carry a `transcript` reference into the oneharness
history file the turn was recorded in instead of a bounded copy, and the
engine's public `views::transcript` resolver this crate now reads every turn's
content through. It links oneharness-core 0.29.1, whose history writer opens
every run with a `run-started` line carrying the whole prompt, onejudge
0.21.0, onetaskgraph 0.11.1 and onevcs 0.56.9, which relays each check's
`started_at` and `completed_at`. The test-only `onevcs`, `oneharness-core` and
`onetaskgraph-*` requirements follow its lock. This changes the engine types
carried by ApiError::from_engine and the other engine-typed public items.
The git commit f06d041 on onepipeline's main (#1128), after 0.89.1, is the
engine whose stop ends every process a node dispatch started, including a
provider turn a dispatch starts while the stop is in progress. A host holds
this reader and its engine to one linked engine, so it can adopt that stop
only once this crate links it. No release carries it yet and its library is
still versioned 0.89.1, so this links that commit from git, and
`tests/packaging.rs` holds the lock to that source as well as to the version.
`POST /api/v2/runs/{run}/stop` runs the teardown in this process, so the
server now ends what the stop used to miss. No route, payload or MSRV
changes, and it links the same onetaskgraph 0.11.1, onevcs 0.56.9 and
oneagentgraph 0.8.0 as 0.89.0. This changes the engine types carried by
ApiError::from_engine and the other engine-typed public items.
0.89.2 is the published release carrying that stop fix, which this crate
adopts in place of the git commit, so the lock resolves the engine from
crates.io again and `tests/packaging.rs` holds it to that source. Beside the
stop it carries #1117, whose retirement pass leaves alone a branch a node
comes to name while the pass runs; that is internal to the engine's
maintenance. It links the same onetaskgraph 0.11.1, onevcs 0.56.9,
oneagentgraph 0.8.0 and oneharness-core 0.29.1 as 0.89.0, and no route,
payload or MSRV changes beyond the release `/healthz` reports. This changes the
engine types carried by ApiError::from_engine and the other engine-typed public
items.
0.90.0 is the engine that holds a node only on the trackers its edges name
and, on a provider's rate limit, reads that tracker again at the reset the
provider gave rather than asking every private tracker once a minute. Adopting
a run from the browser makes this crate's linked engine its driver, so the
adopted run is paced the way the command line paces it only once this crate
links that engine. Its `node-held` record's `source` reason now carries `cause`
and, for a rate limit with a reset, `retry_at_ms` on each unanswered source;
the timeline serves that reason by its `kind` as it serves every hold, and a
run journalled before those fields reads as it did. It links onetaskgraph
0.12.0, whose lock-step family the test-only `onetaskgraph-*` requirements
follow, and onevcs 0.56.11, which the test-only `onevcs` requirement follows;
oneagentgraph 0.8.0, oneharness-core 0.29.1 and onejudge 0.21.0 are unchanged,
and no route, payload or MSRV changes beyond the release `/healthz` reports.
This changes the engine types carried by ApiError::from_engine and the other
engine-typed public items.
0.91.0 is the engine that classifies each task of a store project by its own
declaration and repositories, never by the project it is filed under, so a
private coordinating project holding the whole graph and its export edge may
carry a public task, which becomes that edge's consumer; its boundary guidance
(schema 2) says how such a plan is coordinated, and every refusal carries that
in one line. Adopting a run from the browser makes this crate's linked engine
its driver, and every live edit relayed through the reply route is judged by
it, so a coordinating run keeps its export-backed consumer and the refusals this
service relays carry the engine's own guidance only once this crate links that
engine. It links onetaskgraph 0.12.1, whose lock-step family the test-only
`onetaskgraph-*` requirements follow, and that store resolves tokio 1.54;
onevcs 0.56.11, oneagentgraph 0.8.0, oneharness-core 0.29.1 and onejudge 0.21.0
are unchanged, and no route, payload or MSRV changes beyond the release
`/healthz` reports. This changes the engine types carried by
ApiError::from_engine and the other engine-typed public items.
0.91.1 is the engine whose driver ends a settled run's observer graph — and
every process it started, a long-lived command judge included — before the
driver exits. A host holds this reader and its engine to one linked engine, so
it can adopt that fix only once this crate links it. This binary drives no run,
so the fix changes nothing it serves, and a journey shows no route of the read
API starts, adopts or drives a run. It links the same onetaskgraph 0.12.1,
onevcs 0.56.11, oneagentgraph 0.8.0, oneharness-core 0.29.1 and onejudge 0.21.0
as 0.91.0, and no route, payload or MSRV changes beyond the release `/healthz`
reports. This changes the engine types carried by ApiError::from_engine and the
other engine-typed public items.
0.92.0 is the engine whose linked onevcs 0.57.0 honours a host's public
phrases: an occurrence of a private term lying wholly inside a phrase the host
lists in its onevcs home's `public-phrases.yml` is no longer a boundary hit. A host holds this
reader and its engine to one linked engine, so it can adopt that engine only
once this crate links it. It links onevcs 0.57.0, which the test-only `onevcs`
requirement follows and whose event vocabulary is unchanged; onetaskgraph
0.12.1, oneagentgraph 0.8.0, oneharness-core 0.29.1 and onejudge 0.21.0 are
unchanged, and no route, payload or MSRV changes beyond the release `/healthz`
reports. This changes the engine types carried by ApiError::from_engine and the
other engine-typed public items.
0.93.0 is the engine whose linked oneagentgraph 0.9.0 and onejudge 0.22.0 run a
graph member's worker side under its own config, so a launch directory's
oneharness config can no longer end an observer monitor on its first turn. A
host holds this reader and its engine to one linked engine, so it can adopt that
engine only once this crate links it. The direct `oneagentgraph` and `onejudge`
requirements move to those releases, and the onetaskgraph family and its
test-only exact requirements to 0.12.3, the release that engine pins; onevcs
0.57.0 and oneharness-core 0.29.1 are unchanged, and no route, payload or MSRV
changes beyond the release `/healthz` reports. This changes the engine types
carried by ApiError::from_engine and the other engine-typed public items.
0.93.1 is the engine whose linked onetaskgraph 0.12.5 carries an anchor naming
no destination into a public projection, so a mixed public/private plan whose
public task owns a schema-2 budget can be copied onto a board again. A host
holds this reader and its engine to one linked engine, so it can adopt that
store only once this crate links it. The onetaskgraph family and its test-only
exact requirements move to 0.12.5, the release that engine pins; oneagentgraph
0.9.0, onejudge 0.22.0, onevcs 0.57.0 and oneharness-core 0.29.1 are unchanged,
and no route, payload or MSRV changes beyond the release `/healthz` reports.
This changes the engine types carried by ApiError::from_engine and the other
engine-typed public items.
0.95.0 is the engine whose driver's per-pass cost no longer grows with the
journal: a run's fold resumes from a sealed checkpoint beside the journal, a
member's heartbeats are kept in `<run>/liveness.json` rather than journalled as
`member-heartbeat` records, and a live note is answered at hand-off with the
`queued` command verdict. It is also the engine that holds a `local-direct`
node's finished branch unlanded on its origin while a release it adopted early
is still out: the node settles `complete-but-held` as `held-for-release`, and
that settlement and an awaiting-release `complete-but-draft` one carry
`awaiting`, the `[{producer, target}]` releases still awaited. A host holds this
reader and its engine to one linked engine, so it can adopt that engine only
once this crate links it. Both words join the node-status vocabulary this API
serves (telemetry schema 27), where the draft one was served `unknown` and the
held one as still `running`, and `graph.node_results[NODE]` serves `awaiting`.
onemessagebus stays at 0.9.3, which that engine accepts; onetaskgraph 0.12.5,
oneagentgraph 0.9.0, onejudge 0.22.0, onevcs 0.57.0 and oneharness-core 0.29.1
are unchanged, and the MSRV is unchanged. A run's summary now folds its journal
in append order, so the fixtures write a member's settlement where it fell
rather than behind later records, and a reader never re-reads a covered record,
so no journey edits recorded history in place. This changes the engine types
carried by ApiError::from_engine and the other engine-typed public items.
0.95.1 is the engine that ships its own CycloneDX SBOM inside each npm platform
package, so a host installing the engine from npm can read which release of
each crate it links without PyPI. A host holds this reader and its engine to
one linked engine, and reads this reader's npm SBOM to prove it, so it can
adopt that engine only once this crate links it. Its library is 0.95.0's: the
release changes the engine's own packaging and tests, and no record, route,
payload, linked dependency or MSRV changes beyond the release `/healthz`
reports. This changes the engine types carried by ApiError::from_engine and the
other engine-typed public items.
0.95.3 is the engine that links onetaskgraph 0.12.7, whose copy batches a
private source's origin lookups and reuses carried dependency edges, and whose
combined driver holds its per-pass cost flat across journal sizes; it also
carries 0.95.2's fix counting one task update per settlement write-back. A host
holds this reader and its engine to one linked engine and plan store, so it can
adopt that engine only once this crate links it. The onetaskgraph family and
its test-only exact requirements move to 0.12.7, the release that engine pins;
oneagentgraph 0.9.0, onejudge 0.22.0, onemessagebus 0.9.3, onevcs 0.57.0 and
oneharness-core 0.29.1 are unchanged, and no route, payload or MSRV changes
beyond the release `/healthz` reports. This changes the engine types carried by
ApiError::from_engine and the other engine-typed public items.
0.95.5 is the engine that links onetaskgraph 0.12.9, preserving the public task
projection map when Linear rewrites a private plan home's content, and carries
the engine's npm launcher fix. The test-only store requirements move with it.
The lock also advances pulldown-cmark to 0.13.5 to clear RUSTSEC-2026-0414.
0.96.0 is the engine that publishes the human-item contract — the
`onepipeline::human_items` domain, its exported schemas, the explicit
sample-backed adapter (`HumanItemSample`) and the `onepipeline human-items
--sample` CLI — and links onevcs 0.57.4, whose boundary fix a host can adopt
only once this reader links the same engine, and onetaskgraph 0.12.11. It also
links the plan store, so a GitHub Projects board declared private can home a
mixed plan whose public-repository tasks reach a public board only as neutral
projections. This crate serves the human-item contract under
`/api/human-items`, in sample mode only, beside the existing supervisory
routes. The test-only onevcs and store requirements move to the releases that
engine's lock resolves, and the lock moves onemessagebus to 0.9.4 with it;
oneagentgraph 0.9.0, onejudge 0.22.0 and oneharness-core 0.29.1 are unchanged,
and no other route, payload or MSRV changes beyond the release `/healthz`
reports. This changes the engine types carried by ApiError::from_engine and the
other engine-typed public items.
0.96.1 is the engine that links onejudge 0.22.1, which never reports a turn the
observer graph's own shutdown cancelled as lost, and oneagentgraph 0.9.1, whose
stop ends a graph only after its members have seen it. A host holds this reader
and its engine to one linked engine, so it can adopt that fix only once this
crate links it. The lock moves both libraries to the releases that engine's lock
resolves; onevcs, the plan store, onemessagebus and oneharness-core are
unchanged, and no route, payload or MSRV changes beyond the release `/healthz`
reports. It is also the item-contract release whose `human_items` schemas and
sample adapter `/api/human-items` serves. This changes the engine types carried
by ApiError::from_engine and the other engine-typed public items.
0.96.2 is the engine that links onetaskgraph 0.12.12, whose Linear store
re-copies an unchanged plan without writing to Linear. A host holds this reader
and its engine to one linked engine and one plan store, so it can adopt that
store only once this crate links it. The plan-store family and its test-only
exact requirements move to 0.12.12; onevcs, oneagentgraph, onejudge,
onemessagebus and oneharness-core are unchanged, and no route, payload or MSRV
changes beyond the release `/healthz` reports. This changes the engine types
carried by ApiError::from_engine and the other engine-typed public items.
0.97.0 is the item-runtime release: it ships the live human-item store
(`onepipeline::human_items::HumanItems`) — the host journal, blocked-step
derivation over real runs, task projection, owning-watch delivery, approval
authorities and run-end retirement — that `/api/human-items` now serves in place
of the sample adapter, whose `--human-items-sample` flag is removed. It links
onetaskgraph 0.12.13, so the plan-store family and its test-only exact
requirements move to 0.12.13; onevcs, oneagentgraph, onejudge, onemessagebus and
oneharness-core are unchanged, the human-item schemas are unchanged, and no MSRV
changes. This changes the engine types carried by ApiError::from_engine and the
other engine-typed public items.
0.97.2 is the engine that links onetaskgraph 0.12.14, whose store makes creates
safe to retry and guards its writes. A host holds this reader and its engine to
one linked engine and one plan store, so the browser view keeps parsing the
records the dispatching engine writes only once this crate links it. The
plan-store family and its test-only exact requirements move to 0.12.14, and
uuid to the 1.29.0 that onetaskgraph-core 0.12.14 requires; onevcs,
oneagentgraph, onejudge, onemessagebus and oneharness-core are unchanged, and no
route, payload or MSRV changes beyond the release `/healthz` reports. This
changes the engine types carried by ApiError::from_engine and the other
engine-typed public items.
0.98.0 is the engine that projects plan-owned human items onto the human board
and prints the human-items report short and scoped to the reading session, with
every body behind `--full`. A host holds this reader and its engine to one
release, so it can move both to that report only once this crate links it. It
links onetaskgraph 0.13.1, so the plan-store family and its test-only exact
requirements move to 0.13.1; onevcs, oneagentgraph and oneharness-core are
unchanged, the lock's onejudge 0.22.1 and onemessagebus 0.9.4 already meet its
requirements, and no route, payload or MSRV changes beyond the release
`/healthz` reports. This changes the engine types carried by
ApiError::from_engine and the other engine-typed public items.
0.98.3 is the patch of that engine whose plan reader reads a qualified plan from
its own source and whose live edits let any reply retry an export edge's end. A
host holds this reader and its engine to one linked engine, so it can launch a
private coordinating plan from its board and recover a failed export step by
retry only once this crate links it. Only the `onepipeline` line and its lock
entry move: its onetaskgraph 0.13.1, onevcs ^0.57.4, oneagentgraph, onejudge,
onemessagebus and oneharness-core requirements are the ones 0.98.0 resolved, and
no route, payload, public type or MSRV changes beyond the release `/healthz`
reports.
0.98.4 is the patch of that engine that links onetaskgraph 0.13.2, whose Linear
plugin creates new Linear projects again — including after an undo deleted an
earlier attempt's project, whose id Linear refuses to reuse — and reads an id
Linear does not hold as absent. A host holds this reader and its engine to one
linked engine and one plan store, so it can adopt that store only once this
crate links it. The plan-store family and its test-only exact requirements move
to 0.13.2; onevcs ^0.57.4, oneagentgraph, onejudge, onemessagebus and
oneharness-core are the requirements 0.98.3 resolved, and no route, payload,
public type or MSRV changes beyond the release `/healthz` reports.
`tests/plan_linear_create.rs` holds the linked store to that over a loopback
Linear.

0.110.0 is the engine that records whose words a ruling is
(`onepipeline::provenance::Provenance`, `manager` or `user`): reply envelope
version 4 with its optional `provenance`, `verbs::reply_as`, a `provenance` on
every human-item action, resolution and event `by` (human-items event schema
version 2), the detail's engine-folded `history`, and the `declined-ruling`
surface carrying its typed `declined_ruling` record. This crate moves to it so
that what a person submits through the reply and human-item routes is recorded
as the user's, binding the dispatches that read it, and so that the browser
reads the records a host's engine of this release writes. The move is
announced as a break: the re-exported engine types change, and the reply route
refuses a body claiming the manager's words. Its oneagentgraph, onejudge,
onemessagebus and onetaskgraph requirements are the ones 0.109.0 resolved; the
test-only onevcs moves to 0.65.2 (^0.65.2).

The test-only `onevcs` requirement, which the `EventKind` drift gate in
`tests/contract.rs` reads, has followed the release each linked engine resolves:
0.52.0 for engine 0.75.0 (^0.52.0), keeping one copy; 0.52.1 for 0.78.0, which
declares the stacking, review and landing kinds that engine relays; 0.56.3 for
0.79.0 (^0.56.2), which declares `publication-resumed`, which `payload::vcs`
copies, and for 0.79.1, 0.82.0, 0.84.0, 0.84.1 and 0.85.0; 0.56.9 for 0.89.0,
which relays each check's times; 0.56.11 for 0.90.0; 0.57.0 for 0.95.5; and
0.57.4 for 0.96.0 (^0.57.4), 0.96.1, 0.96.2, 0.97.0, 0.97.2,
0.98.0, 0.98.3 and 0.98.4.

0.110.2 is the engine that runs a `kind: command` node itself — its plan
`command` argv with no shell and no agent, its output kept in the log its
`command-started` record names, settled `done`, `failed` with `command-failed`
or `failed` with `command-timed-out` — and offers every node a reply introduces
or changes to the run's plan-edit hook, journalling the hook's refusal as
`edit-rejected`. This crate moves to it, with the onetaskgraph 0.14.14 store that
engine pins, so that the read API links the engine and plan store a host
dispatches with, and serves (telemetry schema 29) a command node as a `command`
with its argv, outcome and log, and every refused edit as `graph.rejected_edits`.
0.110.1, released from the commit before that change merged, is skipped. Its
oneagentgraph and onejudge requirements are the ones 0.110.0 resolved; the
test-only onevcs moves to 0.66.0, which the engine now requires.

0.111.0 is the engine that links onevcs 0.67.0, which reads a repository's own
default publication policy from its `onevcs.toml`, with the host's rules only
overriding it. This crate moves to it so that the read API links the engine and
onevcs a host registers repositories with, and reads the runs and registry that
engine writes; nothing it serves changes. The move is announced as a break: the
re-exported engine types change. Its oneagentgraph, onejudge, onemessagebus and
onetaskgraph requirements are the ones 0.110.2 resolved; the test-only onevcs
moves to 0.67.0, which the engine now requires.

0.113.0 is the first engine that links onetaskgraph 0.14.15, the store whose
follow-up tickets carry their metadata in board fields and a collapsed Linear
section, and its `decline-ruling` takes the reason as `--reason TEXT` as well as
from a file or standard input, which the manager-ruling attribution it records
now names. This crate moves to it, with the onetaskgraph 0.14.15 store that
engine pins, so that the read API links the engine and plan store a host
dispatches with; nothing it serves changes. 0.112.x is skipped. The move is
announced as a break: the re-exported engine types change. Its oneagentgraph,
onejudge, onemessagebus and onevcs requirements are the ones 0.111.0 resolved.

0.113.1 is the engine that links onetaskgraph 0.14.16, the store release that
lets a reviewed plan keep its review across a board copy. This crate moves to
it, with the onetaskgraph 0.14.16 store that engine pins, so that a host can
adopt that store fix together with a read API linking the same crates; nothing
it serves changes. A patch move inside 0.113 leaves the re-exported engine
types where they were, so it is not announced as a break. Its oneagentgraph,
onejudge, onemessagebus and onevcs requirements are the ones 0.113.0 resolved.

0.113.3 is the engine that links onevcs 0.67.2, the release carrying onevcs's
change to how an unpublished branch is read. This crate moves
to it, with the onevcs 0.67.2 that engine requires, so that a host can adopt that
onevcs fix together with a read API linking the same engine; nothing it serves
changes. 0.113.2 is skipped. A patch move inside 0.113 leaves the re-exported
engine types where they were, so it is not announced as a break. Its
oneagentgraph, onejudge, onemessagebus and onetaskgraph requirements are the ones
0.113.1 resolved.

0.113.4 is the engine that links oneagentgraph 0.13.1, the release whose
`engineer` persona asks for proportionate proof: a committed test for durable
behaviour and one-off proof for point-in-time work. This crate moves to it,
with the oneagentgraph 0.13.1 that engine resolves, so that a host can adopt
that persona together with a read API linking the same engine; nothing it
serves changes. A patch move inside 0.113 leaves the re-exported engine types
where they were, so it is not announced as a break. Its onejudge,
onemessagebus, onetaskgraph and onevcs requirements are the ones 0.113.3
resolved.

0.113.5 is the engine whose `onepipeline start --redo` re-runs exactly the spikes
whose definitions changed when a revised plan is re-finished, continuing from
each spike's preserved branch. This crate moves to it so that a host can adopt
that engine together with a read API linking the same one; nothing it serves
changes. It moves onejudge to 0.23.2 and onevcs to 0.67.3, and the lock follows
that engine's own for two transitive crates both resolve, privateterms 0.1.3
and libz-sys 1.1.33, so every crate the two share resolves at one version. A patch move inside 0.113 leaves the re-exported engine
types where they were, so it is not announced as a break. Its oneagentgraph,
onemessagebus and onetaskgraph requirements are the ones 0.113.4 resolved.

0.113.6 is the engine whose records a reader can join without restating them:
`human-attested` carries the `item` a person answered or completed, with its
resolution as the human-item store records it; `planner-surface-queued` and
`planner-surfaced` carry the channel's `surface` id and `correlation`, as do
the `quiet-worker`, `check-failed` and `checks-unfollowed` records written
beside a surface; `ask` journals its question; and `planner-replied` names the
`correlation` it answered. The browser's event list joins and shows those
fields, which reach it inside the SDK's records. Its library requirements are
the ones 0.113.5 resolved; the lock dedupes `windows-sys`, `getrandom` and
`base64` edges onto versions it already carried. A patch move inside 0.113
leaves the re-exported engine types where they were.

0.114.0 is the engine whose nodes may carry a guard: a program run when the node
first becomes actionable, whose exit 3 settles the node `done` with outcome
`not-needed` and nothing dispatched, journalled `guard-started` and
`guard-evaluated`. This crate moves to it so that a host can adopt guards together
with a read API linking the same engine. A guarded node reads as any settled node
does, with its outcome served as recorded; the two guard kinds are filed under
`verification` in the browser's timeline categories, and the plan's `guard` and
`guard_timeout_seconds` are read but not served, because the wire's plan-task shape
names neither. The engine's exported human-item schemas gain a planned question's
`choices`, which the checked-in schema and the browser's generated types follow.
It moves oneagentgraph to 0.13.2, onejudge to 0.23.5 and oneharness-core from
0.29.1 to 0.34.0, whose report result gains four optional fields the e2e harness
double now names, and whose report `schema_version`, 0.15, the browser tier's
checked-in held-turn double now carries. The move is announced as a break: the re-exported
engine types change. Its onemessagebus, onetaskgraph and onevcs requirements are
the ones 0.113.5 resolved.

0.115.0 is the engine that links onetaskgraph 0.14.17, whose plan-store project
graph names each node's `location`: the `{"path": …}` or `{"url": …}` its source
reports, so a host can link a planned task and its dependencies to their issues
from the store's own output. This crate moves to it, and to that store release,
so that a host can adopt the engine together with a read API linking the same
one; it serves no project graph, so nothing it serves changes. The move is
announced as a break: the re-exported engine types change. Its oneagentgraph,
onejudge, oneharness-core, onemessagebus and onevcs requirements are the ones
0.114.0 resolved.

0.115.1 is the engine that links onetaskgraph 0.14.19, whose `linear` plugin keeps an
item's metadata in one collapsed block at the end of its long form — `+++ onetaskgraph
metadata`, a blank line, the canonical JSON in one code span, a blank line, `+++` — and
still reads the ``<!-- onetaskgraph.metadata `{…}` -->`` slot it wrote before. This crate
moves to it, and to that store release, so that a Linear-homed plan whose items the host's
commands and the engine now write in the block is read with its goal, node ids and
settlements rather than as carrying no metadata. A patch move within 0.115, so the
re-exported engine types do not change; it serves nothing new. Its oneagentgraph,
onejudge, oneharness-core, onemessagebus and onevcs requirements are the ones 0.115.0
resolved.

0.116.0 is the engine that links onevcs 0.68.0, whose adoption rules let a plan's
release wait name only what the consuming host installs: start, plan checks and live
edits refuse an `uninstalled` or `default-taken` wait with a pointer to `consumes`. It
also redoes a changed completed task and its eligible completed dependents by default
(`--keep-changed` opts out; launch-config schema 15), keeps a retained driver going
after a reply, attestation or live edit rather than needing an `adopt`, hands a
registered check the project id, and adds `unpublished --project <ID> --discard
[--dry-run]`. This crate moves to it so that a host can adopt those planning and
follow-up rules together with a read API linking the same engine; it serves the
journal, decisions and results those write through the linked SDK as it finds them, and
calls none of the new verbs. The move is announced as a break: the re-exported engine
types change. Its oneagentgraph, onejudge, oneharness-core, onemessagebus and
onetaskgraph requirements are the ones 0.115.1 resolved.

0.116.1 is the engine whose refused edits say what they were: every `edit-rejected` it
writes carries a one-line `summary`, the `node` its command names (and is labelled with
it), and `full_reason`, the id of an artifact of the record keeping the complete refusal
— a plan-edit hook's whole stderr up to its 64 KiB read bound, `full_reason_truncated`
saying where it wrote more — and the reconciler's `edit-rejected` surface names the record
it was raised for as `rejection`. This crate moves to it so the browser shows a refusal as
an attributed event with its complete text, under timeline schema 17: the reference
vocabulary gains `refusal`, an artifact the engine kept in the run's reports directory is
named on the wire by its file name and served whole by the artifact route, and the run's
own span lists every refusal whatever node it names. A patch move within 0.116, so the
re-exported engine types do not change. Its oneagentgraph, onejudge, oneharness-core,
onemessagebus, onetaskgraph and onevcs requirements are the ones 0.116.0 resolved.

0.117.0 is the engine whose human items expire: an asker declares time, run, node and
check conditions on an item, and the engine retires an open item as `expired` once one
holds, recording the condition and its reason. `HumanItemState` gains `expired`, the
event action `human-item-expired`, `HumanItem` its `expiry`, `HumanItemResolution` its
`condition`, and `HumanItemView` and `HumanItemDetail` their `checks`; `query` and `show`
sweep before they answer, and `HumanItems::expire_due` is the sweep. This crate moves to
it so that Action items shows, filters and reopens expired items and an open item's
failing check, and so that its live loop sweeps on its own cadence while an Action items
view is held, retiring an item on a page nothing else reads. The move is announced as a
break: the re-exported human-item types gain fields and variants. Its oneagentgraph,
onejudge, oneharness-core, onemessagebus, onetaskgraph and onevcs requirements are the
ones 0.116.0 resolved.

0.117.2 is the engine that links onetaskgraph 0.14.20, whose `linear` plugin's batched
issue reads accept an issue's key (`TEAM-101`) as well as its uuid: `show-many`, batched
update and comment read-backs, and a copy's read-ahead return the issue asked for by key
rather than refusing Linear's uuid answer as another item's. This crate moves to it, and
to that store release, so that a host can adopt the engine and store pins together with a
read API linking the same ones, and the read API's own reads of Linear-homed plans go
through the same store. A patch move within 0.117, so the re-exported engine types do not
change; it serves nothing new. Its oneagentgraph, onejudge, oneharness-core,
onemessagebus and onevcs requirements are the ones 0.117.0 resolved.

0.117.3 is the engine whose run-end hook fires for the ending a settle reaches after the
run's driver exited: a run a reply, attestation or live edit settles done once its driver
has let go fires the success hook that ending owes, and a `run-hook-fired` judged on a
graph an edit ahead of it had already carried to another ending no longer stands as the
hook's marker (checkpoint schema 16, which this crate reads none of). This crate moves to
it so that a host holding its engine pin equal to the one this read API links can adopt
the release whose follow-up runs launch from a run settled after its driver exited. The
move is announced as a break: it is the release that carries this crate from the
onepipeline 0.116 announced at v0.86.0 to onepipeline 0.117, whose re-exported engine and
human-item types change (0.117.0 above). Its oneagentgraph, onejudge, oneharness-core,
onemessagebus, onetaskgraph and onevcs requirements are the ones 0.117.2 resolved.

0.117.4 is the engine that links onetaskgraph 0.14.21, whose `project copy` reads a GitHub
Projects board's tasks ahead from its members listing rather than with a request per task,
so a copy that reads no comments spends a page per twenty-three tasks however many the
board holds; its copy-back writes are unchanged. This crate moves to it, and to that store
release, so that a host holding its engine pin equal to the one this read API links, and
its onetaskgraph pin equal to the one that engine links, can adopt the store whose replan
comes back within its GitHub budget. A patch move within 0.117, so the re-exported engine
types do not change; it serves nothing new. Its oneagentgraph, onejudge, oneharness-core,
onemessagebus and onevcs requirements are the ones 0.117.3 resolved.

0.118.0 is the engine that links onetaskgraph 0.15.0, the store release that carries the
GitHub Projects members-listing read of 0.14.21 onto the 0.15 line, whose status writes
close the issue a closed card would otherwise leave open, whose board listing walks only
open items, and whose `TaskUpdate` gains `duplicate_of` — the break, which nothing here
constructs. This crate moves to it, and to that store release, so that a host holding its
engine pin equal to the one this read API links, its onetaskgraph pin equal to the one
that engine links, and its onefollowup at a release linking that same store can adopt the
board-read fix: no onefollowup links onetaskgraph 0.14.21. It serves nothing new. The move
is announced as a break: the re-exported engine and plan-store types change. Its
oneagentgraph, onejudge, oneharness-core, onemessagebus and onevcs requirements are the
ones 0.117.4 resolved.

0.118.1 is the engine whose plan load and live edits let a node that lands nothing — a
direct finalizer among them — depend on a `publish: "preserve"` node as an ordering edge,
leaving session bases and stacking unchanged; a node that lands work is still refused
with `depends_on_preserved`. This crate moves to it so that a host holding its engine pin
equal to the one this read API links can adopt the release that lets a spikes plan
finalize itself once its kept branches settle, and delete its own refinalize recipe. A
patch move within 0.118, so the re-exported engine and plan-store types do not change; it
serves nothing new. Its oneagentgraph, onejudge, oneharness-core, onemessagebus,
onetaskgraph and onevcs requirements are the ones 0.118.0 resolved.

0.119.0 is the engine that tells a redone node which of its dependencies changed since it
last settled `done`: `status --json` gives each `ReadingNode` its `provenance` (settled by
this run, or continued from its project's store and from which run) and its
`changed_dependencies`, and the launch record keeps each settlement's `inputs` and the
`authored` form of every path value it resolved, so the plan write-back puts the authored
value back rather than one checkout's absolute path (events bundle 2.8.0). This crate moves
to it so that a host holding its engine pin equal to the one this read API links can adopt
the engine's exact rework of changed spikes and delete its own spike-record scripts. It
constructs neither struct whose fields grew. The settlement an adopted run projects onto
its plan's task now names the `run` that made it, which the board-projection journeys in
`tests/e2e/server.rs` hold. The move is announced as a break: it carries this crate from
onepipeline 0.118 to 0.119, whose re-exported engine types change. Its oneagentgraph,
onejudge, oneharness-core, onemessagebus, onetaskgraph and onevcs requirements are the ones
0.118.1 resolved.

0.119.2 is the engine that links onevcs 0.69.0, whose GitHub host waits out a rate limit
rather than settling verified work failed on one, and answers a launch's holder read in one
pass. This crate moves to it, and its own exact `onevcs` requirement with it, so that a host
holding its engine pin equal to the one this read API links can adopt those fixes. A patch
move within 0.119, so the re-exported engine types do not change; it serves nothing new. Its
oneagentgraph, onejudge, oneharness-core, onemessagebus and onetaskgraph requirements are
the ones 0.119.0 resolved.

0.120.0 is the engine whose `unwatched` stops owing a watch on a run that waits only on a
person: a run whose every unfinished node is a `kind: human` node with an open item, or is
blocked behind one, with nothing dispatched and no planner surface unread or blocking
surface unanswered, leaves `reported` for the new `Unwatched::waiting`, so `stop-guard` no
longer blocks on it (onepipeline#1841). This crate moves to it so that a host holding its
engine pin equal to the one this read API links can stop its managers re-arming watches on
a wait only the user can end. `GET /api/v2/unwatched` still serves `reported` and
`unresolved` as the engine answers them, so a run waiting only on a person drops out of
`reported` there as it does from the CLI's listing; it serves `waiting` nowhere, adding no
field. The move is announced as a break: it carries this crate from onepipeline 0.119 to
0.120, whose re-exported engine types change. Its oneagentgraph, onejudge, oneharness-core,
onemessagebus, onetaskgraph and onevcs requirements are the ones 0.119.2 resolved.

0.121.0 is the engine that links onetaskgraph 0.16.0, the store release whose status
vocabulary gains `in-review` (a category every source maps, reads and writes) and whose
Linear plugin converts every authored details block a write sends, and whose plan write-back
projects a review stop as `in review`. This crate moves to it, with onevcs 0.69.1 and
onemessagebus 0.11.2, so that a host holding its engine pin equal to the one this read API
links can move the store every dispatch writes its plan homes through. The read API
enumerates no store status and writes no body through the store: the new category and the
projected word reach it only as data it passes through, so it serves nothing new. The move
is announced as a break: it carries this crate from onepipeline 0.120 to 0.121, whose
re-exported engine types change. Its oneagentgraph, onejudge and oneharness-core
requirements are the ones 0.120.0 resolved.

0.122.0 is the engine whose plan tasks carry acceptance criteria that each name their
verifier: one list may mix criteria the judge rules on with criteria held to a named check
of the merge path, amendments included, and the judge is handed instructions for each kind
(onepipeline#1915). It validates a criterion's structure and the merge-path names it cites
when a plan is written or edited, rejects an empty criterion, and links onetaskgraph 0.17.4,
whose list template variables may hold entries of any type their schema refines. This crate
moves to it, with onevcs 0.69.2 and the onetaskgraph family at 0.17.4, so that a host holding
its engine pin equal to the one this read API links can write plans whose criteria name
their verifier. The read API composes no task and validates no plan: a criterion reaches it
only as task prose and as the text a judge's report records against it, which it passes
through, so it serves nothing new. The move is announced as a break: it carries this crate
from onepipeline 0.121 to 0.122, whose re-exported engine types change. Its oneagentgraph,
onejudge, oneharness-core and onemessagebus requirements are the ones 0.121.0 resolved.

0.123.0 is the engine that links oneharness-core 0.36, whose `find_session_path(dir, None, id)`
finds a recorded session — a person's own harness session, which oneharness's hooks record into
a regular history file whose id embeds no date (`oh-user-hook-events`) — and whose
`record_payload` and `record_user_turn` write one. It records a user's answer to an action item
as turns of the sessions the item concerns, labelled `onepipeline.item` and `onepipeline.answer`
(onepipeline's `op-user-words`). This crate moves to it, with oneharness-core 0.36.0,
oneagentgraph 0.13.3 and onejudge 0.24.1 as that release requires, so the read API reads the
session that launched a run through the oneharness-core the engine links, and so a host can hold
its engine pin equal to the one this read API links. The move is announced as a break: it carries
this crate from onepipeline 0.122 to 0.123, whose re-exported engine types change.

0.123.1 is the engine whose label values may be as long as any run id it mints (255 characters,
`op-label-cap`), recorded in a `labels.json` at schema version 2 — and a `launch.json` and
`summary.json` at the version that says so — only where a value is longer than the 64 characters
every release through 0.123.0 held. This crate moves to it so a run's `labels.parent` can name the
run it was launched for whatever that run's id, which is how the sidebar nests every child run
under its parent. Its oneharness-core, oneagentgraph, onejudge and onemessagebus requirements are
the ones 0.123.0 resolved, so the built binary still links one oneharness-core.

0.124.0 is the engine that carries a finished plan's edits, removals and additions onto its drafts
when the plan is relaunched (onepipeline#1921), rather than needing a new plan. A reworked draft's
worker continues, compacts or freshly starts its earlier conversation: the engine journals
`conversation-fresh` (`{node, reason}`) where it starts one fresh, and links oneagentgraph 0.14.0,
which writes `conversation-continued` for how a continuing member starts its agent side, and onevcs
0.70.0, which adds `change-closed`. This crate moves to it, with oneagentgraph 0.14.0 and onevcs
0.70.0 as that release requires, so a host can hold its engine pin equal to the one this read API
links. It computes nothing from the new kinds: the timeline serves each as a record of its own, the
browser files both under its sessions by their `conversation` word, and the every-kind corpus
carries a `conversation-fresh` in the engine's own shape. Its oneharness-core, onejudge and
onemessagebus requirements are the ones 0.123.1 resolved. The move is announced as a break: it
carries this crate from onepipeline 0.123 to 0.124, whose re-exported engine types change.

0.124.1 is the engine that adds `onepipeline plan review`, which offers each open record of a plan
lacking a valid attestation to the plan-edit hook (`op: "review"`) and records each pass as that
attestation. It also lets a manager retitle a running node whose change request is not yet on the
run's record (onepipeline#1166), carrying the accepted title into the local squash subject or the
hosted change request, and lets the read commands accept the public id a run's launch recorded
as well as its run id (onepipeline#1659). Neither reaches what this crate serves: such a retitle is
journalled as the `change-retitled` record 0.124.0 already wrote, and this crate's routes still
name a run by its run id. It journals no new kind and changes nothing this crate serves. This
crate moves to it so a host can hold its engine pin equal to the one this read API links; it is a patch within 0.124,
whose re-exported engine types are unchanged, and every other library its lock resolves stays put.

0.128.0 is the engine whose plan nodes name the repository skills their worker must use
(onepipeline#2004): a schema-3 node carries `skills`, mapped from task metadata
`onepipeline.skills`, each located in the node's repository where the plan is read and again in
its worktree before the worker starts, so a missing one refuses the plan before anything is
dispatched. The names reach the worker as its member's `required_skills` through oneagentgraph
0.18.0, oneharness-core 0.37.0 delivers each and records the delivery (run report schema 0.17),
and onejudge 0.27.0 lists them to the judge and records them in its report (schema 15). The move
crosses three engine minors on the way: 0.125.0 links the onejudge and oneagentgraph that compact a
paused member's conversation, journalled as `conversation-compacted`; 0.126.0 carries a retained
dispatch's task in a file rather than one argument; and 0.127.0 adds `onepipeline hook migrate`,
which moves a run's launch-recorded hook onto a replacement and journals it as `hook-migrated`.
This crate moves to it, with every sibling at the release 0.128.0's own lock resolves —
oneagentgraph 0.18.0, oneharness-core 0.37.0, onejudge 0.27.0, onevcs 0.71.2 and the onetaskgraph
family 0.18.1, onemessagebus staying 0.11.2 — so a host can hold its engine pin equal to the one
this read API links, which is what lets that host adopt node skills at all. At this release the
read API served nothing new: no route, payload shape or schema version moved, and the graph's plan
task gained no `skills` key, because the wire's plan-task shape named its fields and that one was
not among them. That is no longer so: since 0.134.0 (below) the graph's plan task serves a node's
`skills`, each with the link its dispatch recorded. A node's skills are also read back where the
journal already carried the plan — the `run-started` record the timeline serves as recorded — and
a journey launches such a run with the pinned engine and holds both. The timeline serves `hook-migrated`, `conversation-compacted` and oneagentgraph
0.18.0's `judge-verdict` each as a record of its own; the browser files the first under its
recoveries by an exception, the other two under its sessions and verifications by their
`conversation` and `judge` words, and the every-kind corpus carries a `hook-migrated` in the
engine's own shape. The move is announced as a break: it carries this crate from onepipeline 0.124
to 0.128, whose re-exported engine types change — `ApiError::from_engine` takes 0.128's
`onepipeline::Error`.

0.129.2 is the engine whose plan human steps approve through a host's configured approval
adapter (onepipeline#2009, #2019): a `kind: human` node's `onepipeline.human_item` may carry an
`approval` naming one of `human_items.approval_adapters` and the reference it approves, filled
from an earlier step's outputs, and the item raised for that step carries the reference as
`approval` and the binding as the new `approval_action` (`{adapter, choice?}`, the choice that
approves when the item is a question). Completing the task, or answering the question with that
choice, runs the adapter before the step is attested; reopening it runs the adapter's undo and
leaves the item open to approve again, after its step is attested too. 0.129.1 links onetaskgraph
0.18.3 and journals each plan-store request a board did not answer as `store-request-unanswered`.
This crate moves to it, with the onetaskgraph family at 0.18.3 and every other sibling where
0.128.0 left it — oneagentgraph 0.18.0, oneharness-core 0.37.0, onejudge 0.27.0, onevcs 0.71.2,
onemessagebus 0.11.2 — because a read API linking 0.128 refuses the whole human-items list once
the journal holds one item carrying `approval_action`, which left the Action items page empty.
The human-item routes serve the field as the engine records it, the checked-in human-item schema
and the browser's generated types and strict decoders gain it, and the browser files
`store-request-unanswered` under its failures by an exception. The move is announced as a break:
`ApiError::from_engine` takes 0.129's `onepipeline::Error`.

0.130.0 adds confidentiality domains: a node whose dispatch runs sealed in a domain records its
domain and only the shape of its activity — each turn record's kind, tool category and length,
never its text — and keeps its whole conversation encrypted in the domain's store. Its read API
carries `ReadingNode.domain`, `NodeActivity.domain` and `NodeActivity.sealed`
(`SealedActivity { turns, tool_calls, messages, chars, last_at }`), `transcript::Resolved::Sealed`
for a sealed record and `AgentSession.domain`, and `views::transcript::unseal` opens a sealed
node's sessions with a key its caller supplies, audited under the caller's reader. This crate
moves to it, with oneagentgraph 0.19.1, oneharness-core 0.40.0, onejudge 0.29.0, onevcs 0.73.0
and the onetaskgraph family at 0.18.5, the releases 0.130.0 requires. A sealed node is served by
its domain and its records' shape on every route, and its whole conversation only by
`POST /api/v2/runs/{run}/nodes/{node}/unsealed` to a body carrying the domain's key, under the
reader `dag-view` (`docs/contract.md`). The move is announced as a break:
`ApiError::from_engine` takes 0.130's `onepipeline::Error`.

0.133.2 is the engine carrying both fixes to the largest measured drains on a host's shared
GitHub allowance: 0.133.1 links onevcs 0.73.5, whose publication watch reads each check execution
once (onepipeline#2050, onevcs#632), and 0.133.2 copies to the board only the task a human-items
write wrote, retrying an owed projection by its own next write or a rate-limited recovery pass
(onepipeline#2044, #1703). A host holds this reader to the engine its dispatches run, so it could
adopt neither fix until this line moved. Between them 0.131 to 0.133.0 add a domain's reply
export, keep a private task's identities out of a public branch name, wait on cross-run
dependencies and report each pending note's wait in status; every field they add to a record this
crate serves is optional and passes through as recorded. This crate moves to it with onevcs 0.73.5,
onejudge 0.29.1 and the onetaskgraph family at 0.19.2, the releases 0.133.2 requires, and every
other sibling where 0.130.0 left it. onetaskgraph 0.19's GitHub plugin files a created issue on its
board through `createIssue`'s `projectV2Ids`, reads the board item back with `CREATED_BOARD_ITEMS`
and writes its fields in one `WRITE_FIELD_VALUES` batch, so the loopback board
(`tests/support/github_board.py`) answers those documents; and it refuses an environment
`default_sources` naming a source its configuration lacks, so every server and CLI a journey starts
meets none of the suite's own `ONETASKGRAPH_*` settings. The move is announced as a break:
`ApiError::from_engine` takes 0.133's `onepipeline::Error`.

0.134.0 is the engine that records which `SKILL.md` each required skill of a dispatch resolved to
(op-skill-links): each dispatch requiring a skill journals `skills-linked`,
`onepipeline::skills::SkillsLinked` (`{attempt, skills: [{name, link}]}`), whose `link` is
`onevcs::FileLink` — a permalink at a commit the worktree's GitHub origin carries, or `unlinked`
with onevcs's reason (`not-on-host`, `no-web-host`, `outside-repository`, `unreadable`). The record
is the journal's alone, never a write-back key, because the repository it links may be private.
This crate moves to it with onevcs 0.73.6, the release 0.134.0 requires, and every other sibling
where 0.133.2 left it. The graph's plan task now serves the node's `skills`, one `{name, link?}`
per skill in authored order, with `skills_attempt` (the attempt of the node's latest dispatch that
recorded links) and `dispatches` (how many times the node was dispatched), each link read through
`SkillsLinked` and served as recorded (`docs/contract.md`); the browser files `skills-linked` under
its lifecycle by an exception, and the every-kind corpus carries one in the engine's own shape. The
move is announced as a break: `ApiError::from_engine` takes 0.134's `onepipeline::Error`.

0.135.1 is the engine that lists a plan's outputs beyond its tasks (plan-outputs):
`onepipeline::verbs::plan_outputs(project, &TemplateOptions)` answers `templates::PlanOutputs`,
every document the linked store files under the plan's project that was rendered from a name the
host's template root registers with `plan_output: true`, each with its attestations and whether
each holds. This crate moves to it with the onetaskgraph family at 0.20.0, the release 0.135.1
requires, and every other sibling where 0.134.0 left it, and serves that listing verbatim as
`GET /api/v2/projects/{project}/outputs` (`docs/contract.md`). The move is announced as a break:
`ApiError::from_engine` takes 0.135's `onepipeline::Error`.

0.141.0 is the first engine that links beside `onebudgetspec-ui` 0.3.0: that crate's provider
requires onevcs ^0.77.1, whose git2 0.22 links libgit2 as `libgit2-sys` 0.19, and every engine
before it requires an onevcs whose git2 0.21 links the same native library as 0.18, which cargo
refuses in one binary. This crate moves to it with onevcs 0.78.1, oneagentgraph 0.22.0, onejudge
0.31.0, oneharness-core 0.44 and the onetaskgraph family at 0.22.0, and to Rust 1.99, which
`onebudgetspec-ui` declares. The lock holds a second onevcs, 0.77.1, which only that provider links.
Two things the engine does moved with it. `plan_outputs` checks a listing's attestations as one
batch and reads the plan again for its digest, so one listing opens a local store's documents
folder three times rather than once. And an adopted run takes each settled item's status from the
store, which reads an issue closed as completed as `done`, so it no longer moves that item's card
where the card still says otherwise. onejudge writes report schema 17. The move is announced as a
break: `ApiError::from_engine` takes 0.141's `onepipeline::Error`.

0.141.5 is the engine that lets a released retry of a held sealed branch be preserved
(onepipeline#2153), which it gets by linking onevcs 0.80.1. A host holds this reader to its
engine's events schema and counts a new kind as a change to it, so it could adopt neither that nor
the two releases before it that name the check holding a sealed export until this line moved.
Between 0.141.0 and 0.141.5 that schema goes from 2.16.0 to 2.18.0: 2.17.0 gives an `export-held`
`node-settled` the `held_by` checks that held its branch, and 2.18.0 adds one kind, `send-held`,
`{export, held_by?}`, for each question, proposal, reply or follow-up draft a sealed process's
domain held. Both are fixed words and counts alone, so a sealed node's timelines serve them as
recorded; the browser files `send-held` under contention by its `held` word, as it does
`node-held`, and the every-kind corpus carries one. This crate moves to it with onevcs 0.80.1, the
release 0.141.5 requires, and every other sibling where 0.141.0 left it. The engine's public types
move within one `0.141`, so the move is no break of this crate's surface.

0.142.0 is the engine that records what started a run (onepipeline#2163): `launch.json` and
`RunSummary` carry `launched_by`, `{run_id, node_id?}`, for a run started from inside another, read
from the environment every command step and dispatch carries, so a launcher passes nothing. This
crate reads it into a sidebar row's `parent` and `parent_node` (schema 36, `docs/contract.md`),
which the browser draws a launched run on its step from. It also runs a host's
`sealed_export_command` before a sealed branch's export, whose ending an `export-held` settlement's
`held_by` names: events schema 2.19.0, with no new kind. Every sibling stays where 0.141.5 left it.
The move is announced as a break: `ApiError::from_engine` takes 0.142's `onepipeline::Error`.

0.144.0 is the engine that tells a document in a tracker by what its issue records
(onepipeline#2182), which it gets by linking the onetaskgraph family at 0.23.0. In GitHub Projects,
and in Linear with `plans: issue`, an issue is a document exactly when its metadata slot holds
`onetaskgraph.title_template`, the one line it is titled from (`"SPIKE: {{ title }}"`, or
`"{{ title }}"` for no label). Its title decides nothing: one titled `DESIGN: ` or `SPIKE: ` without
the key is a task, where 0.22.0 read a `DESIGN: ` title as a document and every other title as a
task. So this reader has to link the store its host's engine does, or it draws a finished spike
report as a task nobody is working on. That store also refuses a copy that would void a review by
dropping a link's title, which nothing here asks of it. 0.143.0, between, adds `--label` to
`unpublished --discard`, a verb this crate does not call. Neither moves the events schema. This
crate moves to it with the onetaskgraph family at 0.23.0, the release 0.144.0 requires, and every
other sibling where 0.142.0 left it; no route or field changes. The move is announced as a break:
`ApiError::from_engine` takes 0.144's `onepipeline::Error`.

0.144.1 is the engine whose human items belong to the project their run is listed under
(onepipeline#2180). An answer used to reach only the run that asked, or the live runs of a plan its
item named, so one given on the Action items page after planning ended went nowhere. It now
reaches every run of that project that has not ended, once each as a non-blocking `human-item`
surface, a batch as one; where none is live the engine keeps it for the next to start. This server
records and delivers an answer in its own process, so the page follows that rule only once this line
names the release. Every sibling stays where 0.144.0 left it, and no route or field changes.

0.144.2 is the engine that reads the files an agent changed. An agent's history holds each change as
an event of its own, `files_changed`, with a small summary and one diff, and this engine's
transcript reader resolves one to both, describes it in a line, relays it in the journal by
reference alone and, for a sealed node, by kind and size alone. This server serves the summary on
every timeline and conversation read and the diff from one route of its own (schema 38 and timeline
schema 20, `docs/contract.md`). Its `unseal` takes oneharness-core 0.47's `DomainKey`, so this crate
moves to oneharness-core 0.47.0, oneagentgraph 0.22.1, onejudge 0.31.1 and onemessagebus 0.11.3 with
it, the releases it requires. `ApiError::from_engine` takes the same `0.144` `onepipeline::Error`,
but the siblings' types in this crate's surface move, so the move is announced as a break.
