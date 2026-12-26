import type { TelemetryClient } from "@onepipeline-ui/telemetry-client";
import { useMemo } from "react";
import {
  BudgetCardLine,
  type BudgetLooks,
  BudgetMetric,
  BudgetSettings,
  CARD_LINE_HEIGHT,
  NodeBudgetsTab,
  nodeBudgetsText,
  RunBudgetList,
  RunBudgetsUnread,
  WorseBadge,
} from "../features/budgets";
import type { GraphBudgets } from "../features/graph/DagGraph";
import type { NodeTabBudgets } from "../features/timeline/NodeTimelineView";
import type { OverallBudgets } from "../features/timeline/OverallView";

/**
 * What each view of a run shows of its budgets, made here so that no view knows
 * the budgets feature: a view is handed what to draw, and nothing where the run
 * has none to show.
 */

/** What the graph draws: a line on each card whose node has budgets. */
export function useGraphBudgets({ run, lookedAt }: BudgetLooks): GraphBudgets {
  return useMemo(
    () => ({
      lineHeight: CARD_LINE_HEIGHT,
      nodes: new Map(
        run?.nodes.map((node) => [
          node.node,
          {
            line: (
              <BudgetCardLine
                budgets={node}
                {...(lookedAt === undefined ? {} : { lookedAt })}
              />
            ),
            text: nodeBudgetsText(node),
          },
        ]),
      ),
      ...(run === undefined || run.nodes.length === 0
        ? {}
        : {
            settings: (
              <BudgetSettings nodes={run.nodes} of="this run's budgets" />
            ),
          }),
    }),
    [run, lookedAt],
  );
}

/** What Overall draws: a tile among its metrics and the list under them. */
export function overallBudgets(
  looks: BudgetLooks,
  runId: string,
): OverallBudgets {
  const { run, error } = looks;
  if (run === undefined)
    return error === undefined
      ? {}
      : { list: <RunBudgetsUnread looks={looks} /> };
  return run.nodes.length === 0
    ? {}
    : {
        metric: <BudgetMetric run={run} />,
        list: <RunBudgetList looks={looks} run={run} runId={runId} />,
      };
}

/** What a node's view draws: its Budgets tab and the badge beside its name. */
export function nodeTabBudgets(
  client: TelemetryClient,
  looks: BudgetLooks,
  runId: string,
  nodeId: string,
): NodeTabBudgets {
  const own = looks.run?.nodes.find(({ node }) => node === nodeId);
  return {
    ...(own === undefined
      ? {}
      : { badge: <WorseBadge count={own.totals.worse} /> }),
    panel:
      looks.run === undefined && looks.error !== undefined ? (
        <RunBudgetsUnread looks={looks} />
      ) : (
        <NodeBudgetsTab
          client={client}
          looks={looks}
          nodeId={nodeId}
          runId={runId}
          {...(own === undefined ? {} : { budgets: own })}
        />
      ),
  };
}
