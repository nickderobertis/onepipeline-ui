import { readFileSync } from "node:fs";
import { join } from "node:path";
import { parseRunTimeline } from "@onepipeline-ui/dag-model";
import { expect, type Locator, type Page, test } from "@playwright/test";
import { z } from "zod";
import { type FixtureServer, startFixtureServer } from "./fixture-server";
import corpus from "./fixtures/message-drawer.json" with { type: "json" };
import { appendRecords } from "./load/journal";

/**
 * The drawer a channel message opens in, read in the browser over the real read
 * API: who sent what about which step, whether anybody has to answer, the message
 * once, its answer, and its record closed behind them.
 *
 * The run is invented and written in the engine's own record shapes
 * (`fixtures/message-drawer.json`, held to them by `tests/contract.rs`).
 */

let server: FixtureServer;

test.beforeAll(async () => {
  server = await startFixtureServer("message-drawer", [
    "--message-drawer-corpus",
  ]);
});

test.afterAll(async () => {
  await server?.stop();
});

/** The channel ids of the corpus's messages, by what each is. */
const LAPSED = 1;
const ANSWERED = 2;
const CHECK_IN = 3;
const FINDING = 4;
const UNKNOWN = 5;
const EDIT_PROPOSAL = 6;
const REVIEW_COMMENT = 7;
const HUMAN_ITEM = 8;
const FAILED_CHECK = 9;
const DECLINED_RULING = 10;
const UNTOLD = 11;
const WORDLESS_ANSWER = 12;
const UNATTRIBUTED = 13;
const OPEN = 14;

const recordedAs = (seq: number) => {
  const record = corpus.records[seq];
  if (record === undefined) throw new Error(`the corpus has no record ${seq}`);
  return {
    id: `${corpus.stream}.${seq}`,
    node: "node" in record ? record.node : undefined,
    payload: record.payload,
  };
};

/** The first record of message `id`, which is the one its row stands for. */
const sent = (id: number) =>
  recordedAs(
    corpus.records.findIndex(
      ({ payload }) => "surface" in payload && payload.surface === id,
    ),
  );

const recordOf = (kind: string) =>
  recordedAs(corpus.records.findIndex((record) => record.kind === kind));

const letterIn = (page: Page): Locator =>
  page
    .getByRole("region", { name: "Timeline item detail" })
    .getByRole("article");

/** Open a record by its address, as a link to it does. */
async function open(
  page: Page,
  { id, node }: { readonly id: string; readonly node?: string },
  origin = server.origin,
): Promise<Locator> {
  const place = node === undefined ? "view=overall" : `view=graph&node=${node}`;
  await page.goto(`${origin}/?run=${corpus.run_id}&${place}&event=${id}`);
  const letter = letterIn(page);
  await expect(letter).toBeVisible();
  return letter;
}

const headline = (letter: Locator) => letter.getByRole("heading", { level: 2 });
const status = (letter: Locator) =>
  letter.getByRole("note", { name: "Status" });
const prose = (letter: Locator) =>
  letter.getByRole("region", { name: "Message" });

/** How often `text` is on screen in the letter, its closed record left out. */
async function timesShown(letter: Locator, text: string): Promise<number> {
  return (await letter.innerText()).split(text).length - 1;
}

for (const { name, id, says, stands, once } of [
  {
    name: "an open blocking question",
    id: OPEN,
    says: "An agent on payment-form has a question",
    stands:
      /^Waiting on the planner for \d+ days\. An answer lets this step go on/u,
    once: [
      "how guests pay",
      "a question",
      "the planner",
      "payment-form",
      "checkout-page",
      "release-notes",
    ],
  },
  {
    name: "an answered question",
    id: ANSWERED,
    says: "The worker on payment-form asked a question",
    stands: /^Answered by the planner at .+, after 5 minutes\.$/u,
    once: ["include the booking fee", "payment-form", "the planner"],
  },
  {
    name: "a check-in",
    id: CHECK_IN,
    says: "The run sent a progress check-in on payment-form",
    stands: /^For information\. Nobody has to answer\. Sent .+\.$/u,
    once: ["its total is right", "payment-form", "check-in"],
  },
  {
    name: "a finding",
    id: FINDING,
    says: "The reviewer reports a finding on payment-form",
    stands: /^For information\. Nobody has to answer\. Sent .+\.$/u,
    once: ["for every seat twice", "payment-form", "reviewer"],
  },
  {
    name: "a message of an unknown kind",
    id: UNKNOWN,
    says: "sentinel sent a message of the kind “seat-watch” on payment-form",
    stands: /^For information\. Nobody has to answer\. Sent .+\.$/u,
    once: ["north-hall", "payment-form", "seat-watch", "sentinel"],
  },
])
  test(`${name} says who sent what about which step, how it stands, and each fact once`, async ({
    page,
  }) => {
    const letter = await open(page, sent(id));
    await expect(headline(letter)).toHaveText(says);
    await expect(status(letter)).toHaveText(stands);
    for (const fact of once)
      expect(await timesShown(letter, fact), fact).toBe(1);
  });

