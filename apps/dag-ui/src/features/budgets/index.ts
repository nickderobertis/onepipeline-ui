import { lazy } from "react";

/**
 * The places budgets are shown. Each arrives in a chunk of its own once there is
 * something for it to show, so none of them weighs on a run's first screen.
 */
const overall = () => import("./OverallBudgets");

export const BudgetCardLine = lazy(async () => ({
  default: (await import("./BudgetCardLine")).BudgetCardLine,
}));
export const BudgetSettings = lazy(async () => ({
  default: (await import("./BudgetSettings")).BudgetSettings,
}));
export const BudgetMetric = lazy(async () => ({
  default: (await overall()).BudgetMetric,
}));
export const RunBudgetList = lazy(async () => ({
  default: (await overall()).RunBudgetList,
}));
export const RunBudgetsUnread = lazy(async () => ({
  default: (await overall()).RunBudgetsUnread,
}));
export const NodeBudgetsTab = lazy(async () => ({
  default: (await import("./NodeBudgetsTab")).NodeBudgetsTab,
}));
export const BudgetsPage = lazy(async () => ({
  default: (await import("./BudgetsPage")).BudgetsPage,
}));
/** onebudgetspec-ui's count of budgets that are worse, beside a name. */
export const WorseBadge = lazy(async () => ({
  default: (await import("@onebudgetspec/ui/lists")).WorseBadge,
}));

export { nodeBudgetsText } from "./budget-model";
export { type BudgetLooks, useBudgetLooks } from "./useBudgetLooks";
export { useOpenRegressions } from "./useOpenRegressions";
