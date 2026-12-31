import { expect, type Page, test } from "@playwright/test";
import { z } from "zod";
import { type FixtureServer, startFixtureServer } from "./fixture-server";

/**
 * A server lost and found again under pages left open: each said once in a toast
 * that leaves like the app's others, a standing word beside the update control for
 * as long as the server is away, and neither in the page's body. The server is the
 * real `onepipeline-api serve`, really stopped and really started again.
 */

const factsSchema = z.object({
  run: z.string().min(1),
  node: z.string().min(1),
});

/** How long a toast stays when nothing holds it, in milliseconds. */
const TOAST_MS = 15_000;
const LOST = "Lost the server.";
const BACK =
  "Connected again. The server had restarted, so the whole view was loaded again.";

let server: FixtureServer;
let facts: z.infer<typeof factsSchema>;

test.beforeEach(async () => {
  server = await startFixtureServer("connection", ["--event-order-corpus"]);
  facts = factsSchema.parse(server.facts);
});

test.afterEach(async () => {
  await server.stop();
});

const toast = (page: Page) => page.getByRole("region", { name: "Connection" });
const standing = (page: Page) =>
  page.getByRole("status").filter({ hasText: /^Offline/ });

/**
 * Every connection message the page shows from here on, as it is shown: how many
 * times each came up in the toast, and any that stood anywhere else.
 */
async function recordMessages(page: Page) {
  await page.addInitScript(
    ([lost, back]) => {
      const seen = { shown: [] as string[], elsewhere: [] as string[] };
      Object.assign(window, { __connection: seen });
      let last = "";
      new MutationObserver(() => {
        // llmlint: ignore-block[e2e_uses_accessible_selectors] a locator can only ask what is on the page now; a message that came and went, or stood in the page's body for a moment, has to be noticed by an observer inside the page as it appears.
        const region = document.querySelector('[aria-label="Connection"]');
        const said = region?.querySelector("p")?.textContent ?? "";
        if (said !== "" && said !== last) seen.shown.push(said);
        last = said;
        for (const element of document.querySelectorAll("main, main *"))
          if (
            element.closest('[aria-label="Connection"]') === null &&
            [...element.childNodes].some(
              (node) =>
                node.nodeType === Node.TEXT_NODE &&
                (node.textContent?.includes(lost) === true ||
                  node.textContent?.includes(back) === true),
            )
          )
            seen.elsewhere.push(element.textContent ?? "");
        // llmlint: ignore-end[e2e_uses_accessible_selectors]
      }).observe(document, {
        subtree: true,
        childList: true,
        characterData: true,
      });
    },
    ["Lost the server", "Connected again"] as const,
  );
  return async () =>
    z
      .object({ shown: z.array(z.string()), elsewhere: z.array(z.string()) })
      .parse(await page.evaluate(() => Reflect.get(window, "__connection")));
}

for (const [name, address] of [
  ["run", () => `/?run=${facts.run}&node=${facts.node}`],
  ["action items", () => "/human-items"],
  ["rules", () => "/rules"],
] as const)
  test(`on the ${name} page a lost server and its return are each one toast, and the outage stands beside the update control`, async ({
    page,
  }) => {
    await page.clock.install();
    const messages = await recordMessages(page);
    const live = page.waitForResponse((response) =>
      response.url().includes("/api/v2/events?subscription="),
    );
    await page.goto(`${server.origin}${address()}`);
    await live;
    await expect(standing(page)).toHaveCount(0);

    // Lost: said in a toast, which stays while it is pointed at.
    await server.stopServing();
    await expect(toast(page).getByRole("alert")).toContainText(LOST);
    await expect(standing(page)).toBeVisible();
    await expect(standing(page).getByRole("time")).toBeVisible();
    await toast(page).hover();
    await page.clock.runFor(TOAST_MS + 5_000);
    await expect(toast(page)).toBeVisible();
    // Let go, it leaves by itself, and the standing word is still there.
    await page.mouse.move(1, 1);
    await expect(toast(page)).toHaveCount(0);
    await page.clock.runFor(TOAST_MS);
    await expect(standing(page)).toBeVisible();
    await expect(toast(page)).toHaveCount(0);

    // Back: said once, in the same place, and the standing word is gone.
    await server.serveRebuilt();
    await expect(toast(page).getByRole("status")).toHaveText(BACK);
    await expect(standing(page)).toHaveCount(0);
    // Focus holds it as the pointer does, and its own control closes it.
    const close = toast(page).getByRole("button", { name: "Close" });
    await close.focus();
    await page.clock.runFor(TOAST_MS + 5_000);
    await expect(toast(page)).toBeVisible();
    await close.press("Enter");
    await expect(toast(page)).toHaveCount(0);

    const { shown, elsewhere } = await messages();
    expect(shown).toHaveLength(2);
    expect(shown[0]).toContain(LOST);
    expect(shown[1]).toBe(BACK);
    expect(elsewhere).toEqual([]);

    // Again, the other way about: the loss closed by hand, the return left alone.
    await server.stopServing();
    await expect(toast(page).getByRole("alert")).toContainText(LOST);
    await toast(page).getByRole("button", { name: "Close" }).click();
    await expect(toast(page)).toHaveCount(0);
    await expect(standing(page)).toBeVisible();
    await server.serveRebuilt();
    await expect(toast(page).getByRole("status")).toHaveText(BACK);
    await page.mouse.move(1, 1);
    await page.clock.runFor(TOAST_MS + 1_000);
    await expect(toast(page)).toHaveCount(0);
    await expect(standing(page)).toHaveCount(0);
  });
