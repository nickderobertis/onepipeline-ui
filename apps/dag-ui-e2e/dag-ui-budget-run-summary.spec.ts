import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { runBudgetsSchema } from "@onepipeline-ui/dag-model";
import { expect, type Page, test } from "@playwright/test";
import {
  cardLine,
  drawing,
  expectAsRecorded,
  rowsReading,
  budgetTile as tile,
} from "./budget-locators";
import {
  HOSTED,
  head,
  LANDED,
  LANDS,
  type Node,
  REPOSITORY,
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

const rows = (page: Page) =>
  page
    .getByRole("list", { name: "Budgets this run changed" })
    .getByRole("listitem");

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
  await world.judged();
  await page.goto(`${world.server.origin}/?run=${RUN}&view=graph`);
  const line = (node: string) => cardLine(page, node);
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
  await expect(rows(page).first()).toContainText(/^steady-3(?!\d)/u);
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
  const list = page.getByRole("list", { name: "Budgets this run changed" });
  await expect(rowsReading(list, "Worse")).toHaveCount(worse);
  await expect(rowsReading(list, "Better")).toHaveCount(better);

  const served = await fetch(
    `${world.server.origin}/api/v2/runs/${RUN}/budgets`,
  );
  const { moved } = runBudgetsSchema.parse(await served.json());
  await expectAsRecorded(list, moved);

  // Each row's baseline, value and drawing stand on one line with its change.
  for (const row of await rows(page).all()) {
    const drawn = await drawing(row).boundingBox();
    const values = await row.getByText("→").first().boundingBox();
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

test("a run says it made nothing worse, and one with more than its list holds where the rest is", async ({
  page,
}) => {
  const MOVED = 26;
  const node = (id: string, digit: string): Node => ({
    ...EARLY,
    id,
    heads: [head(digit)],
  });
  world = await startBudgetWorld("run-summary-ends", {
    repositories: [
      {
        repository: REPOSITORY,
        commits: 12,
        budgets: [{ id: "steady", mean: 100, noise: 2, count: 40 }],
        changes: [
          { ref: "work/calm", head: head("c"), at: 11 },
          {
            ref: "work/many",
            head: head("d"),
            at: 11,
            values: Object.fromEntries(
              Array.from({ length: MOVED }, (_, at) => [
                `steady-${at}`,
                130 + at,
              ]),
            ),
          },
        ],
      },
    ],
    runs: [
      { run: RUN, nodes: [node("calm", "c")] },
      { run: "budget-run-many", nodes: [node("many", "d")] },
    ],
  });
  await world.judged();
  await page.goto(`${world.server.origin}${OVERALL}`);
  await expect(tile(page)).toContainText("None worse");
  const section = page.getByRole("region", { name: "Budgets", exact: true });
  await expect(section).toContainText(
    "Every measured budget stayed in its expected range.",
  );
  await expect(rows(page)).toHaveCount(0);

  await page.goto(`${world.server.origin}/?run=budget-run-many&view=overall`);
  await expect(rows(page)).toHaveCount(3);
  await page.getByRole("button", { name: "Show 17 more" }).click();
  await expect(rows(page)).toHaveCount(20);
  await expect(section).toContainText(
    /^.*\b\d+ smaller changes are in their nodes' Budgets tabs\.$/su,
  );
  const unlisted = /(\d+) smaller changes/u.exec(
    await section.innerText(),
  )?.[1];
  const counted = /(\d+) worse/u.exec(await tile(page).innerText())?.[1];
  expect(Number(unlisted)).toBe(Number(counted) - 20);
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
  await world.judged();
  await page
    .getByRole("button", { name: "Look for newer budget results" })
    .click();
  await expect(tile(page)).toContainText(/\d+ worse/u);
  await expect(rows(page)).toHaveCount(3);
});

test("what a run did stays on screen when it cannot be read again, which is said until it can", async ({
  page,
}) => {
  world = await start("run-summary-reread");
  await world.judged();
  const settings = join(
    world.server.workspace,
    "config/onebudgetspec/config.yaml",
  );
  const working = readFileSync(settings, "utf8");
  const again = page.getByRole("button", {
    name: "Look for newer budget results",
  });
  await page.goto(`${world.server.origin}${OVERALL}`);
  await expect(rows(page)).toHaveCount(3);
  await expect(again).toBeEnabled();
  const read = await tile(page).innerText();
  const listed = await rows(page).allInnerTexts();
  await expect(page.getByText("Last look failed")).toHaveCount(0);

  writeFileSync(settings, "repositories: none of them\n");
  await again.click();
  await expect(page.getByText("Last look failed")).toBeVisible();
  await page.getByRole("button", { name: "Why the last look failed" }).focus();
  await expect(page.getByRole("tooltip")).toContainText("repositories");
  await expect(tile(page)).toHaveText(read, { useInnerText: true });
  expect(await rows(page).allInnerTexts()).toEqual(listed);

  writeFileSync(settings, working);
  await again.click();
  await expect(page.getByText("Last look failed")).toHaveCount(0);
  await expect(again).toBeEnabled();

  // A look that arrived, and the read after it that did not.
  // llmlint: ignore[e2e_not_mocked] the server refuses a look and a read for the same reasons, so only the network can lose one of the two; nothing is answered in the server's place, and the look before it and the read after it are its own.
  await page.route(
    `**/api/v2/runs/${RUN}/budgets`,
    (route) => route.abort("connectionreset"),
    { times: 1 },
  );
  await again.click();
  await expect(page.getByText("Last look failed")).toBeVisible();
  expect(await rows(page).allInnerTexts()).toEqual(listed);
  await again.click();
  await expect(page.getByText("Last look failed")).toHaveCount(0);
  await expect(tile(page)).toHaveText(read, { useInnerText: true });
  await expect(rows(page)).toHaveCount(3);
});

test.describe("on a phone", () => {
  test.use({ viewport: { width: 390, height: 844 }, hasTouch: true });

  test("a folded row says how much it changed, and a tap opens its figures", async ({
    page,
  }) => {
    world = await start("run-summary-phone");
    await world.judged();
    await page.goto(`${world.server.origin}${OVERALL}`);
    const fold = rows(page)
      .first()
      .getByRole("button", { name: /steady-3/u });
    await expect(fold).toHaveAttribute("aria-expanded", "false");
    await expect(fold).toContainText(/\+\d+(\.\d+)? s \(\+\d+%\)/u);
    await expect(fold).toContainText(/Worse · \d+(\.\d+)?σ/u);
    await fold.tap();
    await expect(drawing(rows(page).first())).toBeVisible();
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
