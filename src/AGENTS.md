# src/AGENTS.md

What this crate may and may not compute, and what it cannot answer at all.

The rule it serves is the root's: payload records come from the onepipeline SDK,
not from here. Everything below is the record of where that rule is currently
bent, so a reader of `src/payload.rs` and `src/store.rs` finds the reason beside
the code rather than in a repo-wide file.

## Computations proposed for the SDK

`src/payload.rs` and `src/store.rs` derive a handful of things the SDK does not
compute yet. Each one is presentation-worthy, so each belongs *there* rather than
here — until it lands, this list is the record of what an agent reading the CLI
cannot currently see that a human in the UI can. Do not add to it silently:
anything new here is a proposal to make upstream first.

- **A plan document a consumer can load.** `onepipeline` reads its plans out of
  the onetaskgraph store now and no longer publishes a loader, but `start` still
  writes `plan.json` and `RunPaths::plan()` still names it — so `payload::plan_of`
  deserializes that file itself, for the run whose journal this host cannot fold.
  The *schema* is still the SDK's `plan::Plan`; only the read is this crate's.
  Republishing a loader beside the path is the proposal.
- **The eight-way timing breakdown, and the per-party usage.** Both are the
  SDK's own fold and neither is recomputed here, and neither is fetched by
  process: a run-list row reads the `views::RunTelemetry` its bounded summary
  carries through `telemetry::of_aggregate`, and the **detail** reads the
  SDK's published fold, `onepipeline::telemetry::of_run`, over the view the
  route already holds, through `telemetry::of_run`. No `onepipeline` binary is
  run by this server, for anything. What is this crate's is the boundary —
  `telemetry::validated` — that holds either document to the producer's own
  contract before a timing is served out of it, so a row and the detail opened
  from it read one document through one rule.
- **How a run is being driven, over the bounded document.** The SDK's
  `views::liveness_of(&RunSummary)`, which `src/liveness.rs` calls. **It reads
  its answer partly out of the process environment**: the channel — the half
  of the answer no summary carries, whether a *blocking* surface is
  outstanding — is opened under the runs root `ONEPIPELINE_RUNS_DIR` names
  rather than under one the caller hands it. The binary exports that root
  from `--runs-root` before serving requests (`src/main.rs`). An SDK that
  takes `liveness_of(root, &RunSummary)` would remove this environment coupling.
- **A queue read that makes no directory.** `verbs::channel` is the whole
  `channel queue` verb, and opening the queues it reports creates the run's
  `channel/` directory when there is none — so a listing that reached for it on
  every row would write into every run it listed, and a run being removed from
  under the server would come back as an empty directory. The SDK's own listing
  row keeps the rule its `ChannelState::queue` states — *a run with no channel
  directory has no surfaces, and a read makes no directory in its place* —
  behind a crate-private type, so `payload::unread_surfaces` keeps it here,
  through the SDK's own `RunPaths::channel_dir()`, before it calls the verb.
  A `channel` that reads without creating removes the check.
- **The verbs a run is reached with after launch are the SDK's, wrapped.**
  Every route after the read surface in `docs/contract.md` is
  `onepipeline::verbs` over this crate's envelope, and nothing here
  re-implements one. Where a verb's SDK result is a folded view with the SDK's
  own renderer as its presentation — `status`, `results`, `goals`,
  `transcript`, `host` — the route answers that **rendered** text beside a few
  typed facts, because a typed projection of a `RunView` would be this crate
  inventing the record the CLI does not print.
- **A dispatch id.** The journal stamps a dispatch with its run and node but
  mints no id for it; schema 10 serves one, so `payload::dispatch_key` derives it
  from the pair. That pair addresses the node's dispatch endpoint across retries;
  the round that used to be its third part is not a thing any run has.
  Schema 13's `dispatch_group` additionally distinguishes the graph stream and
  opening producer identity. `stamp_dispatch_groups` folds ownership, labels and
  ordering over the unfiltered journal so a reading cannot renumber dispatches
  or lose their drafter groups.
- **An opaque session key.** The raw launching session id may be sensitive and is
  never served, so runs are grouped by a digest of it.
