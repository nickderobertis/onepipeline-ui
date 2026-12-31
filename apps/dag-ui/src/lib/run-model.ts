import { DAG_NODE_STATES } from "@onepipeline-ui/dag-layout";
import type {
  AwaitedRelease,
  Failure,
  GraphResultItem,
  LiveGraphState,
  LiveNodeTelemetry,
  LiveRunDetail,
  NodeControl,
  NodeDetail,
  NodeKind,
  NodeStatus,
  PlanTask,
  RunLaunch,
} from "@onepipeline-ui/dag-model";

/** How a launching harness is named wherever this app names one. */
export type LauncherName = "Claude" | "Codex" | "Unattributed";

export interface NodeView {
  readonly id: string;
  readonly label: string;
  /**
   * The plan's declared `human` or `command`, otherwise `change` for a node naming a
   * `repo` or `steps` — work that lands as a change request — and `agent` for the rest.
   */
  readonly kind: NodeKind | "change";
  /** The authoritative `GraphState.node_status`, rendered without client-side defaults. */
  readonly status: NodeStatus;
  /**
   * The plan's task for this node. Absent only on a node that is not on the run's
   * graph (`offGraph`): its records outlived the plan entry, and nothing else
   * holds a task for it.
   */
  readonly task?: PlanTask;
  /**
   * A node the run recorded work for that its graph no longer holds — one a live
   * edit replaced or removed. Opened by an address naming it, never drawn on the
   * graph.
   */
  readonly offGraph?: true;
  readonly telemetry?: LiveNodeTelemetry;
  readonly result?: GraphResultItem;
  readonly detail?: NodeDetail;
  /**
   * Whether the run has a turn it can reach for this node. Served for a node in
   * flight and absent for every other, because a node with no turn has none to
   * reach — which is not the same answer as "cannot".
   */
  readonly control?: NodeControl;
  /** How this node failed, when it did; served typed rather than parsed out of prose. */
  readonly failure?: Failure;
  /**
   * Everything holding this node up, in the order a reader should be told it: the
   * plan nodes gating it, then the human action refs its settled result named.
   * Empty for a node nothing is holding.
   */
  readonly blockers: readonly string[];
  /**
   * The plan nodes that name this one as a dependency, in plan order: what this
   * node's settling releases, which is what a reader deciding whether to act on a
   * waiting node needs to know.
   */
  readonly dependents: readonly string[];
}

/**
 * The run's graph state, or `undefined` for a run the server could not project one
 * for — a run whose plan this host cannot read at all.
 *
 * One object, not the last of a list. Execution is continuous, so a run has one
 * graph it is converging toward rather than a round per batch, and reading "the
 * latest" of anything is what this replaced.
 */
export function graphOf(detail: LiveRunDetail): LiveGraphState | undefined {
  return detail.graph ?? undefined;
}

/**
 * The graph overrides a graph holds: the run-wide list every future node
 * dispatch composes first, and each plan node's own. Absent on the wire is the
 * empty list, which is what the engine reads it as.
 */
export function currentOverrides(graph: LiveGraphState): {
  readonly run: readonly string[];
  readonly nodes: ReadonlyMap<string, readonly string[]>;
} {
  return {
    run: graph.run_node_sets ?? [],
    nodes: new Map(graph.plan.tasks.map((task) => [task.id, task.sets ?? []])),
  };
}

