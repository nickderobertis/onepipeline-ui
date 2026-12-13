/**
 * The left navigation's rows and the drawer it becomes on a phone, against the
 * built view and the real read API: which rows a reader starts with and how they
 * open, how a row is laid out, how a row moves, and what a thumb can reach.
 */

import {
  mkdirSync,
  mkdtempSync,
  renameSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { projectListSchema, subscribedSchema } from "@onepipeline-ui/dag-model";
import {
  type APIRequestContext,
  chromium,
  expect,
  type Locator,
  type Page,
  test,
} from "@playwright/test";
import { z } from "zod";
import { fixture, runs } from "./fixture-facts";
import { type FixtureServer, startFixtureServer } from "./fixture-server";
import { appendRecords } from "./load/journal";
import {
  expandProjects,
  navigationTakesRowsLive,
} from "./observatory-locators";
import { DESKTOP, PHONE } from "./viewports";

declare global {
  interface Window {
    /** What `rows that swap order` records of every row animation as it starts. */
    startedAnimations?: string[];
  }
}

const WIDE = { name: "1440x900", width: 1440, height: 900 } as const;

const navigation = (page: Page): Locator =>
  page.getByRole("navigation", { name: "Projects" });
const menu = (page: Page): Locator =>
  page.getByRole("button", { name: "Open navigation" });
const project = (page: Page, label: string): Locator =>
  navigation(page).getByRole("group", {
    name: `Project ${label}`,
    exact: true,
  });
/** Every run row a project or the whole navigation is listing. */
const runRows = (scope: Locator): Locator =>
  scope
    .getByRole("list", { name: /^Runs of / })
    .getByRole("button")
    .filter({
      has: scope.page().getByRole("img"),
    });
const runRow = (scope: Locator, run: string): Locator =>
  scope
    .getByRole("button", {
      name: new RegExp(` ${run.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}$`),
    })
    .filter({ has: scope.page().getByRole("img") });

/** The sidebar's rows, as a subscription's snapshot serves them. */
async function sidebarRows(request: APIRequestContext) {
  const created = await request.post("/api/v2/subscriptions", {
    data: { view: { type: "sidebar" } },
  });
  const subscribed = subscribedSchema.parse(await created.json());
  await request.delete(`/api/v2/subscriptions/${subscribed.subscription}`);
  if (subscribed.initial.type !== "snapshot")
    throw new Error("a fresh subscription answers a snapshot");
  return subscribed.initial.snapshot.sidebar ?? [];
}

/** Served projects, each with its runs newest first as the navigation lists them. */
async function servedProjects(request: APIRequestContext) {
  return projectListSchema.parse(
    await (await request.get("/api/v2/projects")).json(),
  ).projects;
}

async function box(locator: Locator) {
  const found = await locator.boundingBox();
  if (found === null) throw new Error("the element has no box");
  return found;
}

/**
 * Kind line, state icon and name, left to right on one line — the icon's and
 * the name's vertical centres within a pixel or two, the line spanning both —
 * the name inside the row, and nothing else on it: no kind tag, and no counts,
 * the selected row's included.
 */
async function expectOneLine(row: Locator, shown: string): Promise<void> {
  // llmlint: ignore[e2e_uses_accessible_selectors] The kind line is decorative and has no accessible role or text; its geometry is the visual contract under test.
  const line = await box(row.locator(".run-kind-line"));
  const icon = await box(row.getByRole("img"));
  const name = await box(row.getByText(shown, { exact: true }));
  const middle = (part: { y: number; height: number }) =>
    part.y + part.height / 2;
  expect(Math.abs(middle(icon) - middle(name))).toBeLessThanOrEqual(2);
  expect(line.y).toBeLessThanOrEqual(Math.min(icon.y, name.y) + 1);
  expect(line.y + line.height).toBeGreaterThanOrEqual(
    Math.max(icon.y + icon.height, name.y + name.height) - 1,
  );
  expect(line.x + line.width).toBeLessThanOrEqual(icon.x);
  expect(icon.x + icon.width).toBeLessThanOrEqual(name.x);
  const whole = await box(row);
  expect(name.x + name.width).toBeLessThanOrEqual(whole.x + whole.width);
  await expect(row.getByRole("note")).toHaveCount(0);
  await expect(row).toHaveText(shown);
}

for (const size of [WIDE, PHONE] as const) {
  test(`projects start collapsed with the selected run's project open, and a project row's name opens its page at ${size.name}`, async ({
    page,
    request,
  }) => {
    await page.setViewportSize({ width: size.width, height: size.height });
    await page.goto(`/?run=${runs().live}&view=graph`);
    if (size === PHONE) await menu(page).click();
    await expect(runRow(navigation(page), runs().live)).toBeVisible();

    const projects = await servedProjects(request);
    const label = (group: (typeof projects)[number]) =>
      group.name ?? group.project ?? "Other runs";
    const holding = projects.find((group) =>
      group.runs.some((run) => run.run_id === runs().live),
    );
    // Another project whose runs no launching session holds, so its group is
    // drawn whole at the top level of the list.
    const launchedProjects: readonly string[] = Object.values(
      fixture().launched.projects,
    );
    const other = projects.find(
      (group) =>
        group !== holding &&
        group.runs.length > 0 &&
        !launchedProjects.includes(group.project ?? ""),
    );
    if (holding === undefined || other === undefined)
      throw new Error("the fixture serves two projects with runs");
    // One project row per project of the root runs, whichever sessions
    // launched them.
    const rows = await sidebarRows(request);
    const held = new Set(rows.map((row) => row.id));
    const rooted = rows.filter(
      (row) => row.parent === null || !held.has(row.parent),
    );
    const projectRows = new Set(rooted.map((row) => row.group?.project ?? ""));
    await expect(
      navigation(page).getByRole("group", { name: /^Project / }),
    ).toHaveCount(projectRows.size);
    // Only the selected run's project lists its runs, under a row with its count.
    await expect(runRows(navigation(page))).toHaveCount(holding.runs.length);
    await expect(
      project(page, label(holding)).getByRole("button", {
        name: `${label(holding)} ${holding.runs.length} shown runs`,
        exact: true,
      }),
    ).toBeVisible();

    // Its name opens the project's page — no run chosen — and its runs.
    const name = project(page, label(other)).getByRole("button", {
      name: `${label(other)} ${other.runs.length} shown runs`,
      exact: true,
    });
    await name.click();
    await expect
      .poll(() => new URL(page.url()).searchParams.get("project"))
      .toBe(other.project);
    expect(new URL(page.url()).searchParams.get("run")).toBeNull();
    expect(new URL(page.url()).pathname).toBe("/");
    await expect(
      page.getByRole("heading", { level: 2, name: label(other), exact: true }),
    ).toBeVisible();
    if (size === PHONE) await menu(page).click();
    await expect(name).toHaveAttribute("aria-current", "page");
    await expect(runRows(project(page, label(other)))).toHaveCount(
      other.runs.length,
    );
    expect(
      await runRows(navigation(page)).evaluateAll((rows) =>
        rows.map((row) => row.getAttribute("aria-current")),
      ),
    ).not.toContain("page");
  });
}

test("at phone width the navigation is a drawer over a main area spanning the viewport", async ({
  page,
  request,
}) => {
  await page.setViewportSize({ width: PHONE.width, height: PHONE.height });
  await page.goto(`/?run=${runs().live}&view=graph`);
  await expect(menu(page)).toBeVisible();

  // Closed: nothing of it on screen, and the main area has the whole width.
  await expect(navigation(page)).toHaveCount(0);
  const workspace = await box(page.getByRole("main"));
  expect(workspace.x).toBe(0);
  expect(workspace.width).toBe(PHONE.width);

  // Refresh and each setting lie inside the viewport, on any page.
  const inside = async (control: Locator) => {
    const found = await box(control);
    expect(found.x).toBeGreaterThanOrEqual(0);
    expect(found.x + found.width).toBeLessThanOrEqual(PHONE.width);
  };
  const refresh = page.getByRole("button", { name: "Refresh", exact: true });
  const mainSetting = page.getByRole("combobox", { name: "Main area updates" });
  await inside(refresh);
  await inside(mainSetting);
  // And the run's name is still legible beside the menu button in the top bar.
  const title = page.getByRole("heading", { name: runs().live, exact: true });
  await expect(title).toBeVisible();
  expect(
    await title.evaluate((h) => h.scrollWidth - h.clientWidth),
  ).toBeLessThanOrEqual(0);

  // Opening it: `min(320px, 85vw)` over a scrim.
  await menu(page).click();
  await expect(navigation(page)).toBeVisible();
  // Focus goes in with it, to its first control.
  await expect(
    navigation(page).getByRole("button", { name: "Host" }),
  ).toBeFocused();
  await expect.poll(async () => (await box(navigation(page))).x).toBe(0);
  expect((await box(navigation(page))).width).toBeCloseTo(
    Math.min(320, PHONE.width * 0.85),
    0,
  );
  const scrim = page.getByRole("button", { name: "Close navigation" });
  await expect(scrim).toBeVisible();

  // A run row stays one line inside it.
  await expectOneLine(runRow(navigation(page), runs().live), runs().live);
  const navSetting = page.getByRole("combobox", { name: "Navigation updates" });
  await inside(navSetting);

  // Every control this drawer changes is thumb-sized and clear of the others.
  await page
    .getByRole("navigation", { name: "Projects" })
    .getByText(/^Run kinds:/)
    .click();
  const controls = [
    navigation(page).getByRole("button", { name: "Host" }),
    navigation(page).getByRole("button", { name: "Action items" }),
    navigation(page).getByText(/^Run kinds:/),
    // A checkbox's own box is small; the label around it is what a thumb presses.
    ...["field-research", "follow-ups", "main", "planning", "spikes"].map(
      (kind) =>
        navigation(page)
          .getByRole("group", { name: "Run kinds", exact: true })
          .getByText(kind, { exact: true }),
    ),
    // And so is each kind's colour swatch, "No kind"'s included.
    navigation(page).getByLabel(/^Colour of /),
    navSetting,
    navigation(page).getByRole("button", { name: /^(Expand|Collapse) / }),
    navigation(page).getByRole("button", { name: /shown runs$/ }),
    runRows(navigation(page)),
  ];
  const boxes: { x: number; y: number; width: number; height: number }[] = [];
  for (const group of controls)
    for (const control of await group.all()) {
      const found = await box(control);
      expect(found.height).toBeGreaterThanOrEqual(44);
      boxes.push(found);
    }
  for (const [at, one] of boxes.entries())
    for (const two of boxes.slice(at + 1))
      expect(
        one.x < two.x + two.width &&
          two.x < one.x + one.width &&
          one.y < two.y + two.height &&
          two.y < one.y + one.height,
        `${JSON.stringify(one)} overlaps ${JSON.stringify(two)}`,
      ).toBe(false);

  // Escape closes it, and focus comes back to the button that opened it.
  await page.keyboard.press("Escape");
  await expect(navigation(page)).toHaveCount(0);
  await expect(menu(page)).toBeFocused();

  // So does the scrim, at an edge the drawer leaves uncovered.
  await menu(page).click();
  await scrim.click({ position: { x: PHONE.width - 8, y: 400 } });
  await expect(navigation(page)).toHaveCount(0);

  // A project row's name opens its page and closes the drawer, as any page
  // does; opened again, the drawer holds that project's runs in reach.
  const projects = await servedProjects(request);
  const other = projects.find(
    (group) =>
      group.runs.length > 0 &&
      !group.runs.some((run) => run.run_id === runs().live),
  );
  if (other === undefined)
    throw new Error("the fixture serves a second project");
  const label = other.name ?? other.project ?? "Other runs";
  await menu(page).click();
  await project(page, label)
    .getByRole("button", { name: /shown runs$/ })
    .click();
  await expect(navigation(page)).toHaveCount(0);
  await expect(
    page.getByRole("heading", { level: 2, name: label, exact: true }),
  ).toBeVisible();
  await expect(page).not.toHaveURL(new RegExp(`run=${runs().live}`));
  await menu(page).click();
  await expect(runRows(project(page, label)).first()).toBeVisible();

  // Choosing a run closes it and shows that run.
  const name = other.runs.at(-1)?.run_id;
  if (name === undefined) throw new Error("the second project serves a run");
  await runRow(project(page, label), name).click();
  await expect(navigation(page)).toHaveCount(0);
  await expect(page.getByRole("heading", { name })).toBeVisible();
  await expect(page).toHaveURL(new RegExp(`run=${name}`));

  // As Host and Action items do.
  await menu(page).click();
  await navigation(page).getByRole("button", { name: "Host" }).click();
  await expect(navigation(page)).toHaveCount(0);
  await expect(page).toHaveURL(/page=host/);
  await menu(page).click();
  await navigation(page).getByRole("button", { name: "Action items" }).click();
  await expect(navigation(page)).toHaveCount(0);

  // The strip's controls and the menu button are thumb-sized, without overlap.
  await inside(refresh);
  await inside(mainSetting);
  const strip = [menu(page), mainSetting, refresh];
  const stripBoxes = [];
  for (const control of strip) {
    const found = await box(control);
    expect(found.height).toBeGreaterThanOrEqual(44);
    stripBoxes.push(found);
  }
  for (const [at, one] of stripBoxes.entries())
    for (const two of stripBoxes.slice(at + 1))
      expect(
        one.x < two.x + two.width &&
          two.x < one.x + one.width &&
          one.y < two.y + two.height &&
          two.y < one.y + one.height,
      ).toBe(false);
});

test("growing past phone width closes an open drawer and leaves the main area usable", async ({
  page,
}) => {
  await page.setViewportSize({ width: PHONE.width, height: PHONE.height });
  await page.goto(`/?run=${runs().live}&view=graph`);
  await menu(page).click();
  await expect(navigation(page)).toBeVisible();
  await expect(page.getByRole("main")).toHaveJSProperty("inert", true);

  await page.setViewportSize({ width: WIDE.width, height: WIDE.height });
  await expect(page.getByRole("main")).toHaveJSProperty("inert", false);
  await expect(
    page.getByRole("button", { name: "Close navigation" }),
  ).toHaveCount(0);
  await expect(
    page.getByRole("button", { name: "Refresh", exact: true }),
  ).toBeEnabled();

  // Coming back it is closed, as a page at that width starts.
  await page.setViewportSize({ width: PHONE.width, height: PHONE.height });
  await expect(navigation(page)).toHaveCount(0);
  await expect(menu(page)).toBeVisible();
});

const longFactsSchema = z.object({ longNamedRun: z.string().min(1) });

test("a long name is cut short on its one line, and no row shows its counts, the selected one included", async ({
  page,
}) => {
  const server = await startFixtureServer("long-rows", [
    "--project-centric-corpus",
  ]);
  try {
    const { longNamedRun } = longFactsSchema.parse(server.facts);
    await page.setViewportSize({ width: WIDE.width, height: WIDE.height });
    await page.goto(`${server.origin}/?run=${longNamedRun}&view=graph`);
    const row = runRow(navigation(page), longNamedRun);
    await expect(row).toBeVisible();
    await expect(row).toHaveAttribute("aria-current", "page");
    await expectOneLine(row, longNamedRun);
    const name = row.getByText(longNamedRun, { exact: true });
    // The name has the room the dot leaves rather than dead space, and is cut
    // short rather than wrapped.
    expect((await box(name)).width).toBeGreaterThan(60);
    expect(
      await name.evaluate((cut) => cut.scrollWidth > cut.clientWidth),
    ).toBe(true);

    await page.setViewportSize({ width: PHONE.width, height: PHONE.height });
    await menu(page).click();
    await expect(row).toBeVisible();
    await expectOneLine(row, longNamedRun);
    await page.keyboard.press("Escape");
    await page.setViewportSize({ width: WIDE.width, height: WIDE.height });

    // The selected row's state and counts are its tooltip, as every row's are.
    const reading = await row.getAttribute("title");
    if (reading === null) throw new Error("the selected row has no title");
    await expect(row.getByText(reading, { exact: true })).toHaveCount(0);

    const group = navigation(page).getByRole("group", {
      name: "Project project-centric",
    });
    await group.getByRole("button", { name: "Expand project-centric" }).click();
    const other = runRows(group).first();
    const hover = await other.getAttribute("title");
    if (hover === null) throw new Error("another row has no title");
    await expect(other.getByText(hover, { exact: true })).toHaveCount(0);
    await expect(other).not.toHaveAttribute("aria-current", "page");
  } finally {
    await server.stop();
  }
});

/** The two undated runs of the ordering project, older activity last. */
const UNDATED = { first: "order-undated-active", second: "order-undated-old" };

/** Move the undated second run past the first, by giving it the later activity. */
function swap(workspace: string): void {
  appendRecords(join(workspace, "runs", UNDATED.second, "events.jsonl"), [
    {
      v: 1,
      ts: new Date(Date.now() + 60_000).toISOString(),
      stream: "swap-order",
      seq: 0,
      source: "pipeline",
      kind: "completion-requested",
      labels: { run_id: UNDATED.second },
      payload: {},
    },
  ]);
}

for (const motion of ["no-preference", "reduce"] as const) {
  test(`rows that swap order ${motion === "reduce" ? "stay put under reduced motion" : "animate from where they were"}`, async ({
    page,
  }) => {
    const server = await startFixtureServer(`swap-${motion}`, [
      "--project-centric-corpus",
    ]);
    try {
      await page.emulateMedia({ reducedMotion: motion });
      await page.setViewportSize({
        width: DESKTOP.width,
        height: DESKTOP.height,
      });
      await page.addInitScript(() => {
        // What a reader of a moving list would have seen: every animation a row
        // started, caught as it starts rather than raced for once it is running.
        const started: string[] = [];
        window.startedAnimations = started;
        const animate = Element.prototype.animate;
        Element.prototype.animate = function (...args) {
          const running = animate.apply(this, args);
          const key = this.getAttribute("data-row-key");
          if (key !== null && this.getAnimations().includes(running))
            started.push(key);
          return running;
        };
      });
      await page.goto(`${server.origin}/?page=host`);
      await page
        .getByRole("combobox", { name: "Navigation updates" })
        .selectOption({ label: "Live" });
      const ordering = project(page, "ordering");
      await ordering.getByRole("button", { name: "Expand ordering" }).click();
      const rows = runRows(ordering);
      // Each row shows its id less the project's name it starts with, and is
      // named by its whole id.
      await expect(rows.nth(3)).toHaveText(
        UNDATED.first.replace(/^order-/, ""),
      );
      await expect(rows.nth(3)).toHaveAccessibleName(
        new RegExp(` ${UNDATED.first}$`),
      );
      await expect(rows.nth(4)).toHaveAccessibleName(
        new RegExp(` ${UNDATED.second}$`),
      );
      const swapped = [UNDATED.first, UNDATED.second] as const;
      const places = async () =>
        Promise.all(
          swapped.map(async (id) => (await box(runRow(ordering, id))).y),
        );
      const before = await places();

      swap(server.workspace);
      await expect(rows.nth(3)).toHaveAccessibleName(
        new RegExp(` ${UNDATED.second}$`),
        { timeout: 20_000 },
      );
      await expect(rows.nth(4)).toHaveAccessibleName(
        new RegExp(` ${UNDATED.first}$`),
      );
      await expect
        .poll(() =>
          runRows(ordering).evaluateAll(
            (all) => all.flatMap((row) => row.getAnimations()).length,
          ),
        )
        .toBe(0);
      const after = await places();

      // Each row that changed its place on screen travels from where it was; a
      // row its group's own move left where it was has nowhere to travel from.
      const started = await page.evaluate(() => window.startedAnimations ?? []);
      expect(after[1]).toBeLessThan(before[1] ?? 0);
      if (motion === "reduce") expect(started).toStrictEqual([]);
      else
        for (const [index, id] of swapped.entries())
          if (after[index] === before[index])
            expect(started).not.toContain(`run:${id}`);
          else expect(started).toContain(`run:${id}`);
      // A project opening pushes rows without their changing places: none travels.
      const settled = started.length;
      await page.waitForTimeout(400);
      await project(page, "another-project")
        .getByRole("button", { name: "Expand another-project" })
        .click();
      await expect(runRows(project(page, "another-project"))).toHaveCount(1);
      expect(
        await page.evaluate(() => (window.startedAnimations ?? []).length),
      ).toBe(settled);
      // Nothing is left running once it has arrived.
      await expect
        .poll(() =>
          runRows(ordering).evaluateAll(
            (all) => all.flatMap((row) => row.getAnimations()).length,
          ),
        )
        .toBe(0);
    } finally {
      await server.stop();
    }
  });
}

test("one dropdown selects kinds: the rows narrow, and the selection survives a reload", async ({
  page,
}) => {
  await page.setViewportSize({ width: WIDE.width, height: WIDE.height });
  await page.goto(`/?run=${runs().live}&view=graph`);
  const nav = navigation(page);
  const liveRow = runRow(nav, runs().live);
  await expect(liveRow).toBeVisible();

  // Closed, it offers no choice and says how many it shows; opened, each kind once.
  const summary = nav.getByText(/^Run kinds:/);
  await expect(nav.getByRole("checkbox")).toHaveCount(0);
  await expect(summary).toHaveText(/^Run kinds: (\d+) of \1$/);
  await summary.click();
  const kinds = nav.getByRole("group", { name: "Run kinds", exact: true });
  const main = kinds.getByRole("checkbox", { name: "main", exact: true });
  await expect(main).toBeChecked();

  const rowsBefore = await runRows(nav).count();
  await kinds
    .getByRole("checkbox", { name: "planning", exact: true })
    .uncheck();
  await expect(summary).not.toHaveText(/^Run kinds: (\d+) of \1$/);
  await expect(page).toHaveURL(/hide-kind=planning/);
  // Its run's row goes, wherever the project is opened.
  await expect.poll(() => runRows(nav).count()).toBeLessThanOrEqual(rowsBefore);
  await expect(runRow(nav, runs().sibling)).toHaveCount(0);

  // A project none of whose runs are of a shown kind opens to say so, choosing
  // no run: its name opens its page.
  for (const kind of ["main", "spikes", "follow-ups"])
    await kinds.getByRole("checkbox", { name: kind, exact: true }).uncheck();
  const emptied = project(page, "observe-live-run");
  const emptiedRow = emptied.getByRole("button", {
    name: /^observe-live-run 0 shown runs$/,
  });
  await expect(emptiedRow).toBeVisible();
  await expect.poll(() => page.url()).not.toContain(`run=${runs().live}`);
  await emptiedRow.click();
  await expect(emptied.getByRole("status")).toHaveText(
    "No runs of the shown kinds.",
  );
  await expect(page).toHaveURL(/[?&]project=local-md%3Aobservatory(&|$)/);
  expect(new URL(page.url()).searchParams.get("run")).toBeNull();
  for (const kind of ["main", "spikes", "follow-ups"])
    await kinds.getByRole("checkbox", { name: kind, exact: true }).check();

  await page.reload();
  await nav.getByText(/^Run kinds:/).click();
  await expect(
    kinds.getByRole("checkbox", { name: "planning", exact: true }),
  ).not.toBeChecked();
  await expect(main).toBeChecked();
});

const planNavigationSchema = z.object({
  project: z.string().min(1),
  name: z.string().min(1),
  planner: z.object({ project: z.string(), name: z.string() }),
  runs: z.object({
    main: z.string(),
    planning: z.string(),
    spikes: z.string(),
    followUps: z.string(),
    noKind: z.string(),
    waiting: z.string(),
  }),
  arrival: z.string(),
  sessions: z.object({ main: z.string(), planning: z.string() }),
});
type PlanNavigation = z.infer<typeof planNavigationSchema>;

/** What each of the plan's runs shows of its id under the label `approval-board`. */
const SHOWN = (runs: PlanNavigation["runs"]): Record<string, string> => ({
  [runs.main]: "main",
  [runs.followUps]: "follow-ups",
  // Case aside and any run of separators read as one.
  [runs.noKind]: "adhoc",
  // Nothing would remain: the whole id.
  [runs.waiting]: runs.waiting,
  // Nothing shared: the whole id.
  [runs.planning]: runs.planning,
  [runs.spikes]: "spikes",
});

const sessionGroup = (page: Page, label: string): Locator =>
  navigation(page).getByRole("group", {
    name: `Session ${label}`,
    exact: true,
  });

/** Open the plan's project row and every run in it that has children. */
async function openEveryRun(page: Page, label: string): Promise<void> {
  await expandProjects(page);
  const chevrons = project(page, label).getByRole("button", {
    name: /^Expand /,
  });
  while ((await chevrons.count()) > 0) await chevrons.first().click();
}

/** A colour as the browser computes it, read as 0–255 red, green and blue. */
function channels(colour: string): [number, number, number] {
  const rgb = /^rgba?\((\d+(?:\.\d+)?), (\d+(?:\.\d+)?), (\d+(?:\.\d+)?)/.exec(
    colour,
  );
  if (rgb) return [Number(rgb[1]), Number(rgb[2]), Number(rgb[3])];
  const srgb = /^color\(srgb ([\d.e-]+) ([\d.e-]+) ([\d.e-]+)/.exec(colour);
  if (srgb)
    return [
      Number(srgb[1]) * 255,
      Number(srgb[2]) * 255,
      Number(srgb[3]) * 255,
    ];
  const hex = /^#([0-9a-f]{2})([0-9a-f]{2})([0-9a-f]{2})$/i.exec(colour);
  if (hex)
    return [
      Number.parseInt(hex[1] ?? "", 16),
      Number.parseInt(hex[2] ?? "", 16),
      Number.parseInt(hex[3] ?? "", 16),
    ];
  throw new Error(`'${colour}' is no colour this journey reads`);
}

/** A colour's HSL saturation, 0 to 1. */
function saturation(colour: string): number {
  const [red, green, blue] = channels(colour);
  const [r, g, b] = [red / 255, green / 255, blue / 255];
  const high = Math.max(r, g, b);
  const low = Math.min(r, g, b);
  const lightness = (high + low) / 2;
  if (high === low) return 0;
  return (high - low) / (1 - Math.abs(2 * lightness - 1));
}

const lineColour = (row: Locator) =>
  row
    // llmlint: ignore[e2e_uses_accessible_selectors] The decorative kind line has no accessible role or text; its painted colour is the visual contract under test.
    .locator(".run-kind-line")
    .evaluate((line) => getComputedStyle(line).backgroundColor);

/** The lucide icon a state is drawn as, by the name lucide gives its SVG. */
const iconShape = (icon: Locator) =>
  icon.evaluate((svg) =>
    [...svg.classList].filter(
      (name) => name.startsWith("lucide-") && name !== "lucide-icon",
    ),
  );

test.describe("one plan's runs across sessions", () => {
  let server: FixtureServer;
  let plan: PlanNavigation;

  test.beforeEach(async () => {
    server = await startFixtureServer("plan-navigation", [
      "--plan-navigation-corpus",
    ]);
    plan = planNavigationSchema.parse(server.facts);
  });
  test.afterEach(async () => {
    await server.stop();
  });

  test("are one project row, under the session of its newest root run, and move with a newer one", async ({
    page,
  }) => {
    await page.setViewportSize({ width: WIDE.width, height: WIDE.height });
    await page.goto(`${server.origin}/?page=host`);
    await navigationTakesRowsLive(page);
    const nav = navigation(page);
    // S launched the main run, T the planning run: the plan's newest root.
    const main = sessionGroup(page, "claude-code");
    const planning = sessionGroup(page, "codex");
    const rows = nav.getByRole("group", {
      name: `Project ${plan.name}`,
      exact: true,
    });
    await expect(rows).toHaveCount(1);
    await expect(
      planning.getByRole("group", { name: `Project ${plan.name}` }),
    ).toHaveCount(1);
    // S keeps its row, with no project under it; the planner's own project and
    // the planning run's recorded name are drawn nowhere.
    await expect(
      main.getByRole("button", { name: "claude-code", exact: true }),
    ).toBeVisible();
    await expect(main.getByRole("group", { name: /^Project / })).toHaveCount(0);
    await expect(nav.getByRole("group", { name: /^Project / })).toHaveCount(1);
    await expect(nav.getByText(plan.planner.name, { exact: true })).toHaveCount(
      0,
    );

    // Every run of the plan is in that one row, whichever session launched it
    // or none, each showing what tells it apart and named in full.
    await openEveryRun(page, plan.name);
    const shown = SHOWN(plan.runs);
    await expect(runRows(rows)).toHaveCount(Object.keys(shown).length);
    for (const [id, text] of Object.entries(shown)) {
      const row = runRow(rows, id);
      await expect(row).toHaveCount(1);
      await expect(row).toHaveText(text);
      await expect(row).toHaveAttribute(
        "title",
        new RegExp(`^${id.replaceAll(".", "\\.")} · `),
      );
    }
    // The spikes run under the planning run, the follow-ups under the main run.
    await expect(
      runRow(
        rows.getByRole("list", { name: `Child runs of ${plan.planner.name}` }),
        plan.runs.spikes,
      ),
    ).toHaveCount(1);
    await expect(
      runRow(
        rows.getByRole("list", { name: `Child runs of ${plan.name}` }),
        plan.runs.followUps,
      ),
    ).toHaveCount(1);

    // No output of the plan is drawn anywhere in the navigation.
    for (const title of ["The design", "What the spike found"])
      await expect(nav.getByText(title)).toHaveCount(0);
    await expect(nav.getByRole("link")).toHaveCount(0);
    await expect(nav.getByText(/outputs?/i)).toHaveCount(0);

    // A newer root run of the plan, launched by S: the one row is S's now.
    renameSync(
      join(server.workspace, "arrivals", plan.arrival),
      join(server.workspace, "runs", plan.arrival),
    );
    await expect(
      main.getByRole("group", { name: `Project ${plan.name}`, exact: true }),
    ).toHaveCount(1, { timeout: 20_000 });
    await expect(
      planning.getByRole("group", { name: /^Project / }),
    ).toHaveCount(0);
    await expect(rows).toHaveCount(1);
    await expect(
      planning.getByRole("button", { name: "codex", exact: true }),
    ).toBeVisible();
  });

  test("lead each row with its kind's line, in a colour chosen per kind that survives a reload", async ({
    page,
  }) => {
    await page.setViewportSize({ width: WIDE.width, height: WIDE.height });
    await page.goto(`${server.origin}/?page=host`);
    await openEveryRun(page, plan.name);
    const nav = navigation(page);
    const rows = project(page, plan.name);
    await nav.getByText(/^Run kinds:/).click();
    const swatch = (kind: string) =>
      nav.getByLabel(`Colour of ${kind}`, { exact: true });
    const kindOf: Record<string, string> = {
      [plan.runs.main]: "main",
      [plan.runs.followUps]: "follow-ups",
      [plan.runs.noKind]: "No kind",
      [plan.runs.waiting]: "review",
      [plan.runs.planning]: "planning",
      [plan.runs.spikes]: "spikes",
    };

    // Each row's line is its kind's swatch colour, the kind-less row's a
    // neutral grey, every line one width; icon and name start at one offset
    // from the line on every row.
    const offsets = new Set<string>();
    for (const [id, kind] of Object.entries(kindOf)) {
      const row = runRow(rows, id);
      const value = await swatch(kind).inputValue();
      expect(channels(await lineColour(row))).toStrictEqual(channels(value));
      // llmlint: ignore[e2e_uses_accessible_selectors] The decorative kind line has no accessible role or text; its fixed width and position are the visual contract under test.
      const line = await box(row.locator(".run-kind-line"));
      // llmlint: ignore[e2e_uses_accessible_selectors] Alignment is the fixed grid cell's position; the accessible image is an SVG whose running animation rotates its painted bounds, so its bounding box cannot measure the cell's alignment.
      const icon = await box(row.locator(".run-state-icon"));
      const text = SHOWN(plan.runs)[id];
      if (text === undefined)
        throw new Error(`missing displayed name for ${id}`);
      const name = await box(row.getByText(text, { exact: true }));
      offsets.add(
        `${line.width}|${Math.round(icon.x - line.x)}|${Math.round(name.x - line.x)}`,
      );
    }
    expect([...offsets]).toHaveLength(1);
    expect(saturation(await swatch("No kind").inputValue())).toBeLessThan(0.1);

    // A colour chosen for a kind, and for runs with no kind, is every such
    // row's line and its swatch at once, and nothing else's.
    const before = await lineColour(runRow(rows, plan.runs.main));
    await swatch("planning").fill("#123456");
    await swatch("No kind").fill("#abcdef");
    const chosen = async () => {
      await expect(swatch("planning")).toHaveValue("#123456");
      await expect(swatch("No kind")).toHaveValue("#abcdef");
      await expect
        .poll(() => lineColour(runRow(rows, plan.runs.planning)))
        .toBe("rgb(18, 52, 86)");
      await expect
        .poll(() => lineColour(runRow(rows, plan.runs.noKind)))
        .toBe("rgb(171, 205, 239)");
      expect(await lineColour(runRow(rows, plan.runs.main))).toBe(before);
    };
    await chosen();

    // And across a reload.
    await page.reload();
    await openEveryRun(page, plan.name);
    await nav.getByText(/^Run kinds:/).click();
    await chosen();
  });

  test("kind colours recover from malformed and refused storage and follow another tab's choices", async ({
    page,
    context,
  }) => {
    await page.goto(`${server.origin}/?page=host`);
    await openEveryRun(page, plan.name);
    const rows = project(page, plan.name);
    const before = await lineColour(runRow(rows, plan.runs.planning));
    await page.evaluate(() =>
      localStorage.setItem("dag-ui.kind-colour.planning", "broken"),
    );
    await page.reload();
    await openEveryRun(page, plan.name);
    expect(await lineColour(runRow(rows, plan.runs.planning))).toBe(before);
    const other = await context.newPage();
    try {
      await other.goto(`${server.origin}/?page=host`);
      await navigation(other)
        .getByText(/^Run kinds:/)
        .click();
      await navigation(other)
        .getByLabel("Colour of planning", { exact: true })
        .fill("#123456");
      await expect
        .poll(() => lineColour(runRow(rows, plan.runs.planning)))
        .toBe("rgb(18, 52, 86)");
      await navigation(page)
        .getByText(/^Run kinds:/)
        .click();
      await expect(
        navigation(page).getByLabel("Colour of planning", { exact: true }),
      ).toHaveValue("#123456");
    } finally {
      await other.close();
    }

    // Chromium's real no-site-data policy refuses both storage reads and writes.
    const profile = mkdtempSync(
      join(tmpdir(), "dag-ui-kind-colours-no-site-data-"),
    );
    mkdirSync(join(profile, "Default"));
    writeFileSync(
      join(profile, "Default", "Preferences"),
      JSON.stringify({
        profile: { default_content_setting_values: { cookies: 2 } },
      }),
    );
    const refusing = await chromium.launchPersistentContext(profile, {
      channel: "chromium",
      headless: true,
    });
    try {
      const tab = await refusing.newPage();
      await tab.goto(`${server.origin}/?page=host`);
      expect(
        await tab.evaluate(() => {
          try {
            return localStorage.length >= 0;
          } catch {
            return false;
          }
        }),
      ).toBe(false);
      await openEveryRun(tab, plan.name);
      const line = runRow(project(tab, plan.name), plan.runs.planning);
      expect(await lineColour(line)).toBe(before);
      await navigation(tab)
        .getByText(/^Run kinds:/)
        .click();
      const swatch = navigation(tab).getByLabel("Colour of planning", {
        exact: true,
      });
      await swatch.fill("#abcdef");
      await expect(swatch).toHaveValue("#abcdef");
      await expect.poll(() => lineColour(line)).toBe("rgb(171, 205, 239)");
      await tab.reload();
      await openEveryRun(tab, plan.name);
      expect(await lineColour(line)).toBe(before);
    } finally {
      await refusing.close();
      rmSync(profile, { recursive: true, force: true });
    }
  });

  test("draw each run's state as its badge's icon and colour, muted below every kind's", async ({
    page,
  }) => {
    await page.setViewportSize({ width: WIDE.width, height: WIDE.height });
    await page.goto(`${server.origin}/?page=host`);
    await openEveryRun(page, plan.name);
    const rows = project(page, plan.name);
    await navigation(page)
      .getByText(/^Run kinds:/)
      .click();
    const choosers = navigation(page).getByLabel(/^Colour of /);
    for (const chooser of await choosers.all())
      await expect(chooser).toHaveAttribute("list", "run-kind-palette");
    const defaultColours = await navigation(page)
      // llmlint: ignore[e2e_uses_accessible_selectors] Native colour-chooser suggestions are browser-owned and absent from the page's accessibility tree; read the datalist wired to the labelled inputs above to compare every suggested palette colour.
      .locator("datalist option")
      .evaluateAll((choices) =>
        choices.map((choice) => choice.getAttribute("value") ?? ""),
      );
    expect(defaultColours.length).toBeGreaterThan(0);
    const drawn = new Map<
      string,
      { name: string; shape: string[]; colour: string }
    >();
    for (const id of Object.values(plan.runs)) {
      const icon = runRow(rows, id).getByRole("img");
      drawn.set(id, {
        name: (await icon.getAttribute("aria-label")) ?? "",
        shape: await iconShape(icon),
        colour: await icon.evaluate((mark) => getComputedStyle(mark).color),
      });
    }
    // The run waiting on a person is the outlined hand.
    expect(drawn.get(plan.runs.waiting)).toMatchObject({
      name: "Waiting on you",
      shape: ["lucide-hand"],
    });
    // Distinct words among the plan's runs, so the comparison below is not of
    // one state with itself.
    expect(
      new Set([...drawn.values()].map(({ name }) => name)).size,
    ).toBeGreaterThanOrEqual(5);

    for (const [id, row] of drawn) {
      await page.goto(`${server.origin}/?run=${id}&view=graph`);
      const badge = page
        .getByRole("region", { name: "Run header" })
        .getByRole("group", { name: "Run state" });
      const icon = badge.getByRole("img");
      await expect(icon).toHaveAccessibleName(row.name);
      expect(await iconShape(icon)).toStrictEqual(row.shape);
      await expect(badge).toHaveCSS("color", row.colour);
      expect(
        saturation(row.colour),
        `${row.name}'s colour ${row.colour}`,
      ).toBeLessThan(Math.min(...defaultColours.map(saturation)));
    }
  });
});
