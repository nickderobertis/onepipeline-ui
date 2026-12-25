// llmlint: ignore-file[code_lands_in_the_domain_that_owns_it] this repository keeps every read-API record's parser in `@onepipeline-ui/dag-model`, as the runs, channel, host, agents and human-item records are, and `docs/dag-ui.md` holds the app to declaring no schema of its own.
import type { BudgetRow, HistoryChange, HistoryList } from "@onebudgetspec/sdk";
import { z } from "zod";

/**
 * What each node's change did to its repository's budgets (`docs/contract.md`,
 * "Budgets").
 *
 * The rows, totals and settings are onebudgetspec's own documents, so their types
 * are the ones its SDK generates from its schema; the parsers here check the
 * fields a page reads and hand the document on under that type.
 * `budgets.test.ts` parses this repository's served goldens with them.
 */
export type { BudgetRow, HistoryChange };
export type BudgetTotals = HistoryList["totals"];
export type BudgetAnalysis = HistoryChange["analysis"];
export type BudgetState = BudgetRow["state"];

const text = z.string();
const name = text.min(1);
const figure = z.number().finite();
const count = z.number().int().nonnegative();
const time = z.iso.datetime({ offset: true });

const totalsShape = z.object({
  budgets: count,
  worse: count,
  fixed: count,
  accepted: count,
  better: count,
  normal: count,
  learning: count,
  unmeasured: count,
  over_limit: count,
});
const settingShape = z.object({
  value: figure,
  layer: z.enum(["flag", "environment", "project", "user", "default"]),
});
const analysisShape = z.object({
  min_noise_ratio: settingShape,
  confidence: settingShape,
  min_measurements: settingShape,
  min_measurements_after: settingShape,
  noise_floor_percent: settingShape,
});
const commitShape = z.object({
  sha: name,
  committed_at: time,
  summary: text,
  url: z.url().nullish(),
});
const linkShape = z.object({ label: text, url: z.url() });
const limitShape = z.object({ from: figure, to: figure });
const commitsShape = z.object({ commits: z.array(commitShape) });
const rowShape = z.object({
  unit: name,
  file: name,
  id: name,
  path: z.array(text),
  labels: z.array(text),
  measure_unit: text,
  direction: z.enum(["max", "min"]),
  state: z.enum([
    "worse",
    "fixed",
    "accepted",
    "better",
    "normal",
    "learning",
    "unmeasured",
  ]),
  current: figure.nullish(),
  measured_at: time.nullish(),
  reason: text.nullish(),
  link: linkShape.nullish(),
  result_link: linkShape.nullish(),
  position: figure.nullish(),
  samples: z.object({ low: figure, high: figure }).nullish(),
  baseline: z
    .object({ mean: figure, low: figure, high: figure, sd: figure })
    .nullish(),
  change: z
    .object({
      amount: figure,
      percent: figure.nullish(),
      noise_ratio: figure,
      from_zero: z.boolean(),
    })
    .nullish(),
  regression: z
    .object({
      state: z.enum(["open", "fixed", "accepted", "measured_differently"]),
      limit: limitShape.nullish(),
      closed_by: commitsShape.nullish(),
    })
    .nullish(),
  removed: z.object({ commits: commitsShape }).nullish(),
  remeasured: z.object({ commits: commitsShape.nullish() }).nullish(),
  unconfirmed: z
    .object({
      value: figure,
      measured_at: time,
      later: z.object({ mean: figure, measurements: count }),
    })
    .nullish(),
});
const changeShape = z.object({
  unit: name,
  ref: name,
  reason: text.nullish(),
  commit: commitShape.nullish(),
  analysis: analysisShape,
  state: z.enum(["measured", "pending", "unmeasured", "unavailable"]),
  totals: totalsShape,
  rows: z.array(rowShape),
  removed: z.array(
    z.object({
      file: name,
      id: name,
      measure_unit: text,
      regression: z.object({ amount: figure }),
    }),
  ),
  next_cursor: name.nullish(),
});

/**
 * One of onebudgetspec's documents: `shape` checks it and its SDK types it. A `T`
 * the shape could refuse, by a state, a layer or an absent field the SDK's schema
 * gained, is a type error here.
 */
const document = <S extends z.ZodType, T extends z.input<S>>(shape: S) =>
  z.unknown().transform((value, context): T => {
    const checked = shape.safeParse(value);
    if (!checked.success) {
      for (const issue of checked.error.issues)
        context.addIssue({
          code: "custom",
          message: issue.message,
          path: issue.path,
        });
      return z.NEVER;
    }
    // `shape` held every field a page reads; the rest is the SDK's own schema's.
    return value as T;
  });