export function nodeViews(detail: LiveRunDetail): NodeView[] {
  const graph = graphOf(detail);
  if (!graph) return [];
  const telemetry = new Map(detail.run.nodes.map((node) => [node.node, node]));
  return graph.plan.tasks.flatMap((task) => {
    const declared = readString(task, "kind");
    const kind =
      isNodeKind(declared) && declared !== "agent"
        ? declared
        : hasChangeShape(task)
          ? "change"
          : "agent";
    // `node_results` holds only what a *terminal journal event* carried, so it is
    // empty for every node the scheduler settled without dispatching. A run whose
    // driver closed out also recorded a whole-graph result, and for those nodes it is
    // the only record there is — the one that carries what blocked them.
    const result =
      graph.node_results[task.id] ?? graph.result?.results?.[task.id];
    const status = graph.node_status[task.id];
    // The server excludes a run it cannot fold into authoritative node statuses.
    // Stay defensive if an older server violates that invariant: omit the unusable
    // task instead of inventing a state for it or taking down the remaining graph.
    if (status === undefined) return [];
    return [
      {
        id: task.id,
        label: readString(task, "name") ?? task.id,
        status,
        kind,
        task,
        telemetry: telemetry.get(task.id),
        result,
        detail: detail.node_details[task.id],
        control: graph.node_control[task.id],
        failure: telemetry.get(task.id)?.failure,
        blockers: [
          ...(graph.node_gated_by[task.id] ?? []),
          ...(result?.blocked_by ?? []),
        ],
        dependents: graph.plan.tasks
          .filter((other) => other.deps?.includes(task.id))
          .map((other) => other.id),
      },
    ];
  });
}

/**
 * Whether `value` is a node status. `DAG_NODE_STATES` is the contract's own list,
 * held equal to `nodeStatusSchema` by `node-state-contract.test.ts`; reading it
 * rather than the schema keeps the contract's schemas, and zod, out of the first
 * screen's chunk, whose evaluation the page waits on before it asks for anything.
 */
function isNodeStatus(value: unknown): value is NodeStatus {
  const known: readonly string[] = DAG_NODE_STATES;
  return typeof value === "string" && known.includes(value);
}

/**
 * The plan's node kinds: a copy of `nodeKindSchema`'s, held equal to it by
 * `node-state-contract.test.ts`, kept here for the reason {@link isNodeStatus}
 * reads `DAG_NODE_STATES` rather than its schema.
 */
export const NODE_KINDS: readonly NodeKind[] = ["agent", "human", "command"];

function isNodeKind(value: unknown): value is NodeKind {
  const known: readonly string[] = NODE_KINDS;
  return typeof value === "string" && known.includes(value);
}

/**
 * The node an address names: the graph's own view of it, or — for a node the
 * graph does not hold — a view of what the run recorded for it, so a link to a
 * node a live edit replaced opens that node's timeline rather than the graph.
 *
 * `undefined` while the graph itself is not known, so a first answer that has
 * not brought the plan yet does not call every node off the graph. Every field
 * of an off-graph view is one the server served for that node — its status
 * from the run's own per-node record, `unknown` where it recorded none — and
 * none is filled in: it has no task, no dependencies and nothing it unblocks.
 */
export function openedNode(
  detail: LiveRunDetail | undefined,
  nodes: readonly NodeView[],
  nodeId: string | undefined,
): NodeView | undefined {
  if (nodeId === undefined || detail === undefined) return undefined;
  const graph = graphOf(detail);
  if (graph === undefined) return undefined;
  const onGraph = nodes.find(({ id }) => id === nodeId);
  if (onGraph !== undefined) return onGraph;
  if (graph.plan.tasks.some((task) => task.id === nodeId)) return undefined;
  const telemetry = detail.run.nodes.find(({ node }) => node === nodeId);
  const status = telemetry?.status;
  const result = graph.node_results[nodeId] ?? graph.result?.results?.[nodeId];
  return {
    id: nodeId,
    label: nodeId,
    // Not a kind the plan declared: the header names the node off the graph
    // instead, and nothing else reads an off-graph node's kind.
    kind: "agent",
    offGraph: true,
    status: isNodeStatus(status) ? status : "unknown",
    telemetry,
    result,
    detail: detail.node_details[nodeId],
    failure: telemetry?.failure,
    blockers: [],
    dependents: [],
  };
}

export function nodeKindWord(node: NodeView): string {
  return node.offGraph === true ? "off-graph" : node.kind;
}

