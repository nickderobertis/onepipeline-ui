import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { expect, type Locator, type Page, test } from "@playwright/test";
import { z } from "zod";
import {
  FIXTURE_COMMAND,
  type FixtureServer,
  startFixtureServer,
} from "./fixture-server";
import {
  loadRunRecords,
  SHOW_REST,
  turnGroupToggle,
} from "./observatory-locators";

/**
 * The files an agent changed, read in the browser over the real read API and the
 * records `fixtures/runs.mjs`'s `buildFileChangeRuns` writes as the engine does: a
 * worker whose last turn is still running until this file has its shell command edit
 * a real git worktree, then settles it. Each change is a line in the run's list, its
 * step's list and its conversation, and its diff is fetched only when it is opened.
 */

const factsSchema = z.object({
  run: z.string().min(1),
  node: z.string().min(1),
  session: z.string().min(1),
  worktree: z.string().min(1),
  diffLine: z.string().min(1),
  onlyCall: z.string().min(1),
  calls: z.array(z.string().min(1)).length(2),
  liveCommand: z.string().min(1),
  liveFiles: z.array(z.string().min(1)).min(5),
  changes: z.object({
    oneCall: z.string().min(1),
    severalCalls: z.string().min(1),
    noContent: z.string().min(1),
    lost: z.string().min(1),
    live: z.string().min(1),
  }),
  older: z.object({
    run: z.string().min(1),
    node: z.string().min(1),
    session: z.string().min(1),
  }),
});

const DESKTOP = { width: 1440, height: 900 };
const PHONE = { width: 390, height: 844 };
const SIZES = [DESKTOP, PHONE] as const;

let server: FixtureServer | undefined;
let facts: z.infer<typeof factsSchema>;

test.beforeAll(async () => {
  server = await startFixtureServer("file-changes", ["--file-changes-corpus"]);
  facts = factsSchema.parse(server.facts);
});

test.afterAll(async () => {
  await server?.stop();
  server = undefined;
});

function up(): FixtureServer {
  if (server === undefined) throw new Error("the fixture server is not up");
  return server;
}

/** One step of the live turn, through the corpus's own writer. */
function step(name: "edit" | "settle"): void {
  execFileSync(
    process.execPath,
    [
      FIXTURE_COMMAND,
      "--workspace",
      up().workspace,
      "--file-changes-step",
      name,
    ],
    { stdio: ["ignore", "inherit", "inherit"] },
  );
}

const nodeAddress = (extra = "") =>
  `${up().origin}/?run=${facts.run}&node=${facts.node}${extra}`;
const conversationAddress = () =>
  nodeAddress(`&event=dispatch.${facts.session}`);
const changeAddress = (id: string) => nodeAddress(`&event=~change~${id}`);

const nodeList = (page: Page) =>
  page.getByRole("region", { name: "Node transcript" });
const runList = (page: Page) =>
  page.getByRole("region", { name: "Run events" });
const workerTurn = (page: Page, turn: number) =>
  nodeList(page).getByRole("region", { name: `Worker turn ${turn}` });
/** One opened change. */
const opened = (page: Page) =>
  page.getByRole("region", { name: "File change", exact: true });
const diff = (page: Page) =>
  opened(page).getByRole("region", { name: "File changes" });

/** The step's list, with every row of its worker turns shown. */
async function openNode(page: Page): Promise<Locator> {
  await page.goto(nodeAddress());
  for (const turn of [1, 2, 3]) {
    const group = workerTurn(page, turn);
    await expect(group).toBeVisible();
    const toggle = turnGroupToggle(group);
    if ((await toggle.getAttribute("aria-expanded")) === "false")
      await toggle.click();
    const more = group.getByRole("button", { name: SHOW_REST });
    if ((await more.count()) > 0) await more.click();
  }
  return nodeList(page);
}

async function openRun(page: Page): Promise<Locator> {
  await page.goto(`${up().origin}/?run=${facts.run}&view=overall`);
  const list = runList(page);
  // The live journey settles this run, and a settled run offers its records.
  await loadRunRecords(page);
  await expect(
    list.getByRole("article", { name: "run-started" }),
  ).toBeVisible();
  return list;
}

