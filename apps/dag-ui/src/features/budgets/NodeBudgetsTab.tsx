import { AnalysisSettings, Hint } from "@onebudgetspec/ui/lists";
import { Button, Input } from "@oneharness/ui";
import type { NodeBudgets } from "@onepipeline-ui/dag-model";
import type { TelemetryClient } from "@onepipeline-ui/telemetry-client";
import { useDeferredValue, useId, useState } from "react";
import { changeRequestId } from "../../lib/change-request";
import { BudgetAxis, BudgetChangeRow } from "./BudgetChangeRow";
import { Counts, NodeBudgetsLine } from "./BudgetCounts";
import { isTold, rowKey } from "./budget-model";
import { amountText, countText } from "./format";
import { LookAgain } from "./LookAgain";
import { HostLink } from "./links";
import type { BudgetLooks } from "./useBudgetLooks";
import { type NodeBudgetRows, useNodeBudgets } from "./useNodeBudgets";
import { useSentinel } from "./useSentinel";

/**
 * What one node's change did to its repository's budgets: the largest change
 * first, everything that stayed as expected folded away, and what was not
 * measured counted and listed with its reasons on request.
 */
export function NodeBudgetsTab({
  client,
  runId,
  nodeId,
  budgets,
  looks,
}: {
  readonly client: TelemetryClient;
  readonly runId: string;
  readonly nodeId: string;
  /** The node among its run's budgets; absent where it has none to show. */
  readonly budgets?: NodeBudgets;
  readonly looks: BudgetLooks;
}) {
  const [typed, setTyped] = useState("");
  const search = useDeferredValue(typed.trim());
  const measured = budgets?.state === "measured";
  const node = { runId, nodeId };
  const listed = useNodeBudgets(
    client,
    measured ? { ...node, ...(search === "" ? {} : { search }) } : undefined,
    looks.version,
  );
  const searchId = useId();
  if (budgets === undefined)
    return (
      <p>
        {looks.run === undefined && looks.error === undefined
          ? "Reading this node's budgets…"
          : "This node has no budgets to show."}
      </p>
    );
  const url = listed.page?.url ?? budgets.url;
  const { change, page } = listed;
  // Ranked by size, what has something to tell comes before what does not.
  const rows =
    search === "" ? listed.rows.filter((row) => isTold(row)) : listed.rows;
  const last = listed.rows.at(-1);
  const goesOn =
    search !== "" || (last !== undefined && isTold(last))
      ? listed.more
      : undefined;
  const { totals } = budgets;
  const quiet = totals.normal + totals.learning;
  return (
    <div className="node-budgets-tab">
      <div className="budget-heading">
        <h3>
          <NodeBudgetsSummary budgets={budgets} looks={looks} />
        </h3>
        {budgets.analysis !== undefined && (
          <span className="budget-settings">
            Settings{" "}
            <AnalysisSettings analysis={budgets.analysis} of={nodeId} />
          </span>
        )}
        {url !== undefined && (
          <HostLink url={url}>{changeRequestId(url)}</HostLink>
        )}
        {change?.commit && (
          <HostLink
            label={`Landed as ${change.commit.sha.slice(0, 7)}`}
            url={change.commit.url}
          >
            <code>{change.commit.sha.slice(0, 7)}</code>
          </HostLink>
        )}
        <LookAgain looks={looks} />
      </div>
      {measured && (
        <>
          <label className="sr-only" htmlFor={searchId}>
            Find a budget
          </label>
          <Input
            className="budget-search"
            id={searchId}
            onChange={(event) => setTyped(event.target.value)}
            placeholder="Find a budget"
            type="search"
            value={typed}
          />
          {listed.error !== undefined && (
            <p role="alert">
              These budgets did not load: {listed.error.message}
            </p>
          )}
          {page === undefined && listed.error === undefined && (
            <p>Reading this node's budgets…</p>
          )}
          {page !== undefined && rows.length === 0 && (
            <p className="budget-none">
              {search === ""
                ? "Every measured budget stayed in its expected range."
                : `No budget matches “${search}”.`}
            </p>
          )}
          {rows.length > 0 && <BudgetAxis />}
          <Rows
            label={
              search === "" ? "Budgets this node changed" : "Matching budgets"
            }
            listed={{ ...listed, rows }}
            {...(goesOn === undefined ? {} : { more: goesOn })}
          />
          {search === "" && change !== undefined && (
            <>
              {change.removed.length > 0 && (
                <ul aria-label="No longer declared" className="budget-rows">
                  {change.removed.map(
                    ({ id, file, measure_unit, regression }) => (
                      <li className="budget-row" key={`${file}\n${id}`}>
                        <span className="budget-name">{id}</span>
                        <span>
                          No longer declared, while{" "}
                          {amountText(regression.amount, measure_unit)} worse
                        </span>
                      </li>
                    ),
                  )}
                </ul>
              )}
              <Fold
                client={client}
                count={quiet}
                node={node}
                state={["normal", "learning"]}
                version={looks.version}
                words="in their expected range or still learning one"
              />
              <Fold
                client={client}
                count={totals.unmeasured}
                node={node}
                state={["unmeasured"]}
                version={looks.version}
                words="not measured"
              />
            </>
          )}
        </>
      )}
    </div>
  );
}

