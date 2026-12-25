import { ChangeBudgets } from "@onebudgetspec/ui/lists";
import {
  type BudgetRow,
  type HistoryChange,
  nodeBudgetsPageSchema,
} from "@onepipeline-ui/dag-model";
import { render, screen, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { repoFile } from "../../test/repo-file";
import { changeText, momentText, sigmaText, valueText } from "./format";

/** What this repository's server answers of one node, whose rows these restate. */
const { change } = nodeBudgetsPageSchema.parse(
  JSON.parse(repoFile("tests/fixtures/run-node-budgets.json")),
);

/** A row moved from `mean` by `amount`, as a change of that size is served. */
function moved(row: BudgetRow, id: string, mean: number, amount: number) {
  return {
    ...row,
    id,
    current: mean + amount,
    change: {
      amount,
      percent: mean === 0 ? null : (amount / mean) * 100,
      noise_ratio: Math.abs(amount) * 3.3,
      kind: "result",
      began_at: "2026-08-06T21:10:25Z",
      from_zero: mean === 0,
    },
  } satisfies BudgetRow;
}

describe("a budget's figures", () => {
  it("read as onebudgetspec-ui's own components write them", () => {
    const [first] = change.rows;
    if (first === undefined) throw new Error("the golden holds no row");
    const rows = [
      ...change.rows,
      ...[
        [0, 3],
        [12.34, -0.004],
        [1500, 0.2],
        [1_234_567, 98_765],
        [-4.5, 45],
        [0.012, 0.0004],
      ].map(([mean = 0, amount = 0], index) =>
        moved(first, `size-${index}`, mean, amount),
      ),
    ];
    const document: HistoryChange = { ...change, rows };
    const { container } = render(<ChangeBudgets change={document} />);
    expect(rows.length).toBeGreaterThan(12);
    for (const row of rows) {
      const drawn = container.querySelector(`[data-id="${row.id}"]`);
      const change = changeText(row);
      if (change !== undefined) expect(drawn).toHaveTextContent(change);
      if (row.current != null)
        expect(drawn).toHaveTextContent(
          valueText(row.current, row.measure_unit),
        );
      if (row.measured_at)
        expect(drawn).toHaveTextContent(momentText(row.measured_at));
      if (row.change)
        expect(drawn).toHaveTextContent(sigmaText(row.change.noise_ratio));
    }
    expect(within(container).getAllByRole("list")).not.toHaveLength(0);
    expect(screen.getByText(/From 0 to 3.00/u)).toBeInTheDocument();
  });
});
