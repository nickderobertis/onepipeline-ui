/**
 * What a page draws while the rest of a run is still on its way: each value the
 * first answer does not carry reads "Loading…" — never an empty, a zero or a
 * default — and becomes the served value once the rest arrives. The rest is held
 * at the network boundary, the one doubled party: the page's event stream, which
 * carries it, does not open until the journey lets it. And the app replacing the
 * first screen moves nothing that screen drew.
 */
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { runDetailSchema } from "@onepipeline-ui/dag-model";
import {
  chromium,
  expect,
  type Locator,
  type Page,
  type Route,
  test,
} from "@playwright/test";
import { runs } from "./fixture-facts";
import { type FixtureServer, startFixtureServer } from "./fixture-server";

const LOADING = "Loading…";

/** Hold every request `pattern` matches until the returned release is called. */
async function hold(page: Page, pattern: string): Promise<() => void> {
  let release: () => void = () => undefined;
  const released = new Promise<void>((resolve) => {
    release = resolve;
  });
  // llmlint: ignore-block[e2e_not_mocked, tests_mirror_real_usage] the network boundary is the only doubled party: the request is held as a slow host holds it, then passed to the real server unchanged.
  await page.route(pattern, async (route: Route) => {
    await released;
    await route.continue();
  });
  // llmlint: ignore-end[e2e_not_mocked, tests_mirror_real_usage]
  return release;
}

/** The complete detail document, as `server` serves it. */
async function completeDetail(page: Page, server: FixtureServer, run: string) {
  const response = await page.request.get(
    `${server.origin}/api/v2/runs/${run}?include_conversations=false`,
  );
  expect(response.ok()).toBe(true);
  return runDetailSchema.parse(await response.json());
}

test("Run details reads its launching session and last progress as loading, then as served", async ({
  page,
}) => {
  // A server of its own: one that has read the run answers with it complete.
  const server = await startFixtureServer("held-rest", []);
  try {
    const run = runs().live;
    const release = await hold(page, "**/api/v2/events?*");
    await page.goto(`${server.origin}/?run=${run}&view=overall`);
    const details = page.getByRole("group", {
      name: "Run details",
      exact: true,
    });
    const launching = details.getByRole("definition").first();
    await expect(launching).toHaveText(LOADING);
    const lastProgress = details.getByRole("status", {
      name: "Last progress",
      exact: true,
    });
    await expect(lastProgress).toHaveText(LOADING);
    release();
    const detail = await completeDetail(page, server, run);
    await expect(launching).toHaveText(/^Codex session/u);
    if (detail.run.last_progress_at === undefined)
      await expect(lastProgress).toHaveText("—");
    else
      await expect(lastProgress.getByRole("time")).toHaveAttribute(
        "datetime",
        new Date(detail.run.last_progress_at * 1000).toISOString(),
      );
  } finally {
    await server.stop();
  }
});

test("a node's turns, task, overrides, criteria and remote read as loading, then as served", async ({
  page,
}) => {
  // A server of its own: one that has read the run answers with it complete.
  const server = await startFixtureServer("held-rest", []);
  try {
    const run = runs().live;
    const node = "foundation";
    const release = await hold(page, "**/api/v2/events?*");
    await page.goto(`${server.origin}/?run=${run}&node=${node}`);
    const header = page.getByText(/ node · /u);
    await expect(header).toContainText(`turns ${LOADING}`);
    const tabs = page.getByRole("tablist", { name: "Node details" });
    const panel = (name: string) =>
      page.getByRole("tabpanel", { name, exact: true });
    await tabs.getByRole("tab", { name: "Task" }).click();
    await expect(
      panel("Task").getByText(LOADING, { exact: true }).first(),
    ).toBeVisible();
    // The task's facts in the order the panel lists them: the third term names
    // the overrides, and the third definition is their value.
    await expect(panel("Task").getByRole("term").nth(2)).toHaveText(
      "Graph overrides",
    );
    const overrides = panel("Task").getByRole("definition").nth(2);
    await expect(overrides).toHaveText(LOADING);
    await tabs.getByRole("tab", { name: "Acceptance criteria" }).click();
    await expect(panel("Acceptance criteria")).toHaveText(LOADING);
    await tabs.getByRole("tab", { name: "Remote" }).click();
    await expect(
      panel("Remote").getByText(LOADING, { exact: true }),
    ).toBeVisible();
    await expect(
      panel("Remote").getByText("Publication", { exact: true }),
    ).toBeHidden();
    release();
    const detail = await completeDetail(page, server, run);
    await expect(header).toContainText(/\d+ turns · \d+ lint turns/u);
    await expect(
      panel("Remote").getByText(LOADING, { exact: true }),
    ).toHaveCount(0);
    await expect(
      panel("Remote").getByText("Publication", { exact: true }),
    ).toBeVisible();
    await tabs.getByRole("tab", { name: "Acceptance criteria" }).click();
    await expect(panel("Acceptance criteria")).not.toHaveText(LOADING);
    await expect(panel("Acceptance criteria")).not.toHaveText("");
    await tabs.getByRole("tab", { name: "Task" }).click();
    await expect(panel("Task").getByText(LOADING, { exact: true })).toHaveCount(
      0,
    );
    const sets =
      detail.graph?.plan.tasks.find((task) => task.id === node)?.sets ?? [];
    if (sets.length === 0) await expect(overrides).toHaveText("None");
    else
      await expect(
        overrides
          .getByRole("list", { name: "Graph overrides" })
          .getByRole("listitem"),
      ).toHaveText(sets);
  } finally {
    await server.stop();
  }
});