const totalsSchema = document<typeof totalsShape, BudgetTotals>(totalsShape);
const analysisSchema = document<typeof analysisShape, BudgetAnalysis>(
  analysisShape,
);

const envelope = {
  api_version: z.literal(2),
  telemetry_schema_version: count,
  observed_at: time,
};

/** One node of a run whose change has budgets to show. */
export interface NodeBudgets {
  readonly node: string;
  readonly state: HistoryChange["state"];
  readonly reason?: string | undefined;
  /** The repository its change is in, `OWNER/NAME`. */
  readonly unit: string;
  readonly ref: string;
  readonly head?: string | undefined;
  readonly url?: string | undefined;
  readonly analysis?: BudgetAnalysis | undefined;
  readonly totals: BudgetTotals;
}
export const nodeBudgetsSchema: z.ZodType<NodeBudgets> = z.looseObject({
  node: name,
  state: z.enum(["measured", "pending", "unmeasured", "unavailable"]),
  reason: text.optional(),
  unit: name,
  ref: name,
  head: name.optional(),
  url: z.url().optional(),
  analysis: analysisSchema.optional(),
  totals: totalsSchema,
});

/** A budget a run's node changed, with that node. */
export type MovedBudget = BudgetRow & { readonly node: string };

/** `GET /api/v2/runs/{run}/budgets`. */
export interface RunBudgets {
  readonly nodes: readonly NodeBudgets[];
  readonly totals: BudgetTotals;
  /** The largest of what those nodes moved, in onebudgetspec's rank. */
  readonly moved: readonly MovedBudget[];
  readonly moved_total: number;
}
const movedShape = rowShape.extend({ node: name });
export const runBudgetsSchema: z.ZodType<RunBudgets> = z.looseObject({
  ...envelope,
  nodes: z.array(nodeBudgetsSchema),
  totals: totalsSchema,
  moved: z.array(document<typeof movedShape, MovedBudget>(movedShape)),
  moved_total: count,
});

/** `GET /api/v2/runs/{run}/nodes/{node}/budgets`: one page of a node's change. */
export const nodeBudgetsPageSchema = z.looseObject({
  ...envelope,
  node: name,
  url: z.url().optional(),
  commit: name.optional(),
  change: document<typeof changeShape, HistoryChange>(changeShape),
});
export type NodeBudgetsPage = z.infer<typeof nodeBudgetsPageSchema>;

/** `GET /api/v2/commit-nodes`: which node of which run landed each commit. */
export const commitNodesSchema = z.looseObject({
  ...envelope,
  commits: z.array(z.looseObject({ sha: name, run: name, node: name })),
});
export type CommitNodes = z.infer<typeof commitNodesSchema>;
export type CommitNode = CommitNodes["commits"][number];

/** `POST /api/v2/budgets/refresh`: the repositories a look found newer results of. */
export const budgetsRefreshedSchema = z.looseObject({ changed: z.array(name) });

/** `GET /api/v2/budgets/list`, as far as its counts. */
export const budgetCountsSchema = z.looseObject({
  totals: z.looseObject({ worse: count }),
});

/** A commit as `commit-nodes` is asked about one: its whole hash, of SHA-1 or SHA-256. */
export const WHOLE_COMMIT = /^(?:[0-9a-f]{40}|[0-9a-f]{64})$/u;

/** How many commits one `commit-nodes` request may name. */
export const COMMIT_NODES_MAX = 200;

/** The most rows one page of a node's budgets may be asked for. */
export const NODE_BUDGETS_PAGE_MAX = 500;

export const BUDGET_PATHS = {
  run: (runId: string) => `/api/v2/runs/${encodeURIComponent(runId)}/budgets`,
  node: (runId: string, nodeId: string) =>
    `/api/v2/runs/${encodeURIComponent(runId)}/nodes/${encodeURIComponent(nodeId)}/budgets`,
  commitNodes: "/api/v2/commit-nodes",
  /** onebudgetspec-ui's own routes, mounted as they are. */
  mounted: "/api/v2/budgets",
  list: "/api/v2/budgets/list",
  refresh: "/api/v2/budgets/refresh",
} as const;

/** What one page of a node's budgets is asked for. */
export interface NodeBudgetsQuery {
  readonly search?: string;
  readonly state?: readonly BudgetState[];
  readonly sort?: "change" | "name";
  readonly cursor?: string;
  readonly limit?: number;
}
