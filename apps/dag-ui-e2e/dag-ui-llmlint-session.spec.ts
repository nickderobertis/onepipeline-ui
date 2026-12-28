import { expect, type Page, test } from "@playwright/test";
import {
  boxOf,
  detailPanel,
  nodeAddress,
  openResult,
  resultOf,
  rulesPage,
  sessionAddress,
  transcriptOf,
} from "./llmlint-locators";
import {
  LINT_RUN,
  type LlmlintWorld,
  sessionsOf,
  startLlmlintWorld,
} from "./llmlint-world";
import { unfoldTurns } from "./observatory-locators";
import { DESKTOP, PHONE, viewport } from "./viewports";

/**
 * The llmlint session journey: a session one of llmlint's judges had opens on what
 * llmlint decided, above its transcript.
 */

let world: LlmlintWorld | undefined;

test.afterEach(async () => {
  await world?.stop();
  world = undefined;
});

const judgesOf = (of: LlmlintWorld) =>
  sessionsOf(of).filter(({ role }) => role === "llmlint");

/** Twenty rules of two sources, ten failing, judged five to a session. */
const TEN_FAILURES = {
  id: "ten",
  failing: 9,
  passing: 3,
  shared: 8,
  batch: 5,
} as const;

test("every judge session of a lint opens on the same run, its own rules marked, from the node's timeline", async ({
  page,
}) => {
  world = await startLlmlintWorld("every-session", { lints: [TEN_FAILURES] });
  const judges = judgesOf(world);
  expect(judges).toHaveLength(4);
  await page.goto(nodeAddress(world));
  await unfoldTurns(page);
  await page.getByRole("button", { name: "Show all 4" }).click();
  const rows = page.getByRole("button", {
    name: /^Open node \(evaluate-each-rule/u,
  });
  await expect(rows).toHaveCount(judges.length);

  const marked = new Set<string>();
  for (let at = 0; at < judges.length; at += 1) {
    await rows.nth(at).click();
    const result = resultOf(page);
    await expect(result.getByText("10 of 20 failed")).toBeVisible();
    await expect(
      result.getByRole("link", { name: "Diff: 1 file, +24 −0" }),
    ).toBeVisible();
    await expect(
      result.getByRole("list", { name: "Outcomes" }).first(),
    ).toHaveText(/10 Failed.*0 Errored.*10 Passed/u);

    // Everything the run judged, and which of it this conversation did.
    await result.getByRole("button", { name: /^Show the other/u }).click();
    for (const source of ["acme/storefront", "acme/shared-rules"])
      await result
        .getByRole("group")
        .filter({ hasText: source })
        .getByText(source)
        .click();
    const rules = result
      .getByRole("list", { name: /^Rules from/u })
      .getByRole("listitem")
      .filter({ hasText: "Judged here" });
    await expect(rules).toHaveCount(5);
    for (const rule of await rules
      .getByRole("link", { name: /^(?:own|shared)_\d+$/u })
      .allTextContents())
      marked.add(rule);

    // The transcript is the one this session had, below it.
    await expect(transcriptOf(page)).toContainText("Evaluate each rule");
    await page.keyboard.press("Escape");
    await expect(detailPanel(page)).toHaveCount(0);
  }
  expect(marked.size).toBe(20);
});

test("a judge session of the run's own observer opens on its result from Overall", async ({
  page,
}) => {
  world = await startLlmlintWorld("overall", {
    lints: [{ id: "one", failing: 1, passing: 2, observer: true }],
  });
  await page.goto(`${world.server.origin}/?run=${LINT_RUN}&view=overall`);
  await page
    .getByRole("region", { name: "Graph timeline", exact: true })
    .getByRole("button", { name: "Expand timeline" })
    .click();
  const runLevel = page.getByRole("region", {
    name: "Run-level timeline",
    exact: true,
  });
  await runLevel.getByRole("button", { name: "Expand timeline" }).click();
  await runLevel
    .getByRole("button", { name: /^Run-level · observer/u })
    .first()
    .click();
  const result = resultOf(page);
  await expect(result.getByText("1 of 3 failed")).toBeVisible();
  await expect(
    result.getByText("The payment step does not say what the shopper can do"),
  ).toBeVisible();
});

test("the diff line and Open run lead to the full run, the first at its diff", async ({
  page,
}) => {
  world = await startLlmlintWorld("leads", { lints: [TEN_FAILURES] });
  const [judge] = judgesOf(world);
  if (judge === undefined) throw new Error("a judge session");
  // Narrow, where a run's diff stands under all of its failures.
  await page.setViewportSize({ width: 768, height: 900 });

  let result = await openResult(page, world, judge.historyId);
  await result.getByRole("link", { name: "Open run" }).click();
  await expect(page).toHaveURL(/\/rules#\/runs\/[^/?]+$/u);
  const run = rulesPage(page).getByRole("article", { name: "Run" });
  await expect(run.getByText("10 of 20 failed")).toBeInViewport();
  const diff = run.getByRole("region", { name: "Diff" });
  await expect(diff).toContainText("step 24 of the payment");
  await expect(diff).not.toBeInViewport();

  result = await openResult(page, world, judge.historyId);
  await result.getByRole("link", { name: /^Diff:/u }).click();
  await expect(page).toHaveURL(/\/rules#\/runs\/[^/?]+\?part=diff$/u);
  await expect(diff).toContainText("step 24 of the payment");
  await expect(diff).toBeInViewport();
});

for (const { name, width, height } of [
  DESKTOP,
  viewport("1440x900"),
  viewport("1024x768"),
  PHONE,
])
  test(`at ${name} the result stands above the transcript, in order, and scrolls with it`, async ({
    page,
  }) => {
    world = await startLlmlintWorld(`layout-${width}`, {
      lints: [TEN_FAILURES],
      workers: ["worker"],
    });
    const [judge] = judgesOf(world);
    const worker = sessionsOf(world).find(({ role }) => role === "worker");
    if (judge === undefined || worker === undefined)
      throw new Error("a judge's session and a worker's");
    await page.setViewportSize({ width, height });

    // The panel and the reading behind it, as they are for any other session.
    await page.goto(sessionAddress(world, worker.historyId));
    await expect(transcriptOf(page)).toBeVisible();
    const behind = [
      page.getByRole("region", { name: "Node timeline", exact: true }),
      page.getByRole("heading", { name: "Events" }),
    ];
    const placed = async () => ({
      panel: await boxOf(detailPanel(page)),
      behind: await Promise.all(behind.map(boxOf)),
    });
    const without = await placed();

    const result = await openResult(page, world, judge.historyId);
    expect(await placed()).toEqual(without);

    const top = async (locator: Parameters<typeof boxOf>[0]) =>
      (await boxOf(locator)).y;
    const heading = result.getByRole("link", { name: "Open run" });
    const parts = [
      heading,
      result.getByText("10 of 20 failed"),
      result.getByRole("region", { name: "Failures" }),
      result.getByRole("region", { name: "Rule set" }),
      transcriptOf(page),
    ];
    const tops = await Promise.all(parts.map(top));
    expect(tops).toEqual([...tops].sort((one, other) => one - other));
    // Nothing is cut off beside the panel's edge.
    const { x, width: wide } = without.panel;
    for (const part of parts) {
      const box = await boxOf(part);
      expect(box.x).toBeGreaterThanOrEqual(x);
      expect(box.x + box.width).toBeLessThanOrEqual(x + wide + 1);
    }

    // One scroll moves both by the same.
    await page.mouse.move(x + wide / 2, height / 2);
    await page.mouse.wheel(0, 200);
    const moved = async () => [
      (await top(heading)) - Math.min(...tops),
      (await top(transcriptOf(page))) - Math.max(...tops),
    ];
    await expect.poll(moved).toEqual([-200, -200]);
  });

test("ten failures show three and a link to the other seven, and every source starts closed", async ({
  page,
}) => {
  world = await startLlmlintWorld("folds", { lints: [TEN_FAILURES] });
  const [judge] = judgesOf(world);
  if (judge === undefined) throw new Error("a judge session");
  const result = await openResult(page, world, judge.historyId);
  const failures = result.getByRole("region", { name: "Failures" });
  const verdicts = failures.getByText("Failed", { exact: true });
  await expect(verdicts).toHaveCount(3);
  await expect(result.getByRole("list", { name: /^Rules from/u })).toHaveCount(
    0,
  );
  await failures
    .getByRole("button", { name: "Show the other 7 failed" })
    .click();
  await expect(verdicts).toHaveCount(10);
  await expect(
    failures.getByRole("button", { name: /^Show the other/u }),
  ).toHaveCount(0);
  await expect(page).toHaveURL(/event=harness\./u);

  await result.getByText("acme/shared-rules").last().click();
  const shared = result.getByRole("list", {
    name: "Rules from acme/shared-rules",
  });
  await expect(shared.getByRole("listitem")).toHaveCount(8);
});

test("a result read again for its links leaves open what the reader opened", async ({
  page,
}) => {
  // With no onevcs to make them the first answer lacks its links, so it is read again.
  world = await startLlmlintWorld("read-again", { lints: [TEN_FAILURES] });
  const [judge] = judgesOf(world);
  if (judge === undefined) throw new Error("a judge session");
  let read = 0;
  page.on("requestfinished", (request) => {
    if (new URL(request.url()).pathname.endsWith(`/runs/${LINT_RUN}/llmlint`))
      read += 1;
  });
  const result = await openResult(page, world, judge.historyId);
  await result.getByRole("button", { name: "Show the other 7 failed" }).click();
  await result.getByText("acme/shared-rules").last().click();
  const shared = result.getByRole("list", {
    name: "Rules from acme/shared-rules",
  });
  await expect(shared).toBeVisible();
  // The view as it stands now: one drawn anew in its place would not be this one.
  const drawn = await result
    .getByRole("article", { name: "Run" })
    .elementHandle();
  await expect.poll(() => read).toBe(2);
  // What the answer does to the page is done once two frames were drawn after it.
  await page.evaluate(
    () =>
      new Promise((done) =>
        requestAnimationFrame(() => requestAnimationFrame(done)),
      ),
  );
  expect(await drawn?.evaluate((element) => element.isConnected)).toBe(true);
  await expect(shared).toBeVisible();
  await expect(
    result.getByRole("button", { name: /^Show the other/u }),
  ).toHaveCount(0);
});

test("the conversation starts at the same place however many rules ran or failed", async ({
  page,
}) => {
  const served = await startLlmlintWorld("same-place", {
    lints: [
      { id: "few", failing: 3, passing: 1, shared: 8, batch: 200 },
      { id: "many", failing: 9, passing: 34, shared: 70, batch: 200 },
    ],
  });
  world = served;
  // In the browser's own font, and as a wider one would set it: where a line breaks is
  // the font's to decide, and no two hosts have the same.
  const starts = async (at: Page, historyId: string) => {
    await openResult(at, served, historyId);
    const found = [(await boxOf(transcriptOf(at))).y];
    for (const spacing of ["0.3px", "0.6px", "0.9px"]) {
      await at.evaluate((wider) => {
        document.body.style.letterSpacing = wider;
      }, spacing);
      found.push((await boxOf(transcriptOf(at))).y);
    }
    return found;
  };
  const [few, many] = judgesOf(served);
  if (few === undefined || many === undefined)
    throw new Error("a session of each lint");
  const first = await starts(page, few.historyId);
  await expect(resultOf(page)).toContainText("Rule set: 12 rules");
  await expect(resultOf(page)).toContainText("4 of 12 failed");
  const second = await starts(page, many.historyId);
  await expect(resultOf(page)).toContainText("Rule set: 113 rules");
  await expect(resultOf(page)).toContainText("10 of 113 failed");
  expect(second).toEqual(first);
});

test("two lints at the same moment in one directory each open on their own result", async ({
  page,
}) => {
  world = await startLlmlintWorld("same-moment", {
    lints: [
      { id: "one", failing: 1, passing: 3, together: "moment" },
      { id: "three", failing: 3, passing: 1, together: "moment" },
    ],
  });
  const said: string[] = [];
  for (const { historyId, session } of judgesOf(world)) {
    const result = await openResult(page, world, historyId);
    const failed = await result.getByText(/^\d of 4 failed$/u).innerText();
    said.push(failed);
    // The transcript's own verdicts are the count above it.
    const text = await transcriptOf(page).innerText();
    expect(text.match(/"holds": false/gu), session).toHaveLength(
      Number(failed[0]),
    );
  }
  expect(said.sort()).toEqual(["1 of 4 failed", "3 of 4 failed"]);
});

test("a session with no record says so and why, and a worker's or judge's says nothing", async ({
  page,
}) => {
  world = await startLlmlintWorld("no-record", {
    lints: [{ id: "off", failing: 1, passing: 0, recorded: false }],
    workers: ["worker", "judge"],
  });
  const [judge] = judgesOf(world);
  if (judge === undefined) throw new Error("a judge session");
  await page.goto(sessionAddress(world, judge.historyId));
  const result = resultOf(page);
  await expect(result).toContainText("Results not recorded");
  await expect(result).not.toContainText("older llmlint");
  await result
    .getByRole("button", { name: "Why there are no results" })
    .click();
  await expect(page.getByRole("tooltip")).toContainText("older llmlint");
  await expect(page.getByRole("tooltip")).toContainText("history was off");
  await expect(transcriptOf(page)).toBeVisible();

  for (const { role, historyId } of sessionsOf(world)) {
    if (role === "llmlint") continue;
    const agents = page.waitForResponse((response) =>
      response.url().endsWith("/agents"),
    );
    await page.goto(sessionAddress(world, historyId));
    // Once it is known whose session it is, there is still nothing of llmlint.
    await (await agents).finished();
    await expect(transcriptOf(page)).toContainText("The step is done.");
    await expect(result).toHaveCount(0);
  }
});

test("a history that cannot be read says its results are unavailable, over the transcript", async ({
  page,
}) => {
  world = await startLlmlintWorld("unreadable", {
    lints: [{ id: "lost", failing: 1, passing: 0 }],
  });
  world.breakHistory();
  const [judge] = judgesOf(world);
  if (judge === undefined) throw new Error("a judge session");
  await page.goto(sessionAddress(world, judge.historyId));
  const result = resultOf(page);
  await expect(result).toContainText("Results unavailable");
  await result
    .getByRole("button", { name: "Why there are no results" })
    .click();
  await expect(page.getByRole("tooltip")).not.toBeEmpty();
  await expect(transcriptOf(page)).toBeVisible();
});

test("a worker's llmlint-test judges open on their own lint run, Open run leading to its case", async ({
  page,
}) => {
  world = await startLlmlintWorld("tests", {
    lints: [{ id: "real", failing: 2, passing: 2 }],
    suites: ["rules"],
  });
  const opened: string[] = [];
  for (const { historyId } of judgesOf(world)) {
    const result = await openResult(page, world, historyId);
    if ((await result.getByText("2 of 4 failed").count()) > 0) continue;
    await expect(result.getByText("1 of 1 failed")).toBeVisible();
    await expect(result.getByText("Judged here").first()).toBeVisible();
    await result.getByRole("link", { name: "Open run" }).click();
    await expect(page).toHaveURL(/\/rules#\/cases\/suites\//u);
    const page_ = rulesPage(page);
    const lintRun = page_.getByText(/^Lint run of /u);
    await expect(lintRun).toBeVisible();
    opened.push(await lintRun.innerText());
    await expect(page_.getByRole("article", { name: "Run" })).toContainText(
      "1 of 1 failed",
    );
  }
  expect(opened.sort()).toEqual([
    "Lint run of bare_step",
    "Lint run of named_step",
  ]);

  // Only the lint of real work is among the runs.
  await rulesPage(page)
    .getByRole("link", { name: "Runs", exact: true })
    .click();
  const runs = rulesPage(page).getByRole("table", {
    name: "Runs, newest first",
  });
  await expect(runs.getByRole("row")).toHaveCount(2);
  await expect(runs).toContainText("2 of 4 failed");
});

test("a result's lines and conversations open where they are, for a lint and for a test's", async ({
  page,
}) => {
  world = await startLlmlintWorld("inside", {
    lints: [{ id: "real", failing: 2, passing: 2 }],
    suites: ["rules"],
  });
  for (const { historyId } of judgesOf(world)) {
    let result = await openResult(page, world, historyId);
    const line = result.getByRole("link", { name: "src/payment.rs:4" });
    await line.click();
    await expect(page).toHaveURL(/\?file=src%2Fpayment\.rs&line=4$/u);
    await expect(
      rulesPage(page)
        .getByRole("region", { name: "Diff" })
        .getByText("step 1 of the payment"),
    ).toBeInViewport();

    result = await openResult(page, world, historyId);
    await result.getByRole("link", { name: "Conversation" }).first().click();
    await expect(page).toHaveURL(/\/0\?rule=/u);
    // The judge's own words, on the page that explains the verdict by them.
    await expect(
      rulesPage(page)
        .getByRole("article", { name: /^Turn / })
        .getByText("Evaluate each rule against the target files"),
    ).toBeVisible();
  }
});

test("an llmlint member's own conversation opens on the result of the session it had, or says none is recorded", async ({
  page,
}) => {
  const served = await startLlmlintWorld("member", {
    lints: [
      { id: "one", failing: 1, passing: 2 },
      { id: "listed", failing: 2, passing: 2, member: "lint-listed" },
    ],
  });
  world = served;
  served.relay("lint-named", judgesOf(served)[0]?.session);
  // Its turns name no session, which is found by the member its own record names.
  served.relay("lint-listed");
  served.relay("lint-unnamed");
  const open = (conversation: string) =>
    page.goto(`${nodeAddress(served)}&event=dispatch.${conversation}`);
  await open("lint-named");
  await expect(resultOf(page).getByText("1 of 3 failed")).toBeVisible();
  await open("lint-listed");
  await expect(resultOf(page).getByText("2 of 4 failed")).toBeVisible();
  await open("lint-unnamed");
  await expect(resultOf(page)).toContainText("Results not recorded");
});

/** Drop the connection of every request `matching`, as a network does. */
async function lose(page: Page, matching: RegExp): Promise<void> {
  // llmlint: ignore[e2e_not_mocked] nothing answers in the server's place: the request's connection is reset, a network condition no corpus can make happen for one request alone.
  await page.route(matching, (route) => route.abort("connectionreset"));
}

test("a result or its code that does not arrive says so over the transcript, and one read later is there", async ({
  page,
}) => {
  world = await startLlmlintWorld("lost", {
    lints: [{ id: "one", failing: 1, passing: 2 }],
  });
  const [judge] = judgesOf(world);
  if (judge === undefined) throw new Error("a judge session");
  for (const lost of [/\/llmlint\?session=/u, /\/assets\/RunResult-/u]) {
    await lose(page, lost);
    await page.goto(sessionAddress(world, judge.historyId));
    await expect(resultOf(page)).toContainText("Results unavailable");
    await expect(transcriptOf(page)).toBeVisible();
    await page.unroute(lost);
    await openResult(page, world, judge.historyId);
  }
});

test("a session whose run's agents cannot be read shows its transcript, a member's saying its results are unavailable", async ({
  page,
}) => {
  world = await startLlmlintWorld("agents-lost", {
    lints: [{ id: "one", failing: 1, passing: 2 }],
  });
  world.relay("lint-unnamed");
  const [judge] = judgesOf(world);
  if (judge === undefined) throw new Error("a judge session");
  await lose(page, /\/agents$/u);
  await page.goto(sessionAddress(world, judge.historyId));
  await expect(transcriptOf(page)).toBeVisible();
  // Whose session it is cannot be known, so nothing is said of llmlint.
  await expect(resultOf(page)).toHaveCount(0);
  await page.goto(`${nodeAddress(world)}&event=dispatch.lint-unnamed`);
  await expect(resultOf(page)).toContainText("Results unavailable");
});

test("a result arriving late opens the panel at its top, and leaves a reader who scrolled where they are", async ({
  page,
}) => {
  const served = await startLlmlintWorld("late", {
    lints: [{ ...TEN_FAILURES, batch: 20 }],
  });
  world = served;
  const [judge] = judgesOf(served);
  if (judge === undefined) throw new Error("a judge session");
  let release = () => {};
  const held = async () => {
    const waiting = new Promise<void>((resolve) => {
      release = resolve;
    });
    // llmlint: ignore[e2e_not_mocked] the server's own answer is what arrives, only later: one request held on the network until the transcript is up, an order no corpus can make happen.
    await page.route(/\/llmlint\?session=/u, async (route) => {
      await waiting;
      await route.continue();
    });
    await page.goto(sessionAddress(served, judge.historyId));
    await expect(transcriptOf(page)).toBeVisible();
  };
  const run = resultOf(page).getByRole("article", { name: "Run" });

  await held();
  release();
  await expect(run.getByRole("link", { name: "Open run" })).toBeInViewport();
  // At its very top: nothing around it has scrolled away what stands above it.
  const scrolledAway = await resultOf(page).evaluate((result) => {
    let past = 0;
    for (let box = result.parentElement; box; box = box.parentElement)
      past += box.scrollTop;
    return past;
  });
  expect(scrolledAway).toBe(0);

  await page.unroute(/\/llmlint\?session=/u);
  await held();
  const panel = await boxOf(detailPanel(page));
  await page.mouse.move(panel.x + panel.width / 2, panel.y + 300);
  await page.mouse.wheel(0, 5_000);
  const last = transcriptOf(page).getByText("Cost");
  await expect(last).toBeInViewport();
  release();
  await expect(run).toBeAttached();
  await expect(last).toBeInViewport();
});
