import type { ComponentType, ReactNode } from "react";
import { createElement } from "react";
import { place as anyPlace } from "../../lib/place";
import { STATE_WORDS } from "./budget-model";

/** What stands where a place's own code did not arrive: never the whole view's error. */
const Unloaded = () =>
  createElement("span", { role: "status" }, STATE_WORDS.unavailable);

/** One that cannot be fetched says so in the words of a budget that cannot be read. */
const place = <Props extends object>(
  load: () => Promise<ComponentType<Props>>,
  options: {
    readonly missing?: () => ReactNode;
    readonly waiting?: ReactNode;
  } = {},
) => anyPlace(load, { missing: Unloaded, ...options });

const overall = () => import("./OverallBudgets");

export const BudgetCardLine = place(
  async () => (await import("./BudgetCardLine")).BudgetCardLine,
  { waiting: createElement("span", { className: "node-budgets" }) },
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
  {
    waiting: createElement(
      "div",
      { "aria-live": "polite", className: "loading-state" },
      "Loading budget history…",
    ),
  },
);
/** onebudgetspec-ui's count of budgets that are worse, beside a name. */
export const WorseBadge = place(
  async () => (await import("@onebudgetspec/ui/lists")).WorseBadge,
  { missing: () => null },
);

/** Fetch what a run's budgets are drawn by, while they are being read. */
export function loadRunPlaces(): void {
  for (const { load } of [
    BudgetCardLine,
    BudgetSettings,
    BudgetMetric,
    NodeBudgetsTab,
    WorseBadge,
  ])
    void load();
}
