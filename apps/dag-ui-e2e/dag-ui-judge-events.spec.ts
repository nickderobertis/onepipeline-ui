import { execFileSync } from "node:child_process";
import { join } from "node:path";
import {
  type DagConversation,
  dagConversationSchema,
  readRuling,
  runTimelineSchema,
} from "@onepipeline-ui/dag-model";
import {
  EVENT_CATEGORIES,
  eventCategoryLabel,
} from "@onepipeline-ui/timeline-categories";
import { expect, type Locator, type Page, test } from "@playwright/test";
import { z } from "zod";
import { type FixtureServer, startFixtureServer } from "./fixture-server";
import { MARKED } from "./focus-recorder";

/**
 * A node's event list read as its dispatches' turns: every dispatch a card, every
 * turn a group headed by who acted, on which turn and with what verdict, and the
 * supervisor's and verdict judge's own tool calls, reasoning and messages the rows
 * of their rulings — read off the judge conversation the real `onepipeline-api
 * serve` serves over `fixtures/runs.mjs`'s `buildJudgeTurnsRuns`, in this host's
 * record shapes.
 *
 * One server for the file, because its last journey writes a fourth dispatch on
 * disk a step at a time — a supervisor's history record growing while the journal
 * says nothing — and reads each step arrive.
 */

const factsSchema = z.object({
  run: z.string().min(1),
  node: z.string().min(1),
  sessions: z.array(z.string().min(1)).length(4),
  newestTurns: z.number().int(),
});

let server: FixtureServer | undefined;
let facts: z.infer<typeof factsSchema>;

test.describe.configure({ mode: "serial" });

