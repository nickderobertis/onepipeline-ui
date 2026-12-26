import { AnalysisSettings } from "@onebudgetspec/ui/lists";
import type { NodeBudgets } from "@onepipeline-ui/dag-model";
import { analysesOf } from "./budget-model";

/** The settings these nodes' changes were judged by, each with its layer. */
export function BudgetSettings({
  nodes,
  of,
}: {
  readonly nodes: readonly NodeBudgets[];
  readonly of: string;
}) {
  const analyses = analysesOf(nodes);
  if (analyses.length === 0) return null;
  return <AnalysisSettings analysis={analyses} of={of} />;
}