function NodeBudgetsSummary({
  budgets,
  looks,
}: {
  readonly budgets: NodeBudgets;
  readonly looks: BudgetLooks;
}) {
  if (budgets.state !== "measured")
    return (
      <NodeBudgetsLine
        budgets={budgets}
        {...(looks.lookedAt === undefined ? {} : { lookedAt: looks.lookedAt })}
      />
    );
  return (
    <>
      <Counts totals={budgets.totals} />{" "}
      <span className="budget-where">
        of {countText(budgets.totals.budgets)}
      </span>{" "}
      <Hint label="About this node's budgets">
        Each value is this node's own, from the result saved for its change,
        against the baseline before it. Worse stands to the right of the
        baseline and better to the left, whichever way the budget counts.
      </Hint>
    </>
  );
}

/** Rows listed only once a person opens them, and read only then. */
function Fold({
  client,
  node,
  state,
  count,
  words,
  version,
}: {
  readonly client: TelemetryClient;
  readonly node: { readonly runId: string; readonly nodeId: string };
  readonly state: readonly ("normal" | "learning" | "unmeasured")[];
  readonly count: number;
  readonly words: string;
  readonly version: number;
}) {
  const [open, setOpen] = useState(false);
  const listed = useNodeBudgets(
    client,
    open ? { ...node, state } : undefined,
    version,
  );
  if (count === 0) return null;
  return (
    <details
      className="budget-folded"
      onToggle={(event) => setOpen(event.currentTarget.open)}
      open={open}
    >
      <summary>
        {countText(count)} {words}
      </summary>
      {listed.error !== undefined && (
        <p role="alert">These budgets did not load: {listed.error.message}</p>
      )}
      <Rows
        label={`Budgets ${words}`}
        listed={listed}
        {...(listed.more === undefined ? {} : { more: listed.more })}
      />
    </details>
  );
}

/** A list that reads its next page as its end is scrolled near, or by its button. */
function Rows({
  listed,
  label,
  more,
}: {
  readonly listed: NodeBudgetRows;
  readonly label: string;
  readonly more?: () => void;
}) {
  const end = useSentinel(more, listed.rows.length);
  return (
    <>
      {listed.rows.length > 0 && (
        <ul aria-label={label} className="budget-rows">
          {listed.rows.map((row) => (
            <BudgetChangeRow key={rowKey(row)} row={row} />
          ))}
        </ul>
      )}
      <div ref={end}>
        {more !== undefined && (
          <Button onClick={more} type="button" variant="outline">
            Load more
          </Button>
        )}
      </div>
    </>
  );
}