test.beforeAll(async () => {
  server = await startFixtureServer("judge-events", ["--judge-turns-corpus"]);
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

/** Take one step of the live dispatch through the module that wrote the corpus. */
function step(name: string): void {
  execFileSync(
    process.execPath,
    [
      join(import.meta.dirname, "fixtures/serve-fixture.mjs"),
      "--workspace",
      up().workspace,
      "--judge-turns-step",
      name,
    ],
    { stdio: ["ignore", "inherit", "inherit"] },
  );
}

type Turn = DagConversation["conversation"]["turns"][number];

async function judge(page: Page, session: string): Promise<Turn[]> {
  const answer = await page.request.get(
    `${up().origin}/api/v2/runs/${facts.run}/conversations/${session}.judge`,
  );
  return dagConversationSchema.parse(await answer.json()).conversation.turns;
}

async function timeline(page: Page) {
  const answer = await page.request.get(
    `${up().origin}/api/v2/runs/${facts.run}/timeline?scope=node&node=${facts.node}`,
  );
  return runTimelineSchema.parse(await answer.json());
}

async function openList(page: Page, query = ""): Promise<Locator> {
  await page.goto(
    `${up().origin}/?run=${facts.run}&node=${facts.node}${query}`,
  );
  const list = page.getByRole("region", { name: "Node transcript" });
  await expect(list.locator(".event-list-head")).toBeVisible();
  // The rulings are read off the served judge conversations; an address hiding
  // every kind a ruling holds leaves none to wait for.
  if (query === "")
    await expect(
      list
        .getByRole("region", { name: "Dispatch 3" })
        .getByRole("region", { name: /^Final verdict on turn 3/ }),
    ).toBeVisible();
  return list;
}

const card = (list: Locator, n: number) =>
  list.getByRole("region", { name: `Dispatch ${n}` });
const groups = (scope: Locator) => scope.locator("section.turn-group");
const head = (group: Locator) =>
  group.locator(":scope > .turn-group-bar > .turn-group-head");
const rows = (group: Locator) =>
  group.locator("article.group-row:not([hidden])");

/** Open a group if it is folded, and show every row it holds. */
async function openWhole(group: Locator): Promise<void> {
  if ((await head(group).getAttribute("aria-expanded")) === "false")
    await head(group).click();
  await expect(head(group)).toHaveAttribute("aria-expanded", "true");
  const more = group.getByRole("button", { name: /^Show \d+ more$/ });
  if ((await more.count()) > 0) await more.click();
  // And every repeat block open into each row it stands for.
  for (const block of await group
    .getByRole("button", { name: /^Show all \d+$/ })
    .all())
    await block.click();
}

/** The worker turn number a turn id names: `<session>.<n>` is turn `n + 1`. */
const workerTurn = (id: string) =>
  Number(id.slice(id.lastIndexOf(".") + 1)) + 1;

/** What a group's header is called for one served judge turn. */
function rulingTitle(turn: Turn, settled?: boolean): string {
  const on = workerTurn(turn.judge?.rules_on?.turn ?? "");
  const word = readRuling(
    turn.assistant ?? "",
    turn.judge?.kind === "verdict" ? settled : undefined,
  ).word;
  const title =
    turn.judge?.kind === "verdict"
      ? `Final verdict on turn ${on}`
      : `Judge ruling on turn ${on}`;
  return word === null ? title : `${title} · ${word}`;
}

/** The rows a served judge turn's group must list, in order: kind and words. */
function judgeRowsOf(turn: Turn): { kind: string; text: string }[] {
  const calls = turn.tools.filter((tool) => tool.kind !== "tool_result");
  const items = [
    ...calls.map((tool) => ({
      index: tool.index,
      kind: "tool",
      text: tool.name ?? "",
    })),
    ...(turn.agentEvents ?? []).map((said) => ({
      index: said.index,
      kind: said.kind,
      text: said.text,
    })),
  ].sort((left, right) => left.index - right.index);
  return [
    ...items.map(({ kind, text }) => ({ kind, text })),
    { kind: "message", text: readRuling(turn.assistant ?? "").sentence },
  ];
}

/** Every word a row's label may be: the four kinds and every other category's. */
const LABEL_WORDS = new Set([
  "TOOL",
  "MESSAGE",
  "REASONING",
  "SESSION",
  ...EVENT_CATEGORIES.map((category) =>
    eventCategoryLabel(category).toUpperCase(),
  ),
]);

/** A computed colour, `rgb(…)`, as HSL. */
function hsl(rgb: string): { h: number; s: number; l: number } {
  const [r, g, b] = (rgb.match(/[\d.]+/g) ?? [])
    .slice(0, 3)
    .map((part) => Number(part) / 255);
  if (r === undefined || g === undefined || b === undefined)
    throw new Error(rgb);
  const max = Math.max(r, g, b);
  const min = Math.min(r, g, b);
  const l = (max + min) / 2;
  const d = max - min;
  const s = d === 0 ? 0 : d / (1 - Math.abs(2 * l - 1));
  let h = 0;
  if (d !== 0) {
    if (max === r) h = ((g - b) / d) % 6;
    else if (max === g) h = (b - r) / d + 2;
    else h = (r - g) / d + 4;
  }
  return { h: (h * 60 + 360) % 360, s: s * 100, l: l * 100 };
}

const hueApart = (a: number, b: number) => {
  const d = Math.abs(a - b) % 360;
  return Math.min(d, 360 - d);
};

test("each dispatch is a card of its turns, headed by who acted and with what verdict", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const conversations: string[] = [];
  page.on("request", (request) => {
    const path = new URL(request.url()).pathname;
    if (path.includes("/conversations/")) conversations.push(path);
  });
  const list = await openList(page);

  // Newest first.
  await expect(list.locator("section.dispatch-card")).toHaveCount(3);
  expect(
    await list
      .locator("section.dispatch-card")
      .evaluateAll((cards) =>
        cards.map((card) => card.getAttribute("aria-label")),
      ),
  ).toEqual(["Dispatch 3", "Dispatch 2", "Dispatch 1"]);

  // Each card's groups: its session, then each worker turn with the rulings on
  // it — a ruling's turn the one its served `rules_on` names, its word its
  // ruling's, the claude-code verdict judge's its member's settled verdict.
  const settled = { 1: true, 2: false, 3: false } as const;
  for (const n of [1, 2, 3] as const) {
    const served = await judge(page, facts.sessions[n - 1] ?? "");
    const workers = served.reduce(
      (most, turn) =>
        Math.max(most, workerTurn(turn.judge?.rules_on?.turn ?? "")),
      0,
    );
    const expected: string[] = ["Session"];
    for (let worker = 1; worker <= workers; worker += 1) {
      expected.push(`Worker turn ${worker}`);
      for (const turn of served)
        if (
          (turn.judge?.kind === "supervisor" ||
            turn.judge?.kind === "verdict") &&
          workerTurn(turn.judge.rules_on?.turn ?? "") === worker
        )
          expected.push(
            turn.user === "" && turn.tools.length === 0
              ? `Judge ruling on turn ${worker}${
                  // A ruling whose history is gone takes its word from the
                  // journal's own message, which says it in the same JSON.
                  " · not done"
                }`
              : rulingTitle(turn, settled[n]),
          );
    }
    expect(
      await groups(card(list, n)).evaluateAll((all) =>
        all.map((group) => group.getAttribute("aria-label")),
      ),
    ).toEqual(expected);
  }
  for (const word of ["done", "not done", "criteria met", "criteria not met"])
    await expect(
      list.locator("section.turn-group").filter({
        has: page.locator(".turn-group-word", {
          hasText: RegExp(`^· ${word}$`),
        }),
      }),
    ).not.toHaveCount(0);
  await expect(
    card(list, 2).getByRole("region", {
      name: "Final verdict on turn 1 · criteria not met",
    }),
  ).toBeVisible();

  // Only the newest dispatch's newest worker turn and the rulings on it are open.
  const open = await list
    .locator("section.turn-group[data-open='true']")
    .evaluateAll((all) => all.map((group) => group.getAttribute("aria-label")));
  expect(open).toEqual([
    `Worker turn ${facts.newestTurns}`,
    `Judge ruling on turn ${facts.newestTurns} · done`,
    `Final verdict on turn ${facts.newestTurns} · criteria not met`,
  ]);

  // Opening the list read each dispatch's judge conversation exactly once, and
  // no other conversation.
  await page.waitForTimeout(2_000);
  expect([...conversations].sort()).toEqual(
    facts.sessions
      .slice(0, 3)
      .map(
        (session) => `/api/v2/runs/${facts.run}/conversations/${session}.judge`,
      )
      .sort(),
  );

  // A folded group says, per kind, how many rows it holds, and when and how long.
  for (const n of [3, 2, 1]) {
    const all = groups(card(list, n));
    for (let at = 0; at < (await all.count()); at += 1) {
      const group = all.nth(at);
      if ((await group.getAttribute("data-open")) === "true") continue;
      const counts = Object.fromEntries(
        await group
          .locator(".turn-group-count")
          .evaluateAll((badges) =>
            badges.map((badge) => [
              badge.getAttribute("data-kind"),
              Number(badge.textContent),
            ]),
          ),
      );
      await expect(group.locator(".turn-group-meta")).toHaveText(
        /\d{1,2}:\d{2}(:\d{2})?( [AP]M)?( · \S+)?$/,
      );
      if ((await group.getAttribute("data-role")) !== "session")
        await expect(group.locator(".turn-group-meta")).toContainText(" · ");
      await openWhole(group);
      const held = await rows(group).evaluateAll((all) =>
        all.map((row) => row.getAttribute("data-kind")),
      );
      const tally: Record<string, number> = {};
      for (const kind of held)
        if (kind !== null) tally[kind] = (tally[kind] ?? 0) + 1;
      expect(counts, (await group.getAttribute("aria-label")) ?? "").toEqual(
        tally,
      );
    }
  }
});

test("a ruling's rows are its judge's own calls, reasoning and messages, its last the ruling said", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const list = await openList(page);
  const settled = { 1: true, 2: false, 3: false } as const;
  const served = await timeline(page);
  const bounds = new Set(
    served.spans
      .flatMap((span) => span.events)
      .filter(
        (event) =>
          event.kind === "turn-started" || event.kind === "turn-completed",
      )
      .map((event) => event.record_id ?? event.id),
  );
  for (const n of [1, 2, 3] as const) {
    for (const turn of await judge(page, facts.sessions[n - 1] ?? "")) {
      if (turn.judge?.kind !== "supervisor" && turn.judge?.kind !== "verdict")
        continue;
      const missing = turn.user === "" && turn.tools.length === 0;
      const group = card(list, n).getByRole("region", {
        name: missing
          ? `Judge ruling on turn ${workerTurn(turn.judge.rules_on?.turn ?? "")} · not done`
          : rulingTitle(turn, settled[n]),
      });
      await openWhole(group);
      const shown = await rows(group).evaluateAll((all) =>
        all.map((row) => ({
          kind: row.getAttribute("data-kind") ?? "",
          text: row.querySelector(".group-row-text")?.textContent ?? "",
        })),
      );
      if (missing) {
        // Its history is gone: the journal's supervisor message is its one row.
        expect(shown).toEqual([
          { kind: "message", text: "Not done: Part three is still untouched." },
        ]);
        continue;
      }
      const expected = judgeRowsOf(turn);
      expect(shown.map(({ kind }) => kind)).toEqual(
        expected.map(({ kind }) => kind),
      );
      for (const [at, row] of shown.entries())
        expect(row.text).toContain(expected[at]?.text ?? "");
      // Said as its sentence, never as JSON — or, for prose, as recorded.
      const last = shown.at(-1)?.text ?? "";
      expect(last).not.toContain('{"completion"');
      expect(last).not.toContain('{"value"');
      if (turn.harness.startsWith("claude-code"))
        expect(last).toBe(turn.assistant);
      // A call and its result are one row, each call once.
      expect(shown.filter(({ kind }) => kind === "tool")).toHaveLength(
        turn.tools.filter((tool) => tool.kind !== "tool_result").length,
      );
    }
  }

  // The claude-code verdict judge: its described call reads its description
  // before its command, and the call whose result failed reads as failed.
  const verdict = card(list, 2).getByRole("region", {
    name: /^Final verdict on turn 1/,
  });
  const described = verdict.locator("article.group-row", {
    hasText: "Show what the last commit changed",
  });
  await expect(described.locator(".group-row-lead")).toHaveText(
    "Show what the last commit changed",
  );
  await expect(described.locator(".group-row-command")).toHaveText(
    "git diff --stat HEAD~1",
  );
  expect(
    await described
      .locator(".group-row-text")
      .evaluate((text) => [...text.children].map((child) => child.className)),
  ).toEqual(["group-row-tool", "group-row-lead", "group-row-command"]);
  const failed = verdict.locator("article.group-row", {
    hasText: "git_status",
  });
  await expect(failed).toHaveCount(1);
  await expect(failed).toHaveAttribute("data-status", "failed");
  await expect(failed).toContainText("failed");

  // No row is a turn's start or end, and every label is a kind's or a category's.
  for (const n of [1, 2, 3])
    for (const group of await groups(card(list, n)).all())
      await openWhole(group);
  const every = await list.locator("article.group-row").evaluateAll((all) =>
    all.map((row) => ({
      id: row.getAttribute("data-row-id") ?? "",
      label: (row.querySelector(".row-label")?.textContent ?? "").toUpperCase(),
    })),
  );
  expect(every.length).toBeGreaterThan(40);
  for (const { id, label } of every) {
    expect(bounds.has(id), id).toBe(false);
    expect(LABEL_WORDS.has(label), label).toBe(true);
    expect(["EVENT", "TURN", "JUDGE"]).not.toContain(label);
  }

  // A retried dispatch is opened by its records, in its own Session group.
  for (const kind of ["node-dispatched", "retry-requested"]) {
    const record = served.spans
      .flatMap((span) => span.events)
      .find(
        (event) =>
          event.kind === kind && event.dispatch_group?.label === "Dispatch 2",
      );
    expect(record, kind).toBeDefined();
    await expect(
      card(list, 2)
        .getByRole("region", { name: "Session" })
        .locator(
          `article.group-row[data-row-id="${record?.record_id ?? record?.id}"]`,
        ),
    ).toHaveCount(1);
  }
  // A verification inside a dispatch's time reads outside every card.
  const checks = list.locator("article.transcript-item", {
    hasText: /^VERIFICATION/i,
  });
  await expect(checks).not.toHaveCount(0);
  for (const check of await checks.all())
    expect(
      await check.evaluate((row) => row.closest(".dispatch-card") === null),
    ).toBe(true);
});

