import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import {
  NODE_BUDGETS_PAGE_MAX,
  nodeBudgetsPageSchema,
} from "@onepipeline-ui/dag-model";
import { expect, type Locator, type Page, test } from "@playwright/test";
import {
  budgetsOf,
  budgetTile,
  cardLine,
  drawing,
  expectAsRecorded,
  budgetRow as row,
  rowsReading,
} from "./budget-locators";
import {
  HOSTED,
  head,
  LANDED,
  LANDS,
  LATER,
  REPOSITORY,
  RUN,
  STORY,
} from "./budget-story";
import { type BudgetWorld, startBudgetWorld } from "./budget-world";

/**
 * The budget node tab journey: what one node's change did to every budget of its
 * repository, drawn where its numbers put it, and what became of it since.
 */

let world: BudgetWorld | undefined;

test.afterEach(async () => {
  await world?.server.stop();
  world = undefined;
});

const tabOf = (node: string) => `/?run=${RUN}&node=${node}&tab=budgets`;
const panel = (page: Page) => page.getByRole("tabpanel", { name: /^Budgets/u });
const changed = (page: Page) =>
  panel(page).getByRole("list", { name: "Budgets this node changed" });

/** What a drawing states of itself, and where each part of it stands. */
interface Drawn {
  readonly value: number;
  readonly mean: number;
  readonly low: number;
  readonly high: number;
  readonly samples?: { readonly low: number; readonly high: number };
  readonly x: {
    readonly value: number;
    readonly mean: number;
    readonly low: number;
    readonly high: number;
    readonly samples?: readonly [number, number];
  };
}

/** Read one drawing's geometry off the page, its better side first. */
const drawn = (list: Locator, budget: string): Promise<Drawn> =>
  drawing(row(list, budget)).evaluate((svg) => {
    const part = (name: string) =>
      // llmlint: ignore[e2e_uses_accessible_selectors] where each mark of the drawing stands against its number is the property under test, and only the shared package's `data-part` says which mark is which: the drawing is one image to a reader, its parts no roles of their own.
      svg.querySelector(`[data-part="${name}"]`) ?? undefined;
    const need = (name: string) => {
      const found = part(name);
      if (found === undefined) throw new Error(`no ${name} is drawn`);
      return found;
    };
    const stated = (element: Element, name: string) =>
      Number(element.getAttribute(`data-${name}`));
    const box = (element: Element) => element.getBoundingClientRect();
    const middle = (element: Element) =>
      (box(element).left + box(element).right) / 2;
    const [value, baseline, expected, samples] = [
      need("value"),
      need("baseline"),
      need("expected"),
      part("samples"),
    ];
    const higherIsBetter = svg.getAttribute("data-direction") === "min";
    const ends = (element: Element): [number, number] =>
      higherIsBetter
        ? [box(element).right, box(element).left]
        : [box(element).left, box(element).right];
    const [low, high] = ends(expected);
    return {
      value: stated(value, "value"),
      mean: stated(baseline, "value"),
      low: stated(expected, "low"),
      high: stated(expected, "high"),
      x: {
        value: middle(value),
        mean: middle(baseline),
        low,
        high,
        ...(samples === undefined ? {} : { samples: ends(samples) }),
      },
      ...(samples === undefined
        ? {}
        : {
            samples: {
              low: stated(samples, "low"),
              high: stated(samples, "high"),
            },
          }),
    };
  });

/** Every part stands where one scale puts its number, within a pixel. */
function expectOnOneScale(
  budget: string,
  { value, mean, low, high, samples, x }: Drawn,
): void {
  const scale = (x.high - x.low) / (high - low);
  const at = (number: number) => x.mean + (number - mean) * scale;
  expect(Math.abs(x.low - at(low)), budget).toBeLessThan(1);
  expect(Math.abs(x.high - at(high)), budget).toBeLessThan(1);
  expect(Math.abs(x.value - at(value)), budget).toBeLessThan(1);
  if (samples === undefined || x.samples === undefined) return;
  expect(Math.abs(x.samples[0] - at(samples.low)), budget).toBeLessThan(1);
  expect(Math.abs(x.samples[1] - at(samples.high)), budget).toBeLessThan(1);
}

