import {
  type BudgetDataSource,
  createHttpSource,
} from "@onebudgetspec/ui/data";
import { BudgetExplorer } from "@onebudgetspec/ui/explorer";
import { BUDGET_PATHS } from "@onepipeline-ui/dag-model";
import type { TelemetryClient } from "@onepipeline-ui/telemetry-client";
import { useMemo } from "react";
import { AppLink } from "../../lib/AppLink";
import { nodeBudgetsHref } from "../../lib/budgetsRoute";
import { hourOf } from "./budget-window";
import { createCommitNodes, useCommitNode } from "./commit-nodes";

/**
 * The mounted API, every window of it starting on an hour. The explorer reads
 * again only the repositories a look says changed, so a look that worked after a
 * read that did not says what it looked at changed.
 */
function mountedSource(onFound: () => void): BudgetDataSource {
  const source = createHttpSource({
    baseUrl: new URL(BUDGET_PATHS.mounted, window.location.origin).href,
  });
  const from = <Q extends { since?: string }>(query: Q): Q =>
    query.since === undefined
      ? query
      : { ...query, since: hourOf(query.since) };
  let failed = false;
  const read = async <T,>(answer: Promise<T>): Promise<T> => {
    try {
      return await answer;
    } catch (error) {
      // A read the page itself gave up on is no failure of the host's.
      failed ||= !(error instanceof Error && error.name === "AbortError");
      throw error;
    }
  };
  return {
    ...source,
    list: (query, options) => read(source.list(from(query), options)),
    tree: (query, options) => read(source.tree(from(query), options)),
    budget: (query, options) => read(source.budget(from(query), options)),
    shifts: (query, options) => read(source.shifts(from(query), options)),
    refresh: async (query) => {
      const answer = (await source.refresh?.(query)) ?? { changed: [] };
      if (answer.changed.length > 0) onFound();
      if (!failed) return answer;
      failed = false;
      return {
        ...answer,
        // With no repository known yet, any name asks for all of them again.
        changed: [...answer.changed, ...(query?.units ?? ["every repository"])],
      };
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