test("a group's rows hang from a tree line, eight at a time", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const list = await openList(page);
  const session = card(list, 3).getByRole("region", { name: "Worker turn 2" });
  await head(session).click();
  const held = rows(session);
  await expect(held).toHaveCount(8);
  // What is left counts every row it holds, a repeat block's every pass.
  const more = session.getByRole("button", { name: /^Show \d+ more$/ });
  const rest = Number((await more.textContent())?.match(/\d+/)?.[0]);
  expect(rest).toBeGreaterThan(0);
  await more.click();
  for (const block of await session
    .getByRole("button", { name: /^Show all \d+$/ })
    .all())
    await block.click();
  await expect(held).toHaveCount(8 + rest);
  const tree = session.locator(".turn-group-rows");
  const line = await tree.evaluate((element) => {
    const style = getComputedStyle(element);
    return {
      width: Number.parseFloat(style.borderLeftWidth),
      style: style.borderLeftStyle,
      left: element.getBoundingClientRect().left,
    };
  });
  expect(line.width).toBeGreaterThan(0);
  expect(line.style).not.toBe("none");
  for (const label of await held.locator(".row-label").all()) {
    const box = await label.boundingBox();
    expect(box?.x ?? 0).toBeGreaterThan(line.left);
  }
});

test("a worker's repeated loop is one block of its turn, opened to every pass, and an address to a pass opens it", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const list = await openList(page);
  const turn = card(list, 3).getByRole("region", { name: "Worker turn 2" });
  // Folded, the turn counts every row it holds, each pass of the loop included:
  // seven Reads, three checks and the commit; its opening reasoning and three more.
  await expect(head(turn)).toHaveAttribute("aria-expanded", "false");
  const count = (kind: string) =>
    turn.locator(`.turn-group-count[data-kind='${kind}']`);
  await expect(count("tool")).toHaveText("11");
  await expect(count("reasoning")).toHaveText("4");

  // Open, its first eight rows show, and the block past them is counted as the
  // six rows it holds, with the commit and the closing message.
  await head(turn).click();
  await expect(rows(turn)).toHaveCount(8);
  await turn.getByRole("button", { name: "Show 8 more" }).click();
  const blocks = turn.locator("section.transcript-cycle");
  await expect(blocks).toHaveCount(1);
  const block = blocks.first();
  await expect(block).toHaveAttribute("data-cycle-count", "3");
  await expect(block.locator(".transcript-cycle-count")).toHaveText("×3");
  // Closed, it shows one pass: the check and the reasoning after it.
  const shown = rows(block);
  await expect(shown).toHaveCount(2);
  await expect(shown.nth(0)).toContainText("just check");
  await expect(shown.nth(1)).toHaveAttribute("data-kind", "reasoning");
  // Every other row of the turn stands outside it, once.
  await expect(rows(turn)).toHaveCount(2 + 10);

  // Opened, it shows every pass, in order; closed again, one.
  const toggle = block.getByRole("button", { name: "Show all 6" });
  await expect(toggle).toHaveAttribute("aria-expanded", "false");
  await toggle.click();
  await expect(shown).toHaveCount(6);
  expect(
    await shown.evaluateAll((all) =>
      all.map((row) => row.getAttribute("data-kind")),
    ),
  ).toEqual(["tool", "reasoning", "tool", "reasoning", "tool", "reasoning"]);
  await block.getByRole("button", { name: "Show one pass" }).click();
  await expect(shown).toHaveCount(2);

  // An address naming the last pass's check opens its turn and its block to it.
  const last = await block
    .locator("article.group-row[data-kind='tool']")
    .last()
    .getAttribute("data-row-id");
  expect(last).not.toBeNull();
  await page.goto(
    `${up().origin}/?run=${facts.run}&node=${facts.node}&event=${encodeURIComponent(last ?? "")}`,
  );
  const opened = page
    .getByRole("region", { name: "Node transcript" })
    .getByRole("region", { name: "Dispatch 3" })
    .getByRole("region", { name: "Worker turn 2" });
  await expect(head(opened)).toHaveAttribute("aria-expanded", "true");
  const reopened = opened.locator("section.transcript-cycle").first();
  await expect(
    reopened.getByRole("button", { name: "Show one pass" }),
  ).toHaveAttribute("aria-expanded", "true");
  const member = reopened.locator(`article.group-row[data-row-id="${last}"]`);
  await expect(member).toBeVisible();
  await expect(member).toHaveAttribute("aria-current", "true");
  await expect(
    page.getByRole("region", { name: "Timeline item detail" }),
  ).toBeVisible();
});