test("every budget is drawn where its own numbers put it, worse always to the right", async ({
  page,
}) => {
  const node = { repository: HOSTED, settled: true, checked: true };
  world = await startBudgetWorld("tab-drawn", {
    repositories: [
      {
        ...STORY,
        budgets: [
          ...STORY.budgets,
          {
            id: "throughput",
            mean: 40,
            noise: 0.4,
            unit: "req/s",
            higher_is_better: true,
            events: [{ shift: { at: LANDS, by: 12 } }],
          },
        ],
        landed: LANDS,
        changes: [
          {
            ref: "work/one",
            head: head("b"),
            at: LANDS,
            values: { "steady-3": 160 },
          },
          {
            ref: "work/two",
            head: head("c"),
            at: LANDS,
            values: { "steady-3": 130 },
          },
        ],
      },
    ],
    runs: [
      {
        run: RUN,
        nodes: [
          { ...node, id: "one", heads: [head("b")] },
          { ...node, id: "two", heads: [head("c")] },
        ],
      },
    ],
  });
  await world.judged();
  await page.goto(`${world.server.origin}${tabOf("one")}`);
  const list = changed(page);
  await expect(row(list, "throughput")).toBeVisible();
  const budgets = await budgetsOf(list);
  expect(budgets).toContain("still-worse");
  for (const budget of budgets)
    expectOnOneScale(budget, await drawn(list, budget));

  // Each at the range its repository's own setting made, which no choice elsewhere moves.
  const served = await fetch(
    `${world.server.origin}/api/v2/runs/${RUN}/nodes/one/budgets`,
  );
  const { change } = nodeBudgetsPageSchema.parse(await served.json());
  await expectAsRecorded(
    list,
    change.rows.filter(({ id }) => budgets.includes(id)),
  );

  // The value drawn is this node's own result, not another node's or the base's.
  expect((await drawn(list, "steady-3")).value).toBe(160);

  // A value with samples shows the range they span, and one without shows none.
  const sampled = await drawn(list, "still-worse");
  expect(sampled.samples?.high).toBeGreaterThan(sampled.samples?.low ?? 0);
  expect((await drawn(list, "better")).samples).toBeUndefined();

  // Lower is better for the first two and higher for the last two.
  const right = ({ x }: Drawn) => x.value > x.mean;
  expect(right(await drawn(list, "still-worse"))).toBe(true);
  expect(right(await drawn(list, "better"))).toBe(false);
  expect(right(await drawn(list, "frames"))).toBe(true);
  expect(right(await drawn(list, "throughput"))).toBe(false);

  await page.goto(`${world.server.origin}${tabOf("two")}`);
  await expect(row(changed(page), "steady-3")).toBeVisible();
  expect((await drawn(changed(page), "steady-3")).value).toBe(130);
});

