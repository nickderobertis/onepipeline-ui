import { join } from "node:path";
import {
  dagConversationSchema,
  type RunTimeline,
  runTimelineSchema,
} from "@onepipeline-ui/dag-model";
import { expect, type Locator, type Page, test } from "@playwright/test";
import { z } from "zod";
import { type FixtureServer, startFixtureServer } from "./fixture-server";
import { appendRecords } from "./load/journal";
import { dispatchCards, unfoldTurns } from "./observatory-locators";

/**
 * Every event list read in the order things happened, oldest first, over the real
 * `onepipeline-api serve` and a live run others record into while its node works
 * (`fixtures/runs.mjs`'s `buildEventOrderRuns`): the node's list, the run's and a
 * conversation's; a live list opened at its newest event and followed; and the bar
 * over the events, measured against the list under it.
 */

const factsSchema = z.object({
  run: z.string().min(1),
  node: z.string().min(1),
  /** The second dispatch's own stream, and its worker's session. */
  stream: z.string().min(1),
  session: z.string().min(1),
});

let server: FixtureServer;
let facts: z.infer<typeof factsSchema>;

test.beforeAll(async () => {
  server = await startFixtureServer("event-order", ["--event-order-corpus"]);
  facts = factsSchema.parse(server.facts);
});

test.afterAll(async () => {
  await server.stop();
});

const nodeAddress = () =>
  `${server.origin}/?run=${facts.run}&node=${facts.node}`;
const runAddress = () => `${server.origin}/?run=${facts.run}&view=overall`;
const nodeList = (page: Page) =>
  page.getByRole("region", { name: "Node transcript" });
const runList = (page: Page) =>
  page.getByRole("region", { name: "Run events" });
const jump = (page: Page) =>
  page.getByRole("button", { name: "Jump to latest" });

/** One row a list draws: the record it stands for, and when that was made. */
interface Row {
  readonly id: string;
  readonly at: string | null;
  /** The dispatch card the row is in, where it is in one. */
  readonly card: string | null;
}

/** Every row `list` draws, top to bottom, each repeated loop opened to every pass. */
async function rowsOf(list: Locator): Promise<Row[]> {
  const folded = list.getByRole("button", { name: /^Show all \d+$/ });
  while ((await folded.count()) > 0) await folded.first().press("Enter");
  // llmlint: ignore-block[e2e_uses_accessible_selectors] the property is which served record each row stands for and which card holds it, and only the row's id and its ancestor carry those; the rows themselves are found by role.
  return list.getByRole("article").evaluateAll((all) =>
    all.map((row) => ({
      id: row.getAttribute("data-row-id") ?? "",
      at: row.querySelector("time")?.getAttribute("datetime") ?? null,
      card: row.closest(".dispatch-card")?.getAttribute("aria-label") ?? null,
    })),
  );
  // llmlint: ignore-end[e2e_uses_accessible_selectors]
}

/** Each served record's place: when it was made, then the order it was recorded in. */
function placesOf(
  timeline: RunTimeline,
): Map<string, readonly [number, number]> {
  return new Map(
    timeline.spans
      .flatMap((span) => span.events)
      .map((event) => [
        event.record_id ?? event.id,
        [Date.parse(event.at), event.journal_order ?? 0],
      ]),
  );
}

async function served(page: Page, query: string): Promise<RunTimeline> {
  const answer = await page.request.get(
    `${server.origin}/api/v2/runs/${facts.run}/timeline?${query}`,
  );
  return runTimelineSchema.parse(await answer.json());
}

/** `rows` run forward in time, and records of one instant in the order recorded. */
function expectAscending(
  rows: readonly Row[],
  places: ReadonlyMap<string, readonly [number, number]>,
): void {
  const times = rows.flatMap(({ at }) => (at === null ? [] : [Date.parse(at)]));
  expect(times.length).toBeGreaterThan(20);
  expect(times).toEqual([...times].sort((a, b) => a - b));
  const recorded = rows.flatMap(({ id }) => {
    const place = places.get(id);
    return place === undefined ? [] : [place];
  });
  expect(recorded.length).toBeGreaterThan(20);
  expect(recorded).toEqual(
    [...recorded].sort((a, b) => a[0] - b[0] || a[1] - b[1]),
  );
}

