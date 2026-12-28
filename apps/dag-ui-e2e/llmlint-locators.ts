import { expect, type Locator, type Page } from "@playwright/test";
import { LINT_NODE, LINT_RUN, type LlmlintWorld } from "./llmlint-world";

/**
 * What the llmlint journeys look for on a page, by the roles, names and words a
 * reader finds it by.
 */

export const detailPanel = (page: Page): Locator =>
  page.getByRole("complementary", { name: "Item detail panel" });

/** What llmlint decided in the session a panel opened. */
export const resultOf = (page: Page): Locator =>
  page.getByRole("region", { name: "llmlint result" });

/** The transcript below it: the first turn of the session. */
export const transcriptOf = (page: Page): Locator =>
  detailPanel(page).getByRole("article", { name: /^Turn / });

/** The Rules page's explorer. */
export const rulesPage = (page: Page): Locator =>
  page.getByRole("region", { name: "llmlint history" });

export const nodeAddress = (world: LlmlintWorld): string =>
  `${world.server.origin}/?run=${LINT_RUN}&node=${LINT_NODE}`;

/** The address a session's own row gives its panel, which a reader can share. */
export const sessionAddress = (world: LlmlintWorld, historyId: string) =>
  `${nodeAddress(world)}&event=harness.${historyId}`;

/** Open one session's panel at its address, and wait for its result to be drawn. */
export async function openResult(
  page: Page,
  world: LlmlintWorld,
  historyId: string,
): Promise<Locator> {
  await page.goto(sessionAddress(world, historyId));
  const result = resultOf(page);
  await expect(result.getByRole("article", { name: "Run" })).toBeVisible();
  return result;
}

/** Where `box` stands on the page, once it is there. */
export async function boxOf(locator: Locator) {
  await expect(locator).toBeVisible();
  const box = await locator.boundingBox();
  if (box === null) throw new Error("a visible element has a box");
  return box;
}
