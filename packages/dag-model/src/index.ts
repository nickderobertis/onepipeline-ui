import { z } from "zod";
import type { Provenance } from "./human-items.generated.js";
import {
  humanItemFilterSchema,
  humanItemsVisibleSchema,
} from "./human-items.js";

// llmlint: ignore-file[contracts_have_one_source_or_a_drift_gate] docs/contract.md is the
// authoritative API contract and assigns these exported schemas to this package; the Rust read
// server projects the same contract from the onepipeline SDK's own records and cannot consume Zod;
// model.e2e.test.ts therefore parses this repository's own served goldens — the bytes
// tests/contract.rs pins — through these very parsers, which is the drift gate between them.
// llmlint: ignore-file[changed_behavior_has_e2e] model.e2e.test.ts exercises every top-level API
// parser plus populated telemetry, projection, provenance, timeline, and conversation attribution
// through the package export. Nested Zod records compose those same tested boundaries; exhaustively
// repeating every nested optional combination as an e2e would duplicate their focused unit tests.

// One instance per leaf shape, shared by every field that has it. A Zod schema is
// immutable, so sharing changes nothing a parse does, and building each of these
// once per field was most of what the app spent evaluating this module before it
// could ask for its first answer: a classic Zod instance costs ~0.1 ms to build.
const anyString = z.string();
const optionalString = anyString.optional();
const nullableString = anyString.nullable();
const optionalNullableString = nullableString.optional();
const nonEmptyString = anyString.min(1);
const optionalNonEmptyString = nonEmptyString.optional();
const nullableNonEmptyString = nonEmptyString.nullable();
const optionalNullableNonEmptyString = nullableNonEmptyString.optional();
const anyBoolean = z.boolean();
const optionalBoolean = anyBoolean.optional();
const anyUnknown = z.unknown();
const finite = z.number().finite();
const nonnegative = finite.nonnegative();
const counter = z.number().int().nonnegative();
const timestamp = z.iso.datetime({ offset: true });
/**
 * The kind of a run's most recent journal event, shared by the list row and the run
 * telemetry that both carry it. Null — never an empty string — for a run that has
 * recorded no event yet, which is how a just-launched run reads on disk.
 */
const lastEvent = nullableNonEmptyString;
const openObject = <T extends z.ZodRawShape>(shape: T) =>
  z.object(shape).catchall(anyUnknown);

// Const assertions preserve route/query literals for consumers; widening these
// shared constants to `string` would discard the closed transport vocabulary.
export const API_V2_PATHS = {
  runs: "/api/v2/runs",
  run: (runId: string) => `/api/v2/runs/${encodeURIComponent(runId)}`,
  timeline: (runId: string) =>
    `/api/v2/runs/${encodeURIComponent(runId)}/timeline`,
  conversation: (runId: string, conversationId: string) =>
    `/api/v2/runs/${encodeURIComponent(runId)}/conversations/${encodeURIComponent(conversationId)}`,
  artifact: (runId: string, artifactId: string) =>
    `/api/v2/runs/${encodeURIComponent(runId)}/artifacts/${encodeURIComponent(artifactId)}`,
  /** One change a turn made to its files, its diff included (schema 38). */
  fileChange: (runId: string, changeId: string) =>
    `/api/v2/runs/${encodeURIComponent(runId)}/file-changes/${encodeURIComponent(changeId)}`,
  /**
   * A run's timeline rows on demand, one page at a time (schema 28): what the
   * first answer and its later frames leave out of a span's `events`.
   */
  timelineEvents: (runId: string) =>
    `/api/v2/runs/${encodeURIComponent(runId)}/timeline/events`,
  /**
   * Every row of one node's own timeline, as newline-delimited JSON: lines of
   * {@link nodeStreamLineSchema}, read as they arrive.
   */
  timelineNodeStream: (runId: string) =>
    `/api/v2/runs/${encodeURIComponent(runId)}/timeline/node-stream`,
  events: "/api/v2/events",
  /**
   * The post-launch verbs, wrapped: every route below `events` is a thin call
   * into `onepipeline::verbs`, one row of the contract's verb table each. A run
   * is reached by these once a plan is running — launching one and driving its
   * planning stage are outside this API, so no path here starts anything.
   */
  projects: "/api/v2/projects",
  /**
   * One project's group. The id is `<source>:<native>` and is **path-encoded on
   * the wire** — `local-md%3Aproject` — which `encodeURIComponent` spells for it,
   * so the route reads the id back through its own parser rather than splitting
   * a path segment on the colon.
   */
  project: (projectId: string) =>
    `/api/v2/projects/${encodeURIComponent(projectId)}`,
  /**
   * A plan's registered outputs (`verbs::plan_outputs`), read from the plan
   * store once per request: a page opening or refreshing, never a live update.
   */
  projectOutputs: (projectId: string) =>
    `/api/v2/projects/${encodeURIComponent(projectId)}/outputs`,
  stop: (runId: string) => `/api/v2/runs/${encodeURIComponent(runId)}/stop`,
  /** Shut down every run on the host. */
  shutdown: "/api/v2/shutdown",
  unwatched: "/api/v2/unwatched",
  host: "/api/v2/host",
  status: (runId: string) => `/api/v2/runs/${encodeURIComponent(runId)}/status`,
  results: (runId: string) =>
    `/api/v2/runs/${encodeURIComponent(runId)}/results`,
  goals: "/api/v2/goals",
  runGoals: (runId: string) =>
    `/api/v2/runs/${encodeURIComponent(runId)}/goals`,
  transcript: (runId: string) =>
    `/api/v2/runs/${encodeURIComponent(runId)}/transcript`,
  telemetry: (runId: string) =>
    `/api/v2/runs/${encodeURIComponent(runId)}/telemetry`,
  /**
   * The agents a run, one of its nodes, or a project launched — every oneharness
   * session, read off each run's own pointer file. The project's is the union
   * over its runs, under the same path-encoded id as `project`.
   */
  agents: (runId: string) => `/api/v2/runs/${encodeURIComponent(runId)}/agents`,
  nodeAgents: (runId: string, nodeId: string) =>
    `/api/v2/runs/${encodeURIComponent(runId)}/nodes/${encodeURIComponent(nodeId)}/agents`,
  /**
   * `POST {key}`: a sealed node's whole conversation, for a body carrying its
   * domain's key. The one route that ever answers with a sealed node's content,
   * and the only request the key is ever sent in — never in a path or query.
   */
  unsealed: (runId: string, nodeId: string) =>
    `/api/v2/runs/${encodeURIComponent(runId)}/nodes/${encodeURIComponent(nodeId)}/unsealed`,
  projectAgents: (projectId: string) =>
    `/api/v2/projects/${encodeURIComponent(projectId)}/agents`,
  /**
   * A tab's subscription: `POST` creates one for the sidebar and at most one
   * visible run view and answers its initial snapshot; `DELETE` of one retires
   * it, so a view the tab no longer shows is no longer read.
   */
  subscriptions: "/api/v2/subscriptions",
  subscription: (subscriptionId: string) =>
    `/api/v2/subscriptions/${encodeURIComponent(subscriptionId)}`,
} as const;
export const API_V2_QUERY = {
  includeSettled: "include_settled",
  /**
   * Opt out of run-detail transcripts. `false` serves `conversations` as an empty
   * array — an opt-out, not a schema change: the field stays required and present,
   * so `api_version` is untouched and a client reading the timeline instead simply
   * stops refetching megabytes of transcript on every live update.
   */
  includeConversations: "include_conversations",
  runId: "run_id",
  after: "after",
  cursor: "cursor",
  limit: "limit",
  /** The span a timeline page reads (`timeline/events`). */
  span: "span",
  /** The earliest and latest stamps of a timeline page, inclusive. */
  from: "from",
  to: "to",
  /**
   * Which runs the run-list route answers about, by name: a comma-separated list
   * of run ids. It answers the same rows in the same order, names the ones it
   * could not find in `missing`, and returns no cursor — so it is how one row is
   * refreshed for one invalidation rather than by refetching the first page.
   *
   * It is a selection *instead of* a page, so the server refuses it beside
   * `include_settled`, `limit` or `cursor`; nothing here may send both.
   */
  select: "select",
  /**
   * Which node a `scope=node` timeline is for. `docs/contract.md` names the pair —
   * `?scope=node&node=ID` — and the server refuses a scope that names no node, so
   * the two are always sent together.
   */
  node: "node",
  scope: "scope",
  /**
   * Which events a reading carries: a named profile, or an inline spec in the
   * stack's shared filter grammar.
   *
   * It shapes the response and never the run — every node status, settlement and
   * count is folded from the whole journal whatever this says — so switching it is
   * a change of attention rather than a different account of what happened.
   */
  filter: "filter",
  /**
   * What ends a watch, beside the run finishing and nothing driving it: the CLI's
   * own conditions — `settled`, `surface`, `nothing-driving`, `node-settled`,
   * `node=<ID>` — repeatable, defaulting to `surface`.
   */
  until: "until",
  /** How long a watch waits: whole seconds, `0` to read once, `none` to never give up. */
  timeout: "timeout",
  /** Which subscription an event stream carries the changes of. */
  subscription: "subscription",
  /** The heartbeat interval of a watch in whole seconds, `0` to turn it off. */
  tick: "tick",
} as const;
export const API_V2_TIMELINE_SCOPES = {
  run: "run",
  node: "node",
} as const;

/**
 * The filter profiles the read API defines for every run, whatever it was
 * launched with. A run's own launch config may define further names, which are
 * this client's to pass through rather than to enumerate.
 *
 * `planner` is the planner's attention as the engine ships it: every pipeline
 * decision but one its producer stamped `progress`, beside every `vcs` milestone
 * and blocker. `detailed` is detailed activity: the whole merged stream,
 * all three sources, which is what an observer of a run reads. Both are the
 * engine's own shipped names — it named the second `monitor` until it stopped
 * naming an observer member at all, and ships no alias — so a run launched with
 * a profile called `monitor` serves it as that launch's own, passed through like
 * any other launch-defined name.
 */
export const API_V2_FILTER_PROFILES = {
  planner: "planner",
  detailed: "detailed",
} as const;

/**
 * The telemetry schema this client reads, pinned as a literal so a payload on
 * another meaning is refused rather than rendered as though it agreed.
 *
 * `11` is where an unmeasured timing became `null` instead of `0`. A server on
 * `10` served a measured-looking zero for every lane nothing reports, which is
 * the reading this client must never show.
 *
 * `12` is where the payload began saying, per node in flight, whether that
 * node's turn can be redirected. A server on `11` carries no `node_control` at
 * all, and the only safe reading of an absent entry is "cannot be corrected" —
 * which sends a planner to cancel every node that could have been corrected.
 *
 * `13` is the removal of rounds. Execution in onepipeline is continuous and
 * dependency-driven — a node dispatches the moment its dependencies settle, and
 * nothing batches them — so the `rounds` array is replaced by one `graph` object
 * describing the run's whole state, and no `round` survives anywhere in a
 * payload. A server on `12` serves the array this client no longer has a shape
 * for, which is why the literal is pinned rather than ranged.
 *
 * `14` is the transcript a dispatch really had. A conversation turn is assembled
 * from the settled member's stored onejudge report rather than from journal
 * envelopes alone: `user` is the prompt the simulated user gave rather than the
 * dispatch's persona name, `assistant` is the reply that turn wrote, a tool call
 * carries what it returned, and `usage`/`durationMs` are that turn's own rather
 * than the run's total. Every field was already declared here and is already
 * rendered — a server on `13` fills none of them and puts a persona name where
 * the prompt belongs, which is why the literal moves with the server.
 *
 * `15` is what the run list stops hiding. The payload gains two optional
 * companions to `runs` and `next_cursor` — `unreadable`, one entry per run root
 * the server refused with that root's path and its own reason, and `missing`,
 * the run ids a named `?select=` asked about and did not find — and both are
 * absent rather than empty when there is nothing to report. Every field `14`
 * served is served with the same meaning, so nothing rendered here changes; the
 * literal moves because a client that has never seen `unreadable` is one reading
 * a run list that may be shorter than the host it is about.
 *
 * `16` is what each judge of a stacked panel decided. A conversation turn a panel
 * judged gains `judges`, one `{judge, kind, decision, reason}` per judge in the
 * panel's order, and absent rather than empty on a turn nothing decided on. Every
 * field `15` served is served with the same meaning; the literal moves because a
 * client that has never seen `judges` shows a panel's dispatch as though no judge
 * had said anything about any of its turns.
 *
 * `17` opens the `agent_role` vocabulary. Under `16` a session's `agent_role` — on
 * a run's session links and on a conversation's attribution — was one of five
 * words the server kept, and a member a run recorded under any other name was
 * mapped onto one of them or dropped. Under `17` it is the member name the run
 * recorded for the session, served where the run's own recorded graph
 * declarations name that member, and held only to `oneagentgraph`'s member-name
 * grammar; a conversation's `attribution.agentRole` is optional, because a session
 * the run recorded no declared member for carries none. The literal moves because
 * a client that switched on the closed vocabulary exhaustively misreads an open
 * one.
 *
 * `18` is what a run-list row says about where a run belongs and whether
 * anything is waiting on it. Four additive fields on every row: `project`, the
 * qualified project id the run was launched with, absent where its summary
 * recorded none; `project_name`, the plan's name as recorded, absent where none
 * was; `liveness`, the server's own word for how the run is being driven —
 * `ACTIVE`, `DRIVER DEAD`, `PARKED` or `UNDRIVEN`, the reading `onepipeline
 * runs` prints; and `unread_surfaces`, the surfaces the run raised that nobody
 * has read, counted off its channel. Every field `17` served is served with the
 * same meaning; the literal moves because a client that has never seen
 * `liveness` shows a run holding an unanswered question as one nothing is
 * happening to, and one that has never seen `project` cannot group the list the
 * way the CLI does. A `run.changed` frame names the `project` of the run that
 * moved beside its `run_id`, on the same terms.
 *
 * `19` is the agent count. The run detail's `run` and each project group carry
 * `agent_count`: how many oneharness sessions the corresponding agents route
 * answers, read off the run's own pointer file — `0` for a run with none, and
 * absent only where the file is there and the server could not read it. Every
 * field `18` served is served with the same meaning; the literal moves because a
 * client that has never seen the field shows a run a dozen agents ran under as
 * one nothing was launched for.
 *
 * `25` is pushed changes: the subscription routes and frames below, and the
 * detail's `run.live_activity`. Every field `24` served is served with the same
 * meaning; the literal moves because a client written against `24` re-reads
 * whole payloads on every change and has never seen `live_activity`.
 *
 * `26` reads every turn whole from its transcript: a conversation's prompts,
 * replies and tool calls come out of the history file each record points at,
 * with no cut flag on a run recorded with references and `transcript
 * unavailable: <path>: <why>` where a reference resolves to nothing; a live tool
 * event gains `toolCallId`, a live-activity entry `description`, and an
 * `oneharness_session` artifact `turns` and `unavailable`. The literal moves
 * because a client written against `25` shows a cut prompt as the whole of one.
 *
 * `27` is finished work held for a release: the node-status vocabulary gains
 * `complete-but-draft` and `complete-but-held`, and a node's result gains
 * `awaiting`, the releases its settlement still awaits. Every field `26` served is
 * served with the same meaning; the literal moves because a client written against
 * `26` switches on a vocabulary that holds neither word.
 *
 * `30` is a turn's words in their place: a turn carries `agentEvents`, its
 * `message` and `reasoning` events at the index its tools are numbered on, and
 * `assistant` is the reply alone, `reasoning` `null`. The literal moves because a
 * client written against `29` shows the reply and loses what was said before it.
 * `31` is the judge's turns, transcribed and tied to the work they ruled on: a
 * judge turn carries `judge`, a worker turn `judged_by`, and a recorded tool its
 * `status` and `toolCallId`.
 * `32` is the session that launched a run: a sidebar row carries `session` and
 * `parent`, and the conversation route serves `launching-session`.
 * `34` is what a node's change did to its repository's budgets, on routes of its
 * own (`./budgets.ts`); every field `33` served is served unchanged.
 * `35` is what llmlint decided in a judge's session, on routes of its own
 * (`./llmlint.ts`); every field `34` served is served unchanged.
 * `36` is the step that launched a run: a sidebar row's `parent` falls back to the
 * run the engine recorded as having launched it, and the row gains `parent_node`.
 * `37` is when each turn and each tool call ran: a call carries its recorded times
 * and `timingSource`, a turn every call any record holds, the harness that ran it
 * and `repliedAt`. The literal moves because a client written against `36` has no
 * time for a call.
 * `38` is the files a turn changed: a turn carries `fileChanges`, summaries whose
 * diffs `GET /api/v2/runs/{run}/file-changes/{id}` alone serves. The literal moves
 * because a client written against `37` has no reading for a change.
 */
export const TELEMETRY_SCHEMA_VERSION = 38;

