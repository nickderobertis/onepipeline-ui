import type { SidebarRow } from "@onepipeline-ui/dag-model";
import { useMemo, useRef } from "react";
import type { GraphLaunches } from "../features/graph/DagGraph";
import {
  cardLaunchedHeight,
  LaunchedCardLines,
  LaunchedFromLine,
  LaunchedPanel,
  launchedText,
} from "../features/launches/LaunchedRuns";
import { launchLinks } from "../lib/sidebar-model";

/**
 * What a run's page shows of the runs around it, made here so that no view knows
 * the launches feature, as `budget-places.tsx` makes what it shows of budgets. It
 * is read off the rows the tab already holds, and asks the server for nothing.
 */
export function useLaunchPlaces(
  rows: readonly SidebarRow[] | undefined,
  runId: string | undefined,
) {
  const read = useMemo(
    () =>
      rows === undefined || runId === undefined
        ? undefined
        : launchLinks(rows, runId),
    [rows, runId],
  );
  // Held across frames about other runs: the graph is laid out again whenever
  // what its cards carry changes, and a busy host pushes rows all the time.
  const held = useRef(read);
  if (JSON.stringify(held.current) !== JSON.stringify(read))
    held.current = read;
  const links = held.current;
  return useMemo(() => {
    const cards: GraphLaunches = new Map(
      links?.launched.map(([node, runs]) => [
        node,
        {
          height: cardLaunchedHeight(runs),
          lines: <LaunchedCardLines runs={runs} />,
          text: launchedText(runs),
        },
      ]),
    );
    return {
      cards,
      panel: (node: string) => {
        const runs = links?.launched.find(([id]) => id === node)?.[1];
        return runs === undefined ? undefined : <LaunchedPanel runs={runs} />;
      },
      back:
        links?.from === undefined ? undefined : (
          <LaunchedFromLine from={links.from} />
        ),
    };
  }, [links]);
}
