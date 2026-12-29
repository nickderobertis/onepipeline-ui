import { expect, type Locator, type Page } from "@playwright/test";

/**
 * What the budget journeys look for on a page, by the roles, names and words a
 * reader finds it by.
 */

/** A graph card, by its node. */
export const cardOf = (page: Page, node: string): Locator =>
  page.getByRole("article", { name: new RegExp(`^${node}: `, "u") });

/** The line on a node's card that says where its budgets stand. */
export const cardLine = (page: Page, node: string): Locator =>
  cardOf(page, node).getByRole("group", { name: `Budgets of ${node}` });

/** Overall's tile among the run's metrics. */
export const budgetTile = (page: Page): Locator =>
  page.getByRole("group", { name: "Budgets", exact: true });

/** The row of `list` about `budget`, whose name each begins with. */
export const budgetRow = (list: Locator, budget: string): Locator =>
  list
    .getByRole("listitem")
    .filter({ hasText: new RegExp(`^${budget}(?!\\d)`, "u") });

/** The rows of `list` still standing as `verdict`, which its size in σ follows. */
export const rowsReading = (
  list: Locator,
  verdict: "Worse" | "Better",
): Locator =>
  list.getByRole("listitem").filter({ hasText: new RegExp(`${verdict} · `) });

/** The budgets `rows` are about, in the order they stand. */
export const budgetsOf = async (rows: Locator): Promise<readonly string[]> =>
  (
    await rows
      .getByRole("link", { name: /: open its history$/u })
      .allTextContents()
  ).map((text) => text.trim());

/** Where a budget's value stands in its expected range, drawn. */
export const drawing = (row: Locator): Locator => row.getByRole("img");

/** A budget's value and expected range, as its document states them. */
export interface Recorded {
  readonly id: string;
  readonly state: string;
  readonly current?: number | null;
  readonly baseline?: { readonly low: number; readonly high: number } | null;
}

/** `list` draws `recorded` in its order, each with the value, range and verdict it states. */
export async function expectAsRecorded(
  list: Locator,
  recorded: readonly Recorded[],
): Promise<void> {
  const lines = list.getByRole("listitem");
  await expect(lines).toHaveCount(recorded.length);
  for (const [at, { id, state, current, baseline }] of recorded.entries()) {
    const line = lines.nth(at);
    await expect(line).toHaveAttribute("data-budget", id);
    await expect(line).toHaveAttribute("data-state", state);
    // llmlint: ignore-block[e2e_uses_accessible_selectors] the drawing is one image to a reader, its name rounded; only the shared package's `data-part` marks hold the exact numbers drawn.
    const value = drawing(line).locator('[data-part="value"]');
    const range = drawing(line).locator('[data-part="expected"]');
    // llmlint: ignore-end[e2e_uses_accessible_selectors]
    await expect(value).toHaveAttribute("data-value", String(current));
    await expect(range).toHaveAttribute("data-low", String(baseline?.low));
    await expect(range).toHaveAttribute("data-high", String(baseline?.high));
  }
}
