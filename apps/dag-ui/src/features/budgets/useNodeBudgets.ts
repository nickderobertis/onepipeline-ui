import type {
  BudgetRow,
  BudgetState,
  HistoryChange,
  NodeBudgetsPage,
} from "@onepipeline-ui/dag-model";
import type { TelemetryClient } from "@onepipeline-ui/telemetry-client";
import {
  useCallback,
  useDeferredValue,
  useEffect,
  useRef,
  useState,
} from "react";
import { asError } from "../../lib/useRead";
import { isTold } from "./budget-model";

const PAGE_ROWS = 100;
/** The most rows the route answers in one page. */
const PAGE_MAX = 500;

export interface NodeBudgetsQuestion {
  readonly runId: string;
  readonly nodeId: string;
  readonly search?: string;
  readonly state?: readonly BudgetState[];
}

export interface NodeBudgetRows {
  /** The change as its newest page gave it, its counts those of the whole change. */
  readonly page?: NodeBudgetsPage;
  readonly change?: HistoryChange;
  readonly rows: readonly BudgetRow[];
  readonly error?: Error;
  /** Read the next page; absent once every row is held. */
  readonly more?: () => void;
}

interface Pages {
  readonly key: string;
  readonly page?: NodeBudgetsPage;
  readonly rows: readonly BudgetRow[];
  readonly next?: string;
  readonly error?: Error;
}

/**
 * One question about a node's budgets, a page at a time. Its rows are read again
 * whenever `version` rises, as many of them as are held, and stay on screen until
 * the new ones arrive.
 */
export function useNodeBudgets(
  client: TelemetryClient,
  question: NodeBudgetsQuestion | undefined,
  version: number,
): NodeBudgetRows {
  const key = question === undefined ? "" : JSON.stringify(question);
  const [held, setHeld] = useState<Pages>({ key: "", rows: [] });
  const latest = useRef(held);
  latest.current = held;
  /** Which read is the newest, so that an older one's answer is dropped. */
  const newest = useRef(0);

  const read = useCallback(
    async (cursor: string | undefined) => {
      if (key === "") return;
      const mine = ++newest.current;
      const { runId, nodeId, search, state }: NodeBudgetsQuestion =
        JSON.parse(key);
      const before = latest.current.key === key ? latest.current : undefined;
      const settle = (pages: Pages) => {
        if (newest.current === mine) setHeld(pages);
      };
      try {
        const page = await client.getNodeBudgets(runId, nodeId, {
          ...(search === undefined ? {} : { search }),
          ...(state === undefined ? {} : { state }),
          ...(cursor === undefined ? {} : { cursor }),
          limit:
            cursor === undefined
              ? Math.min(
                  PAGE_MAX,
                  Math.max(PAGE_ROWS, before?.rows.length ?? 0),
                )
              : PAGE_ROWS,
        });
        const next = page.change.next_cursor;
        settle({
          key,
          page,
          rows:
            cursor === undefined
              ? page.change.rows
              : [...(before?.rows ?? []), ...page.change.rows],
          ...(next ? { next } : {}),
        });
      } catch (caught) {
        settle({ ...(before ?? { rows: [] }), key, error: asError(caught) });
      }
    },
    [client, key],
  );

  // biome-ignore lint/correctness/useExhaustiveDependencies: a raised `version` is what asks the same question again.
  useEffect(() => {
    void read(undefined);
  }, [read, version]);

  const { next } = held;
  const more = useCallback(() => void read(next), [read, next]);
  if (held.key !== key || key === "") return { rows: [] };
  return {
    ...(held.page === undefined
      ? {}
      : { page: held.page, change: held.page.change }),
    rows: held.rows,
    ...(held.error === undefined ? {} : { error: held.error }),
    ...(next === undefined ? {} : { more }),
  };
}

/**
 * A node's budgets as its tab lists them: the ones with something to tell, or
 * every one a person's search matches. Ranked by size, those with something to
 * tell come before the rest, so the list ends at the first page that reaches past
 * them.
 */
export function useBudgetSearch(
  client: TelemetryClient,
  node: { readonly runId: string; readonly nodeId: string } | undefined,
  version: number,
) {
  const [typed, setTyped] = useState("");
  const search = useDeferredValue(typed.trim());
  const { more, ...read } = useNodeBudgets(
    client,
    node && { ...node, ...(search === "" ? {} : { search }) },
    version,
  );
  const last = read.rows.at(-1);
  const goesOn = search !== "" || (last !== undefined && isTold(last));
  const listed: NodeBudgetRows = {
    ...read,
    rows: search === "" ? read.rows.filter((row) => isTold(row)) : read.rows,
    ...(goesOn && more !== undefined ? { more } : {}),
  };
  return { typed, setTyped, search, listed };
}
