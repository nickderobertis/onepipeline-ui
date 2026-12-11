// SPIKE (spike-visual, discarded after the plan's run): photographs a node's Task
// tab so the design document can show it before and after it lists the plan task's
// required skills — linked to the SKILL.md each worker received, one unlinked with
// its reason, and one labelled with the dispatch it belongs to. Not part of the gallery: run it alone with
//   SHOTS_OUT=shots/local/task-skills just dag-ui-screens apps/dag-ui-e2e/task-skills.screens.spec.ts
import { mkdirSync } from "node:fs";
import { join, resolve } from "node:path";
import { expect, test } from "@playwright/test";
import { CAPTURE_INSTANT_MS } from "./capture-clock";
import { runs } from "./fixture-facts";

const out = resolve(process.env.SHOTS_OUT ?? "shots/local/task-skills");

test.use({ viewport: { width: 1440, height: 900 } });

for (const node of ["dashboard", "foundation", "publish", "local-direct"]) {
  test(`captures ${node}'s Task tab`, async ({ page }) => {
    mkdirSync(out, { recursive: true });
    await page.clock.setFixedTime(CAPTURE_INSTANT_MS);
    await page.goto(`/?run=${runs().live}&node=${node}`);
    await expect(page.locator("[data-first-screen]")).toHaveCount(0);
    await page.getByRole("tab", { name: "Task", exact: true }).click();
    const panel = page.getByRole("tabpanel", { name: "Task", exact: true });
    await expect(panel.getByText("Graph overrides")).toBeVisible();
    await page.waitForTimeout(2000);
    await page.screenshot({
      path: join(out, `task-tab-${node}.png`),
      animations: "disabled",
    });
  });
}
