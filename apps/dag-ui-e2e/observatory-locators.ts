import { expect, type Locator, type Page } from "@playwright/test";

/**
 * The two readings these journeys reach for most, by the name a reader has for them
 * rather than by the class the stylesheet paints them with.
 *
 * A graph card and a metric tile are both a heading and a value with nothing tying
 * the two together, so each carries an accessible name the app puts there on purpose
 * — `"<node>: <state>"` for a card, the metric's own label for a tile. These helpers
 * are the one place that knows the shape of those names, so a journey asks for a node
 * in a state, not for a selector that a rename of the stylesheet would break.
 */

/** A regular-expression-safe rendering of `text`. */
const literal = (text: string): string =>
  text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

/**
 * Every graph card currently drawn, or every one of them in `state`.
 *
 * Matched on the tail of the card's name so the node it belongs to is left open:
 * `graphNodes(page, "running")` is "whatever is running", which is what a journey
 * about a state is asking. The `: ` keeps it off any other article on the page — a
 * transcript turn names itself "Turn 3", with no colon in it.
 */
export const graphNodes = (page: Page, state?: string): Locator =>
  page.getByRole("article", {
    name: new RegExp(`: ${state === undefined ? "[a-z-]+" : literal(state)}$`),
  });

/**
 * The accessible rendering of the whole graph: one list item per node, and the only
 * reading of it that exists without the canvas.
 *
 * A journey asserting that no graph is drawn asserts on this rather than counting
 * cards — the list is built from the same nodes and it says the thing being claimed,
 * that there is no graph here to read.
 */
export const graphNodeList = (page: Page): Locator =>
  page.getByRole("list", { name: "DAG nodes" });

/** One metric tile of the overall view, by the label it shows. */
export const metric = (page: Page, label: string): Locator =>
  page.getByRole("group", { name: label, exact: true });

/** Every metric tile of the overall view, in the order they are laid out. */
export const metrics = (page: Page): Locator =>
  page.getByRole("region", { name: "Run metrics" }).getByRole("group");

/**
 * The app's own timeline plot inside `region`, named for what it does.
 *
 * A run's address is first drawn by the first screen, whose plot is named
 * `Timeline plot <view>` and does nothing, and the app then replaces that screen,
 * every element of it, when its chunk arrives. A journey that finds a region or a
 * transcript before then acts on an element about to be removed, which a loaded host
 * makes likely: a focus lost with the screen, or a scroll on a node no longer
 * attached (CI run 43007707623). Waiting for this name to be visible is waiting for
 * the app, because only the app draws a plot a reader can zoom. Waiting for the first
 * screen's plot to be gone is not: it is also gone before the first screen is drawn.
 */
export const appPlot = (region: Locator): Locator =>
  region.getByLabel("Timeline plot. Scroll to zoom or drag to select a range.");

/**
 * One named lane of an opened timeline row.
 *
 * A closed row is a single unnamed strip; opening it draws one lane per category and
 * names each for a reader who cannot see the plot, which makes the name the signal
 * that the lanes have arrived. Asked for inside the plot rather than anywhere in the
 * row, because the legend beside it lists the same categories whether the row is open
 * or shut — and that legend is what a journey waiting on "Worker" would settle for.
 */
export const timelineLane = (row: Locator, label: string): Locator =>
  appPlot(row).getByText(label, { exact: true });

/**
 * Open every collapsed project of the navigation, so a journey about runs can reach
 * each of their rows: only the selected run's project starts open.
 */
export async function expandProjects(page: Page): Promise<void> {
  const toggles = page
    .getByRole("navigation", { name: "Projects" })
    .getByRole("button", { name: /^Expand / });
  await page
    .getByRole("navigation", { name: "Projects" })
    .getByRole("group", { name: /^Project / })
    .first()
    .waitFor();
  while ((await toggles.count()) > 0) await toggles.first().click();
}

/**
 * Have the navigation take rows as they arrive, as a person chooses it, for a
 * journey about what a frame does to a row rather than about holding it.
 */
export async function navigationTakesRowsLive(page: Page): Promise<void> {
  await page
    .getByRole("combobox", { name: "Navigation updates" })
    .selectOption({ label: "Live" });
}

/**
 * Wait until a node's whole timeline is held. A node reads every row as it opens,
 * and its chart and event list say they are being filled until that read lands —
 * the list until each dispatch's judge conversation is read as well, which can
 * still trade the journal's own ruling for the judge's turns; a read that fails
 * on the way fails here, naming what failed.
 */
export async function nodeTimelineHeld(page: Page): Promise<void> {
  const chart = page.getByRole("region", { name: "Node timeline" });
  const list = page.getByRole("region", { name: "Node transcript" });
  const failed = page
    .getByRole("alert")
    .filter({ hasText: "This node's timeline did not load" });
  await expect(chart.or(failed).first()).toBeVisible();
  await expect(async () => {
    if ((await failed.count()) > 0)
      throw new Error(
        `the node's timeline did not load: ${await failed.first().innerText()}`,
      );
    await expect(chart).toHaveAttribute("aria-busy", "false", { timeout: 0 });
    await expect(list).toHaveAttribute("aria-busy", "false", { timeout: 0 });
  }).toPass({ timeout: 60_000 });
}

