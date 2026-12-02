import { readFileSync } from "node:fs";
import { join } from "node:path";
import { runTimelineSchema } from "@onepipeline-ui/dag-model";
import { expect, type Page, type Route, test } from "@playwright/test";
import { z } from "zod";
import { type FixtureServer, startFixtureServer } from "./fixture-server";
import { MARKED } from "./focus-recorder";
import { appendLines } from "./load/journal";
import { revealRow } from "./observatory-locators";

/**
 * A ruling's row folds the drawer's turns chart only when it opens the judge's own
 * conversation. A ruling whose history the judge conversation does not hold is the
 * journal's own supervisor message, which opens the worker's conversation at the
 * prompt it became: that drawer keeps the chart expanded, as every other way into a
 * worker's conversation does — before the turn arrives, while its note stands in,
 * and after — so the pinned card keeps its height and the prompt lands where the
 * note stood. Against the real `onepipeline-api serve` over `fixtures/runs.mjs`'s
 * conversation-focus corpus.
 */

const factsSchema = z.object({
  run: z.string().min(1),
  turns: z.number().int(),
  sessions: z.object({ panels: z.string().min(1) }),
  pending: z.string().min(1),
});
const pendingSchema = z.record(
  z.string(),
  z.object({ stream: z.string(), lines: z.array(z.string()) }),
);

let server: FixtureServer | undefined;
let facts: z.infer<typeof factsSchema>;

test.beforeAll(async () => {
  server = await startFixtureServer("ruling-row-chart", [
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

/** Panels' supervisor message on `turn`: its row's id and journal place. */
async function supervisorMessage(
  page: Page,
  turn: number,
): Promise<{ readonly id: string; readonly seq?: number }> {
  const response = await page.request.get(
    `${up().origin}/api/v2/runs/${facts.run}/timeline?scope=node&node=panels`,
  );
  expect(response.ok()).toBe(true);
  const stream = facts.sessions.panels.slice(
    0,
    facts.sessions.panels.lastIndexOf("."),
  );
  const found = runTimelineSchema
    .parse(await response.json())
    .spans.flatMap((span) => span.events)
    .find(
      (event) =>
        event.kind === "turn-message" &&
        event.stream === stream &&
        event.fields?.turn === turn &&
        event.fields?.role === "user",
    );
  if (found === undefined)
    throw new Error(`the corpus serves no supervisor message on turn ${turn}`);
  return {
    id: found.record_id ?? found.id,
    ...(found.seq === undefined ? {} : { seq: found.seq }),
  };
}

/** Write the records the corpus held back as `name`, as the dispatch would. */
function relay(name: string): void {
  const pending = pendingSchema.parse(
    JSON.parse(readFileSync(join(up().workspace, facts.pending), "utf8")),
  )[name];
  if (pending === undefined) throw new Error(`nothing held back as ${name}`);
  appendLines(
    join(up().workspace, "runs", facts.run, "events.jsonl"),
    pending.lines,
  );
}

test("a ruling's journal row opens the worker's next turn with the chart expanded, before and after it arrives", async ({
  page,
}) => {
  await page.setViewportSize({ width: 390, height: 844 });
  const message = await supervisorMessage(page, facts.turns);
  // The judge conversation's read is slow to land, as on a loaded host: until it
  // does, each ruling is the journal's own supervisor message. It is let through,
  // unchanged, once the row is opened.
  const held: Route[] = [];
  // llmlint: ignore-block[e2e_not_mocked, tests_mirror_real_usage] the state is a judge read still in flight when the reader clicks, which a loaded host produces and a fast one does not, so nothing a corpus holds can keep it open; the read is held at the network boundary and passed to the real server unchanged after the click, as is every other request.
  await page.route(
    (url) => url.pathname.endsWith(".judge"),
    (route) => {
      held.push(route);
    },
  );
  await page.goto(`${up().origin}/?run=${facts.run}&node=panels`);
  const list = page.getByRole("region", { name: "Node transcript" });
  // llmlint: ignore-block[e2e_uses_accessible_selectors] a supervisor's message is read under the same few words on every turn, so the one this journey opens is told apart only by the record id and journal place the list puts on its row — what the served timeline names it by.
  const selector =
    message.seq === undefined
      ? `article[data-row-id="${message.id}"]`
      : `article[data-row-id="${message.id}"][data-journal-seq="${message.seq}"]`;
  const row = list.locator(selector);
  // llmlint: ignore-end[e2e_uses_accessible_selectors]
  await revealRow(row);
  // The row is a ruling's, which is the way in a judge's own rows take.
  await expect(
    list
      .getByRole("region", { name: /^Judge ruling on turn / })
      // llmlint: ignore[e2e_uses_accessible_selectors] the same row, by the same record id and journal place, looked for inside each ruling's group.
      .filter({ has: page.locator(selector) }),
  ).toHaveCount(1);
  await row.getByRole("button").first().click();
  await page.unroute((url) => url.pathname.endsWith(".judge"));
  await Promise.all(held.map((route) => route.continue()));
  // llmlint: ignore-end[e2e_not_mocked, tests_mirror_real_usage]

  const reading = page.getByRole("region", { name: "Timeline item detail" });
  const chart = reading.getByRole("region", { name: "Conversation timeline" });
  const expanded = async () => {
    await expect(
      chart.getByRole("button", { name: "Collapse timeline" }),
    ).toBeVisible();
    await expect(
      chart.getByRole("button", { name: "Expand timeline" }),
    ).toHaveCount(0);
    const box = await chart.boundingBox();
    if (box === null) throw new Error("the turns chart is not drawn");
    return box.height;
  };
  // The turn the message became has not started: its note stands in.
  await expect(
    reading.getByText("This turn is not in the recorded transcript yet."),
  ).toBeVisible();
  const before = await expanded();

  relay("next");
  // The worker's turn arrives and takes the mark at its prompt; the chart is
  // drawn as the note's was.
  // llmlint: ignore[e2e_uses_accessible_selectors] `aria-current` on an item of a turn is the package's only mark of the opened item.
  await expect(reading.locator(MARKED)).toHaveAttribute(
    "data-turn-part",
    "prompt",
    { timeout: 20_000 },
  );
  expect(await expanded()).toBeCloseTo(before, 0);
});
