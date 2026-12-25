import { COMMIT_NODES_MAX } from "@onepipeline-ui/dag-model";
import { TelemetryClient } from "@onepipeline-ui/telemetry-client";
import { expect, type Page, test } from "@playwright/test";
import { createCommitNodes } from "../dag-ui/src/features/budgets/commit-nodes";
import { LANDED, LANDS, REPOSITORY, RUN, STORY } from "./budget-story";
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

// Asked through the page's own lookup rather than the page: no page draws this many
// commits at one moment today, and the server refuses a request naming more.
test("a commit is named past what one request may ask, and after a request that failed", async () => {
  const written = {
    repositories: [STORY],
    runs: [{ run: RUN, nodes: [LANDED] }],
  };
  world = await startBudgetWorld("links-many", written);
  const { server, write } = world;
  const landed = write({ repositories: [STORY] })[REPOSITORY]?.[LANDS];
  if (landed === undefined) throw new Error("the story landed no commit");
  const commits = createCommitNodes(new TelemetryClient(server.origin));

  await server.stopServing();
  await expect(commits.nodeOf(landed)).rejects.toThrow();
  // Served again over an empty root, which is written as it was.
  await server.serveRebuilt();
  write(written);

  const others = Array.from({ length: COMMIT_NODES_MAX }, (_, at) =>
    at.toString(16).padStart(40, "0"),
  );
  // The landed one is asked about last, so it goes in the second request.
  const nodes = await Promise.all([...others, landed].map(commits.nodeOf));
  expect(nodes.pop()).toMatchObject({ run: RUN, node: "lands" });
  expect(nodes.filter((node) => node !== undefined)).toEqual([]);
});