test("the answer stands under the message, drawn from its Markdown, with the time it was given", async ({
  page,
}) => {
  const letter = await open(page, sent(ANSWERED));
  const answer = letter.getByRole("region", { name: "Answer" });
  await expect(answer).toContainText("B, the fee on its own line.");
  await expect(answer).not.toContainText("**");
  const response = await page.request.get(
    `${server.origin}/api/v2/runs/${corpus.run_id}/timeline?scope=node&node=payment-form`,
  );
  const state = parseRunTimeline(await response.json())
    .spans.flatMap(({ events }) => events)
    .find(({ surface_state }) => surface_state?.id === ANSWERED)?.surface_state;
  if (state?.replied_at === undefined) throw new Error("no answer was served");
  await expect(status(letter).getByRole("time")).toHaveAttribute(
    "datetime",
    new Date(state.replied_at).toISOString(),
  );
  const [message, answered] = await Promise.all([
    prose(letter).boundingBox(),
    answer.boundingBox(),
  ]);
  if (message === null || answered === null) throw new Error("not laid out");
  expect(answered.y).toBeGreaterThanOrEqual(message.y + message.height);
  // Choices the message wrote as bare lettered lines are still two items.
  await expect(prose(letter).getByRole("listitem")).toHaveText([
    "A. One total, fee included",
    "B. The fee on its own line above the total",
  ]);
});

test("every other known kind names itself, its sender and whether an answer is awaited", async ({
  page,
}) => {
  const information = /^For information\. Nobody has to answer\./u;
  const wanted =
    /^It asks the planner for an answer\. No step waits on it\. Sent .+\.$/u;
  for (const [record, says, stands] of [
    [
      sent(EDIT_PROPOSAL),
      "The orchestrator proposes an edit on payment-form",
      wanted,
    ],
    [
      sent(REVIEW_COMMENT),
      "The run’s reconciler passes on a review comment on payment-form",
      wanted,
    ],
    [
      sent(HUMAN_ITEM),
      "human-items reports what a person did with a human item on payment-form",
      information,
    ],
    [
      sent(FAILED_CHECK),
      "The run reports a failed check on payment-form",
      information,
    ],
    [
      sent(DECLINED_RULING),
      "An agent on payment-form declined a ruling",
      information,
    ],
    [
      recordOf("dispatch-stopped"),
      "The run stopped the work on payment-form",
      information,
    ],
    [
      recordOf("node-requeued"),
      "The run put the work back in the queue to be tried again on payment-form",
      information,
    ],
  ] as const) {
    const letter = await open(page, record);
    await expect(headline(letter)).toHaveText(says);
    await expect(status(letter)).toHaveText(stands);
  }
  // What a record of retried work says is read as its message.
  await expect(prose(letterIn(page))).toHaveText(
    "every workspace of local/tickets is in use",
  );
});

test("a fact that was not recorded is said to be missing and never filled in", async ({
  page,
}) => {
  const unattributed = await open(page, sent(UNATTRIBUTED));
  await expect(headline(unattributed)).toHaveText(
    "A finding, from a sender that was not recorded",
  );
  await expect(status(unattributed)).toHaveText(
    "For information. Nobody has to answer. When it was sent was not recorded.",
  );
  await expect(status(unattributed).getByRole("time")).toHaveCount(0);

  // It held steps, but nothing in it could tell its answer from another reply.
  const untold = await open(page, sent(UNTOLD));
  await expect(status(untold)).toHaveText(
    /^It asked for an answer\. Whether one came was not recorded\. Sent /u,
  );

  // Its step ended without one, so it no longer waits on anybody.
  const lapsed = await open(page, sent(LAPSED));
  await expect(status(lapsed)).toHaveText(
    /^No longer waiting\. No answer was recorded, and its step has ended \(done\)\./u,
  );

  const wordless = await open(page, sent(WORDLESS_ANSWER));
  await expect(status(wordless)).toHaveText(
    /^Answered by the planner in the user’s words at /u,
  );
  await expect(wordless.getByRole("region", { name: "Answer" })).toContainText(
    "It was ruled complete.",
  );
});

