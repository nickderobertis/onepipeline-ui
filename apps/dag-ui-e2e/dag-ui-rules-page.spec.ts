import { expect, type Locator, type Page, test } from "@playwright/test";
import { type FixtureServer, startFixtureServer } from "./fixture-server";
import {
  boxOf,
  detailPanel,
  openResult,
  resultOf,
  rulesPage,
  sessionAddress,
  transcriptOf,
} from "./llmlint-locators";
import {
  LINT_NODE,
  LINT_RUN,
  type LlmlintWorld,
  sessionsOf,
  startLlmlintWorld,
} from "./llmlint-world";
import { DESKTOP, PHONE, viewport } from "./viewports";

/**
 * The rules page journey: everything llmlint and llmlint-test recorded on this host,
 * from the sidebar and from a session's result.
 */

let world: LlmlintWorld | undefined;
let server: FixtureServer | undefined;

test.afterEach(async () => {
  await world?.stop();
  world = undefined;
  await server?.stop();
  server = undefined;
});

/** The one judge session of a world whose worker linted once. */
function judgeOf(of: LlmlintWorld) {
  const found = sessionsOf(of).find(({ role }) => role === "llmlint");
  if (found === undefined) throw new Error("a judge session");
  return found;
}

const tab = (page: Page, name: string): Locator =>
  rulesPage(page)
    .getByRole("navigation", { name: "llmlint" })
    .getByRole("link", { name, exact: true });

const runsTable = (page: Page): Locator =>
  rulesPage(page).getByRole("table", { name: "Runs, newest first" });

/** The rows of a table, its headings left out. */
const rowsOf = (table: Locator): Locator =>
  table.getByRole("row").filter({ has: table.page().getByRole("cell") });

/** The way to the node that made the run on screen. */
const madeBy = (page: Page): Locator =>
  rulesPage(page).getByRole("link", {
    name: `Open node ${LINT_NODE} of ${LINT_RUN}`,
  });

