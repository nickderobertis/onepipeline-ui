import { expect, test } from "@playwright/test";

/**
 * A journey that fails for no reason of its own, after its page has drawn the view:
 * it waits for a heading the view never draws. Only `forced-failure.config.ts`
 * selects it — its name matches no tier's `testMatch`.
 */
test("waits for a heading the view never draws", async ({ page }) => {
  await page.goto("/");
  await expect(
    page.getByRole("heading", { name: "A heading this view never draws" }),
  ).toBeVisible({ timeout: 1_000 });
});