/**
 * The one word a run's state is shown in, wherever this app shows it.
 *
 * The driver's word (`run.state`, `liveness`) and the graph's statuses are one
 * concept to a reader, so they are folded here into one of eight words, by rules
 * applied in this order: `settled` is Complete; `ended-failed`, `ended-stopped` and
 * `ended-unfinished` are Failed, Stopped and Unfinished; `paused`, or an `ACTIVE`
 * run with a node waiting on a person, is Waiting on you; a driver `DRIVER DEAD` or
 * `UNDRIVEN` is Driver dead, because adopting the run is the remedy for both;
 * `PARKED` is Idle, still driven but quiet; and any other `ACTIVE` run is Running.
 */
export type RunStateWord =
  | "Complete"
  | "Failed"
  | "Stopped"
  | "Unfinished"
  | "Waiting on you"
  | "Driver dead"
  | "Idle"
  | "Running";

export type RunState = (
  | { readonly known: true; readonly word: RunStateWord }
  /**
   * A state a later engine adds that no rule above reads: shown as the server spelt
   * it rather than as a guess.
   */
  | { readonly known: false; readonly word: string }
) & {
  /**
   * Failed nodes on a run that has not ended, counted beside its word rather than
   * folded into it: a running run with failures still reads Running. Zero for an
   * ended run, whose word already says how it ended.
   */
  readonly failed: number;
};

/**
 * The run's one state, from the run detail's `run.state`, the status route's
 * `liveness` where it has been read, and the run's node statuses. `run.state` of a
 * run that has neither ended nor paused is the liveness word lowercased, so the
 * status route only sharpens a reading the detail already gives.
 */
export function runState({
  state,
  liveness,
  statuses,
}: {
  readonly state: string;
  readonly liveness?: string;
  readonly statuses: Readonly<Record<string, string>>;
}): RunState {
  const all = Object.values(statuses);
  return runStateOf({
    state,
    ...(liveness === undefined ? {} : { liveness }),
    failed: all.filter((status) => status === "failed").length,
    waiting: all.includes("waiting"),
  });
}

/**
 * {@link runState} over counts rather than every node's status: what a sidebar
 * row carries — its failed nodes and whether any waits on a person — so a row
 * and the run's page say the same word for the same run.
 */
export function runStateOf({
  state,
  liveness,
  failed,
  waiting,
}: {
  readonly state: string;
  readonly liveness?: string;
  readonly failed: number;
  readonly waiting: boolean;
}): RunState {
  const ended = ENDED_WORDS[state];
  if (ended !== undefined) return { word: ended, known: true, failed: 0 };
  const driver = liveness ?? state.toUpperCase().replaceAll("-", " ");
  const word: RunStateWord | undefined =
    state === "paused" || (driver === "ACTIVE" && waiting)
      ? "Waiting on you"
      : driver === "DRIVER DEAD" || driver === "UNDRIVEN"
        ? "Driver dead"
        : driver === "PARKED"
          ? "Idle"
          : driver === "ACTIVE"
            ? "Running"
            : undefined;
  // A word the linked engine does not write reaches no fixture a journey can
  // serve — the read API serves the engine's own vocabulary, and a run store holds
  // only what that engine wrote — so this fallback is proved by run-model.test.ts
  // alone, where a later engine's word is handed to it directly.
  return word === undefined
    ? { word: state, known: false, failed }
    : { word, known: true, failed };
}

const ENDED_WORDS: Readonly<Record<string, RunStateWord>> = {
  settled: "Complete",
  "ended-failed": "Failed",
  "ended-stopped": "Stopped",
  "ended-unfinished": "Unfinished",
};

const LIVE_WORDS: ReadonlySet<string> = new Set<RunStateWord>([
  "Running",
  "Waiting on you",
  "Idle",
]);

/** Whether a run is still being driven, so more of it can happen. */
export function runIsLive(state: RunState | undefined): boolean {
  return state !== undefined && LIVE_WORDS.has(state.word);
}