test("colour says what happened, never who: muted kinds, the base label's type, nothing clipped", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const list = await openList(page);
  for (const n of [1, 2, 3])
    for (const group of await groups(card(list, n)).all())
      await openWhole(group);

  const style = (locator: Locator) =>
    locator.evaluate((element) => {
      const computed = getComputedStyle(element);
      return {
        color: computed.color,
        fontSize: computed.fontSize,
        fontWeight: computed.fontWeight,
        textTransform: computed.textTransform,
        fontFamily: computed.fontFamily,
        background: computed.backgroundColor,
        border: `${computed.borderTopWidth} ${computed.borderTopStyle}`,
      };
    });
  // Worker and judge rows of one kind draw alike, and so do their groups.
  const workerTool = card(list, 3)
    .getByRole("region", { name: "Worker turn 1" })
    .locator("article.group-row[data-kind='tool'] .row-label")
    .first();
  const judgeTool = card(list, 3)
    .getByRole("region", { name: /^Judge ruling on turn 1/ })
    .locator("article.group-row[data-kind='tool'] .row-label")
    .first();
  expect(await style(judgeTool)).toEqual(await style(workerTool));
  const surfaces = (locator: Locator) =>
    locator.evaluate((element) => {
      const computed = getComputedStyle(element);
      return [
        computed.backgroundColor,
        computed.borderTopColor,
        computed.borderLeftColor,
      ];
    });
  const workerGroup = card(list, 3).getByRole("region", {
    name: "Worker turn 1",
  });
  const judgeGroup = card(list, 3).getByRole("region", {
    name: /^Judge ruling on turn 1/,
  });
  expect(await surfaces(head(judgeGroup))).toEqual(
    await surfaces(head(workerGroup)),
  );
  expect(
    await surfaces(judgeGroup.locator("article.group-row").first()),
  ).toEqual(await surfaces(workerGroup.locator("article.group-row").first()));

  // The base EVENT label: a quiet row's own eyebrow.
  const base = list
    .locator("article.transcript-item:not(.group-row) .eyebrow")
    .first();
  for (const theme of ["dark", "light"] as const) {
    await page.evaluate((dark) => {
      document.documentElement.classList.toggle("dark", dark);
    }, theme === "dark");
    const baseStyle = await style(base);
    const baseL = hsl(baseStyle.color).l;
    const kinds: Record<string, { h: number; s: number; l: number }> = {};
    const glyphs: Record<string, string> = {};
    for (const kind of ["tool", "message", "reasoning", "session-record"]) {
      const label = list
        .locator(`article.group-row[data-kind='${kind}'] .row-label`)
        .first();
      const own = await style(label);
      // The base label's type, with no pill, fill or border.
      expect(own.fontSize, kind).toBe(baseStyle.fontSize);
      expect(own.fontWeight, kind).toBe(baseStyle.fontWeight);
      expect(own.textTransform, kind).toBe(baseStyle.textTransform);
      expect(own.background, kind).toBe("rgba(0, 0, 0, 0)");
      expect(own.border, kind).toMatch(/^0px/);
      // Its glyph first, before the whole word, both in the kind's colour.
      const glyph = await label.evaluate((element) => {
        const svg = element.firstElementChild;
        return {
          tag: svg?.tagName.toLowerCase(),
          drawn: svg?.innerHTML ?? "",
          colour: svg === null ? "" : getComputedStyle(svg).color,
          word: element.textContent,
        };
      });
      expect(glyph.tag, kind).toBe("svg");
      expect(glyph.colour, kind).toBe(own.color);
      expect(glyph.word, kind).toMatch(/^(Tool|Message|Reasoning|Session)$/);
      glyphs[kind] = glyph.drawn;
      const colour = hsl(own.color);
      kinds[kind] = colour;
      expect(colour.s, `${theme} ${kind} saturation`).toBeLessThanOrEqual(40.5);
      expect(
        Math.abs(colour.l - baseL),
        `${theme} ${kind} lightness`,
      ).toBeLessThanOrEqual(15);
    }
    expect(kinds["session-record"]?.s ?? 100).toBeLessThanOrEqual(10.5);
    const hues = ["tool", "message", "reasoning"].map(
      (kind) => kinds[kind]?.h ?? 0,
    );
    for (const [i, a] of hues.entries())
      for (const b of hues.slice(i + 1))
        expect(hueApart(a, b)).toBeGreaterThanOrEqual(30);
    expect(new Set(Object.values(glyphs)).size).toBe(4);
  }

  // No label is clipped by its box, a verification's among them.
  const clipped = await list
    .locator(".row-label, article.transcript-item .eyebrow")
    .evaluateAll((labels) =>
      labels
        .filter((label) => label.scrollWidth > label.clientWidth + 0.5)
        .map((label) => label.textContent),
    );
  expect(clipped).toEqual([]);
});

