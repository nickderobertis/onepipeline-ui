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
import {
  type APIResponse,
  expect,
  type Locator,
  type Page,
  type Route,
  test,
} from "@playwright/test";
import { z } from "zod";
import { type FixtureServer, startFixtureServer } from "./fixture-server";
import { MARKED } from "./focus-recorder";
import {
  dispatchCards,
  SHOW_REST,
  turnGroups,
  turnGroupToggle,
} from "./observatory-locators";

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
  await expect(list.getByRole("heading", { name: "Events" })).toBeVisible();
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

const card = dispatchCards;
const groups = turnGroups;
const head = turnGroupToggle;
/** The rows `group` shows: a folded group's, or a closed block's, are hidden. */
const rows = (group: Locator) => group.getByRole("article");
/** Every dispatch card of `list`, the continued ones among them, oldest first. */
const cards = (list: Locator) =>
  list.getByRole("region", { name: /^Dispatch \d+(, continued)?$/ });
/** The rows of one kind `scope` shows, by the word its label reads. */
const rowsOf = (scope: Locator, word: string) =>
  rows(scope).filter({
    has: scope.page().getByText(word, { exact: true }),
  });

/** Open a group if it is folded, and show every row it holds. */
async function openWhole(group: Locator): Promise<void> {
  if ((await head(group).getAttribute("aria-expanded")) === "false")
    await head(group).click();
  await expect(head(group)).toHaveAttribute("aria-expanded", "true");
  const more = group.getByRole("button", { name: SHOW_REST });
  if ((await more.count()) > 0) await more.click();
  // And every repeat block open into each row it stands for.
  for (const block of await group
    .getByRole("button", { name: /^Show all \d+$/ })
    .all())
    await block.click();
}

/**
 * Open every folded group of `list`, and show every row each holds: from the keyboard,
 * so an open filter over the list does not stand between a key and the group.
 */
async function openEvery(list: Locator): Promise<void> {
  const all = groups(list);
  for (const closed of [
    all.getByRole("button", { expanded: false }),
    all.getByRole("button", { name: SHOW_REST }),
    // The repeat blocks among the rows only then shown.
    all.getByRole("button", { expanded: false }),
  ])
    while ((await closed.count()) > 0) await closed.first().press("Enter");
}

/** The worker turn number a turn id names: `<session>.<n>` is turn `n + 1`. */
const workerTurn = (id: string) =>
  Number(id.slice(id.lastIndexOf(".") + 1)) + 1;

/**
 * The worker turn a served ruling is read under: the one its `rules_on` names,
 * else — a ruling on a turn the worker's transcript holds none of — a
 * supervisor's own count among the conversation's supervisors, a verdict
 * judge's the last worker turn.
 */
function rulingOn(
  served: readonly Turn[],
  turn: Turn,
  workers: number,
): number {
  const tied = turn.judge?.rules_on?.turn;
  if (tied !== undefined) return workerTurn(tied);
  if (turn.judge?.kind !== "supervisor") return workers;
  return (
    served.filter((each) => each.judge?.kind === "supervisor").indexOf(turn) + 1
  );
}

/** The last worker turn any served ruling is tied to. */
const tiedWorkers = (served: readonly Turn[]): number =>
  served.reduce((most, turn) => {
    const tied = turn.judge?.rules_on?.turn;
    return tied === undefined ? most : Math.max(most, workerTurn(tied));
  }, 0);