test("what became of each regression is said with the commit that ended it", async ({
  page,
}) => {
  world = await startBudgetWorld("tab-followed", { runs: [] });
  const commits = world.write({
    repositories: [STORY],
    runs: [{ run: RUN, nodes: [LANDED] }],
  })[REPOSITORY];
  const short = (at: number) => commits?.[at]?.slice(0, 7) ?? "no such commit";
  await world.judged();
  await page.goto(`${world.server.origin}${tabOf("lands")}`);
  const list = changed(page);
  await expect(row(list, "still-worse")).toContainText(/Worse · \d+\.\dσ/u);

  const ended = [
    ["fixed-later", "Worse, since fixed", LATER],
    ["accepted-later", "Worse, accepted", LATER],
    ["accepted-itself", "Worse, accepted", LANDS],
    ["remeasured-later", "Worse, then measured differently", LATER],
    ["remeasured-early", "Worse, then measured differently", LANDS + 1],
    ["removed-later", "Worse, then removed", LATER],
  ] as const;
  for (const [budget, words, commit] of ended) {
    await expect(row(list, budget)).toContainText(words);
    await expect(
      row(list, budget).getByRole("link", { name: /^Commit /u }),
      budget,
    ).toHaveText(short(commit));
  }
  for (const budget of ["accepted-later", "accepted-itself"])
    await expect(row(list, budget)).toContainText("Limit 110 s → 150 s");

  // One worse result that later base results did not confirm reads normal, and
  // says so with both figures.
  await expect(row(list, "unconfirmed")).toContainText("Normal");
  await row(list, "unconfirmed")
    .getByRole("button", { name: "Why unconfirmed reads normal" })
    .focus();
  await expect(row(list, "unconfirmed").getByRole("tooltip")).toHaveText(
    /read worse at first: 125 s at .*their level is (99|100|101)(\.\d)? s/u,
  );

  // Worse and still worse alone are counted: none of those above, and not the
  // budget no commit moves, while the one only partly fixed is.
  expect([...(await budgetsOf(rowsReading(list, "Worse")))].sort()).toEqual([
    "frames",
    "partly-fixed",
    "still-worse",
  ]);
  await expect(row(list, "weather")).toHaveCount(0);
  await expect(page.getByRole("tab", { name: /^Budgets/u })).toContainText("3");

  // Each says when it was measured, and has its own link where it has one.
  for (const line of await list.getByRole("listitem").all())
    await expect(line.getByRole("time")).toHaveText(
      /^\d{4}-\d\d-\d\d \d\d:\d\d UTC$/u,
    );
  await expect(
    row(list, "still-worse").getByRole("link", { name: "trace" }),
  ).toHaveAttribute("href", /^https:/u);
  await expect(
    row(list, "better").getByRole("link", { name: "trace" }),
  ).toHaveCount(0);
});

