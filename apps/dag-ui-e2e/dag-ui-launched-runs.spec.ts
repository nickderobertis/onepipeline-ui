/**
 * A step that launched another run, read both ways: the step's card and detail
 * say how that run is doing and open it, the run leads back to the step, and the
 * navigation nests it — against the built view and the real read API.
 *
 * The corpus (`fixtures/runs.mjs`'s launched-runs corpus): a planning run's
 * `spikes` step launched a first try, which failed, and then the run now at work,
 * whose own `measure` step launched a load test. Around them are a run launched
 * when the planning run ended, by no step of it; one recorded before the engine
 * said what launched a run, whose label alone names its parent; one whose parent
 * is gone; and two that name each other.
 */

import { join } from "node:path";
import { expect, type Locator, type Page, test } from "@playwright/test";
import { z } from "zod";
import { type FixtureServer, startFixtureServer } from "./fixture-server";
import { appendRecords } from "./load/journal";
import { expandProjects, graphNodeList } from "./observatory-locators";
import { PHONE } from "./viewports";

const name = z.string().min(1);
const factsSchema = z.object({
  parent: name,
  step: name,
  newest: name,
  newestSteps: z.tuple([name, name, name]),
  earlier: name,
  grandchild: name,
  grandchildStep: name,
  hooked: name,
  labelled: name,
  orphan: name,
  gone: name,
  loop: z.tuple([name, name]),
});

const WIDE = { name: "1440x900", width: 1440, height: 900 } as const;

let server: FixtureServer;
let facts: z.infer<typeof factsSchema>;

test.beforeEach(async () => {
  server = await startFixtureServer("launched-runs", [
    "--launched-runs-corpus",
  ]);
  facts = factsSchema.parse(server.facts);
});
test.afterEach(() => server.stop());

const literal = (text: string): string =>
  text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
const at = (query: Readonly<Record<string, string>>): string =>
  `${server.origin}/?${new URLSearchParams(query)}`;
const header = (page: Page): Locator =>
  page.getByRole("region", { name: "Run header", exact: true });
const card = (page: Page, node: string): Locator =>
  page.getByRole("article", { name: new RegExp(`^${literal(node)}: `) });
const panel = (page: Page): Locator =>
  page.getByRole("region", { name: "Launched runs", exact: true });
const openRun = (scope: Locator, run: string): Locator =>
  scope.getByRole("link", { name: `Open run ${run}`, exact: true });
const wayBack = (page: Page): Locator =>
  page.getByRole("link", { name: /^Launched (by|for) / });
const navigation = (page: Page): Locator =>
  page.getByRole("navigation", { name: "Projects" });
/** A run's row: its state word, then its whole id. */
const runRow = (scope: Locator, run: string): Locator =>
  scope
    .getByRole("button", { name: new RegExp(`^[A-Za-z ]+ ${literal(run)}$`) })
    .filter({ has: scope.page().getByRole("img") });
const childrenOf = (page: Page, run: string): Locator =>
  navigation(page).getByRole("list", {
    name: `Child runs of ${run}`,
    exact: true,
  });

async function onRun(page: Page, run: string): Promise<void> {
  await expect(page).toHaveURL(new RegExp(`[?&]run=${literal(run)}(&|$)`));
  await expect(
    header(page).getByRole("heading", { name: run, exact: true }),
  ).toBeVisible();
}

async function box(locator: Locator) {
  const found = await locator.boundingBox();
  if (found === null) throw new Error("the element has no box");
  return found;
}

/** Every control of the run bar lies whole inside the viewport, none pushed off. */
async function expectWholeRunBar(page: Page, width: number): Promise<void> {
  const controls = [
    header(page).getByRole("button", { name: "Refresh", exact: true }),
    header(page).getByRole("combobox", { name: "Main area updates" }),
    header(page).getByRole("tab", { name: "Graph" }),
    header(page).getByRole("tab", { name: "Overall" }),
    header(page).getByRole("button", { name: /^Stop/ }),
    header(page).getByRole("group", { name: "Run state", exact: true }),
  ];
  for (const control of controls) {
    await expect(control).toBeInViewport({ ratio: 1 });
    const found = await box(control);
    expect(found.x).toBeGreaterThanOrEqual(0);
    expect(found.x + found.width).toBeLessThanOrEqual(width);
  }
}

