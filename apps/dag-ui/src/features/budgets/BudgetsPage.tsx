import {
  type BudgetDataSource,
  createHttpSource,
} from "@onebudgetspec/ui/data";
import { BudgetExplorer } from "@onebudgetspec/ui/explorer";
import { BUDGET_PATHS } from "@onepipeline-ui/dag-model";
import type { TelemetryClient } from "@onepipeline-ui/telemetry-client";
import { useMemo } from "react";
import { nodeBudgetsHref } from "../../lib/budgetsRoute";
import { hourOf } from "./budget-window";
import { createCommitNodes, useCommitNode } from "./commit-nodes";
import { AppLink } from "./links";

/** The mounted API, every window of it starting on an hour. */
function mountedSource(onFound: () => void): BudgetDataSource {
  const source = createHttpSource({
    baseUrl: new URL(BUDGET_PATHS.mounted, window.location.origin).href,
  });
  const from = <Q extends { since?: string }>(query: Q): Q =>
    query.since === undefined
      ? query
      : { ...query, since: hourOf(query.since) };
  return {
    ...source,
    list: (query, options) => source.list(from(query), options),
    tree: (query, options) => source.tree(from(query), options),
    budget: (query, options) => source.budget(from(query), options),
    shifts: (query, options) => source.shifts(from(query), options),
    refresh: async (query) => {
      const answer = (await source.refresh?.(query)) ?? { changed: [] };
      if (answer.changed.length > 0) onFound();
      return answer;
    },
  };
}

/**
 * The whole budget history of every repository this host's runs changed, over the
 * mounted API: onebudgetspec-ui's own explorer, its commits naming the node of
 * this host that landed them.
 */
export function BudgetsPage({
  client,
  onFound,
}: {
  readonly client: TelemetryClient;
  /** Called when a look taken here found newer results. */
  readonly onFound: () => void;
}) {
  const source = useMemo(() => mountedSource(onFound), [onFound]);
  const commits = useMemo(() => createCommitNodes(client), [client]);
  return (
    <section aria-label="Budget history" className="budgets-page">
      <BudgetExplorer
        renderCommitExtra={({ sha }) => (
          <LandedBy commits={commits} sha={sha} />
        )}
        source={source}
        unitNoun="repository"
      />
    </section>
  );
}

/** The node of a run on this host that landed a commit; nothing for any other. */
function LandedBy({
  commits,
  sha,
}: {
  readonly commits: ReturnType<typeof createCommitNodes>;
  readonly sha: string;
}) {
  const landed = useCommitNode(commits, sha);
  if (landed === undefined) return null;
  return (
    <AppLink
      href={nodeBudgetsHref(landed.run, landed.node)}
      label={`Open node ${landed.node} of ${landed.run}`}
    >
      Node {landed.node} <span aria-hidden="true">→</span>
    </AppLink>
  );
}