/**
 * Open Overall's run-level records through the page's own control. Overall's spans
 * list no rows of their own (schema 28), so the records after execution, and the
 * run's other records, arrive when a person asks for them.
 */
export async function loadRunRecords(page: Page): Promise<void> {
  const load = page.getByRole("button", { name: "Load the run's own records" });
  // A run still under way reads its newest records as it opens, and offers the rest
  // only where there are more.
  const listed = page
    .getByRole("region", { name: "Run events" })
    .getByRole("article");
  await expect(load.or(listed).first()).toBeAttached();
  if ((await load.count()) > 0) await load.click();
}

/**
 * Open every block of repeats a page's event lists draw, so each row a loop
 * stands for is drawn: a record repeated back to back reads as one pass until
 * its block is opened.
 */
export async function openRepeatedLoops(page: Page): Promise<void> {
  const closed = page.getByRole("button", { name: /^Show all \d+$/u });
  while ((await closed.count()) > 0) await closed.first().click();
}

/**
 * Every turn group of a dispatch card under `scope`, by the name its header
 * gives it: `Session`, `Worker turn N`, `Judge ruling on turn N` or `Final
 * verdict on turn N`, with ` · <verdict word>` after a ruling's.
 */
export const turnGroups = (scope: Locator): Locator =>
  scope.getByRole("region", {
    name: /^(Session|Worker turn|Judge ruling on turn|Final verdict on turn)( \d+)?( · .+?)?(, continued)?$/u,
  });

/**
 * The header that folds and opens `group`: the group's first control that says
 * which way it goes, the repeat blocks among its rows coming after it.
 */
export const turnGroupToggle = (group: Locator): Locator =>
  group
    .getByRole("button", { expanded: true })
    .or(group.getByRole("button", { expanded: false }))
    .first();

/**
 * Every card of the node's dispatch `n`, oldest first: the one it opens in, and each
 * that continues it after a record made outside it.
 */
export const dispatchCards = (scope: Locator | Page, n: number): Locator =>
  scope.getByRole("region", {
    name: new RegExp(`^Dispatch ${n}(, continued)?$`, "u"),
  });

/** The control for a turn's rows not shown: after its first ones, or before its newest. */
export const SHOW_REST = /^Show \d+ (more|earlier)$/;

/**
 * Open every folded turn of a node's event list, and show every row of each, as
 * a reader opens the turns they came for: a dispatch's card opens its newest
 * worker turn and the rulings on it, and folds the rest.
 */
export async function unfoldTurns(page: Page): Promise<void> {
  // Once the node's whole read is held: a card a later page brings would
  // otherwise arrive folded after the turns were opened.
  await nodeTimelineHeld(page);
  const list = page.getByRole("region", { name: "Node transcript" });
  // Pressed from the keyboard, as a keyboard reader opens a turn: a drawer left
  // open over the list does not stand between a key and the header it focused.
  for (const group of await turnGroups(list).all()) {
    const toggle = turnGroupToggle(group);
    if ((await toggle.getAttribute("aria-expanded")) === "false")
      await toggle.press("Enter");
  }
  const more = list
    .getByRole("button", { name: SHOW_REST })
    .filter({ visible: true });
  while ((await more.count()) > 0) await more.first().press("Enter");
}

/** Show one row of the event list, opening the turn and any block that hold it. */
export async function revealRow(row: Locator): Promise<void> {
  await row.waitFor({ state: "attached" });
  if (await row.isVisible()) return;
  // llmlint: ignore-block[e2e_uses_accessible_selectors] a row a folded group or a closed block holds is hidden, so it is out of the accessibility tree and no role or name relates it to the turn or block hiding it; its DOM ancestors are the one way from it to them, and each is then opened by its own control's role and name.
  const group = row.locator(
    "xpath=ancestor::section[contains(concat(' ', @class, ' '), ' turn-group ')][1]",
  );
  const block = row.locator(
    "xpath=ancestor::section[contains(concat(' ', @class, ' '), ' transcript-cycle ')][1]",
  );
  // llmlint: ignore-end[e2e_uses_accessible_selectors]
  const head = turnGroupToggle(group);
  if ((await head.getAttribute("aria-expanded")) === "false")
    await head.press("Enter");
  const more = group.getByRole("button", { name: SHOW_REST });
  if (!(await row.isVisible()) && (await more.count()) > 0)
    await more.press("Enter");
  const all = block.getByRole("button", { name: /^Show all \d+$/ });
  if (!(await row.isVisible()) && (await all.count()) > 0)
    await all.press("Enter");
}

/**
 * [`unfoldTurns`], on a node view that draws dispatch cards at all: a node that
 * dispatched nothing — or a view that is not a node's — has no turn to open.
 */
export async function unfoldTurnsIfAny(page: Page): Promise<void> {
  const cards = page
    .getByRole("region", { name: "Node transcript" })
    .getByRole("region", { name: /^Dispatch \d+$/u });
  try {
    await cards.first().waitFor({ state: "attached", timeout: 5_000 });
  } catch {
    return;
  }
  await unfoldTurns(page);
}