for (const size of [WIDE, PHONE] as const)
  test(`a step shows the runs it launched and opens each, and each leads back to the step, at ${size.name}`, async ({
    page,
  }) => {
    const { parent, step, newest, earlier } = facts;
    await page.setViewportSize({ width: size.width, height: size.height });
    await page.goto(at({ run: parent, view: "graph" }));

    // The card: the newest run, its state in the navigation's word and how far it
    // is, then the one before it.
    const launched = card(page, step);
    await expect(launched).toContainText("Running · 1 of 3 done");
    await expect(launched.getByText(newest, { exact: true })).toBeVisible();
    await expect(openRun(launched, earlier)).toHaveText(earlier);
    await expect(launched.getByRole("link")).toHaveCount(2);
    await expect(launched.getByRole("img", { name: "Failed" })).toBeVisible();
    // The title and progress are read whole, not cut short, and the card is laid out tall
    // enough that nothing in it runs into its own padding.
    for (const words of [newest, "Running · 1 of 3 done"])
      expect(
        await launched
          .getByText(words, { exact: true })
          .evaluate((line) => line.scrollWidth <= line.clientWidth),
      ).toBe(true);
    expect(
      await openRun(launched, earlier).evaluate((last) => {
        const drawn = last.closest("article");
        if (drawn === null) throw new Error("the link is on no card");
        const room = drawn.getBoundingClientRect();
        const under = room.bottom - last.getBoundingClientRect().bottom;
        return (under * drawn.offsetWidth) / room.width;
      }),
    ).toBeGreaterThanOrEqual(8);
    // No other step claims a run.
    await expect(card(page, "brief").getByRole("link")).toHaveCount(0);
    await expect(card(page, "finalize").getByRole("link")).toHaveCount(0);
    // And the list a screen reader has of the graph says the same.
    await expect(
      graphNodeList(page).getByRole("button", {
        name: `${step}: running — launched ${newest}: Running, 1 of 3 done — launched ${earlier}: Failed, 1 of 2 done`,
      }),
    ).toHaveCount(1);

    // Its link opens the run rather than the step, and the run leads back.
    await openRun(launched, newest).click();
    await onRun(page, newest);
    await expect(wayBack(page)).toHaveText(`Launched by ${parent} / ${step}`);
    await expectWholeRunBar(page, size.width);
    // On a line of its own, under the whole bar.
    const bar = await box(header(page));
    expect((await box(wayBack(page))).y).toBeGreaterThanOrEqual(
      bar.y + bar.height,
    );
    await wayBack(page).click();
    await onRun(page, parent);
    expect(new URL(page.url()).searchParams.get("node")).toBe(step);

    // The step's own view leads with the same.
    const shown = panel(page);
    await expect(shown).toContainText("This step launched 2 runs");
    await expect(
      shown.getByRole("heading", { name: newest, exact: true }),
    ).toBeVisible();
    await expect(shown).toContainText("1 of 3 steps done · 1 running");
    await expect(
      shown.getByRole("img", { name: "Running", exact: true }),
    ).toBeVisible();
    const before = shown.getByRole("list", { name: "Launched before" });
    await expect(before.getByRole("listitem")).toHaveCount(1);
    await expect(before).toContainText("1 of 2 steps done · 1 failed");
    await expect(openRun(shown, newest)).toBeInViewport({ ratio: 1 });

    // By keyboard, the earlier one.
    await openRun(before, earlier).focus();
    await page.keyboard.press("Enter");
    await onRun(page, earlier);
    await expect(wayBack(page)).toHaveText(`Launched by ${parent} / ${step}`);
    await page.goBack();
    await openRun(panel(page), newest).click();
    await onRun(page, newest);

    // The navigation nests both under the run that launched them, and the newest
    // one's own launch under it.
    if (size === PHONE)
      await page.getByRole("button", { name: "Open navigation" }).click();
    await navigation(page)
      .getByRole("button", { name: `Expand ${newest}`, exact: true })
      .click();
    const nested = childrenOf(page, parent);
    await expect(runRow(nested, newest)).toHaveAttribute(
      "aria-current",
      "page",
    );
    await expect(runRow(nested, earlier)).toBeVisible();
    await expect(
      runRow(childrenOf(page, newest), facts.grandchild),
    ).toBeVisible();
    await expect(navigation(page).getByText(`child of ${parent}`)).toHaveCount(
      0,
    );
  });

test("a run whose label or whose parent's end alone ties it to another nests with no step claiming it", async ({
  page,
}) => {
  const { parent, step, hooked, labelled } = facts;
  for (const run of [labelled, hooked]) {
    await page.goto(at({ run, view: "graph" }));
    await expect(wayBack(page)).toHaveText(`Launched for ${parent}`);
    await expect(runRow(childrenOf(page, parent), run)).toHaveCount(1);
    await expect(runRow(navigation(page), run)).toHaveCount(1);
  }
  await wayBack(page).click();
  await onRun(page, parent);
  await expect(card(page, step)).toContainText("1 of 3 done");
  for (const run of [labelled, hooked])
    await expect(openRun(page.getByRole("main"), run)).toHaveCount(0);
});