/** `3 of 5 done`: how many of the run's nodes are done, out of all of them. */
export function doneCount(
  nodes: readonly { readonly status: string }[],
): string {
  const done = nodes.filter((node) => node.status === "done").length;
  return `${done} of ${nodes.length} done`;
}

/** The harness that launched a run, named the one way this app names it. */
export function launcherName(launch?: RunLaunch): LauncherName {
  switch (launch?.launcher) {
    case "claude-code":
      return "Claude";
    case "codex":
      return "Codex";
    default:
      return "Unattributed";
  }
}

/**
 * How one run's launch is named on screen — as the tag on its row in the run list
 * and beside a run-level transcript alike, so the two never disagree about the same
 * run.
 *
 * It names the *session*, not the launch: one planner session launches many runs
 * and mints a fresh `launch_id` for each, so a row tagged by launch id told an
 * operator nothing about which planner it belonged to. The join is served on the
 * list row itself, so a row is tagged before a single run's detail — let alone its
 * transcripts — has been read.
 *
 * There are three honest answers, and none of them is "unknown session". A run
 * whose launching session is named reads as that session. A run that recorded a
 * launch but nothing that can name its session — every run launched before the
 * launcher was detected, once its short-lived provenance record has gone — reads as
 * the launch it does know. A run with no launch record at all is unattributed, which
 * is what an e2e fixture and a bare `run-plan` genuinely are.
 */
export function launchLabel(launch?: RunLaunch): string {
  const name = launcherName(launch);
  if (launch?.session_key !== undefined) {
    return `${name} session · ${shortId(launch.session_key)}`;
  }
  return launch === undefined
    ? "Unattributed"
    : `${name} launch · ${shortId(launch.launch_id)}`;
}

/**
 * The one-line reason a node is not making progress, or `undefined` when it is.
 *
 * Shared by the graph card and the node detail banner so the short line under a card
 * and the headline of the view it opens cannot say different things.
 */
export function nodeReason(node: NodeView): string | undefined {
  if (node.blockers.length > 0 && REASON_IS_A_BLOCKER.has(node.status)) {
    return `blocked by ${node.blockers.join(", ")}`;
  }
  if (!isOwnWorkLost(node.status)) return undefined;
  return recordedReason(node) ?? `${node.status}, with no reason recorded`;
}

/**
 * Statuses for a node that finished its work and waits on a release before it may
 * land: its change request held as a draft, or its branch held unlanded on its
 * origin. Neither is lost work nor a blocker: nothing has gone wrong, and what it
 * waits on is another repository's release, which `awaiting` names.
 */
const AWAITS_RELEASE: ReadonlySet<NodeStatus> = new Set<NodeStatus>([
  "complete-but-draft",
  "complete-but-held",
]);

/**
 * The releases a node holding finished work still awaits, in the order its
 * settlement listed them — read off the served `awaiting` and never out of the
 * detail sentence. Empty for every node not in one of those two statuses.
 */
export function awaitedReleases(node: NodeView): readonly AwaitedRelease[] {
  if (!AWAITS_RELEASE.has(node.status)) return [];
  return node.result?.awaiting ?? [];
}

/**
 * The one short line a held node's card carries: the first release it awaits, by
 * its target and the producer's last path segment, and `+N` for the rest —
 * `awaits crate of engine +1`. Short enough to show whole on a 200-pixel card; the
 * node view names every entry in full. `undefined` for a node awaiting nothing.
 */
export function awaitedLine(node: NodeView): string | undefined {
  const [first, ...rest] = awaitedReleases(node);
  if (first === undefined) return undefined;
  const producer = first.producer.split("/").filter(Boolean).at(-1);
  const more = rest.length > 0 ? ` +${rest.length}` : "";
  return `awaits ${first.target} of ${producer ?? first.producer}${more}`;
}

