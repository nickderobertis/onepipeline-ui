// llmlint: ignore-file[changed_behavior_has_e2e] apps/dag-ui-e2e/read-latency drives this chunk
// against the real release server: the marks read this DOM, and each is held to the answer
// it was drawn from and that answer to the complete document.
/**
 * A run's first useful screen, drawn from the first answer alone and replaced by the
 * real app when that chunk arrives.
 *
 * It holds the real app's landmarks, classes and accessible names, so the swap moves
 * nothing a reader is looking at, and it reads the answer through the app's own view
 * models. Nothing here pulls the design system or the flow canvas in, and it parses no
 * schema: this path counts against a run's first second. `check.ts` holds every field
 * it reads to its type before it is drawn, and the app parses the answer whole when it
 * takes it over.
 */
import { layoutDag } from "@onepipeline-ui/dag-layout";
import type { LiveRunDetail, RunTimeline } from "@onepipeline-ui/dag-model";
import {
  eventCategoryLabel,
  eventTypesNamed,
  isRowKind,
  rowKindWord,
} from "@onepipeline-ui/timeline-categories";
import {
  Fragment,
  type ReactNode,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import {
  cardTitle,
  type DispatchCard,
  dispatchList,
  groupTitle,
  type ListRow,
  newestTail,
  openByDefault,
  rowsHeld,
  shownEntries,
  type Tail,
} from "../features/timeline/dispatch-list";
import { graphTimeline } from "../features/timeline/graph-timeline";
import {
  cycleLabel,
  joinedEventList,
  nodeTimelineV2,
  readingRows,
  type TimelineRow,
  type TranscriptEntry,
  transcriptEntries,
  transcriptRuns,
} from "../features/timeline/timeline-model";
import {
  HISTORY_LOADING_TEXT,
  LOADING_TEXT,
  STILL_LOADING_TEXT,
} from "../lib/loading";
import {
  awaitedLine,
  cardLines,
  doneCount,
  isUnhealthy,
  type NodeView,
  nodeKindWord,
  nodeReason,
  nodeViews,
  openedNode,
  runState,
} from "../lib/run-model";
import { Timestamp } from "../lib/Timestamp";
import { formatDuration, formatDurationSeconds } from "../lib/time";
import type { FirstAddress } from "./address";

/** The part of a subscription's first answer this screen reads. */
export interface FirstAnswer {
  readonly subscription: string;
  readonly initial: {
    readonly snapshot: {
      readonly visible: {
        readonly detail: LiveRunDetail;
        readonly timeline?: RunTimeline;
      };
    };
  };
}

/**
 * Room the app takes on arrival, drawn as a static box of the size and place the app
 * draws it at, so nothing this screen draws moves when the app replaces it. Out of the
 * accessibility tree and out of reach of the pointer and keyboard: it is not a control
 * until the app's own is there.
 */
function Reserved({
  className,
  children,
}: {
  readonly className?: string;
  readonly children?: ReactNode;
}) {
  return (
    <div aria-hidden="true" className={className} inert>
      {children}
    </div>
  );
}

/** Where the app draws an icon beside a label, at that icon's size. */
function IconRoom({ size }: { readonly size: number }) {
  return (
    <span
      aria-hidden="true"
      style={{
        display: "inline-block",
        flexShrink: 0,
        width: size,
        height: size,
      }}
    />
  );
}

/** The app's line-variant tab row: labels where the app's tabs are, nothing to press. */
const TAB_ROW =
  "inline-flex h-9 w-fit items-center justify-center gap-1 rounded-none p-[3px] text-sm font-medium text-muted-foreground";
const TAB =
  "relative inline-flex h-[calc(100%-1px)] flex-1 items-center justify-center gap-1.5 rounded-md border border-transparent px-2 py-1 whitespace-nowrap";

/** The legend and controls row above a timeline plot, at its height. */
function TimelineHead() {
  return <Reserved className="mb-3 h-8" />;
}

/**
 * Carry a person's click over to the app arriving behind this screen: the address
 * says what they asked for, and the app reads it when it mounts or on this event.
 */
function ask(change: (params: URLSearchParams) => void): void {
  const params = new URLSearchParams(window.location.search);
  change(params);
  window.history.pushState(null, "", `${window.location.pathname}?${params}`);
  window.dispatchEvent(new PopStateEvent("popstate"));
}

function openNode(id: string): void {
  ask((params) => {
    params.set("node", id);
    params.set("view", "graph");
    params.delete("event");
  });
}

/**
 * The first screen's graph: its layout through the real `layoutDag`, each card's
 * reason and awaits line, and the transform the canvas's own `fitView` arrives at, so
 * the real canvas replaces these cards where they stand.
 */
function useFirstGraph(nodes: readonly NodeView[]) {
  const reasons = new Map(
    nodes.map((node) => [
      node.id,
      isUnhealthy(node.status) ? nodeReason(node) : undefined,
    ]),
  );
  const awaits = new Map(nodes.map((node) => [node.id, awaitedLine(node)]));
  const drawn = new Set(nodes.map((node) => node.id));
  const layout = layoutDag({
    nodes: nodes.map((node) => ({
      id: node.id,
      label: node.label,
      kind: node.kind,
      state: node.status,
      ...cardLines(reasons.get(node.id), awaits.get(node.id)),
    })),
    edges: nodes.flatMap((node) =>
      (node.task?.deps ?? [])
        .filter((dep) => drawn.has(dep))
        .map((dep) => ({
          id: `${dep}->${node.id}`,
          source: dep,
          target: node.id,
        })),
    ),
  });
  const width = Math.max(...layout.nodes.map((node) => node.x + node.width), 0);
  const height = Math.max(
    ...layout.nodes.map((node) => node.y + node.height),
    0,
  );
  const wrap = useRef<HTMLDivElement>(null);
  const [fit, setFit] = useState({ zoom: 1, x: 0, y: 0 });
  useLayoutEffect(() => {
    const box = wrap.current;
    if (box === null || width === 0 || height === 0) return;
    const padding = 1.2;
    const zoom = Math.min(
      Math.max(
        Math.min(
          box.clientWidth / (width * padding),
          box.clientHeight / (height * padding),
        ),
        0.05,
      ),
      2,
    );
    setFit({
      zoom,
      x: box.clientWidth / 2 - (width / 2) * zoom,
      y: box.clientHeight / 2 - (height / 2) * zoom,
    });
  }, [width, height]);
  return { layout, reasons, awaits, width, height, wrap, fit };
}

function Graph({ nodes }: { readonly nodes: readonly NodeView[] }) {
  const { layout, reasons, awaits, width, height, wrap, fit } =
    useFirstGraph(nodes);
  return (
    <div
      className="graph-wrap first-graph"
      data-testid="first-screen-graph"
      ref={wrap}
    >
      {/* biome-ignore lint/a11y/useSemanticElements: a canvas of positioned cards, named as the real canvas is; `fieldset` is for controls. */}
      <div
        aria-label="DAG execution graph"
        role="group"
        style={{
          position: "absolute",
          inset: 0,
          transformOrigin: "0 0",
          transform: `translate(${fit.x}px, ${fit.y}px) scale(${fit.zoom})`,
        }}
      >
        <svg
          aria-hidden="true"
          height={height}
          style={{ position: "absolute", left: 0, top: 0 }}
          width={width}
        >
          {layout.edges.map((edge) => (
            <polyline
              fill="none"
              key={edge.id}
              points={edge.points.map((at) => `${at.x},${at.y}`).join(" ")}
              stroke="currentColor"
              strokeOpacity={0.35}
            />
          ))}
        </svg>
        {layout.nodes.map((node) => {
          const reason = reasons.get(node.id);
          const awaited = awaits.get(node.id);
          return (
            // The canvas's node wrapper: the layout's place and size, which the card fills.
            <div
              key={node.id}
              style={{
                position: "absolute",
                left: node.x,
                top: node.y,
                width: node.width,
                height: node.height,
              }}
            >
              {/* biome-ignore lint/a11y/useKeyWithClickEvents: the card mirrors the canvas's, which takes the pointer alone; the list beside it is the keyboard path, as on the real one. */}
              <article
                aria-label={`${node.label}: ${node.state}`}
                className={`dag-node state-${node.state} token-${node.style}`}
                onClick={() => openNode(node.id)}
              >
                <div className="node-heading">
                  <span className="node-kind inline-flex w-fit shrink-0 items-center justify-center gap-1 overflow-hidden rounded-full border border-border px-1.5 py-0 text-[9px] font-medium tracking-[.1em] whitespace-nowrap text-foreground uppercase">
                    <IconRoom size={10} />
                    {node.kind}
                  </span>
                  <IconRoom size={17} />
                </div>
                <strong>{node.label}</strong>
                <span className="node-status">{node.state}</span>
                {reason !== undefined && (
                  <span className="node-reason" title={reason}>
                    {reason}
                  </span>
                )}
                {awaited !== undefined && (
                  <span className="node-awaits" title={awaited}>
                    {awaited}
                  </span>
                )}
              </article>
            </div>
          );
        })}
      </div>
      <ol aria-label="DAG nodes" className="accessible-node-list">
        {nodes.map((node) => (
          <li key={node.id}>
            <button onClick={() => openNode(node.id)} type="button">
              {node.label}: {node.status}
              {reasons.get(node.id) === undefined
                ? ""
                : ` — ${reasons.get(node.id)}`}
              {awaits.get(node.id) === undefined
                ? ""
                : ` — ${awaits.get(node.id)}`}
            </button>
          </li>
        ))}
      </ol>
    </div>
  );
}

/** A plotted line over its whole axis, every span at its true place. */
function Plot({
  items,
  range,
  label,
  unheld = [],
}: {
  readonly items: readonly {
    readonly id: string;
    readonly start: number;
    readonly end: number;
  }[];
  readonly range: readonly [number, number];
  readonly label: string;
  readonly unheld?: readonly (readonly [number, number])[];
}) {
  const span = Math.max(range[1] - range[0], 1);
  const percent = (time: number) => ((time - range[0]) / span) * 100;
  // The app's plot, collapsed: its frame, one lane the bars sit in, and the axis row.
  return (
    <div
      aria-label={`Timeline plot ${label}`}
      className="first-plot relative overflow-hidden rounded-lg border bg-muted/40 pb-3 pt-7"
      role="img"
    >
      <div className="relative grid gap-2">
        <div
          className="relative h-6 border-b border-border/60"
          data-first-plot-range={`${range[0]},${range[1]}`}
        >
          {items.map((item) => (
            <span
              className="first-plot-bar"
              data-end={item.end}
              data-span-id={item.id}
              data-start={item.start}
              key={item.id}
              style={{
                left: `${percent(item.start)}%`,
                width: `max(${percent(item.end) - percent(item.start)}%, 0.05%)`,
              }}
            />
          ))}
          {unheld.map(([from, to]) => (
            <span
              className="history-hatch"
              data-from={from}
              data-to={to}
              key={`${from}-${to}`}
              style={{
                left: `${percent(from)}%`,
                width: `${percent(to) - percent(from)}%`,
              }}
            >
              <span className="history-hatch-label">{STILL_LOADING_TEXT}</span>
            </span>
          ))}
        </div>
      </div>
      {/* The axis row, as tall as the app's: two lines of tick label. */}
      <Reserved className="relative mt-2 h-6" />
    </div>
  );
}

function Metric({
  label,
  value,
}: {
  readonly label: string;
  readonly value: string;
}) {
  return (
    // biome-ignore lint/a11y/useSemanticElements: the real tile's grouping, named by its label.
    <div
      aria-label={label}
      className="metric flex flex-row items-center gap-3 rounded-xl border bg-card p-4 text-card-foreground"
      role="group"
    >
      <IconRoom size={24} />
      <div>
        <p>{label}</p>
        <strong>{value}</strong>
      </div>
    </div>
  );
}

/**
 * The run's one state as the app's badge draws it, an icon's room where the app
 * draws its icon, read off the first answer alone.
 */
function FirstRunState({ detail }: { readonly detail: LiveRunDetail }) {
  const state = runState({
    state: detail.run.state,
    statuses: detail.graph?.node_status ?? {},
  });
  return (
    <span className="run-state-group" data-large="true">
      {/* biome-ignore lint/a11y/useSemanticElements: the app's badge's grouping, named as it is; `fieldset` is for controls. */}
      <span
        aria-label="Run state"
        className="run-state"
        role="group"
        data-run-state={
          state.known
            ? state.word.toLowerCase().replaceAll(/[^a-z]+/gu, "-")
            : "unknown"
        }
      >
        <IconRoom size={16} />
        {state.word}
      </span>
      {state.failed > 0 && (
        <span className="run-failures">
          <IconRoom size={16} />
          {state.failed} failed
        </span>
      )}
    </span>
  );
}

function Overall({
  detail,
  timeline,
  nodes,
}: {
  readonly detail: LiveRunDetail;
  readonly timeline?: RunTimeline;
  readonly nodes: readonly NodeView[];
}) {
  const graph = graphTimeline(timeline, nodes);
  const turns = detail.run.turns;
  return (
    <div className="overall-view">
      <div className="p-[34px] max-sm:p-3">
        <section aria-label="Whole DAG" className="overall-hero">
          <p className="eyebrow">Whole DAG</p>
          <h2>{detail.run.run_id}</h2>
          {detail.graph?.plan.goal?.text && (
            <p className="run-goal">{detail.graph.plan.goal.text}</p>
          )}
          <p className="overall-state">
            <FirstRunState detail={detail} />
            <span>
              {detail.run.last_event
                ? `last event ${detail.run.last_event}`
                : "no events recorded yet"}
            </span>
          </p>
        </section>
        <section aria-label="Run metrics" className="metric-grid">
          <Metric label="Nodes" value={doneCount(nodes)} />
          <Metric
            label="Wall time"
            value={
              detail.run.timing.wall_seconds === null
                ? "not measured"
                : formatDurationSeconds(detail.run.timing.wall_seconds)
            }
          />
          <Metric
            label="Turns"
            value={typeof turns === "number" ? String(turns) : LOADING_TEXT}
          />
          {/* The run details card, its values the status read and the rest bring. */}
          <Reserved className="metric run-details flex flex-col gap-2 rounded-xl border bg-card p-4 text-card-foreground">
            <p>Run details</p>
            <dl>
              {["Launching session", "Unread surfaces", "Last progress"].map(
                (term) => (
                  <div key={term}>
                    <dt>{term}</dt>
                    <dd>{LOADING_TEXT}</dd>
                  </div>
                ),
              )}
            </dl>
          </Reserved>
        </section>
        <div className="flex flex-col gap-0 rounded-xl border bg-card py-[15px] text-card-foreground shadow-sm">
          <div className="px-[15px]">
            <div className="section-heading">
              <IconRoom size={16} />
              <h3>Graph timeline</h3>
            </div>
            <div className="graph-timeline">
              <section className="timeline rounded-xl border bg-card p-4">
                <TimelineHead />
                <Plot
                  items={graph.line.items.map((item) => ({
                    id: item.id,
                    start: item.start,
                    end: item.end ?? graph.range[1],
                  }))}
                  label="Graph timeline"
                  range={graph.range}
                />
              </section>
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}

/**
 * A node timeline's first screen: its projection, the transcript's rows, the plot's
 * axis, and the stretch before each span's held rows, which is not yet loaded.
 */
function useFirstNodeTimeline(
  timeline: RunTimeline | undefined,
  nodeId: string,
  live: boolean,
) {
  const projection = nodeTimelineV2(timeline, nodeId);
  // The event list as the app reads it under the address's filter, so the swap
  // draws the same rows in the same blocks.
  const hidden = new Set(
    eventTypesNamed(
      new URLSearchParams(window.location.search).getAll("hide-event"),
    ),
  );
  // Each dispatch a card of its turns, as the app draws it before any judge's
  // conversation is read; every other stretch in the blocks the app draws.
  const list = dispatchList(projection.tree, new Map(), hidden);
  const segments = list.segments.map((segment) =>
    segment.kind === "rows"
      ? {
          ...segment,
          entries: transcriptEntries(
            joinedEventList(segment.rows, hidden),
            new Set(),
          ),
        }
      : segment,
  );
  const opened = openByDefault(list, live);
  const tail = live ? newestTail(list) : undefined;
  const rows = segments.flatMap((segment) =>
    segment.kind === "rows" ? readingRows(segment.entries) : [],
  );
  const starts = projection.items.map((item) => item.start);
  const ends = projection.items.map((item) => item.end ?? item.start);
  const range: readonly [number, number] =
    starts.length === 0
      ? [0, 1]
      : [Math.min(...starts), Math.max(...ends, ...starts) + 1];
  // Where the window starts in each span with rows before it: that stretch is not held.
  const unheld = (timeline?.spans ?? []).flatMap(
    (span): (readonly [number, number])[] => {
      const earliest = span.events[0];
      if (
        span.events_total === undefined ||
        span.events_total <= span.events.length ||
        earliest === undefined
      )
        return [];
      return [[Date.parse(span.started_at), Date.parse(earliest.at)]];
    },
  );
  return { projection, rows, segments, opened, tail, range, unheld };
}

function NodeTimeline({
  timeline,
  node,
}: {
  readonly timeline?: RunTimeline;
  readonly node: NodeView;
}) {
  const live = node.status === "running";
  const { projection, segments, opened, tail, range, unheld } =
    useFirstNodeTimeline(timeline, node.id, live);
  const toLoad = (timeline?.spans ?? []).some(
    (span) =>
      span.events_total !== undefined && span.events_total > span.events.length,
  );
  return (
    <section aria-label={`Timeline for ${node.label}`} className="node-view">
      <div className="node-tabs">
        <section aria-label="Node header" className="node-view-head">
          <nav>
            <ol className="breadcrumb">
              <li>
                <Reserved className="inline-flex h-8 items-center justify-center gap-1.5 rounded-md px-2.5 text-[12px] font-medium whitespace-nowrap">
                  <IconRoom size={16} />
                  Graph
                </Reserved>
              </li>
              <li>
                <span className="breadcrumb-node">{node.label}</span>
              </li>
            </ol>
          </nav>
          <div className="node-view-facts">
            <span className="node-view-state inline-flex w-fit shrink-0 items-center justify-center gap-1.5 overflow-hidden rounded-full border px-2 py-0.5 text-xs font-medium tracking-[.03em] whitespace-nowrap uppercase">
              <span
                aria-hidden="true"
                className="size-1.5 rounded-full bg-current"
              />
              {node.status}
            </span>
            <span className="node-view-meta">
              {nodeKindWord(node)} node · turns {LOADING_TEXT}
            </span>
          </div>
          <Reserved className={`${TAB_ROW} node-tab-row`}>
            {[
              "Timeline",
              "Task",
              "Acceptance criteria",
              "Dependencies",
              "Remote",
            ].map((tab) => (
              <span className={TAB} key={tab}>
                {tab}
              </span>
            ))}
          </Reserved>
        </section>
        <div className="node-timeline-panel flex-1">
          <div className="node-execution" data-expanded="false">
            <section
              aria-label="Node timeline"
              className="node-timeline-sticky"
              data-testid="node-timeline"
            >
              <section className="timeline rounded-xl border bg-card p-4">
                <TimelineHead />
                <Plot
                  items={projection.items.map((item) => ({
                    id: item.id,
                    start: item.start,
                    end: item.end ?? item.start,
                  }))}
                  label="Node timeline plot"
                  range={range}
                  unheld={unheld}
                />
              </section>
            </section>
            <section
              aria-label="Node transcript"
              className="node-transcript"
              // At its end from its first frame, where the app lands a live node.
              ref={live ? landAtEnd : undefined}
            >
              {toLoad && (
                <button className="load-earlier" disabled type="button">
                  Load earlier rows
                </button>
              )}
              <Reserved className="event-list-head">
                <h3>Events</h3>
                <details className="kind-filter event-type-filter">
                  <summary>
                    <span>Event types</span>
                    <IconRoom size={14} />
                  </summary>
                </details>
              </Reserved>
              {segments.map((segment) =>
                segment.kind === "card" ? (
                  segment.card.groups.length === 0 ? null : (
                    <FirstCard
                      card={segment.card}
                      key={segment.card.id}
                      opened={opened}
                      tail={tail}
                    />
                  )
                ) : (
                  <Fragment key={segment.id}>
                    {transcriptRuns(segment.entries).map((run) => (
                      <FirstEntries entries={run.entries} key={run.id} />
                    ))}
                  </Fragment>
                ),
              )}
            </section>
          </div>
        </div>
      </div>
    </section>
  );
}

/** Scroll a list to its last row, short of the room the list keeps below it. */
function landAtEnd(list: HTMLElement | null) {
  const last = list?.lastElementChild;
  if (list === null || last === null || last === undefined) return;
  list.scrollTop +=
    last.getBoundingClientRect().bottom - list.getBoundingClientRect().bottom;
}

/**
 * One dispatch as the app draws it: its heading, and each turn's header with the
 * groups the app opens first drawn open — the rows a reader is shown first, in
 * the places the app puts them, with room where each glyph goes.
 */
function FirstCard({
  card,
  opened,
  tail,
}: {
  readonly card: DispatchCard;
  readonly opened: ReadonlySet<string>;
  readonly tail: Tail | undefined;
}) {
  return (
    <section
      aria-label={cardTitle(card)}
      className="dispatch-card"
      data-continued={card.continued}
    >
      <header className="dispatch-card-head">
        <h3>{card.label}</h3>
        {card.continued && <FirstContinued />}
        <span className="dispatch-card-meta">
          {card.continued ? (
            <>
              same dispatch, from <Timestamp at={card.startedAt} />
            </>
          ) : (
            <>
              <Timestamp at={card.startedAt} /> ·{" "}
              {card.turns === 1 ? "1 turn" : `${card.turns} turns`}
            </>
          )}
        </span>
      </header>
      {card.groups.map((group) => {
        const open = opened.has(group.id);
        const [start, end] = shownEntries(
          group,
          tail?.group === group.id ? tail.row : undefined,
        );
        const earlier = rowsHeld(group.entries.slice(0, start));
        const rest = rowsHeld(group.entries.slice(end));
        const duration =
          group.continued ||
          group.startedAt === undefined ||
          group.endedAt === undefined
            ? undefined
            : Date.parse(group.endedAt) - Date.parse(group.startedAt);
        const title = groupTitle(group);
        return (
          <section
            aria-label={
              group.word === undefined ? title : `${title} · ${group.word}`
            }
            className="turn-group"
            data-open={open}
            data-role={group.role}
            key={group.id}
          >
            <div className="turn-group-bar">
              <Reserved className="turn-group-head">
                <IconRoom size={12} />
                <IconRoom size={12} />
                <span className="turn-group-title">{title}</span>
                {group.word !== undefined && (
                  <span className="turn-group-word">· {group.word}</span>
                )}
                {group.continued && <FirstContinued />}
                {!open && <span className="turn-group-counts" />}
                <span className="turn-group-meta">
                  {group.startedAt !== undefined && (
                    <Timestamp at={group.startedAt} />
                  )}
                  {duration !== undefined &&
                    !Number.isNaN(duration) &&
                    ` · ${formatDuration(Math.max(0, duration))}`}
                </span>
              </Reserved>
              {group.opener !== undefined && (
                <Reserved className="turn-group-open">
                  <IconRoom size={12} />
                </Reserved>
              )}
            </div>
            {open && (
              <div className="turn-group-rows">
                {earlier > 0 && (
                  <span className="turn-group-more">
                    Show {earlier} earlier
                  </span>
                )}
                {group.entries.slice(start, end).map((entry) =>
                  entry.kind === "row" ? (
                    <FirstGroupRow key={entry.row.id} row={entry.row} />
                  ) : (
                    <section
                      aria-label={`${cycleLabel(entry.block)}: ${entry.block.displayLabel}`}
                      className="transcript-cycle"
                      data-cycle-count={entry.block.count}
                      key={entry.block.id}
                    >
                      <Reserved className="transcript-cycle-head">
                        <IconRoom size={14} />
                        <strong className="transcript-cycle-count">
                          ×{entry.block.count}
                        </strong>
                        <span className="transcript-cycle-span">
                          {cycleLabel(entry.block)}
                        </span>
                        <span>{`Show all ${entry.members.length}`}</span>
                      </Reserved>
                      {entry.pass.map((row) => (
                        <FirstGroupRow key={row.id} row={row} />
                      ))}
                    </section>
                  ),
                )}
                {rest > 0 && (
                  <span className="turn-group-more">Show {rest} more</span>
                )}
              </div>
            )}
          </section>
        );
      })}
    </section>
  );
}

/** The mark the app draws on the rest of a card or a turn. */
function FirstContinued() {
  return (
    <span className="continued-mark">
      <IconRoom size={10} />
      continued
    </span>
  );
}

/** One row of a turn as the app draws it, opening the record when pressed. */
function FirstGroupRow({ row }: { readonly row: ListRow }) {
  return (
    <article
      aria-label={row.title}
      className="transcript-item group-row"
      data-kind={row.label}
      data-row-id={row.id}
    >
      <button
        aria-label={`Open ${row.title}`}
        onClick={() =>
          ask((params) => {
            params.set("event", row.id);
          })
        }
        type="button"
      >
        <span className={`eyebrow row-label row-label-${row.label}`}>
          <IconRoom size={12} />
          {isRowKind(row.label)
            ? rowKindWord(row.label)
            : eventCategoryLabel(row.label)}
        </span>
        <span className="group-row-text" title={row.title}>
          {row.tool !== undefined && (
            <span className="group-row-tool">{row.tool}</span>
          )}
          {row.lead !== undefined && (
            <span className="group-row-lead">{row.lead}</span>
          )}
          {row.command !== undefined ? (
            <code className="group-row-command">{row.command}</code>
          ) : row.tool === undefined && row.lead === undefined ? (
            row.title
          ) : null}
        </span>
        <span className="group-row-time">
          {row.at !== undefined && <Timestamp at={row.at} />}
        </span>
      </button>
    </article>
  );
}

/** A reading's rows, each repeated loop in the block the app draws it in. */
function FirstEntries({
  entries,
}: {
  readonly entries: readonly TranscriptEntry[];
}) {
  return entries.map((entry) =>
    entry.entryKind === "row" ? (
      <FirstRow key={entry.row.id} row={entry.row} />
    ) : (
      <section
        aria-label={`${cycleLabel(entry.group)}: ${entry.group.displayLabel}`}
        className="transcript-cycle"
        data-cycle-count={entry.group.count}
        key={entry.group.id}
      >
        <Reserved className="transcript-cycle-head">
          <IconRoom size={14} />
          <strong className="transcript-cycle-count">
            ×{entry.group.count}
          </strong>
          <span className="transcript-cycle-span">
            {cycleLabel(entry.group)}
          </span>
          <span>{`Show all ${entry.group.children.length}`}</span>
        </Reserved>
        <FirstEntries entries={entry.entries} />
      </section>
    ),
  );
}

/** One transcript row as the app draws it, opening the record when pressed. */
function FirstRow({ row }: { readonly row: TimelineRow }) {
  return (
    <article
      aria-label={row.displayLabel}
      className="transcript-item"
      data-row-id={row.id}
    >
      <button
        aria-label={`Open ${row.displayLabel}`}
        onClick={() =>
          ask((params) => {
            params.set("event", row.id);
          })
        }
        type="button"
      >
        <span className="eyebrow">
          {row.rowKind === "event" && <IconRoom size={12} />}
          {row.displayKind}
        </span>
        <strong className="transcript-label" title={row.displayLabel}>
          {row.displayLabel}
        </strong>
        <span className="transcript-facts">
          <Timestamp at={row.startedAt} />
          {row.durationMs !== null && ` · ${formatDuration(row.durationMs)}`}
          {` · ${row.status ?? "recorded"}`}
          {row.statusAt !== undefined && (
            <>
              {" "}
              <Timestamp at={row.statusAt} />
            </>
          )}
          {row.sessionName !== undefined && ` · ${row.sessionName}`}
        </span>
      </button>
    </article>
  );
}

function Shell({
  address,
  loading,
  children,
}: {
  readonly address: FirstAddress;
  readonly loading: boolean;
  readonly children: ReactNode;
}) {
  return (
    <div className="app-shell" data-first-screen>
      <nav aria-label="Projects" className="run-nav">
        <div className="px-[18px] py-6 max-sm:px-2">
          <div className="brand">
            <div>
              <p className="eyebrow">Local orchestration</p>
              <h1>DAG Observatory</h1>
            </div>
          </div>
          <p role="status">Loading projects…</p>
        </div>
      </nav>
      <main className="workspace">
        <div className="flex min-h-0 flex-1 flex-col gap-0">
          <section aria-label="Run header" className="topbar run-topbar">
            <div className="topbar-title">
              <div>
                <p className="eyebrow">Execution telemetry</p>
                <h2 title={address.runId}>{address.runId}</h2>
              </div>
            </div>
            <Reserved className="view-tabs">
              <div className={TAB_ROW}>
                {["Graph", "Overall"].map((view) => (
                  <span className={TAB} key={view}>
                    <IconRoom size={15} />
                    {view}
                  </span>
                ))}
              </div>
            </Reserved>
          </section>
          <div className="min-h-0 flex-1">{children}</div>
        </div>
      </main>
      {loading && (
        <p className="history-loading" role="status">
          {HISTORY_LOADING_TEXT}
        </p>
      )}
    </div>
  );
}

/** What stands while the first answer is out. */
export function FirstScreenLoading({
  address,
}: {
  readonly address: FirstAddress;
}) {
  return (
    <Shell address={address} loading={false}>
      <div aria-live="polite" className="loading-state">
        Loading execution history…
      </div>
    </Shell>
  );
}

/** The page the first answer draws, in the real page's frame. */
export function FirstScreen({
  answer,
  address,
}: {
  readonly answer: FirstAnswer;
  readonly address: FirstAddress;
}) {
  const { detail, timeline } = answer.initial.snapshot.visible;
  const nodes = nodeViews(detail);
  const opened = openedNode(detail, nodes, address.nodeId);
  return (
    <Shell address={address} loading={detail.progress?.complete === false}>
      {address.kind === "overall" ? (
        <Overall detail={detail} nodes={nodes} timeline={timeline} />
      ) : opened !== undefined ? (
        <NodeTimeline node={opened} timeline={timeline} />
      ) : (
        <Graph nodes={nodes} />
      )}
    </Shell>
  );
}