- **The run list's order.** `RunStore::page` serves the SDK's own `Listing`
  order — most recent progress first, ties on the id — which the summary document
  stores `last_write_at` to make answerable without a fold. `onepipeline runs`
  orders by run id, so the two listings still disagree about what leads; the
  ordering itself is no longer this crate's to compute.
- **A verification record from stored evidence.** onepipeline's event vocabulary
  names no verification, so `payload::evidence` reads one out of what a node
  *kept*: each `ArtifactRef` on one of its events, with the verdict and bounded
  prose of the event that stored it. The interval it is drawn over is the two
  neighbouring records that bracket it — the tightest one the journal holds.
- **The graph-level summary of a node's sessions.** `payload::role_rollups`
  counts a node's dispatched sessions per *pair* of roles so the graph reading is
  a reading rather than a download: a node that dispatched two hundred of them is
  two hundred spans at `scope=node` and one per category at `scope=run`. The SDK
  counts neither.
- **The interval one dispatched session ran over.** `payload::session_interval`
  uses the session's own first and last records, joining member records by
  `{stream}.{member}` and graph records through their stream. A settlement or
  external closure proves the session ended without extending its work into
  another session's time. Both timeline scopes use this reading.
- **The party a record's session ran under.** `transportRoleSchema` is a pair
  with `agentRoleSchema`, and nothing stamps the transport half as such;
  `payload::transport_role` reads it off the record — the `role` `oneagentgraph`
  writes where it writes one, else the graph `member`, else the persona — and
  falls back to the agent side, which is the one side every dispatch has.
- **Which member a session was, read against the run's own declarations.** The
  other half of that pair is the member name the run recorded for the session,
  and `payload::DeclaredMembers` serves it exactly where one of the run's
  graphs declared it: `store::RunStore::declared` reads `oneagentgraph`'s run
  record for every graph run the launch record's `graph_run`/`observer_runs`
  name and every stream the journal relayed from that library — the record
  carries `declared_members` — out of the state directory the engine itself
  resolves (`ONEAGENTGRAPH_STATE_DIR`, else `~/.local/state/oneagentgraph/runs`;
  `store::GRAPH_RECORDS_ENV`, restated because the sibling declares it privately
  in its binary, as the engine restates it too). So a server run where the
  engine ran reads what the engine wrote and needs no flag for it, and a server
  run elsewhere sets that variable. No member and no role word is kept here —
  that is the whole point, and closing the vocabulary again over any host's
  names is the regression timeline schema 10 and telemetry 17 fixed. A
  stamped member no declaration names is served as nothing and the persona
  beside it is never consulted; a session that stamped no member is read by its
  persona, and served only where a declaration names that word. The judge's lane
  is no exception: the judge is a party of a two-party member and not a member,
  so `payload::judge_conversation` and `payload::judge_span` serve it under the
  supervised member's own word, read exactly as the agent side's is, and
  `payload::JUDGE_PARTY` is only the transport that tells the two sides apart —
  the engine's run-level lane is the one lane that is not a member's. A run on a host where the state directory is missing, or where the
  records were written by a later `oneagentgraph` this build refuses, serves
  every session with no role — reported nowhere, because the server cannot tell
  a graph that declared nothing from a record it could not find; the SDK
  publishing the declarations beside the run would close that.
- **What each surface came to.** A surface's records are written apart — queued
  on the node it is about, taken by `next`, answered by a `planner-replied` the
  driver journals under no node — and the engine folds none of them together
  for a reader, so `payload::SurfaceStates` joins them by surface id and by the
  correlation the reply echoes, over the whole reading, and every record of a
  surface serves the result as `surface_state`. The live index keeps the same
  fold and touches every owner holding a record of a surface that moved. A
  per-surface fold the SDK published beside the channel's records would
  replace it: that is asked of the engine in
  <https://github.com/nickderobertis/onepipeline/issues/1702>, and the fold
  stays here until it ships.
- **The last account of each observed check.** `onevcs` reports every transition
  of every check it waits on, and `payload::observed_checks` keeps the last of
  each with the state it moved from. The transitions themselves are still served,
  as the node's own records.