async function openConversation(page: Page): Promise<Locator> {
  await page.goto(conversationAddress());
  const detail = page.getByRole("region", { name: "Timeline item detail" });
  await expect(
    detail.getByRole("article", { name: /^Turn / }).first(),
  ).toBeVisible();
  return detail;
}

/** The changes listed under each turn of a conversation that made any. */
const turnChanges = (conversation: Locator): Locator =>
  conversation.getByRole("list", { name: "File changes in this turn" });

// llmlint: ignore-block[e2e_uses_accessible_selectors] the criterion is which names fit, and the line's accessible name lists files whether or not they fit, so what is painted is read from its boxes.
/** The names a change line paints, and how many more it says it left out. */
async function paintedNames(
  line: Locator,
): Promise<{ names: string[]; leftOut: number; clipped: boolean }> {
  return line.evaluate((element) => {
    const painted = [...element.querySelectorAll("span")].filter(
      (span) =>
        span.childElementCount === 0 &&
        span.closest("[aria-hidden='true']") === null &&
        span.getBoundingClientRect().width > 0,
    );
    const names = painted.find((span) =>
      /^[\w-]+\.\w+(, [\w-]+\.\w+)*$/.test(span.textContent ?? ""),
    );
    const more = painted
      .map((span) => /and (\d+) more/.exec(span.textContent ?? "")?.[1])
      .find((count) => count !== undefined);
    return {
      names: (names?.textContent ?? "").split(", ").filter(Boolean),
      leftOut: Number(more ?? 0),
      clipped: names === undefined || names.scrollWidth > names.clientWidth + 1,
    };
  });
}
// llmlint: ignore-end[e2e_uses_accessible_selectors]

/** What a row is drawn on, once its transition, if it has one, has ended. */
async function background(row: Locator): Promise<string[][]> {
  const painted = (target: Locator) =>
    target.evaluate((element) => {
      const style = getComputedStyle(element);
      return [style.backgroundColor, style.backgroundImage];
    });
  return [await painted(row), await painted(row.getByRole("button"))];
}

async function setTheme(page: Page, theme: "dark" | "light"): Promise<void> {
  // llmlint: ignore[tests_mirror_real_usage] the page ships no theme control: it is served dark, and the design system's light palette is the document without its `dark` class, which is the palette this criterion names; every colour is then read from what the browser rendered.
  await page.evaluate((dark) => {
    document.documentElement.classList.toggle("dark", dark);
  }, theme === "dark");
}

/**
 * Every answer `page` is given from here on: each whole answer but a change's own,
 * as its text, each message of its event streams, and each change it asks for.
 */
async function recordAnswers(page: Page) {
  const lists: Promise<string>[] = [];
  const messages: string[] = [];
  const changes: string[] = [];
  page.on("response", (response) => {
    const { pathname } = new URL(response.url());
    if (!pathname.startsWith("/api/")) return;
    if (pathname.includes("/file-changes/")) changes.push(pathname);
    // An open stream has no whole body: its messages are read below.
    else if (
      response.headers()["content-type"]?.startsWith("text/event-stream") !==
      true
    )
      lists.push(response.text().catch(() => ""));
  });
  const network = await page.context().newCDPSession(page);
  await network.send("Network.enable");
  network.on("Network.eventSourceMessageReceived", ({ data }) =>
    messages.push(data),
  );
  return { lists, messages, changes };
}

