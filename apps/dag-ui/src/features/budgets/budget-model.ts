import type {
  BudgetAnalysis,
  BudgetRow,
  NodeBudgets,
  RunBudgets,
} from "@onepipeline-ui/dag-model";
import type { NodeView } from "../../lib/run-model";
import { countsText } from "./format";

type Commit = NonNullable<BudgetRow["suspects"]>["commits"][number];

/** What a card grows by to hold its budget line: 20 px of line, 2 px above it. */
export const CARD_LINE_HEIGHT = 22;

/** What a change that is not a measured one reads, in the contract's words. */
export const STATE_WORDS: Readonly<
  Record<Exclude<NodeBudgets["state"], "measured">, string>
> = {
  pending: "Budgets come with CI",
  unmeasured: "Not measured",
  unavailable: "Budgets unavailable",
};

/** A node's budgets as the accessible list of nodes reads them after its status. */
export function nodeBudgetsText(budgets: NodeBudgets | undefined): string {
  if (budgets === undefined) return "";
  return budgets.state === "measured"
    ? ` — budgets: ${countsText(budgets.totals)}`
    : ` — ${STATE_WORDS[budgets.state]}`;
}

/** What a node did to one budget, and what became of it since. */
export interface Verdict {
  readonly word: string;
  /** The commit that ended what the node made worse. */
  readonly commit?: Commit;
}

/**
 * The words for one row, read off onebudgetspec's own following of it.
 *
 * A normal row may carry a fix or a redefinition older than the node's change, so
 * a later commit is this change's only where the row still carries the change it
 * ended, or says it was waiting on it.
 */
export function verdictOf(row: BudgetRow): Verdict {
  const { change, regression, removed, remeasured } = row;
  const closing = regression?.closed_by?.commits[0];
  const made = change !== undefined && change !== null;
  switch (row.state) {
    case "worse":
      return { word: "Worse" };
    case "better":
      return { word: "Better" };
    case "learning":
      return { word: "Learning" };
    case "unmeasured":
      return { word: "Not measured" };
    case "fixed":
      return ended("Worse, since fixed", closing);
    case "accepted":
      return ended(made ? "Worse, accepted" : "Accepted", closing);
    case "normal":
      if (made && removed)
        return ended("Worse, then removed", removed.commits.commits[0]);
      if (remeasured && (made || regression?.state === "measured_differently"))
        return ended(
          "Worse, then measured differently",
          remeasured.commits?.commits[0],
        );
      return { word: "Normal" };
  }
}

function ended(word: string, commit: Commit | undefined): Verdict {
  return commit === undefined ? { word } : { word, commit };
}

/** Whether a row has something to tell beyond standing in its expected range. */
export function isTold(row: BudgetRow): boolean {
  if (row.state === "learning" || row.state === "unmeasured") return false;
  return verdictOf(row).word !== "Normal" || Boolean(row.unconfirmed);
}

/** A row's identity among one node's or one run's. */
export const rowKey = (row: BudgetRow & { readonly node?: string }) =>
  [row.node, row.unit, row.file, row.id].join("\n");

/** Each distinct set of settings `nodes` were judged by. */
export function analysesOf(
  nodes: readonly NodeBudgets[],
): readonly BudgetAnalysis[] {
  const distinct = new Map<string, BudgetAnalysis>();
  for (const { analysis } of nodes)
    if (analysis !== undefined)
      distinct.set(JSON.stringify(analysis), analysis);
  return [...distinct.values()];
}

/** The GitHub repository an address is in. */
function repositoryOf(address: string | undefined): string | undefined {
  if (address === undefined || !URL.canParse(address)) return undefined;
  const { hostname, pathname } = new URL(address);
  const [, owner, name] = pathname.split("/");
  return hostname === "github.com" && owner && name
    ? `${owner}/${name}`
    : undefined;
}

/**
 * The repositories a run's nodes changed: those whose budgets are shown, and those
 * its publications name, whose first result nothing has found yet.
 */
export function repositoriesOf(
  nodes: readonly NodeView[],
  run: RunBudgets | undefined,
): readonly string[] {
  const found = new Map<string, string>();
  for (const { unit } of run?.nodes ?? []) found.set(unit.toLowerCase(), unit);
  for (const { detail } of nodes) {
    const unit =
      repositoryOf(detail?.publication?.pr_url) ??
      repositoryOf(detail?.publication?.commit_url);
    if (unit !== undefined && !found.has(unit.toLowerCase()))
      found.set(unit.toLowerCase(), unit);
  }
  return [...found.values()];
}

/**
 * What of a run decides when its budgets are due: each published node's
 * publication and checks, and whether it still runs.
 */
export function publicationsOf(nodes: readonly NodeView[]): string {
  return JSON.stringify(
    nodes.flatMap(({ id, status, detail }) =>
      detail?.publication === undefined
        ? []
        : [
            [
              id,
              status === "running",
              detail.publication,
              (detail.verification.checks ?? []).map((check) => [
                check.name,
                check.status,
                check.conclusion ?? null,
              ]),
            ],
          ],
    ),
  );
}
