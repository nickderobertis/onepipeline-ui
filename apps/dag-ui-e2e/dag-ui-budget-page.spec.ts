import { expect, type Page, test } from "@playwright/test";
import { budgetRow } from "./budget-locators";
import { LANDED, LANDS, type Repository, RUN, STORY } from "./budget-story";
import { type BudgetWorld, startBudgetWorld } from "./budget-world";

/**
 * The budgets page journey: the whole history of every repository this host's
 * runs changed, opened from the sidebar.
 */

let world: BudgetWorld | undefined;

test.afterEach(async () => {
  await world?.server.stop();
  world = undefined;
});

const WEB = "acme/web";

/** Two repositories runs changed, and one that measures budgets nobody here touched. */
const start = (name: string) =>
  startBudgetWorld(name, {
    repositories: [
      STORY,
      {
        repository: WEB,
        commits: 40,
        budgets: [
          {
            id: "page-weight",
            mean: 300,
            noise: 3,
            unit: "ms",
            events: [{ shift: { at: 20, by: 12 } }],
          },
          { id: "quiet", mean: 100, noise: 2, count: 5 },
        ],
      },
      {
        repository: "acme/untouched",
        commits: 30,
        budgets: [{ id: "elsewhere", mean: 100, noise: 2 }],
      },
    ],
    runs: [
      { run: RUN, nodes: [LANDED] },
      {
        run: "web-run",
        nodes: [
          {
            id: "web",
            repository: `github.com/${WEB}`,
            heads: ["b".repeat(40)],
            settled: true,
            checked: true,
          },
        ],
      },
    ],
  });

const history = (page: Page) =>
  page.getByRole("region", { name: "Budget history" });

