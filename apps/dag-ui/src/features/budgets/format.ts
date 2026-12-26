import type { BudgetTotals } from "@onepipeline-ui/dag-model";

const grouped = new Intl.NumberFormat("en-US", { maximumFractionDigits: 0 });

export const countText = (count: number) => grouped.format(count);

/** What a count of each state is called, in the order a summary reads them. */
const COUNTED = [
  ["worse", "worse"],
  ["better", "better"],
  ["fixed", "since fixed"],
  ["accepted", "accepted"],
  ["normal", "normal"],
  ["learning", "learning"],
  ["unmeasured", "not measured"],
] as const;

/** Every count but worse's that is not 0, such as `2 better, 1 since fixed`. */
export function otherCounts(totals: BudgetTotals): readonly string[] {
  return COUNTED.filter(([key]) => key !== "worse" && totals[key] > 0).map(
    ([key, word]) => `${countText(totals[key])} ${word}`,
  );
}

/** Every count that is not 0, or that there is nothing to count. */
export function countsText(totals: BudgetTotals): string {
  const worse = totals.worse > 0 ? [`${countText(totals.worse)} worse`] : [];
  return [...worse, ...otherCounts(totals)].join(", ") || "no budgets";
}