- **Which of three accounts of a node's status is the one to serve.**
  `payload::node_statuses` serves the engine's `statuses()` word, the one
  `onepipeline status` and `results` print, so no two views can show a node two
  words. What the journal settled for the node, then what the run's own
  `result.json` held, is kept as the node's outcome where it differs, and is the
  whole account for a node the graph does not carry. The SDK exposes those
  accounts separately and rules on none of them, so the ordering lives here.
- **Whether an in-flight node's turn can be redirected.** `payload::node_control`
  answers, per node the run has in flight, what `onepipeline`'s reconciler answers
  by pulling the lever — which a read surface must not do, because serving a run
  would then interrupt it. What it can read is the same stream the engine
  reads its `TurnAddress` from: whether a member is in a turn this run can address,
  and the record of every interrupt anybody has already pulled, which
  `oneagentgraph` publishes for *every* attempt carrying its own reason.

  **What it deliberately does not do is claim to know the harness's answer.** The
  published stack exposes no authoritative *current-turn* control state to any
  process but the one running the turn, and each route out is closed for a reason
  worth writing down, because the next person to try will find them in this order:

  1. `onejudge::Report.control` is the authoritative answer, and onejudge reports
     it **only on the finished run** — its own words. `oneagentgraph`'s
     `record_control` states the consequence: "a member that spent its whole life
     on a harness with no lever looked addressable until now."
  2. `onejudge::Provider::control()` *is* live and authoritative, and it is an
     in-process accessor (`self.control_outcome.borrow()`) inside the member's own
     process. It is serialized nowhere while the run is in flight.
  3. `oneagentgraph`'s `control.json` is written at spawn as an unconditional
     provisional `Turn::Open` for **every** member, whatever its harness, and
     replaced with the real answer only at finish. Reading it live would report
     every in-flight node as reachable — worse than reading nothing. It is
     also unaddressable here: the member's scratch path reaches the journal only
     on `member-settled`.
  4. The control protocol has no probe. `oneharness_core::domain::control::ControlVerb`
     has exactly one variant, `Interrupt`, and an interrupt with no input still
     aborts the turn. Learning the answer costs the turn.

  A **previous** dispatch's report is not a substitute, and must never be read as
  one: `provider.control` is asked for per run and `Provider::reset` puts the
  outcome back to `NotRequested` for the next, so a settled report describes a
  dispatch that is over. `tests/e2e/server.rs` holds that line with a node whose
  earlier member settled reporting `control: null` and whose re-asked dispatch's
  turn must still read as addressable. Under rounds those two were told apart by
  their round labels; there are none, and the reading must still not borrow the
  old answer.

  So the field is `addressable`, and it means exactly what this crate can prove:
  **this run has a turn it can address for that node**. It is the engine's own
  precondition for delivering a note. Naming it `interruptible` would have been the
  overclaim a planner acts on — whether the harness *takes* the redirection is
  onejudge's `control`, which is the answer none of the routes above can supply.

  The upstream change that would make it one, and the only one that will:
  onejudge reports `control` for the *running* conversation rather than only the
  finished one, and `oneagentgraph` writes that answer into `control.json` at spawn
  and relays it — at which point this reading becomes a read rather than a fold.
  A smaller one beside it: `onepipeline` publishes `edits::Operation` and
  `edits::Delivery`, which `payload::edits` copies as wire strings for want of a
  type to gate against.

## The server acts as one launching session, and writes to runs

`onepipeline-api serve --session ID` (else `ONEPIPELINE_LAUNCHER_SESSION`, else
unattributed) is the identity every stop is judged by.
The SDK's listing reads a run's channel under `ONEPIPELINE_RUNS_DIR`, and its
advice reads `ONEPIPELINE_LAUNCHER_SESSION`, so `serve` exports both from
`--runs-root` and the resolved session before serving requests. Run driving
belongs to the engine CLI; this server retains no driver process.

## Where a reader's filter may reach, and where it may not

