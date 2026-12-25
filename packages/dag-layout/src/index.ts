import dagre from "@dagrejs/dagre";

/** Stable input understood by every DAG renderer. */
export interface DagLayoutInput {
  readonly nodes: readonly DagNode[];
  readonly edges: readonly DagEdge[];
}

export interface DagNode {
  readonly id: string;
  readonly label: string;
  /**
   * The card's kind word, passed through to the laid-out node unread: layout
   * sizes and places a card the same whatever kind it is, so the vocabulary is the
   * caller's (`@onepipeline-ui/dag-model`'s) and not restated here.
   */
  readonly kind: string;
  readonly state: DagNodeState;
  /**
   * Lines of text the card carries beneath its status word, each of which it grows
   * by, so they are drawn inside its border rather than hanging below it. Absent is
   * none: a card of the standard height.
   */
  readonly lines?: number;
  /**
   * Whether the card carries a line about its node's budgets, which holds a button
   * for its explanation and so stands taller than a line of text.
   */
  readonly budgets?: boolean;
}

/**
 * Every node status the read API serves, and the only vocabulary a renderer switches
 * on. `@onepipeline-ui/dag-model`'s `nodeStatusSchema` owns it; this restates it
 * because a geometry package takes no dependency on the model. The two are held
 * together by `apps/dag-ui/src/test/node-state-contract.test.ts`, in the one project
 * that depends on both, so a status added there reaches every renderer rather than
 * arriving as a missing style token on whichever node is in it.
 */
export const DAG_NODE_STATES = [
  "pending",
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
  "complete-but-draft",
  "complete-but-held",
  "unknown",
] as const;
export type DagNodeState = (typeof DAG_NODE_STATES)[number];

export interface DagEdge {
  readonly id: string;
  readonly source: string;
  readonly target: string;
  readonly kind?: string;
}

/** Renderer-neutral result; coordinates are integer CSS/SVG pixels. */
export interface DagLayout {
  readonly width: number;
  readonly height: number;
  readonly nodes: readonly PositionedNode[];
  readonly edges: readonly RoutedEdge[];
}

export interface PositionedNode extends DagNode {
  readonly x: number;
  readonly y: number;
  readonly width: number;
  readonly height: number;
  readonly style: StatusStyleToken;
}

/** Semantic styling shared by renderers without prescribing colors or CSS. */
export type StatusStyleToken =
  | "neutral"
  | "active"
  | "blocked"
  | "success"
  | "danger"
  | "muted";

export interface Point {
  readonly x: number;
  readonly y: number;
}

export interface RoutedEdge extends DagEdge {
  readonly points: readonly Point[];
}

const NODE_WIDTH = 200;
const NODE_HEIGHT = 72;
const COLUMN_GAP = 80;
const ROW_GAP = 32;
/**
 * What one extra line of text beneath a card's status word adds to its height: the
 * line's own 12 px and the 3 px that keep it close under the word above, so a card
 * with lines keeps the padding of a card without.
 */
const LINE_HEIGHT = 15;
/** What a card's budget line adds: the line's own 20 px and 2 px above it. */
const BUDGET_LINE_HEIGHT = 22;
const heightOf = (node: DagNode): number =>
  NODE_HEIGHT +
  Math.max(0, Math.floor(node.lines ?? 0)) * LINE_HEIGHT +
  (node.budgets === true ? BUDGET_LINE_HEIGHT : 0);
const NODE_STATES: ReadonlySet<string> = new Set(DAG_NODE_STATES);
/**
 * What each status means to a renderer, in semantic tokens rather than colours.
 *
 * `blocked` covers every status a dependency decided rather than the node's own run —
 * a human action it holds for, a dependency holding it, a prerequisite whose failure
 * made it unreachable. The first two will move and the third never will, but in each
 * case what an operator has to look at is another node, so one token reads them all.
 * `danger` is reserved for work that ran and did not come back with its job done, so
 * a graph full of the consequences of one failure still reads as one failure.
 * `neutral` is only for work with nothing to report yet, and for a status this
 * vocabulary does not recognize.
 */
const STATUS_STYLE: Readonly<Record<DagNodeState, StatusStyleToken>> = {
  pending: "neutral",
  ready: "neutral",
  running: "active",
  waiting: "blocked",
  blocked: "blocked",
  skipped: "blocked",
  done: "success",
  "not-completed": "danger",
  failed: "danger",
  parked: "muted",
  cancelled: "muted",
  // Finished, and held on a release another repository has to publish: what an
  // operator looks at is that release, so it reads with the dependency-decided.
  "complete-but-draft": "blocked",
  "complete-but-held": "blocked",
  unknown: "neutral",
};
const compareOrdinal = (left: string, right: string): number =>
  left < right ? -1 : left > right ? 1 : 0;