/**
 * What the run itself recorded about a lost outcome, or `undefined` when it recorded
 * nothing — the classified failure detail first, then the lifecycle's own prose, the
 * dispatch's error, and last the outcome word, which is a classification rather than
 * a sentence and so is the least it can say.
 *
 * One chain, read by the card's line and the node view's banner alike: two orders
 * would let a card and the view it opens explain the same failure differently.
 */
export function recordedReason(node: NodeView): string | undefined {
  // A command's outcome word says which of its two ways it failed — it exited
  // non-zero, or it outlived its deadline — which its detail sentence leaves to
  // the reader to infer, so it leads.
  const outcome = node.result?.outcome?.trim();
  if (node.kind === "command" && outcome) {
    return [outcome, (node.failure?.detail || node.result?.detail)?.trim()]
      .filter(Boolean)
      .join(": ");
  }
  const recorded =
    node.failure?.detail ||
    node.result?.detail ||
    node.result?.error ||
    node.telemetry?.outcome ||
    node.result?.outcome;
  return recorded?.trim() || undefined;
}

/**
 * Statuses whose reason is named in `blockers` rather than in the node's own record.
 *
 * They are three different conditions: `blocked` is held behind a dependency,
 * `skipped` is terminal because a prerequisite did not complete, and `waiting` is
 * journaled on the node itself. All this set decides is where the sentence comes
 * from — a waiting node's own result names the human action it waits for, exactly as
 * a blocked node's names what holds it, so one line reads all three.
 */
const REASON_IS_A_BLOCKER: ReadonlySet<NodeStatus> = new Set<NodeStatus>([
  "blocked",
  "skipped",
  "waiting",
]);
/** Statuses that mean this node's own work ran, or was cut short, without finishing. */
const OWN_WORK_LOST: ReadonlySet<NodeStatus> = new Set<NodeStatus>([
  "failed",
  "not-completed",
  "cancelled",
]);

/**
 * A run row's own nodes, counted by status: `2 done · 1 blocked`.
 *
 * `RunSummary.node_counts` is counted on the server over the same derivation the
 * graph renders, so this line and the cards it opens cannot describe different
 * graphs — which is the disagreement an operator saw between the two. Ordered by the
 * contract's own vocabulary so the words hold their places between polls; a count the
 * vocabulary does not know is still shown, after them, rather than dropped.
 */
export function nodeCountSummary(
  counts: Readonly<Record<string, number>>,
): string {
  const known: readonly string[] = DAG_NODE_STATES;
  const positive = (name: string) => (counts[name] ?? 0) > 0;
  return [
    ...known.filter(positive),
    ...Object.keys(counts)
      .filter((name) => !known.includes(name))
      .sort()
      .filter(positive),
  ]
    .map((name) => `${counts[name]} ${name}`)
    .join(" · ");
}

/** Whether a node's own work ran, or was cut short, without finishing. */
export function isOwnWorkLost(status: NodeStatus): boolean {
  return OWN_WORK_LOST.has(status);
}

/** Whether a node's status is one an operator has to act on, banner and all. */
export function isUnhealthy(status: NodeStatus): boolean {
  return isOwnWorkLost(status) || status === "blocked" || status === "skipped";
}

export function readString(
  value: Record<string, unknown>,
  key: string,
): string | undefined {
  const result = value[key];
  return typeof result === "string" && result.length > 0 ? result : undefined;
}

function hasChangeShape(task: PlanTask): boolean {
  return "repo" in task || "steps" in task;
}

function shortId(value: string): string {
  return value.length > 12 ? `${value.slice(0, 8)}…` : value;
}

/**
 * The lines a card carries beneath its status word, as `layoutDag` reads them:
 * absent for none, so a card with nothing to add keeps the standard height.
 */
export function cardLines(...lines: readonly (string | undefined)[]): {
  readonly lines?: number;
} {
  const count = lines.filter((line) => line !== undefined).length;
  return count === 0 ? {} : { lines: count };
}