`?filter=` is this crate's own — the CLI is told once, at launch, what to put on
a stream, and a read API is asked per request by a reader who did not launch the
run. `src/filter.rs` owns the grammar (duplicated per repository by design, like
the envelope) and the two profiles every run answers to; `src/store.rs` resolves
a request's spec against the run being read.

**It reaches exactly two places, and both are listings of events:** the events a
timeline span carries (`payload::Lens`), and the transcripts a detail carries
(`payload::conversations_under`). Beside them sit the two change tokens an open
stream compares — `payload::signature` and `payload::conversation_signature` —
which are filtered for the same reason: the stream invalidates rather than
restating state, so a run whose only new records this reader excluded has not
moved as far as they are concerned.

Everywhere else reads the **whole** journal, whatever the filter said. Every
status, settlement, decision, count, piece of evidence and timing a payload
carries is a fold, and a fold taken over a narrowed store is a different answer
about the run rather than a narrower listing of it — `node_control` under a
decisions-only filter reported every in-flight node as having no member, which
is the opposite of the truth on the one field a planner decides whether to cancel
by. `tests/e2e/server.rs`'s `a_filter_shapes_the_response_and_never_the_run` is
the guard, and it is the test that caught it.

Two consequences worth stating because they look like oversights:

- **The telemetry document is asked for unfiltered.** It describes the run, not
  the reading of it, and a reader narrowing their attention must not be told the
  run spent less time than it did.
- **The turn numbering is built over the whole store.** A turn's id is its
  position in its session's transcript, so numbering a filtered store would hand
  a client an id naming a different turn than the one the transcript route serves
  under it.

## What the siblings record and this crate reads

`onevcs` and `oneagentgraph` are independent tools with general integration hooks
only — neither knows this stack exists — so what they record is quoted in
`payload::vcs` and `payload::graph` beside the payload each one carries. Those two
modules are the inventory; do not restate it here. Both libraries declare their
vocabularies to a consumer at the versions linked here, so those copies are held
to the producers' own types by `tests/contract.rs` rather than to a second reading
of the wire — with the two exceptions each module names where it declares them.

`onepipeline`'s own vocabulary is an enum this crate imports, with one exception:
the compiled operations an `edit-committed` carries. That library declares
`edits::Operation` and `edits::Delivery` in a private module, so `payload::edits`
quotes their wire strings on the same terms as the `onevcs` ones above. What is
public beside them is the submitted `channel::Command`, and `tests/contract.rs`
gates this crate's reading against it.

`oneagentgraph` declares its own vocabulary in a public module, so
`tests/contract.rs` holds this crate's copy of it to that library's types. So
does `onevcs`, whose `event` module is private but whose crate root re-exports
`EventKind`. **A private module is not the same as an unreachable type — read the
crate root before concluding a gate is unavailable.** Where a payload *value* is
genuinely undeclared to any consumer, the fixture — written in the records that
library emits — is the whole of the gate, and the constant says so where it is
declared.

**A deleted variant is the one case a moved pin makes worse, and `gate-verdict` is
it.** `onevcs` states the rule this crate depends on — a kind is retired by keeping
it recognised and inert, never by deleting it — and records that `gate-started` and
`gate-verdict` went with the host-run gate in its 0.11.0 before that rule was
written down. So `vcs::GATE_VERDICT` is read here with no declaration behind it and
will never have one again, while the runs that recorded one are still runs an
operator opens. It is the only name in `payload::vcs` on those terms, and the
suppression beside it says so.

**Gate a copied vocabulary against the type that writes it, never against one
that merely declares it.** `oneagentgraph` used to declare an `event::Usage` it
never wrote — it relays a settling member's usage copied verbatim out of the
onejudge report — and gating this crate's copy against that declared-but-unwritten
type is what let six keys drift until every served cost and token count read
`null`. Its 0.3 spells that type the way the wire always did, so the two
declarations now agree and `tests/contract.rs` asserts both; the rule stands
whatever they happen to say, because the next one to disagree will do it quietly.