/**
 * The timeline payload's own version, which moves independently.
 *
 * `3` is where a `rollup` span stopped implying a dispatch: one may now carry no
 * roles and stand for the waits a publication spent blocked on a lock, named by
 * the kind it summarizes.
 *
 * `12` is where a redirection began saying how a live turn took a note. A server
 * on `11` serves a note a running turn was left to end for exactly as it serves
 * one that interrupted the turn, so a planner who asked for `turn-end` cannot read
 * whether that is what happened; under `12` the record's `turn` is served beside
 * its `reached`, and a record that never said serves none.
 *
 * `10` is where a span's `agent_role` became the member name the run's own graphs
 * declared, as telemetry `17` is for the same field elsewhere. A server on `9`
 * serves one of five words it keeps and the observer's `monitor` member as
 * `orchestrator`; a server on `10` serves the run's own word for every session
 * whose member a graph of that run declared, and no word at all for one none
 * did. The lanes a reader sees are therefore the run's members under the run's
 * names, one per distinct role a payload serves, in the order it serves them;
 * the `run` span the engine's own driving is drawn under keeps its kind.
 *
 * `7` is where an event began carrying the release it was about. A server on `6`
 * serves the six release kinds as a kind and a stamp alone, so a node held on a
 * machine and a node held on a **person** draw as the same row with the same word
 * on it — and the reader with something to go and do cannot tell that they have it.
 *
 * `11` is where an event began carrying where a change request's review stood.
 * A server on `10` serves `change-drafted`, `draft-lifted`, `draft-lifted-early`,
 * `draft-kept-for-review` and `checks-settled` as a kind, a stamp and a link, so a
 * draft kept for its user's review reads as one still awaiting its checks, and a
 * settlement that passed with a required check skipped reads as one that passed. A
 * check's `review.state` is its `onevcs` state, in which `skipped` is never
 * `passed`. A publication whose change was left open closes where its watch ended.
 *
 * `9` is where an event began carrying what a surface said. A server on `8`
 * serves a `planner-surface-queued` and a `planner-surfaced` as a kind and a stamp
 * alone, so a reader sees that something was raised to somebody and not what was
 * asked, by whom, or whether anything waited on the answer. The surface's `kind`
 * and `source` are open words: a host defines its own kinds and its own channel
 * authors, and the engine relays both as recorded.
 *
 * `8` is where a ready node says what it was waiting for. A server on `7` serves
 * the interval between a node becoming ready and its dispatch as empty space,
 * which reads as the harness having done nothing — when the node was queued behind
 * the operator's own other work. No `queued` span and no `reasons` array exist
 * under `7`, so a reader on `8` meeting a run recorded then sees the same gap it
 * always showed rather than an invented span.
 *
 * `6` is where a span says what one lane was doing, and when. A server on `5`
 * gives every `dispatch` span of a node the node's own bounds and every `rollup`
 * the node's dispatch and settlement, so a node dispatched three times draws three
 * spans over one identical interval and a drafting turn that took a minute is drawn
 * across the hours of work it drafted for. It also opens a `publication` where the
 * dispatch's worktree was cut rather than where publishing began, so a node that
 * never published is drawn publishing for its whole life; and it reads a span's
 * `agent_role` off the persona, which drops every session a host named after
 * anything but a role. No member joins `agentRoleSchema` or `timelineSpanKindSchema`
 * under `6`.
 *
 * `5` is where the timeline became continuous: the run is one root span rather
 * than a stack of rounds, no span carries a `round`, and every span id is keyed
 * by what it identifies rather than by a round number. It is also where a span's
 * events may be narrowed by `?filter=` while the span's own bounds and status
 * stay what the run recorded.
 *
 * `4` is where an event began carrying the redirection it was. A server on `3`
 * serves a `turn-interrupted` as its kind and its stamp alone, so the moment a
 * planner changed what a running turn was doing is indistinguishable from any
 * other journal record — and the turn after it reads as a worker inexplicably
 * switching tasks.
 *
 * `14` describes every turn record in one line: a turn event gains
 * `description`, the server's (the engine resolver's) one line for the entry it
 * points at, and a `turn-activity` event `tool`, where it sits in its
 * conversation. The browser shows the line and never derives its own.
 *
 * `15` names each check's requirement: a `change-check`'s `review` gains
 * `requirement` and `url`.
 *
 * `16` serves every payload field and what a surface came to. An event's
 * `fields` are every key of its record's payload under the record's own wire
 * key — a server on `15` served a selection under English labels — and a
 * surface's records gain `surface_id`, `correlation` and `surface_state`, the
 * surface folded over the whole reading, so a node's queued question reads as
 * answered by the reply the run journalled under no node.
 *
 * `17` names a refused edit's complete refusal: the reference vocabulary gains
 * `refusal`, an artifact the engine kept beside the run is named by its file
 * name, and the artifact route serves a refusal whole, as its text.
 *
 * `18` names the conversation item a row stands for: every `turn-message`, and
 * every supervisor `turn-started`, `turn-message` and `turn-completed`, carries
 * its conversation `reference`, and every turn-level row and conversation span
 * gains `conversation_item`, the turn of that conversation it is and which part.
 *
 * `19` says how far each judge is in its work: a live node view carries
 * `judge_activity`, how many bytes of each judge conversation's newest call the
 * history record holds, so a reader re-reads the judge as it writes.
 *
 * `20` says which files a turn changed: a `turn-activity` of the kind
 * `files_changed` carries `file_change`, its summary and never its diff.
 */
export const TIMELINE_SCHEMA_VERSION = 20;

export const timingQualitySchema = z.enum(["complete", "partial", "legacy"]);
export const linkageQualitySchema = z.enum(["native", "labelled", "inferred"]);
export const timingPresenceSchema = openObject({
  agent_model_ms: anyBoolean,
  judge_model_ms: anyBoolean,
  llmlint_model_ms: anyBoolean,
  tool_ms: anyBoolean,
});

/**
 * A measured span, or `null` where nothing measured it.
 *
 * Schema 11's whole change: under 10 every one of these was a required number, so
 * a lane no producer reports — a judge chain that never ran, the time inside a
 * tool call, which nothing times — arrived as `0` and read as a measurement. A
 * run whose cost cannot be answered must not read as a run that was free, so the
 * absence is on the wire rather than inferred from a sidecar.
 */
const measured = nonnegative.nullable();
const measuredCount = counter.nullable();

export const timingSchema = openObject({
  agent_seconds: measured,
  judge_seconds: measured,
  llmlint_seconds: measured,
  gate_seconds: measured,
  publication_wait_seconds: measured,
  lock_wait_seconds: measured,
  setup_seconds: measured,
  scheduling_seconds: measured,
  wall_seconds: measured,
  agent_model_ms: measuredCount,
  judge_model_ms: measuredCount,
  llmlint_model_ms: measuredCount,
  tool_ms: measuredCount,
  idle_orchestration_ms: measuredCount,
  unattributed_ms: measuredCount,
  wall_ms: measuredCount,
  fractions: openObject({
    agent_model: measured,
    judge_model: measured,
    llmlint_model: measured,
    tool: measured,
    idle_orchestration: measured,
    lock_wait: measured,
    setup: measured,
    scheduling: measured,
  }),
});

/**
 * The two role vocabularies, declared once here because three payloads carry them:
 * a conversation's attribution, a node's session links, and a timeline dispatch
 * span. `transportRole` is the party oneharness recorded, and it is closed — a
 * dispatch has an agent side, a judge side and a lint side and no other.
 * `agentRole` is the member name the run recorded for the session, served where a
 * graph of that run declared it, and it is **open**: the words are the run's own,
 * and the one thing held here is `oneagentgraph`'s grammar for a member's name —
 * `config::is_member_name`, as `MemberName::parse` states it — because a member's
 * name is a path component in that library's run directory. Letters, digits,
 * hyphens and underscores, and at least one of them; not the empty string, not a
 * separator, not whitespace, not `..`.
 */
export const MEMBER_NAME = /^[A-Za-z0-9_-]+$/;
export const agentRoleSchema = z
  .string()
  .regex(
    MEMBER_NAME,
    "a member name: letters, digits, hyphens and underscores",
  );
export const transportRoleSchema = z.enum(["agent", "judge", "llmlint"]);

const usageValue = nonnegative.nullable();
export const usagePartySchema = openObject({
  input_tokens: usageValue,
  output_tokens: usageValue,
  cache_read_tokens: usageValue,
  cache_write_tokens: usageValue,
  cost_usd: usageValue,
});
export const usageSchema = openObject({
  agent: usagePartySchema,
  judge: usagePartySchema,
  llmlint: usagePartySchema,
  total: usagePartySchema,
});

/**
 * One session that did a node's work: the transport party in `role`, and the
 * semantic role beside it in `agent_role` so a client can label and group sessions
 * without fetching a transcript for each one.
 */
export const sessionLinkSchema = openObject({
  session_id: nonEmptyString,
  history_id: optionalNullableNonEmptyString,
  role: transportRoleSchema,
  agent_role: agentRoleSchema.optional(),
  turn_index: counter.nullable().optional(),
  started_at: timestamp.optional(),
  finished_at: timestamp.nullable().optional(),
});

const arbitraryRecord = z.record(anyString, z.unknown());

/**
 * How a recorded outcome failed, classified once on the server.
 *
 * `src/payload.rs`'s `failure_class` derives this vocabulary from the outcome
 * word a run recorded, and `tests/contract.rs` reconciles it against the served
 * goldens. It is `class`, not `kind`, because that is the key the wire carries.
 */
export const failureClassSchema = z.enum([
  "agent",
  "gate",
  "checks",
  "publication",
  "timeout",
  "provider",
  "configuration",
  "unknown",
]);
/**
 * Which side of onejudge's two-party conversation the provider refused.
 *
 * A conforming server owns this vocabulary; nothing a onepipeline journal records
 * fills it yet, so this repository's server never serves one. A planner reading
 * "quota" needs it first: the two sides prefer different identities, so a fix aimed
 * at the wrong one changes nothing.
 */
export const conversationSideSchema = z.enum(["agent", "judge", "llmlint"]);

/**
 * Why the provider refused, closed so a client can switch on it exhaustively.
 *
 * A conforming server owns this vocabulary; this repository's own has no record to
 * derive it from and serves none.
 * `quota_at_launch` fell through to the next identity in the chain;
 * `quota_mid_conversation` could not, because the conversation was already bound
 * to the identity that refused it.
 */
export const providerFailureCauseSchema = z.enum([
  "quota_at_launch",
  "quota_mid_conversation",
  "stale_session_resume",
  "rate_limit",
  "harness_exit",
]);

/**
 * A provider refusal, as served on a failure record.
 *
 * A conforming server owns this shape. Every
 * field is optional: only a failure that reached a provider carries any of them,
 * and the evidence a harness gives varies.
 */
export const providerFailureSchema = openObject({
  side: conversationSideSchema.optional(),
  harness: optionalString,
  variant: optionalString,
  identity: optionalString,
  cause: providerFailureCauseSchema.optional(),
  raw_tail: optionalString,
  reset_time: optionalString,
  missing_session_id: optionalString,
  wait_seconds: z.number().nonnegative().optional(),
  failure_kind: optionalString,
  structured_error: arbitraryRecord.optional(),
  judge_unrecorded: optionalBoolean,
});

/** The classification, plus whatever a provider refusal recorded beside it. */
export const failureSchema = providerFailureSchema.extend({
  class: failureClassSchema,
  detail: optionalString,
});

export const nodeTelemetrySchema = openObject({
  node: nonEmptyString,
  status: nonEmptyString,
  outcome: optionalNonEmptyString,
  branch: optionalNonEmptyString,
  comparison_remote: optionalNonEmptyString,
  comparison_base: optionalNonEmptyString,
  checkpoint: optionalNonEmptyString,
  commit: optionalNonEmptyString,
  retry_lineage: arbitraryRecord.optional(),
  gate_attestation: arbitraryRecord.optional(),
  /** How this node's own outcome failed; omitted for a node that did not fail. */
  failure: failureSchema.optional(),
  timing: timingSchema.optional(),
  usage: usageSchema.optional(),
  sessions: z.array(sessionLinkSchema),
  tool_commands: z.record(anyString, counter).optional(),
  turns: counter,
  lint: counter,
  timing_quality: timingQualitySchema,
  linkage_quality: linkageQualitySchema,
  timing_presence: timingPresenceSchema,
});

export const runTelemetrySchema = openObject({
  run_id: nonEmptyString,
  state: nonEmptyString,
  phase: nonEmptyString,
  last_event: lastEvent,
  last_progress_at: nonnegative.optional(),
  timing: timingSchema,
  nodes: z.array(nodeTelemetrySchema),
  providers: z.array(arbitraryRecord).optional(),
  failure: failureSchema.optional(),
  check_rollup: arbitraryRecord.optional(),
  usage: usageSchema,
  timing_quality: timingQualitySchema,
  linkage_quality: linkageQualitySchema,
  timing_presence: timingPresenceSchema,
  sources: z.array(anyString),
  node_work_ms: openObject({
    agent_model_ms: measuredCount,
    judge_model_ms: measuredCount,
    llmlint_model_ms: measuredCount,
    tool_ms: measuredCount,
    wall_ms: measuredCount,
  }),
  turns: counter,
  lint: counter,
  /**
   * How many oneharness sessions the run's agents route answers, under schema 19:
   * `0` for a run with no pointer file, and absent only where the file is there
   * and the server could not read it.
   */
  agent_count: counter.optional(),
});

/**
 * A read-only provider capacity snapshot, served beside a run list or detail.
 *
 * Every configured identity is present whether or not its probe answered — one that
 * did not carries `availability.state = "unknown"` rather than being dropped, so a
 * client can never mistake an unprobed identity for one that is not configured. The
 * per-identity shape is upstream oneharness's and is deliberately not restated here.
 */
export const providerHealthSchema = openObject({
  schema_version: z.union([anyString, z.number()]).optional(),
  observed_at: optionalString,
  identities: z.array(arbitraryRecord),
});

/**
 * A run's attribution to its launching session, on both the list row and the detail.
 *
 * It is omitted for a run that recorded no `launch_id`. `session_key` is the opaque,
 * stable, irreversible name of the launching session and is served by default, so a
 * consumer groups runs by the planner that launched them from the list itself —
 * without fetching a single run's transcripts, and without the raw
 * `launcher_session_id`, which appears only when the server is configured to expose
 * it. A run that named no session (a plain shell, or a record predating the key) has
 * no `session_key`.
 */
export const runLaunchSchema = openObject({
  /** The engine’s recorded launch time, absent for older launch records. */
  started_at: timestamp.optional(),
  launch_id: nonEmptyString,
  launcher: z.enum(["claude-code", "codex", "unknown"]),
  session_key: optionalNonEmptyString,
  launcher_session_id: optionalNonEmptyString,
});

/**
 * The server's word for how a run is being driven, on the list row under schema 18.
 *
 * Open rather than a closed enum, on the terms `state` is: the vocabulary is the
 * engine's — `ACTIVE`, `DRIVER DEAD`, `PARKED`, `UNDRIVEN` today — and a word a
 * later engine adds has to reach a reader as itself rather than fail the whole
 * list. Served whether or not the run has settled or ended; `state` folds those
 * in, as the engine's listing word lowercased with dashes for spaces — `settled`,
 * `ended-failed`, `ended-unfinished`, `ended-stopped` and `paused` beside the
 * four words here.
 */
export const runLivenessSchema = nonEmptyString;

/**
 * The liveness words under which nothing is driving the run — the two the
 * engine's own `adopt` will take over. `ACTIVE` is a driver holding the run and
 * `PARKED` a live driver that has gone quiet, and neither is one an adoption may
 * displace; a client offering one there is offering the engine's refusal.
 */
export const RUN_LIVENESS_NOTHING_DRIVING: readonly string[] = [
  "DRIVER DEAD",
  "UNDRIVEN",
];

export const runSummarySchema = openObject({
  /** Effective engine labels, including label overlays. Absent when empty. */
  labels: z.record(anyString, anyString).optional(),
  /** Resolved group: explicit group, copy origin, then launched project. */
  group: optionalNonEmptyString,
  run_id: nonEmptyString,
  state: nonEmptyString,
  phase: nonEmptyString,
  last_event: lastEvent,
  last_progress_at: nonnegative.optional(),
  timing_quality: timingQualitySchema,
  linkage_quality: linkageQualitySchema,
  timing: timingSchema,
  node_counts: z.record(anyString, counter),
  launch: runLaunchSchema.optional(),
  /**
   * The qualified onetaskgraph project id the run was launched with — the group
   * `GET /api/v2/projects` lists it under — absent for a run whose summary
   * recorded none, which the server lists under the `(no project)` group.
   */
  project: optionalNonEmptyString,
  /** The plan's name as the run recorded it, absent where none was. */
  project_name: optionalNonEmptyString,
  /** How the run is being driven, in the engine's own word. */
  liveness: runLivenessSchema.optional(),
  /** How many surfaces the run has raised that nobody has read. */
  unread_surfaces: counter.optional(),
});

/**
 * A run root the server refused, as it reported it.
 *
 * `reason` is the *reader's* own wording and is rendered rather than
 * reinterpreted: the server states, once, why it would not serve that directory,
 * and a second wording here would be a second thing to keep true. What a reader
 * needs from it is that the directory exists and is not on the list — because a
 * run root silently dropped is indistinguishable from a host with nothing
 * running, which is how a third of a host's runs once went missing unnoticed.
 */
export const unreadableRunRootSchema = openObject({
  path: nonEmptyString,
  reason: nonEmptyString,
});
export type UnreadableRunRoot = z.infer<typeof unreadableRunRootSchema>;

