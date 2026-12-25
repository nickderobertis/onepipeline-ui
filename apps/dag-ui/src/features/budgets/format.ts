import type { BudgetRow, BudgetTotals } from "@onepipeline-ui/dag-model";

/**
 * Figures in the words onebudgetspec-ui's own components write them.
 *
 * 0.3.1 keeps its formatters to itself, so these restate them, and
 * `format.test.tsx` holds each to what its `ChangeBudgets` renders for the same
 * rows.
 */
const MINUS = "\u2212";
const grouped = new Intl.NumberFormat("en-US", { maximumFractionDigits: 0 });

const signOf = (value: number) => (value > 0 ? "+" : value < 0 ? MINUS : "");
const withUnit = (text: string, unit: string) =>
  unit === "" ? text : `${text} ${unit}`;

function magnitude(value: number): string {
  const size = Math.abs(value);
  if (size === 0) return "0";
  if (size >= 100) return grouped.format(Math.round(size));
  if (size >= 10) return size.toFixed(1);
  if (size >= 1) return size.toFixed(2);
  return Number(size.toPrecision(2)).toString();
}

/** A value with its unit, such as `234 ms`. */
export function valueText(value: number, unit: string): string {
  return withUnit(`${value < 0 ? MINUS : ""}${magnitude(value)}`, unit);
}

/** A signed amount with its unit, such as `+46.0 ms`. */
export function amountText(amount: number, unit: string): string {
  return withUnit(`${signOf(amount)}${magnitude(amount)}`, unit);
}

function percentText(percent: number): string {
  const size = Math.abs(percent);
  const digits =
    size === 0
      ? "0"
      : size >= 1
        ? String(Math.round(size))
        : size >= 0.05
          ? size.toFixed(1)
          : Number(size.toPrecision(1)).toString();
  return `${signOf(percent)}${digits}%`;
}

/** A change's size in standard deviations, such as `4.4σ`. */
export function sigmaText(ratio: number): string {
  const size = Math.abs(ratio);
  return `${size >= 100 ? grouped.format(Math.round(size)) : size.toFixed(1)}σ`;
}

/** A change as absolute and relative together, such as `+46.0 ms (+24%)`. */
export function changeText({
  change,
  measure_unit: unit,
}: Pick<BudgetRow, "change" | "measure_unit">): string | undefined {
  if (!change) return undefined;
  if (change.from_zero) return `From 0 to ${valueText(change.amount, unit)}`;
  if (change.percent === undefined || change.percent === null)
    return amountText(change.amount, unit);
  return `${amountText(change.amount, unit)} (${percentText(change.percent)})`;
}

/** The moment a value stands for, such as `2026-01-09 05:10 UTC`. */
export function momentText(at: string): string {
  const date = new Date(at);
  if (Number.isNaN(date.getTime())) return at;
  return `${date.toISOString().slice(0, 16).replace("T", " ")} UTC`;
}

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
