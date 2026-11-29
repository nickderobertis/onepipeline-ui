import { expect, type Locator, type Page, test } from "@playwright/test";
import { z } from "zod";
import { type FixtureServer, startFixtureServer } from "./fixture-server";
import { MARKED } from "./focus-recorder";
import { turnGroupToggle } from "./observatory-locators";

/**
 * The judge's turns in the drawer, both ways: from a worker turn to the rulings
 * on it, and from each ruling to the worker turn it ruled on — each opening its
 * conversation with that turn marked, headed by the kind of ruling it is, and
 * read as its history record holds it: the judge's text as a sentence, its tool
 * calls and its reasoning. And the judge read in a lane of its own, on the node's
 * timeline and on Overall's rows. Against the real `onepipeline-api serve` over
 * `fixtures/runs.mjs`'s `buildJudgeTurnsRuns`.
 */

const factsSchema = z.object({
  run: z.string().min(1),
  node: z.string().min(1),
  sessions: z.array(z.string().min(1)).length(4),
});

let server: FixtureServer | undefined;
let facts: z.infer<typeof factsSchema>;

test.beforeAll(async () => {
  server = await startFixtureServer("judge-turns", ["--judge-turns-corpus"]);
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

const drawer = (page: Page) =>
  page.getByRole("region", { name: "Timeline item detail" });

/** The drawer's marked item, and the turn it is in, once read. */
async function markedTurn(page: Page): Promise<string | null | undefined> {
  // llmlint: ignore-block[e2e_uses_accessible_selectors] `aria-current` on a turn or inside one is the package's only mark of the opened item, and the turn it is in is named only by the package's `data-turn-id`, the served id the criterion holds it to.
  const item = drawer(page).locator(MARKED).first();
  await expect(item).toBeVisible();
  await expect(item).toBeInViewport();
  return item.evaluate((element) =>
    element.closest("[data-turn-id]")?.getAttribute("data-turn-id"),
  );
  // llmlint: ignore-end[e2e_uses_accessible_selectors]
}

async function openNode(page: Page): Promise<Locator> {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto(`${up().origin}/?run=${facts.run}&node=${facts.node}`);
  const list = page.getByRole("region", { name: "Node transcript" });
  await expect(
    list
      .getByRole("region", { name: "Dispatch 3" })
      .getByRole("region", { name: /^Final verdict on turn 3/ }),
  ).toBeVisible();
  return list;
}

/** Open one worker turn's message in the drawer, from the event list. */
async function openWorkerTurn(page: Page, list: Locator, turn: number) {
  const group = list
    .getByRole("region", { name: "Dispatch 3" })
    .getByRole("region", { name: `Worker turn ${turn}` });
  const head = turnGroupToggle(group);
  if ((await head.getAttribute("aria-expanded")) === "false")
    await head.click();
  // The turn's closing message: the record its answer is.
  await group
    .getByRole("article")
    .filter({ has: page.getByText("Message", { exact: true }) })
    .last()
    .getByRole("button")
    .click();
  expect(await markedTurn(page)).toBe(`${facts.sessions[2]}.${turn - 1}`);
}

/** The drawer's card of one served turn, by its `turns[].id`. */
const turnCard = (page: Page, id: string): Locator =>
  // llmlint: ignore[e2e_uses_accessible_selectors] a turn's served id is what these journeys hold its card to, and no role or name carries it: the package names a card by its kind and number, which a judge's and a worker's conversation repeat; `dag-ui-header.spec.ts` reads the opened turn the same way.
  drawer(page).locator(`article[data-turn-id="${id}"]`);

/** Follow one of the drawer's links, and say which turn it opened marked. */
async function follow(
  page: Page,
  name: string,
): Promise<string | null | undefined> {
  await drawer(page).getByRole("link", { name, exact: true }).click();
  return markedTurn(page);
}

const judgeTurn = (place: number) => `${facts.sessions[2]}.judge.${place}`;
const workerTurn = (turn: number) => `${facts.sessions[2]}.${turn - 1}`;

/** What every judge turn opened here must and must not read. */
async function readsAsWords(page: Page): Promise<void> {
  await expect(drawer(page)).not.toContainText(
    "No assistant text was captured for this run",
  );
  await expect(drawer(page)).not.toContainText('{"completion"');
  await expect(drawer(page)).not.toContainText('{"value"');
}

test("a worker turn links to the rulings on it, and each ruling back to the turn it ruled on", async ({
  page,
}) => {
  const list = await openNode(page);

  // A worker turn's supervisor's ruling: the judge's own text, tool calls and
  // reasoning, under a heading naming the supervisor.
  await openWorkerTurn(page, list, 1);
  expect(await follow(page, "Supervisor's ruling")).toBe(judgeTurn(0));
  const ruling = turnCard(page, judgeTurn(0));
  await expect(ruling).toContainText("Supervisor");
  await expect(ruling).toContainText("Not done: Tidy part two next.");
  await expect(ruling).toContainText("command_execution");
  // Its reasoning, folded by the turn card as every turn's is, opens to read.
  await ruling
    .getByRole("button", { name: /Reasoning/ })
    .first()
    .click();
  await expect(ruling).toContainText(
    "Checking turn 1's commit against the brief.",
  );
  await readsAsWords(page);
  expect(await follow(page, "Rules on worker turn 1")).toBe(workerTurn(1));

  // The member's last worker turn: its supervisor's ruling, the verdict and the
  // conclusion, each a link that opens its turn marked and links back.
  await page.getByRole("button", { name: "Close detail" }).click();
  await openWorkerTurn(page, list, 3);
  const headings: string[] = [];
  for (const [link, place, heading, says] of [
    [
      "Supervisor's ruling",
      2,
      "Supervisor",
      "Done: All three parts are committed.",
    ],
    [
      "Verdict",
      3,
      "Verdict judge",
      "Criteria not met: No journey drives part three.",
    ],
    ["Conclusion", 4, "Conclusion", "every change is committed"],
  ] as const) {
    expect(await follow(page, link)).toBe(judgeTurn(place));
    const turn = turnCard(page, judgeTurn(place));
    await expect(turn).toContainText(heading);
    await expect(turn).toContainText(says);
    await readsAsWords(page);
    headings.push(heading);
    expect(await follow(page, "Rules on worker turn 3")).toBe(workerTurn(3));
  }
  // Each kind its own word, and never a bare "judge".
  expect(new Set(headings).size).toBe(3);
  for (const heading of headings)
    expect(heading.toLowerCase()).not.toBe("judge");

  // The conclusion lists every verdict in words.
  await follow(page, "Conclusion");
  const conclusion = turnCard(page, judgeTurn(4));
  for (const said of [
    "every change is committed",
    "the tree is clean",
    "the tests cover the change",
    "no journey drives part three",
    "not met",
  ])
    await expect(conclusion).toContainText(said);
});

test("the judge is read in a lane of its own, on the node's timeline and on Overall's rows", async ({
  page,
}) => {
  await openNode(page);
  const timeline = page.getByRole("region", { name: "Node timeline" });
  await expect(
    page
      .getByRole("list", { name: "Timeline legend" })
      .getByRole("listitem", {
        name: "Judge",
      })
      .or(
        page
          .getByRole("list", { name: "Timeline legend" })
          .getByText("Judge", { exact: true }),
      ),
  ).toBeVisible();
  await timeline.getByRole("button", { name: "Expand timeline" }).click();
  // llmlint: ignore-block[e2e_uses_accessible_selectors] a lane is the package's plain `div`, with no role and only a visually hidden label, so its id is the one thing that says which lane a span is drawn in, which is the criterion.
  const lane = timeline.locator('[data-lane-id="judge"]');
  await expect(lane).toHaveCount(1);
  await expect(lane.getByRole("button", { name: /judge/ })).not.toHaveCount(0);
  await expect(
    timeline
      .locator('[data-lane-id="worker"]')
      .getByRole("button", { name: /· judge/ }),
  ).toHaveCount(0);
  // llmlint: ignore-end[e2e_uses_accessible_selectors]

  await page.goto(`${up().origin}/?run=${facts.run}&view=overall`);
  const line = page.getByRole("region", { name: "Graph timeline" });
  await line.getByRole("button", { name: "Expand timeline" }).click();
  const row = page.getByRole("region", { name: `${facts.node} timeline` });
  await expect(row).toBeVisible();
  await row.getByRole("button", { name: "Expand timeline" }).click();
  // llmlint: ignore[e2e_uses_accessible_selectors] a lane is the package's plain `div` with no role, so its id is the only reading of which lane holds a span.
  const rowLane = row.locator('[data-lane-id="judge"]');
  await expect(rowLane).toHaveCount(1);
  await expect(rowLane.getByRole("button", { name: /judge/ })).not.toHaveCount(
    0,
  );
});