export const runListSchema = openObject({
  api_version: z.literal(2),
  telemetry_schema_version: z.literal(TELEMETRY_SCHEMA_VERSION),
  observed_at: timestamp,
  runs: z.array(runSummarySchema),
  next_cursor: optionalNonEmptyString,
  /**
   * The run roots the server could not read, absent when it refused none.
   *
   * Optional because it is additive at schema 15 and because absent is the
   * ordinary answer — a list with no `unreadable` is a list of everything the
   * host holds.
   */
  unreadable: z.array(unreadableRunRootSchema).optional(),
  /**
   * The run ids a `?select=` named and the server did not find, absent when it
   * found them all.
   *
   * Only ever present on the answer to a selection: a run that went away between
   * the invalidation naming it and the refetch asking for it is a normal race,
   * and a caller that asked about a run by name has to be told it is gone rather
   * than handed a shorter list to diff.
   */
  missing: z.array(nonEmptyString).optional(),
  provider_health: providerHealthSchema.optional(),
});

/**
 * A node's kind: work an agent's dispatch performs, an action only a person takes,
 * or (schema 29) a `command` the engine runs itself and settles on its exit status.
 */
export const nodeKindSchema = z.enum(["agent", "human", "command"]);
export type NodeKind = z.infer<typeof nodeKindSchema>;
const planStepSchema = openObject({
  id: nonEmptyString,
  kind: nodeKindSchema.optional(),
  persona: optionalNonEmptyString,
  task: nonEmptyString,
  deps: z.array(nonEmptyString).optional(),
  max_turns: counter.positive().optional(),
  expects_no_diff: optionalBoolean,
});
/**
 * Where a preserved workstream is picked back up, as the plan records it for the
 * attempt that continues it. Never a boolean: the field this schema types has always
 * carried the executor's own resume metadata, and typing it `boolean` is what made
 * every replanned run fail whole-detail validation in the browser. The committed
 * `e2e/corpus/legacy-runs` plans are the record of what has actually been written.
 *
 * Only the four fields that locate the work are required. A journal written before
 * a later field existed omits it — `completed_steps` and `pr` are absent from the
 * older recorded documents — so requiring them here would sever exactly the history
 * this contract exists to read.
 *
 * `source_round` is gone rather than optional. It named the round a continuation
 * came from, nothing writes a round any more, and no committed corpus document
 * carries it — and because every object here is a passthrough, a historical plan
 * that does still parses, with the field simply untyped rather than refused.
 */
export const planTaskResumeSchema = openObject({
  branch: nonEmptyString,
  base_branch: nonEmptyString,
  pr_base: nonEmptyString,
  checkpoint: nonEmptyString,
  completed_steps: z.array(anyString).optional(),
  pr: optionalNullableString,
  mode: z.enum(["pause", "retry", "continue"]).optional(),
  attempts: counter.optional(),
});
/**
 * One anchor a stacked plan node bases on. A *mapping*, never a bare branch name:
 * that is what an executor has always recorded, so typing it as a bare name would
 * have failed whole-detail validation the same way a replanned run did.
 */
export const stackBaseSchema = openObject({
  branch: nonEmptyString,
  repo: optionalNonEmptyString,
  identity: optionalNonEmptyString,
  base_branch: optionalNonEmptyString,
  pr: optionalNonEmptyString,
  pr_base: optionalNonEmptyString,
});
/**
 * A node's ordered graph overrides, each a `PATH=VALUE` entry in oneagentgraph's
 * dotted-path grammar. The engine composes them after the run-wide list, so the
 * last entry for a path wins, and it is the engine that reads each entry: this is
 * the list's shape, never a second reading of the grammar.
 */
export const nodeSetsSchema = z.array(anyString);

// llmlint: ignore-block[code_lands_in_the_domain_that_owns_it] this repository keeps every read-API record's parser in `@onepipeline-ui/dag-model` and every route call in `@onepipeline-ui/telemetry-client` — `docs/dag-ui.md` holds the app to declaring no schema or API path of its own — and a sealed node's shape, its counts, the server's settings and the unseal route's answer are fields and an answer of the run and node records already parsed here; a confidentiality package of its own would be the only read-API domain split out of that layout.
/**
 * One record of a node sealed in a confidentiality domain, as its shape alone:
 * the domain, the record's kind (`tool_call`, `message`, `reasoning`, …), the tool
 * category its producer classified it under and how many characters it carried —
 * the engine's `transcript::Resolved::Sealed`. Never a word of its content.
 */
export const sealedShapeSchema = z.object({
  domain: nonEmptyString,
  kind: nonEmptyString,
  category: optionalNonEmptyString,
  chars: counter.optional(),
});
export type SealedShape = z.infer<typeof sealedShapeSchema>;

/**
 * What a sealed node's dispatch has done, counted from its records' shape: the
 * engine's `NodeActivity.sealed`. `last_at` is epoch milliseconds.
 */
export const sealedActivitySchema = z.object({
  turns: counter,
  tool_calls: counter,
  messages: counter,
  chars: counter,
  last_at: counter.nullable().optional(),
});
export type SealedActivity = z.infer<typeof sealedActivitySchema>;

/**
 * Where one required skill's `SKILL.md` is, exactly as a dispatch's worker
 * received it: onevcs's `FileLink`, as the engine's `skills-linked` record holds
 * it. `linked` is a permalink at the commit that carried those bytes; `unlinked`
 * says why there is none. `reason` is open because onevcs may name a reason this
 * build has no words for, which the view shows generically rather than refusing
 * the run.
 */
export const skillLinkSchema = z.discriminatedUnion("state", [
  openObject({
    state: z.literal("linked"),
    url: anyString.url(),
    commit: nonEmptyString,
    path: nonEmptyString,
  }),
  openObject({
    state: z.literal("unlinked"),
    reason: nonEmptyString,
    path: optionalNonEmptyString,
  }),
]);
export type SkillLink = z.infer<typeof skillLinkSchema>;

/**
 * One repository skill a plan node names, in the plan's order, with the link the
 * node's latest skill-recording dispatch journalled for it. `link` is absent where
 * no dispatch recorded one: the node has not been dispatched, or its run predates
 * the record.
 */
export const planTaskSkillSchema = openObject({
  name: nonEmptyString,
  link: skillLinkSchema.optional(),
});
export type PlanTaskSkill = z.infer<typeof planTaskSkillSchema>;

/** What the server tells the page about how it was configured. */
export const serverSettingsSchema = openObject({
  /**
   * Days the browser keeps a domain's key before asking again; `0` keeps none
   * past the page's session.
   */
  domain_key_ttl_days: counter,
});
export type ServerSettings = z.infer<typeof serverSettingsSchema>;

/**
 * What changed on disk in one window of a turn, as `oneharness` records it. Each
 * word is open: `status`, `omitted` and `unavailable` are that producer's, and one
 * a later release adds is shown as it came. A file's counts are both absent for a
 * binary one, and `files` lists fewer than `files_total` where more changed.
 */
export const fileChangeSummarySchema = openObject({
  files: z.array(
    openObject({
      path: nonEmptyString,
      old_path: optionalNullableNonEmptyString,
      status: nonEmptyString,
      added: counter.nullable().optional(),
      removed: counter.nullable().optional(),
      omitted: optionalNullableNonEmptyString,
    }),
  ),
  files_total: counter,
  added: counter,
  removed: counter,
  tool_call_ids: z.array(nonEmptyString),
  unavailable: optionalNullableNonEmptyString,
});
export type FileChangeRecord = z.infer<typeof fileChangeSummarySchema>;

/** One call that was open while a change was seen: never a claim that it made it. */
export const fileChangeCallSchema = openObject({
  tool_call_id: nonEmptyString,
  name: optionalNullableString,
  description: optionalNullableString,
});
export type FileChangeCall = z.infer<typeof fileChangeCallSchema>;

/** `GET /api/v2/runs/{run}/file-changes/{id}`: one change whole. */
export const fileChangeContentSchema = openObject({
  id: nonEmptyString,
  node: nullableNonEmptyString,
  at: timestamp.nullable(),
  during: z.array(fileChangeCallSchema),
  summary: fileChangeSummarySchema,
  /** One unified diff in git's format; null where no content was kept. */
  patch: nullableString,
});
export type FileChangeContent = z.infer<typeof fileChangeContentSchema>;

/** One record of a sealed node's conversation, unsealed for its domain's key. */
export const unsealedItemSchema = openObject({
  kind: nonEmptyString,
  text: optionalString,
  name: z.string().nullable().optional(),
  input: anyUnknown.optional(),
  output: z.string().nullable().optional(),
  /** On a `files_changed` item: what it changed, and its diff where one was kept. */
  summary: fileChangeSummarySchema.optional(),
  patch: optionalNullableString,
  description: anyString,
});
export type UnsealedItem = z.infer<typeof unsealedItemSchema>;

/** `POST …/nodes/{node}/unsealed`'s answer: the node's whole conversation. */
export const unsealedSchema = openObject({
  run_id: nonEmptyString,
  node: nonEmptyString,
  domain: z.string().nullable(),
  items: z.array(unsealedItemSchema),
});
export type Unsealed = z.infer<typeof unsealedSchema>;
// llmlint: ignore-end[code_lands_in_the_domain_that_owns_it]

/**
 * One top-level plan node. `task` is optional because one legal node shape has never
 * had it: a lifecycle node that delegates to `steps` carries its prose on each step
 * instead, and so carries no `persona` either. The refinement below holds every other
 * shape to non-empty prose, so an agent or human node that lost its task is still a
 * contract violation rather than a silently blank node view.
 */
const planTaskFields = planStepSchema.extend({
  task: optionalNonEmptyString,
  repo: optionalNonEmptyString,
  steps: z.array(planStepSchema).min(1).optional(),
  session: optionalNonEmptyString,
  project_dir: optionalNonEmptyString,
  base_branch: optionalNonEmptyString,
  branch: optionalNonEmptyString,
  title: optionalNonEmptyString,
  verify_cmd: optionalNonEmptyString,
  skip_verify: optionalBoolean,
  verify_via_ci: optionalBoolean,
  merge_policy: z.enum(["auto", "direct", "none"]).optional(),
  workflow: z.enum(["local", "remote"]).optional(),
  repo_type: z.enum(["single-owner", "team"]).optional(),
  execution_checkout: optionalNonEmptyString,
  stack_bases: z.array(stackBaseSchema).optional(),
  resume: planTaskResumeSchema.optional(),
  /**
   * The node's ordered graph overrides; absent is `[]`. A node, never a step:
   * the engine declares no `sets` on a step. An explicit `[]` is kept as
   * written, which is how an `add` or a `retry` says the node carries none.
   */
  sets: nodeSetsSchema.optional(),
  /**
   * A `kind: command` node's argv as the plan states it (schema 29): the program
   * and its arguments, run with no shell. Absent on every other kind.
   */
  command: z.array(anyString).min(1).optional(),
  /** How long a command node's command may run, in whole seconds; absent is no deadline. */
  timeout_seconds: counter.positive().optional(),
  /** The confidentiality domain the node is sealed in; absent on an unsealed node. */
  domain: optionalNonEmptyString,
  /** A sealed node's activity, counted from its records' shape alone. */
  sealed: sealedActivitySchema.optional(),
  /** The repository skills the node's workers must use; absent where it names none. */
  skills: z.array(planTaskSkillSchema).min(1).optional(),
  /**
   * The attempt of the node's latest dispatch that recorded its skills' links,
   * which every `skills[].link` is read from; absent where none did.
   */
  skills_attempt: counter.positive().optional(),
  /** How many times a skills-bearing node was dispatched; absent where it never was. */
  dispatches: counter.positive().optional(),
});
export const planTaskSchema = planTaskFields.superRefine((task, context) => {
  if (task.steps === undefined && task.task === undefined) {
    context.addIssue({
      code: "custom",
      path: ["task"],
      message: "a plan task without `steps` must carry its own `task` prose",
    });
  }
});
const artifactPathsSchema = openObject({
  gate_log: optionalString,
  worker_report: optionalString,
  oneharness_session: optionalString,
});
const stepResultSchema = openObject({
  id: nonEmptyString,
  kind: nonEmptyString,
  persona: nullableString,
  status: nonEmptyString,
  telemetry: arbitraryRecord.optional(),
  artifacts: artifactPathsSchema.optional(),
});
const humanActionSchema = openObject({
  ref: nonEmptyString,
  task: anyString,
  unblocks: z.array(anyString),
  unblocks_publication: anyBoolean,
});
const resumeSchema = openObject({
  branch: nonEmptyString,
  base_branch: nonEmptyString,
  pr_base: anyString,
  checkpoint: nonEmptyString,
  completed_steps: z.array(anyString),
  pr: nullableString,
  mode: optionalString,
});
/**
 * The release that carried one node's landed work.
 *
 * `style` alone is optional: an envelope written before that field existed carries
 * none, and a node whose release predates it is still a node whose release a reader
 * opens. The other three are what a release *is* — who published it, what was
 * published, and which version — and the server serves no release at all rather
 * than one missing any of them.
 *
 * `style` and `target` are open strings rather than enums for the reason `kind` on
 * a timeline event is: the vocabulary is `onevcs`'s, that library is released on its
 * own schedule, and a conforming server relaying a target this build has never heard
 * of must not have the whole run detail refused over a field it filled correctly.
 */
export const nodeReleaseSchema = openObject({
  identity: nonEmptyString,
  target: nonEmptyString,
  style: optionalNonEmptyString,
  version: nonEmptyString,
});
/**
 * One release a node holding finished work still awaits (schema 27), as the engine's
 * `node-settled` record lists it: `producer` is the producing repository's
 * normalized origin and `target` the release target's name. Open strings, for the
 * reason a {@link nodeReleaseSchema}'s `target` is one.
 */
export const awaitedReleaseSchema = openObject({
  producer: nonEmptyString,
  target: nonEmptyString,
});
/**
 * What a command node's command wrote (schema 29): the log its last
 * `command-started` named, and that file's end where the run holds it. `content`
 * and `truncated` are absent together when the log is gone or lies outside the run.
 */
export const commandLogSchema = openObject({
  path: nonEmptyString,
  content: optionalString,
  truncated: optionalBoolean,
});
export type CommandLog = z.infer<typeof commandLogSchema>;
export const graphResultItemSchema = openObject({
  kind: optionalString,
  log: commandLogSchema.optional(),
  status: optionalString,
  task: optionalString,
  unblocks: z.array(anyString).optional(),
  blocked_by: z.array(anyString).optional(),
  human_actions: z.array(humanActionSchema).optional(),
  completed: optionalBoolean,
  exit_code: z.number().int().nullable().optional(),
  verdicts: z.array(z.unknown()).optional(),
  usage: arbitraryRecord.optional(),
  telemetry: arbitraryRecord.optional(),
  repo: optionalString,
  branch: optionalString,
  commit: optionalString,
  base_branch: optionalString,
  pr_base: optionalString,
  synthetic_stack_base: optionalNullableString,
  stack_bases: z.array(arbitraryRecord).optional(),
  repository_type: z.enum(["single-owner", "team"]).nullable().optional(),
  repo_type: z.enum(["single-owner", "team"]).nullable().optional(),
  publication_workflow: z.enum(["local", "remote"]).nullable().optional(),
  workflow: z.enum(["local", "remote"]).nullable().optional(),
  merge_policy: z.enum(["auto", "direct", "none"]).nullable().optional(),
  outcome: optionalString,
  ok: optionalBoolean,
  pr: optionalNullableString,
  /**
   * Optional *and* nullable, exactly as `pr` beside it is: a payload served before
   * this key existed carries neither, and a node the run recorded no release for is
   * served an absent key rather than an empty object.
   */
  release: nodeReleaseSchema.nullable().optional(),
  /**
   * The releases a `complete-but-draft` or `complete-but-held` node still awaits,
   * one per release in the record's order; absent, never empty, for a node whose
   * settlement named none.
   */
  awaiting: z.array(awaitedReleaseSchema).min(1).optional(),
  detail: optionalString,
  follow_ups: optionalNullableString,
  steps: z.array(stepResultSchema).optional(),
  waiting_steps: z.array(anyString).optional(),
  resume: resumeSchema.nullable().optional(),
  error: optionalNullableString,
  retry_lineage: arbitraryRecord.optional(),
  deferred_cleanup: z.array(anyString).optional(),
  artifacts: artifactPathsSchema.optional(),
});
export const graphPayloadSchema = openObject({
  ok: optionalBoolean,
  state: optionalString,
  started_order: z.array(anyString).optional(),
  results: z.record(anyString, graphResultItemSchema).optional(),
  schema_version: counter.optional(),
});
export const nodeStateSchema = z.enum([
  "running",
  "done",
  "failed",
  "waiting",
  "parked",
  "cancelled",
  "complete-but-draft",
  "complete-but-held",
]);
/**
 * The one authoritative per-node status. `src/payload.rs`'s `NODE_STATUSES` maps
 * whatever a run recorded onto exactly this set, and `@onepipeline-ui/dag-layout`
 * renders exactly this set; `model.e2e.test.ts` holds the two in agreement.
 *
 * `nodeStateSchema` above is the strict journal fold and is a subset of this: it can
 * only speak for nodes the journal recorded something about, so `pending`, `blocked`
 * and `skipped` appear only here. A consumer renders from `GraphState.node_status`
 * and never from an absent `node_states` entry — inferring one is how the sidebar and
 * the detail view came to disagree about the same node.
 */