test("a run whose parent is gone, hidden or its own child stays reachable and says whose child it is", async ({
  page,
}) => {
  const { parent, step, newest, earlier, orphan, gone, loop } = facts;
  // Gone: a row of its own that names it, and a page that names it with no link.
  await page.goto(at({ run: orphan, view: "graph" }));
  const top = navigation(page).getByRole("list", { name: /^Runs of / });
  await expect(runRow(top, orphan)).toHaveAccessibleDescription(
    `child of ${gone}`,
  );
  await expect(
    page
      .getByRole("main")
      .getByText(`Launched by ${gone} / ${step}`, { exact: true }),
  ).toBeVisible();
  await expect(page.getByText("no longer listed here")).toBeVisible();
  await expect(wayBack(page)).toHaveCount(0);

  // Each naming the other: each drawn once, and each opens.
  await expandProjects(page);
  const [first, second] = loop;
  for (const run of loop) {
    await expect(runRow(navigation(page), run)).toHaveCount(1);
    await runRow(navigation(page), run).click();
    await onRun(page, run);
  }
  const drawnApart = navigation(page).getByText(
    new RegExp(`^child of (${literal(first)}|${literal(second)})$`),
  );
  await expect(drawnApart).toHaveCount(1);

  // Hidden: its children take its place and say whose they are, and leading back
  // to it shows its kind again rather than opening some other run.
  await page.goto(at({ run: earlier, view: "graph", "hide-kind": "planning" }));
  await onRun(page, earlier);
  await expect(runRow(navigation(page), parent)).toHaveCount(0);
  for (const run of [newest, earlier])
    await expect(runRow(top, run)).toHaveAccessibleDescription(
      `child of ${parent}`,
    );
  await wayBack(page).click();
  await onRun(page, parent);
  await expect(runRow(navigation(page), parent)).toHaveCount(1);

  // As opening a launched run of a hidden kind does.
  await page.goto(at({ run: parent, view: "graph", "hide-kind": "spikes" }));
  await expect(runRow(navigation(page), newest)).toHaveCount(0);
  await openRun(card(page, step), newest).click();
  await onRun(page, newest);
  await expect(runRow(childrenOf(page, parent), newest)).toHaveCount(1);
});

/** Settle steps of the newest child as its driver records them. */
function settle(steps: readonly string[]): void {
  const { newest } = facts;
  appendRecords(
    join(server.workspace, "runs", newest, "events.jsonl"),
    steps.map((node, index) => ({
      v: 1,
      ts: new Date(Date.now() + index).toISOString(),
      stream: `launched-runs-${steps[0]}`,
      seq: index,
      source: "pipeline",
      kind: "node-settled",
      labels: { run_id: newest, node },
      payload: { status: "done" },
    })),
  );
}

test("the parent's open graph and step follow the child as it moves on and ends, with no reload", async ({
  page,
}) => {
  const { parent, step, newestSteps } = facts;
  await page.goto(at({ run: parent, view: "graph" }));
  await expect(card(page, step)).toContainText("Running · 1 of 3 done");
  await page.evaluate(() => {
    document.documentElement.dataset.loaded = "once";
  });

  // A hold on the main area holds the card with the rest of it, and says so.
  const updates = page.getByRole("combobox", { name: "Main area updates" });
  await updates.selectOption({ label: "Off" });
  settle([newestSteps[1]]);
  await expect(
    page.getByRole("status", { name: "Main area updates waiting" }),
  ).toHaveText("1 waiting");
  await expect(card(page, step)).toContainText("1 of 3 done");
  await updates.selectOption({ label: "Live" });
  await expect(card(page, step)).toContainText("2 of 3 done");

  await graphNodeList(page)
    .getByRole("button", { name: new RegExp(`^${literal(step)}: `) })
    .press("Enter");
  await expect(panel(page)).toContainText("2 of 3 steps done");
  settle([newestSteps[2]]);
  await expect(panel(page)).toContainText("3 of 3 steps done");
  await expect(
    panel(page).getByRole("img", { name: "Complete", exact: true }),
  ).toBeVisible();
  await page.getByRole("button", { name: "Graph", exact: true }).click();
  await expect(card(page, step)).toContainText("Complete · 3 of 3 done");
  expect(
    await page.evaluate(() => document.documentElement.dataset.loaded),
  ).toBe("once");
});