/** What each view's first screen draws, found as the app finds the same thing. */
const DRAWN: Record<
  "overall" | "graph" | "node",
  (page: Page) => Record<string, Locator>
> = {
  overall: (page) => ({
    // The tiles first: they are drawn with the first answer, so once they are there
    // the run's own heading is too, below the header's heading of the same run.
    ...Object.fromEntries(
      ["Nodes", "Wall time", "Turns"].flatMap((name) => {
        const tile = page.getByRole("group", { name, exact: true });
        return [
          [`the ${name} tile`, tile],
          [`the ${name} value`, tile.getByRole("strong")],
        ];
      }),
    ),
    "the run's heading": page
      .getByRole("heading", { level: 2, name: runs().history, exact: true })
      .nth(1),
    "the graph timeline's plot": page.getByLabel(/^Timeline plot/u).first(),
  }),
  graph: (page) => ({
    "the first node card": page
      .getByRole("article")
      .filter({ hasText: "archive" })
      .first(),
    "its name": page
      .getByRole("article")
      .filter({ hasText: "archive" })
      .first()
      .getByRole("strong"),
  }),
  node: (page) => ({
    "the node's name": page
      .getByRole("region", { name: "Timeline for foundation" })
      .getByText("foundation", { exact: true })
      .first(),
    "its state": page
      .getByRole("region", { name: "Timeline for foundation" })
      .getByText("done", { exact: true })
      .first(),
    "its turns": page
      .getByRole("region", { name: "Timeline for foundation" })
      .getByText(/ node · /u),
    "the node's plot": page.getByLabel(/^Timeline plot/u).first(),
    "the transcript": page.getByRole("region", { name: "Node transcript" }),
    ...Object.fromEntries(
      [0, 1, 2, 3, 4, 5, 6, 7].map((index) => [
        `transcript row ${index + 1}`,
        page
          .getByRole("region", { name: "Node transcript" })
          .getByRole("article")
          .nth(index),
      ]),
    ),
  }),
};

const BOOKMARKS = {
  overall: () => `/?run=${runs().history}&view=overall`,
  graph: () => `/?run=${runs().history}&view=graph`,
  node: () => `/?run=${runs().live}&node=foundation`,
} as const;

for (const view of ["overall", "graph", "node"] as const)
  test(`the app replacing ${view}'s first screen moves nothing the first screen drew`, async ({
    page,
  }) => {
    const server = await startFixtureServer("held-rest", []);
    try {
      // The app is its own chunk, fetched after the first screen is drawn: held,
      // the first screen stays up to be measured.
      const release = await hold(page, "**/assets/mount-*.js");
      // And the rest, so the app draws the same answer the first screen did: a value
      // the rest changes is an update, not a move.
      await hold(page, "**/api/v2/events?*");
      await page.goto(`${server.origin}${BOOKMARKS[view]()}`);
      const drawn = DRAWN[view](page);
      const boxes = async () => {
        const measured: Record<
          string,
          { x: number; y: number; width: number }
        > = {};
        for (const [name, element] of Object.entries(drawn)) {
          await expect(element, name).toBeVisible();
          const box = await element.boundingBox();
          if (box === null) throw new Error(`${name} has no box`);
          measured[name] = box;
        }
        return measured;
      };
      // llmlint: ignore[e2e_uses_accessible_selectors] the first screen marks its root for the swap; that attribute is the only thing telling it from the app, whose own tabs are the sign it has arrived.
      const firstScreen = page.locator("[data-first-screen]");
      await expect(firstScreen).toHaveCount(1);
      const first = await boxes();
      release();
      await expect(firstScreen).toHaveCount(0);
      await expect(page.getByRole("tab", { name: "Graph" })).toBeVisible();
      const app = await boxes();
      for (const [name, before] of Object.entries(first)) {
        const after = app[name];
        if (after === undefined) throw new Error(`${name} went`);
        for (const axis of ["x", "y", "width"] as const)
          expect(
            Math.abs(after[axis] - before[axis]),
            `${name} ${axis}: ${before[axis]} -> ${after[axis]}`,
          ).toBeLessThanOrEqual(1);
      }
    } finally {
      await server.stop();
    }
  });