export const nodeStatusSchema = z.enum([
  "pending",
  // The engine's word for a node eligible now with nothing dispatched (schema 24).
  "ready",
  "running",
  "waiting",
  "blocked",
  "skipped",
  "done",
  "not-completed",
  "failed",
  "parked",
  "cancelled",
  // Finished work waiting on a release before it may land (schema 27): held as a
  // draft change request, or held unlanded on its origin where its publication
  // opens none. `GraphResultItem.awaiting` names what each waits on.
  "complete-but-draft",
  "complete-but-held",
  "unknown",
]);
/**
 * Whether the run has a turn it can address for one in-flight node.
 *
 * `addressable`, deliberately not `interruptible`: it is the precondition for
 * delivering a planner's note into a running turn, and it is the whole of what a
 * server can prove. Whether the harness will *take* the redirection is onejudge's
 * `control`, which no published component reports for a turn in flight — so a
 * field named for that answer would promise what nothing can supply.
 *
 * Never absent for a node the run has in flight, because "no answer" and "cannot"
 * read the same to a planner and only one of them is true. `reason` is present
 * exactly when `addressable` is false. `member` is the graph member whose turn the
 * run would address.
 */
export const nodeControlSchema = openObject({
  addressable: anyBoolean,
  member: optionalNonEmptyString,
  reason: optionalNonEmptyString,
}).superRefine((control, context) => {
  if (control.addressable === (control.reason !== undefined)) {
    context.addIssue({
      code: "custom",
      path: ["reason"],
      message: "a reason is carried exactly when there is no turn to address",
    });
  }
});

/**
 * One decision point holding a subtree of dependents back.
 *
 * The only thing that pauses anything in a continuous engine, and it pauses only
 * what depends on it — a ready human action nobody has attested, or a blocking
 * surface nobody has answered. Independent branches keep running beside it, so a
 * run carrying one of these is *waiting on a person*, never stalled.
 */
export const decisionSchema = openObject({
  id: nonEmptyString,
  kind: anyString,
  unblocks: z.array(nonEmptyString),
});

/**
 * A live edit the run refused (schema 29), as its `edit-rejected` record carried
 * it: who sent it, the command as sent, and why — a plan-edit hook's refusal names
 * the hook. `command` is the sender's own object, which this view shows and never
 * interprets, so it is held to being an object and no further.
 */
export const rejectedEditSchema = openObject({
  at: nonEmptyString,
  author: nonEmptyString,
  command: arbitraryRecord,
  reason: anyString,
  envelope: counter.optional(),
  index: counter.optional(),
  refusal: arbitraryRecord.optional(),
});
export type RejectedEdit = z.infer<typeof rejectedEditSchema>;

/**
 * The run's whole graph state, as one object.
 *
 * There is exactly one of these per run. Under telemetry schema 12 this was one
 * entry of a `rounds` array and carried the round it described; execution is
 * continuous, so the graph a run is converging toward is one graph, with every
 * committed live edit applied to it.
 */
const graphStateFields = openObject({
  run_id: nonEmptyString,
  plan: openObject({
    tasks: z.array(planTaskSchema),
    schema_version: counter.optional(),
    concurrency: counter.positive().optional(),
    name: optionalNonEmptyString,
    goal: openObject({
      id: nonEmptyString,
      text: nonEmptyString,
    }).optional(),
  }),
  node_states: z.record(anyString, nodeStateSchema),
  /** One entry per plan task, so a client never invents a status for a node. */
  node_status: z.record(anyString, nodeStatusSchema),
  /**
   * The plan node ids gating each `blocked` or `skipped` node, in plan order; every
   * other node is absent. Not `GraphResultItem.blocked_by`, which names human action
   * refs on a settled result.
   */
  node_gated_by: z.record(anyString, z.array(nonEmptyString)),
  /**
   * One entry for every node in flight, and for no other: a node with no turn has
   * nothing to redirect.
   */
  node_control: z.record(anyString, nodeControlSchema),
  node_results: z.record(anyString, graphResultItemSchema),
  /** Every decision point currently holding a subtree back; empty when none is. */
  decisions: z.array(decisionSchema),
  attestations: z.array(anyString),
  result: graphPayloadSchema.nullable(),
  last_seq: counter,
  /**
   * The run-wide overrides every future node dispatch composes before a node's
   * own `sets`: the latest accepted `set-run-node-sets`, or the launch's list.
   * Absent is `[]` — a cleared list and one nobody set read the same.
   */
  run_node_sets: nodeSetsSchema.optional(),
  /** Every live edit the run refused, oldest first; absent when it refused none. */
  rejected_edits: z.array(rejectedEditSchema).min(1).optional(),
});
export const graphStateSchema = graphStateFields.superRefine(checkGraph);

/** Every plan task has one status, and every status one plan task. */
function checkGraph(
  graph: {
    readonly plan: { readonly tasks: readonly { readonly id: string }[] };
    readonly node_status: Readonly<Record<string, unknown>>;
    readonly node_gated_by: Readonly<Record<string, readonly string[]>>;
    readonly node_control: Readonly<Record<string, unknown>>;
  },
  context: z.RefinementCtx,
): void {
  const taskIds = new Set(graph.plan.tasks.map((task) => task.id));
  const statusIds = new Set(Object.keys(graph.node_status));
  if (
    taskIds.size !== graph.plan.tasks.length ||
    taskIds.size !== statusIds.size ||
    [...taskIds].some((taskId) => !statusIds.has(taskId))
  ) {
    context.addIssue({
      code: "custom",
      path: ["node_status"],
      message: "must contain exactly one entry for every plan task",
    });
  }
  const invalidGate = Object.entries(graph.node_gated_by).find(
    ([nodeId, blockers]) =>
      !taskIds.has(nodeId) || blockers.some((blocker) => !taskIds.has(blocker)),
  );
  if (invalidGate) {
    context.addIssue({
      code: "custom",
      path: ["node_gated_by"],
      message: "must name only nodes in this graph's plan",
    });
  }
  // A subset rather than an equality, which is the whole of what can be required
  // here: a run whose driver died with a node still recorded `running` has nothing
  // in flight to report, and this repository's own server serves exactly that — an
  // empty `node_control` beside a `running` status. Demanding an entry would refuse
  // the payload of every run that ended that way.
  // llmlint: ignore[boundary_inputs_validated] the missing direction is not a validation this contract can state: `node_status` is what the run *recorded* and `node_control` is what is *in flight now*, and a run whose driver died has the first without the second. `src/payload.rs`'s `graph_state` is where the two are decided together, and `tests/e2e/server.rs` holds it to serving one entry per running node and none for a node with no turn.
  const invalidControl = Object.keys(graph.node_control).find(
    (nodeId) => graph.node_status[nodeId] !== "running",
  );
  if (invalidControl !== undefined) {
    context.addIssue({
      code: "custom",
      path: ["node_control"],
      message: "must name only nodes the run has in flight",
    });
  }
}

export const conversationUsageSchema = openObject({
  cacheReadTokens: usageValue.optional(),
  cacheWriteTokens: usageValue.optional(),
  costUsd: usageValue.optional(),
  inputTokens: usageValue.optional(),
  outputTokens: usageValue.optional(),
});
/**
 * One tool event of a turn, read whole from the transcript (schema 26):
 * `toolCallId` is the harness's identity for the call where it minted one, and
 * `output_truncated` / `input_truncated` appear only on a run recorded before
 * turn records pointed at their transcript, where the recorder cut the copy and
 * no whole copy exists.
 */
export const conversationToolEventSchema = openObject({
  index: counter,
  input: z.unknown().optional(),
  kind: anyString,
  name: optionalNullableString,
  output: optionalNullableString,
  toolCallId: optionalNonEmptyString,
  /** A history record's terminal state for the event (schema 31), e.g. `failed`. */
  status: optionalNonEmptyString,
  output_truncated: z.literal(true).optional(),
  input_truncated: z.literal(true).optional(),
  /** When the call ran (schema 37); a call may carry its end alone. */
  startedAt: timestamp.optional(),
  finishedAt: timestamp.optional(),
  durationMs: z.number().nonnegative().optional(),
  /** Which record the times are from; absent on a result served beside its call. */
  timingSource: z.enum(["history", "journal", "none"]).optional(),
});
/**
 * What one judge of a stacked panel decided on the turn it is served on: its label
 * within the panel, its provider kind, the decision in onejudge's own spelling, and
 * its own reason. Words rather than enums, because every one of them is a
 * producer's vocabulary released on its own schedule.
 */
export const conversationJudgeDecisionSchema = openObject({
  judge: anyString,
  kind: anyString,
  decision: anyString,
  reason: anyString,
});
/**
 * `timestamp` is when the record was *written*, which is when the turn finished.
 * The five optional timing fields are the turn's own measurements, present exactly
 * when the history record carried them: a harness that measures no wall interval
 * records `startedAt`/`finishedAt` as null and only a `durationMs`.
 */
/**
 * One of the agent's own words in a turn (schema 30): a `message` it said or a
 * `reasoning` it published, at the index its tool events are numbered on, so a
 * reader places it among them.
 */
export const conversationAgentEventSchema = openObject({
  index: z.number().int().nonnegative(),
  kind: z.enum(["message", "reasoning"]),
  text: anyString,
  /** When it was said (schema 37), where a record says. */
  startedAt: timestamp.optional(),
  finishedAt: timestamp.optional(),
});
/**
 * Which of the judge's turns a `<session>.judge` turn is (schema 31, plan `a0`):
 * a supervisor's ruling on one worker turn, the verdict judge's, or the closing
 * conclusion. The server decides it from the history record and the report.
 */
export const judgeTurnKindSchema = z.enum([
  "supervisor",
  "verdict",
  "conclusion",
]);
/** A conversation and one of its `turns[].id`, as the two directions name each other. */
export const conversationTurnRefSchema = openObject({
  conversation: nonEmptyString,
  turn: nonEmptyString,
});
/** A judge turn's own kind and the worker turn it ruled on, where one is. */
export const conversationJudgeSchema = openObject({
  kind: judgeTurnKindSchema,
  rules_on: conversationTurnRefSchema.optional(),
});
/** One judge turn that ruled on the worker turn it is served on. */
export const conversationJudgedBySchema = openObject({
  conversation: nonEmptyString,
  turn: nonEmptyString,
  kind: judgeTurnKindSchema,
});
// llmlint: ignore[code_lands_in_the_domain_that_owns_it] this repository keeps every read-API record's parser in `@onepipeline-ui/dag-model` and every route call in `@onepipeline-ui/telemetry-client` — `docs/dag-ui.md` holds the app to declaring no schema or API path of its own — and this is a field of the conversation turn whose schema sits below it; the summary's own record is `oneharness_core`'s, which no browser can read.
/** One change a turn made to its files (schema 38): its summary, never its diff. */
export const conversationFileChangeSchema = openObject({
  /** Absent where the record points at no history to open. */
  id: optionalNonEmptyString,
  index: counter.nullable(),
  at: timestamp.nullable(),
  during: z.array(fileChangeCallSchema),
  /** Null where the history no longer holds the change. */
  summary: fileChangeSummarySchema.nullable(),
});
export type ConversationFileChange = z.infer<
  typeof conversationFileChangeSchema
>;
export const conversationTurnSchema = openObject({
  /** The turn's words in index order; absent on a turn that said nothing. */
  agentEvents: z.array(conversationAgentEventSchema).optional(),
  assistant: nullableString,
  durationMs: usageValue.optional(),
  failureKind: nullableString,
  /** What the turn changed on disk, in history order; absent where nothing is recorded. */
  fileChanges: z.array(conversationFileChangeSchema).optional(),
  finishedAt: timestamp.nullable().optional(),
  harness: anyString,
  id: anyString,
  /** On a judge conversation's turn: its kind and what it ruled on. */
  judge: conversationJudgeSchema.optional(),
  /** On a worker turn: every judge turn that ruled on it; absent where none did. */
  judged_by: z.array(conversationJudgedBySchema).min(1).optional(),
  /** Each judge's decision on this turn; absent on a turn no judge decided on. */
  judges: z.array(conversationJudgeDecisionSchema).optional(),
  model: nullableString,
  modelMs: usageValue.optional(),
  reasoning: nullableString,
  /** When the reply in `assistant` was said (schema 37), where a record says. */
  repliedAt: timestamp.optional(),
  startedAt: timestamp.nullable().optional(),
  status: anyString,
  timestamp,
  toolMs: usageValue.optional(),
  tools: z.array(conversationToolEventSchema),
  unknown: arbitraryRecord,
  usage: conversationUsageSchema,
  user: anyString,
});
export const conversationSchema = openObject({
  canContinue: anyBoolean,
  harnesses: z.array(anyString),
  id: nonEmptyString,
  name: anyString,
  project: anyString,
  startedAt: timestamp,
  state: anyString,
  turns: z.array(conversationTurnSchema),
});
export const dagConversationSchema = openObject({
  conversation: conversationSchema,
  attribution: openObject({
    runId: optionalString,
    nodeId: optionalString,
    stepId: optionalString,
    launchId: optionalString,
    launcher: z.enum(["claude-code", "codex", "unknown"]).optional(),
    transportRole: transportRoleSchema,
    // Absent for a session the run recorded no declared member for, which is
    // what a session under a persona no graph declared is.
    agentRole: agentRoleSchema.optional(),
    parentConversationId: optionalString,
    persona: optionalString,
    finishedAt: timestamp.nullable().optional(),
    inferred: z.literal(true).optional(),
    timing: timingSchema.optional(),
  }),
});
export const nodeConversationsSchema = openObject({
  node: optionalString,
  conversations: z.array(dagConversationSchema),
});

/**
 * `RunDetail.conversations`, accepting both recorded shapes and yielding one.
 *
 * `docs/contract.md` fixes the served shape as a flat `DagConversation[]`, and
 * that is what `src/payload.rs::conversations` returns — each transcript carries its own
 * `attribution.nodeId`, so a consumer that wants them per node groups by it. Payloads
 * that group transcripts under `nodeConversationsSchema` entries stay valid and are
 * flattened into the same list, so a producer or recorded fixture written against
 * that shape keeps parsing.
 */
export const runConversationsSchema = z.union([
  z.array(dagConversationSchema),
  z
    .array(nodeConversationsSchema)
    .transform((groups) => groups.flatMap((group) => group.conversations)),
]);

const verificationCheckSchema = openObject({
  name: anyString,
  state: anyString,
  status: optionalString,
  conclusion: optionalString,
  started_at: timestamp.optional(),
  completed_at: timestamp.optional(),
  required: anyBoolean,
  requirement: optionalString,
  url: anyString.url().nullable().optional(),
});
const verificationRecordSchema = openObject({
  ok: anyBoolean,
  output_tail: anyString,
  artifact_id: optionalNonEmptyString,
});
export const nodeDetailSchema = openObject({
  verification: openObject({
    pre_push_hook: optionalBoolean,
    required_checks: z.array(anyString).optional(),
    required_checks_status: optionalString,
    expected_gate: z.array(anyString).optional(),
    checks: z.array(verificationCheckSchema).optional(),
    records: z.array(verificationRecordSchema),
  }),
  publication: openObject({
    pr_url: anyString.url().optional(),
    branch: optionalString,
    branch_url: anyString.url().optional(),
    merged: anyBoolean,
    base_branch: optionalString,
    commit: optionalString,
    commit_url: anyString.url().optional(),
  }).optional(),
});
export interface LiveActivity {
  event_id: string;
  node: string;
  step?: string;
  at: number;
  kind: string;
  name: string;
  detail: string;
  /**
   * The call in one line, as the server's transcript resolver describes it
   * (schema 26) — the line a reader is shown, never derived here. Absent from a
   * server on `25`, which this client refuses anyway.
   */
  description: string;
  events: number;
  /** A sealed node's latest record, as its shape: present instead of words. */
  sealed?: SealedShape;
}
export const liveActivitySchema: z.ZodType<LiveActivity> = z.object({
  event_id: nonEmptyString,
  node: nonEmptyString,
  step: optionalNonEmptyString,
  at: z.number().finite(),
  kind: anyString,
  name: anyString,
  detail: anyString,
  description: anyString,
  events: z.number().int().nonnegative(),
  sealed: sealedShapeSchema.optional(),
});
export const liveActivityListSchema = z.array(liveActivitySchema);

/**
 * The SDK's telemetry document. `as_of` (schema 28) is when a live reading last
 * folded it, RFC 3339, absent from a complete read's own document.
 */
export const telemetryDocumentSchema = openObject({
  schema_version: counter,
  as_of: timestamp.optional(),
});

export const runDetailSchema = openObject({
  /** The exact SDK telemetry document, including counters and millisecond buckets. */
  telemetry: telemetryDocumentSchema.optional(),
  api_version: z.literal(2),
  telemetry_schema_version: z.literal(TELEMETRY_SCHEMA_VERSION),
  observed_at: timestamp,
  /**
   * `live_activity` (schema 25): what each node was last seen doing from inside
   * a turn, oldest first — the header's activity line, patched with the rest of
   * the detail rather than pushed on a stream of its own.
   */
  run: runTelemetrySchema.extend({
    live_activity: liveActivityListSchema.optional(),
  }),
  graph: graphStateSchema.nullable(),
  /** How the server was configured, as the page needs it. */
  settings: serverSettingsSchema.optional(),
  conversations: runConversationsSchema,
  node_details: z.record(anyString, nodeDetailSchema).optional().default({}),
  launch: runLaunchSchema.optional(),
  provider_health: providerHealthSchema.optional(),
});