test("a message's Markdown is drawn, its questions and choices each an item", async ({
  page,
}) => {
  const letter = await open(page, sent(OPEN));
  const message = prose(letter);
  await expect(message).toContainText(
    "Where does the guest type the card number?",
  );
  expect(await message.innerText()).not.toMatch(/\*\*|`|^\s*[-#] /mu);
  const items = message.getByRole("listitem");
  await expect(items).toHaveText([
    /^Where does the guest type the card number\?/u,
    /^A\. In our page/u,
    /^B\. On the provider's own page/u,
    /^If a card is refused/u,
  ]);
  // The choices belong to the first question, and the second has none.
  await expect(items.nth(0).getByRole("listitem")).toHaveCount(2);
  await expect(items.nth(3).getByRole("listitem")).toHaveCount(0);

  const finding = prose(await open(page, sent(FINDING)));
  await expect(finding.getByRole("strong")).toHaveText("twice");
  await expect(finding.getByRole("code")).toHaveText([
    "SeatMap.tsx",
    "useSeatHold.ts",
  ]);
  expect(await finding.innerText()).not.toMatch(/\*\*|`/u);
});

test("the record opens from the keyboard and holds every recorded field exactly", async ({
  browserName,
  context,
  page,
}) => {
  expect(browserName).toBe("chromium");
  await context.grantPermissions(["clipboard-read", "clipboard-write"], {
    origin: server.origin,
  });
  const record = sent(OPEN);
  const letter = await open(page, record);
  const fields = letter.getByRole("region", { name: "Recorded fields" });
  await expect(fields).toBeHidden();

  await page.getByRole("button", { name: "Close detail" }).focus();
  await page.keyboard.press("Tab");
  await page.keyboard.press("Enter");
  await expect(fields).toBeVisible();

  const values = await fields.getByRole("definition").allTextContents();
  for (const value of Object.values(record.payload)) {
    expect(values).toContain(String(value));
  }
  expect(values).toContain("planner-surface-queued");
  expect(values).toContain(record.id);

  await letter.getByRole("button", { name: "Copy raw record" }).press("Enter");
  await expect(letter.getByText("Copied", { exact: true })).toBeVisible();
  const copied = z
    .object({ kind: z.string(), at: z.string(), fields: z.json() })
    .parse(
      JSON.parse(await page.evaluate(() => navigator.clipboard.readText())),
    );
  expect(copied.kind).toBe("planner-surface-queued");
  expect(copied.fields).toEqual(record.payload);
  expect(values).toContain(copied.at);

  await letter.getByText("Record", { exact: true }).press("Enter");
  await expect(fields).toBeHidden();
});

test("another message opened from the list starts with its record closed", async ({
  page,
}) => {
  const letter = await open(page, sent(CHECK_IN));
  const fields = letter.getByRole("region", { name: "Recorded fields" });
  await letter.getByText("Record", { exact: true }).click();
  await expect(fields).toBeVisible();
  // The list stays in reach beside the drawer, at its row's near end.
  await page
    .getByRole("region", { name: "Node transcript" })
    .getByRole("article", { name: /The seat map asks the server/u })
    .getByRole("button")
    .click({ position: { x: 20, y: 8 } });
  await expect(headline(letter)).toHaveText(
    "The reviewer reports a finding on payment-form",
  );
  await expect(fields).toBeHidden();
});

