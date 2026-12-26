import { expect, type Page, test } from "@playwright/test";
import { budgetRow, cardLine, budgetTile as tile } from "./budget-locators";
import {
  HOSTED,
  head,
  LANDED,
  LANDS,
  type Node,
  type Repository,
  RUN,
  STORY,
} from "./budget-story";
import { type BudgetWorld, startBudgetWorld } from "./budget-world";

/**
 * The budget live journey: results that arrive while a page is open, and those
 * that arrive after everything about the run has ended.
 */

let world: BudgetWorld | undefined;

test.afterEach(async () => {
  await world?.server.stop();
  world = undefined;
});

/** How long this server answers a second look from what the first one found. */
const QUIET_SECONDS = 1;
/** That time passing on the server's own clock, which no page's clock moves. */
const quietPasses = () =>
  new Promise((resolve) => setTimeout(resolve, QUIET_SECONDS * 1_000 + 100));

const GRAPH = `/?run=${RUN}&view=graph`;
const line = (page: Page) => cardLine(page, "lands");
const tab = (page: Page) => page.getByRole("tab", { name: /^Budgets/u });
const refresh = (page: Page) =>
  page.getByRole("button", { name: "Look for newer budget results" });

/** Every budget request the page sends from now on. */
function budgetRequests(page: Page): readonly string[] {
  const sent: string[] = [];
  page.on("request", (request) => {
    const { pathname } = new URL(request.url());
    if (/\/budgets(\/|$)/u.test(pathname)) sent.push(pathname);
  });
  return sent;
}

/**
 * Resolves once the look `page` opens with is over: a look asks the host and then
 * reads the run again, so it is over when no budget request is out for a second.
 */
async function lookOver(page: Page, open: () => Promise<unknown>) {
  const out = new Set<unknown>();
  let looked = false;
  let quietSince = Date.now();
  const isBudgets = (url: string) => /\/budgets(\/|$)/u.test(url);
  page.on("request", (request) => {
    if (isBudgets(new URL(request.url()).pathname)) out.add(request);
  });
  page.on("requestfinished", (request) => {
    if (!out.delete(request)) return;
    looked ||= request.url().endsWith("/refresh");
    quietSince = Date.now();
  });
  await open();
  await expect
    .poll(() => looked && out.size === 0 && Date.now() - quietSince > 1_000, {
      timeout: 30_000,
    })
    .toBe(true);
}

test("a result that arrives as a live node's checks end replaces the promise of one", async ({
  page,
}) => {
  const { changes = [], ...before } = { ...STORY, landed: LANDS };
  const working: Node = {
    id: "lands",
    repository: HOSTED,
    heads: [head("a")],
    settled: false,
    checked: false,
  };
  world = await startBudgetWorld("live", {
    repositories: [before],
    runs: [{ run: RUN, nodes: [working] }],
  });
  const { origin } = world.server;
  await lookOver(page, () => page.goto(`${origin}${GRAPH}`));
  await expect(line(page)).toHaveText("Budgets come with CI");
  await page.evaluate(() => Object.assign(window, { neverReloaded: true }));

  const sent = budgetRequests(page);
  world.write({ repositories: [{ ...before, changes }] });
  // The result alone moves nothing: no page asks until something says so.
  await page.waitForTimeout(1_500);
  expect(sent).toEqual([]);
  await expect(line(page)).toHaveText("Budgets come with CI");

  world.write({
    checks: [{ run: RUN, node: "lands", repository: HOSTED, finished: true }],
  });
  await expect(line(page)).toContainText(/\d+ worse/u);
  expect(
    await page.evaluate(() => Object.hasOwn(window, "neverReloaded")),
  ).toBe(true);
  // One look, and nothing after it.
  await page.waitForLoadState("networkidle");
  const looks = sent.filter((path) => path.endsWith("/refresh")).length;
  expect(looks).toBeLessThanOrEqual(2);
});