/**
 * What a payload still holds back (schema 28). While `complete` is false, a member
 * absent from the payload means not yet known: the page draws "Loading…" or withholds
 * its control, never a zero, an empty or a default.
 */
export const progressSchema = z.strictObject({
  complete: anyBoolean,
  loading: z.array(anyString),
  failed: optionalString,
});
export type Progress = z.infer<typeof progressSchema>;

/** How a value no selective read holds is served in place of itself. */
export const loadingMarkSchema = z.strictObject({ loading: z.literal(true) });
export type LoadingMark = z.infer<typeof loadingMarkSchema>;

export function isLoadingMark(value: unknown): value is LoadingMark {
  return loadingMarkSchema.safeParse(value).success;
}

const liveNodeTelemetrySchema = nodeTelemetrySchema.partial({
  sessions: true,
  turns: true,
  lint: true,
  timing_quality: true,
  linkage_quality: true,
  timing_presence: true,
});

const liveTimingSchema = timingSchema.partial().extend({
  wall_seconds: measured,
});

const liveRunTelemetrySchema = runTelemetrySchema
  .partial({
    usage: true,
    timing_quality: true,
    linkage_quality: true,
    timing_presence: true,
    sources: true,
    node_work_ms: true,
    lint: true,
  })
  .extend({
    timing: liveTimingSchema,
    nodes: z.array(liveNodeTelemetrySchema),
    turns: z.union([counter, loadingMarkSchema]),
    live_activity: liveActivityListSchema.optional(),
  });

const liveGraphStateSchema = graphStateFields
  .partial({
    node_states: true,
    decisions: true,
    attestations: true,
  })
  .extend({
    plan: openObject({
      // The prose joins with the rest of the run, so a first answer's task carries
      // no `task` and is not held to the refinement a complete document is.
      tasks: z.array(planTaskFields),
      schema_version: counter.optional(),
      concurrency: counter.positive().optional(),
      name: optionalNonEmptyString,
      goal: openObject({
        id: nonEmptyString,
        text: nonEmptyString,
      }).optional(),
    }),
  })
  .superRefine(checkGraph);

/**
 * The detail a subscription serves: a {@link runDetailSchema} with `progress`, whose
 * members a first answer leaves out are optional and whose `run.turns` may be marked
 * loading. Only ever read off a subscription; the `GET` routes are complete documents.
 */
export const liveRunDetailSchema = runDetailSchema.extend({
  run: liveRunTelemetrySchema,
  graph: liveGraphStateSchema.nullable(),
  conversations: runConversationsSchema.optional(),
  progress: progressSchema.optional(),
});
export type LiveRunDetail = z.infer<typeof liveRunDetailSchema>;
export type LiveGraphState = z.infer<typeof liveGraphStateSchema>;
export type LiveNodeTelemetry = z.infer<typeof liveNodeTelemetrySchema>;

export const timelineReferenceKindSchema = z.enum([
  "conversation",
  "gate_log",
  "worker_report",
  "oneharness_session",
  "pr",
  "refusal",
]);
export const timelineSpanKindSchema = z.enum([
  "run",
  "node",
  "step",
  "dispatch",
  "verification",
  "publication",
  "pr-drafting",
  "conflict-resolution",
  "human-wait",
  "rollup",
  "queued",
]);
/**
 * Which part of its loop the launched orchestrator is in. Derived by the server from
 * what the run itself recorded — never asserted by the agent, which cannot report that
 * it has stopped talking.
 */
export const supervisoryPhaseSchema = z.enum([
  "starting",
  "dispatching",
  "deciding",
  "surfacing",
  "waiting",
  "settled",
  "finished",
]);
/**
 * Where one timeline item's heavy content lives. The payload never inlines a
 * transcript, a gate log, or a report body, so a consumer fetches only what it opens.
 */
export const timelineReferenceSchema = openObject({
  kind: timelineReferenceKindSchema,
  value: nonEmptyString,
});
/**
 * The moment a planner redirected a node, as the two records that describe it agree.
 *
 * `delivered` is the one field both fill and the one a reader of a turn that changed
 * behaviour is asking: did the note reach the turn that was already running.
 * `oneagentgraph`'s `turn-interrupted` adds the member it addressed, the bytes it
 * offered, and — exactly when the turn did not take them — why; `onepipeline`'s
 * `edit-committed` adds `delivery`, its own word for where the note ended up, and the
 * node it was for — and, where the engine recorded which party of the running
 * conversation took the note, `reached`, whose one word for nobody is `carried` —
 * and, where the record says how a live turn took it, `turn`: `interrupted`, its
 * replacement opened on the note, or `turn-end`, left to end and reached then.
 * `reason` is never carried beside a delivered redirection, so one can never be
 * read as having had a reason it failed.
 */
export const redirectionSchema = openObject({
  delivered: anyBoolean,
  delivery: z.enum(["live", "deferred"]).optional(),
  reached: z
    .enum(["queued", "worker", "supervisor", "judged-with", "carried"])
    .optional(),
  turn: z.enum(["interrupted", "turn-end"]).optional(),
  member: optionalNonEmptyString,
  input_bytes: counter.optional(),
  reason: optionalNonEmptyString,
  node_id: optionalNonEmptyString,
}).superRefine((redirection, context) => {
  if (redirection.delivered && redirection.reason !== undefined) {
    context.addIssue({
      code: "custom",
      path: ["reason"],
      message: "a delivered redirection carries no reason it did not land",
    });
  }
  // The two fields are one fact read by the two producers that record it, so a
  // payload where they disagree is not a redirection this client can render: it
  // would have to choose which half to believe, and either choice is a lie about
  // where the planner's note went.
  if (
    redirection.delivery !== undefined &&
    redirection.delivered !== (redirection.delivery === "live")
  ) {
    context.addIssue({
      code: "custom",
      path: ["delivery"],
      message:
        "`delivery` is `live` exactly when the running turn took the note",
    });
  }
});

/**
 * One thing a node is being held on, from a `release-wait` record.
 *
 * `action` is what somebody has to go and do, and it is carried on **human-step**
 * entries and no others — which is what lets a client draw the waits that need a
 * person told apart from the waits that will clear themselves. `last_answer` is the
 * producer's own word for what the last look found: `not-released`,
 * `awaiting-human-step`, `not-answered` or `not-landed`.
 *
 * Only `dep` is required, because only `dep` says *what* is being waited on; every
 * other field is one the producer fills where it has it, and a server that filled
 * fewer of them has told a reader less rather than told them something wrong.
 */
export const releaseAwaitedSchema = openObject({
  dep: nonEmptyString,
  identity: optionalNonEmptyString,
  target: optionalNonEmptyString,
  style: optionalNonEmptyString,
  action: optionalNonEmptyString,
  since: timestamp.optional(),
  waited_seconds: counter.optional(),
  last_answer: optionalNonEmptyString,
});
/**
 * What one surface record said about the surface, on a `planner-surface-queued`
 * and on the `planner-surfaced` that consumed it.
 *
 * `kind` is an **open** word on the terms `timelineEventSchema.kind` is: the engine
 * declares and acts on `check-in` and `finding`, raises `edit-applied` of its own
 * when an author other than the planner applies an edit, and relays every other
 * well-formed kind a host defines unchanged — so a kind this build has never seen
 * is a surface a host raised, not a payload to refuse. `source` is the author that
 * raised it, in the word the run's bus configuration declared for it, and open for
 * the same reason. Every field is present exactly where the record carried it, on
 * the discipline `redirection` and `release` keep.
 */
export const timelineSurfaceSchema = openObject({
  kind: optionalNonEmptyString,
  message: optionalNonEmptyString,
  source: optionalNonEmptyString,
  blocking: optionalBoolean,
}).superRefine((surface, context) => {
  // A surface that says nothing is not a surface record: the server serves no
  // `surface` at all for a record that carried none of these, so an empty one is
  // a payload this client cannot render rather than one it renders as nothing.
  if (Object.values(surface).every((fact) => fact === undefined)) {
    context.addIssue({
      code: "custom",
      message: "a surface record carries at least one recorded fact",
    });
  }
});
/**
 * What one surface came to (timeline schema 16), on every record of it: folded
 * by the server over the whole reading, whatever filter the event was listed
 * under. `queued_at` is when it was sent, `read_at` when it was first taken and
 * `replied_at` when the reply echoing its correlation was journalled, with that
 * reply's own words under `reply`. Every member is present only where a record
 * carried it, and the words are open, as `surface`'s are.
 */
// llmlint: ignore[code_lands_in_the_domain_that_owns_it] this package is where this repository keeps every read-API record's parser — `docs/dag-ui.md` holds the app to declaring no schema of its own — and `surface_state` is a field of the timeline event whose schema, `timelineEventSchema`, sits beside it here with the `surface` record it extends; a package for one field of one event would split the timeline record across two packages.
export const timelineSurfaceStateSchema = openObject({
  id: counter,
  correlation: optionalNonEmptyString,
  node: optionalNonEmptyString,
  kind: optionalNonEmptyString,
  message: optionalNonEmptyString,
  source: optionalNonEmptyString,
  blocking: optionalBoolean,
  queued_at: timestamp.optional(),
  read_at: timestamp.optional(),
  replied_at: timestamp.optional(),
  reply: openObject({
    author: optionalNonEmptyString,
    message: optionalNonEmptyString,
    completion: optionalBoolean,
    reason: optionalNonEmptyString,
    provenance: optionalNonEmptyString,
  }).optional(),
});
/**
 * Where a change request's review stood, on the six `onevcs` records that say so:
 * a check's `name`, `required` and `state`; a draft's `kind` (`awaiting-checks` for
 * the draft a publication opens while its checks run) and `base`; an early lift's
 * `awaited`, `grace_seconds` and `warned`; and a settlement's `head`, `verdict`
 * (`passed` or `passed-with-skipped`) and the `skipped` checks. Every word is open
 * and served as recorded, because the vocabulary is `onevcs`'s and released on its
 * own schedule; each field is present exactly where the record carried it.
 */
export const timelineReviewSchema = openObject({
  name: optionalNonEmptyString,
  required: optionalBoolean,
  requirement: optionalString,
  url: optionalNullableString,
  state: optionalNonEmptyString,
  kind: optionalNonEmptyString,
  base: optionalNonEmptyString,
  awaited: z.array(nonEmptyString).optional(),
  grace_seconds: z.number().nonnegative().optional(),
  warned: optionalBoolean,
  head: optionalNonEmptyString,
  verdict: optionalNonEmptyString,
  skipped: z.array(nonEmptyString).optional(),
}).superRefine((review, context) => {
  // The server serves no `review` for a record that carried none of these, so an
  // empty one is a payload this client cannot render rather than one it renders
  // as nothing.
  if (Object.values(review).every((fact) => fact === undefined)) {
    context.addIssue({
      code: "custom",
      message: "a review record carries at least one recorded fact",
    });
  }
});
/**
 * What one release record said about itself, under one shape for all six kinds.
 *
 * The six are two producers' halves of one sequencing — `onepipeline` records a node
 * being held, the release arriving and the versions being adopted; `onevcs` records
 * the probe, the acknowledgement and the observation — and a reader meets them in
 * one timeline, so they are served as one object rather than six. Every field is
 * optional and each is present exactly when the record carried it, on the discipline
 * `redirection` above already keeps: the two producers know different halves, and a
 * field defaulted here would be this client inventing what no record said.
 */
export const timelineReleaseSchema = openObject({
  identity: optionalNonEmptyString,
  target: optionalNonEmptyString,
  style: optionalNonEmptyString,
  version: optionalNonEmptyString,
  landing_commit: optionalNonEmptyString,
  actor: optionalNonEmptyString,
  superseded: optionalBoolean,
  form: optionalNonEmptyString,
  outcome: optionalNonEmptyString,
  elapsed_ms: counter.optional(),
  dep: optionalNonEmptyString,
  delivery: optionalNonEmptyString,
  awaiting: z.array(releaseAwaitedSchema).min(1).optional(),
  versions: z
    .array(
      openObject({
        identity: nonEmptyString,
        target: nonEmptyString,
        version: nonEmptyString,
      }),
    )
    .min(1)
    .optional(),
}).superRefine((release, context) => {
  // A release that says nothing is not a release record: the server serves no
  // `release` at all for a record that carried none of these, because an empty
  // object would reach a reader as a release nobody could name — a heading over
  // a blank panel. So an empty one is a payload this client cannot render rather
  // than one it renders as nothing.
  if (Object.values(release).every((fact) => fact === undefined)) {
    context.addIssue({
      code: "custom",
      message: "a release record carries at least one recorded fact",
    });
  }
});
/** Unfiltered dispatch ownership, shared by a record and the session lane. */
export const timelineDispatchGroupSchema = openObject({
  id: nonEmptyString,
  label: nonEmptyString,
  order: counter,
  started_at: timestamp,
});

/**
 * `kind` is an open string on purpose: it is the journal event kind that produced
 * the item, or `conversation-turn` for a turn, and the journal owns that vocabulary.
 *
 * `redirection` appears only on the records that are one — a `turn-interrupted`, or
 * an `edit-committed` that added context to a node — and is deliberately not *keyed*
 * on those two names here, for the same reason `kind` is open at all.
 */
// llmlint: ignore[boundary_inputs_validated] the pairing of `redirection` with a `kind` is not a constraint this parser may enforce: `kind` is the journal event kind and the journal owns that vocabulary, so a conforming server relaying another producer's interrupt record under a name this build has never seen would have its whole timeline refused over a field it filled correctly. What `redirection` itself carries is fully validated above, which is the part this contract does own.
/**
 * The conversation item a timeline row or span stands for (timeline schema 18):
 * `conversation` is an id the conversation route serves, `turn` a `turns[].id` of
 * it, and `part` the part of that turn. The server reads it off the record's own
 * session and turn number, so it names a turn the served transcript does not hold
 * yet, or no longer holds, as well as one it does.
 */
export const conversationItemSchema = openObject({
  conversation: nonEmptyString,
  turn: nonEmptyString,
  part: z.enum(["prompt", "answer", "end"]),
  /**
   * Present, and only ever `true`, where the transcript row at `turn` records a
   * different turn — a later one, relayed ahead of this one. The turn is then
   * not in the transcript yet, and nothing there may be marked.
   */
  gap: z.literal(true).optional(),
});
export type ConversationItem = z.infer<typeof conversationItemSchema>;

export const timelineEventSchema = openObject({
  id: nonEmptyString,
  stream: optionalNonEmptyString,
  seq: counter.optional(),
  journal_order: counter.optional(),
  record_id: optionalNonEmptyString,
  persona: optionalNonEmptyString,
  dispatch_id: optionalNonEmptyString,
  dispatch_group: timelineDispatchGroupSchema.optional(),
  /**
   * Every fact the record's payload carried (timeline schema 16), under its own
   * wire key and as recorded, less the values that say nothing and a `vcs`
   * session's `token`. The keys are the producer's; a reader humanizes them.
   */
  fields: z.record(nonEmptyString, z.json()).optional(),
  kind: nonEmptyString,
  at: timestamp,
  node_id: optionalNonEmptyString,
  step_id: optionalNonEmptyString,
  status: optionalNonEmptyString,
  /**
   * Who submitted an accepted live edit, on an `edit-committed`. The run enforces
   * a per-author op allowlist — a planner may issue every op and a monitor a
   * narrower set — so an observer's self-applied fix and the planner's own
   * decision are two different facts about the same graph.
   */
  author: optionalNonEmptyString,
  redirection: redirectionSchema.optional(),
  /**
   * The release facts a record carried, on the six kinds that carry any and on no
   * other. Not *keyed* on those six names here, for the same reason `redirection`
   * is not keyed on its two: `kind` is the journal event kind and the journal owns
   * that vocabulary.
   */
  // llmlint: ignore[boundary_inputs_validated] the pairing of `release` with a `kind` is the same constraint this parser may not enforce as the `redirection` pairing above, and for the same reason: the six release kinds are `onevcs`'s and `onepipeline`'s, both released on their own schedules, so a conforming server relaying a seventh release record — or relaying one of these six under a name this build has never seen — would have its whole timeline refused over a field it filled correctly. What `release` itself carries is fully validated above, down to refusing one that carries nothing, and that is the part this contract owns.
  release: timelineReleaseSchema.optional(),
  /**
   * What a surface said, on the two kinds that raise and consume one and on no
   * other. Not *keyed* on those two names here, for the reason `release` is not
   * keyed on its six: `kind` is the journal event kind and the journal owns it.
   */
  // llmlint: ignore[boundary_inputs_validated] the pairing of `surface` with a `kind` is the same constraint this parser may not enforce as the `release` pairing above, and for the same reason: the surface kinds are `onepipeline`'s, released on its own schedule, so a conforming server relaying one of them under a name this build has never seen would have its whole timeline refused over a field it filled correctly. What `surface` itself carries is validated above, down to refusing one that carries nothing.
  surface: timelineSurfaceSchema.optional(),
  /**
   * The surface a record names by id (timeline schema 16): a queued or taken
   * surface, a quiet worker, a failed check or checks left unfollowed.
   */
  surface_id: z.number().int().nonnegative().optional(),
  /** The correlation a surface was sent or taken under, or a reply echoed. */
  correlation: optionalNonEmptyString,
  /** What the surface this record belongs to came to, over the whole reading. */
  surface_state: timelineSurfaceStateSchema.optional(),
  /**
   * Where a change request's review stood, on the six `onevcs` kinds that say so
   * and on no other. Not *keyed* on those names, for the reason `surface` is not.
   */
  // llmlint: ignore[boundary_inputs_validated] the pairing of `review` with a `kind` is the same constraint this parser may not enforce as the `surface` pairing above, and for the same reason: the review kinds are `onevcs`'s, released on its own schedule, so a conforming server relaying one under a name this build has never seen would have its whole timeline refused over a field it filled correctly. What `review` itself carries is validated above, down to refusing one that carries nothing.
  review: timelineReviewSchema.optional(),
  reference: timelineReferenceSchema.optional(),
  /**
   * A turn record's one line (timeline schema 14): the server's transcript
   * resolver's description of the entry the record points at, or its
   * `transcript unavailable: <path>: <why>`. Shown as served, never derived here.
   */
  description: optionalString,
  /**
   * A sealed node's record as its shape, in place of a `description`: the row
   * shows what kind of record it was and how long, never what it said.
   */
  sealed: sealedShapeSchema.optional(),
  /**
   * The conversation item this row stands for (timeline schema 18): the turn of
   * the conversation its `reference` names, and which part of it.
   */
  conversation_item: conversationItemSchema.optional(),
  // llmlint: ignore[code_lands_in_the_domain_that_owns_it] this repository keeps every read-API record's parser in `@onepipeline-ui/dag-model` and every route call in `@onepipeline-ui/telemetry-client` — `docs/dag-ui.md` holds the app to declaring no schema or API path of its own — and this is a field of the timeline event whose schema this is.
  /**
   * The change a `turn-activity` of the kind `files_changed` records (timeline
   * schema 20): its summary and what ran while it was seen, never its diff.
   */
  file_change: openObject({
    id: optionalNonEmptyString,
    during: z.array(fileChangeCallSchema),
    summary: fileChangeSummarySchema.nullable(),
  }).optional(),
  /**
   * Where a `turn-activity` sits in the conversation its `reference` names: the
   * producer's index, the call's identity where the harness minted one, and the
   * turn it was published inside — what opening the row focuses that
   * conversation on.
   */
  tool: openObject({
    index: counter,
    tool_call_id: optionalNonEmptyString,
    /** The id of the conversation turn the event was published inside. */
    turn: optionalNonEmptyString,
  }).optional(),
});
/**
 * One discrete wait a `rollup` span absorbed, so a client can draw the stalls a run
 * actually took instead of one bar across the whole contention window.
 */