test("the node's list reads forward in time, a dispatch's card continued after each record made outside it", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto(nodeAddress());
  await unfoldTurns(page);
  const rows = await rowsOf(nodeList(page));
  const places = placesOf(await served(page, `scope=node&node=${facts.node}`));
  expectAscending(rows, places);

  // Both dispatches were interrupted, and each reads on in a card that says so.
  for (const n of [1, 2]) {
    const cards = dispatchCards(nodeList(page), n);
    expect(await cards.count()).toBeGreaterThan(2);
    await expect(cards.first()).toHaveAccessibleName(`Dispatch ${n}`);
    await expect(cards.nth(1)).toHaveAccessibleName(`Dispatch ${n}, continued`);
    await expect(cards.nth(1)).toContainText("same dispatch, from");
  }
  // The checks the node made meanwhile stand between the cards, in none: one inside
  // the first worker turn, one inside the ruling on it, one between the dispatches.
  const outside = (before: RegExp, after: RegExp) =>
    rows.some(
      ({ card }, at) =>
        card === null &&
        before.test(rows[at - 1]?.card ?? "") &&
        after.test(rows[at + 1]?.card ?? ""),
    );
  expect(outside(/^Dispatch 1/, /^Dispatch 1, continued$/)).toBe(true);
  expect(outside(/^Dispatch 2/, /^Dispatch 2, continued$/)).toBe(true);
  const first = nodeList(page);
  for (const name of [
    "Worker turn 1, continued",
    "Judge ruling on turn 1 · not done, continued",
  ])
    await expect(
      dispatchCards(first, 1)
        .getByRole("region", { name, exact: true })
        .first(),
    ).toBeVisible();
  // Every card of the first dispatch comes before any of the second's.
  const cards = rows.flatMap(({ card }) => (card === null ? [] : [card]));
  expect(
    cards.findLastIndex((card) => card.startsWith("Dispatch 1")),
  ).toBeLessThan(cards.findIndex((card) => card.startsWith("Dispatch 2")));
});

test("the run's list and a conversation's turns read forward in time", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto(runAddress());
  await expect(runList(page).getByRole("article").nth(20)).toBeAttached();
  expectAscending(
    await rowsOf(runList(page)),
    placesOf(await served(page, "scope=run")),
  );

  // The first dispatch's worker conversation whole, opened from its session's row.
  await page.goto(nodeAddress());
  await unfoldTurns(page);
  await dispatchCards(nodeList(page), 1)
    .getByRole("button", { name: /^Open worker \(/ })
    .press("Enter");
  const turns = page
    .getByRole("region", { name: "Timeline item detail" })
    .getByRole("article", { name: /^Turn / });
  await expect(turns.nth(1)).toBeAttached();
  // llmlint: ignore[e2e_uses_accessible_selectors] a turn's served id is what ties it to when it was taken, and only the package's `data-turn-id` carries it.
  const drawn = await turns.evaluateAll((all) =>
    all.map(
      (turn) =>
        turn.closest("[data-turn-id]")?.getAttribute("data-turn-id") ?? "",
    ),
  );
  const conversation = dagConversationSchema.parse(
    await (
      await page.request.get(
        `${server.origin}/api/v2/runs/${facts.run}/conversations/${drawn[0]?.replace(/\.\d+$/u, "")}`,
      )
    ).json(),
  ).conversation;
  const taken = new Map(
    conversation.turns.map((turn) => [turn.id, Date.parse(turn.timestamp)]),
  );
  const times = drawn.map((id) => taken.get(id));
  expect(times).not.toContain(undefined);
  expect(new Set(times).size).toBeGreaterThan(1);
  expect(times).toEqual([...times].sort((a, b) => (a ?? 0) - (b ?? 0)));
});

/** How many records this file has appended to each list, which numbers the next. */
const appended = { node: 0, run: 0 };

/**
 * What is recorded on the run, one after another: no kind twice in a row or in a
 * pattern, so the list folds none of them into a repeated block.
 */
const RUN_KINDS = [
  "setup-finished",
  "step-started",
  "step-settled",
  "scratch-retained",
  "branch-discovered",
  "release-probed",
  "release-observed",
  "scratch-removed",
  "lock-acquired",
  "fetch",
  "release-wait",
];

/** Record one more thing on the node's running turn, or on the run itself. */
function record(on: "node" | "run"): void {
  appended[on] += 1;
  const nth = appended[on];
  const stream = on === "node" ? facts.stream : `a-recording-host-${facts.run}`;
  appendRecords(join(server.workspace, "runs", facts.run, "events.jsonl"), [
    {
      v: 1,
      ts: new Date().toISOString(),
      stream,
      // Past every record the corpus wrote on either stream.
      seq: 10_000 + nth,
      ...(on === "node"
        ? {
            source: "agentgraph",
            kind: "turn-activity",
            labels: {
              run_id: facts.stream,
              node: facts.node,
              member: "worker",
              persona: "engineer",
              "onepipeline.run_id": facts.run,
              "onepipeline.node": facts.node,
              "onepipeline.persona": "engineer",
              session: facts.session,
            },
            payload: {
              kind: "tool_call",
              name: "Bash",
              detail: `check part ${nth}`,
              truncated: false,
              index: 10_000 + nth,
            },
          }
        : {
            source: "vcs",
            kind: RUN_KINDS[nth % RUN_KINDS.length],
            labels: { run_id: facts.run },
            payload: { remote: `mirror-${nth}` },
          }),
      artifacts: [],
    },
  ]);
}

/** The newest event of `list` is in view, at the end of it. */
async function expectAtNewest(list: Locator): Promise<void> {
  await expect(list.getByRole("article").last()).toBeInViewport();
  await expect(jump(list.page())).toHaveCount(0);
}

/** Where the list's oldest row on screen sits, to tell whether the view moved. */
async function placeOf(row: Locator): Promise<number> {
  const box = await row.boundingBox();
  if (box === null) throw new Error("the row is not drawn");
  return Math.round(box.y);
}