test("a failing rule in the panel leads to its history, and an evaluation there to the node that made it", async ({
  page,
}) => {
  world = await startLlmlintWorld("history", {
    lints: [{ id: "first", failing: 1, passing: 2 }],
  });
  const result = await openResult(page, world, judgeOf(world).historyId);
  await result
    .getByRole("region", { name: "Failures" })
    .getByRole("link", { name: "own_001" })
    .click();
  await expect(page).toHaveURL(/\/rules#\/rules\/.*own_001$/u);
  const history = rulesPage(page).getByRole("region", { name: /history/iu });
  const evaluations = rowsOf(history.getByRole("table"));
  await expect(evaluations).toHaveCount(1);
  const evaluation = evaluations.first();
  await expect(evaluation.getByRole("time")).toBeVisible();
  await expect(
    evaluation.getByRole("link", { name: "1 file, +24 −0" }),
  ).toBeVisible();
  await expect(evaluation).toContainText("Failed");
  await expect(evaluation).toContainText("src/payment.rs:4");

  await evaluation.getByRole("link", { name: "Run", exact: true }).click();
  await madeBy(page).click();
  await expect(page).toHaveURL(
    new RegExp(`/\\?run=${LINT_RUN}&node=${LINT_NODE}$`, "u"),
  );
  await expect(
    page.getByRole("region", { name: `Timeline for ${LINT_NODE}` }),
  ).toBeVisible();
});

test("a run made by no node, or in a run no longer here, names no node to open", async ({
  page,
}) => {
  world = await startLlmlintWorld("nameless", {
    lints: [{ id: "node", failing: 1, passing: 1 }],
  });
  const { runs } = world.work({
    lints: [
      { id: "observer", failing: 1, passing: 2, observer: true },
      { id: "removed", failing: 1, passing: 3, removed: true },
    ],
  });
  // The page reads who made a run apart from the run it draws, so both are waited for.
  const read: string[] = [];
  page.on("requestfinished", (request) => {
    if (new URL(request.url()).pathname.endsWith("/llmlint/run"))
      read.push(decodeURIComponent(request.url()));
  });
  await openResult(page, world, judgeOf(world).historyId);
  await resultOf(page).getByRole("link", { name: "Open run" }).click();
  await expect(madeBy(page)).toBeVisible();
  const run = rulesPage(page).getByRole("article", { name: "Run" });
  for (const [id, said] of [
    [runs.observer, "1 of 3 failed"],
    [runs.removed, "1 of 4 failed"],
  ] as const) {
    if (id == null) throw new Error("a recorded run");
    // Within the page as it is, which already knows the runs of this host.
    await page.evaluate((to) => {
      window.location.hash = to;
    }, `#/runs/${id}`);
    await expect(run).toContainText(said);
    await expect
      .poll(() => read.filter((url) => url.includes(id)).length)
      .toBeGreaterThanOrEqual(2);
    await expect(
      rulesPage(page).getByRole("link", { name: /^Open node/u }),
    ).toHaveCount(0);
  }
});

test("the sidebar opens the page, its entries inside its padding, titled llmlint", async ({
  page,
}) => {
  world = await startLlmlintWorld("sidebar", {
    lints: [{ id: "one", failing: 1, passing: 1 }],
  });
  await page.goto(`${world.server.origin}/?run=${LINT_RUN}&view=graph`);
  const nav = page.getByRole("navigation", { name: "Projects" });
  const entries = ["Host", "Action items", "Budgets", "Rules"].map((name) =>
    nav.getByRole("button", { name, exact: true }),
  );
  // The padding is what the box below them keeps.
  const inside = await boxOf(
    nav.getByRole("group").filter({ hasText: "Run kinds" }),
  );
  const boxes = await Promise.all(entries.map(boxOf));
  for (const box of boxes) {
    expect(box.x).toBeGreaterThanOrEqual(inside.x);
    expect(box.x + box.width).toBeLessThanOrEqual(inside.x + inside.width);
  }
  // Entries beside each other all stand the same distance apart.
  const gaps = boxes.flatMap((box, at) => {
    const next = boxes[at + 1];
    return next !== undefined && next.y === box.y
      ? [next.x - (box.x + box.width)]
      : [];
  });
  expect(new Set(gaps).size).toBe(1);

  await nav.getByRole("button", { name: "Rules", exact: true }).click();
  await expect(page).toHaveURL(/\/rules$/u);
  await expect(
    page.getByRole("heading", { name: "llmlint", exact: true }),
  ).toBeVisible();
  await expect(
    nav.getByRole("button", { name: "Rules", exact: true }),
  ).toHaveAttribute("aria-current", "page");
  await expect(rulesPage(page).getByText("1 run, 2 rules")).toBeVisible();
});

test("the sidebar's Host, a project and a run each leave the page for their own", async ({
  page,
}) => {
  // A host whose runs belong to projects, which no llmlint world's do.
  server = await startFixtureServer("rules-leaving", [
    "--project-centric-corpus",
  ]);
  await page.goto(`${server.origin}/?page=host`);
  const nav = page.getByRole("navigation", { name: "Projects" });
  /** Choose `entry` from one of the page's own views, and be at the app's root. */
  const leaveBy = async (entry: Locator, query: RegExp) => {
    await nav.getByRole("button", { name: "Rules", exact: true }).click();
    await tab(page, "Runs").click();
    await expect(page).toHaveURL(/\/rules(?:\?[^#]*)?#\/runs$/u);
    await entry.click();
    await expect(page).toHaveURL(
      ({ pathname, search, hash }) =>
        pathname === "/" && query.test(search) && hash === "",
    );
    await expect(rulesPage(page)).toHaveCount(0);
    await expect(
      nav.getByRole("button", { name: "Rules", exact: true }),
    ).not.toHaveAttribute("aria-current", "page");
  };

  await leaveBy(
    nav.getByRole("button", { name: "Host", exact: true }),
    /[?&]page=host\b/u,
  );
  await expect(
    page.getByRole("region", { name: "Host", exact: true }),
  ).toBeVisible();

  await leaveBy(
    nav.getByRole("button", { name: /shown runs$/u }).first(),
    /[?&]project=/u,
  );
  await expect(page.getByRole("heading", { name: "Outputs" })).toBeVisible();

  // Its runs, open under it since its page was, each marked with its state.
  await leaveBy(
    nav
      .getByRole("list", { name: /^Runs of /u })
      .getByRole("button")
      .filter({ has: page.getByRole("img") })
      .first(),
    /[?&]run=/u,
  );
  await expect(page.getByRole("region", { name: "Run header" })).toBeVisible();

  // And back is the view of the page that was left.
  await page.goBack();
  await expect(tab(page, "Runs")).toHaveAttribute("aria-current", "page");
});

test("each view has its own address, Refresh brings in a new run, and nothing is removed or updated here", async ({
  page,
}) => {
  world = await startLlmlintWorld("views", {
    lints: [{ id: "one", failing: 1, passing: 1 }],
    suites: ["rules"],
  });
  await page.goto(`${world.server.origin}/rules`);
  for (const [name, hash] of [
    ["Rules", "rules"],
    ["Runs", "runs"],
    ["Test cases", "cases"],
    ["Overview", "overview"],
  ] as const) {
    await tab(page, name).click();
    await expect(page).toHaveURL(new RegExp(`/rules#/${hash}$`, "u"));
    await expect(tab(page, name)).toHaveAttribute("aria-current", "page");
    await expect(
      rulesPage(page).getByRole("heading", { name, level: 1 }),
    ).toBeVisible();
  }
  await expect(tab(page, "Storage")).toHaveCount(0);
  await expect(page.getByText("Remove old runs")).toHaveCount(0);
  await expect(page.getByLabel("Main area updates")).toHaveCount(0);

  await page.goto(`${world.server.origin}/rules#/storage`);
  await expect(
    rulesPage(page).getByRole("heading", { name: "Overview", level: 1 }),
  ).toBeVisible();
  await expect(page.getByText(/storage/iu)).toHaveCount(0);

  await tab(page, "Runs").click();
  await expect(rowsOf(runsTable(page))).toHaveCount(1);
  await expect(rulesPage(page).getByText(/^Last updated/u)).toBeVisible();
  world.work({ lints: [{ id: "two", failing: 2, passing: 1 }] });
  await rulesPage(page).getByRole("button", { name: "Refresh" }).click();
  await expect(rowsOf(runsTable(page))).toHaveCount(2);
  await expect(
    rowsOf(runsTable(page)).filter({ hasText: "2 of 3 failed" }),
  ).toHaveCount(1);
});

test("one execution of llmlint-test shows its cases together, and opens the lint run of one", async ({
  page,
}) => {
  world = await startLlmlintWorld("suite", { suites: ["rules"] });
  await page.goto(`${world.server.origin}/rules`);
  await tab(page, "Test cases").click();
  await rulesPage(page).getByRole("link", { name: "Suite runs" }).click();
  await rulesPage(page)
    .getByRole("list", { name: "Suite runs, newest first" })
    .getByRole("link")
    .click();
  const suite = rulesPage(page).getByRole("article", { name: "Suite run" });
  await expect(suite).toContainText("2 of 2 cases as expected");
  await expect(madeBy(page)).toBeVisible();
  for (const name of ["bare_step", "named_step"])
    await expect(suite.getByRole("table")).toContainText(name);
  await suite
    .getByRole("row")
    .filter({ hasText: "named_step" })
    .getByRole("link", { name: "Lint run of named_step" })
    .click();
  await expect(
    rulesPage(page).getByText("Lint run of named_step"),
  ).toBeVisible();
  await expect(
    rulesPage(page).getByRole("article", { name: "Run" }),
  ).toContainText("1 of 1 failed");
});

test("with no llmlint-test to run the page has no word of test cases, and the rest works", async ({
  page,
}) => {
  world = await startLlmlintWorld(
    "llmlint-alone",
    { lints: [{ id: "one", failing: 1, passing: 1 }] },
    { tests: false },
  );
  await page.goto(`${world.server.origin}/rules`);
  await expect(rulesPage(page).getByText("1 run, 2 rules")).toBeVisible();
  for (const name of ["Overview", "Rules", "Runs"]) {
    await tab(page, name).click();
    await expect(
      rulesPage(page).getByRole("heading", { name, level: 1 }),
    ).toBeVisible();
    await expect(rulesPage(page).getByText(/\btests?\b/iu)).toHaveCount(0);
  }
  await rowsOf(runsTable(page)).getByRole("link").first().click();
  await expect(
    rulesPage(page).getByRole("article", { name: "Run" }),
  ).toContainText("1 of 2 failed");
});

test("a run links to its commit and a rule to its definition", async ({
  page,
}) => {
  world = await startLlmlintWorld(
    "links",
    { lints: [{ id: "one", failing: 1, passing: 1, shared: 2 }] },
    { onevcs: "linking" },
  );
  const result = await openResult(page, world, judgeOf(world).historyId);
  await result.getByText("acme/shared-rules").last().click();
  await expect(
    result.getByRole("link", { name: /^rules\/shared-2\.yml:\d+ in acme/u }),
  ).toHaveCount(2);
  await expect(
    result
      .getByRole("link", { name: /^rules\/shared-2\.yml:3 in acme/u })
      .first(),
  ).toHaveAttribute(
    "href",
    /^https:\/\/github\.com\/acme\/shared-rules\/blob\/[0-9a-f]{40}\/rules\/shared-2\.yml/u,
  );
  await result.getByRole("link", { name: "Open run" }).click();
  await expect(
    rulesPage(page).getByRole("link", { name: /^Commit [0-9a-f]{7}$/u }),
  ).toHaveAttribute(
    "href",
    /^https:\/\/github\.com\/acme\/storefront\/commit\/[0-9a-f]{40}$/u,
  );
});

test("with an onevcs too old to link the pages are whole and say once which version links need", async ({
  page,
}) => {
  world = await startLlmlintWorld(
    "no-links",
    { lints: [{ id: "one", failing: 1, passing: 1 }] },
    { onevcs: "before-link" },
  );
  await page.goto(`${world.server.origin}/rules`);
  await expect(rulesPage(page).getByText("1 run, 2 rules")).toBeVisible();
  await expect(
    rulesPage(page).getByText(/Links need onevcs 0\.80\.0 or later/u),
  ).toHaveCount(1);
  await tab(page, "Runs").click();
  await rowsOf(runsTable(page)).getByRole("link").first().click();
  const run = rulesPage(page).getByRole("article", { name: "Run" });
  await expect(run).toContainText("1 of 2 failed");
  await expect(run.getByRole("link", { name: /^Commit/u })).toHaveCount(0);
  await expect(rulesPage(page).getByText(/onevcs/u)).toHaveCount(0);
});

/** Look over every date: the test plugins' documents have fixed ones. */
const everyDate = (page: Page) =>
  rulesPage(page)
    .getByRole("combobox", { name: "Dates" })
    .selectOption({ label: "All dates" });

const suiteRuns = (page: Page): Locator =>
  rulesPage(page)
    .getByRole("list", { name: "Suite runs, newest first" })
    .getByRole("listitem");

/** Press Refresh until a plugin, asked behind an answer, has given what it holds. */
const untilGiven = (page: Page, given: () => Promise<void>) =>
  expect(async () => {
    await rulesPage(page).getByRole("button", { name: "Refresh" }).click();
    await given();
  }).toPass();

test("each tool's plugin adds its runs, suite runs and rules, each naming its source, also once it is out of reach", async ({
  page,
}) => {
  world = await startLlmlintWorld(
    "sources",
    {
      lints: [{ id: "one", failing: 1, passing: 1 }],
      suites: ["rules"],
    },
    { discovery: [] },
  );
  const { origin } = world.server;
  const shown = async () => {
    await page.goto(`${origin}/rules#/runs`);
    await everyDate(page);
    await untilGiven(page, () =>
      expect(
        rowsOf(runsTable(page)).filter({ hasText: "archive" }),
      ).toHaveCount(3, { timeout: 500 }),
    );
    await expect(
      rowsOf(runsTable(page)).filter({ hasText: "This machine" }),
    ).toHaveCount(1);
    await tab(page, "Test cases").click();
    await rulesPage(page).getByRole("link", { name: "Suite runs" }).click();
    await everyDate(page);
    await untilGiven(page, () =>
      expect(suiteRuns(page).filter({ hasText: "archive" })).toHaveCount(2, {
        timeout: 500,
      }),
    );
    await expect(
      suiteRuns(page).filter({ hasText: "This machine" }),
    ).toHaveCount(1);
  };
  await shown();
  await tab(page, "Rules").click();
  await everyDate(page);
  await rulesPage(page)
    .getByRole("combobox", { name: "Source" })
    .selectOption("archive");
  await expect(
    rulesPage(page).getByRole("table").first().getByRole("link").first(),
  ).toBeVisible();

  world.loseSources();
  await page.goto(`${origin}/rules#/runs`);
  const lost = (of: string) =>
    rulesPage(page).getByRole("list", { name: `Sources of ${of}` });
  // A plugin just asked is left alone a while, so it is found out a little later.
  await expect(async () => {
    await rulesPage(page).getByRole("button", { name: "Refresh" }).click();
    await expect(lost("llmlint’s runs")).toContainText(
      "archive, a source of llmlint’s runs, is unavailable: the service behind it cannot be reached.",
      { timeout: 500 },
    );
  }).toPass({ timeout: 25_000 });
  await shown();
  await expect(async () => {
    await rulesPage(page).getByRole("button", { name: "Refresh" }).click();
    await expect(lost("llmlint-test’s suite runs")).toContainText(
      "archive, a source of llmlint-test’s suite runs, is unavailable",
      { timeout: 500 },
    );
  }).toPass({ timeout: 25_000 });
});

test("a plugin's run that names a session and a file here puts no result on it and opens nothing", async ({
  page,
}) => {
  // What a hostile plugin names has to be known before it is registered.
  world = await startLlmlintWorld(
    "hostile",
    { workers: ["worker"] },
    { discovery: ["--path", "/etc/hostname", "--session", "@worker"] },
  );
  await page.goto(`${world.server.origin}/rules#/runs`);
  await everyDate(page);
  const theirs = rowsOf(runsTable(page)).filter({ hasText: "archive" });
  await untilGiven(page, () => expect(theirs).toHaveCount(3, { timeout: 500 }));

  const worker = sessionsOf(world).find(({ role }) => role === "worker");
  if (worker === undefined) throw new Error("the worker's session");
  // It is this very session their run says it had.
  const [named] = await Promise.all([
    page.waitForResponse((response) =>
      new URL(response.url()).pathname.endsWith("/llmlint/run"),
    ),
    theirs.first().getByRole("link").first().click(),
  ]);
  expect(await named.text()).toContain(`"session":"${worker.session}"`);

  await page.goto(sessionAddress(world, worker.historyId));
  await expect(transcriptOf(page)).toContainText("The step is done.");
  await expect(resultOf(page)).toHaveCount(0);

  await page.goto(`${world.server.origin}/rules#/runs`);
  await everyDate(page);
  await theirs.first().getByRole("link").first().click();
  const run = rulesPage(page).getByRole("article", { name: "Run" });
  await expect(run).toContainText("From archive");
  await expect(madeBy(page)).toHaveCount(0);
  // Whatever it names of this machine is shown and never an address.
  for (const link of await run.getByRole("link").all())
    expect(await link.getAttribute("href")).toMatch(/^(?:#\/|https?:)/u);
});

test("at phone width the panel and the page read and work by touch", async ({
  browser,
}) => {
  world = await startLlmlintWorld("phone", {
    lints: [{ id: "one", failing: 5, passing: 2, shared: 2 }],
  });
  const context = await browser.newContext({
    hasTouch: true,
    isMobile: true,
    viewport: { width: PHONE.width, height: PHONE.height },
  });
  try {
    const page = await context.newPage();
    const fits = async () =>
      expect(
        await page.evaluate(
          () => document.documentElement.scrollWidth - window.innerWidth,
        ),
      ).toBeLessThanOrEqual(0);
    const result = await openResult(page, world, judgeOf(world).historyId);
    await fits();
    await result.getByRole("button", { name: /^Show the other/u }).tap();
    await expect(
      result
        .getByRole("region", { name: "Failures" })
        .getByText("Failed", { exact: true }),
    ).toHaveCount(6);
    await result.getByText("acme/shared-rules").last().tap();
    await result
      .getByRole("list", { name: "Rules from acme/shared-rules" })
      .getByRole("link", { name: "shared_001" })
      .tap();
    await expect(detailPanel(page)).toHaveCount(0);
    await expect(rulesPage(page)).toContainText(
      "The change keeps to shared_001",
    );
    await fits();

    await page.getByRole("button", { name: "Open navigation" }).tap();
    await page
      .getByRole("navigation", { name: "Projects" })
      .getByRole("button", { name: "Rules", exact: true })
      .tap();
    await tab(page, "Runs").tap();
    await rowsOf(runsTable(page)).getByRole("link").first().tap();
    await expect(
      rulesPage(page).getByRole("article", { name: "Run" }),
    ).toContainText("6 of 9 failed");
    await fits();
    await madeBy(page).tap();
    await expect(page).toHaveURL(/node=payment/u);
  } finally {
    await context.close();
  }
});

for (const { name, width, height } of [DESKTOP, viewport("1024x768")])
  test(`at ${name} who made a run moves nothing on its page`, async ({
    page,
  }) => {
    world = await startLlmlintWorld(`made-by-${width}`, {
      lints: [{ id: "one", failing: 1, passing: 1 }],
    });
    await page.setViewportSize({ width, height });
    await page.goto(`${world.server.origin}/rules#/runs`);
    const heading = rulesPage(page).getByRole("heading", { level: 1 });
    const before = await boxOf(heading);
    await rowsOf(runsTable(page)).getByRole("link").first().click();
    await expect(madeBy(page)).toBeVisible();
    expect((await boxOf(heading)).y).toBe(before.y);
  });

test("a Rules page whose code does not arrive says so, and a reload brings it", async ({
  page,
}) => {
  world = await startLlmlintWorld("lost-page", {
    lints: [{ id: "one", failing: 1, passing: 1 }],
  });
  const code = /\/assets\/RulesPage-/u;
  // llmlint: ignore[e2e_not_mocked] nothing answers in the server's place: the request's connection is reset, a network condition no corpus can make happen for one request alone.
  await page.route(code, (route) => route.abort("connectionreset"));
  await page.goto(`${world.server.origin}/rules`);
  await expect(page.getByRole("alert")).toContainText(
    "The Rules page did not load. Reload to try again.",
  );
  await page.unroute(code);
  await page.reload();
  await expect(rulesPage(page).getByText("1 run, 2 rules")).toBeVisible();
});