export const timelineIntervalSchema = openObject({
  started_at: timestamp,
  ended_at: timestamp,
});
/**
 * One reason the loop was not running a node it had not settled, off a `queued` span.
 *
 * `kind` is an **open** string on the terms `timelineEventSchema.kind` is: the
 * vocabulary is `onepipeline`'s, released on its own schedule, so a reason a later
 * engine writes has to reach a reader as its own distinct reason — refusing it would
 * turn a node held by two things into a timeline this client will not render at all.
 * The four that engine writes today are `dependencies` (`blocking`), `concurrency`
 * (`ahead`, `limit`), `decision` (`reference`) and `release` (`awaiting`); every
 * field beside `kind` is present exactly where the record carried it, because a
 * field defaulted here would be this client inventing what no record said.
 */
export const timelineHoldReasonSchema = openObject({
  kind: nonEmptyString,
  blocking: z.array(nonEmptyString).min(1).optional(),
  ahead: z.array(nonEmptyString).min(1).optional(),
  limit: counter.optional(),
  reference: optionalNonEmptyString,
  awaiting: z.array(nonEmptyString).min(1).optional(),
});
/**
 * One interval of recorded work. `ended_at` is null for work the recorded stream
 * never closed — an in-flight run, not an error — and `parent_id` links spans into
 * the tree the recorded nesting implies. `count`, `total_duration_ms` and
 * `intervals` appear only on a `rollup` span, which stands in for thousands of
 * high-frequency records, and `dispatch_id` — the key that groups the several
 * oneharness sessions of one onejudge dispatch — only on a `dispatch` one. The role
 * pair appears on a dispatch and on a `scope=run` rollup of dispatches, which carries
 * the pair every session it summarizes shares: that pair, not either half of it, is
 * the category such a rollup stands for.
 */
export const timelineSpanSchema = openObject({
  id: nonEmptyString,
  kind: timelineSpanKindSchema,
  label: anyString,
  started_at: timestamp,
  ended_at: timestamp.nullable(),
  events: z.array(timelineEventSchema),
  /**
   * How many events the span holds in all (schema 28), wherever `events` is not all
   * of them: a node's first answer lists the node's latest 40 rows across all its
   * spans, each span only its own of them, and Overall lists none.
   */
  events_total: counter.optional(),
  parent_id: optionalNonEmptyString,
  node_id: optionalNonEmptyString,
  step_id: optionalNonEmptyString,
  status: optionalNonEmptyString,
  count: counter.optional(),
  total_duration_ms: counter.optional(),
  intervals: z.array(timelineIntervalSchema).optional(),
  harness_scope: optionalNonEmptyString,
  dispatch_attempt: optionalNonEmptyString,
  agent_role: agentRoleSchema.optional(),
  transport_role: transportRoleSchema.optional(),
  dispatch_id: optionalNonEmptyString,
  dispatch_group: timelineDispatchGroupSchema.optional(),
  reference: timelineReferenceSchema.optional(),
  /** A conversation span's first turn's prompt (timeline schema 18). */
  conversation_item: conversationItemSchema.optional(),
  detail: openObject({
    ok: optionalBoolean,
    output_tail: optionalString,
    artifact_id: optionalString,
  }).optional(),
  phase: supervisoryPhaseSchema.optional(),
  /**
   * Why the loop was not running this node: one entry per thing holding it at that
   * moment, so a node held by more than one is told apart from a node held by one
   * from the array alone.
   *
   * Keyed to the `queued` kind below, unlike `redirection` and `release` on an
   * event. Those two are paired with a *journal* kind, which the journal owns and
   * this parser may not close over; a span's kind is this contract's own closed
   * vocabulary, so "a hold belongs to a hold span" is an invariant this side owns
   * and may hold a server to.
   */
  reasons: z.array(timelineHoldReasonSchema).min(1).optional(),
}).superRefine((span, context) => {
  if (span.reasons !== undefined && span.kind !== "queued") {
    context.addIssue({
      code: "custom",
      path: ["reasons"],
      message: "only a queued span carries the reasons a node was held",
    });
  }
});
/**
 * One stored artifact. A log is served as its end, with `truncated` saying so; a
 * transcript or a report is served whole. An `oneharness_session` (schema 26)
 * also carries `turns` — the invocation read whole from its history file as the
 * one conversation turn it was — and `unavailable`, the resolver's own
 * `transcript unavailable: <path>: <why>`, where none of it could be read.
 */
export const artifactContentSchema = openObject({
  id: nonEmptyString,
  kind: timelineReferenceKindSchema,
  content: anyString,
  truncated: anyBoolean,
  turns: z.array(conversationTurnSchema).optional(),
  unavailable: optionalString,
});
/**
 * The timeline envelope, which carries a version of its own beside the API's.
 *
 * `api_version` says which API this is; `timeline_schema_version` says which *meaning*
 * of the payload under it this is, and moves on its own. Version 1 was the unversioned
 * shape, where the role pair appeared only on a `dispatch` span — so a client could
 * read "carries roles" as "is a dispatch". Version 2 served that pair on a `scope=run`
 * rollup too, naming the category it summarizes, and that inference no longer held.
 * Version 3 serves a rollup that is not a dispatch at all: one carrying no roles,
 * standing for the waits a publication spent blocked on a lock and named by the kind
 * it summarizes, so a client reads the label rather than assuming the kind.
 * Pinned as a literal so a payload from a server on another meaning is refused here
 * rather than rendered as though it agreed.
 */
export const runTimelineSchema = openObject({
  api_version: z.literal(2),
  timeline_schema_version: z.literal(TIMELINE_SCHEMA_VERSION),
  observed_at: timestamp,
  run_id: nonEmptyString,
  spans: z.array(timelineSpanSchema),
  /** What this payload still holds back; absent from a complete document. */
  progress: progressSchema.optional(),
  /**
   * On a node view a subscription keeps live (schema 19): by judge conversation
   * id, how many bytes its newest call's history record holds. It moves as the
   * judge writes, while the journal records nothing.
   */
  judge_activity: z.record(nonEmptyString, counter).optional(),
});

/** One row of a page: a span's event, and the span it belongs to. */
export const timelineEventRowSchema = timelineEventSchema.extend({
  span_id: nonEmptyString,
});
export type TimelineEventRow = z.infer<typeof timelineEventRowSchema>;

/**
 * `GET .../timeline/events`: rows in timeline order, newest page first. `span` is the
 * whole of the span a request named, its `events` excepted.
 */
export const timelineEventsPageSchema = openObject({
  rows: z.array(timelineEventRowSchema),
  next_cursor: nullableNonEmptyString,
  total: counter,
  span: openObject({ id: nonEmptyString }).optional(),
  observed_at: timestamp,
});
export type TimelineEventsPage = z.infer<typeof timelineEventsPageSchema>;

/** The most rows one `rows` line of the node stream holds. */
export const NODE_STREAM_ROWS_PER_LINE = 1_000;

/**
 * One line of `GET .../timeline/node-stream`'s `application/x-ndjson` body: a
 * `start` counting every row and the server's time split, `rows` lines newest
 * first, then `end` — or, once `start` is out, an `error` that ends the body.
 *
 * Mirrors the crate's `NodeStreamLine`, closed as it is (`deny_unknown_fields`);
 * both read the golden `tests/fixtures/run-timeline-node-stream.json`, which the
 * crate's journey pins from the real route.
 */
export const nodeStreamLineSchema = z.discriminatedUnion("kind", [
  z.strictObject({
    kind: z.literal("start"),
    total: counter,
    split: z.strictObject({
      heads_s: z.number().nonnegative(),
      fetch_s: z.number().nonnegative(),
      build_s: z.number().nonnegative(),
    }),
  }),
  z.strictObject({
    kind: z.literal("rows"),
    rows: z.array(timelineEventRowSchema).max(NODE_STREAM_ROWS_PER_LINE),
  }),
  z.strictObject({ kind: z.literal("end") }),
  z.strictObject({ kind: z.literal("error"), message: anyString }),
]);
export type NodeStreamLine = z.infer<typeof nodeStreamLineSchema>;

export const apiErrorSchema = openObject({
  error: openObject({ code: anyString, message: anyString }),
});

export const launchProvenanceSchema = openObject({
  schema_version: z.literal(1),
  launch_id: nonEmptyString,
  launcher: z.enum(["claude-code", "codex"]),
  launcher_session_id: nonEmptyString,
  started_at: timestamp,
  repository_identity: nonEmptyString,
});

export const sseEventNameSchema = z.enum([
  "snapshot",
  "run.changed",
  "conversation.changed",
  "activity.changed",
  "run.removed",
]);
export const sseEventDataSchema = arbitraryRecord;

/**
 * Whether a string is a qualified project id: `<source>:<native>`, the source
 * under onetaskgraph's grammar and the native id a bare identifier — ASCII
 * letters, digits, `-`, `_` and `.`, not starting with `.`, at most 128
 * characters, and carrying no second `:`. The same grammar the route reads an
 * id back through, so a client refuses what the server would.
 */
export function isProjectId(value: string): boolean {
  const separator = value.indexOf(":");
  if (separator === -1) return false;
  const source = value.slice(0, separator);
  const native = value.slice(separator + 1);
  return (
    /^[a-z0-9][a-z0-9-]*$/u.test(source) &&
    native.length > 0 &&
    native.length <= 128 &&
    !native.startsWith(".") &&
    /^[A-Za-z0-9._-]+$/u.test(native)
  );
}

/**
 * A project group of `GET /api/v2/projects`, and the body of
 * `GET /api/v2/projects/{project}`: `{project, name, last_write_at, runs}`.
 *
 * `project` is `null` for the **`(no project)` group** — an ordinary group whose
 * runs recorded no project, ordered by its own recency and never hidden or last by
 * rule — and it is not addressable by id, because it has none. `name` is the plan's
 * name off the newest run that recorded one. `last_write_at` is the newest write in
 * the group in milliseconds since the epoch, or `null` where none of its runs has
 * written. Each row is **the same row `GET /api/v2/runs` serves**, so it carries the
 * run's settlement, node counts, liveness, unread surfaces and last write.
 */
export const projectGroupSchema = openObject({
  project: nullableNonEmptyString,
  name: nullableNonEmptyString,
  last_write_at: nonnegative.nullable(),
  runs: z.array(runSummarySchema),
  /**
   * How many oneharness sessions the project's agents route answers — the union
   * over its runs — under schema 19; absent only where one of its runs' pointer
   * files could not be read.
   */
  agent_count: counter.optional(),
});

/**
 * `GET /api/v2/projects`: the SDK's own grouping, newest activity first — by the
 * group's `last_write_at`, then by project id — with each group's runs newest
 * first, exactly as the flat listing orders them. The order is the server's and a
 * client never recomputes it.
 */
export const projectListSchema = openObject({
  api_version: z.literal(2),
  telemetry_schema_version: z.literal(TELEMETRY_SCHEMA_VERSION),
  observed_at: timestamp,
  projects: z.array(projectGroupSchema),
  unreadable: z.array(unreadableRunRootSchema).optional(),
});

/** `GET /api/v2/projects/{project}`: one group, enveloped. */
export const projectDetailSchema = projectGroupSchema.extend({
  api_version: z.literal(2),
  telemetry_schema_version: z.literal(TELEMETRY_SCHEMA_VERSION),
  observed_at: timestamp,
});

// llmlint: ignore-block[code_lands_in_the_domain_that_owns_it] This package is the shared API wire contract consumed by the browser and telemetry client. The approved outputs contract belongs here beside the other response schemas; tests/fixtures/project-outputs.json is captured from the real route and tests/contract.rs holds it to the SDK response.
/** One attestation recorded on a plan output, and whether it still holds. */
export const planOutputAttestationSchema = z.strictObject({
  kind: nonEmptyString,
  by: anyString,
  at: anyString,
  state: z.enum(["valid", "void"]),
  /** Why it no longer holds, in the engine's word; `null` while it holds. */
  reason: z.string().min(1).nullable(),
});

/** One registered output of a plan: a document rendered from a plan-output name. */
export const planOutputSchema = z.strictObject({
  id: nonEmptyString,
  title: anyString,
  template: nonEmptyString,
  /** What the name's registration says it is: the output's label. */
  description: anyString,
  template_digest: nonEmptyString,
  url: z.string().nullable(),
  path: z.string().nullable(),
  attestations: z.array(planOutputAttestationSchema),
});
export type PlanOutput = z.infer<typeof planOutputSchema>;

/**
 * `GET /api/v2/projects/{project}/outputs`: the engine's own `PlanOutputs`,
 * unenveloped, its outputs in the engine's order. Declared from the golden the
 * real route served (`tests/fixtures/project-outputs.json`).
 */
export const projectOutputsSchema = z.strictObject({
  project: nonEmptyString,
  outputs: z.array(planOutputSchema),
});
export type ProjectOutputs = z.infer<typeof projectOutputsSchema>;
// llmlint: ignore-end[code_lands_in_the_domain_that_owns_it]

/**
 * The envelope every wrapped verb answers under, beside the run it is about.
 *
 * Every mutation and every rendered read carries these, so a client can hold a
 * receipt to the schema it was served under exactly as it holds a list.
 */
const verbEnvelope = {
  api_version: z.literal(2),
  telemetry_schema_version: z.literal(TELEMETRY_SCHEMA_VERSION),
  observed_at: timestamp,
} as const;

/**
 * Whose words a ruling is, as the engine's `onepipeline::provenance::Provenance`
 * spells it: a manager's ruling is a strong default a dispatch may decline with
 * its reason, and a user's binds. A record without the field — every one written
 * before engine 0.110.0 — is the manager's ({@link provenanceOf}).
 */
export const provenanceSchema: z.ZodType<Provenance> = z.enum([
  "manager",
  "user",
]);

/** `provenance` as a record states it, absent read as the engine reads it: `manager`. */
export const provenanceOf = (stated: unknown): Provenance =>
  stated === "user" ? "user" : "manager";

/**
 * `POST /api/v2/runs/{run}/stop`: `verbs::Stopped`. `owner` is the owner as the
 * engine names it to the caller — `[mine]` for the acting session's own run, and
 * the launcher with a digest for another's, never the raw session. `stopped` is
 * whether every process the run named was reached or none was left to; a teardown
 * that was not clean is not a stop and is refused as `409 not_stopped` instead.
 */
export const stoppedSchema = openObject({
  ...verbEnvelope,
  run_id: nonEmptyString,
  stopped: anyBoolean,
  owner: nonEmptyString,
  forced: anyBoolean,
  teardown: nonEmptyString,
});

/**
 * The grace the engine gives a dispatch to end itself when a shutdown names
 * none, in seconds: the default its own binary takes without `--grace`. A client
 * offering a grace starts from this so that the default it shows is the one the
 * engine would have applied.
 */
