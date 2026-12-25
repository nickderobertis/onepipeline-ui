import {
  type ComponentType,
  createElement,
  type ReactNode,
  useEffect,
  useReducer,
} from "react";
import { STATE_WORDS } from "./budget-model";

/** What stands where a place's own code did not arrive: never the whole view's error. */
const Unloaded = () =>
  createElement("span", { role: "status" }, STATE_WORDS.unavailable);

/** A place budgets are shown, and the fetch of its code, made once. */
type Place<Props extends object> = ComponentType<Props> & {
  readonly load: () => Promise<void>;
};

/**
 * A place budgets are shown. Each arrives in a chunk of its own once there is
 * something for it to show, so none of them weighs on a run's first screen, and
 * one that cannot be fetched leaves `missing` there and the rest of the view alone.
 *
 * Not React's `lazy`: under a `Suspense` that has shown its fallback React holds
 * what replaces it back for 300 ms, a third of the time budgets have to show in,
 * and it suspends even where the code was fetched ahead of the answer it draws.
 */
function place<Props extends object>(
  load: () => Promise<ComponentType<Props>>,
  {
    missing = Unloaded,
    waiting = null,
  }: {
    readonly missing?: () => ReactNode;
    readonly waiting?: ReactNode;
  } = {},
): Place<Props> {
  let arrived: ComponentType<Props> | undefined;
  let fetching: Promise<void> | undefined;
  const fetch = () => {
    fetching ??= load()
      .catch(() => missing)
      .then((shown) => {
        arrived = shown;
      });
    return fetching;
  };
  function Shown(props: Props) {
    const [, draw] = useReducer((drawn: number) => drawn + 1, 0);
    useEffect(() => {
      if (arrived !== undefined) return;
      let shown = true;
      void fetch().then(() => {
        if (shown) draw();
      });
      return () => {
        shown = false;
      };
    }, []);
    return arrived === undefined ? waiting : createElement(arrived, props);
  }
  return Object.assign(Shown, { load: fetch });
}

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