test("the filter offers the four kinds, shows one alone, and reads the old session type as all four", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const list = await openList(page);
  const filter = list.locator(".event-type-filter");
  await filter.locator("summary").click();
  const offered = await filter
    .locator("label > span:first-of-type")
    .allTextContents();
  for (const kind of ["Tool call", "Message", "Reasoning", "Session"])
    expect(offered).toContain(kind);
  for (const gone of ["Turn", "Judge", "Agent message", "Session lifecycle"])
    expect(offered).not.toContain(gone);

  await filter.getByRole("button", { name: "Clear" }).click();
  await filter.getByRole("checkbox", { name: "Reasoning" }).check();
  for (const n of [1, 2, 3])
    for (const group of await groups(card(list, n)).all())
      await openWhole(group);
  const kinds = await list
    .locator("article.group-row")
    .evaluateAll((all) => all.map((row) => row.getAttribute("data-kind")));
  expect(kinds.length).toBeGreaterThan(0);
  expect(new Set(kinds)).toEqual(new Set(["reasoning"]));
  await expect(
    list.locator("article.transcript-item:not(.group-row)"),
  ).toHaveCount(0);

  // An address written before the split, naming the `session` type.
  await openList(page, "&hide-event=session");
  await list.locator(".event-type-filter summary").click();
  for (const kind of ["Tool call", "Message", "Reasoning", "Session"])
    await expect(
      list.getByRole("checkbox", { name: kind, exact: true }),
    ).not.toBeChecked();
});

