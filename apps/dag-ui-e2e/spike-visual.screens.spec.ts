// SPIKE MOCK (spike-visual, user-words-in-briefs): captures the report's images.
// Throwaway, never lands. Run through `scripts/spike-visual-capture.sh`.
import { execFileSync } from "node:child_process";
import { join, resolve } from "node:path";
import { expect, type Page, test } from "@playwright/test";
import { runs } from "./fixture-facts";
import { SERVED_UI_URL } from "./playwright.config";

const OUT = process.env.SPIKE_OUT ?? "/tmp";

async function open(page: Page, url: string) {
  await page.goto(url);
  // llmlint: ignore[e2e_uses_accessible_selectors] the first screen marks its root for the swap only by this attribute; no role or accessible name tells it from the app, so waiting for it to leave has no accessible selector (as in gallery.screens.spec.ts).
  await expect(page.locator("[data-first-screen]")).toHaveCount(0);
  await expect(page.getByRole("tablist", { name: "DAG views" })).toBeVisible();
  await page.waitForTimeout(1500);
}

test.use({ viewport: { width: 1440, height: 900 } });

test("view switcher before (unchanged base 0.92.0 bundle)", async ({ page }) => {
  await open(page, `${SERVED_UI_URL}/?run=${runs().live}&view=graph`);
  await page.screenshot({ path: join(OUT, "view-switcher-before.png") });
});

test("view switcher after (mock)", async ({ page }) => {
  await open(page, `/?run=${runs().live}&view=graph`);
  await page.screenshot({ path: join(OUT, "view-switcher-after.png") });
});

test("launching session view (mock)", async ({ page }) => {
  await open(page, `/?run=${runs().live}&view=launching-session`);
  await expect(page.getByText("item answer")).toBeVisible();
  await page.screenshot({ path: join(OUT, "launching-session-view.png") });
});

test("no launching session (mock)", async ({ page }) => {
  await open(
    page,
    `/?run=${runs().live}&view=launching-session&spike-session=none`,
  );
  await expect(
    page.getByText("This run records no launching session."),
  ).toBeVisible();
  await page.screenshot({ path: join(OUT, "launching-session-none.png") });
});

test("CLI output (mock)", async ({ page }) => {
  const script = resolve(
    import.meta.dirname,
    "../../scripts/spike-launching-session-cli.mjs",
  );
  const text = execFileSync("node", [script], { encoding: "utf8" });
  const escaped = text.replace(/&/g, "&amp;").replace(/</g, "&lt;");
  await page.setViewportSize({ width: 1000, height: 400 });
  await page.setContent(`<body style="margin:0;background:#0d1117">
    <div id="term" style="display:inline-block;padding:20px 24px;background:#0d1117;color:#e6edf3;font:14px/1.5 'DejaVu Sans Mono',monospace">
    <div style="color:#7ee787">$ onepipeline transcript run-demo --launching-session</div>
    <pre style="margin:0;font:inherit">${escaped}</pre></div></body>`);
  await page.locator("#term").screenshot({
    path: join(OUT, "cli-launching-session.png"),
  });
});
