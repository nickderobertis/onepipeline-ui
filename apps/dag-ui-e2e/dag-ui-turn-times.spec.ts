import { execFileSync } from "node:child_process";
import { join } from "node:path";
import { expect, type Locator, type Page, test } from "@playwright/test";
import { z } from "zod";
import { type FixtureServer, startFixtureServer } from "./fixture-server";

/**
 * The drawer's conversation timeline, holding a worker's own turns and every tool
 * call at the start and length the run's records give them: under Claude Code and
 * under Codex, while the third turn runs and once the member settled with a readable
 * report, and in a run recorded before turn records named their transcripts. Against
 * the real `onepipeline-api serve` over `fixtures/runs.mjs`'s `buildTurnTimesRuns`,
 * whose schedule is what every bar is held to.
 */

const instant = z.string().datetime();
const callSchema = z.object({
  id: z.string().min(1),
  turn: z.number().int().positive(),
  name: z.string().min(1),
  startedAt: instant,
  seconds: z.number().positive(),
  /** What the records hold of it while its turn runs. */
  running: z.enum(["finished", "in-flight", "unrecorded"]),
});
const turnSchema = z.object({
  turn: z.number().int().positive(),
  startedAt: instant,
  seconds: z.number().positive(),
  /** How far the running turn's records reach. */
  runningSeconds: z.number().positive().optional(),
  reply: z.string().min(1),
  repliedAt: instant,
});
const factsSchema = z.object({
  run: z.string().min(1),
  workers: z
    .array(
      z.object({
        node: z.string().min(1),
        session: z.string().min(1),
        harness: z.string().min(1),
        turns: z.array(turnSchema).length(3),
        calls: z.array(callSchema).min(1),
      }),
    )
    .length(2),
  before: z.object({
    run: z.string().min(1),
    node: z.string().min(1),
    session: z.string().min(1),
    turn: z.object({ startedAt: instant, seconds: z.number() }),
    spanned: z.object({
      name: z.string(),
      startedAt: instant,
      seconds: z.number(),
    }),
    ended: z.object({ name: z.string(), at: instant }),
    untimed: z.object({ name: z.string(), id: z.string() }),
  }),
});
type Facts = z.infer<typeof factsSchema>;
type Worker = Facts["workers"][number];

let server: FixtureServer | undefined;
let facts: Facts;

// One server for the file: its last step settles what the first reads running.
test.describe.configure({ mode: "serial" });

