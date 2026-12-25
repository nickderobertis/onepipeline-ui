import { type ComponentType, createElement, lazy, type ReactNode } from "react";
import { STATE_WORDS } from "./budget-model";

/** What stands where a place's own code did not arrive: never the whole view's error. */
const Unloaded = () =>
  createElement("span", { role: "status" }, STATE_WORDS.unavailable);

/**
 * A place budgets are shown. Each arrives in a chunk of its own once there is
 * something for it to show, so none of them weighs on a run's first screen, and
 * one that cannot be fetched leaves `missing` there and the rest of the view alone.
 */
function place<Props extends object>(
  load: () => Promise<ComponentType<Props>>,
  missing: () => ReactNode = Unloaded,
) {
  return lazy(
    async (): Promise<{ default: ComponentType<Props> }> => ({
      default: await load().catch(() => missing),
    }),
  );
}

const overall = () => import("./OverallBudgets");

export const BudgetCardLine = place(
  async () => (await import("./BudgetCardLine")).BudgetCardLine,
);
export const BudgetSettings = place(
  async () => (await import("./BudgetSettings")).BudgetSettings,
);
export const BudgetMetric = place(async () => (await overall()).BudgetMetric);
export const RunBudgetList = place(async () => (await overall()).RunBudgetList);
export const RunBudgetsUnread = place(
  async () => (await overall()).RunBudgetsUnread,
);
export const NodeBudgetsTab = place(
  async () => (await import("./NodeBudgetsTab")).NodeBudgetsTab,
);
export const BudgetsPage = place(
  async () => (await import("./BudgetsPage")).BudgetsPage,
);
/** onebudgetspec-ui's count of budgets that are worse, beside a name. */
export const WorseBadge = place(
  async () => (await import("@onebudgetspec/ui/lists")).WorseBadge,
  () => null,
);

export { nodeBudgetsText } from "./budget-model";
export { type BudgetLooks, useBudgetLooks } from "./useBudgetLooks";
export { useOpenRegressions } from "./useOpenRegressions";