/** Lay out an acyclic graph in stable left-to-right dependency ranks. */
export function layoutDag(input: DagLayoutInput): DagLayout {
  const nodes = [...input.nodes].sort((left, right) =>
    compareOrdinal(left.id, right.id),
  );
  const edges = [...input.edges].sort((left, right) =>
    compareOrdinal(left.id, right.id),
  );
  const byId = new Map(nodes.map((node) => [node.id, node]));
  if (byId.size !== nodes.length) {
    throw new Error("DAG node IDs must be unique");
  }
  for (const node of nodes) {
    if (!NODE_STATES.has(node.state)) {
      throw new Error(
        `DAG node ${node.id} has unsupported state ${node.state}`,
      );
    }
  }

  const incoming = new Map(nodes.map((node) => [node.id, 0]));
  // `[]` alone would widen the map's value type to `never[]`, which the pushes
  // below could not add an id to; the annotation names the type the map holds
  // rather than overriding a type the checker inferred.
  const outgoing = new Map(nodes.map((node) => [node.id, [] as string[]]));
  const edgeIds = new Set<string>();
  for (const edge of edges) {
    if (edgeIds.has(edge.id)) {
      throw new Error("DAG edge IDs must be unique");
    }
    edgeIds.add(edge.id);
    if (!byId.has(edge.source) || !byId.has(edge.target)) {
      throw new Error(`DAG edge ${edge.id} has a missing endpoint`);
    }
    if (edge.source === edge.target) {
      throw new Error(`DAG edge ${edge.id} is a self-edge`);
    }
    incoming.set(edge.target, (incoming.get(edge.target) ?? 0) + 1);
    outgoing.get(edge.source)?.push(edge.target);
  }

  const ranks = new Map<string, number>();
  let ready = nodes
    .filter((node) => incoming.get(node.id) === 0)
    .map((node) => node.id);
  let visited = 0;
  while (ready.length > 0) {
    const current = ready;
    ready = [];
    for (const id of current) {
      visited += 1;
      const rank = ranks.get(id) ?? 0;
      for (const target of outgoing.get(id) ?? []) {
        ranks.set(target, Math.max(ranks.get(target) ?? 0, rank + 1));
        const remaining = (incoming.get(target) ?? 0) - 1;
        incoming.set(target, remaining);
        if (remaining === 0) ready.push(target);
      }
    }
    ready.sort();
  }
  if (visited !== nodes.length) {
    throw new Error("DAG contains a cycle");
  }

  const graph = new dagre.graphlib.Graph({ multigraph: true });
  graph.setGraph({
    rankdir: "LR",
    ranksep: COLUMN_GAP,
    nodesep: ROW_GAP,
    marginx: 0,
    marginy: 0,
  });
  graph.setDefaultEdgeLabel(() => ({}));
  for (const node of nodes) {
    graph.setNode(node.id, { width: NODE_WIDTH, height: heightOf(node) });
  }
  for (const edge of edges) {
    graph.setEdge(edge.source, edge.target, {}, edge.id);
  }
  dagre.layout(graph);

  const columnRows = new Map<number, string[]>();
  for (const node of nodes) {
    const rank = ranks.get(node.id) ?? 0;
    const column = columnRows.get(rank) ?? [];
    column.push(node.id);
    columnRows.set(rank, column);
  }
  for (const column of columnRows.values()) {
    column.sort((left, right) => {
      const leftY = graph.node(left)?.y ?? 0;
      const rightY = graph.node(right)?.y ?? 0;
      return leftY - rightY || compareOrdinal(left, right);
    });
  }
  // Each column stacks its cards at their own heights, so a taller card pushes
  // the ones below it down by what it grew; a column of standard cards sits on
  // the same rows it always did.
  const tops = new Map<string, number>();
  for (const column of columnRows.values()) {
    let top = 0;
    for (const id of column) {
      tops.set(id, top);
      const node = byId.get(id);
      top += (node === undefined ? NODE_HEIGHT : heightOf(node)) + ROW_GAP;
    }
  }
  const positioned = nodes.map((node): PositionedNode => {
    const rank = ranks.get(node.id) ?? 0;
    return {
      ...node,
      x: rank * (NODE_WIDTH + COLUMN_GAP),
      y: tops.get(node.id) ?? 0,
      width: NODE_WIDTH,
      height: heightOf(node),
      style: STATUS_STYLE[node.state],
    };
  });
  const positionedById = new Map(positioned.map((node) => [node.id, node]));
  const routed = edges.map((edge): RoutedEdge => {
    const source = positionedById.get(edge.source);
    const target = positionedById.get(edge.target);
    if (!source || !target) throw new Error("DAG layout lost an edge endpoint");
    const start = {
      x: source.x + source.width,
      y: source.y + source.height / 2,
    };
    const end = { x: target.x, y: target.y + target.height / 2 };
    const middleX = Math.round((start.x + end.x) / 2);
    return {
      ...edge,
      points: [
        start,
        { x: middleX, y: start.y },
        { x: middleX, y: end.y },
        end,
      ],
    };
  });
  const width =
    positioned.length === 0
      ? 0
      : Math.max(...positioned.map((node) => node.x + node.width));
  const height =
    positioned.length === 0
      ? 0
      : Math.max(...positioned.map((node) => node.y + node.height));
  return { width, height, nodes: positioned, edges: routed };
}
