import { readFileSync } from "node:fs";
import { join } from "node:path";
import {
  type RunTimeline,
  runTimelineSchema,
  type TimelineEvent,
  type TimelineSpan,
} from "@onepipeline-ui/dag-model";
import { expect, type Locator, type Page, test } from "@playwright/test";
import { z } from "zod";
import {
  type DrawerOpen,
  drawerOpenSchema,
  recordDrawerOpen,
  startDrawerOpen,
} from "./drawer-open";
import { type FixtureServer, startFixtureServer } from "./fixture-server";
import {
  type FocusFrame,
  MARKED,
  recorded,
  startRecording,
  stopRecording,
} from "./focus-recorder";
import { appendLines } from "./load/journal";
import {
  nodeTimelineHeld,
  openRepeatedLoops,
  revealRow,
} from "./observatory-locators";

/**
 * Every event and span that belongs to a conversation opens straight into that
 * conversation, with its own item marked and wholly in view below the pinned
 * Turns/Tools card, from the first frame — held for every kind the timeline
 * schema 18 table names (`docs/contract.md`), on the real `onepipeline-api serve`
 * over `fixtures/runs.mjs`'s `buildConversationFocusRuns`, in the record shapes a
 * host's runs carry.
 *
 * Each journey opens its row the way a reader does, by clicking it in the event
 * list or on the timeline, with a recorder sampling the drawer on every frame and
 * every mutation from before the click until two seconds after its transcript has
 * rendered. Nothing in a journey scrolls the drawer: where the marked item stands
 * is where the view put it.
 *
 * Its corpus is its own, served by a server this file starts, because three of
 * its journeys append to a live run while the drawer is open.
 */

const factsSchema = z.object({
  run: z.string().min(1),
  turns: z.number().int(),
  busyTurn: z.number().int(),
  busyReasoning: z.number().int(),
  longPromptTurn: z.number().int(),
  longReasoningTurn: z.number().int(),
  longReasoningIndex: z.number().int(),
  reviewTurns: z.number().int(),
  sessions: z.object({
    panels: z.string(),
    gapped: z.string(),
    reviewed: z.string(),
    drafted: z.string(),
    observer: z.string(),
    stopped: z.string(),
  }),
  pending: z.string(),
});
const pendingSchema = z.record(
  z.string(),
  z.object({ stream: z.string(), lines: z.array(z.string()) }),
);

let server: FixtureServer | undefined;
let facts: z.infer<typeof factsSchema>;