// llmlint: ignore-block[e2e_uses_accessible_selectors] the criterion is that the icon is painted and the word is not: the icon is hidden from assistive technology and the word is the same to it either way, so both are read from their boxes. What a screen reader is given is asserted by role below.
test("each row of every list is its icon alone on a phone, its word kept for a screen reader", async ({
  page,
}) => {
  await page.setViewportSize(PHONE);
  for (const open of [openNode, openRun]) {
    const list = await open(page);
    const rows = await list
      .getByRole("button", { name: /^Open / })
      .evaluateAll((buttons) =>
        buttons
          .filter((button) => button.closest(".transcript-item") !== null)
          .map((button) => {
            const id = button.getAttribute("aria-describedby") ?? "";
            const label = document.getElementById(id);
            const word = label?.querySelector(".row-label-word");
            const icon = [...(label?.querySelectorAll("svg") ?? [])].filter(
              (svg) => svg.getBoundingClientRect().width > 0,
            );
            const box = word?.getBoundingClientRect();
            return {
              word: label?.textContent ?? "",
              icons: icon.length,
              wordDrawn: (box?.width ?? 99) > 1 || (box?.height ?? 99) > 1,
            };
          }),
      );
    expect(rows.length).toBeGreaterThan(3);
    for (const row of rows) {
      expect(row.word).toMatch(/^[A-Za-z]/);
      expect(row.icons, row.word).toBe(1);
      expect(row.wordDrawn, row.word).toBe(false);
    }
    // As a screen reader is given it: the button's description is the word.
    await expect(
      list.getByRole("button", { name: /totals\.ts/ }).first(),
    ).toHaveAccessibleDescription("Change");
  }
  // The conversation's own change lines are an icon with no word painted.
  const detail = await openConversation(page);
  const line = turnChanges(detail).getByRole("button").first();
  await expect(line).toContainText("+9007");
  await expect(line).toContainText("card-field.ts");
});
// llmlint: ignore-end[e2e_uses_accessible_selectors]

test("a change line shows both counts and a whole file name at either width", async ({
  page,
}) => {
  for (const size of SIZES) {
    await page.setViewportSize(size);
    for (const open of [openNode, openRun, openConversation]) {
      const scope = await open(page);
      const line = (
        open === openConversation
          ? turnChanges(scope).first().getByRole("button")
          : scope.getByRole("article", { name: /card-field\.ts/ })
      ).first();
      await expect(line).toContainText("+9007");
      await expect(line).toContainText("-2");
      await expect
        .poll(async () => paintedNames(line))
        .toMatchObject({ clipped: false });
      const { names, leftOut } = await paintedNames(line);
      expect(names[0]).toBe("card-field.ts");
      expect(names.length + leftOut).toBe(4);
    }
  }
});

test("a live worker's shell edit appears in every open view at its time, and opens as the diff git recorded, then and once the run settled", async ({
  browser,
}) => {
  const views = await Promise.all(
    SIZES.flatMap((size) =>
      [openRun, openNode, openConversation].map(async (open) => {
        const context = await browser.newContext({ viewport: size });
        const page = await context.newPage();
        const answers = await recordAnswers(page);
        const scope = await open(page);
        return { answers, context, open, page, scope, size };
      }),
    ),
  );
  const lineOf = ({ open, scope }: (typeof views)[number]) =>
    open === openConversation
      ? turnChanges(scope)
          .last()
          .getByRole("button")
          .filter({ hasText: `+${facts.liveFiles.length}` })
      : scope
          .getByRole("article", { name: /8 lines added and 8 lines removed/ })
          .first();
  for (const view of views) await expect(lineOf(view)).toHaveCount(0);

  const before = Date.now();
  step("edit");
  const after = Date.now();
  const fitted = new Map<string, number>();
  for (const view of views) {
    // No reload: each page was open before the edit.
    const line = lineOf(view);
    await expect(line).toBeVisible();
    await expect(line).toContainText("+8");
    await expect(line).toContainText("-8");
    await expect
      .poll(async () => paintedNames(line))
      .toMatchObject({ clipped: false });
    const { names, leftOut } = await paintedNames(line);
    expect(names.length).toBeGreaterThanOrEqual(1);
    expect(names.length + leftOut).toBe(facts.liveFiles.length);
    fitted.set(`${view.open.name}-${view.size.width}`, names.length);
  }
  for (const open of [openRun, openNode, openConversation])
    expect(fitted.get(`${open.name}-${PHONE.width}`)).toBeLessThan(
      fitted.get(`${open.name}-${DESKTOP.width}`) ?? 0,
    );

  for (const view of views) {
    expect(view.answers.changes, "no diff is asked for unopened").toEqual([]);
    const answered = [
      ...view.answers.messages,
      ...(await Promise.all(view.answers.lists)),
    ];
    // Both kinds of answer were read, and the change is in one of them.
    expect(view.answers.messages.length).toBeGreaterThan(0);
    expect(
      answered.some((answer) => answer.includes(facts.liveFiles[0] ?? "")),
    ).toBe(true);
    for (const answer of answered) {
      // The command itself holds the word it writes; a diff's own lines do not.
      expect(answer).not.toContain("diff --git");
      expect(answer).not.toContain("+export const tone");
    }
    const line = lineOf(view);
    await (view.open === openConversation
      ? line
      : line.getByRole("button")
    ).click();
    await expect(opened(view.page)).toContainText(
      `Changed while ${facts.liveCommand} ran.`,
    );
    const at = Date.parse(
      (await opened(view.page)
        .getByRole("time")
        .first()
        .getAttribute("datetime")) ?? "",
    );
    expect(at).toBeGreaterThanOrEqual(before - 1_000);
    expect(at).toBeLessThanOrEqual(after);
    await showsLiveDiff(view.page);
    expect(view.answers.changes).toHaveLength(1);
    await view.context.close();
  }

  // And the same change once the run settled and its worktree is gone.
  const page = await browser.newPage({ viewport: DESKTOP });
  await page.goto(changeAddress(facts.changes.live));
  await showsLiveDiff(page);
  step("settle");
  expect(existsSync(facts.worktree)).toBe(false);
  await page.reload();
  await expect(opened(page)).toContainText(facts.liveCommand);
  await showsLiveDiff(page);
  await page.goto(`${up().origin}/?run=${facts.run}&view=overall`);
  // A settled run reads its records when it is asked to.
  await loadRunRecords(page);
  const list = runList(page);
  await list
    .getByRole("button", { name: /8 lines added and 8 lines removed/ })
    .click();
  await showsLiveDiff(page);
  await page.close();
});