export const SHUTDOWN_DEFAULT_GRACE_SECONDS = 600;

/** The API shuts down the entire host. */
export const shutdownScopeSchema = z.enum(["host"]);

/** The sole scope `POST /api/v2/shutdown` accepts. */
export const hostShutdownScopeSchema = z.enum(["host"]);

/**
 * What a dispatch's interrupt was answered with. None is a failure of the
 * shutdown: `no-turn` is a dispatch with nothing to redirect, `failed` a lever
 * that broke, and `not-asked` the forced path, where nothing was asked at all.
 */
export const shutdownInterruptSchema = z.enum([
  "delivered",
  "no-turn",
  "failed",
  "not-asked",
]);

/** How a dispatch the shutdown acted on ended. */
export const dispatchEndingSchema = z.enum([
  "graceful",
  "killed",
  "still-running",
]);

/** What preserving one branch found to do. */
export const branchPreservedSchema = z.enum([
  "pushed",
  "already-on-origin",
  "no-remote",
  "refused",
]);

/**
 * `POST /api/v2/shutdown`: the engine's
 * report of a shutdown it performed, whatever it found.
 *
 * `complete` is false when a dispatch was killed at the deadline, a teardown was
 * not clean, or a branch could not be preserved — a report a client must never
 * read as a plain success. `teardown` is `stop`'s own vocabulary and open on the
 * terms {@link stoppedSchema} keeps it. `not_pushed_unread` is set when the host's
 * other unpublished branches could not be read, and is never a count of zero.
 */
export const shutdownReportSchema = openObject({
  ...verbEnvelope,
  scope: shutdownScopeSchema,
  root: anyString,
  grace_seconds: counter,
  forced: anyBoolean,
  complete: anyBoolean,
  runs: z.array(
    openObject({
      run_id: nonEmptyString,
      owner: nonEmptyString,
      forced_over_owner: anyBoolean,
      dispatches: z.array(
        openObject({
          node: nonEmptyString,
          pid: counter,
          interrupt: shutdownInterruptSchema,
          detail: anyString,
          ended: dispatchEndingSchema,
          waited_ms: counter,
        }),
      ),
      teardown: nonEmptyString,
      branches: z.array(
        openObject({
          identity: anyString,
          branch: anyString,
          result: branchPreservedSchema,
          remote: nullableString,
          commit: nullableString,
          detail: anyString,
        }),
      ),
    }),
  ),
  not_pushed: z.array(openObject({ identity: anyString, branch: anyString })),
  not_pushed_unread: nullableString,
  rendered: anyString,
});

/**
 * `GET /api/v2/unwatched`: one entry per run the acting session owns that the
 * engine's `unwatched` verb reports as owed and not watched, by that verb's own
 * rule, and what could not be resolved in the engine's words. An unattributed
 * server owns no run and reports none.
 */
export const unwatchedSchema = openObject({
  ...verbEnvelope,
  /**
   * The acting session's own key — the digest a run-list row carries at
   * `launch.session_key` — and so the one way a client can say which of the runs
   * it lists this server's session owns, under schema 20. Absent for an
   * unattributed server, which owns no run.
   */
  session_key: optionalNonEmptyString,
  reported: z.array(
    openObject({
      run: nonEmptyString,
      standing: nonEmptyString,
      why_not_watched: anyString,
    }),
  ),
  unresolved: z.array(anyString),
});

/**
 * A verb rendered over the whole root — `host`, and `goals` given no run: the
 * SDK's own text, byte for byte what the binary prints, with the roots it refused
 * beside it on the terms the run list names one.
 */
/** The engine's versioned host reading, projected without renaming its fields. */
export const hostReadingSchema = openObject({
  schema_version: z.literal(1),
  host: anyString,
  root: anyString,
  root_error: nullableString,
  free_space: z.array(
    openObject({
      roots: z.array(
        openObject({
          role: anyString,
          path: nullableString,
          measured_at: nullableString,
        }),
      ),
      free_bytes: counter.nullable(),
      total_bytes: counter.nullable(),
      error: nullableString,
    }),
  ),
  dispatches: z.array(
    openObject({
      run: anyString,
      node: anyString,
      launcher: anyString,
      age_ms: nonnegative.nullable(),
      proof: z.enum(["held", "unproven"]),
      unproven: nullableString,
    }),
  ),
  gone: z.array(
    openObject({ run: anyString, node: anyString, reason: anyString }),
  ),
  skipped: z.array(openObject({ path: anyString, reason: anyString })),
});

export const renderedRootSchema = openObject({
  ...verbEnvelope,
  reading: hostReadingSchema.optional(),
  rendered: anyString,
  unreadable: z.array(unreadableRunRootSchema).optional(),
});

/** A verb rendered over one run — `results`, and `goals` given a run. */
export const renderedRunSchema = openObject({
  ...verbEnvelope,
  run_id: nonEmptyString,
  rendered: anyString,
});

/**
 * `GET /api/v2/runs/{run}/status`: the run's driver liveness in the engine's own
 * word, its unread surfaces, every node's status as the run last settled it, its
 * one-line summary, and the text `onepipeline status RUN` prints.
 */
export const runStatusSchema = openObject({
  ...verbEnvelope,
  run_id: nonEmptyString,
  liveness: runLivenessSchema,
  unread_surfaces: openObject({
    count: counter,
    oldest_seconds: nonnegative.nullable(),
  }),
  node_status: z.record(anyString, nonEmptyString),
  summary: anyString,
  rendered: anyString,
});

/**
 * `GET /api/v2/runs/{run}/transcript?node=ID`: the CLI's rendering of a node's
 * transcript. A node the run never dispatched is the engine's refusal, never an
 * empty rendering.
 */
export const runTranscriptSchema = openObject({
  ...verbEnvelope,
  run_id: nonEmptyString,
  node: optionalNullableNonEmptyString,
  rendered: anyString,
});

/**
 * `GET /api/v2/runs/{run}/telemetry`: the SDK's own document for the run, the one
 * `onepipeline telemetry RUN` prints, carrying its own `schema_version`. Open past
 * that, because the document is the engine's and is shown as served.
 */
export const runTelemetryDocumentSchema = openObject({
  ...verbEnvelope,
  run_id: nonEmptyString,
  telemetry: openObject({ schema_version: counter }),
});

/**
 * The label keys the engine stamps on every oneharness session a launch under a
 * run writes, and the words its `scope` takes.
 *
 * A copy of `onepipeline::agents`'s constants — the engine's own contract, which
 * nothing a browser can read declares — gated from the crate's suite, which
 * links the engine and holds these to it. Every other key on a session's labels
 * is the repository's own, stamped by whatever launched the harness, and is
 * shown as the word it chose.
 */
export const AGENT_LABELS = {
  runId: "onepipeline.run_id",
  project: "onepipeline.project",
  scope: "onepipeline.scope",
  node: "onepipeline.node",
  step: "onepipeline.step",
  attempt: "onepipeline.attempt",
} as const;
/** The prefix every key the engine owns sits under; the rest are the repository's. */
export const AGENT_LABEL_PREFIX = "onepipeline.";
/**
 * Which launch of a run a session was written under: a node-scope dispatch (a
 * lifecycle step included), the dag-scope observer graph, the drafting graph
 * a change request's body comes from, or the drafting graph a review comment's
 * reply comes from — in the order a reader scans them.
 */
// llmlint: ignore[code_lands_in_the_domain_that_owns_it] the engine owns these scope words and states them in Rust, which no browser can read, so this model is where the client's one copy lives; `tests/contract.rs::the_browser_clients_copy_of_the_agent_label_vocabulary_matches_the_engines` holds it to the linked `onepipeline::agents::Scope::ALL`, and failed naming `review-reply` when the pin moved to 0.78.0.
export const AGENT_SCOPES = [
  "node",
  "observer",
  "pr-author",
  "review-reply",
] as const;
export type AgentScope = (typeof AGENT_SCOPES)[number];

/**
 * One harness run of a session, as its pointer line names it: the history id —
 * also the artifact id `GET /api/v2/runs/{run}/artifacts/{id}` serves its
 * transcript under — the harness, its variant where the identity names one,
 * the whole configured id, and when it began.
 */
export const agentRunSchema = openObject({
  history_id: nonEmptyString,
  harness: nonEmptyString,
  variant: optionalNonEmptyString,
  harness_id: nonEmptyString,
  started: timestamp,
});

/**
 * One oneharness session a launch under a run wrote, as the SDK serves it: the
 * session's id (its file's stem), its name, the store it is under, its project
 * slug and file, the directory the harness ran in, when its first harness run
 * began, its labels — the engine's keys and the repository's own — and its
 * harness runs in file order. Beside those, `run_id` is the run whose pointer
 * file the line is in, which is the run the transcript is opened under; a
 * project's union reads it off the engine's label and leaves it off an entry
 * that carries none.
 */
export const agentSessionSchema = openObject({
  history_session: nonEmptyString,
  name: nonEmptyString,
  // llmlint: ignore-block[secrets_stay_server_side] the store, the project slug, the file and the working directory are the SDK's own fields for the entry, named one by one in `docs/contract.md` and printed by `onepipeline agents RUN` to the same operator: they say where the operator's own transcripts are, and are not a credential. The browser opens nothing by them — a transcript is asked for by the run and the history id alone, and the server resolves the store's path itself.
  history_dir: nonEmptyString,
  history_project: nonEmptyString,
  history_file: nonEmptyString,
  project: nonEmptyString,
  // llmlint: ignore-end[secrets_stay_server_side]
  started: timestamp,
  labels: z.record(anyString, anyString),
  runs: z.array(agentRunSchema),
  run_id: optionalNonEmptyString,
});

const agentsListing = {
  ...verbEnvelope,
  sessions: z.array(agentSessionSchema),
  /** The lines the reader counted and did not read: a torn tail, or a foreign line. */
  skipped: counter,
} as const;

/**
 * `GET /api/v2/runs/{run}/agents` and `GET /api/v2/runs/{run}/nodes/{node}/agents`:
 * every session the run's launches wrote, or the ones one node's dispatches
 * wrote. A run with no pointer file, and a node that dispatched nothing, are an
 * empty list rather than an error.
 */
export const runAgentsSchema = openObject({
  ...agentsListing,
  run_id: nonEmptyString,
  node: optionalNonEmptyString,
});

/** `GET /api/v2/projects/{project}/agents`: the union over the project's runs. */
export const projectAgentsSchema = openObject({
  ...agentsListing,
  project: nonEmptyString,
});

/**
 * The pushed-changes protocol `docs/contract.md` states under "Subscriptions":
 * a tab subscribes to the sidebar and at most one visible run view, is answered
 * with the state it shows at one publication boundary, and is then pushed only
 * what changed — a trimmed row per run that moved, and a patch of the visible
 * payload. Every object here is strict: a field the contract does not name is a
 * frame this client does not understand, never one it reads past.
 */
const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/u;
export const subscriptionIdSchema = anyString.regex(UUID);
/** `<epoch UUID>:<unsigned decimal sequence>`, written one way only. */
export const eventIdSchema = z
  .string()
  .regex(
    /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}:(0|[1-9][0-9]*)$/u,
  );

/** What a tab shows besides the sidebar: nothing, one run view, or Action items. */
export const subscriptionViewSchema = z.union([
  z.strictObject({ type: z.literal("sidebar") }),
  z.strictObject({
    type: z.literal("detail"),
    run_id: nonEmptyString,
    filter: optionalNonEmptyString,
  }),
  z.strictObject({
    type: z.literal("timeline"),
    run_id: nonEmptyString,
    scope: z.literal("run"),
    filter: optionalNonEmptyString,
  }),
  z.strictObject({
    type: z.literal("timeline"),
    run_id: nonEmptyString,
    scope: z.literal("node"),
    node: nonEmptyString,
    filter: optionalNonEmptyString,
  }),
  // llmlint: ignore[code_lands_in_the_domain_that_owns_it] the subscription protocol is one closed contract, `docs/contract.md`'s, whose views and frames this one union declares for every consumer and `tests/fixtures` pins; the human-item records themselves live in `./human-items.ts`, and the plan names this union as what gains the view.
  z.strictObject({
    type: z.literal("human-items"),
    filter: humanItemFilterSchema.optional(),
    item: optionalNonEmptyString,
  }),
]);

/**
 * One run as the sidebar renders it, and nothing more: its displayed identity,
 * project, kind, state, node counts, last activity and launch time.
 */
export const sidebarRowSchema = z.strictObject({
  id: nonEmptyString,
  name: anyString,
  group: z
    .strictObject({
      project: anyString,
      name: anyString,
      /**
       * Whether the run was launched from this project itself (schema 33),
       * rather than grouped into it by an explicit group or a copy origin.
       */
      own: z.boolean(),
    })
    .nullable(),
  kind: nullableString,
  state: nonEmptyString,
  nodes: z.strictObject({
    total: counter,
    done: counter,
    failed: counter,
    running: counter,
    /** The nodes waiting on a person (schema 33), from the same projection. */
    waiting: counter,
  }),
  updated_at: timestamp,
  started_at: timestamp.optional(),
  /**
   * The session that launched the run (schema 32), where its history is
   * recorded: the run list's `launch.session_key` and launcher word. `null`
   * for a run whose launcher recorded no session or no history.
   */
  session: z
    .strictObject({
      key: z.string().min(1),
      launcher: z.enum(["claude-code", "codex", "unknown"]),
    })
    .nullable(),
  /**
   * The run id the run's `labels.parent` names (schema 32), else the run the
   * engine recorded as having launched it (schema 36), else `null`.
   */
  parent: z.string().min(1).nullable(),
  /**
   * The node of `parent` that launched the run (schema 36), or `null` where no
   * node did, or where `parent` is a label naming a run that did not launch it.
   */
  parent_node: z.string().min(1).nullable(),
});
/** The fields a sidebar row carries, in the order the contract lists them. */
export const SIDEBAR_ROW_FIELDS = Object.keys(sidebarRowSchema.shape);

export const visibleStateSchema = z.union([
  z.strictObject({ type: z.literal("sidebar") }),
  z.strictObject({
    type: z.literal("detail"),
    run_id: nonEmptyString,
    detail: liveRunDetailSchema,
  }),
  z.strictObject({
    type: z.literal("timeline"),
    run_id: nonEmptyString,
    scope: z.literal("run"),
    detail: liveRunDetailSchema,
    timeline: runTimelineSchema,
  }),
  z.strictObject({
    type: z.literal("timeline"),
    run_id: nonEmptyString,
    scope: z.literal("node"),
    node: nonEmptyString,
    detail: liveRunDetailSchema,
    timeline: runTimelineSchema,
  }),
  // llmlint: ignore[code_lands_in_the_domain_that_owns_it] the subscription protocol is one closed contract, `docs/contract.md`'s, whose views and frames this one union declares for every consumer and `tests/fixtures` pins; the human-item records themselves live in `./human-items.ts`, and the plan names this union as what gains the view.
  humanItemsVisibleSchema,
]);

export const subscriptionSnapshotSchema = z.strictObject({
  id: eventIdSchema,
  /**
   * The rows, or `null` for a `detail` or `timeline` view (schema 28),
   * whose rows are its stream's first frame, `sidebar.snapshot`.
   */
  sidebar: z.array(sidebarRowSchema).nullable(),
  visible: visibleStateSchema,
});

/** One step of a patch path: an object key or a non-negative array index. */
const pathSchema = z.array(z.union([anyString, counter]));
export const patchOpSchema = z.union([
  z.strictObject({ p: pathSchema, v: z.unknown() }),
  z.strictObject({ p: pathSchema, a: z.array(z.unknown()) }),
  z.strictObject({ p: pathSchema, d: z.literal(true) }),
]);

const frameCommon = {
  id: eventIdSchema,
  base: eventIdSchema,
  subscription: subscriptionIdSchema,
};
export const resetReasonSchema = z.enum([
  "unknown-cursor",
  "stale-cursor",
  "server-restarted",
]);
export const resetFrameSchema = z.strictObject({
  ...frameCommon,
  type: z.literal("reset"),
  reason: resetReasonSchema,
  snapshot: subscriptionSnapshotSchema,
});
export const subscriptionFrameSchema = z.union([
  resetFrameSchema,
  z.strictObject({
    ...frameCommon,
    type: z.literal("sidebar.snapshot"),
    rows: z.array(sidebarRowSchema),
  }),
  z.strictObject({
    ...frameCommon,
    type: z.literal("run.changed"),
    row: sidebarRowSchema,
  }),
  z.strictObject({
    ...frameCommon,
    type: z.literal("run.removed"),
    run_id: nonEmptyString,
  }),
  z.strictObject({
    ...frameCommon,
    type: z.literal("detail.patch"),
    run_id: nonEmptyString,
    ops: z.array(patchOpSchema),
  }),
  z.strictObject({
    ...frameCommon,
    type: z.literal("timeline.patch"),
    run_id: nonEmptyString,
    scope: z.literal("run"),
    ops: z.array(patchOpSchema),
  }),
  z.strictObject({
    ...frameCommon,
    type: z.literal("timeline.patch"),
    run_id: nonEmptyString,
    scope: z.literal("node"),
    node: nonEmptyString,
    ops: z.array(patchOpSchema),
  }),
  // llmlint: ignore[code_lands_in_the_domain_that_owns_it] the subscription protocol is one closed contract, `docs/contract.md`'s, whose views and frames this one union declares for every consumer and `tests/fixtures` pins; the human-item records themselves live in `./human-items.ts`, and the plan names this union as what gains the view.
  z.strictObject({
    ...frameCommon,
    type: z.literal("human-items.patch"),
    ops: z.array(patchOpSchema),
  }),
]);
/** Every frame type a subscription stream carries, as its SSE event name. */
export const SUBSCRIPTION_FRAME_TYPES = [
  "reset",
  "sidebar.snapshot",
  "run.changed",
  "run.removed",
  "detail.patch",
  "timeline.patch",
  // llmlint: ignore[code_lands_in_the_domain_that_owns_it] the subscription protocol is one closed contract, `docs/contract.md`'s, whose views and frames this one union declares for every consumer and `tests/fixtures` pins; the human-item records themselves live in `./human-items.ts`, and the plan names this union as what gains the view.
  "human-items.patch",
] as const;

