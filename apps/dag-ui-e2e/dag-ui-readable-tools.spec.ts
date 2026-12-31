import { expect, type Locator, type Page, test } from "@playwright/test";
import { z } from "zod";
import { type FixtureServer, startFixtureServer } from "./fixture-server";
import { MARKED } from "./focus-recorder";
import { turnGroupToggle } from "./observatory-locators";

/**
 * A worker's tool calls read in the drawer as what they did rather than as the
 * JSON they were recorded in, a judge's long prompt clamped so its answer is in
 * reach, and a judge's own row opening its turn with the turns chart folded to its
 * one overlay row. Against the real `onepipeline-api serve` over
 * `fixtures/runs.mjs`'s `buildReadableToolsRuns`.
 */

const factsSchema = z.object({
  run: z.string().min(1),
  node: z.string().min(1),
  session: z.string().min(1),
  claude: z.object({
    described: z.object({ command: z.string(), description: z.string() }),
    bare: z.object({ command: z.string() }),
    edit: z.object({ file_path: z.string() }),
  }),
  codexCommand: z.string().min(500),
  judgePromptLines: z.number().int().min(2_000),
  verdict: z.string().min(1),
});

let server: FixtureServer | undefined;
let facts: z.infer<typeof factsSchema>;

test.beforeAll(async () => {
  server = await startFixtureServer("readable-tools", [
    "--readable-tools-corpus",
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

const drawer = (page: Page) =>
  page.getByRole("region", { name: "Timeline item detail" });

async function openList(page: Page): Promise<Locator> {
  await page.goto(`${up().origin}/?run=${facts.run}&node=${facts.node}`);
  const list = page.getByRole("region", { name: "Node transcript" });
  await expect(
    list
      .getByRole("region", { name: "Dispatch 1" })
      .getByRole("region", { name: /^Final verdict/ }),
  ).toBeVisible();
  return list.getByRole("region", { name: "Dispatch 1" });
}

/** Open a group if it is folded. */
async function opened(group: Locator): Promise<Locator> {
  const head = turnGroupToggle(group);
  if ((await head.getAttribute("aria-expanded")) === "false")
    await head.click();
  await expect(head).toHaveAttribute("aria-expanded", "true");
  return group;
}

/** The rows of one kind a group shows, by the word its label reads. */
const rowsOf = (group: Locator, word: string) =>
  group.getByRole("article").filter({
    has: group.page().getByText(word, { exact: true }),
  });

/**
 * What a tool row shows on its collapsed line beside the tool's name: its
 * primary text and the readable summary under it, and whether the summary is
 * cut short of what it holds.
 */
async function rowReading(button: Locator) {
  // llmlint: ignore-block[e2e_uses_accessible_selectors] the row's two lines are the parts of the element its accessible description names (`aria-describedby`); reading each part's box is the only way to say which is primary, which beneath it, and whether the summary is clipped, which is what the criterion holds.
  return button.evaluate((element) => {
    const id = element.getAttribute("aria-describedby");
    const summary = id === null ? null : document.getElementById(id);
    const parts = [...(summary?.children ?? [])].map((part) => {
      const box = part.getBoundingClientRect();
      return {
        text: part.textContent ?? "",
        top: box.top,
        clipped: part.scrollHeight > part.clientHeight + 1,
      };
    });
    return { text: element.textContent ?? "", parts };
  });
  // llmlint: ignore-end[e2e_uses_accessible_selectors]
}

for (const size of [
  { width: 1440, height: 900 },
  { width: 390, height: 844 },
]) {
  test.describe(`at ${size.width}x${size.height}`, () => {
    test.use({ viewport: size });

    test("a worker's tool calls read as what they did, the codex command whole once opened", async ({
      page,
    }) => {
      const card = await openList(page);
      const first = await opened(
        card.getByRole("region", { name: "Worker turn 1" }),
      );
      await rowsOf(first, "Tool").first().getByRole("button").click();
      const reading = drawer(page);

      // A Bash call with a description: the description first, the command
      // beneath it.
      const bashes = reading.getByRole("button", { name: "Bash tool details" });
      await expect(bashes).toHaveCount(2);
      const [described, bare] = await bashes.all();
      if (described === undefined || bare === undefined)
        throw new Error("the worker turn holds two Bash calls");
      // The focused call opens; fold it to read its collapsed row.
      if ((await described.getAttribute("aria-expanded")) === "true")
        await described.click();
      await expect(described).toHaveAttribute("aria-expanded", "false");
      const withDescription = await rowReading(described);
      expect(withDescription.parts.map(({ text }) => text)).toEqual([
        facts.claude.described.description,
        facts.claude.described.command,
      ]);
      const [primary, secondary] = withDescription.parts;
      expect(secondary?.top ?? 0).toBeGreaterThan(primary?.top ?? 0);

      // One without: its command alone.
      expect((await rowReading(bare)).parts.map(({ text }) => text)).toEqual([
        facts.claude.bare.command,
      ]);
      // An Edit: the path of the file it edited.
      const edit = reading.getByRole("button", { name: "Edit tool details" });
      expect((await rowReading(edit)).parts.map(({ text }) => text)).toEqual([
        facts.claude.edit.file_path,
      ]);
      for (const row of [described, bare, edit]) {
        const { text } = await rowReading(row);
        expect(text, "no row reads as JSON").not.toMatch(/[{}]/u);
      }

      // The codex call, opened from its row: its whole command, the shell it was
      // wrapped in stripped, and folded again it is cut to its first lines.
      await page.getByRole("button", { name: "Close detail" }).click();
      const second = await opened(
        card.getByRole("region", { name: "Worker turn 2" }),
      );
      await rowsOf(second, "Tool").first().getByRole("button").click();
      const codex = reading.getByRole("button", {
        name: "command_execution tool details",
      });
      await expect(codex).toHaveAttribute("aria-expanded", "true");
      const whole = await rowReading(codex);
      expect(whole.parts.map(({ text }) => text)).toEqual([facts.codexCommand]);
      expect(whole.parts[0]?.clipped, "the open command is whole").toBe(false);
      expect(whole.text).not.toContain("/bin/bash");
      await codex.click();
      await expect(codex).toHaveAttribute("aria-expanded", "false");
      const folded = await rowReading(codex);
      expect(folded.parts[0]?.clipped, "the folded command is clamped").toBe(
        true,
      );
      expect(folded.text).not.toMatch(/[{}]/u);

      // The verdict judge's prompt of thousands of lines is clamped behind
      // "Show full prompt", and the judge's answer lies within a viewport of it.
      await reading.getByRole("link", { name: "Verdict", exact: true }).click();
      // llmlint: ignore[e2e_uses_accessible_selectors] a turn card is named only by the package's `data-turn-id`, the served id of the turn the link opened.
      const judged = reading.locator(`article[data-turn-id$=".judge.2"]`);
      const show = judged.getByRole("button", { name: "Show full prompt" });
      await expect(show).toBeVisible();
      const answer = judged.getByText(facts.verdict);
      await expect(answer).toBeVisible();
      // From the top of the turn, its prompt first, to the end of its answer.
      const top = (await judged.boundingBox())?.y ?? Number.NaN;
      const bottom = await answer.boundingBox();
      if (bottom === null) throw new Error("the judge's answer is not drawn");
      expect(
        bottom.y + bottom.height - top,
        "the turn, its prompt clamped, ends within one viewport of its top",
      ).toBeLessThanOrEqual(size.height);
    });
  });
}

test("a judge's tool row opens its turn with the chart folded, a worker's row with it as ever", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const card = await openList(page);
  const verdict = await opened(
    card.getByRole("region", { name: /^Final verdict/ }),
  );
  await rowsOf(verdict, "Tool").first().getByRole("button").click();
  const reading = drawer(page);
  const chart = reading.getByRole("region", { name: "Conversation timeline" });
  await expect(chart).toBeVisible();
  // Folded to its one overlay row: a single lane, and Expand offered.
  await expect(chart.getByTestId("timeline-lane")).toHaveCount(1);
  const expand = chart.getByRole("button", { name: "Expand timeline" });
  await expect(expand).toBeVisible();
  // The judge's heading, the call the row opened and the ruling, together on
  // screen: each whole below the pinned chart and above the drawer's bottom.
  // llmlint: ignore[e2e_uses_accessible_selectors] `aria-current` is the package's only mark of the opened call.
  const call = reading.locator(MARKED).first();
  await expect(call).toBeVisible();
  for (const [what, shown] of [
    [
      "the heading",
      reading.getByText("Verdict judge · codex:primary", { exact: true }),
    ],
    ["the call", call],
    ["the ruling", reading.getByText(`Criteria met: ${facts.verdict}`)],
  ] as const)
    await expect
      .poll(async () => {
        const [box, pinned, panel] = await Promise.all([
          shown.boundingBox(),
          chart.boundingBox(),
          reading.boundingBox(),
        ]);
        if (box === null || pinned === null || panel === null) return false;
        return (
          box.y >= pinned.y + pinned.height - 0.5 &&
          box.y + box.height <= panel.y + panel.height + 0.5
        );
      }, `${what} is on screen below the chart`)
      .toBe(true);
  // Expand still expands it.
  await expand.click();
  await expect(
    chart.getByRole("button", { name: "Collapse timeline" }),
  ).toBeVisible();
  await expect
    .poll(() => chart.getByTestId("timeline-lane").count())
    .toBeGreaterThan(1);

  // A worker's row opens its conversation with the chart expanded to its lanes
  // by the focus, as it always has.
  await page.getByRole("button", { name: "Close detail" }).click();
  const worker = await opened(
    card.getByRole("region", { name: "Worker turn 1" }),
  );
  await rowsOf(worker, "Tool").first().getByRole("button").click();
  await expect(
    reading
      .getByRole("region", { name: "Conversation timeline" })
      .getByRole("button", { name: "Collapse timeline" }),
  ).toBeVisible();
});
