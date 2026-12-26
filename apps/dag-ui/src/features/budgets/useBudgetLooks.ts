import type { RunBudgets } from "@onepipeline-ui/dag-model";
import type { TelemetryClient } from "@onepipeline-ui/telemetry-client";
import { useCallback, useEffect, useRef, useState } from "react";
import type { NodeView } from "../../lib/run-model";
import { asError } from "../../lib/useRead";
import { publicationsOf, repositoriesOf } from "./budget-model";
import { loadRunPlaces } from "./places";

/** How long after the last look a person's return looks again. */
export const LOOK_AGAIN_AFTER_MS = 10 * 60 * 1000;

/** What a page shows of a run's budgets, and the look for newer ones. */
export interface BudgetLooks {
  /** The run's budgets as last read; absent until they first are. */
  readonly run?: RunBudgets;
  /** Why they could not be read last; `run` holds what was read before. */
  readonly error?: Error;
  /** When this page last looked for newer results, as RFC 3339. */
  readonly lookedAt?: string;
  readonly looking: boolean;
  /** Why the last look failed. */
  readonly lookError?: Error;
  /** Raised whenever a look has read again, for what is read beside the run. */
  readonly version: number;
  /** Raised whenever a look found newer results. */
  readonly found: number;
  readonly look: () => void;
}

interface Held {
  readonly runId?: string;
  readonly run?: RunBudgets;
  readonly error?: Error | undefined;
  readonly lookedAt?: string;
  readonly looking: boolean;
  readonly lookError?: Error | undefined;
  readonly version: number;
  readonly found: number;
}

/** One run's look, while it is out. */
interface Look {
  readonly runId: string;
  again: boolean;
}

/**
 * The run's budgets, read once its first screen is drawn and looked at again
 * only when something says so: `place` changes, a person returns after ten
 * minutes or asks, or a node's publication or checks moved. Nothing here runs on
 * a timer, and one look is out at a time.
 *
 * A look asks the host for newer results of the repositories on screen, then
 * reads the run again whatever the look found: another page's look may have
 * found it first.
 */
export function useBudgetLooks({
  client,
  runId,
  place,
  nodes,
  loaded,
}: {
  readonly client: TelemetryClient;
  readonly runId?: string;
  /** The page showing budgets, named by what it shows; absent for one that shows none. */
  readonly place?: string;
  readonly nodes: readonly NodeView[];
  /** Whether the run's whole detail has arrived, publications included. */
  readonly loaded: boolean;
}): BudgetLooks {
  const [held, setHeld] = useState<Held>({
    looking: false,
    version: 0,
    found: 0,
  });
  const out = useRef<Look | undefined>(undefined);
  /** The repositories the run on screen was last looked at for. */
  const asked = useRef<{ runId?: string; units: readonly string[] }>({
    units: [],
  });
  const current = useRef({ runId, nodes, held });
  current.current = { runId, nodes, held };

  const look = useCallback(
    (again: boolean) => {
      const { runId: id } = current.current;
      if (id === undefined) return;
      if (out.current?.runId === id) {
        out.current.again ||= again;
        return;
      }
      const mine: Look = { runId: id, again: false };
      out.current = mine;
      const shown = () => current.current.runId === id;
      const settle = (change: (was: Held) => Held) => {
        if (shown()) setHeld((was) => change(was));
      };
      const read = async () => {
        try {
          const run = await client.getRunBudgets(id);
          settle((was) => ({ ...was, runId: id, run, error: undefined }));
          return run;
        } catch (caught) {
          // What was read stays: a failed re-read says nothing against it.
          settle((was) => ({ ...was, runId: id, error: asError(caught) }));
          return undefined;
        }
      };
      const once = async (known: RunBudgets | undefined) => {
        const units = repositoriesOf(current.current.nodes, known);
        asked.current = { runId: id, units };
        if (units.length === 0) return known;
        try {
          const changed = await client.refreshBudgets(units);
          settle((was) => ({
            ...was,
            lookError: undefined,
            lookedAt: new Date().toISOString(),
            found: was.found + (changed.length > 0 ? 1 : 0),
          }));
        } catch (caught) {
          settle((was) => ({ ...was, lookError: asError(caught) }));
        }
        const run = await read();
        settle((was) => ({ ...was, version: was.version + 1 }));
        return run ?? known;
      };
      const all = async () => {
        const { held: before } = current.current;
        settle((was) => ({
          ...(was.runId === id
            ? was
            : { runId: id, version: was.version, found: was.found }),
          looking: true,
        }));
        // Side by side: what draws them is there when they are.
        if (repositoriesOf(current.current.nodes, undefined).length > 0)
          loadRunPlaces();
        let run =
          (before.runId === id ? before.run : undefined) ?? (await read());
        do {
          mine.again = false;
          run = await once(run);
        } while (mine.again && shown());
        settle((was) => ({ ...was, looking: false }));
        if (out.current === mine) out.current = undefined;
      };
      void all();
    },
    [client],
  );

  useEffect(() => {
    if (runId === undefined || place === undefined) return;
    // Two frames on, so the screen this page opened with is painted first.
    let frame = requestAnimationFrame(() => {
      frame = requestAnimationFrame(() => look(false));
    });
    return () => cancelAnimationFrame(frame);
  }, [runId, place, look]);

  useEffect(() => {
    if (place === undefined) return;
    const onReturn = () => {
      const { lookedAt } = current.current.held;
      if (document.visibilityState === "hidden" || lookedAt === undefined)
        return;
      if (Date.now() - Date.parse(lookedAt) >= LOOK_AGAIN_AFTER_MS) look(false);
    };
    document.addEventListener("visibilitychange", onReturn);
    window.addEventListener("focus", onReturn);
    return () => {
      document.removeEventListener("visibilitychange", onReturn);
      window.removeEventListener("focus", onReturn);
    };
  }, [place, look]);

  // The publications as they stood when the run was last looked at: the first
  // whole detail is what it opened with, and only a later one is news.
  const publications = loaded ? publicationsOf(nodes) : undefined;
  const seen = useRef<{ runId?: string; publications?: string }>({});
  useEffect(() => {
    if (publications === undefined || place === undefined) return;
    const was = seen.current;
    seen.current = { runId, publications };
    if (was.runId === runId) {
      if (was.publications !== publications) look(true);
      return;
    }
    // A run's first answer may leave its publications out, and a look taken on
    // that answer could not know the repositories they name.
    const { runId: looked, units } = asked.current;
    const { held: now, nodes: whole } = current.current;
    if (
      looked === runId &&
      repositoriesOf(whole, now.run).some((unit) => !units.includes(unit))
    )
      look(true);
  }, [publications, place, runId, look]);

  const mine = held.runId === runId ? held : undefined;
  return {
    ...(mine?.run === undefined ? {} : { run: mine.run }),
    ...(mine?.error === undefined ? {} : { error: mine.error }),
    ...(mine?.lookedAt === undefined ? {} : { lookedAt: mine.lookedAt }),
    ...(mine?.lookError === undefined ? {} : { lookError: mine.lookError }),
    looking: mine?.looking ?? false,
    version: held.version,
    found: held.found,
    look: useCallback(() => look(true), [look]),
  };
}