test.describe("a node with thousands of results", () => {
  // More than the most one page holds, so that a look reads several again.
  const MOVED = NODE_BUDGETS_PAGE_MAX + 30;
  const TOTAL = 1500;
  // One world for both journeys, which only read it: writing and judging this many
  // results takes a loaded runner half a minute, which is no journey's to wait out.
  let thousands: BudgetWorld | undefined;
  test.beforeAll(async () => {
    thousands = await startBudgetWorld("tab-thousands", {
      repositories: [
        {
          repository: REPOSITORY,
          commits: 12,
          budgets: [{ id: "steady", mean: 100, noise: 2, count: TOTAL }],
          changes: [
            {
              ref: "work/many",
              head: head("b"),
              at: 11,
              // Every one worse, the higher its number the more.
              values: Object.fromEntries(
                Array.from({ length: MOVED }, (_, at) => [
                  `steady-${at}`,
                  130 + at,
                ]),
              ),
              measured: TOTAL - 40,
            },
          ],
        },
      ],
      runs: [
        {
          run: RUN,
          nodes: [
            {
              id: "many",
              repository: HOSTED,
              heads: [head("b")],
              settled: true,
              checked: true,
            },
          ],
        },
      ],
    });
    await thousands.judged();
  });
  test.afterAll(async () => {
    await thousands?.server.stop();
  });

  /** The node's tab, open on the first page of its largest changes. */
  const opened = async (page: Page) => {
    await page.goto(`${thousands?.server.origin}${tabOf("many")}`);
    const list = changed(page);
    await expect(list.getByRole("listitem")).toHaveCount(100);
    await expect(list.getByRole("listitem").first()).toContainText(
      /^steady-5\d\d/u,
    );
    await expect(panel(page)).toContainText(`of ${TOTAL.toLocaleString("en")}`);
    return list;
  };

  test("thousands of results open on the largest changes, and any one is found", async ({
    page,
  }) => {
    await opened(page);

    // Any one of them is found by its name, moved or not.
    await panel(page)
      .getByRole("searchbox", { name: "Find a budget" })
      .fill("steady-1417");
    const matching = panel(page).getByRole("list", {
      name: "Matching budgets",
    });
    await expect(matching.getByRole("listitem")).toHaveCount(1);
    await expect(matching).toContainText("Normal");
    await panel(page)
      .getByRole("searchbox", { name: "Find a budget" })
      .fill("no-such-budget");
    await expect(panel(page)).toContainText(
      "No budget matches “no-such-budget”.",
    );
    await panel(page)
      .getByRole("searchbox", { name: "Find a budget" })
      .fill("");

    // What was not measured is counted, and listed with why once asked for.
    await panel(page).getByText("40 not measured", { exact: true }).click();
    const unmeasured = panel(page).getByRole("list", {
      name: "Budgets not measured",
    });
    await expect(unmeasured.getByRole("listitem")).toHaveCount(40);
    const first = unmeasured.getByRole("listitem").first();
    await expect(first).toContainText("No result");
    await first
      .getByRole("button", { name: /^Why steady-\d+ is not measured$/u })
      .focus();
    await expect(first.getByRole("tooltip")).not.toBeEmpty();
  });

  test("a look reads thousands of results again, past what one page holds", async ({
    page,
  }) => {
    const list = await opened(page);

    // A look that reads the list again while its next page is on the way takes that
    // page's place, and leaves the list as long as it was: it still goes on.
    const isRead = (url: string) =>
      new URL(url).pathname.endsWith("/nodes/many/budgets");
    const isNextPage = (url: URL) =>
      isRead(url.href) && url.searchParams.has("cursor");
    let arrive = () => {};
    const arrives = new Promise<void>((resolve) => {
      arrive = resolve;
    });
    // llmlint: ignore[e2e_not_mocked] the server's own answer is what arrives, only later: one page held on the network behind the look, an order no corpus can make two reads of one server take.
    await page.route(isNextPage, async (route) => {
      await arrives;
      await route.continue();
    });
    const onItsWay = page.waitForRequest((request) =>
      isNextPage(new URL(request.url())),
    );
    await list.getByRole("listitem").last().scrollIntoViewIfNeeded();
    await onItsWay;
    const readAgain = page.waitForResponse(
      (response) =>
        isRead(response.url()) && !isNextPage(new URL(response.url())),
    );
    await panel(page)
      .getByRole("button", { name: "Look for newer budget results" })
      .click();
    await (await readAgain).finished();
    arrive();

    // The rest arrives as the end is scrolled near, and then there is no more.
    for (const held of [100, 200, 300, 400, 500]) {
      await expect(list.getByRole("listitem")).toHaveCount(held);
      await list.getByRole("listitem").last().scrollIntoViewIfNeeded();
    }
    await expect(list.getByRole("listitem")).toHaveCount(MOVED);

    // A look reads every one of them again, past what one page holds.
    const rest = page.waitForResponse((response) => {
      const { pathname, searchParams } = new URL(response.url());
      return (
        pathname.endsWith("/nodes/many/budgets") && searchParams.has("cursor")
      );
    });
    await panel(page)
      .getByRole("button", { name: "Look for newer budget results" })
      .click();
    expect((await rest).ok()).toBe(true);
    await expect(list.getByRole("listitem")).toHaveCount(MOVED);
  });
});

test("an answer that arrives after a newer search's does not take its place", async ({
  page,
}) => {
  world = await startBudgetWorld("tab-overlap", {
    repositories: [STORY],
    runs: [{ run: RUN, nodes: [LANDED] }],
  });
  await world.judged();
  await page.goto(`${world.server.origin}${tabOf("lands")}`);
  await expect(row(changed(page), "still-worse")).toBeVisible();
  let arrive = () => {};
  const arrives = new Promise<void>((resolve) => {
    arrive = resolve;
  });
  // llmlint: ignore[e2e_not_mocked] the server's own answer is what arrives, only later: one request held on the network behind the next, an order no corpus can make two reads of one server take.
  await page.route(
    /\/nodes\/lands\/budgets\?search=steady&/u,
    async (route) => {
      await arrives;
      await route.continue();
    },
  );
  const find = panel(page).getByRole("searchbox", { name: "Find a budget" });
  const held = page.waitForRequest(/search=steady&/u);
  await find.fill("steady");
  await held;
  await find.fill("frames");
  const matching = panel(page).getByRole("list", { name: "Matching budgets" });
  await expect(matching.getByRole("listitem")).toHaveCount(1);
  const late = page.waitForResponse(/search=steady&/u);
  arrive();
  await (await late).finished();
  await page.waitForTimeout(300);
  await expect(matching.getByRole("listitem")).toHaveCount(1);
  await expect(row(matching, "frames")).toBeVisible();
});

