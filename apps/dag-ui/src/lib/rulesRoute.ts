import { useCallback, useSyncExternalStore } from "react";
import { openInApp } from "./budgetsRoute";

/**
 * The Rules page lives at its own path, `/rules`, as the Budgets page does at its.
 * Which of its views is open is the hash its explorer routes by, so each view and
 * each thing in it has an address. The addresses below are that explorer's own,
 * which it exports no maker of: the rules page journey opens each kind.
 */
export const RULES_PATH = "/rules";

/** Whether `pathname` is the page's: the whole path, with or without its slash. */
export function isRulesPath(pathname: string): boolean {
  return pathname === RULES_PATH || pathname === `${RULES_PATH}/`;
}

function address(
  segments: readonly string[],
  parameters: Readonly<Record<string, string>> = {},
): string {
  const query = new URLSearchParams(parameters).toString();
  return `${RULES_PATH}#/${segments.map(encodeURIComponent).join("/")}${query && `?${query}`}`;
}

/** A line of a run's diff. */
interface Line {
  readonly path: string;
  readonly line: number;
}

/** What asks a run's page to open at its diff. */
const DIFF_PART = { part: "diff" };

/** Where one rule's history is read. */
export const ruleHref = (rule: string): string => address(["rules", rule]);

/** An llmlint run as the page addresses one: its own id, or the test case that made it. */
export type RunPlace =
  | { readonly run: string }
  | { readonly suite: string; readonly case: string };

const placeOf = (place: RunPlace): readonly string[] =>
  "run" in place
    ? ["runs", place.run]
    : ["cases", "suites", place.suite, place.case];

/** Where one run is read in full, at a line of its diff where one is given. */
export const runHref = (place: RunPlace, at?: Line): string =>
  address(
    placeOf(place),
    at === undefined ? {} : { file: at.path, line: String(at.line) },
  );

/** Where one run's whole diff is read. */
export const runDiffHref = (place: RunPlace): string =>
  address(placeOf(place), DIFF_PART);

/** Where one of a run's conversations is read, beside the verdict on `rule`. */
export const runConversationHref = (
  place: RunPlace,
  index: number,
  rule?: string,
): string =>
  address(
    [
      ...placeOf(place),
      ...("run" in place ? ["conversations"] : []),
      String(index),
    ],
    rule === undefined ? {} : { rule },
  );

/** What an address of the page names: a run or a suite run, and whether at its diff. */
export interface RulesPlace {
  readonly run?: string;
  readonly suite?: string;
  readonly diff: boolean;
}

/** Read the page's own hash; one that names neither is a view of its own. */
export function rulesPlace(hash: string): RulesPlace {
  const [path = "", query] = hash.replace(/^#/u, "").split("?", 2);
  let segments: readonly string[];
  try {
    segments = path.split("/").filter(Boolean).map(decodeURIComponent);
  } catch {
    // A hash no address of the page can be, which the explorer opens its first view for.
    segments = [];
  }
  const [view, first, second] = segments;
  return {
    ...(view === "runs" && first !== undefined ? { run: first } : {}),
    ...(view === "cases" && first === "suites" && second !== undefined
      ? { suite: second }
      : {}),
    diff: new URLSearchParams(query).get("part") === DIFF_PART.part,
  };
}

function subscribe(onChange: () => void): () => void {
  window.addEventListener("popstate", onChange);
  window.addEventListener("hashchange", onChange);
  return () => {
    window.removeEventListener("popstate", onChange);
    window.removeEventListener("hashchange", onChange);
  };
}

const currentHash = () => window.location.hash;
const currentPath = () => window.location.pathname;

/** The page's hash, as it is now. */
export const useRulesHash = (): string =>
  useSyncExternalStore(subscribe, currentHash, currentHash);

export function useRulesRoute(): {
  readonly active: boolean;
  readonly open: () => void;
} {
  const pathname = useSyncExternalStore(subscribe, currentPath, currentPath);
  const open = useCallback(() => openInApp(RULES_PATH), []);
  return { active: isRulesPath(pathname), open };
}