/** What a group's header is called for one served judge turn. */
function rulingTitle(
  turn: Turn,
  settled?: boolean,
  on = workerTurn(turn.judge?.rules_on?.turn ?? ""),
): string {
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

/** Each dispatch is a card of its turns, headed by who acted and with what verdict. */
async function cardsOfTurns(
  page: Page,
  list: Locator,
  conversations: readonly string[],
): Promise<void> {
  // Oldest first, each dispatch opening once and continued after each check its
  // node made meanwhile, all of one dispatch's cards before the next's.
  const named = await cards(list).evaluateAll((all) =>
    all.map((card) => card.getAttribute("aria-label") ?? ""),
  );
  expect(named.filter((name) => !name.endsWith(", continued"))).toEqual([
    "Dispatch 1",
    "Dispatch 2",
    "Dispatch 3",
  ]);
  for (const n of [1, 2, 3])
    expect(named).toContain(`Dispatch ${n}, continued`);
  const dispatchOf = (name: string) => name.replace(", continued", "");
  expect(named.map(dispatchOf)).toEqual(named.map(dispatchOf).sort());

  // Each dispatch's turns in the order they were taken: each worker turn, then the
  // rulings made after it — a ruling's turn the one its served `rules_on` names,
  // its word its ruling's, the claude-code verdict judge's its member's settled
  // verdict. The session's own records read between and inside them.
  const settled = { 1: true, 2: false, 3: false } as const;
  for (const n of [1, 2, 3] as const) {
    const served = await judge(page, facts.sessions[n - 1] ?? "");
    const workers = tiedWorkers(served);
    const expected: string[] = [];
    let taken = 0;
    for (const turn of served) {
      if (turn.judge?.kind !== "supervisor" && turn.judge?.kind !== "verdict")
        continue;
      const on = rulingOn(served, turn, workers);
      for (; taken < Math.min(on, workers); taken += 1)
        expected.push(`Worker turn ${taken + 1}`);
      expected.push(
        turn.user === "" && turn.tools.length === 0
          ? // A ruling whose history is gone takes its word from the journal's
            // own message, which says it in the same JSON.
            `Judge ruling on turn ${on} · not done`
          : rulingTitle(turn, settled[n], on),
      );
    }
    // A ruling tied to no worker turn still reads where it was made, under its
    // own count: dispatch 2's second ruling, on a turn its worker never took.
    const untied = served.filter(
      (turn) =>
        (turn.judge?.kind === "supervisor" || turn.judge?.kind === "verdict") &&
        turn.judge.rules_on === undefined,
    );
    expect(untied, `dispatch ${n}'s untied rulings`).toHaveLength(
      n === 2 ? 1 : 0,
    );
    const drawn = await groups(card(list, n)).evaluateAll((all) =>
      all.map((group) => group.getAttribute("aria-label") ?? ""),
    );
    expect(drawn[0]).toBe("Session");
    expect(
      drawn.filter(
        (name) => name !== "Session" && !name.endsWith(", continued"),
      ),
    ).toEqual(expected);
  }
  for (const word of ["done", "not done", "criteria met", "criteria not met"])
    await expect(
      groups(list).filter({
        has: page.getByText(`· ${word}`, { exact: true }),
      }),
    ).not.toHaveCount(0);
  await expect(
    card(list, 2).getByRole("region", {
      name: "Final verdict on turn 1 · criteria not met",
    }),
  ).toBeVisible();

  // Only the newest dispatch's newest worker turn and the rulings on it are open,
  // and, the node still running, the list's last group with its newest record.
  const open = await groups(list).evaluateAll((all) =>
    all
      .filter((group) => group.getAttribute("data-open") === "true")
      .map((group) => group.getAttribute("aria-label")),
  );
  expect(open).toEqual([
    `Worker turn ${facts.newestTurns}`,
    `Judge ruling on turn ${facts.newestTurns} · done`,
    `Final verdict on turn ${facts.newestTurns} · criteria not met`,
    "Session",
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
  const all = groups(list);
  for (let at = 0; at < (await all.count()); at += 1) {
    const group = all.nth(at);
    if ((await head(group).getAttribute("aria-expanded")) === "true") continue;
    // llmlint: ignore-block[e2e_uses_accessible_selectors] a folded header's counts are each a kind's glyph, drawn aria-hidden, beside a number, and its start and duration one span of its button's text: the criterion is how many of each kind it paints and that it shows when and how long, and none of those parts has a role or name of its own.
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
    // How long a turn took is said once, on the part of it that opens it.
    if (
      (await group.getAttribute("data-role")) !== "session" &&
      !(await group.getAttribute("aria-label"))?.endsWith(", continued")
    )
      await expect(group.locator(".turn-group-meta")).toContainText(" · ");
    // llmlint: ignore-end[e2e_uses_accessible_selectors]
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

/** A ruling's rows are its judge's own calls, reasoning and messages, its last the ruling said. */
async function rulingRows(page: Page, list: Locator): Promise<void> {
  const settled = { 1: true, 2: false, 3: false } as const;
  const served = await timeline(page);
  await openEvery(list);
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
    const conversation = await judge(page, facts.sessions[n - 1] ?? "");
    const workers = tiedWorkers(conversation);
    for (const turn of conversation) {
      if (turn.judge?.kind !== "supervisor" && turn.judge?.kind !== "verdict")
        continue;
      const missing = turn.user === "" && turn.tools.length === 0;
      const on = rulingOn(conversation, turn, workers);
      const title = missing
        ? `Judge ruling on turn ${on} · not done`
        : rulingTitle(turn, settled[n], on);
      // A ruling another record interrupted reads on in a continued group.
      const parts = card(list, n)
        .getByRole("region", { name: title, exact: true })
        .or(
          card(list, n).getByRole("region", {
            name: `${title}, continued`,
            exact: true,
          }),
        );
      const listed = await rows(parts).evaluateAll((all) =>
        all.map((row) => ({
          kind: row.getAttribute("data-kind") ?? "",
          // llmlint: ignore[e2e_uses_accessible_selectors] a row's content is the span its label and time sit beside, which has no role of its own, and the criterion is that content exactly, a judge's Markdown as recorded.
          text: row.querySelector(".group-row-text")?.textContent ?? "",
        })),
      );
      // The session's own records made while the judge worked read among its rows.
      const shown = listed.filter(({ kind }) => kind !== "session-record");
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
  const described = rows(verdict).filter({
    hasText: "Show what the last commit changed",
  });
  // llmlint: ignore-block[e2e_uses_accessible_selectors] the criterion is the order a TOOL row paints its parts in, tool name, description, then command, and they are spans of one button with no role or name each.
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
  // llmlint: ignore-end[e2e_uses_accessible_selectors]
  // A call naming no command reads its one line from what it does name: a bare
  // string input, else its file, path, pattern, query or URL.
  // llmlint: ignore-block[e2e_uses_accessible_selectors] a TOOL row's tool name and command are spans of one button, which is named for the whole line, so neither has a role or name of its own to be found by.
  for (const [tool, line] of [
    ["Skill", "review-checklist"],
    ["Read", "apps/dag-ui/src/panels/part-1.tsx"],
    ["LS", "apps/dag-ui/src/panels"],
    ["Grep", "tidy part"],
    ["WebSearch", "playwright toHaveCount"],
    ["WebFetch", "https://example.invalid/brief"],
  ] as const) {
    const row = rows(verdict).filter({
      has: page.locator(".group-row-tool", {
        hasText: new RegExp(`^${tool}$`),
      }),
    });
    await expect(row, tool).toHaveCount(1);
    await expect(row.locator(".group-row-command"), tool).toHaveText(line);
  }
  // llmlint: ignore-end[e2e_uses_accessible_selectors]
  const failed = rows(verdict).filter({ hasText: "git_status" });
  await expect(failed).toHaveCount(1);
  await expect(failed).toHaveAttribute("data-status", "failed");
  await expect(failed).toContainText("failed");

  // No row is a turn's start or end, and every label is a kind's or a category's.
  await openEvery(list);
  const every = await rows(groups(list)).evaluateAll((all) =>
    all.map((row) => ({
      // llmlint: ignore-block[e2e_uses_accessible_selectors] the served record a row stands for is the property under test, and only its row id carries it; the label is a span of the row's button, which is named for its content, so its word has no name of its own.
      id: row.getAttribute("data-row-id") ?? "",
      label: (row.querySelector(".row-label")?.textContent ?? "").toUpperCase(),
      // llmlint: ignore-end[e2e_uses_accessible_selectors]
    })),
  );
  expect(every.length).toBeGreaterThan(40);
  for (const { id, label } of every) {
    expect(bounds.has(id), id).toBe(false);
    expect(LABEL_WORDS.has(label), label).toBe(true);
    expect(["EVENT", "TURN", "JUDGE"]).not.toContain(label);
  }

  // A retried dispatch is opened by its records, in its own Session groups.
  for (const kind of ["node-dispatched", "retry-requested"]) {
    const record = served.spans
      .flatMap((span) => span.events)
      .find(
        (event) =>
          event.kind === kind && event.dispatch_group?.label === "Dispatch 2",
      );
    expect(record, kind).toBeDefined();
    await expect(
      rows(card(list, 2).getByRole("region", { name: "Session" })).and(
        // llmlint: ignore[e2e_uses_accessible_selectors] which served record a row stands for is the property under test, and only its row id says it: a run repeats a row's words across records.
        page.locator(`[data-row-id="${record?.record_id ?? record?.id}"]`),
      ),
    ).toHaveCount(1);
  }
  // A verification inside a dispatch's time reads outside every card.
  const checks = (scope: Locator) =>
    scope.getByRole("article").filter({ hasText: /^Verification/i });
  await expect(checks(list)).not.toHaveCount(0);
  await expect(checks(cards(list))).toHaveCount(0);
}

/** Colour says what happened, never who: muted kinds, the base label's type, nothing clipped. */
async function colourSaysWhat(page: Page, list: Locator): Promise<void> {
  await openEvery(list);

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
  // llmlint: ignore-block[e2e_uses_accessible_selectors] this journey's criteria are computed colour, type, fill, border and glyph of each row label, header and row, against the base EVENT label's eyebrow, and whether a label is clipped: a label is a span of its row's button, its glyph is aria-hidden, and neither has a role or name of its own.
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
    // llmlint: ignore[tests_mirror_real_usage] the page ships no theme control: it is served dark, and the design system's light palette is the document without its `dark` class, which is the palette this criterion names; every colour is then read from what the browser rendered.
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
  // llmlint: ignore-end[e2e_uses_accessible_selectors]
}

/**
 * The list read three ways from one page load, in an order that keeps each
 * reading's own starting point: the cards and their default folding first, as the
 * list opened, then every ruling's rows, then the colours, each of which opens
 * every group it reads and leaves the others' readings standing.
 */
test("each dispatch is a card of its turns, a ruling's rows its judge's own, and colour says what happened", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const conversations: string[] = [];
  page.on("request", (request) => {
    const path = new URL(request.url()).pathname;
    if (path.includes("/conversations/")) conversations.push(path);
  });
  const list = await openList(page);
  await test.step("each dispatch is a card of its turns, headed by who acted and with what verdict", () =>
    cardsOfTurns(page, list, conversations));
  await test.step("a ruling's rows are its judge's own calls, reasoning and messages, its last the ruling said", () =>
    rulingRows(page, list));
  await test.step("colour says what happened, never who: muted kinds, the base label's type, nothing clipped", () =>
    colourSaysWhat(page, list));
});

test("a group's rows hang from a tree line, eight at a time", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const list = await openList(page);
  const session = card(list, 3).getByRole("region", { name: "Worker turn 2" });
  // Folded, the turn's rows are in the list but draw none of their parts: a
  // long node's unseen rows must not weigh on every reading of its page.
  // llmlint: ignore-block[e2e_uses_accessible_selectors] a folded row is out of the accessibility tree, and the criterion is the elements it draws, which no role or name reaches.
  const folded = await session
    .locator("article.transcript-item")
    .evaluateAll((all) => ({
      rows: all.length,
      parts: all.reduce(
        (sum, row) => sum + row.querySelectorAll("*").length,
        0,
      ),
    }));
  // llmlint: ignore-end[e2e_uses_accessible_selectors]
  expect(folded.rows).toBeGreaterThan(8);
  expect(folded.parts).toBe(0);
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
  // llmlint: ignore-block[e2e_uses_accessible_selectors] the criterion is the tree line's border and where each label sits against it, and neither the rows' container nor a label has a role or name of its own.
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
  // llmlint: ignore-end[e2e_uses_accessible_selectors]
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
    // llmlint: ignore[e2e_uses_accessible_selectors] a folded header's count is a kind's aria-hidden glyph beside a number, so its kind has no role or name to be found by.
    turn.locator(`.turn-group-count[data-kind='${kind}']`);
  await expect(count("tool")).toHaveText("11");
  await expect(count("reasoning")).toHaveText("4");

  // Open, its first eight rows show, and the block past them is counted as the
  // six rows it holds, with the commit and the closing message.
  await head(turn).click();
  await expect(rows(turn)).toHaveCount(8);
  await turn.getByRole("button", { name: "Show 8 more" }).click();
  const blocks = turn.getByRole("region", { name: / repeated \d+ times: / });
  await expect(blocks).toHaveCount(1);
  const block = blocks.first();
  await expect(block).toHaveAttribute("data-cycle-count", "3");
  await expect(block.getByText("×3", { exact: true })).toBeVisible();
  // Closed, it shows one pass, its first: the check and the reasoning after it.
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
  // The last pass's check, read while every pass shows.
  const last = await rowsOf(block, "Tool")
    .last()
    // llmlint: ignore[e2e_uses_accessible_selectors] the address names a record by its served id, which only the row's id carries.
    .getAttribute("data-row-id");
  expect(last).not.toBeNull();
  await block.getByRole("button", { name: "Show one pass" }).click();
  await expect(shown).toHaveCount(2);
  // Closed, the block does not show it.
  await expect(
    // llmlint: ignore[e2e_uses_accessible_selectors] the record is told apart by its served id, which only its row's id carries.
    shown.and(page.locator(`[data-row-id="${last}"]`)),
  ).toHaveCount(0);

  // An address naming the last pass's check opens its turn and its block to it.
  await page.goto(
    `${up().origin}/?run=${facts.run}&node=${facts.node}&event=${encodeURIComponent(last ?? "")}`,
  );
  const opened = page
    .getByRole("region", { name: "Node transcript" })
    .getByRole("region", { name: "Dispatch 3" })
    .getByRole("region", { name: "Worker turn 2" });
  await expect(head(opened)).toHaveAttribute("aria-expanded", "true");
  const reopened = opened
    .getByRole("region", { name: / repeated \d+ times: / })
    .first();
  await expect(
    reopened.getByRole("button", { name: "Show one pass" }),
  ).toHaveAttribute("aria-expanded", "true");
  const member = rows(reopened).and(
    // llmlint: ignore[e2e_uses_accessible_selectors] the addressed record is the one with this served id, which only its row's id carries.
    page.locator(`[data-row-id="${last}"]`),
  );
  await expect(member).toBeVisible();
  await expect(member).toHaveAttribute("aria-current", "true");
  await expect(
    page.getByRole("region", { name: "Timeline item detail" }),
  ).toBeVisible();
});

test("the filter offers the four kinds, shows one alone, and reads the old session type as all four", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const list = await openList(page);
  await list.getByText(/^Event types:/u).click();
  const filter = list.getByRole("group", { name: "Event types" });
  const offered = await filter
    .getByRole("checkbox")
    .evaluateAll((boxes) =>
      boxes.map((box) => box.getAttribute("aria-label") ?? ""),
    );
  for (const kind of ["Tool call", "Message", "Reasoning", "Session"])
    expect(offered).toContain(kind);
  for (const gone of ["Turn", "Judge", "Agent message", "Session lifecycle"])
    expect(offered).not.toContain(gone);

  await filter.getByRole("button", { name: "Clear" }).click();
  await filter.getByRole("checkbox", { name: "Reasoning" }).check();
  await openEvery(list);
  const kinds = await rows(groups(list)).evaluateAll((all) =>
    all.map((row) => row.getAttribute("data-kind")),
  );
  expect(kinds.length).toBeGreaterThan(0);
  expect(new Set(kinds)).toEqual(new Set(["reasoning"]));
  // No row outside the cards either.
  await expect(list.getByRole("article")).toHaveCount(kinds.length);

  // An address written before the split, naming the `session` type.
  await openList(page, "&hide-event=session");
  await list.getByText(/^Event types:/u).click();
  for (const kind of ["Tool call", "Message", "Reasoning", "Session"])
    await expect(
      list.getByRole("checkbox", { name: kind, exact: true }),
    ).not.toBeChecked();
});

/** The drawer's marked item, once the row it opened on has been read. */
async function marked(page: Page): Promise<Locator> {
  const drawer = page.getByRole("region", { name: "Timeline item detail" });
  // llmlint: ignore[e2e_uses_accessible_selectors] `aria-current` on a turn or inside one is the package's only mark of the opened item, and no role or name says which item is marked.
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
    // llmlint: ignore[e2e_uses_accessible_selectors] a turn's served id is what the criterion holds the opened turn to, and only the package's `data-turn-id` carries it; a card's name, its kind and number, repeats across the judge's and the worker's conversations.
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
  const WORDS = {
    tool: "Tool",
    reasoning: "Reasoning",
    message: "Message",
  } as const;
  for (const kind of ["tool", "reasoning", "message"] as const) {
    await rowsOf(ruling, WORDS[kind]).first().getByRole("button").click();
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
  await rowsOf(verdict, "Tool").first().getByRole("button").click();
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
  await rowsOf(worker, "Reasoning").getByRole("button").click();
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
  // llmlint: ignore-block[e2e_uses_accessible_selectors] the criterion is which painted parts a phone's width drops and keeps, a row's time, a header's counts, time and verdict word, a label's glyph and word, and each is a span or aria-hidden glyph of a button with no role or name of its own.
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
  // llmlint: ignore-end[e2e_uses_accessible_selectors]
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

  // Each read the judge's writing asks is held at the network boundary as it
  // arrives, with the server's answer at that moment, so the journey decides
  // when — and in what order — each lands, or refuses it as a server that
  // cannot answer would.
  const reads: { readonly route: Route; readonly answer: APIResponse }[] = [];
  // llmlint: ignore-block[e2e_not_mocked] the criterion is what the list shows while a reread is outstanding, when an older answer lands after a newer one, and when a reread fails, none of which a corpus can hold open on demand: each answer is the real server's, fetched as its request arrives and passed through unchanged, or refused as a server that cannot answer it would.
  await page.route(
    (url) => url.pathname.endsWith(".judge"),
    async (route) => {
      reads.push({ route, answer: await route.fetch() });
    },
  );
  // llmlint: ignore-end[e2e_not_mocked]
  const asked = (n: number) =>
    expect.poll(() => reads.length, { message: `read ${n} was asked` }).toBe(n);

  // The call's result lands on its row; while that reread is out, the rows the
  // last read served stay, and the list says it is still being filled.
  step("judge:1");
  await asked(1);
  await expect(list).toHaveAttribute("aria-busy", "true");
  await expect(rows(ruling)).toHaveCount(2);
  await expect(rows(ruling).nth(1)).toHaveAttribute("data-kind", "tool");
  // It says something, and the newer read lands first: its rows are shown.
  step("judge:1");
  await asked(2);
  await reads[1]?.route.fulfill({ response: reads[1].answer });
  await expect(rows(ruling)).toHaveCount(3);
  await expect(rows(ruling).nth(2)).toHaveAttribute("data-kind", "message");
  await expect(rows(ruling).nth(2)).toContainText("Turn 1's commit is there.");
  await expect(list).toHaveAttribute("aria-busy", "false");
  // The older read, landing after it, is not what the list shows.
  const olderLanded = page.waitForEvent("requestfinished", (request) =>
    request.url().endsWith(".judge"),
  );
  await reads[0]?.route.fulfill({ response: reads[0].answer });
  await olderLanded;
  await page.evaluate(
    () =>
      new Promise((done) =>
        requestAnimationFrame(() => requestAnimationFrame(done)),
      ),
  );
  await expect(rows(ruling)).toHaveCount(3);
  await expect(rows(ruling).nth(2)).toContainText("Turn 1's commit is there.");
  // Its next call begins, and that reread fails: what was served stays.
  step("judge:1");
  await asked(3);
  // llmlint: ignore[e2e_not_mocked] the third reread, held by the route above, is refused as a server that cannot answer it would: the criterion is what the list keeps when a reread fails, which the real server cannot be made to do on demand, and nothing is served in its place.
  await reads[2]?.route.abort("failed");
  await expect(list).toHaveAttribute("aria-busy", "false");
  await expect(rows(ruling)).toHaveCount(3);
  await expect(rows(ruling).nth(2)).toContainText("Turn 1's commit is there.");
  await page.unrouteAll({ behavior: "wait" });
  // No verdict word until it rules.
  await expect(ruling).toHaveAccessibleName("Judge ruling on turn 1");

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