test("budgets as expected are folded away, and read once they are opened", async ({
  page,
}) => {
  world = await startBudgetWorld("tab-folded", {
    repositories: [STORY],
    runs: [{ run: RUN, nodes: [LANDED] }],
  });
  await world.judged();
  await page.goto(`${world.server.origin}${tabOf("lands")}`);
  await expect(row(changed(page), "still-worse")).toBeVisible();
  await expect(row(changed(page), "steady-3")).toHaveCount(0);
  const fold = panel(page).getByText(
    /^\d+ in their expected range or still learning one$/u,
  );
  const count = Number(/^\d+/u.exec(await fold.innerText())?.[0]);
  await fold.click();
  const folded = panel(page).getByRole("list", {
    name: "Budgets in their expected range or still learning one",
  });
  await expect(folded.getByRole("listitem")).toHaveCount(count);
  await expect(row(folded, "steady-3")).toContainText("Normal");
});

test("a regression the change no longer declares is said, and an address no browser opens is no link", async ({
  page,
}) => {
  world = await startBudgetWorld("tab-undeclared", {
    repositories: [
      {
        ...STORY,
        budgets: [
          ...STORY.budgets,
          {
            id: "long-worse",
            mean: 100,
            noise: 2,
            events: [{ shift: { at: LANDS - 12, by: 9 } }],
          },
        ],
        changes: [
          {
            ref: "work/drops",
            head: head("d"),
            at: LANDS - 1,
            undeclared: ["long-worse"],
          },
        ],
      },
    ],
    runs: [
      {
        run: RUN,
        nodes: [
          {
            id: "drops",
            repository: HOSTED,
            heads: [head("d")],
            settled: true,
            checked: true,
          },
        ],
      },
    ],
  });
  await world.judged();
  await page.goto(`${world.server.origin}${tabOf("drops")}`);
  const undeclared = panel(page).getByRole("list", {
    name: "No longer declared",
  });
  await expect(undeclared.getByRole("listitem")).toHaveText(
    /^long-worse\s*No longer declared, while \+?\d+(\.\d+)? s worse$/u,
  );
  await expect(panel(page).getByRole("link", { name: "#7" })).toHaveAttribute(
    "href",
    `https://${HOSTED}/pull/7`,
  );

  // The run's own record of the change request, naming one a browser cannot open.
  const journal = join(world.runs, RUN, "events.jsonl");
  const recorded = readFileSync(journal, "utf8");
  writeFileSync(journal, recorded.replaceAll("https://", "ftp://"));
  await page.reload();
  await expect(undeclared).toBeVisible();
  await expect(panel(page).getByText("#7")).toBeVisible();
  await expect(panel(page).getByRole("link", { name: "#7" })).toHaveCount(0);
});