/** The drawer's marked item, once the row it opened on has been read. */
async function marked(page: Page): Promise<Locator> {
  const drawer = page.getByRole("region", { name: "Timeline item detail" });
  const item = drawer.locator(MARKED).first();
  await expect(item).toBeVisible();
  await expect(item).toBeInViewport();
  return item;
}

/** Close the drawer, so the list behind it can be read and clicked again. */
async function close(page: Page): Promise<void> {
  await page.getByRole("button", { name: "Close detail" }).click();
  await expect(
    page.getByRole("region", { name: "Timeline item detail" }),
  ).toHaveCount(0);
}

/** The conversation turn a marked item is in, or is. */
const turnOf = (item: Locator) =>
  item.evaluate((element) =>
    element.closest("[data-turn-id]")?.getAttribute("data-turn-id"),
  );

test("a judge row opens its judge's conversation on that turn, a worker row the worker's", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const list = await openList(page);
  const ruling = card(list, 3).getByRole("region", {
    name: /^Judge ruling on turn 3/,
  });
  const served = (await judge(page, facts.sessions[2] ?? "")).find(
    (turn) =>
      turn.judge?.kind === "supervisor" &&
      workerTurn(turn.judge.rules_on?.turn ?? "") === 3,
  );
  for (const kind of ["tool", "reasoning", "message"]) {
    await ruling
      .locator(`article.group-row[data-kind='${kind}'] button`)
      .first()
      .click();
    // The address names that judge turn's item.
    await expect
      .poll(() => new URL(page.url()).searchParams.get("event"))
      .toMatch(
        RegExp(
          `^~${served?.id.replaceAll(".", "\\.")}~${kind === "tool" ? "tool_call" : kind === "message" ? "(message|answer)" : "reasoning"}`,
        ),
      );
    const item = await marked(page);
    expect(await turnOf(item)).toBe(served?.id);
    if (kind === "reasoning")
      await expect(item).toContainText("Checking turn 3's commit");
    await close(page);
  }
  // A codex verdict judge's call carries no identity: found by its index.
  const verdict = card(list, 1).getByRole("region", {
    name: /^Final verdict on turn 2/,
  });
  await openWhole(verdict);
  await verdict
    .locator("article.group-row[data-kind='tool'] button")
    .first()
    .click();
  const call = await marked(page);
  await expect(call).toContainText("command_execution");
  const first = (await judge(page, facts.sessions[0] ?? "")).find(
    (turn) => turn.judge?.kind === "verdict",
  );
  expect(await turnOf(call)).toBe(first?.id);
  expect(first?.tools.every((tool) => tool.toolCallId === undefined)).toBe(
    true,
  );
  await close(page);
  // A worker row opens the worker's conversation on its turn.
  const worker = card(list, 3).getByRole("region", { name: "Worker turn 3" });
  await worker
    .locator("article.group-row[data-kind='reasoning'] button")
    .click();
  const said = await marked(page);
  await expect(said).toContainText("Part 3: reading its component first.");
  expect(await turnOf(said)).toBe(`${facts.sessions[2]}.2`);
});