for (const size of [
  { width: 1440, height: 900 },
  { width: 390, height: 844 },
])
  for (const on of ["node", "run"] as const)
    test(`a ${on === "node" ? "running step" : "live run"} opens at its newest event and follows it until the reader scrolls up, at ${size.width}px`, async ({
      page,
    }) => {
      await page.setViewportSize(size);
      await page.goto(on === "node" ? nodeAddress() : runAddress());
      const list = on === "node" ? nodeList(page) : runList(page);
      const rows = list.getByRole("article");
      await expect(rows.first()).toBeAttached();
      if (on === "node")
        await expect(list).toHaveAttribute("aria-busy", "false");
      await expectAtNewest(list);

      // A reader at the newest event is kept there as more are recorded.
      const held = await rows.count();
      for (let n = 0; n < 3; n += 1) {
        record(on);
        await expect(rows).toHaveCount(held + n + 1);
        await expect(rows.last()).toBeInViewport();
      }
      await expectAtNewest(list);

      // Scrolled up, they are left where they are, and offered the way back.
      await rows.last().hover();
      await page.mouse.wheel(0, -260);
      await expect(jump(page)).toBeVisible();
      // Settled: a wheel's own motion is over before the place is read.
      await expect
        .poll(async () => {
          const before = await placeOf(rows.first());
          await page.waitForTimeout(150);
          return (await placeOf(rows.first())) - before;
        })
        .toBe(0);
      const place = await placeOf(rows.first());
      const count = await rows.count();
      for (let n = 0; n < 3; n += 1) {
        record(on);
        await expect(rows).toHaveCount(count + n + 1);
      }
      expect(await placeOf(rows.first())).toBe(place);
      await expect(jump(page)).toBeVisible();

      // Back at the newest by the control, from the keyboard, and following again.
      await jump(page).press("Enter");
      await expectAtNewest(list);
      record(on);
      await expect(rows).toHaveCount(count + 4);
      await expectAtNewest(list);
    });

/** A box's edges, in CSS pixels. */
async function edges(locator: Locator) {
  const box = await locator.boundingBox();
  if (box === null) throw new Error("not drawn");
  return {
    left: box.x,
    right: box.x + box.width,
    top: box.y,
    bottom: box.y + box.height,
    height: box.height,
  };
}

for (const size of [
  { width: 1920, height: 1080 },
  { width: 390, height: 844 },
])
  test(`the events header lines up with its list and is as tall as what it holds, at ${size.width}x${size.height}`, async ({
    page,
  }) => {
    await page.setViewportSize(size);
    for (const [address, list] of [
      [nodeAddress(), nodeList(page)],
      [runAddress(), runList(page)],
    ] as const) {
      await page.goto(address);
      await expect(list.getByRole("article").last()).toBeInViewport();
      // llmlint: ignore-block[e2e_uses_accessible_selectors] the criterion is the painted box of the bar, its parts and the list's outermost rows; a header inside a region has no banner role, and none of these boxes has a name of its own.
      const header = list.locator(".event-list-head");
      const parts = [header.locator("h3"), header.locator("summary")] as const;
      const row = list
        .locator("article.transcript-item, .dispatch-card")
        .last();
      const outer =
        (await list.locator(".dispatch-card").count()) > 0
          ? list.locator(".dispatch-card").last()
          : row;
      // llmlint: ignore-end[e2e_uses_accessible_selectors]
      const bar = await edges(header);
      const drawn = await edges(outer);
      expect(Math.abs(bar.left - drawn.left)).toBeLessThanOrEqual(1);
      expect(Math.abs(bar.right - drawn.right)).toBeLessThanOrEqual(1);

      const [title, filter] = [await edges(parts[0]), await edges(parts[1])];
      const around = await header.evaluate((element) => {
        const style = getComputedStyle(element);
        return [
          style.paddingTop,
          style.paddingBottom,
          style.borderTopWidth,
          style.borderBottomWidth,
        ].reduce((sum, width) => sum + Number.parseFloat(width), 0);
      });
      expect(bar.height).toBeLessThanOrEqual(
        Math.max(title.height, filter.height) + around + 0.5,
      );
      // Everything it holds is inside it, clear of the rest, and drawn whole.
      for (const part of [title, filter]) {
        expect(part.left).toBeGreaterThanOrEqual(bar.left);
        expect(part.right).toBeLessThanOrEqual(bar.right + 0.5);
        expect(part.top).toBeGreaterThanOrEqual(bar.top);
        expect(part.bottom).toBeLessThanOrEqual(bar.bottom);
      }
      expect(title.right).toBeLessThanOrEqual(filter.left);
      for (const part of parts)
        expect(
          await part.evaluate(
            (element) =>
              element.scrollWidth <= element.clientWidth &&
              element.scrollHeight <= element.clientHeight,
          ),
        ).toBe(true);
      expect(bar.left).toBeGreaterThanOrEqual(0);
      expect(bar.right).toBeLessThanOrEqual(size.width);
    }
  });