test("the sidebar opens every changed repository's budgets, each view at its own address", async ({
  page,
}) => {
  world = await start("page");
  await page.goto(`${world.server.origin}/?run=${RUN}&view=graph`);
  const entry = page.getByRole("button", { name: /^Budgets/u });
  await expect(entry).toContainText(/\d/u);
  const badge = Number(/\d+/u.exec(await entry.innerText())?.[0]);
  await entry.click();
  await expect(page).toHaveURL(/\/budgets$/u);

  // The repositories this host's runs changed, and no other.
  const nav = page.getByRole("navigation", {
    name: "Budget history navigation",
  });
  await expect(nav.getByRole("link", { name: /acme\/app/u })).toBeVisible();
  await expect(nav.getByRole("link", { name: /acme\/web/u })).toBeVisible();
  await expect(nav.getByRole("link", { name: /untouched/u })).toHaveCount(0);

  // The number beside the name is the page's own list of what is worse.
  const open = history(page).getByRole("region", { name: /Open regressions/u });
  await expect(open.getByRole("listitem")).toHaveCount(badge);
  await expect(
    open.getByRole("listitem").filter({ hasText: /worse · /u }),
  ).toHaveCount(badge);
  await expect(budgetRow(open, "page-weight")).toHaveCount(1);
  await expect(budgetRow(open, "weather")).toHaveCount(1);

  // The number is of now, whatever dates the page shows.
  await history(page).getByRole("combobox").last().selectOption({ index: 0 });
  await expect(entry).toContainText(String(badge));

  // A repository, then one budget, each at an address that opens it again.
  await nav.getByRole("link", { name: /acme\/app/u }).click();
  await expect(page).toHaveURL(/\/budgets#\/unit\/acme%2Fapp$/u);
  await history(page)
    .getByRole("link", { name: "still-worse", exact: true })
    .first()
    .click();
  await expect(page).toHaveURL(
    /\/budgets#\/budget\/acme%2Fapp\/budgets\.yaml\/still-worse$/u,
  );
  await page.reload();
  await expect(
    history(page).getByRole("heading", { name: "still-worse" }),
  ).toBeVisible();

  // Its baseline is drawn in the two steps it stood at, and the commit suspected
  // of the second is marked between them.
  // llmlint: ignore-block[e2e_uses_accessible_selectors] where the chart's steps and its mark stand is the property under test, and only the shared package's `data-part` says which mark is which: the chart is one image to a reader.
  const steps = history(page).locator('[data-part="step"]');
  await expect(steps).toHaveCount(2);
  const [before, after] = await steps.evaluateAll((elements) =>
    elements.map((element) => element.getBoundingClientRect().toJSON()),
  );
  // Slower is higher up the chart.
  expect(after.top).toBeLessThan(before.top);
  const mark = await history(page)
    .locator('[data-part="suspect"]')
    .first()
    .boundingBox();
  if (mark === null) throw new Error("no suspected commit is marked");
  expect(mark.x + mark.width).toBeGreaterThan(before.right - 1);
  expect(mark.x).toBeLessThan(after.left + after.width / 2);
  // llmlint: ignore-end[e2e_uses_accessible_selectors]
  await expect(history(page)).toContainText(`commit ${LANDS}`);

  await page.goBack();
  await expect(page).toHaveURL(/#\/unit\/acme%2Fapp$/u);
  await expect(
    history(page).getByRole("heading", { name: "acme/app", level: 1 }),
  ).toBeVisible();
});

test("a repository whose results cannot be read is said on the page, with why", async ({
  page,
}) => {
  world = await start("page-down");
  world.reachable(false);
  await page.goto(`${world.server.origin}/budgets`);
  await expect(history(page)).toContainText("cannot be reached");
  // The look reads for the first time what the page could not, so it finds nothing
  // changed; the page reads again what had failed all the same.
  world.reachable(true);
  await history(page)
    .getByRole("button", { name: "Look for newer results" })
    .click();
  await expect(budgetRow(history(page), "still-worse").first()).toBeVisible();
});

test("the number beside the page's name follows what a look finds, on a run and on the page", async ({
  page,
}) => {
  // Each repository's base has yet to fix one regression it holds open.
  const web: Repository = {
    repository: WEB,
    commits: 40,
    budgets: [
      {
        id: "page-weight",
        mean: 300,
        noise: 3,
        events: [{ shift: { at: 20, by: 12 } }, { fix: { at: 32 } }],
      },
    ],
  };
  const served = await startBudgetWorld(
    "page-count",
    {
      repositories: [
        { ...STORY, landed: LANDS + 5 },
        { ...web, landed: 30 },
      ],
      runs: [
        { run: RUN, nodes: [LANDED] },
        {
          run: "web-run",
          nodes: [{ ...LANDED, repository: `github.com/${WEB}` }],
        },
      ],
    },
    { quietSeconds: 1 },
  );
  world = served;
  // The server's own quiet time, in which a second look finds what the first did.
  const quietPasses = () => page.waitForTimeout(1_100);
  const entry = page.getByRole("button", { name: /^Budgets/u });
  const count = async () => Number(/\d+/u.exec(await entry.innerText())?.[0]);
  const again = page.getByRole("button", {
    name: "Look for newer budget results",
  });

  await page.goto(`${served.server.origin}/?run=${RUN}&view=overall`);
  await expect(entry).toContainText(/\d/u);
  await expect(again).toBeEnabled();
  const opened = await count();
  served.write({ repositories: [STORY] });
  await quietPasses();
  expect(await count()).toBe(opened);
  await again.click();
  await expect.poll(count).toBeLessThan(opened);
  const left = await count();

  await entry.click();
  const open = history(page).getByRole("region", { name: /Open regressions/u });
  await expect(open.getByRole("listitem")).toHaveCount(left);
  await expect(budgetRow(open, "page-weight")).toHaveCount(1);
  // Named by the page itself, and only while no look is out.
  const onPage = history(page).getByRole("button", {
    name: "Look for newer results",
  });
  await expect(onPage).toBeEnabled();
  served.write({ repositories: [web] });
  await quietPasses();
  await onPage.click();
  await expect(budgetRow(open, "page-weight")).toHaveCount(0);
  await expect.poll(count).toBe(left - 1);
  await expect(open.getByRole("listitem")).toHaveCount(left - 1);
});

test("no row reaches past its card beside the sidebar", async ({ page }) => {
  world = await start("page-width");
  await page.goto(`${world.server.origin}/budgets`);
  const rows = history(page)
    .getByRole("listitem")
    .filter({ has: page.getByRole("img") });
  for (const width of [1440, 1024, 800]) {
    await page.setViewportSize({ width, height: 900 });
    await expect(rows.first()).toBeVisible();
    const past = await rows.evaluateAll(
      (elements) =>
        elements.filter((element) => element.scrollWidth > element.clientWidth)
          .length,
    );
    expect(past, `rows cut at ${width}px`).toBe(0);
  }
});

test.describe("on a phone", () => {
  test.use({ viewport: { width: 390, height: 844 }, hasTouch: true });

  test("a folded row says how much it changed, and opens its history by touch", async ({
    page,
  }) => {
    world = await start("page-phone");
    await page.goto(`${world.server.origin}/budgets`);
    const row = budgetRow(history(page), "still-worse").first();
    const fold = row.getByRole("button", { name: /still-worse/u });
    await expect(fold).toContainText(/\+\d+\.\d ms \(\+\d+%\)/u);
    await expect(fold).toContainText(/worse · \d+\.\dσ/u);
    // The explorer's page can settle by a row's height between the touch and its click,
    // which then opens the row above; a reader taps the one they meant again.
    await expect(async () => {
      if ((await fold.getAttribute("aria-expanded")) !== "true")
        await fold.tap();
      await expect(fold).toHaveAttribute("aria-expanded", "true", {
        timeout: 1_000,
      });
    }).toPass();
    await row.getByRole("link", { name: "Open history" }).tap();
    await expect(
      history(page).getByRole("heading", { name: "still-worse" }),
    ).toBeVisible();
    const overflow = await page.evaluate(
      () => document.documentElement.scrollWidth - window.innerWidth,
    );
    expect(overflow).toBeLessThanOrEqual(0);
    await history(page).getByRole("button", { name: "Menu" }).tap();
    await expect(
      page.getByRole("navigation", { name: "Budget history navigation" }),
    ).toBeVisible();
  });
});