test("rows already read stay, and the tab says so, when more cannot be read", async ({
  page,
}) => {
  world = await startBudgetWorld("tab-stops", {
    repositories: [
      {
        repository: REPOSITORY,
        commits: 12,
        budgets: [{ id: "steady", mean: 100, noise: 2, count: 200 }],
        changes: [
          {
            ref: "work/lands",
            head: head("a"),
            at: 11,
            values: Object.fromEntries(
              Array.from({ length: 150 }, (_, at) => [`steady-${at}`, 130]),
            ),
          },
        ],
      },
    ],
    runs: [
      {
        run: RUN,
        nodes: [
          {
            id: "lands",
            repository: HOSTED,
            heads: [head("a")],
            settled: true,
            checked: true,
          },
        ],
      },
    ],
  });
  await world.judged();
  await page.goto(`${world.server.origin}${tabOf("lands")}`);
  const list = changed(page);
  await expect(list.getByRole("listitem")).toHaveCount(100);
  const look = panel(page).getByRole("button", {
    name: "Look for newer budget results",
  });
  await expect(look).toBeEnabled();

  // The look fails, and says why, over the rows it could not read again.
  world.reachable(false);
  await look.click();
  await expect(panel(page)).toContainText("Last look failed");
  await panel(page)
    .getByRole("button", { name: "Why the last look failed" })
    .focus();
  await expect(panel(page).getByRole("tooltip")).toContainText(
    "cannot be reached",
  );
  await expect(list.getByRole("listitem")).toHaveCount(100);

  // So does the next page, once nothing answers at all.
  await world.server.stopServing();
  await panel(page).getByRole("button", { name: "Load more" }).click();
  await expect(panel(page).getByRole("alert")).toContainText(
    "These budgets did not load",
  );
  await expect(list.getByRole("listitem")).toHaveCount(100);
});