async function showsLiveDiff(page: Page): Promise<void> {
  for (const name of facts.liveFiles)
    await expect(
      diff(page).getByRole("region", { name: `src/${name}`, exact: true }),
    ).toBeAttached();
  const file = diff(page).getByRole("region", {
    name: "src/address-lines.ts",
    exact: true,
  });
  await expect(file).toContainText('export const tone = "quiet";');
  await expect(file).toContainText(`export const tone = "${facts.diffLine}";`);
}

test("no list, conversation or stream holds any of a change's diff", async ({
  page,
}) => {
  const run = `${up().origin}/api/v2/runs/${facts.run}`;
  const node = `scope=node&node=${facts.node}`;
  for (const read of [
    run,
    `${run}/timeline?scope=run`,
    `${run}/timeline?${node}`,
    `${run}/timeline/events?scope=run&limit=500`,
    `${run}/timeline/events?${node}&limit=500`,
    `${run}/timeline/node-stream?${node}`,
    `${run}/conversations/${facts.session}`,
  ]) {
    const answered = await page.request.get(read);
    expect(answered.ok(), read).toBe(true);
    const body = await answered.text();
    for (const line of [
      "diff --git",
      `// ${facts.diffLine}`,
      "Groups a card number",
    ])
      expect(body, `${read} holds ${line}`).not.toContain(line);
  }
  // And the route that does.
  const whole = await page.request.get(
    `${run}/file-changes/${facts.changes.oneCall}`,
  );
  expect(await whole.text()).toContain(`// ${facts.diffLine}`);
});

test("an opened diff colours its TypeScript and marks the changed words", async ({
  page,
}) => {
  await page.goto(changeAddress(facts.changes.oneCall));
  const file = diff(page).getByRole("region", {
    name: "src/payment/card-field.ts",
    exact: true,
  });
  await expect(file).toContainText("Groups a card number as it is typed.");
  const colour = async (text: string) => {
    // The element painting exactly this word, whose colour a reader sees.
    const token = file.getByText(text, { exact: true }).first();
    await expect(token).toBeVisible();
    return token.evaluate((element) => getComputedStyle(element).color);
  };
  await expect
    .poll(
      async () =>
        new Set([
          await colour("const"),
          await colour('"$1 "'),
          await colour("// Groups a card number as it is typed."),
        ]).size,
    )
    .toBe(3);
  // The word that changed in the line, apart from the words that did not.
  for (const word of ["no", "number"]) {
    const mark = file.getByText(word, { exact: true }).first();
    await expect(mark).toBeVisible();
    const [fill, around] = await mark.evaluate((element) => [
      getComputedStyle(element).backgroundColor,
      element.parentElement === null
        ? ""
        : getComputedStyle(element.parentElement).backgroundColor,
    ]);
    expect(fill, word).not.toBe(around);
  }
});