**`payload::vcs::SILENT_ON_PUBLICATION` is a negative list on purpose.** A
publication span opens at the first relayed record that is not one of them.
`onevcs` adds to its vocabulary, and naming the publication steps positively
instead would silently open the span late every time it did. A `fetch` is on that
list although that library also fetches to publish: the record does not say which
of the two it was, so opening a publication on one would open a publication for
every node ever dispatched.

Two readings of a record are the producer's and not this crate's. A verdict is
read in the words the library that wrote it uses — `onevcs` rules a gate `pass`,
says whether a push was `accepted`, and treats three check conclusions as not
blocking a merge — because reading a check's `completed` as a pipeline status is
what would make every passing check look like a failure.

**A turn record is a `turn-started` or a `turn-completed`, and nothing else.**
`oneagentgraph` stamps a `session` label on the `turn-*` kinds and on no other,
so a `member-settled` or a `member-died` can never *be* a transcript turn, and
the count beside a node has to agree with the transcript opened from it. A
`turn-activity` and a `turn-interrupted` are published from *inside* a turn and
are not turns either. `payload::is_turn_record` and
`payload::conversation_document` must agree on all of this: a turn's id is its
position in the transcript and the timeline numbers the same session by the same
rule, so a kind admitted by one alone leaves a plotted moment pointing at the
wrong turn.

**And a turn record of the *other party* is not a row of the transcript.** A
two-party member relays both sides into one session and each side numbers its own
turns from 1, so `payload::relayed_turns` keeps the agent's records and drops the
supervisor's: what the supervisor was asked is the agent's last reply, what it
said is the agent's next instruction, and both already reach a reader on the
agent's own turns. Serving its records as rows put the agent's reply on the user
side of a row of its own — which is what an operator sees as the agent answering
itself — and read every two-party dispatch at twice its length; against a stored
report, whose turns are joined by the number, it matched each of the report's
turns to both sides and served every one of them twice. `payload::agent_turn` is
the predicate, and a record naming **no** party is the agent's: the producer that
predates the party runs one side, so there is no other side for it to be.

**A summary belongs to the turn record before it, not the one after it.**
`oneagentgraph` opens a turn and *then* streams its activities. One published from
inside the supervisor's own invocation belongs to no row and is dropped rather
than folded onto the agent turn before it, which would bill one party's tools to
the other.

## The report a settled member left, which is what a transcript is

The journal records *that* a session reported and what tools it called, and none
of the prose, the tool returns or the per-turn cost and clock — so a transcript is
the **stored onejudge report**, and `payload::conversation_document` reads it.
`onejudge` is *linked* for that, not copied: a whole versioned document this
repository does not own is exactly what a second source of truth is made of. It is
unpinned for the reason `oneagentgraph` is — `onepipeline` resolves it and the
lock follows.

**The report is the set of turns, not only their content.** A producer brackets
some of a member's turns with `turn-started` and some members' with none at all, so
the journal is not a listing of what a dispatch had. Every turn the report recorded
is a row.

**And where the run holds a report, a record that numbers no turn is not one.** The
single `turn-completed` `oneagentgraph` 0.2 published per *dispatch* carries the
member's whole total; beside the report's turns it is a turn the report does not
have, billed for all of them. Its figures are the **run's** usage and are served
there. Where the run holds no report it is the only account of that dispatch and is
served as the row it always was. That producer has since corrected itself — 0.3
numbers every `turn-completed` and names the party that took it — so the rule now
reads the records already on disk rather than the ones being written, and it is not
retired for that: those runs are still opened.

Four joins, each the one the obvious alternative gets wrong:

- **A session to its report, by `{stream}.{member}`**, which is how a session id
  is minted — so do not add a `session` label upstream for it.
- **A turn to its measurements, by the producer's own `turn` number**, not by
  position: a turn that called no tool relays no `turn-started`. The number is
  enough only because the rule above has already dropped the other party's
  records; over both sides it matches twice.
- **A figure to the turn that spent it, off the attribution candidate that
  `ran`**, never off the report's top-level `usage` — that is the dispatch's
  total over both sides, and would repeat on every turn.
- **A clock to the side that reported it, `telemetry.sessions` at `role: agent`
  alone.** The report's two `role` vocabularies are different closed sets, and in
  practice every row one holds is the judge's, so matching by index puts the
  judge's clock on the agent's turn.