test("a node is judged by its own result's settings until a variable says otherwise", async ({
  page,
}) => {
  const strict = {
    ...STORY,
    landed: LANDS,
    analysis: { confidence: 0.999 },
  };
  const worldOf = (name: string, env: Readonly<Record<string, string>>) =>
    startBudgetWorld(
      name,
      {
        repositories: [strict],
        runs: [
          {
            run: RUN,
            nodes: [
              {
                id: "lands",
                repository: HOSTED,
                heads: [head("a")],
                settled: true,
                checked: true,
              },
            ],
          },
        ],
      },
      { env },
    );
  /** The count of worse each place gives, and the settings each shows. */
  const read = async (served: BudgetWorld) => {
    const { origin } = served.server;
    await page.goto(`${origin}/?run=${RUN}&view=graph`);
    const line = cardLine(page, "lands");
    await expect(line).toContainText(/worse/u);
    const said = [await line.innerText()];
    const settings: string[] = [];
    const shown = async (name: string) => {
      await page.getByRole("button", { name }).focus();
      settings.push(await page.getByRole("tooltip").last().innerText());
    };
    await shown("Settings of this run's budgets");
    await page.goto(`${origin}/?run=${RUN}&view=overall`);
    const tile = budgetTile(page);
    await expect(tile).toContainText(/worse/u);
    said.push(await tile.innerText());
    await shown("Settings of this run's budgets");
    await page.goto(`${origin}${tabOf("lands")}`);
    const tab = panel(page).getByRole("heading", { level: 3 });
    await expect(tab).toContainText(/worse/u);
    said.push(await tab.innerText());
    await shown("Settings of lands");
    const counts = said.map((text) => Number(/(\d+) worse/u.exec(text)?.[1]));
    expect(new Set(counts).size, said.join(" | ")).toBe(1);
    return { worse: counts[0] ?? 0, settings };
  };

  world = await worldOf("tab-settings", {});
  await world.judged();
  const saved = await read(world);
  for (const text of saved.settings)
    expect(text).toMatch(/Expected range\s+99\.9% \(project/u);
  await world.server.stop();

  world = await worldOf("tab-settings-variable", {
    ONEBUDGETSPEC_ANALYSIS__CONFIDENCE: "0.5",
  });
  await world.judged();
  const told = await read(world);
  for (const text of told.settings)
    expect(text).toMatch(/Expected range\s+50% \(variable/u);
  expect(told.worse).toBeGreaterThan(saved.worse);
});

test("a node with no budgets has no tab for them, unless its address asks for it", async ({
  page,
}) => {
  world = await startBudgetWorld("tab-none", {
    repositories: [STORY],
    runs: [{ run: RUN, nodes: [LANDED, { id: "thinking", settled: true }] }],
  });
  await world.judged();
  const { origin } = world.server;
  const tab = page.getByRole("tab", { name: /^Budgets/u });
  const read = page.waitForResponse((response) =>
    response.url().endsWith(`/runs/${RUN}/budgets`),
  );
  await page.goto(`${origin}/?run=${RUN}&node=thinking`);
  await (await read).finished();
  await expect(page.getByRole("tab", { name: "Timeline" })).toBeVisible();
  // The sidebar counts only once the run's budgets have been read.
  await expect(
    page.getByRole("button", { name: /^Budgets/u }).filter({ hasText: /\d/u }),
  ).toBeVisible();
  await expect(tab).toHaveCount(0);

  await page.goto(`${origin}${tabOf("thinking")}`);
  await expect(tab).toHaveAttribute("aria-selected", "true");
  await expect(panel(page)).toHaveText("This node has no budgets to show.");

  await page.goto(`${origin}/?run=${RUN}&node=lands`);
  await expect(tab).toContainText("3");
});

test("a run whose budgets were refused says why on a node's tab, and shows them once they are not", async ({
  page,
}) => {
  world = await startBudgetWorld("tab-refused", {
    repositories: [STORY],
    runs: [{ run: RUN, nodes: [LANDED] }],
  });
  const settings = join(
    world.server.workspace,
    "config/onebudgetspec/config.yaml",
  );
  const working = readFileSync(settings, "utf8");
  writeFileSync(settings, "repositories: none of them\n");
  await page.goto(`${world.server.origin}${tabOf("lands")}`);
  await expect(panel(page)).toContainText("Budgets unavailable");
  await panel(page)
    .getByRole("button", { name: "Why this run's budgets are unavailable" })
    .focus();
  await expect(panel(page).getByRole("tooltip")).toContainText("repositories");

  writeFileSync(settings, working);
  await world.judged();
  await panel(page)
    .getByRole("button", { name: "Look for newer budget results" })
    .click();
  await expect(row(changed(page), "still-worse")).toBeVisible();
});

test("a node whose budgets cannot be read says why on its tab", async ({
  page,
}) => {
  world = await startBudgetWorld("tab-down", {
    repositories: [STORY],
    runs: [{ run: RUN, nodes: [LANDED] }],
  });
  world.reachable(false);
  await page.goto(`${world.server.origin}${tabOf("lands")}`);
  await expect(panel(page)).toContainText("Budgets unavailable");
  world.reachable(true);
  await world.judged();
  await panel(page)
    .getByRole("button", { name: "Look for newer budget results" })
    .click();
  await expect(row(changed(page), "still-worse")).toBeVisible();
});

test.describe("on a phone", () => {
  test.use({ viewport: { width: 390, height: 844 }, hasTouch: true });

  test("a folded budget says how much it changed, and a tap opens the rest", async ({
    page,
  }) => {
    world = await startBudgetWorld("tab-phone", {
      repositories: [STORY],
      runs: [{ run: RUN, nodes: [LANDED] }],
    });
    // The card's line is read and its node opened by touch.
    await world.judged();
    await page.goto(`${world.server.origin}/?run=${RUN}&view=graph`);
    await expect(cardLine(page, "lands")).toContainText("3 worse");
    await page.goto(`${world.server.origin}${tabOf("lands")}`);
    await expect(page.getByRole("tab", { name: /^Budgets/u })).toBeInViewport();
    const line = row(changed(page), "still-worse");
    const fold = line.getByRole("button", { name: /^still-worse/u });
    await expect(fold).toContainText(/\+\d+\.\d ms \(\+\d+%\)/u);
    await expect(fold).toContainText(/Worse · \d+\.\dσ/u);
    await expect(drawing(line)).toHaveCount(0);
    await fold.tap();
    await expect(drawing(line)).toBeVisible();
    await expect(line.getByRole("link", { name: "trace" })).toBeVisible();
    // An explanation opens by touch.
    const unconfirmed = row(changed(page), "unconfirmed");
    await unconfirmed.getByRole("button", { name: /^unconfirmed/u }).tap();
    await unconfirmed.getByRole("button", { name: /^Why unconfirmed/u }).tap();
    await expect(unconfirmed.getByRole("tooltip")).toBeInViewport();
    const overflow = await page.evaluate(
      () => document.documentElement.scrollWidth - window.innerWidth,
    );
    expect(overflow).toBeLessThanOrEqual(0);
  });
});