test.beforeAll(async () => {
  server = await startFixtureServer("turn-times", ["--turn-times-corpus"]);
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

/** End both running turns and settle their members, through the corpus's writer. */
function settle(): void {
  execFileSync(
    process.execPath,
    [
      join(import.meta.dirname, "fixtures/serve-fixture.mjs"),
      "--workspace",
      up().workspace,
      "--settle-turn-times",
    ],
    { stdio: ["ignore", "inherit", "inherit"] },
  );
}

/** One bar or point of the chart, as it is announced and where it is drawn. */
interface Mark {
  readonly lane: string;
  readonly name: string;
  /** To the second, as the criteria hold them. */
  readonly start: number;
  /** `null` for a point, and for a bar whose length no record gives. */
  readonly seconds: number | null;
}

/** Open a conversation whole and give its timeline, expanded. */
async function openChart(
  page: Page,
  { run, node, session }: { run: string; node: string; session: string },
): Promise<Locator> {
  await page.goto(
    `${up().origin}/?run=${run}&node=${node}&event=dispatch.${session}`,
  );
  const chart = page
    .getByRole("region", { name: "Timeline item detail" })
    .getByRole("region", { name: "Conversation timeline" });
  await expect(
    chart.getByRole("button", { name: "Collapse timeline" }),
  ).toBeVisible();
  return chart;
}

const second = (iso: string) => Math.round(Date.parse(iso) / 1000);

/** Every mark the chart draws, read from what each one is announced as. */
async function marks(chart: Locator): Promise<Mark[]> {
  const announced = await chart
    .getByRole("button", { name: /, (?:span|point event)$/ })
    .evaluateAll((buttons) =>
      buttons.map((button) => ({
        name: button.getAttribute("aria-label") ?? "",
        described: (button.getAttribute("aria-describedby") ?? "")
          .split(/\s+/)
          .map((id) => document.getElementById(id)?.textContent ?? "")
          .join(" "),
      })),
    );
  return announced
    .map(({ name, described }) => {
      const field = (label: string) =>
        new RegExp(`${label}: ([^·]+?)(?: ·|$)`).exec(described)?.[1]?.trim();
      const start = field("Start") ?? "";
      const end = field("End");
      return {
        lane: field("Lane") ?? "",
        name: name.replace(/, (?:span|point event)$/, ""),
        start: second(start),
        seconds:
          name.endsWith("point event") || end === undefined
            ? null
            : second(end) - second(start),
      };
    })
    .sort(
      (left, right) =>
        left.start - right.start || left.name.localeCompare(right.name),
    );
}

const lane = (drawn: readonly Mark[], id: string) =>
  drawn
    .filter((mark) => mark.lane === id)
    .map(({ name, start, seconds }) => ({ name, start, seconds }));

/** What the chart must draw of `worker` while its third turn runs, or settled. */
function expected(worker: Worker, reading: "running" | "settled") {
  const running = reading === "running";
  return {
    turns: worker.turns.map(({ turn, startedAt, seconds, runningSeconds }) => ({
      name: `Worker turn ${turn}`,
      start: second(startedAt),
      seconds: running ? (runningSeconds ?? seconds) : seconds,
    })),
    tools: worker.calls
      .filter((call) => !running || call.running !== "unrecorded")
      .map(({ name, startedAt, seconds, running: held }) => ({
        name,
        start: second(startedAt),
        // A call still running has a start and no length yet.
        seconds: running && held === "in-flight" ? null : seconds,
      })),
    replies: worker.turns
      .filter(({ runningSeconds }) => !running || runningSeconds === undefined)
      .map(({ reply, repliedAt }) => ({
        name: `Agent message: ${reply}`,
        start: second(repliedAt),
        seconds: null,
      })),
  };
}

/**
 * Hold every bar's place in the plot to its times: the first turn's bar gives the
 * scale, and each other bar starts and ends where that scale puts it.
 */
async function expectDrawnToScale(
  chart: Locator,
  worker: Worker,
  bars: readonly { name: string; start: number; seconds: number | null }[],
) {
  const [first] = worker.turns;
  if (first === undefined) throw new Error("the worker took no turn");
  const boxOf = async (name: string) => {
    const box = await chart
      .getByRole("button", { name: `${name}, span`, exact: true })
      .boundingBox();
    if (box === null) throw new Error(`${name} has no box`);
    return box;
  };
  const reference = await boxOf("Worker turn 1");
  const pixels = reference.width / first.seconds;
  for (const { name, start, seconds } of bars) {
    if (seconds === null) continue;
    const box = await boxOf(name);
    const left = reference.x + (start - second(first.startedAt)) * pixels;
    expect(
      Math.abs(box.x - left),
      `${name} begins at its start`,
    ).toBeLessThanOrEqual(2);
    // A bar is never drawn narrower than it can be pressed.
    if (seconds * pixels > 12)
      expect(
        Math.abs(box.width - seconds * pixels),
        `${name} is as long as it ran`,
      ).toBeLessThanOrEqual(2);
  }
}

async function expectWorker(
  page: Page,
  worker: Worker,
  reading: "running" | "settled",
) {
  const chart = await openChart(page, { run: facts.run, ...worker });
  const wanted = expected(worker, reading);
  // Exact lists: a bar missing, drawn twice or drawn elsewhere fails here.
  await expect
    .poll(async () => lane(await marks(chart), "turns"))
    .toEqual(wanted.turns);
  const drawn = await marks(chart);
  expect(lane(drawn, "tools")).toEqual(wanted.tools);
  expect(lane(drawn, "messages")).toEqual(
    expect.arrayContaining(wanted.replies),
  );
  await expectDrawnToScale(chart, worker, [...wanted.turns, ...wanted.tools]);
  await expect(
    chart.getByRole("list", { name: /with no recorded time$/ }),
  ).toHaveCount(0);
  // The harness that ran each turn, on the turn's own card.
  const detail = page.getByRole("region", { name: "Timeline item detail" });
  const cards = detail.getByRole("article", { name: /^Turn / });
  await expect(cards).toHaveCount(worker.turns.length);
  for (const card of await cards.all())
    await expect(
      card.getByText(`worker · ${worker.harness}`, { exact: true }),
    ).toBeVisible();
}

for (const [place, harness] of ["Claude Code", "Codex"].entries())
  test(`draws a running ${harness} worker's turns and calls at their recorded times`, async ({
    page,
  }) => {
    const worker = facts.workers[place];
    if (worker === undefined)
      throw new Error(`the corpus holds no ${harness} worker`);
    await expectWorker(page, worker, "running");
  });

test("names a judge's turn for the judge, by its own number", async ({
  page,
}) => {
  const [worker] = facts.workers;
  if (worker === undefined) throw new Error("the corpus holds no worker");
  await openChart(page, { run: facts.run, ...worker });
  const detail = page.getByRole("region", { name: "Timeline item detail" });
  // The second turn's ruling, opened alone from the turn it ruled on.
  await detail
    .getByRole("link", { name: "Supervisor's ruling" })
    .nth(1)
    .click();
  const chart = detail.getByRole("region", { name: "Conversation timeline" });
  await expect
    .poll(async () => lane(await marks(chart), "turns").map(({ name }) => name))
    .toEqual(["Judge turn 2"]);
});

test("draws both workers' turns and calls once they settle, following an open drawer", async ({
  page,
}) => {
  const [claude, codex] = facts.workers;
  if (claude === undefined || codex === undefined)
    throw new Error("the corpus holds two workers");
  const chart = await openChart(page, { run: facts.run, ...claude });
  await expect
    .poll(async () => lane(await marks(chart), "tools"))
    .toEqual(expected(claude, "running").tools);
  settle();
  // The drawer already open takes the settled reading without being reopened.
  await expect
    .poll(async () => lane(await marks(chart), "tools"))
    .toEqual(expected(claude, "settled").tools);
  // Opened afresh, each worker's settled turns hold every call its history does,
  // the ones its readable report left out among them.
  await expectWorker(page, claude, "settled");
  await expectWorker(page, codex, "settled");
});

test("opens an older run with the times its journal holds, and lists a call with none", async ({
  page,
}) => {
  const { before } = facts;
  const chart = await openChart(page, before);
  await expect
    .poll(async () => lane(await marks(chart), "turns"))
    .toEqual([
      {
        name: "Worker turn 1",
        start: second(before.turn.startedAt),
        seconds: before.turn.seconds,
      },
    ]);
  expect(lane(await marks(chart), "tools")).toEqual([
    {
      name: before.spanned.name,
      start: second(before.spanned.startedAt),
      seconds: before.spanned.seconds,
    },
    // Recorded once, when it was over, and measured by nothing: the moment it ended.
    { name: before.ended.name, start: second(before.ended.at), seconds: null },
  ]);
  const untimed = chart.getByRole("list", {
    name: "1 tool call with no recorded time",
  });
  await expect(untimed.getByRole("listitem")).toHaveCount(1);
  await expect(untimed.getByRole("button")).toContainText(before.untimed.name);
});
