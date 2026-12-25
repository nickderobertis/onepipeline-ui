import { expect, type Page, test } from "@playwright/test";
import {
  HOSTED,
  head,
  LANDED,
  LANDS,
  type Node,
  RUN,
  STORY,
} from "./budget-story";
import { type BudgetWorld, startBudgetWorld } from "./budget-world";

/**
 * The budget run summary journey: what a run did to budgets, as one tile and one
 * ranked list on Overall.
 */

let world: BudgetWorld | undefined;

test.afterEach(async () => {
  await world?.server.stop();
  world = undefined;
});

const OVERALL = `/?run=${RUN}&view=overall`;
/** A change of its own beside the story's: one budget far worse, one better. */
const EARLY: Node = {
  id: "early",
  repository: HOSTED,
  heads: [head("b")],
  settled: true,
  checked: true,
};

const start = (name: string) =>
  startBudgetWorld(name, {
    repositories: [
      {
        ...STORY,
        changes: [
          ...(STORY.changes ?? []),
          {
            ref: "work/early",
            head: head("b"),
            at: LANDS - 1,
            values: { "steady-3": 200, "steady-4": 60 },
          },
        ],
      },
    ],
    runs: [{ run: RUN, nodes: [LANDED, EARLY] }],
  });

const tile = (page: Page) => page.getByRole("group", { name: "Budgets" });
const rows = (page: Page) =>
  page.getByRole("list", { name: "Budgets this run changed" }).locator("> li");

/** The size in σ each row says, in the order they stand. */
async function sizes(page: Page): Promise<readonly number[]> {
  const texts = await rows(page).allInnerTexts();
  return texts.map((text) =>
    Number(/([\d.,]+)σ/u.exec(text)?.[1]?.replace(",", "")),
  );
}

test("a run's tile and its ranked list say what its nodes did to budgets", async ({
  page,
}) => {
  world = await start("run-summary");
  await page.goto(`${world.server.origin}/?run=${RUN}&view=graph`);
  const line = (node: string) =>
    page
      .getByRole("article", { name: new RegExp(`^${node}: `, "u") })
      .locator(".node-budgets");
  await expect(line("lands")).toContainText("3 worse, 1 better");
  const early = /(\d+) worse, (\d+) better/u.exec(
    await line("early").innerText(),
  );
  const worse = 3 + Number(early?.[1]);
  const better = 1 + Number(early?.[2]);

  await page.goto(`${world.server.origin}${OVERALL}`);
  await expect(tile(page)).toContainText(`${worse} worse, ${better} better`);

  // The three largest, and the rest counted until they are asked for.
  await expect(rows(page)).toHaveCount(3);
  await expect(rows(page).first()).toHaveAttribute("data-budget", "steady-3");
  await expect(rows(page).first()).toContainText(
    /\d+(\.\d+)? s\s*→\s*(to\s*)?200 s/u,
  );
  await expect(rows(page).first()).toContainText(/\+\d+(\.\d+)? s \(\+\d+%\)/u);
  await expect(rows(page).first()).toContainText(/Worse · \d+(\.\d+)?σ/u);
  const more = page.getByRole("button", { name: /^Show \d+ more$/u });
  const rest = Number(/\d+/u.exec(await more.innerText())?.[0]);
  const top = await sizes(page);
  await more.click();
  await expect(rows(page)).toHaveCount(3 + rest);
  await expect(more).toHaveCount(0);
  const all = await sizes(page);
  expect(all.slice(0, 3)).toEqual(top);
  expect(all).toEqual([...all].sort((left, right) => right - left));
  // The list counts as worse exactly what the tile does.
  const listed = await rows(page).evaluateAll((elements) =>
    elements.map((element) => element.getAttribute("data-state")),
  );
  expect(listed.filter((state) => state === "worse")).toHaveLength(worse);
  expect(listed.filter((state) => state === "better")).toHaveLength(better);

  // Each row's baseline, value and drawing stand on one line with its change.
  for (const row of await rows(page).all()) {
    const drawn = await row.locator(".obs-range-strip").boundingBox();
    const values = await row.locator(".budget-values").boundingBox();
    if (drawn === null || values === null) throw new Error("a row not drawn");
    expect(values.x + values.width).toBeLessThanOrEqual(drawn.x);
    expect(values.y).toBeLessThan(drawn.y + drawn.height);
    expect(drawn.y).toBeLessThan(values.y + values.height);
  }

  // Each names its node, which opens at its own budgets.
  await rows(page)
    .first()
    .getByRole("link", { name: "Open node early" })
    .click();
  await expect(page).toHaveURL(/node=early/u);
  await expect(page.getByRole("tab", { name: /^Budgets/u })).toHaveAttribute(
    "aria-selected",
    "true",
  );
  await page.goBack();
  await rows(page)
    .filter({ hasText: "still-worse" })
    .or(page.getByRole("button", { name: /^Show \d+ more$/u }))
    .first()
    .waitFor();
});

test("a run whose budgets cannot be read says so, and shows them once they can", async ({
  page,
}) => {
  world = await start("run-summary-down");
  world.reachable(false);
  await page.goto(`${world.server.origin}${OVERALL}`);
  await expect(tile(page)).toContainText("Budgets unavailable");
  await expect(rows(page)).toHaveCount(0);
  world.reachable(true);
  await page
    .getByRole("button", { name: "Look for newer budget results" })
    .click();
  await expect(tile(page)).toContainText(/\d+ worse/u);
  await expect(rows(page)).toHaveCount(3);
});

test.describe("on a phone", () => {
  test.use({ viewport: { width: 390, height: 844 }, hasTouch: true });

  test("a folded row says how much it changed, and a tap opens its figures", async ({
    page,
  }) => {
    world = await start("run-summary-phone");
    await page.goto(`${world.server.origin}${OVERALL}`);
    const fold = rows(page)
      .first()
      .getByRole("button", { name: /steady-3/u });
    await expect(fold).toHaveAttribute("aria-expanded", "false");
    await expect(fold).toContainText(/\+\d+(\.\d+)? s \(\+\d+%\)/u);
    await expect(fold).toContainText(/Worse · \d+(\.\d+)?σ/u);
    await fold.tap();
    await expect(rows(page).first().locator(".obs-range-strip")).toBeVisible();
    await expect(rows(page).first()).toContainText("200 s");
    // Nothing reaches past the screen's edge.
    const overflow = await page.evaluate(
      () => document.documentElement.scrollWidth - window.innerWidth,
    );
    expect(overflow).toBeLessThanOrEqual(0);
    await rows(page)
      .first()
      .getByRole("link", { name: "Open node early" })
      .tap();
    await expect(page).toHaveURL(/node=early/u);
  });
});