/** `201` to `POST /api/v2/subscriptions`. */
export const subscribedSchema = z.strictObject({
  subscription: subscriptionIdSchema,
  view: subscriptionViewSchema,
  initial: z.union([
    z.strictObject({
      type: z.literal("snapshot"),
      snapshot: subscriptionSnapshotSchema,
    }),
    resetFrameSchema,
  ]),
});

/** How many of a span's latest events a node's window holds. */
export const TIMELINE_WINDOW_EVENTS = 40;

/**
 * Every member `detail` holds on a first answer, the only ones it may hold: `*` is
 * each element or key. Stated in `docs/contract.md` and declared by the server.
 */
export const FIRST_ANSWER_DETAIL_PATHS: readonly string[] = [
  "api_version",
  "telemetry_schema_version",
  "observed_at",
  "progress",
  "run.run_id",
  "run.state",
  "run.phase",
  "run.last_event",
  "run.timing.wall_seconds",
  "run.nodes.*.node",
  "run.nodes.*.status",
  "run.nodes.*.outcome",
  "run.nodes.*.failure",
  "run.turns",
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
  "node_details",
];

/** The members a path list allows, one level per step; `*` stands for any key or item. */
type AllowedTree = Map<string, AllowedTree>;

function allowedTree(paths: readonly string[]): AllowedTree {
  const root: AllowedTree = new Map();
  for (const path of paths) {
    let at = root;
    for (const step of path.split(".")) {
      let next = at.get(step);
      if (next === undefined) {
        next = new Map();
        at.set(step, next);
      }
      at = next;
    }
  }
  return root;
}

const FIRST_ANSWER_TREE = allowedTree(FIRST_ANSWER_DETAIL_PATHS);

function unnamedBelow(
  value: unknown,
  allowed: AllowedTree,
  path: string,
  found: string[],
): void {
  if (allowed.size === 0) return;
  if (Array.isArray(value)) {
    const each = allowed.get("*");
    if (each === undefined) return;
    value.forEach((item, index) => {
      unnamedBelow(item, each, `${path}[${index}]`, found);
    });
    return;
  }
  if (typeof value !== "object" || value === null) return;
  for (const [key, member] of Object.entries(value)) {
    const below = allowed.get(key) ?? allowed.get("*");
    if (below === undefined) {
      found.push(`${path}.${key}`);
      continue;
    }
    unnamedBelow(member, below, `${path}.${key}`, found);
  }
}

function spanMemberViolations(
  span: Record<string, unknown>,
  path: string,
  found: string[],
): void {
  for (const key of Object.keys(span))
    if (!Object.hasOwn(timelineSpanSchema.shape, key))
      found.push(`${path}.${key}`);
  const events = Array.isArray(span.events) ? span.events : [];
  events.forEach((event: unknown, index: number) => {
    if (typeof event !== "object" || event === null) return;
    for (const key of Object.keys(event))
      if (!Object.hasOwn(timelineEventSchema.shape, key))
        found.push(`${path}.events[${index}].${key}`);
  });
}

/**
 * What a timeline payload holds that the contract does not let it: a span's `detail`
 * or whole `events`, a member no schema names, or on Overall before the rest a
 * harness-scope span. Names one violation per offence, as a path.
 */
export function timelineViolations(
  timeline: { readonly spans: readonly unknown[] },
  scope: "run" | "node",
  complete: boolean,
): readonly string[] {
  const found: string[] = [];
  timeline.spans.forEach((raw, index) => {
    const at = `timeline.spans[${index}]`;
    if (!isRecord(raw)) {
      found.push(`${at}: not an object`);
      return;
    }
    const span = raw;
    spanMemberViolations(span, at, found);
    if (span.harness_scope !== undefined && scope === "run" && !complete)
      found.push(`${at}.harness_scope`);
    if (span.detail !== undefined && !complete) found.push(`${at}.detail`);
    const events = Array.isArray(span.events) ? span.events : [];
    if (scope === "run" && events.length > 0)
      found.push(`${at}.events: ${events.length} listed`);
    if (scope === "node" && events.length > TIMELINE_WINDOW_EVENTS)
      found.push(`${at}.events: ${events.length} listed`);
  });
  return found;
}

/**
 * What a subscription's visible payload holds that the contract does not let it, or
 * nothing. Reads a first answer's detail by {@link FIRST_ANSWER_DETAIL_PATHS}, a
 * finished one through {@link runDetailSchema} (paths still marked loading excepted),
 * and every timeline by {@link timelineViolations}.
 */
export function visibleViolations(visible: VisibleState): readonly string[] {
  if (visible.type === "sidebar" || visible.type === "human-items") return [];
  const found: string[] = [];
  const progress = visible.detail.progress;
  const complete = progress?.complete === true;
  if (progress === undefined) found.push("detail.progress: absent");
  if (!complete)
    unnamedBelow(visible.detail, FIRST_ANSWER_TREE, "detail", found);
  else if ((progress?.loading.length ?? 0) === 0) {
    const parsed = runDetailSchema.safeParse(visible.detail);
    if (!parsed.success) {
      for (const issue of parsed.error.issues)
        found.push(`detail.${issue.path.join(".")}: ${issue.message}`);
    }
  }
  if (visible.type === "timeline") {
    if (visible.timeline.progress === undefined)
      found.push("timeline.progress: absent");
    found.push(
      ...timelineViolations(
        visible.timeline,
        visible.scope,
        visible.timeline.progress?.complete === true,
      ),
    );
  }
  return found;
}

/**
 * Whether a patch frame's operations carry a span's whole `events`: every value is
 * walked for an `events` list longer than a node's window, and on Overall (`run`) any
 * that lists one at all.
 */
export function frameCarriesWholeEvents(
  frame: { readonly ops: readonly unknown[] },
  scope: "run" | "node",
): boolean {
  const limit = scope === "run" ? 0 : TIMELINE_WINDOW_EVENTS;
  const walk = (value: unknown): boolean => {
    if (Array.isArray(value)) return value.some(walk);
    if (typeof value !== "object" || value === null) return false;
    for (const [key, member] of Object.entries(value)) {
      if (key === "events" && Array.isArray(member) && member.length > limit)
        return true;
      if (walk(member)) return true;
    }
    return false;
  };
  const overLimit = (op: unknown): boolean => {
    if (typeof op !== "object" || op === null) return false;
    const { p, v, a } = op as {
      readonly p?: readonly unknown[];
      readonly v?: unknown;
      readonly a?: readonly unknown[];
    };
    if (p?.at(-1) !== "events") return false;
    return (
      (Array.isArray(v) && v.length > limit) ||
      (Array.isArray(a) && a.length > limit)
    );
  };
  return frame.ops.some((op) => overLimit(op) || walk(op));
}

/** `410` to a stream asked for a subscription this server cannot serve. */
export const subscriptionUnavailableSchema = z.strictObject({
  code: z.literal("subscription-unavailable"),
  reason: z.enum(["expired", "server-restarted", "unknown"]),
});

export type SubscriptionView = z.infer<typeof subscriptionViewSchema>;
export type SidebarRow = z.infer<typeof sidebarRowSchema>;
export type VisibleState = z.infer<typeof visibleStateSchema>;
export type SubscriptionSnapshot = z.infer<typeof subscriptionSnapshotSchema>;
export type PatchOp = z.infer<typeof patchOpSchema>;
export type ResetFrame = z.infer<typeof resetFrameSchema>;
export type SubscriptionFrame = z.infer<typeof subscriptionFrameSchema>;
export type Subscribed = z.infer<typeof subscribedSchema>;
export type SubscriptionUnavailable = z.infer<
  typeof subscriptionUnavailableSchema
>;

/** Why a patch could not be applied: the protocol error a client shows. */
export class PatchError extends Error {
  constructor(message: string) {
    super(message);
    this.name = "PatchError";
  }
}

/**
 * Apply `ops` to `target` atomically, returning the patched copy and leaving
 * `target` untouched — or throwing {@link PatchError} for any operation the
 * contract does not allow: replacing or deleting the root, a parent that does
 * not exist, an index past its array's end, an append to a non-array, or a
 * deletion inside an array. Only what a path walks through is copied, so a
 * patch costs what it changes rather than the payload.
 */
export function applyPatch<T>(target: T, ops: readonly PatchOp[]): T {
  let root: unknown = target;
  for (const op of ops) root = applyOne(root, op);
  // The payload the operations were written against, patched: the server diffs
  // one envelope into the next of the same schema, and a reader that must hold
  // the result to that schema parses it, as the client's activity line does.
  return root as T;
}

type Json = unknown;
function applyOne(root: Json, op: PatchOp): Json {
  const path = op.p;
  if ("a" in op) {
    return update(root, path, (array) => {
      if (!Array.isArray(array))
        throw new PatchError("an append's path names an array");
      return [...array, ...op.a];
    });
  }
  const last = path.at(-1);
  if (last === undefined)
    throw new PatchError("the root is never replaced or deleted");
  return update(root, path.slice(0, -1), (parent) => {
    if ("v" in op) {
      if (Array.isArray(parent) && typeof last === "number") {
        if (last >= parent.length)
          throw new PatchError("a set replaces an existing element");
        const next = [...parent];
        next[last] = op.v;
        return next;
      }
      if (isObject(parent) && typeof last === "string")
        return { ...parent, [last]: op.v };
      throw new PatchError("a set's path does not match its parent");
    }
    if (isObject(parent) && typeof last === "string") {
      if (!Object.hasOwn(parent, last))
        throw new PatchError("a deletion names an existing member");
      const rest = { ...parent };
      delete rest[last];
      return rest;
    }
    throw new PatchError("a deletion names an object member");
  });
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function isObject(value: Json): value is Record<string, Json> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

/** Replace the value at `path` with `change(it)`, copying only the spine. */
function update(
  value: Json,
  path: readonly (string | number)[],
  change: (value: Json) => Json,
): Json {
  const [step, ...rest] = path;
  if (step === undefined) return change(value);
  if (Array.isArray(value) && typeof step === "number") {
    if (step >= value.length)
      throw new PatchError("an index on the path does not exist");
    const next = [...value];
    next[step] = update(value[step], rest, change);
    return next;
  }
  if (isObject(value) && typeof step === "string") {
    if (!Object.hasOwn(value, step))
      throw new PatchError("a parent on the path does not exist");
    return { ...value, [step]: update(value[step], rest, change) };
  }
  throw new PatchError("a path step does not match its parent");
}

export type Timing = z.infer<typeof timingSchema>;
export type FailureClass = z.infer<typeof failureClassSchema>;
export type Failure = z.infer<typeof failureSchema>;
export type NodeState = z.infer<typeof nodeStateSchema>;
export type NodeStatus = z.infer<typeof nodeStatusSchema>;
/**
 * The two role vocabularies a dispatch is served with: the transport's, closed, so a
 * consumer can key a table on it and have a party added here fail to compile there;
 * and the agent's, open, which is a member name the run itself chose and no table
 * here can be keyed on.
 */
export type AgentRole = z.infer<typeof agentRoleSchema>;
export type TransportRole = z.infer<typeof transportRoleSchema>;
export type UsageParty = z.infer<typeof usagePartySchema>;
export type Usage = z.infer<typeof usageSchema>;
export type SessionLink = z.infer<typeof sessionLinkSchema>;
export type NodeTelemetry = z.infer<typeof nodeTelemetrySchema>;
export type RunTelemetry = z.infer<typeof runTelemetrySchema>;
export type RunLaunch = z.infer<typeof runLaunchSchema>;
export type RunSummary = z.infer<typeof runSummarySchema>;
export type RunList = z.infer<typeof runListSchema>;
export type PlanTask = z.infer<typeof planTaskSchema>;
export type GraphResultItem = z.infer<typeof graphResultItemSchema>;
export type GraphPayload = z.infer<typeof graphPayloadSchema>;
export type GraphState = z.infer<typeof graphStateSchema>;
/** One decision point holding a subtree of dependents back. */
export type Decision = z.infer<typeof decisionSchema>;
/** Whether the run has a turn it can address for one in-flight node. */
export type NodeControl = z.infer<typeof nodeControlSchema>;
/** The moment a planner redirected a node's running turn. */
export type Redirection = z.infer<typeof redirectionSchema>;
/** The release that carried one node's landed work. */
export type NodeRelease = z.infer<typeof nodeReleaseSchema>;
export type AwaitedRelease = z.infer<typeof awaitedReleaseSchema>;
/** One thing a node is being held on until a release is out. */
export type ReleaseAwaited = z.infer<typeof releaseAwaitedSchema>;
/** What one release record said about itself. */
export type TimelineRelease = z.infer<typeof timelineReleaseSchema>;
/** What one surface record said about the surface it raised or consumed. */
export type TimelineSurface = z.infer<typeof timelineSurfaceSchema>;
export type TimelineSurfaceState = z.infer<typeof timelineSurfaceStateSchema>;
export type DagConversation = z.infer<typeof dagConversationSchema>;
export type NodeConversations = z.infer<typeof nodeConversationsSchema>;
export type RunConversations = z.infer<typeof runConversationsSchema>;
export type RunDetail = z.infer<typeof runDetailSchema>;
export type NodeDetail = z.infer<typeof nodeDetailSchema>;
export type ArtifactContent = z.infer<typeof artifactContentSchema>;
export type TimelineReferenceKind = z.infer<typeof timelineReferenceKindSchema>;
export type TimelineSpanKind = z.infer<typeof timelineSpanKindSchema>;
export type SupervisoryPhase = z.infer<typeof supervisoryPhaseSchema>;
export type TimelineReference = z.infer<typeof timelineReferenceSchema>;
export type TimelineEvent = z.infer<typeof timelineEventSchema>;
export type TimelineInterval = z.infer<typeof timelineIntervalSchema>;
export type TimelineHoldReason = z.infer<typeof timelineHoldReasonSchema>;
export type TimelineSpan = z.infer<typeof timelineSpanSchema>;
export type RunTimeline = z.infer<typeof runTimelineSchema>;
export type ApiError = z.infer<typeof apiErrorSchema>;
export type LaunchProvenance = z.infer<typeof launchProvenanceSchema>;
export type SseEventName = z.infer<typeof sseEventNameSchema>;
/**
 * A built-in filter profile. Deliberately not the type of the `filter` query — a
 * run's launch config may define names this client has never heard of, and those
 * are passed through as the strings they are.
 */
export type ProjectGroup = z.infer<typeof projectGroupSchema>;
export type ProjectList = z.infer<typeof projectListSchema>;
export type ProjectDetail = z.infer<typeof projectDetailSchema>;
export type Stopped = z.infer<typeof stoppedSchema>;
export type ShutdownScope = z.infer<typeof shutdownScopeSchema>;
export type HostShutdownScope = z.infer<typeof hostShutdownScopeSchema>;
export type ShutdownReport = z.infer<typeof shutdownReportSchema>;
export type Unwatched = z.infer<typeof unwatchedSchema>;
export type RenderedRoot = z.infer<typeof renderedRootSchema>;
export type RenderedRun = z.infer<typeof renderedRunSchema>;
export type RunStatus = z.infer<typeof runStatusSchema>;
export type RunTranscript = z.infer<typeof runTranscriptSchema>;
export type RunTelemetryDocument = z.infer<typeof runTelemetryDocumentSchema>;
export type AgentRun = z.infer<typeof agentRunSchema>;
export type AgentSession = z.infer<typeof agentSessionSchema>;
export type RunAgents = z.infer<typeof runAgentsSchema>;
export type ProjectAgents = z.infer<typeof projectAgentsSchema>;
export type FilterProfile =
  (typeof API_V2_FILTER_PROFILES)[keyof typeof API_V2_FILTER_PROFILES];

export const parseRunList = (value: unknown): RunList =>
  runListSchema.parse(value);
export const parseRunDetail = (value: unknown): RunDetail =>
  runDetailSchema.parse(value);
export const parseRunTimeline = (value: unknown): RunTimeline =>
  runTimelineSchema.parse(value);
// llmlint: ignore[code_lands_in_the_domain_that_owns_it] this repository keeps every read-API record's parser in `@onepipeline-ui/dag-model` — the runs, host, agents and subscription records are exported from this same barrel — and `docs/dag-ui.md` holds the app to declaring no schema or API path of its own; the plan names this package as one this change touches.
export * from "./budgets.js";
export * from "./human-items.js";
export * from "./llmlint.js";
export * from "./ruling.js";
