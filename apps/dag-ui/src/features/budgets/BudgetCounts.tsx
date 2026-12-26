import { Hint } from "@onebudgetspec/ui/lists";
import type { BudgetTotals, NodeBudgets } from "@onepipeline-ui/dag-model";
import { Timestamp } from "../../lib/Timestamp";
import { STATE_WORDS } from "./budget-model";
import { countsText, countText, otherCounts } from "./format";

/** What is still worse beside Worse's arrow, then every other count, all plain. */
export function Counts({ totals }: { readonly totals: BudgetTotals }) {
  const others = otherCounts(totals);
  return (
    <span className="budget-counts" title={countsText(totals)}>
      {totals.worse > 0 && (
        <>
          <span aria-hidden="true" className="obs-glyph obs-glyph-worse">
            ▲
          </span>{" "}
          {countText(totals.worse)} worse
          {others.length > 0 && ", "}
        </>
      )}
      {others.join(", ")}
      {totals.worse === 0 && others.length === 0 && "No budgets"}
    </span>
  );
}

/** One node's budgets in a line: its counts, or the words for having none yet. */
export function NodeBudgetsLine({
  budgets,
  lookedAt,
}: {
  readonly budgets: NodeBudgets;
  readonly lookedAt?: string;
}) {
  if (budgets.state === "measured") return <Counts totals={budgets.totals} />;
  const words = STATE_WORDS[budgets.state];
  return (
    <span className="budget-counts">
      {words}
      {budgets.state !== "pending" && (
        <Hint label={`Why ${budgets.node}: ${words.toLowerCase()}`}>
          {budgets.reason ?? "No reason was given"}
          {lookedAt !== undefined && (
            <>
              . Last looked <Timestamp at={lookedAt} />
            </>
          )}
        </Hint>
      )}
    </span>
  );
}
