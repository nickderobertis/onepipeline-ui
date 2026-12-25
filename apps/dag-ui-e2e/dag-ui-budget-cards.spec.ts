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
 * The budget card journey: what each node's change did to its repository's
 * budgets, in one line under its graph card.
 */

let world: BudgetWorld | undefined;

test.afterEach(async () => {
  await world?.server.stop();
  world = undefined;
});

const card = (page: Page, node: string) =>
  page.getByRole("article", { name: new RegExp(`^${node}: `, "u") });
const line = (page: Page, node: string) =>
  card(page, node).locator(".node-budgets");

test("a card says where its node's budgets stand, in a line its height holds", async ({
  page,
}) => {
  const published = { repository: HOSTED, settled: true, checked: true };
  const nodes: readonly Node[] = [
    { ...published, id: "measured", heads: [head("b")] },
    { ...published, id: "working", heads: [head("c")], settled: false },
    { ...published, id: "checking", heads: [head("d")], checked: false },
    { ...published, id: "ended", heads: [head("e")] },
    // A repository that never saved a result, and a node that changed nothing.
    {
      ...published,
      id: "no-results-there",
      repository: "github.com/acme/docs",
      heads: [head("f")],
    },
    { id: "thinking", settled: true },
  ];
  world = await startBudgetWorld("cards", {
    repositories: [
      {
        ...STORY,
        landed: LANDS,
        changes: [
          {
            ref: "work/measured",
            head: head("b"),
            at: LANDS - 1,
            values: { "steady-3": 160, "steady-4": 160, "steady-5": 60 },
          },
        ],
      },
    ],
    runs: [{ run: RUN, nodes }],
  });
  await page.goto(`${world.server.origin}/?run=${RUN}&view=graph`);

  await expect(line(page, "measured")).toHaveText(
    /^▲ 2 worse, 1 better, \d+ normal$/u,
  );
  await expect(line(page, "working")).toHaveText("Budgets come with CI");
  await expect(line(page, "checking")).toHaveText("Budgets come with CI");
  await expect(line(page, "ended")).toContainText("Not measured");
  await expect(card(page, "thinking")).toBeVisible();
  await expect(line(page, "thinking")).toHaveCount(0);
  await expect(line(page, "no-results-there")).toHaveCount(0);

  // The keyboard's list of nodes says the same.
  const listed = page.getByRole("list", { name: "DAG nodes" });
  await expect(
    listed.getByRole("button", { name: /^measured: .*budgets: 2 worse/u }),
  ).toHaveCount(1);
  await expect(
    listed.getByRole("button", { name: /^thinking: \S+$/u }),
  ).toHaveCount(1);

  // Only the arrow is in Worse's colour.
  const colours = await line(page, "measured").evaluate((element) => {
    const arrow = element.querySelector(".obs-glyph-worse");
    const words = element.querySelector(".budget-counts");
    const title = element.closest("article")?.querySelector("strong");
    if (arrow === null || words === null || title == null)
      throw new Error("the card's line holds no arrow and words");
    return {
      arrow: getComputedStyle(arrow).color,
      words: getComputedStyle(words).color,
      title: getComputedStyle(title).color,
    };
  });
  expect(colours.words).toBe(colours.title);
  expect(colours.arrow).not.toBe(colours.words);

  // Every card is stacked in one column, and none reaches the next, nor does a
  // card's line reach out of its card.
  const boxes = await page
    .locator(".react-flow__node")
    .evaluateAll((elements) =>
      elements
        .map((element) => {
          const box = element.getBoundingClientRect();
          const own = element.querySelector(".node-budgets");
          return {
            top: box.top,
            bottom: box.bottom,
            line: own?.getBoundingClientRect().bottom ?? box.top,
          };
        })
        .sort((left, right) => left.top - right.top),
    );
  expect(boxes).toHaveLength(nodes.length);
  for (const [index, box] of boxes.entries()) {
    expect(box.line).toBeLessThanOrEqual(box.bottom);
    const next = boxes[index + 1];
    if (next !== undefined) expect(box.bottom).toBeLessThan(next.top);
  }

  // The reason and the last look open by keyboard focus and by a press, and
  // neither opens the node.
  const why = line(page, "ended").getByRole("button");
  await why.focus();
  const tooltip = line(page, "ended").getByRole("tooltip");
  await expect(tooltip).toContainText(`no result for ${head("e")} yet`);
  await expect(tooltip).toContainText("Last looked");
  await page.keyboard.press("Escape");
  await expect(tooltip).toHaveCount(0);
  await why.click();
  await expect(tooltip).toBeVisible();
  expect(new URL(page.url()).searchParams.get("node")).toBeNull();

  // The settings they were judged by, and where each came from.
  await page
    .getByRole("button", { name: "Settings of this run's budgets" })
    .click();
  await expect(page.getByRole("tooltip").last()).toContainText("(default)");
});

test("a card counts as worse only what its node made worse and still is", async ({
  page,
}) => {
  world = await startBudgetWorld("cards-followed", {
    repositories: [STORY],
    runs: [{ run: RUN, nodes: [LANDED] }],
  });
  await page.goto(`${world.server.origin}/?run=${RUN}&view=graph`);
  // Eight of its budgets read worse at first: one was since fixed, two are
  // accepted, two measured differently, one removed and one never confirmed.
  await expect(line(page, "lands")).toHaveText(
    /^▲ 3 worse, 1 better, 1 since fixed, 2 accepted, \d+ normal$/u,
  );
});

test("a host that cannot be reached is said on the card, with why", async ({
  page,
}) => {
  world = await startBudgetWorld("cards-down", {
    repositories: [STORY],
    runs: [{ run: RUN, nodes: [LANDED] }],
  });
  world.reachable(false);
  await page.goto(`${world.server.origin}/?run=${RUN}&view=graph`);
  await expect(line(page, "lands")).toContainText("Budgets unavailable");
  await line(page, "lands").getByRole("button").click();
  await expect(line(page, "lands").getByRole("tooltip")).toContainText(
    "cannot be reached",
  );
  world.reachable(true);
  await page.reload();
  await expect(line(page, "lands")).toContainText("3 worse");
});

test("budgets whose own code cannot be fetched leave the graph as it was", async ({
  page,
}) => {
  world = await startBudgetWorld("cards-no-code", {
    repositories: [STORY],
    runs: [{ run: RUN, nodes: [LANDED] }],
  });
  await page.route(/\/assets\/BudgetCardLine-/u, (route) =>
    route.abort("connectionreset"),
  );
  await page.goto(`${world.server.origin}/?run=${RUN}&view=graph`);
  await expect(card(page, "lands")).toContainText("Budgets unavailable");
  await expect(card(page, "lands")).toContainText("DONE", { ignoreCase: true });
});
