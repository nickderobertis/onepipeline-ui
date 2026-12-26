import type { Locator, Page } from "@playwright/test";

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