test("at a phone's width rows keep their labels and drop their times", async ({
  page,
}) => {
  await page.setViewportSize({ width: 390, height: 844 });
  const list = await openList(page);
  const open = card(list, 3).getByRole("region", { name: "Worker turn 3" });
  for (const time of await open.locator(".group-row-time").all())
    await expect(time).toBeHidden();
  const folded = card(list, 3).getByRole("region", { name: "Worker turn 1" });
  await expect(folded.locator(".turn-group-counts")).toBeHidden();
  await expect(folded.locator(".turn-group-meta")).toBeHidden();
  await expect(
    card(list, 3)
      .getByRole("region", { name: /^Judge ruling on turn 1 · not done/ })
      .locator(".turn-group-word"),
  ).toBeVisible();
  for (const label of await open.locator(".row-label").all()) {
    await expect(label.locator("svg")).toBeVisible();
    await expect(label).toHaveText(/^(Tool|Message|Reasoning|Session)$/);
  }
});

test("a judge at work streams its rows in as it writes them, the reader's groups as they left them", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const list = await openList(page);
  // The reader opens an older dispatch's folded turn and folds a default-open one.
  const older = card(list, 1).getByRole("region", { name: "Worker turn 1" });
  await head(older).click();
  const newest = card(list, 3).getByRole("region", { name: "Worker turn 3" });
  await head(newest).click();
  await expect(head(older)).toHaveAttribute("aria-expanded", "true");
  await expect(head(newest)).toHaveAttribute("aria-expanded", "false");

  // A fourth dispatch opens and its supervisor begins: its history record holds
  // the run's start and its first reasoning, and the journal its turn's start.
  step("dispatch");
  const fourth = card(list, 4);
  const ruling = fourth.getByRole("region", {
    name: /^Judge ruling on turn 1/,
  });
  await expect(ruling).toBeVisible({ timeout: 30_000 });
  await expect(rows(ruling)).toHaveCount(1);
  await expect(rows(ruling).first()).toHaveAttribute("data-kind", "reasoning");
  await expect(rows(ruling).first()).toContainText(
    "Checking turn 1's commit against the brief.",
  );

  // The judge works, writing only to its history record: each call, and each
  // thing it says, arrives while its turn has not ended.
  step("judge:1");
  await expect(rows(ruling)).toHaveCount(2);
  await expect(rows(ruling).nth(1)).toHaveAttribute("data-kind", "tool");
  step("judge:2");
  await expect(rows(ruling)).toHaveCount(3);
  await expect(rows(ruling).nth(2)).toHaveAttribute("data-kind", "message");
  await expect(rows(ruling).nth(2)).toContainText("Turn 1's commit is there.");
  await expect(ruling.locator(".turn-group-word")).toHaveCount(0);

  // It rules: the turn ends, and its ruling reads as its sentence.
  step("rule");
  await expect(ruling).toHaveAttribute(
    "aria-label",
    "Judge ruling on turn 1 · done",
    { timeout: 30_000 },
  );
  await expect(rows(ruling).last()).toContainText(
    "Done: Part one is committed again.",
  );
  // What the reader opened and folded is as they left it.
  await expect(head(older)).toHaveAttribute("aria-expanded", "true");
  await expect(head(newest)).toHaveAttribute("aria-expanded", "false");
});