test("one open call is named, and of several none is", async ({ page }) => {
  // The lists and the conversation say how many ran; the drawer lists them alike.
  const several = "changed while 2 calls ran";
  for (const open of [openNode, openRun]) {
    const list = await open(page);
    await expect(
      list.getByRole("article", {
        name: new RegExp(`changed while ${facts.onlyCall} ran`),
      }),
    ).toBeVisible();
    const row = list.getByRole("article", { name: new RegExp(several) });
    await expect(row).toBeVisible();
    for (const call of facts.calls) {
      await expect(row).not.toContainText(call);
      await expect(row).not.toHaveAccessibleName(new RegExp(call));
    }
  }
  const detail = await openConversation(page);
  const changes = turnChanges(detail).first();
  await expect(changes).toContainText(`changed while ${facts.onlyCall} ran`);
  await expect(changes).toContainText(several);
  // No tool call of the conversation holds a change, whichever was running.
  for (const call of facts.calls) await expect(changes).not.toContainText(call);
  await changes.getByRole("button", { name: /totals\.ts/ }).click();
  await expect(opened(page)).toContainText(
    "Changed while 2 calls ran. The record does not say which of them made it.",
  );
  await expect(
    opened(page)
      .getByRole("list", { name: "Calls running at the time" })
      .getByRole("listitem"),
  ).toHaveText(facts.calls);

  await page.goto(changeAddress(facts.changes.oneCall));
  await expect(opened(page)).toContainText(
    `Changed while ${facts.onlyCall} ran.`,
  );
});

test("a change opens from its line, its address is shared, and back returns to the same place", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1440, height: 500 });
  const list = await openNode(page);
  const row = list.getByRole("button", { name: /totals\.ts/ });
  // The pointer on it first: a row scrolled only into the list's box can lie under
  // the list's own header, where reaching it to click scrolls the list.
  await row.hover();
  const place = async () => (await row.boundingBox())?.y;
  const before = await place();
  expect(before).toBeDefined();
  const address = page.url();
  await row.click();
  await expect(diff(page)).toContainText(facts.diffLine);
  expect(await place()).toBe(before);
  const shared = page.url();
  expect(shared).not.toBe(address);
  await page.goBack();
  await expect(opened(page)).toHaveCount(0);
  await expect(row).toBeVisible();
  expect(page.url()).toBe(address);
  await expect.poll(place).toBe(before);
  const reader = await page.context().newPage();
  await reader.goto(shared);
  await expect(diff(reader)).toContainText(facts.diffLine);
  await reader.close();
});

test("on a phone, a change opened and closed leaves the list filling the screen", async ({
  page,
}) => {
  await page.setViewportSize({ width: 390, height: 844 });
  const list = await openNode(page);
  const box = async () => {
    const placed = await list.boundingBox();
    return placed === null
      ? undefined
      : { top: placed.y, bottom: placed.y + placed.height };
  };
  const before = await box();
  expect(before?.bottom).toBe(844);
  await list.getByRole("button", { name: /totals\.ts/ }).click();
  await expect(diff(page)).toContainText(facts.diffLine);
  await page.getByRole("button", { name: "Close detail" }).click();
  await expect(opened(page)).toHaveCount(0);
  expect(await box()).toEqual(before);
});

test("a diff the connection dropped says so, and opens when tried again", async ({
  page,
}) => {
  const list = await openNode(page);
  await page.context().setOffline(true);
  await list.getByRole("button", { name: /totals\.ts/ }).click();
  const failed = opened(page).getByRole("alert");
  await expect(failed).toContainText("Change could not be read");
  await page.context().setOffline(false);
  await failed.getByRole("button", { name: "Try again" }).click();
  await expect(diff(page)).toContainText(facts.diffLine);
  await expect(failed).toHaveCount(0);
});

