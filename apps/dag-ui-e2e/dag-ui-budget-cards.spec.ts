import { expect, type Locator, type Page, test } from "@playwright/test";
import { cardOf as card, cardLine as line } from "./budget-locators";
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
  await world.judged();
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
  const colour = (element: Locator) =>
    element.evaluate((shown) => getComputedStyle(shown).color);
  const words = await colour(line(page, "measured").getByText(/2 worse/u));
  expect(words).toBe(
    await colour(card(page, "measured").getByText("measured", { exact: true })),
  );
  expect(
    await colour(line(page, "measured").getByText("▲", { exact: true })),
  ).not.toBe(words);

  // Every card is stacked in one column, and none reaches the next, nor does a
  // card's line reach out of its card.
  const box = async (element: Locator) => {
    const bounds = await element.boundingBox();
    if (bounds === null) throw new Error("nothing of it is drawn");
    return { top: bounds.y, bottom: bounds.y + bounds.height };
  };
  const boxes = await Promise.all(
    nodes.map(async ({ id }) => {
      const own = await box(card(page, id));
      const lined = (await line(page, id).count()) > 0;
      return {
        ...own,
        line: lined ? (await box(line(page, id))).bottom : own.top,
      };
    }),
  );
  boxes.sort((left, right) => left.top - right.top);
  for (const [index, one] of boxes.entries()) {
    expect(one.line).toBeLessThanOrEqual(one.bottom);
    const next = boxes[index + 1];
    if (next !== undefined) expect(one.bottom).toBeLessThan(next.top);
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
  await world.judged();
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
  await world.judged();
  await page.reload();
  await expect(line(page, "lands")).toContainText("3 worse");
});

/** Each place budgets are shown, by the script that draws it, and what stands beside it. */
const UNFETCHED: readonly {
  readonly code: string;
  readonly path: string;
  readonly place: (page: Page) => Locator;
  readonly beside: (page: Page) => Locator;
}[] = [
  {
    code: "BudgetCardLine",
    path: `/?run=${RUN}&view=graph`,
    place: (page) => card(page, "lands"),
    beside: (page) => card(page, "lands").getByText(/^done$/iu),
  },
  {
    code: "BudgetSettings",
    path: `/?run=${RUN}&view=graph`,
    place: (page) => page.getByRole("tabpanel", { name: "Graph" }),
    beside: (page) =>
      line(page, "lands")
        .getByText(/3 worse/u)
        .first(),
  },
  {
    code: "OverallBudgets",
    path: `/?run=${RUN}&view=overall`,
    place: (page) => page.getByRole("region", { name: "Run metrics" }),
    beside: (page) => page.getByText("1 of 1 done"),
  },
  {
    code: "NodeBudgetsTab",
    path: `/?run=${RUN}&node=lands&tab=budgets`,
    place: (page) => page.getByRole("tabpanel", { name: /^Budgets/u }),
    beside: (page) => page.getByRole("tab", { name: "Timeline" }),
  },
  {
    code: "BudgetsPage",
    path: "/budgets",
    place: (page) => page.getByRole("main"),
    beside: (page) => page.getByRole("button", { name: /^Budgets/u }),
  },
];

test("a place whose own code cannot be fetched says so, and leaves the rest of the view as it was", async ({
  page,
}) => {
  world = await startBudgetWorld("cards-no-code", {
    repositories: [STORY],
    runs: [{ run: RUN, nodes: [LANDED] }],
  });
  await world.judged();
  for (const { code, path, place, beside } of UNFETCHED) {
    const script = new RegExp(`/assets/${code}-`, "u");
    // llmlint: ignore[e2e_not_mocked] nothing answers in the server's place: the request's connection is reset, a network condition no corpus can make happen to one script and to nothing else of the page.
    await page.route(script, (route) => route.abort("connectionreset"));
    await page.goto(`${world.server.origin}${path}`);
    await expect(
      place(page).getByText("Budgets unavailable").first(),
      code,
    ).toBeVisible();
    await expect(beside(page), code).toBeVisible();
    await page.unroute(script);
  }
});

test("a count beside a name is left out where its code cannot be fetched", async ({
  page,
}) => {
  world = await startBudgetWorld("cards-no-badge", {
    repositories: [STORY],
    runs: [{ run: RUN, nodes: [LANDED] }],
  });
  const address = `${world.server.origin}/?run=${RUN}&node=lands`;
  await world.judged();
  await page.goto(address);
  const tab = page.getByRole("tab", { name: /^Budgets/u });
  await expect(tab).toContainText("3");

  // llmlint: ignore[e2e_not_mocked] nothing answers in the server's place: the request's connection is reset, a network condition no corpus can make happen to one script and to nothing else of the page.
  await page.route(/\/assets\/lists-/u, (route) =>
    route.abort("connectionreset"),
  );
  const unfetched = page.waitForEvent("requestfailed", (request) =>
    /\/assets\/lists-/u.test(request.url()),
  );
  await page.reload();
  await unfetched;
  await expect(tab).toHaveText("Budgets");
  await tab.click();
  await expect(tab).toHaveAttribute("aria-selected", "true");
});
