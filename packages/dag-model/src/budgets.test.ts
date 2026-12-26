import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import {
  commitNodesSchema,
  nodeBudgetsPageSchema,
  runBudgetsSchema,
} from "./index.js";

/** What this repository's server answered, as `tests/e2e/budgets.rs` pins it. */
const served = (name: string): Record<string, unknown> =>
  JSON.parse(
    readFileSync(
      new URL(`../../../tests/fixtures/${name}.json`, import.meta.url),
      "utf8",
    ),
  );

describe("budget records", () => {
  it("read what the server serves of a run, a node and its commits", () => {
    const run = runBudgetsSchema.parse(served("run-budgets"));
    expect(run.nodes.map(({ node, state }) => [node, state])).toEqual([
      ["ended", "unmeasured"],
      ["lands", "measured"],
    ]);
    expect(run.moved.every((row) => row.node === "lands")).toBe(true);
    const page = nodeBudgetsPageSchema.parse(served("run-node-budgets"));
    expect(page.change.rows).toHaveLength(page.change.totals.budgets);
    expect(commitNodesSchema.parse(served("commit-nodes")).commits).toEqual([
      expect.objectContaining({ run: "budget-run", node: "lands" }),
    ]);
  });

  it("refuse a row whose figure or state is not one, naming where", () => {
    const run = served("run-budgets");
    const [first] = runBudgetsSchema.parse(run).moved;
    for (const [field, value] of Object.entries({
      current: "fast",
      state: "worst",
      node: "",
      link: { label: "Report", url: "elsewhere" },
      regression: { state: "forgotten" },
    })) {
      const read = runBudgetsSchema.safeParse({
        ...run,
        moved: [{ ...first, [field]: value }],
      });
      expect(read.error?.issues[0]?.path.slice(0, 3)).toEqual([
        "moved",
        0,
        field,
      ]);
    }
  });
});