test("what was not kept or not recorded is said in plain words, and an older run opens as before", async ({
  page,
}) => {
  // Files left out of the diff say why, beside the one that has its lines.
  await page.goto(changeAddress(facts.changes.oneCall));
  for (const [name, why] of [
    ["art/card-front.png", "A binary file, so there are no lines to show."],
    ["data/statement.json", "Too large to keep, so its lines are not shown."],
    ["docs/later.md", "This session had already kept as much as it may"],
  ] as const)
    await expect(
      diff(page).getByRole("region", { name, exact: true }),
    ).toContainText(why);

  await page.goto(changeAddress(facts.changes.noContent));
  await expect(opened(page)).toContainText(
    "This run kept none of this change's lines, only which files changed.",
  );
  await expect(diff(page)).toContainText("src/payment/receipt.ts");

  await page.goto(changeAddress(facts.changes.lost));
  await expect(opened(page).getByRole("alert")).toContainText(
    "The history file that held this change is gone.",
  );
  await page.goto(
    changeAddress(facts.changes.oneCall.replace(/\.\d+$/, ".999")),
  );
  await expect(opened(page).getByRole("alert")).toContainText(
    "This run recorded no change by this address.",
  );

  // A turn that could not record its changes says so once, wherever it is read.
  const unrecorded =
    "File changes were not recorded: looking for them was taking too long.";
  for (const open of [openNode, openRun]) {
    const list = await open(page);
    await expect(list.getByRole("article", { name: unrecorded })).toHaveCount(
      1,
    );
    // The one whose history is gone, then the one recorded with history off.
    const unread = list.getByRole("article", {
      name: /What changed can no longer be read/,
    });
    await expect(unread).toHaveCount(2);
    await unread.last().getByRole("button").click();
    await expect(opened(page)).toContainText(
      "This run kept no record of what changed, only that something did.",
    );
  }
  const detail = await openConversation(page);
  await expect(turnChanges(detail).getByText(unrecorded)).toHaveCount(1);

  const { older } = facts;
  await page.goto(
    `${up().origin}/?run=${older.run}&node=${older.node}&event=dispatch.${older.session}`,
  );
  await expect(
    page.getByRole("region", { name: "Timeline item detail" }),
  ).toContainText("The dome is swept.");
  await expect(
    page.getByRole("list", { name: "File changes in this turn" }),
  ).toHaveCount(0);
});

test("a change's row is drawn on the same background as a tool call's, in every state, theme and width", async ({
  page,
}) => {
  for (const size of SIZES) {
    await page.setViewportSize(size);
    for (const open of [openNode, openRun]) {
      const list = await open(page);
      const change = list.getByRole("article", { name: /totals\.ts/ });
      const tool =
        open === openNode
          ? list.getByRole("article", { name: new RegExp(facts.onlyCall) })
          : list.getByRole("article", { name: /onepipeline status/ });
      // A tool call's row, and never the change that names the same call.
      const call = tool.filter({ hasNotText: "card-field.ts" }).first();
      const address = page.url();
      for (const theme of ["dark", "light"] as const) {
        const at = `${open.name} ${size.width} ${theme}`;
        await setTheme(page, theme);
        await page.mouse.move(0, 0);
        const rest = await background(call);
        expect(await background(change), `${at} at rest`).toEqual(rest);
        await call.hover();
        const hovered = await background(call);
        expect(hovered, `${at} hover changes a row`).not.toEqual(rest);
        await change.hover();
        expect(await background(change), `${at} hovered`).toEqual(hovered);
      }
      // Selected, each in turn: what is drawn is the same row with the same edge.
      const selected: unknown[] = [];
      for (const row of [call, change]) {
        await row.getByRole("button").click();
        await expect(row).toHaveAttribute("aria-current", "true");
        const drawn: unknown[] = [];
        for (const theme of ["dark", "light"] as const) {
          await setTheme(page, theme);
          await page.mouse.move(0, 0);
          drawn.push(await background(row));
        }
        selected.push(drawn);
        await page.goBack();
        await expect(page).toHaveURL(address);
      }
      expect(selected[1], `${open.name} ${size.width} selected`).toEqual(
        selected[0],
      );
    }
  }
});

test("file changes are their own entry in the event filter, shown until hidden", async ({
  page,
}) => {
  const list = await openRun(page);
  const row = list.getByRole("article", { name: /totals\.ts/ });
  await expect(row).toBeVisible();
  await list.getByText(/^Event types:/u).click();
  const entry = page.getByRole("checkbox", { name: /File changes/ });
  await expect(entry).toBeChecked();
  await entry.click();
  await expect(row).toHaveCount(0);
  await expect(
    list.getByRole("article", { name: "run-started" }),
  ).toBeVisible();
});
