import { useCallback, useSyncExternalStore } from "react";

/**
 * The Budgets page lives at its own path, `/budgets`, as the action-items page
 * does at its. Where the page stands — a repository, one budget, one change — is
 * the hash its explorer routes by, so each of its views has an address.
 */
export const BUDGETS_PATH = "/budgets";

/** Whether `pathname` is the page's: the whole path, with or without its slash. */
export function isBudgetsPath(pathname: string): boolean {
  return pathname === BUDGETS_PATH || pathname === `${BUDGETS_PATH}/`;
}

/** A budget, as onebudgetspec names one: its repository, its file and its id. */
export interface BudgetIdentity {
  readonly unit: string;
  readonly file: string;
  readonly id: string;
}

/**
 * Where one budget's history is read: the page at the explorer's own address for
 * it. `budgetsRoute.test.ts` holds the hash to the explorer's `routeOf`, which is
 * not imported here because it arrives with the whole explorer.
 */
export function budgetHref({ unit, file, id }: BudgetIdentity): string {
  return `${BUDGETS_PATH}#/budget/${[unit, file, id].map(encodeURIComponent).join("/")}`;
}

/** Where a run's graph is read. */
export function runHref(run: string): string {
  return `/?${new URLSearchParams({ run, view: "graph" })}`;
}

/** Where one node of a run is read. */
export function nodeHref(run: string, node: string): string {
  return `/?${new URLSearchParams({ run, node })}`;
}

/** Where one node's budgets are read. */
export function nodeBudgetsHref(run: string, node: string): string {
  return `/?${new URLSearchParams({ run, node, tab: "budgets" })}`;
}

/**
 * Open an address of this app without loading the page again. `shownKind` is the
 * kind of the run it opens: a page moves off a run of a hidden kind, so opening
 * one by name shows its kind again.
 */
export function openInApp(href: string, shownKind?: string | null): void {
  const kept = new URLSearchParams(window.location.search).getAll("hide-kind");
  const url = new URL(href, window.location.origin);
  // The sidebar's run-kind preference is on every page, so every address keeps it.
  for (const kind of kept)
    if (kind !== shownKind) url.searchParams.append("hide-kind", kind);
  window.history.pushState(null, "", `${url.pathname}${url.search}${url.hash}`);
  window.dispatchEvent(new PopStateEvent("popstate"));
}

function subscribe(onChange: () => void): () => void {
  window.addEventListener("popstate", onChange);
  return () => window.removeEventListener("popstate", onChange);
}

const currentPath = () => window.location.pathname;

export function useBudgetsRoute(): {
  readonly active: boolean;
  readonly open: () => void;
} {
  const pathname = useSyncExternalStore(subscribe, currentPath, currentPath);
  const open = useCallback(() => openInApp(BUDGETS_PATH), []);
  return { active: isBudgetsPath(pathname), open };
}
