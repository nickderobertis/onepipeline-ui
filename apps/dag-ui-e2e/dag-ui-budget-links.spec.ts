import { expect, type Page, test } from "@playwright/test";
import { LANDED, RUN, STORY } from "./budget-story";
import { type BudgetWorld, startBudgetWorld } from "./budget-world";

/**
 * The budget links journey: from a node to a budget's history, and from a commit
 * there back to the node that landed it.
 */

let world: BudgetWorld | undefined;

test.afterEach(async () => {
  await world?.server.stop();
  world = undefined;
});

/** The commit that moved `not-ours`, which no run on this host landed. */
const ANOTHERS = 15;

const history = (page: Page) =>
  page.getByRole("region", { name: "Budget history" });

test("a node's budget opens its history, and the commit there opens the node again", async ({
  page,
}) => {
  world = await startBudgetWorld("links", {
    repositories: [
      {
        ...STORY,
        budgets: [
          ...STORY.budgets,
          {
            id: "not-ours",
            mean: 100,
            noise: 2,
            events: [{ shift: { at: ANOTHERS, by: 12 } }],
          },
        ],
      },
    ],
    runs: [{ run: RUN, nodes: [LANDED] }],
  });
  await world.judged();
  await page.goto(
    `${world.server.origin}/?run=${RUN}&node=lands&tab=budgets&hide-kind=example`,
  );
  await page
    .getByRole("link", { name: "still-worse: open its history" })
    .click();
  await expect(page).toHaveURL(/#\/budget\/acme%2Fapp\/budgets\.yaml\/still/u);
  // What the sidebar hides stays hidden on the way.
  await expect(page).toHaveURL(/hide-kind=example/u);
  await expect(
    history(page).getByRole("heading", { name: "still-worse" }),
  ).toBeVisible();

  const back = history(page)
    .getByRole("link", { name: `Open node lands of ${RUN}` })
    .first();
  await expect(back).toContainText("Node lands");
  await back.click();
  await expect(page).toHaveURL(/node=lands/u);
  await expect(page.getByRole("tab", { name: /^Budgets/u })).toHaveAttribute(
    "aria-selected",
    "true",
  );

  // A commit nobody here landed leads to its host and nowhere else.
  await page.goto(
    `${world.server.origin}/budgets#/budget/acme%2Fapp/budgets.yaml/not-ours`,
  );
  await expect(
    history(page).getByRole("heading", { name: "not-ours" }),
  ).toBeVisible();
  const anothers = history(page)
    .getByRole("list", { name: "Regressions" })
    .getByRole("listitem");
  await expect(anothers).toContainText(`commit ${ANOTHERS}`);
  await expect(anothers.getByRole("link").first()).toHaveAttribute(
    "href",
    /\/acme\/app\/commit\//u,
  );
  // This host's own is named on the same page, so its nodes have been read.
  await expect(
    history(page).getByRole("link", { name: /^Open node/u }),
  ).toHaveCount(1);
  await expect(anothers.getByRole("link", { name: /^Open node/u })).toHaveCount(
    0,
  );
});

test("a commit's node is asked for again after the question failed", async ({
  page,
}) => {
  world = await startBudgetWorld("links-again", {
    repositories: [STORY],
    runs: [{ run: RUN, nodes: [LANDED] }],
  });
  await world.judged();
  // llmlint: ignore[e2e_not_mocked] no answer is made up: the connection is dropped, as a network does, and only for this question, which no stopped server can do while the page's other reads succeed.
  await page.route(
    "**/api/v2/commit-nodes*",
    (route) => route.abort("connectionreset"),
    { times: 1 },
  );
  const failed = page.waitForEvent("requestfailed", (request) =>
    request.url().includes("/commit-nodes"),
  );
  await page.goto(
    `${world.server.origin}/budgets#/budget/acme%2Fapp/budgets.yaml/still-worse`,
  );
  const named = history(page).getByRole("link", { name: /^Open node/u });
  const heading = history(page).getByRole("heading", { name: "still-worse" });
  await expect(heading).toBeVisible();
  await failed;
  // The commit stands without its node, its link out as it was.
  await expect(named).toHaveCount(0);
  await expect(
    history(page).getByRole("list", { name: "Regressions" }).getByRole("link"),
  ).not.toHaveCount(0);

  // Another view of the same page asks again.
  await page.evaluate(() => {
    window.location.hash = "#/budget/acme%2Fapp/budgets.yaml/partly-fixed";
  });
  await expect(named.first()).toBeVisible();
});

test("a link of the page opens beside it when a new tab is asked for", async ({
  page,
  browser,
}) => {
  world = await startBudgetWorld("links-tab", {
    repositories: [STORY],
    runs: [{ run: RUN, nodes: [LANDED] }],
  });
  const { origin } = world.server;
  await world.judged();
  await page.goto(`${origin}/?run=${RUN}&node=lands&tab=budgets`);
  await page
    .getByRole("link", { name: "still-worse: open its history" })
    .click({ modifiers: ["ControlOrMeta"] });
  // The browser's own list of its tabs: Playwright's `page` event now and then never
  // comes for one that a modified click opened, though it is open at its address.
  const tabs = await browser.newBrowserCDPSession();
  await expect
    .poll(async () =>
      (await tabs.send("Target.getTargets")).targetInfos.map(({ url }) => url),
    )
    .toContain(`${origin}/budgets#/budget/acme%2Fapp/budgets.yaml/still-worse`);
  await expect(page).toHaveURL(/node=lands&tab=budgets/u);
});
