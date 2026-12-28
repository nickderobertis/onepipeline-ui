import { Hint } from "@onebudgetspec/ui/lists";
import { Button, Card, CardContent } from "@oneharness/ui";
import type { BudgetTotals, RunBudgets } from "@onepipeline-ui/dag-model";
import { Gauge } from "lucide-react";
import { useState } from "react";
import { AppLink } from "../../lib/AppLink";
import { nodeBudgetsHref } from "../../lib/budgetsRoute";
import { BudgetAxis, BudgetChangeRow } from "./BudgetChangeRow";
import { Counts } from "./BudgetCounts";
import { BudgetSettings } from "./BudgetSettings";
import { rowKey, STATE_WORDS } from "./budget-model";
import { countText } from "./format";
import { LookAgain } from "./LookAgain";
import type { BudgetLooks } from "./useBudgetLooks";

/** How many of a run's changes stand above its timeline before the rest is asked for. */
const FIRST_ROWS = 3;

/** The words for a run none of whose changes is measured: the soonest to be. */
function unmeasuredWords({ nodes }: RunBudgets): string | undefined {
  for (const state of ["pending", "unmeasured", "unavailable"] as const)
    if (nodes.some((node) => node.state === state)) return STATE_WORDS[state];
  return undefined;
}

const NOTHING: BudgetTotals = {
  budgets: 0,
  worse: 0,
  fixed: 0,
  accepted: 0,
  better: 0,
  normal: 0,
  learning: 0,
  unmeasured: 0,
  over_limit: 0,
};

const isMeasured = ({ nodes }: RunBudgets) =>
  nodes.some(({ state }) => state === "measured");

/** The run's budgets among its metrics: what it made worse that still is, and what it made better. */
export function BudgetMetric({ run }: { readonly run: RunBudgets }) {
  const { worse, better } = run.totals;
  return (
    <Card
      aria-label="Budgets"
      className="metric flex-row items-center gap-3 p-4"
      role="group"
    >
      <Gauge />
      <div>
        <p>Budgets</p>
        <strong>
          {!isMeasured(run) ? (
            unmeasuredWords(run)
          ) : worse + better === 0 ? (
            "None worse"
          ) : (
            <Counts totals={{ ...NOTHING, worse, better }} />
          )}
        </strong>
      </div>
    </Card>
  );
}

/** What the run did to budgets, the largest first, each naming the node that did it. */
export function RunBudgetList({
  run,
  runId,
  looks,
}: {
  readonly run: RunBudgets;
  readonly runId: string;
  readonly looks: BudgetLooks;
}) {
  const [all, setAll] = useState(false);
  const shown = all ? run.moved : run.moved.slice(0, FIRST_ROWS);
  const more = run.moved.length - shown.length;
  const unlisted = run.moved_total - run.moved.length;
  return (
    <section aria-labelledby="run-budgets-heading">
      <Card className="mb-4 gap-0 py-[15px]">
        <CardContent className="px-[15px]">
          <div className="section-heading budget-heading">
            <Gauge size={16} />
            <h3 id="run-budgets-heading">Budgets</h3>
            <Hint label="About this run's budgets">
              Each budget a node of this run moved beyond its expected range,
              the largest change first, against the baseline before that node's
              change. What was since fixed or accepted is said so and no longer
              counts as worse.
            </Hint>
            <span className="budget-settings">
              Settings{" "}
              <BudgetSettings nodes={run.nodes} of="this run's budgets" />
            </span>
            <LookAgain looks={looks} />
          </div>
          {run.moved.length === 0 ? (
            <p className="budget-none">
              {isMeasured(run)
                ? "Every measured budget stayed in its expected range."
                : unmeasuredWords(run)}
            </p>
          ) : (
            <>
              <BudgetAxis />
              <ul aria-label="Budgets this run changed" className="budget-rows">
                {shown.map((row) => (
                  <BudgetChangeRow key={rowKey(row)} row={row}>
                    <AppLink
                      href={nodeBudgetsHref(runId, row.node)}
                      label={`Open node ${row.node}`}
                    >
                      {row.node} <span aria-hidden="true">→</span>
                    </AppLink>
                  </BudgetChangeRow>
                ))}
              </ul>
            </>
          )}
          {more > 0 && (
            <Button
              className="budget-more"
              onClick={() => setAll(true)}
              type="button"
              variant="outline"
            >
              Show {countText(more)} more
            </Button>
          )}
          {more === 0 && unlisted > 0 && (
            <p className="budget-none">
              {countText(unlisted)} smaller changes are in their nodes' Budgets
              tabs.
            </p>
          )}
        </CardContent>
      </Card>
    </section>
  );
}

/** Said in the list's place where a run's budgets could not be read at all. */
export function RunBudgetsUnread({ looks }: { readonly looks: BudgetLooks }) {
  return (
    <p className="budget-none" role="status">
      {STATE_WORDS.unavailable}{" "}
      <Hint label="Why this run's budgets are unavailable">
        {looks.error?.message}
      </Hint>
      <LookAgain looks={looks} />
    </p>
  );
}