A report absent, uncopied or unreadable is "the report says nothing", never "the
session recorded nothing".

**The chain a turn's invocation fell through is served whole, and verbatim.** A
turn's `harness`, `model`, `status` and `failureKind` are read off the candidate
that ran, and the identities the chain tried before it — with the reason each
fell through and the kind oneharness classified — are on no field of that shape.
So `payload::with_attribution` puts the report's own `HarnessAttribution` for the
turn on its `unknown` map, serialized by `onejudge`'s own derives, rather than
restating any of it: the failure kinds and fall-through reasons are
`oneharness-core`'s closed sets, and `tests/contract.rs` holds every word the
fixture reports carry to those enumerations. The refusal that made this crate
move its pins reaches a reader that way and no other — a harness that would have
run a turn under a model other than the one asked for is refused before a token
is spent, as `model_mismatch` on the candidate and `model-mismatch` on the
fall-through.

**And it is the whole of what any run holds about the judge that supervised the
dispatch.** A plan node dispatches one graph member — `worker`, in
`graphs/node-scope.yaml` — and the judge runs *inside* onejudge, so nothing
relays a judge session as a transcript and no producer change here can. The
report does, once the member settles, which is why `payload::judge_conversation`
and `payload::judge_span` exist at all. Before it settles there is no report, so
`payload::live_judge_conversation` serves one turn per judge call the run's
pointer file names for the session — the line the engine writes as each call
begins — supervisor and verdict judge alike, and falls back to the member's
`oneharness-session` records `{role: judge}` where the pointer file names none;
no conclusion is served until the report exists. `docs/contract.md`'s schema 31
and timeline schema 19 are the source of that rule (the manager's ruling `a0` on
live judge conversations, superseded there only for a running verdict judge).

Three constraints on that reading, each because the obvious alternative is worse:

- **The report's `role: judge` `SessionLink` rows are the gate.** They are the
  only per-turn bounds any report here holds for that side, so a report holding
  none has no judge turn to serve — an empty conversation would say the judge
  recorded nothing, which is a different fact.