test("a refused copy says so", async ({ context, page }) => {
  // The browser refuses the clipboard itself, as one a reader denied it to does.
  const browser = await context.newCDPSession(page);
  await browser.send("Browser.setPermission", {
    origin: server.origin,
    permission: { name: "clipboard-write", allowWithoutSanitization: false },
    setting: "denied",
  });
  const letter = await open(page, sent(FINDING));
  await letter.getByText("Record", { exact: true }).click();
  await letter.getByRole("button", { name: "Copy raw record" }).click();
  await expect(letter).toContainText("This browser did not allow the copy");
  await expect(letter.getByText("Copied", { exact: true })).toHaveCount(0);
});

// After the journeys above, which read this question still open: this one answers it.
test("an open question names the steps it holds and how long it has waited, and turns answered without a reload", async ({
  page,
}) => {
  const journal = join(server.workspace, "runs", corpus.run_id, "events.jsonl");
  const written = readFileSync(journal, "utf8")
    .trimEnd()
    .split("\n")
    .map((line) =>
      z
        .looseObject({
          ts: z.string(),
          seq: z.number(),
          payload: z.looseObject({}),
        })
        .parse(JSON.parse(line)),
    );
  const asked = written.find(({ payload }) => payload.surface === OPEN);
  const last = written.at(-1);
  if (asked === undefined || last === undefined)
    throw new Error("the question was not written");
  await page.clock.setFixedTime(Date.parse(asked.ts) + 14 * 60_000 + 5_000);

  // Opened from its row, as a reader finds it.
  await page.goto(
    `${server.origin}/?run=${corpus.run_id}&node=payment-form&view=graph`,
  );
  await page
    .getByRole("region", { name: "Node transcript" })
    .getByRole("article", { name: /The plan does not say how guests pay/u })
    .getByRole("button")
    .click();
  const letter = letterIn(page);
  await expect(status(letter)).toHaveText(
    "Waiting on the planner for 14 minutes. An answer lets this step go on, then checkout-page, release-notes.",
  );
  // The wait goes on counting while the drawer stays open.
  await page.clock.setFixedTime(Date.parse(asked.ts) + 15 * 60_000);
  await expect(status(letter)).toContainText("for 15 minutes.");
  await page.evaluate(() => {
    document.documentElement.dataset.sameDocument = "true";
  });

  const at = new Date(Date.parse(asked.ts) + 15 * 60_000).toISOString();
  appendRecords(journal, [
    {
      ...last,
      ts: at,
      seq: written.length,
      kind: "planner-replied",
      payload: {
        author: "planner",
        completion: null,
        reason: null,
        correlation: "q-pay",
        message: "**A**, in our page.",
      },
    },
    {
      ...last,
      ts: at,
      seq: written.length + 1,
      kind: "decision-cleared",
      payload: { ...last.payload, released: last.payload.unblocks },
    },
  ]);
  await expect(status(letter)).toHaveText(
    /^Answered by the planner at .+, after 15 minutes\.$/u,
  );
  await expect(letter.getByRole("region", { name: "Answer" })).toContainText(
    "A, in our page.",
  );
  await expect(headline(letter)).toHaveText(
    "An agent on payment-form asked a question",
  );
  expect(
    await page.evaluate(() => document.documentElement.dataset.sameDocument),
  ).toBe("true");
});