test.beforeAll(async () => {
  server = await startFixtureServer("conversation-focus", [
    "--conversation-focus-corpus",
  ]);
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

const NOT_YET = "This turn is not in the recorded transcript yet.";
const NO_LONGER = "This turn is no longer part of the recorded transcript.";

/** What the table says a row marks: a part, an entry, or the note in a turn's place. */
type Expected =
  | { readonly turn: string; readonly part: "prompt" | "answer" | "end" }
  | { readonly turn: string; readonly eventIndex: number }
  | { readonly turn: string; readonly toolCallId: string }
  | { readonly turn: string; readonly note: string };

/** A row of the served timeline, by what its record says. */
interface Wanted {
  readonly session: string;
  readonly kind: string;
  readonly turn?: number;
  readonly role?: "assistant" | "user";
  readonly index?: number;
}

/**
 * Each node's served timeline, read once for the corpus the server is serving.
 *
 * Every journey looks its record up in the same reading, and `panels`' is over a
 * megabyte: read and checked again per journey, it was a second or more of the
 * server's and this runner's time each, on a runner the other browser lanes share.
 * Only `relay`, and the rebuild that undoes it, change what is served, so each
 * drops what is held.
 */
const timelines = new Map<string, RunTimeline>();

async function nodeTimeline(page: Page, node: string): Promise<RunTimeline> {
  const held = timelines.get(node);
  if (held !== undefined) return held;
  const answer = await page.request.get(
    `${up().origin}/api/v2/runs/${facts.run}/timeline?scope=node&node=${node}`,
  );
  const timeline = runTimelineSchema.parse(await answer.json());
  timelines.set(node, timeline);
  return timeline;
}

/** The one record a reader opens, as the real server served it. */
async function served(
  page: Page,
  node: string,
  wanted: Wanted,
): Promise<TimelineEvent> {
  const stream = wanted.session.slice(0, wanted.session.lastIndexOf("."));
  const found = (await nodeTimeline(page, node)).spans
    .flatMap((span) => span.events)
    .find(
      (event) =>
        event.kind === wanted.kind &&
        event.stream === stream &&
        (wanted.turn === undefined || event.fields?.turn === wanted.turn) &&
        (wanted.role === undefined || event.fields?.role === wanted.role) &&
        (wanted.index === undefined || event.tool?.index === wanted.index),
    );
  if (found === undefined)
    throw new Error(`the corpus serves no ${JSON.stringify(wanted)}`);
  return found;
}

async function servedSpan(
  page: Page,
  node: string,
  conversation: string,
): Promise<TimelineSpan> {
  const span = (await nodeTimeline(page, node)).spans.find(
    (candidate) => candidate.reference?.value === conversation,
  );
  if (span === undefined) throw new Error(`no span draws ${conversation}`);
  return span;
}

/**
 * The read of `conversation` alone: the event list reads each shown dispatch's
 * judge conversation on its own, and a journey holding the conversation it
 * opens must not hold, or count, that read too.
 */
const readOf =
  (conversation: string) =>
  (url: URL): boolean =>
    url.pathname.endsWith(`/conversations/${conversation}`);

const list = (page: Page): Locator =>
  page.getByRole("region", { name: "Node transcript" });

async function openNode(page: Page, node: string): Promise<void> {
  await page.goto(`${up().origin}/?run=${facts.run}&node=${node}`);
  await expect(list(page).getByRole("article").first()).toBeVisible();
}

/** Which journey a measured opening of panels' worker conversation is. */
type Measured = "open-in-place" | "close-from-inside";

/**
 * Count the page's main-thread time from here, for the opening `measured` names
 * at this page's viewport: `dag-ui-drawer-open-thread-ms` is the median of them.
 */
async function startOpening(
  page: Page,
  measured: Measured,
): Promise<() => Promise<DrawerOpen>> {
  const size = page.viewportSize();
  if (size === null) throw new Error("the page has no viewport");
  return startDrawerOpen(
    page,
    drawerOpenSchema.shape.opening.parse(
      `${measured}-${size.width}x${size.height}`,
    ),
  );
}

/**
 * Click a row of the event list, the way a reader opens it; `measured` names an
 * opening whose cost to the page is counted from the click, and answers it.
 */
async function clickRow(
  page: Page,
  id: string,
  seq?: number,
  measured?: Measured,
): Promise<(() => Promise<DrawerOpen>) | undefined> {
  // llmlint: ignore-block[e2e_uses_accessible_selectors] a turn's start and close, and every activity of it, are read under the same few words, so the one record a journey opens is told apart only by the ids the list puts on its row — the record's own id and journal place, which are what the served timeline names it by.
  const row = list(page).locator(
    seq === undefined
      ? `article[data-row-id="${id}"]`
      : `article[data-row-id="${id}"][data-journal-seq="${seq}"]`,
  );
  // llmlint: ignore-end[e2e_uses_accessible_selectors]
  // A row not drawn yet is waited for until the node's whole read is held, so a
  // row a later page brings is not taken for a record the list draws no row of.
  // A row already drawn is not: waiting out every page and judge read for it
  // was the longest wait of a journey that opens it.
  if ((await row.count()) === 0) await nodeTimelineHeld(page);
  if ((await row.count()) === 0) await openRepeatedLoops(page);
  if ((await row.count()) === 0) {
    // A turn's own start and end are its group's span in the event list, never
    // a row of it: the record is opened by its address, as a link to it opens
    // it — pushed in place, so the recorder samples from before it opens.
    await startRecording(page);
    const cost =
      measured === undefined ? undefined : await startOpening(page, measured);
    // llmlint: ignore[tests_mirror_real_usage] the record has no row and no control in the list links to it, so its address is how a reader reaches it; a browser's history moving to that address is a `popstate` the app reads it from, and a reload would start a page the recorder has not sampled.
    await page.evaluate((record) => {
      const next = new URLSearchParams(window.location.search);
      next.set("event", record);
      window.history.pushState(null, "", `?${next}`);
      window.dispatchEvent(new PopStateEvent("popstate"));
    }, id);
    return cost;
  }
  // A row of a folded turn is shown by opening its turn, as a reader does.
  await revealRow(row);
  await startRecording(page);
  const cost =
    measured === undefined ? undefined : await startOpening(page, measured);
  await row.getByRole("button").first().click();
  return cost;
}

/**
 * How often a journey asks whether the drawer has rendered: Playwright's default
 * backs off to a second, which every journey here would add to its two seconds of
 * sampling after the render.
 */
const POLL = [100];

/**
 * Every sample until two seconds after the drawer's transcript rendered;
 * `rendered` is told the moment it is seen to have.
 */
async function settledFrames(
  page: Page,
  rendered?: () => Promise<void>,
): Promise<FocusFrame[]> {
  await expect
    .poll(async () => (await recorded(page)).some((frame) => frame.loaded), {
      message: "the drawer's transcript renders",
      intervals: POLL,
    })
    .toBe(true);
  await rendered?.();
  await page.waitForTimeout(2_000);
  return stopRecording(page);
}

function matches(mark: FocusFrame["mark"], expected: Expected): boolean {
  if (mark === undefined || mark.turn !== expected.turn) return false;
  if ("part" in expected) return mark.part === expected.part;
  if ("eventIndex" in expected)
    return mark.eventIndex === String(expected.eventIndex);
  if ("toolCallId" in expected) return mark.toolCallId === expected.toolCallId;
  return mark.note === expected.note;
}

/**
 * Hold the recorded frames, and the drawer as it stands, to the criterion: only
 * the conversation view, from the first frame the drawer drew; exactly one item
 * marked, the one the table names, open where it was collapsed; wholly inside the
 * scroll viewport and below the pinned card — or, for an item taller than the
 * space, its top at the card's edge and filling the rest; or, for a prompt the
 * package clamps, its top at the card's edge and its clamped box wholly in view —
 * what a tap at its top edge hits; and still, from the first painted frame of the
 * loaded transcript on.
 */
async function expectPlaced(
  page: Page,
  frames: readonly FocusFrame[],
  expected: Expected,
  { oversized = false, clamped = false, harness = false } = {},
): Promise<number> {
  const opened = frames.findIndex((frame) => frame.drawer);
  expect(opened, "the drawer opened").toBeGreaterThanOrEqual(0);
  const drawn = frames.slice(opened);
  expect(
    drawn.filter((frame) => frame.eventView),
    "an event heading, badge or field list was drawn",
  ).toEqual([]);
  expect(
    drawn.filter((frame) => !frame.drawer || !frame.conversation),
    "a sample after the click showed something other than the conversation view",
  ).toEqual([]);
  const painted = drawn.filter((frame) => frame.source === "frame");
  const first = painted.findIndex((frame) => frame.loaded);
  expect(first, "a frame painted the loaded transcript").toBeGreaterThanOrEqual(
    0,
  );
  const loaded = painted.slice(first);
  const entry = "eventIndex" in expected || "toolCallId" in expected;
  for (const [index, frame] of loaded.entries()) {
    const at = `frame ${index} of the loaded transcript (t=${Math.round(frame.at)}ms)`;
    expect(frame.marked, `${at}: exactly one item is marked`).toBe(1);
    expect(
      matches(frame.mark, expected),
      `${at}: marked ${JSON.stringify(frame.mark)}, not ${JSON.stringify(expected)}`,
    ).toBe(true);
    const { mark, viewport } = frame;
    if (mark === undefined || viewport === undefined)
      throw new Error(
        `${at}: the drawer has no marked item or scroll viewport`,
      );
    // A harness record pins no card of its own: its edge is the viewport's top.
    const edge = harness ? viewport.top : frame.cardBottom;
    if (edge === undefined)
      throw new Error(`${at}: the pinned card is not drawn`);
    const where = `${at}: ${JSON.stringify({ top: mark.top, bottom: mark.bottom, edge, viewport })}`;
    if (oversized) {
      expect(
        Math.abs(mark.top - edge),
        `${where}: its top is at the card's edge`,
      ).toBeLessThanOrEqual(1);
      expect(
        mark.bottom,
        `${where}: it fills the visible area`,
      ).toBeGreaterThan(viewport.bottom);
    } else if (clamped) {
      expect(
        Math.abs(mark.top - edge),
        `${where}: its top is at the card's edge`,
      ).toBeLessThanOrEqual(1);
      expect(
        mark.bottom,
        `${where}: its clamped box ends inside the viewport`,
      ).toBeLessThanOrEqual(viewport.bottom + 0.5);
    } else {
      expect(
        mark.top,
        `${where}: its top is below the card`,
      ).toBeGreaterThanOrEqual(edge - 0.5);
      expect(
        mark.bottom,
        `${where}: its bottom is inside the viewport`,
      ).toBeLessThanOrEqual(viewport.bottom + 0.5);
    }
    expect(
      mark.top,
      `${where}: its top is inside the viewport`,
    ).toBeGreaterThanOrEqual(viewport.top - 0.5);
    expect(mark.hit, `${at}: a tap at its top edge hits it`).toBe(true);
    if (entry) expect(mark.open, `${at}: the marked entry is open`).toBe(true);
  }
  const tops = new Set(loaded.map((frame) => Math.round(frame.mark?.top ?? 0)));
  expect(
    [...tops],
    `the marked item moved after it was painted: ${JSON.stringify(
      painted
        .slice(Math.max(0, first - 2), first + 4)
        .map((frame) => [
          Math.round(frame.at),
          frame.loaded,
          frame.mark?.top,
          frame.cardBottom,
          frame.viewport?.top,
        ]),
    )}`,
  ).toHaveLength(1);

  // And the drawer as it stands once sampling ends holds one mark, no other.
  // llmlint: ignore-block[e2e_uses_accessible_selectors] `aria-current` inside a turn (`data-turn-id`) is the package's own mark of the opened item, and the criterion is about that one element.
  const marked = page
    .getByRole("region", { name: "Timeline item detail" })
    .locator(MARKED);
  // llmlint: ignore-end[e2e_uses_accessible_selectors]
  await expect(marked).toHaveCount(1);
  const last = loaded.at(-1)?.mark;
  if (last === undefined) throw new Error("no loaded frame was sampled");
  return last.top;
}

/** Open one record of `node`'s event list on screen, and hold where it lands. */
async function openAt(
  page: Page,
  node: string,
  wanted: Wanted,
  expected: (event: TimelineEvent) => Expected,
  options: { oversized?: boolean; clamped?: boolean } = {},
): Promise<void> {
  const event = await served(page, node, wanted);
  await clickRow(page, event.record_id ?? event.id, event.seq);
  await expectPlaced(page, await settledFrames(page), expected(event), options);
}

/** Load `node`'s event list, then open one record of it and hold where it lands. */
async function opensAt(
  page: Page,
  node: string,
  wanted: Wanted,
  expected: (event: TimelineEvent) => Expected,
  options: { oversized?: boolean; clamped?: boolean } = {},
): Promise<void> {
  // The record is looked up before the page loads, as a reader's list is read
  // before they click: the click then waits on the list's reads as it always has.
  await served(page, node, wanted);
  await openNode(page, node);
  await openAt(page, node, wanted, expected, options);
}

const turnId = (session: string, turn: number) => `${session}.${turn - 1}`;

/** Append the records a live dispatch had not relayed, as its writer does. */
function relay(name: string): void {
  const pending = pendingSchema.parse(
    JSON.parse(readFileSync(join(up().workspace, facts.pending), "utf8")),
  )[name];
  if (pending === undefined) throw new Error(`nothing held back as ${name}`);
  timelines.clear();
  appendLines(
    join(up().workspace, "runs", facts.run, "events.jsonl"),
    pending.lines,
  );
}

/**
 * Open a row whose turn the transcript lacks, hold the note standing in its place,
 * then let the turn arrive and hold that its prompt takes the mark where the note
 * stood, with nothing in the journey scrolling.
 */
async function arrivesInPlace(
  page: Page,
  node: string,
  wanted: Wanted,
  turn: string,
  held: string,
): Promise<void> {
  await opensAt(page, node, wanted, () => ({ turn, note: NOT_YET }));
  const note = (await recorded(page)).at(-1)?.mark?.top;
  await startRecording(page);
  relay(held);
  await expect
    .poll(
      async () =>
        (await recorded(page)).some((frame) =>
          matches(frame.mark, { turn, part: "prompt" }),
        ),
      {
        message: "the turn arrives and takes the mark",
        timeout: 20_000,
        intervals: POLL,
      },
    )
    .toBe(true);
  await page.waitForTimeout(2_000);
  const frames = (await stopRecording(page)).filter(
    (frame) => frame.source === "frame",
  );
  const arrived = frames.findIndex((frame) =>
    matches(frame.mark, { turn, part: "prompt" }),
  );
  const after = frames.slice(arrived);
  for (const frame of after) {
    expect(frame.marked, "exactly one item is marked").toBe(1);
    expect(matches(frame.mark, { turn, part: "prompt" })).toBe(true);
    expect(
      Math.abs((frame.mark?.top ?? 0) - (note ?? Number.NaN)),
      "the prompt stands where the note stood",
    ).toBeLessThanOrEqual(0.5);
  }
  await expect(page.getByText(NOT_YET)).toHaveCount(0);
  // The appended records would stay appended; the next journey reads the corpus
  // fresh, which only a restart writes.
  await up().stopServing();
  await up().serveRebuilt();
  timelines.clear();
}

/**
 * One record opened from the node's event list already on screen, held where it
 * lands, and its drawer closed again.
 *
 * The records of one node open from one page load: every cold start of the app
 * is seconds on a loaded runner, and opening a second record is the reader's own
 * path from the first. Each closes its drawer before the next is clicked, so the
 * next one is sampled from a closed drawer as a cold one is — every frame from
 * the click on is that record's. Each sampled opening holds the page some
 * seconds, so a node's records are split across journeys of five or so, which
 * keeps each well inside its time on a loaded runner.
 */
type Opening = readonly [name: string, open: (page: Page) => Promise<void>];

/** Close the drawer from its own Close, and wait for it to be gone. */
async function closeDetail(page: Page): Promise<void> {
  const drawer = page.getByRole("complementary", { name: "Item detail panel" });
  await drawer.getByRole("button", { name: "Close detail" }).click();
  await expect(drawer).toHaveCount(0);
}

/** Open each of `openings` in turn on `node`'s list, from one page load. */
async function openEach(
  page: Page,
  node: string,
  openings: readonly Opening[],
): Promise<void> {
  // The node's served timeline is read before the page loads, as each journey
  // read its record before loading the page when it loaded its own.
  await nodeTimeline(page, node);
  await openNode(page, node);
  for (const [name, open] of openings)
    await test.step(name, async () => {
      await open(page);
      await closeDetail(page);
    });
}

/**
 * `conversation`'s span on `node` opens at its first turn's prompt; where it is
 * `measured`, what the opening cost the page is recorded under that name.
 */
const spanOpening = (
  name: string,
  node: string,
  conversation: () => string,
  measured?: Measured,
): Opening => [
  `${name}'s conversation span opens at its first turn's prompt`,
  async (page) => {
    const span = await servedSpan(page, node, conversation());
    const cost = await clickRow(page, span.id, undefined, measured);
    const frames = await settledFrames(page, async () => {
      if (cost !== undefined) recordDrawerOpen(await cost());
    });
    await expectPlaced(page, frames, {
      turn: `${conversation()}.0`,
      part: "prompt",
    });
  },
];

/** The activity rows of panels' worker turns. */
const PANELS_ACTIVITY: readonly Opening[] = [
  [
    "a tool call opens at that call, open",
    (page) =>
      openAt(
        page,
        "panels",
        {
          session: facts.sessions.panels,
          kind: "turn-activity",
          turn: undefined,
          index: 4,
        },
        (event) => ({
          turn: event.tool?.turn ?? "",
          toolCallId: event.tool?.tool_call_id ?? "",
        }),
      ),
  ],
  [
    "an agent message opens at that message",
    (page) =>
      openAt(
        page,
        "panels",
        { session: facts.sessions.panels, kind: "turn-activity", index: 6 },
        (event) => ({ turn: event.tool?.turn ?? "", eventIndex: 6 }),
      ),
  ],
  [
    "an agent's final message opens at its turn's answer",
    (page) =>
      openAt(
        page,
        "panels",
        { session: facts.sessions.panels, kind: "turn-activity", index: 7 },
        (event) => ({ turn: event.tool?.turn ?? "", part: "answer" }),
      ),
  ],
];

/** The reasoning items of panels' worker turns. */
const PANELS_REASONING: readonly Opening[] = [
  [
    "a reasoning item past index 80 in a turn of fifty calls opens at it, open",
    (page) =>
      openAt(
        page,
        "panels",
        {
          session: facts.sessions.panels,
          kind: "turn-activity",
          index: facts.busyReasoning,
        },
        () => ({
          turn: turnId(facts.sessions.panels, facts.busyTurn),
          eventIndex: facts.busyReasoning,
        }),
      ),
  ],
  [
    "a reasoning item of several screens fills the view from the card's edge",
    async (page) => {
      const session = facts.sessions.panels;
      const busy = await served(page, "panels", {
        session,
        kind: "turn-activity",
        index: facts.longReasoningIndex,
      });
      // The one at that index inside the long-reasoning turn, not the first turn's.
      const timeline = await nodeTimeline(page, "panels");
      const event = timeline.spans
        .flatMap((span) => span.events)
        .find(
          (candidate) =>
            candidate.kind === "turn-activity" &&
            candidate.tool?.index === facts.longReasoningIndex &&
            candidate.tool.turn === turnId(session, facts.longReasoningTurn),
        );
      if (event === undefined || busy === undefined)
        throw new Error("the corpus has no long reasoning item");
      await clickRow(page, event.record_id ?? event.id, event.seq);
      await expectPlaced(
        page,
        await settledFrames(page),
        {
          turn: turnId(session, facts.longReasoningTurn),
          eventIndex: facts.longReasoningIndex,
        },
        { oversized: true },
      );
    },
  ],
];

/** The records that open and close a worker turn, and the message between. */
const PANELS_TURNS: readonly Opening[] = [
  ...(
    [
      ["turn-started", "prompt"],
      ["turn-message", "answer"],
      ["turn-completed", "end"],
    ] as const
  ).map(
    ([kind, part]): Opening => [
      `an agent ${kind} opens at its turn's ${part}`,
      (page) =>
        openAt(
          page,
          "panels",
          { session: facts.sessions.panels, kind, turn: 10, role: "assistant" },
          () => ({ turn: turnId(facts.sessions.panels, 10), part }),
        ),
    ],
  ),
];

/**
 * The marked prompt, clamped to the package's first lines, shows the rest in
 * place from its own "Show full prompt": its top stays where the opening put it
 * and the whole prompt then runs past the visible area.
 */
async function expandsInPlace(page: Page): Promise<void> {
  // llmlint: ignore-block[e2e_uses_accessible_selectors] `aria-current` on a turn's part is the package's only mark of the opened prompt, and the toggle under test is the one inside that prompt, not another turn's.
  const prompt = page
    .getByRole("region", { name: "Timeline item detail" })
    .locator(MARKED);
  // llmlint: ignore-end[e2e_uses_accessible_selectors]
  const show = prompt.getByRole("button", { name: "Show full prompt" });
  await expect(show).toBeInViewport();
  await expect(show).toHaveAttribute("aria-expanded", "false");
  const clamped = await prompt.boundingBox();
  if (clamped === null) throw new Error("the marked prompt is not drawn");
  await show.click();
  await expect(
    prompt.getByRole("button", { name: "Show less" }),
  ).toHaveAttribute("aria-expanded", "true");
  const whole = await prompt.boundingBox();
  if (whole === null) throw new Error("the marked prompt is not drawn");
  expect(
    Math.abs(whole.y - clamped.y),
    "the prompt's top stays where it opened",
  ).toBeLessThanOrEqual(1);
  expect(
    whole.y + whole.height,
    "the whole prompt runs past the visible area",
  ).toBeGreaterThan(page.viewportSize()?.height ?? Number.POSITIVE_INFINITY);
}

/** Panels' long prompt, and the supervisor's message a prompt became. */
const PANELS_PROMPTS: readonly Opening[] = [
  [
    // Clamped by the package to twelve lines behind "Show full prompt", so the
    // whole of what was opened lies below the card rather than past the fold.
    "a prompt of several screens opens clamped at the card's edge, and shows whole in place",
    async (page) => {
      await openAt(
        page,
        "panels",
        {
          session: facts.sessions.panels,
          kind: "turn-started",
          turn: facts.longPromptTurn,
          role: "assistant",
        },
        () => ({
          turn: turnId(facts.sessions.panels, facts.longPromptTurn),
          part: "prompt",
        }),
        { clamped: true },
      );
      await expandsInPlace(page);
    },
  ],
  [
    "a supervisor's message opens at the prompt it became",
    (page) =>
      openAt(
        page,
        "panels",
        {
          session: facts.sessions.panels,
          kind: "turn-message",
          turn: 10,
          role: "user",
        },
        () => ({ turn: turnId(facts.sessions.panels, 11), part: "prompt" }),
      ),
  ],
];

/**
 * The worker's whole span, then the supervisor's records of a running dispatch.
 * The span opens first, straight after the page loads, as its own journey always
 * opened it: its pages are still arriving then, which is the opening it holds.
 */
const PANELS_SUPERVISED: readonly Opening[] = [
  spanOpening(
    "a worker",
    "panels",
    () => facts.sessions.panels,
    "open-in-place",
  ),
  ...(["turn-started", "turn-completed"] as const).map(
    (kind): Opening => [
      `a running dispatch's supervisor ${kind} opens at the reply it judges`,
      (page) =>
        openAt(
          page,
          "panels",
          { session: facts.sessions.panels, kind, turn: 10, role: "user" },
          () => ({ turn: turnId(facts.sessions.panels, 10), part: "end" }),
        ),
    ],
  ),
];

const REVIEWED: readonly Opening[] = [
  ...(
    [
      ["turn-started", "prompt"],
      ["turn-completed", "end"],
    ] as const
  ).map(
    ([kind, part]): Opening => [
      `a settled dispatch's supervisor ${kind} opens its judge turn's ${part}`,
      (page) =>
        openAt(
          page,
          "reviewed",
          { session: facts.sessions.reviewed, kind, turn: 2, role: "user" },
          () => ({ turn: `${facts.sessions.reviewed}.judge.1`, part }),
        ),
    ],
  ),
  spanOpening(
    "a worker's judge",
    "reviewed",
    () => `${facts.sessions.reviewed}.judge`,
  ),
  [
    "a turn the settled transcript no longer holds is a marked note in its place",
    (page) => {
      const session = facts.sessions.reviewed;
      const turn = facts.reviewTurns + 1;
      return openAt(
        page,
        "reviewed",
        { session, kind: "turn-message", turn, role: "assistant" },
        (event) => {
          expect(event.conversation_item?.turn).toBe(turnId(session, turn));
          return { turn: turnId(session, turn), note: NO_LONGER };
        },
      );
    },
  ],
];

const DRAFTED: readonly Opening[] = [
  spanOpening(
    "a change request drafter",
    "drafted",
    () => facts.sessions.drafted,
  ),
  [
    "an oneharness-session opens as its record's conversation alone, at its prompt",
    async (page) => {
      const event = await served(page, "drafted", {
        session: facts.sessions.drafted,
        kind: "oneharness-session",
      });
      await clickRow(page, event.record_id ?? event.id, event.seq);
      const frames = await settledFrames(page);
      const turn = frames.at(-1)?.mark?.turn ?? "";
      await expectPlaced(
        page,
        frames,
        { turn, part: "prompt" },
        { harness: true },
      );
      await expect(
        page.getByRole("region", { name: "Recorded fields" }),
      ).toHaveCount(0);
    },
  ],
];

/**
 * Wait until `target` is drawn, then hold that it is visible.
 *
 * Counted first because of what a miss costs the page. Each attempt of
 * `toBeVisible` whose locator matches nothing has Playwright build the whole
 * document's accessibility tree, in the page, for its failure message; over
 * panels' event list that held the main thread about 0.45 s an attempt on an idle
 * host and several times that on a loaded runner, while the transcript the wait is
 * for sat answered and undrawn. A count takes no such snapshot.
 */
async function drawn(target: Locator): Promise<void> {
  await expect(target).toHaveCount(1);
  await expect(target).toBeVisible();
}

/**
 * Open `node`'s record — `conversation`'s span, or the node's dispatch where it
 * names none — from the list on screen, and hold that the drawer's Close lies
 * inside it and over nothing of it, and closes it.
 */
async function closesFromInside(
  page: Page,
  node: string,
  conversation: (() => string) | undefined,
): Promise<void> {
  const drawer = page.getByRole("complementary", {
    name: "Item detail panel",
  });
  const detail = drawer.getByRole("region", {
    name: "Timeline item detail",
  });
  if (conversation === undefined) {
    const dispatched = (await nodeTimeline(page, node)).spans
      .flatMap((span) => span.events)
      .find((event) => event.kind === "node-dispatched");
    if (dispatched === undefined)
      throw new Error(`the corpus dispatches no ${node}`);
    await clickRow(page, dispatched.record_id ?? dispatched.id);
    await drawn(detail.getByRole("heading", { level: 2 }));
  } else {
    const span = await servedSpan(page, node, conversation());
    const cost = await clickRow(page, span.id, undefined, "close-from-inside");
    // The conversation's own header, its state badge drawn: the one
    // element that sat under Close while Close floated over the reading.
    // llmlint: ignore-block[e2e_uses_accessible_selectors] the state badge is the package's `StatusBadge`, a styled span with no role or name of its own; it is reached inside the transcript header it is drawn in, and only measured.
    const badge = detail.locator('.transcript-header [data-slot="badge"]');
    // llmlint: ignore-end[e2e_uses_accessible_selectors]
    await drawn(badge);
    if (cost !== undefined) recordDrawerOpen(await cost());
    // llmlint: ignore[e2e_uses_accessible_selectors] `aria-current` on a turn or inside one is the package's only mark of the opened item, and no role or name says which item is marked.
    await expect(detail.locator(MARKED)).toHaveCount(1);
  }
  await stopRecording(page);
  const close = drawer.getByRole("button", { name: "Close detail" });
  const placed = await drawer.evaluate(
    (panel, button) => {
      const at = button.getBoundingClientRect();
      const border = panel.getBoundingClientRect();
      const covered: string[] = [];
      // llmlint: ignore[e2e_uses_accessible_selectors] the criterion is that Close overlaps no other painted element of the panel, whatever its role or none, so every element is measured.
      for (const element of panel.querySelectorAll("*")) {
        if (element.contains(button) || button.contains(element)) continue;
        const style = getComputedStyle(element);
        if (style.display === "none" || style.visibility === "hidden") continue;
        // What of it is painted: its box, clipped by every scrolling or
        // clipping container it sits in, so a turn scrolled up out of the
        // reading is not counted where it no longer shows.
        const box = element.getBoundingClientRect();
        let [left, top, right, bottom] = [
          box.left,
          box.top,
          box.right,
          box.bottom,
        ];
        for (
          let parent = element.parentElement;
          parent !== null && parent !== panel.parentElement;
          parent = parent.parentElement
        ) {
          const clips = getComputedStyle(parent);
          if (clips.overflowX === "visible" && clips.overflowY === "visible")
            continue;
          const frame = parent.getBoundingClientRect();
          left = Math.max(left, frame.left);
          top = Math.max(top, frame.top);
          right = Math.min(right, frame.right);
          bottom = Math.min(bottom, frame.bottom);
        }
        // A visually hidden copy is a pixel, and paints nothing.
        if (right - left <= 1 || bottom - top <= 1) continue;
        if (
          left < at.right &&
          at.left < right &&
          top < at.bottom &&
          at.top < bottom
        )
          covered.push(
            `${element.tagName.toLowerCase()}.${element.className}: ${element.textContent?.slice(0, 40) ?? ""}`,
          );
      }
      const hit = document.elementFromPoint(
        at.left + at.width / 2,
        at.top + at.height / 2,
      );
      return {
        inside:
          at.left >= border.left &&
          at.right <= border.right &&
          at.top >= border.top &&
          at.bottom <= border.bottom,
        covered,
        hit: hit !== null && button.contains(hit),
      };
    },
    await close.elementHandle(),
  );
  expect(placed.inside, "Close lies inside the panel's border box").toBe(true);
  expect(placed.covered, "Close lies over nothing of the panel").toEqual([]);
  expect(placed.hit, "a tap at Close's centre is Close").toBe(true);
  await close.click();
  await expect(drawer).toHaveCount(0);
}

for (const size of [
  { name: "desktop", width: 1440, height: 900 },
  { name: "phone", width: 390, height: 844 },
]) {
  test.describe(`at ${size.width}x${size.height}`, () => {
    test.use({ viewport: { width: size.width, height: size.height } });

    // Panels' openings are six journeys rather than three: each opening draws a
    // drawer over a node page of thousands of rows and samples it for two
    // seconds, and five of them with their page load ran past a journey's limit
    // on a loaded runner. Each journey loads the page once for the few it opens.
    test("each of panels' tool call and message rows opens at its own item", async ({
      page,
    }) => {
      await openEach(page, "panels", PANELS_ACTIVITY);
    });

    test("each of panels' reasoning rows opens at its own item", async ({
      page,
    }) => {
      await openEach(page, "panels", PANELS_REASONING);
    });

    test("each of panels' turn records opens at its turn's part", async ({
      page,
    }) => {
      await openEach(page, "panels", PANELS_TURNS);
    });

    test("panels' long prompt and supervisor's message open at their turn's prompt", async ({
      page,
    }) => {
      await openEach(page, "panels", PANELS_PROMPTS);
    });

    test("panels' worker span and supervisor records open in place", async ({
      page,
    }) => {
      await openEach(page, "panels", PANELS_SUPERVISED);
    });

    test("panels' drawers close from inside", async ({ page }) => {
      await nodeTimeline(page, "panels");
      await openNode(page, "panels");
      await test.step("a worker's conversation closes from a Close inside the panel that lies over nothing of it", () =>
        closesFromInside(page, "panels", () => facts.sessions.panels));
      await test.step("a record that is no conversation closes from a Close inside the panel that lies over nothing of it", () =>
        closesFromInside(page, "panels", undefined));
    });

    test("each of reviewed's records opens at its own item, and a judge's drawer closes from inside", async ({
      page,
    }) => {
      await openEach(page, "reviewed", REVIEWED);
      await test.step("a judge's conversation closes from a Close inside the panel that lies over nothing of it", () =>
        closesFromInside(
          page,
          "reviewed",
          () => `${facts.sessions.reviewed}.judge`,
        ));
    });

    test("each of drafted's records opens at its own item", async ({
      page,
    }) => {
      await openEach(page, "drafted", DRAFTED);
    });

    test("a run-level session opens at its first turn's prompt", async ({
      page,
    }) => {
      await page.goto(`${up().origin}/?run=${facts.run}&view=overall`);
      const line = page.getByRole("region", { name: "Graph timeline" });
      await line.getByRole("button", { name: "Expand timeline" }).click();
      const runRow = page.getByRole("region", { name: "Run-level timeline" });
      const lane = runRow.getByRole("button", { name: /^Run-level · monitor/ });
      await expect(lane.first()).toBeVisible();
      await startRecording(page);
      await lane.first().click();
      await expectPlaced(page, await settledFrames(page), {
        turn: `${facts.sessions.observer}.0`,
        part: "prompt",
      });
    });

    test("a turn a failed node never started is a marked note that it is no longer coming", async ({
      page,
    }) => {
      const session = facts.sessions.stopped;
      await opensAt(
        page,
        "stopped",
        { session, kind: "turn-message", turn: 1, role: "user" },
        (event) => {
          expect(event.conversation_item?.turn).toBe(turnId(session, 2));
          return { turn: turnId(session, 2), note: NO_LONGER };
        },
      );
    });

    test("a turn whose place a later turn holds marks the note, never that turn", async ({
      page,
    }) => {
      const session = facts.sessions.gapped;
      await opensAt(
        page,
        "gapped",
        { session, kind: "turn-message", turn: 3, role: "assistant" },
        (event) => {
          expect(event.conversation_item?.gap).toBe(true);
          return { turn: turnId(session, 3), note: NOT_YET };
        },
      );
      // The later turn standing at that place is not drawn as the opened turn.
      // llmlint: ignore-block[e2e_uses_accessible_selectors] the package names each turn's article by its id only through this attribute.
      const later = page.locator(
        `[data-turn-id="${turnId(session, 3)}"] article`,
      );
      // llmlint: ignore-end[e2e_uses_accessible_selectors]
      await expect(later).toHaveCount(0);
    });

    test("the live session's newest turn-started is a note until its turn arrives, then its prompt in place", async ({
      page,
    }) => {
      const session = facts.sessions.gapped;
      await arrivesInPlace(
        page,
        "gapped",
        { session, kind: "turn-started", turn: 4, role: "assistant" },
        turnId(session, 4),
        "gap",
      );
    });

    test("a reader who scrolls from the note keeps their place when the drawer reflows", async ({
      page,
    }) => {
      const session = facts.sessions.gapped;
      await opensAt(
        page,
        "gapped",
        { session, kind: "turn-started", turn: 4, role: "assistant" },
        () => ({ turn: turnId(session, 4), note: NOT_YET }),
      );
      const drawer = page.getByRole("region", { name: "Timeline item detail" });
      const note = drawer.getByRole("note").filter({ hasText: NOT_YET });
      const pinned = drawer.getByRole("region", {
        name: "Conversation timeline",
      });
      const offset = async () => {
        const [box, card] = await Promise.all([
          note.boundingBox(),
          pinned.boundingBox(),
        ]);
        if (box === null || card === null)
          throw new Error("the note or the pinned card is not laid out");
        return box.y - (card.y + card.height);
      };
      // Where the drawer placed it: under the card, at the card's own padding.
      const placed = await offset();
      // The reader scrolls the drawer themselves, then the drawer reflows.
      await note.hover();
      await page.mouse.wheel(0, 120);
      await expect.poll(offset).toBeLessThan(placed - 60);
      await page.setViewportSize({
        width: size.width - 40,
        height: size.height,
      });
      await page.waitForTimeout(1_000);
      expect(
        await offset(),
        "the drawer put the note back under the card after the reader scrolled",
      ).toBeLessThan(placed - 60);
    });

    test("a supervisor's message whose next turn has not started is a note until it does", async ({
      page,
    }) => {
      const session = facts.sessions.panels;
      await arrivesInPlace(
        page,
        "panels",
        { session, kind: "turn-message", turn: facts.turns, role: "user" },
        turnId(session, facts.turns + 1),
        "next",
      );
    });

    test("a transcript held at the network boundary shows only the header and its placeholder until it is let through", async ({
      page,
    }) => {
      const session = facts.sessions.panels;
      const event = await served(page, "panels", {
        session,
        kind: "turn-started",
        turn: 12,
        role: "assistant",
      });
      await openNode(page, "panels");
      let release = () => {};
      const held = new Promise<void>((resolve) => {
        release = resolve;
      });
      // llmlint: ignore-block[e2e_not_mocked] the criterion requires the transcript response held back at the network boundary so the drawer can be watched while it loads; nothing is doubled, the real server's own answer is passed through unchanged once released.
      const transcript = readOf(session);
      await page.route(transcript, async (route) => {
        await held;
        await route.continue();
      });
      // llmlint: ignore-end[e2e_not_mocked]
      await clickRow(page, event.record_id ?? event.id, event.seq);
      await expect
        .poll(
          async () => (await recorded(page)).some((frame) => frame.drawer),
          { message: "the drawer drew while held", intervals: POLL },
        )
        .toBe(true);
      // Held a while longer once drawn, so a view that drew the transcript
      // before its read was let through would be sampled doing so.
      await page.waitForTimeout(1_500);
      const waiting = (await recorded(page)).filter((frame) => frame.drawer);
      expect(
        waiting.filter(
          (frame) =>
            frame.eventView ||
            !frame.conversation ||
            !frame.placeholder ||
            frame.loaded,
        ),
        "a held frame showed anything but the header and its placeholder",
      ).toEqual([]);
      release();
      await expectPlaced(page, await settledFrames(page), {
        turn: turnId(session, 12),
        part: "prompt",
      });
      await page.unroute(transcript);
    });

    test("a long session's span is drawn from the read asked when it opened: its own pages ask for no other, and a turn recorded meanwhile asks for one it does not wait on", async ({
      page,
    }) => {
      const session = facts.sessions.panels;
      const span = await servedSpan(page, "panels", session);
      await openNode(page, "panels");
      let reads = 0;
      let relayed = false;
      let askedBeforeRelay = false;
      let reread = () => {};
      const rereadAsked = new Promise<void>((resolve) => {
        reread = resolve;
      });
      let releaseFirst = () => {};
      const firstReleased = new Promise<void>((resolve) => {
        releaseFirst = resolve;
      });
      let releaseRest = () => {};
      const restReleased = new Promise<void>((resolve) => {
        releaseRest = resolve;
      });
      // The span's own pages, which opening it asks for: they bring its earlier
      // records, never a turn, so they are no reason to read the transcript again.
      const pages = { asked: 0, landed: 0 };
      const ofSpan = (url: string) =>
        new URL(url).searchParams.get("span") === span.id;
      page.on("request", (request) => {
        if (ofSpan(request.url())) pages.asked += 1;
      });
      page.on("requestfinished", (request) => {
        if (ofSpan(request.url())) pages.landed += 1;
      });
      // llmlint: ignore-block[e2e_not_mocked] the defect is a race between the transcript read and the record moving under it, which no corpus can order on demand: every read is held at the network boundary until a recorded turn has asked for another, then the real server's answers pass through unchanged — the first one alone, so only a view that keeps the read it asked can draw.
      await page.route(readOf(session), async (route) => {
        reads += 1;
        if (reads === 1) await firstReleased;
        else {
          if (!relayed) askedBeforeRelay = true;
          reread();
          await restReleased;
        }
        await route.continue();
      });
      // llmlint: ignore-end[e2e_not_mocked]
      await clickRow(page, span.id);
      await expect
        .poll(() => pages.asked > 0 && pages.landed === pages.asked, {
          message: "the span's own pages are read",
          intervals: POLL,
        })
        .toBe(true);
      // The turn the dispatch had not relayed lands while the first read is held.
      relayed = true;
      relay("next");
      await rereadAsked;
      expect(
        askedBeforeRelay,
        "the span's own pages asked for the transcript again",
      ).toBe(false);
      releaseFirst();
      await expectPlaced(page, await settledFrames(page), {
        turn: `${session}.0`,
        part: "prompt",
      });
      releaseRest();
      await page.unrouteAll({ behavior: "wait" });
      // The appended records would stay appended; the next journey reads the
      // corpus fresh, which only a restart writes.
      await up().stopServing();
      await up().serveRebuilt();
      timelines.clear();
    });
  });
}

/**
 * A node's event list says it is still being filled until each dispatch's judge
 * conversation is read: until then a card may still trade the journal's own
 * ruling for the judge's turns, so a reader — or a journey — taking the list as
 * it stands would act on rows about to go. A read the server refuses settles it
 * as surely as one it serves.
 */
for (const outcome of ["served", "refused"] as const)
  test(`the event list is busy until its dispatches' judge conversations are read, then settles once ${outcome}`, async ({
    page,
  }) => {
    let release = () => {};
    const held = new Promise<void>((resolve) => {
      release = resolve;
    });
    let asked = 0;
    // llmlint: ignore-block[e2e_not_mocked] the criterion is what the list says while its judge read is outstanding, which no corpus can hold open on demand: the read is held at the network boundary and then passed through unchanged, or refused as a server that cannot answer it would.
    await page.route(
      (url) => url.pathname.endsWith(".judge"),
      async (route) => {
        asked += 1;
        await held;
        if (outcome === "served") await route.continue();
        else await route.abort("failed");
      },
    );
    // llmlint: ignore-end[e2e_not_mocked]
    await openNode(page, "panels");
    const chart = page.getByRole("region", { name: "Node timeline" });
    await expect(chart).toHaveAttribute("aria-busy", "false");
    await expect
      .poll(() => asked, { message: "the judge read was asked" })
      .toBeGreaterThan(0);
    await expect(list(page)).toHaveAttribute("aria-busy", "true");
    release();
    await expect(list(page)).toHaveAttribute("aria-busy", "false");
    await page.unrouteAll({ behavior: "wait" });
  });