test("what a run says while a look is out is looked at once that look is over", async ({
  page,
}) => {
  const { changes = [], ...before } = { ...STORY, landed: LANDS };
  const served = await startBudgetWorld("live-meanwhile", {
    repositories: [before],
    runs: [
      {
        run: RUN,
        nodes: [
          {
            id: "lands",
            repository: HOSTED,
            heads: [head("a")],
            settled: false,
            checked: false,
          },
        ],
      },
    ],
  });
  world = served;
  await lookOver(page, () => page.goto(`${served.server.origin}${GRAPH}`));
  await expect(line(page)).toHaveText("Budgets come with CI");

  // How many looks are out at once, and how many there were.
  const looks = { out: 0, most: 0, all: 0 };
  const isLook = (url: string) => url.endsWith("/budgets/refresh");
  page.on("request", (request) => {
    if (!isLook(request.url())) return;
    looks.out += 1;
    looks.all += 1;
    looks.most = Math.max(looks.most, looks.out);
  });
  page.on("requestfinished", (request) => {
    if (isLook(request.url())) looks.out -= 1;
  });
  served.slow(2_000);
  const asked = served.asked();
  await page.goto(`${served.server.origin}/?run=${RUN}&view=overall`);
  await expect.poll(served.asked).toBeGreaterThan(asked);
  // The host has been asked and has what it will answer, which is not this yet.
  await page.waitForTimeout(500);
  served.write({
    repositories: [{ ...before, changes }],
    checks: [{ run: RUN, node: "lands", repository: HOSTED, finished: true }],
  });
  await expect(tile(page)).toContainText(/\d+ worse/u, { timeout: 30_000 });
  await expect(refresh(page)).toBeEnabled({ timeout: 30_000 });
  expect(looks).toEqual({ out: 0, most: 1, all: 2 });
});

/** The three moments a page looks again at a run nothing happens to any more. */
const LOOKS: readonly {
  readonly name: string;
  readonly look: (page: Page) => Promise<void>;
}[] = [
  {
    name: "opening the page again",
    look: async (page) => {
      await page.reload();
    },
  },
  {
    name: "returning after ten minutes",
    look: async (page) => {
      // llmlint: ignore-block[tests_mirror_real_usage] a browser under test holds every page focused, so no window switch reaches the page as one; the event is what a real return dispatches, and the ten minutes beside it are the page's own clock.
      const sent = budgetRequests(page);
      // Nine minutes on, a page left open has asked nothing, returned to or not.
      await page.clock.fastForward("09:00");
      await page.evaluate(() => window.dispatchEvent(new Event("focus")));
      await page.waitForTimeout(300);
      expect(sent).toEqual([]);
      await page.clock.fastForward("01:01");
      await page.waitForTimeout(300);
      expect(sent).toEqual([]);
      await page.evaluate(() => window.dispatchEvent(new Event("focus")));
      // llmlint: ignore-end[tests_mirror_real_usage]
    },
  },
  {
    name: "asking for a refresh",
    look: async (page) => {
      await refresh(page).click();
    },
  },
];

for (const [index, { name, look }] of LOOKS.entries()) {
  test(`${name} finds what was published after a run ended`, async ({
    page,
  }) => {
    const { changes = [], ...ended }: Repository = {
      ...STORY,
      landed: LANDS + 5,
    };
    const served = await startBudgetWorld(
      `late-${index}`,
      { repositories: [ended], runs: [{ run: RUN, nodes: [LANDED] }] },
      { quietSeconds: QUIET_SECONDS },
    );
    world = served;
    await page.clock.install();
    await page.goto(`${served.server.origin}${GRAPH}`);
    await expect(line(page)).toContainText("Not measured");
    await page.goto(`${served.server.origin}/?run=${RUN}&view=overall`);
    await expect(tile(page)).toContainText("Not measured");
    await expect(refresh(page)).toBeEnabled();

    // Its result is published and nothing else happens.
    served.write({ repositories: [{ ...ended, changes }] });
    await quietPasses();
    await expect(tile(page)).toContainText("Not measured");
    await look(page);
    await expect(tile(page)).toContainText(/\d+ worse/u);
    await expect(refresh(page)).toBeEnabled();
    const before = Number(
      /(\d+) worse/u.exec(await tile(page).innerText())?.[1],
    );

    // The base then fixes some of it and accepts, redefines or removes the rest,
    // the node's tab open: it, the card and Overall are of one look.
    await page.goto(
      `${served.server.origin}/?run=${RUN}&node=lands&tab=budgets`,
    );
    await expect(tab(page)).toContainText(String(before));
    const list = page.getByRole("list", { name: "Budgets this node changed" });
    const budget = (id: string) => budgetRow(list, id);
    await expect(budget("fixed-later")).toContainText("Worse · ");
    await expect(refresh(page)).toBeEnabled();
    served.write({ repositories: [STORY] });
    await quietPasses();
    await look(page);
    await expect(budget("fixed-later")).toContainText("Worse, since fixed");
    await expect(budget("accepted-later")).toContainText("Worse, accepted");
    await expect(tab(page)).toContainText("3");
    expect(before).toBeGreaterThan(3);
    const sent = budgetRequests(page);
    await page.getByRole("tab", { name: "Overall" }).click();
    await expect(tile(page)).toContainText("3 worse, 1 better");
    await page.getByRole("tab", { name: "Graph" }).click();
    await expect(line(page)).toContainText("3 worse, 1 better, 1 since fixed");
    expect(sent.length).toBeLessThanOrEqual(6);
  });
}