test("records with holes, an odd sender or a bare reply are read as what they hold", async ({
  page,
}) => {
  const odd = await startFixtureServer("message-drawer-odd", [
    "--message-drawer-corpus",
  ]);
  try {
    const journal = join(odd.workspace, "runs", corpus.run_id, "events.jsonl");
    const last = z
      .looseObject({ ts: z.string(), labels: z.looseObject({}) })
      .parse(
        JSON.parse(
          readFileSync(journal, "utf8").trimEnd().split("\n").at(-1) ?? "",
        ),
      );
    let seq = corpus.records.length;
    const at = (seconds: number) =>
      new Date(Date.parse(last.ts) + seconds * 1000).toISOString();
    const write = (
      kind: string,
      payload: Record<string, unknown>,
      node?: string,
    ) => {
      const id = `${corpus.stream}.${seq}`;
      appendRecords(journal, [
        {
          ...last,
          ts: at(seq),
          seq,
          kind,
          labels: { ...last.labels, node },
          payload,
        },
      ]);
      seq += 1;
      return { id, node };
    };
    const step = "payment-form";
    const raise = (
      surface: number,
      payload: Record<string, unknown>,
      node = step,
    ) =>
      write(
        "planner-surface-queued",
        {
          surface,
          kind: "finding",
          message: `Message ${surface}.`,
          source: "observer",
          blocking: false,
          ...payload,
        },
        node,
      );
    const reply = (correlation: string, payload: Record<string, unknown>) =>
      write("planner-replied", { author: "planner", correlation, ...payload });

    const cases: {
      readonly record: ReturnType<typeof write>;
      readonly headline?: string;
      readonly status?: RegExp;
      readonly message?: string;
      readonly answer?: string;
    }[] = [
      {
        record: raise(101, { source: step }),
        headline: `${step} reports a finding`,
      },
      {
        record: raise(102, { kind: undefined }),
        headline: `The observer sent a message whose kind was not recorded on ${step}`,
      },
      {
        record: raise(103, { blocking: undefined }),
        status: /^Whether it needs an answer was not recorded\. Sent /u,
      },
      {
        // Read, with nothing saying when it was sent.
        record: write(
          "planner-surfaced",
          {
            surface: 104,
            kind: "planner-question",
            message: "Which font?",
            source: "worker",
            blocking: true,
            correlation: "q-104",
          },
          step,
        ),
        status:
          /^Waiting on the planner\. When it was sent was not recorded\. An answer lets this step go on/u,
      },
      {
        // Its sender does not work the step, so the step is not what goes on.
        record: raise(105, { blocking: true, correlation: "q-105" }),
        status: /Held until it is answered: checkout-page, release-notes\.$/u,
      },
      {
        record: raise(
          106,
          { blocking: true, correlation: "q-106" },
          "release-notes",
        ),
        status: /No step is held for it\.$/u,
      },
      {
        record: write("planner-surface-queued", {
          surface: 114,
          kind: "planner-question",
          message: "Which hall opens first?",
          source: "worker",
          blocking: true,
          correlation: "q-114",
        }),
        headline: "The worker has a question",
        status:
          /What it holds up is not known: the run’s graph does not name its step\.$/u,
      },
      {
        record: raise(107, {
          message: "Seen in:\n\n```\nA. first\nB. second\n```",
        }),
        message: "Seen in: A. first B. second",
      },
      {
        record: raise(108, { message: "A. Only one line opens with a letter" }),
        message: "A. Only one line opens with a letter",
      },
      {
        record: raise(109, { blocking: true, correlation: "q-109" }),
        answer: "Hold it.The provider is down.",
      },
      {
        record: raise(110, { blocking: true, correlation: "q-110" }),
        answer: "The same words.",
      },
      {
        record: raise(111, { blocking: true, correlation: "q-111" }),
        answer: "It was ruled not complete yet.",
      },
      {
        record: raise(112, { blocking: true, correlation: "q-112" }),
        status: /^Answered at .+, after .+\. Who answered was not recorded\.$/u,
        answer: "What it said was not recorded.",
      },
      {
        record: raise(113, { message: undefined }),
        headline: `The observer reports a finding on ${step}`,
      },
    ];
    reply("q-109", { message: "Hold it.", reason: "The provider is down." });
    reply("q-110", { message: "The same words.", reason: "The same words." });
    reply("q-111", { completion: false });
    reply("q-112", { author: undefined });

    for (const { record, ...reads } of cases) {
      const letter = await open(page, record, odd.origin);
      if (reads.headline !== undefined)
        await expect(headline(letter)).toHaveText(reads.headline);
      if (reads.status !== undefined)
        await expect(status(letter)).toHaveText(reads.status);
      if (reads.message !== undefined)
        await expect(prose(letter)).toHaveText(reads.message);
      if (reads.answer !== undefined)
        await expect(letter.getByRole("region", { name: "Answer" })).toHaveText(
          `Answer${reads.answer}`,
        );
    }
    // The last one recorded no words at all.
    await expect(letterIn(page)).toContainText(
      "What it said was not recorded.",
    );
    await expect(prose(letterIn(page))).toHaveCount(0);

    // A browser clock behind the run's never counts a wait backwards.
    const asked = cases[4]?.record;
    if (asked === undefined) throw new Error("no waiting message was written");
    await page.clock.setFixedTime(Date.parse(last.ts));
    await open(page, asked, odd.origin);
    await expect(status(letterIn(page))).toHaveText(
      /^Waiting on the planner for 0 seconds\./u,
    );
  } finally {
    await odd.stop();
  }
});