- **A judge turn is transcribed from the history record its call wrote, and tied
  to the worker turn it ruled on by plan `a0`'s rule, never by position.** The
  report keys no text to one, but every judge call writes a oneharness history
  record, located through the report row's `history_id` and the attribution's
  `history_file` (or the member's `oneharness-session` records) and read through
  the artifact route's reader (`RecordedTurn`). `payload::JudgePlan` is the one
  reading both `judge` and `judged_by` come from, so the two directions cannot
  disagree. Kind is the record's `labels.role` and, where no `labels.judge` key
  vouches for it, the report's `processes[]` op — never the harness, because one
  harness runs both the supervisor and the verdict judge. A turn no source locates
  keeps its bounds and says so rather than borrowing another call's words.
- **Its conclusion is keyed to the dispatch, not to a turn**, so it is one closing
  turn rather than smeared over them: its verdicts and completion reason are its
  `assistant` text, and stay on its `unknown` as they were first served.

**What each judge of a stacked panel decided is keyed to the turn it judged, and
served on that row.** A report's `judge_decisions` holds one entry per supervisor
turn, numbered by the agent turn that supervisor turn judged — the number every
join above already uses — so `payload::judge_decisions` puts each judge's
`JudgeDecision`, serialized by onejudge's own derives, on that agent turn's row as
`judges` and on no other. Not on the judge's own conversation: nothing keys a
panel member's decision to one of its turns. Where the run holds no report, the session's `judge-decided`
records fill the same field, joined the way a settlement is — `{stream}.{member}`,
because they carry no `session` label — and they are never turns:
`payload::is_turn_record` does not admit them.

**A judge row is joined by its label as well as its side and turn.** A stacked
panel runs every judge on the same supervisor turn, so their `telemetry.sessions`
rows and attributions share a `role` and a `turn_index` and differ only by the
`judge` label onejudge 0.10 stamps on each. `payload::attributed` asks for that
label, and absent matches absent — the agent's records and a panel of one carry
none — so each judge's row is served its own model, usage and chain rather than
the first judge's.

## The live half, which is the only half a running dispatch has

A report exists once a member settles and a member that dies never writes one, so
a session's own records are the whole of what a reader of a dispatch still in
flight can be shown. `payload::live_transcript` fills those turns from them, into
the fields the report fills.

**Where a session has both, the report wins and the live records are not read at
all.** A merge of the two can disagree with itself about one turn — a text the
journal bounds against the whole of it — so `payload::conversation_document`
builds the live reading only where no readable report was found, which makes the
precedence a property of that function rather than a habit of its callers.

**Two records describe one turn, and one turn is one row.** Everything that lists,
counts or numbers a turn goes through one fold, `payload::Transcripts`, so the count
beside a node, the transcript opened from it and the id the timeline addresses it
under cannot disagree. That fold is also the one place a stored report is read, and
a row the report alone holds is addressed by nothing on the timeline — nothing
relayed it, and the dispatch span is what opens the transcript. The grouping join is the producer's `{turn, role}` and nothing
else: `oneagentgraph` 0.2 emits one `turn-completed` per *dispatch*, from
`settle_report`, carrying the member's whole total rather than any turn's, so
closing a turn by proximity would bill one turn for all of them.

**This vocabulary is declared, and is gated against its declaration.** The
`oneagentgraph` linked here is whichever one the pinned `onepipeline` resolves, and
0.4 publishes `TurnStarted`, `TurnMessage`, `TurnCompleted` and `TurnActivity` as
types — so every name in `payload::graph` but one is a field or a variant
`tests/contract.rs` holds the copy to. The one that is not is `TOOL_RESULT`: a
call's kind is the producing harness's own word, served through verbatim, so that
library types the field as a `String` and closes only the observation's spelling
inline. Moving the SDK pin is what retired the rest, and this is what it left.

**A fixture keeps writing the older shape on purpose.** A `turn-started` carrying
a number and nothing else is what every run recorded before that correction holds,
and those runs are still read: a record with no party on it joins nothing and its
turn is served as it always was. Both shapes are in `write_lanes`.

## The one store this crate opens that no run owns

Every turn's words are read from outside the runs root: `oneagentgraph` 0.8
publishes a `transcript` reference on each `turn-started`, `turn-message` and
`turn-activity` and copies nothing, and a `oneharness_session` artifact is a
pointer at one invocation. **All of it is read through the linked engine's
`views::transcript` resolver, in `payload::transcript`, and through nothing
else** — the CLI's `transcript`, `monitor` and `watch` read the same entries by
the same rules, so the browser and the agent describe one call in the same
words. A reference that resolves to nothing is served as the resolver's own
`transcript unavailable: <path>: <why>`, never as a blank. The one other read of
that store is `payload::closing_record`, which takes a closed invocation's
*facts* — harness, model, status, timings, usage — off its closing record for a
harness span's bounds and the artifact's `content`; the resolver carries none of
them. Two records name an invocation, in one spelling — the
`oneharness-session` envelope a member's turn relays, and a line of the run's own
**pointer file**, which the engine has every oneharness under any of its
launches append (`onepipeline::agents`), so a nested turn no envelope relays is
still named; `verbs::agents` reads that file and nothing else. A run recorded
before references keeps its bounded copies, and `payload::transcript::Sources`
recovers a cut one whole from either of those two only where the whole entry
begins (or, for a tool's output, ends) with the copy — and a turn's reply and
outputs only from the invocation whose prompt that turn's own instruction copy
begins (`TurnSources`), because two turns can return one output. The constraints, each
because the obvious alternative is worse:

- **Link `oneharness-core`; never spawn the `oneharness` CLI.** A process is a
  second contract — arguments, output shape, version — that nothing here pins.
- **Read, never write, never lock.** `find_record_by_id` reconciles the store's
  index under an exclusive `flock`; a read surface must not stand in the way of
  the single writer the engine runs.
- **The record names the store; nothing here does.** No flag, no config key. A
  second source for that path is how a reader and a writer come to disagree about
  where the transcripts are.
- **Every component of the pointer is checked before it is used** — the two names
  as `contract::PathSegment`, the store as a `contract::NamedStore`, which is
  absolute and non-climbing. A record is external input exactly as a URL is, and
  joining one unchecked is the arbitrary-file read the retention contract exists
  to prevent.
- **And checking how a path is spelled is not confining where it lands.** Those
  checks are lexical, and every component they clear is still a name in somebody
  else's directory: a bare name that climbs nowhere reaches anywhere on the host
  if what it names is a symlink, which the store's project layer and its session
  files both can be. So the resolved path is proved to sit under a
  `contract::StoreRoot` — the store canonicalized, which exists only once the
  path has resolved to a directory, looked up and never opened: the store
  around a session is a host's whole history, and a read of one session opens
  that session's file and nothing else of it — and only what
  `Confined::Under` returns is opened. `Confined` is three-valued because a path
  that resolved *outside* and a path that resolved *nowhere* are different facts
  about the host: the first is said to the operator's log, naming the artifact
  and never where it went, and the second is a transcript that was rotated away
  and is served as the resolver's `missing-file`. Every reference a turn record
  carries is confined the same way before the resolver opens it
  (`payload::transcript::resolve`), and one that escapes is `unreadable`.
- **Remember what resolved, and only that.** A history file is append-only, so a
  resolved entry never changes; `payload::transcript` keeps a bounded memory of
  them so a live view does not rescan a turn's file for every record of it on
  every patch. An entry not written yet is looked for again on the next read.

## What the wire asks for and no record fills

Not derivations but gaps: a client's model has fields this API cannot fill from
any run, so no browser journey asserts them. Each needs a producing library to
record it before anything here can serve it.

- **A merge commit's url, and a branch url.** The commit itself *is* recorded —
  `merge-completed` and `change-merged` both carry the sha, and it is served as
  `publication.commit` — but the urls that would open either are the host's own
  and `onevcs` writes neither.
- **A check's url.** `change-check` carries the check's name, whether it is
  required, its transition and its conclusion, and its log as an artifact. No
  link to the host's own page for it, so `checks[].url` is absent and a reader
  opens the stored log instead.
- **Time inside a model, per party** (`timing.*_model_ms`, their fractions, and
  `node_work_ms`). No producer in this stack reports it: `onepipeline`'s buckets
  are wall clock, and the usage record a `turn-completed` carries is
  `onejudge::Usage`, which has no interval in it at all. So `payload::model_lanes`
  serves all three lanes absent, and the presence flags beside them say `false`.

  **Do not fold a turn's elapsed time into them.** A settled member's report does
  record how long one invocation ran, as its ran candidate's `duration_ms` — but
  that is an invocation's wall clock, not a model's, and it belongs to a *turn*
  rather than to a party. It is served where it is measured, on the turn, as
  `durationMs`. The upstream change that fills them: a producer that reports
  model time per party.
- **Time inside a tool call** (`timing.tool_ms`). `turn-activity` reports *what* a
  turn did and carries no interval, so the presence flag beside that zero says it
  was never measured — which is the wire's own way of telling an unmeasured zero
  from a measured one, and is why nothing here is hardcoded to it.
- **Any artifact that is neither a settled member's report nor a oneharness
  session.** Those two resolve — a `worker_report` through `onepipeline`'s own
  `RunPaths::report_for`, a `oneharness_session` through the store above. Every
  other recorded artifact — the `log` `onevcs` stores on a `gate-verdict` or a
  `change-check` — resolves under `runs/<run>/artifacts/`, and **no library in
  this stack creates that directory**, so the route answers `404` and only the
  bytes are missing: the record still reaches a reader with the id the producer
  stored. The upstream change that fills it: `onepipeline` retains what the other
  producers store on the same terms it retains a report. Nothing here may copy or
  follow a producer's own path — that is the arbitrary-file read the retention
  contract exists to prevent.
- **A provider refusal's own evidence** (`providerFailureSchema`). A member that
  died records a classified cause, but the identity, the chain and the reset time
  a planner would act on are `oneagentgraph`'s to relay and are not on the
  envelope this crate reads.
