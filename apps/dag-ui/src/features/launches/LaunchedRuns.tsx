import type { SidebarRow } from "@onepipeline-ui/dag-model";
import { ArrowRight, CornerLeftUp } from "lucide-react";
import { AppLink } from "../../lib/AppLink";
import { nodeHref, runHref } from "../../lib/budgetsRoute";
import { RunStateIcon, runStateSlug } from "../../lib/RunStateBadge";
import { nodeCountSummary } from "../../lib/run-model";
import { type LaunchedFrom, rowState } from "../../lib/sidebar-model";
import { Timestamp } from "../../lib/Timestamp";

/**
 * The runs one step launched, newest first: on its graph card and in its detail.
 * Each is a sidebar row, so it reads as the navigation reads the same run.
 */
export type Launched = readonly [SidebarRow, ...SidebarRow[]];

/** What a card grows by for its newest launch, in pixels; `styles.css` spends exactly it. */
const CARD_NEWEST_HEIGHT = 51;
/** And for each launch before that one. */
const CARD_EARLIER_HEIGHT = 17;

/** The height a card's launches take. */
export const cardLaunchedHeight = (runs: Launched): number =>
  CARD_NEWEST_HEIGHT + (runs.length - 1) * CARD_EARLIER_HEIGHT;

const stepsDone = ({ nodes }: SidebarRow) =>
  `${nodes.done} of ${nodes.total} done`;

/** A card's launches in words, for the list of nodes beside the graph. */
export const launchedText = (runs: Launched): string =>
  runs
    .map(
      (row) =>
        ` — launched ${row.name}: ${rowState(row).word}, ${stepsDone(row)}`,
    )
    .join("");

/** A run's state as the navigation draws it: its icon, and its word where shown. */
function State({
  row,
  size,
  word = false,
}: {
  readonly row: SidebarRow;
  readonly size: number;
  readonly word?: boolean;
}) {
  const state = rowState(row);
  return (
    <span className="launched-state" data-run-state={runStateSlug(state)}>
      <RunStateIcon size={size} state={state} />
      {word && <span aria-hidden="true">{state.word}</span>}
    </span>
  );
}

/** How far the run is, drawn; the words beside it say the same. */
function Progress({ row }: { readonly row: SidebarRow }) {
  const { total, done, failed, running } = row.nodes;
  const part = (count: number) => ({
    width: `${total === 0 ? 0 : (count / total) * 100}%`,
  });
  return (
    <span aria-hidden="true" className="launched-progress">
      <i data-part="done" style={part(done)} />
      <i data-part="failed" style={part(failed)} />
      <i data-part="running" style={part(running)} />
    </span>
  );
}

/** What a step's graph card says of the runs it launched. */
export function LaunchedCardLines({ runs }: { readonly runs: Launched }) {
  const [newest, ...earlier] = runs;
  return (
    <div className="node-launched">
      <span className="node-launched-run" title={newest.name}>
        <State row={newest} size={11} />
        <b className="launched-name">{newest.name}</b>
      </span>
      <span className="node-launched-facts">
        <span className="launched-name">
          {rowState(newest).word} · {stepsDone(newest)}
        </span>
        <AppLink
          href={runHref(newest.id)}
          label={`Open run ${newest.name}`}
          shownKind={newest.kind}
        >
          Open run <ArrowRight aria-hidden="true" size={10} />
        </AppLink>
      </span>
      <Progress row={newest} />
      {earlier.map((row) => (
        <span className="node-launched-run" key={row.id} title={row.name}>
          <State row={row} size={11} />
          <AppLink
            className="launched-name"
            href={runHref(row.id)}
            label={`Open run ${row.name}`}
            shownKind={row.kind}
          >
            {row.name}
          </AppLink>
        </span>
      ))}
    </div>
  );
}

/** A run's steps in words: how many are done, and what the others that moved are at. */
function Steps({ row }: { readonly row: SidebarRow }) {
  const { total, done, failed, running, waiting } = row.nodes;
  const others = nodeCountSummary({ failed, running, waiting });
  return (
    <span>
      {done} of {total} steps done{others === "" ? "" : ` · ${others}`}
    </span>
  );
}

const Launch = ({ row }: { readonly row: SidebarRow }) =>
  row.started_at === undefined ? null : (
    <span>
      started <Timestamp at={row.started_at} />
    </span>
  );

/** What a step's own view leads with where it launched runs. */
export function LaunchedPanel({ runs }: { readonly runs: Launched }) {
  const [newest, ...earlier] = runs;
  return (
    <section aria-label="Launched runs" className="launched-panel m-5">
      <div className="launched-newest">
        <div>
          <p className="eyebrow">
            {earlier.length === 0
              ? "This step launched a run"
              : `This step launched ${runs.length} runs`}
          </p>
          <h3>{newest.name}</h3>
          <p className="launched-facts">
            <State row={newest} size={14} word />
            <Steps row={newest} />
            <Launch row={newest} />
          </p>
          <Progress row={newest} />
        </div>
        <AppLink
          className="launched-open"
          href={runHref(newest.id)}
          label={`Open run ${newest.name}`}
          shownKind={newest.kind}
        >
          Open run <ArrowRight aria-hidden="true" size={14} />
        </AppLink>
      </div>
      {earlier.length > 0 && (
        <div className="launched-earlier">
          <p className="eyebrow">Launched before</p>
          <ul aria-label="Launched before">
            {earlier.map((row) => (
              <li className="launched-facts" key={row.id}>
                <AppLink
                  href={runHref(row.id)}
                  label={`Open run ${row.name}`}
                  shownKind={row.kind}
                >
                  {row.name}
                </AppLink>
                <State row={row} size={13} word />
                <Steps row={row} />
                <Launch row={row} />
              </li>
            ))}
          </ul>
        </div>
      )}
    </section>
  );
}

/**
 * The line under a launched run's bar that leads back to what launched it: the
 * step where the engine recorded one, else the run it was launched for. A run
 * no longer listed is named and not linked, because nothing would open.
 */
export function LaunchedFromLine({ from }: { readonly from: LaunchedFrom }) {
  const { run, node, listed } = from;
  const named = (
    <>
      <CornerLeftUp aria-hidden="true" size={13} />
      <span className="run-parent-name">
        {node === undefined ? "Launched for " : "Launched by "}
        <b>{run}</b>
        {node !== undefined && (
          <>
            {" / "}
            <b>{node}</b>
          </>
        )}
      </span>
    </>
  );
  return (
    <p className="run-parent">
      {listed === undefined ? (
        <>
          {named}
          <span className="run-parent-gone">no longer listed here</span>
        </>
      ) : (
        <AppLink
          href={node === undefined ? runHref(run) : nodeHref(run, node)}
          shownKind={listed.kind}
        >
          {named}
        </AppLink>
      )}
    </p>
  );
}