// The first screen's rows are the app's rows: each carries its recorded moment as a
// `<time>` whose `datetime` is the instant, so a reader (or a journey) reading the
// stamps before the app's chunk lands reads the same ones it reads after. Drawn as
// bare text, they read as rows with no time at all (CI run 42991374679).
test("a node's first screen stamps each transcript row with the moment the app does", async ({
  page,
}) => {
  const server = await startFixtureServer("held-rest", []);
  try {
    const release = await hold(page, "**/assets/mount-*.js");
    await page.goto(`${server.origin}${BOOKMARKS.node()}`);
    const rows = page
      .getByRole("region", { name: "Node transcript" })
      .getByRole("article");
    // Each row by its name, with the moments it shows by their `time` role.
    const stamps = async () =>
      Promise.all(
        (await rows.all()).map(async (row) => ({
          label: await row.getAttribute("aria-label"),
          times: await row
            .getByRole("time")
            .evaluateAll((times) =>
              times.map((time) => time.getAttribute("datetime")),
            ),
        })),
      );
    // llmlint: ignore[e2e_uses_accessible_selectors] the first screen marks its root for the swap; that attribute is the only thing telling it from the app, whose own tabs are the sign it has arrived.
    const firstScreen = page.locator("[data-first-screen]");
    await expect(firstScreen).toHaveCount(1);
    await expect(rows.first()).toBeVisible();
    const first = await stamps();
    expect(first.length).toBeGreaterThan(0);
    for (const { label, times } of first) {
      expect(times, `${label}'s stamp`).toHaveLength(1);
      expect(Number.isNaN(Date.parse(times[0] ?? "")), `${label}`).toBe(false);
    }
    release();
    await expect(firstScreen).toHaveCount(0);
    await expect(page.getByRole("tab", { name: "Graph" })).toBeVisible();
    await expect.poll(stamps).toEqual(first);
  } finally {
    await server.stop();
  }
});

/** Lose the view's code to a dropped connection `times` times over, and count its page's loads. */
async function losing(page: Page, times: number) {
  const seen = { lost: 0, loads: 0 };
  page.on("load", () => {
    seen.loads += 1;
  });
  // llmlint: ignore-block[e2e_not_mocked] nothing answers in the server's place: the connection carrying one of the view's scripts is dropped, as Chromium drops every one in flight when its machine changes network, and each later request reaches the real server.
  await page.route("**/assets/mount-*.js", (route) => {
    if (seen.lost === times) return route.continue();
    seen.lost += 1;
    return route.abort("connectionreset");
  });
  // llmlint: ignore-end[e2e_not_mocked]
  return seen;
}

test("a run whose view's code is lost to a dropped connection opens all the same", async ({
  page,
}) => {
  const server = await startFixtureServer("held-rest", []);
  try {
    const seen = await losing(page, 1);
    await page.goto(`${server.origin}${BOOKMARKS.graph()}`);
    await expect(page.getByRole("tab", { name: "Graph" })).toBeVisible();
    expect(seen).toEqual({ lost: 1, loads: 2 });
  } finally {
    await server.stop();
  }
});

test("a page whose code cannot be fetched loads again once, and a person's own reload tries afresh", async ({
  page,
}) => {
  const server = await startFixtureServer("held-rest", []);
  try {
    const seen = await losing(page, 3);
    const unfetched = page.waitForEvent("pageerror");
    await page.goto(`${server.origin}${BOOKMARKS.graph()}`);
    expect((await unfetched).message).toContain("dynamically imported module");
    expect(seen).toEqual({ lost: 2, loads: 2 });
    // The next load loses it a third time, and has its one more try to open with.
    await page.reload();
    await expect(page.getByRole("tab", { name: "Graph" })).toBeVisible();
    expect(seen).toEqual({ lost: 3, loads: 4 });
  } finally {
    await server.stop();
  }
});

test("a browser that refuses storage opens a run whose view's code was lost all the same", async () => {
  const server = await startFixtureServer("held-rest", []);
  // Chromium's own no-site-data setting, which refuses a page its storage outright.
  const profile = mkdtempSync(join(tmpdir(), "dag-ui-e2e-no-site-data-"));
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
    const page = await refusing.newPage();
    const seen = await losing(page, 1);
    await page.goto(`${server.origin}${BOOKMARKS.graph()}`);
    await expect(page.getByRole("tab", { name: "Graph" })).toBeVisible();
    expect(seen).toEqual({ lost: 1, loads: 2 });
    expect(
      await page.evaluate(() => {
        try {
          return window.sessionStorage.length >= 0;
        } catch {
          return false;
        }
      }),
    ).toBe(false);
  } finally {
    await refusing.close();
    rmSync(profile, { recursive: true, force: true });
    await server.stop();
  }
});
