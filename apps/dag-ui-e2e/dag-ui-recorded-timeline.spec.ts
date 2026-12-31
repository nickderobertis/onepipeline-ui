import {
  API_V2_PATHS,
  parseRunTimeline,
  subscribedSchema,
} from "@onepipeline-ui/dag-model";
import { expect, type Locator, type Page, test } from "@playwright/test";
import {
  crosshairReading,
  instantOfClock,
  readoutPrecisionMs,
} from "./axis-readings";
import corpus from "./fixtures/timeline-recorded.json" with { type: "json" };
import {
  appPlot,
  loadRunRecords,
  nodeTimelineHeld,
  openRepeatedLoops,
  turnGroups,
  unfoldTurns,
} from "./observatory-locators";
import { SERVED_UI_URL } from "./playwright.config";

const nodeUrl = `/?run=${corpus.run_id}&node=${corpus.node}`;

/**
 * The instant a timeline's plot ends at, read as a reader reads it: the
 * crosshair's time with the pointer at the plot's right edge.
 */
async function plotEnd(
  page: Page,
  timeline: Locator,
  near: number,
): Promise<number> {
  await timeline.scrollIntoViewIfNeeded();
  const plot = timeline.getByLabel(
    "Timeline plot. Scroll to zoom or drag to select a range.",
  );
  const box = await plot.boundingBox();
  if (box === null) throw new Error("a plot drawn nowhere");
  await page.mouse.move(box.x + box.width - 0.5, box.y + box.height / 2);
  const { clock } = await crosshairReading(timeline);
  await page.mouse.move(box.x + box.width / 2, box.y - 40);
  return instantOfClock(page, clock, near);
}

/**
 * How far one pixel of a plot `width` wide spans, over `span` milliseconds, and the
 * step the crosshair rounds its reading to there.
 */
const pixelOf = (span: number, width: number) =>
  Math.ceil(span / width) + 1 + readoutPrecisionMs(span / width);

/**
 * What a detail calls a record's field: its wire key read as words, `exit_code`
 * as "Exit code".
 */
const fieldTerm = (key: string): string => {
  const words = key.replaceAll(/[_-]+/gu, " ").trim();
  return `${words.charAt(0).toUpperCase()}${words.slice(1)}`;
};

/** A value the read API serves no field for: nothing, or an empty text, list or object. */
const blank = (value: unknown): boolean =>
  value === null ||
  value === "" ||
  (Array.isArray(value) && value.length === 0) ||
  (typeof value === "object" &&
    value !== null &&
    !Array.isArray(value) &&
    Object.keys(value).length === 0);

/** The terms a record's detail names its own fields by, in the record's order. */
const fieldTerms = (fields: Readonly<Record<string, unknown>> | undefined) =>
  Object.keys(fields ?? {}).map(fieldTerm);

/**
 * The name a record's row is opened by: a tool call's one line as the server
 * described it, and any other record's kind.
 */
const rowLabel = (event: {
  readonly kind: string;
  readonly description?: string | undefined;
}): string =>
  event.kind === "turn-activity" && event.description
    ? event.description
    : event.kind;

test("recorded worker and drafter retain their records, intervals and kind-specific panels", async ({
  page,
  request,
}) => {
  const response = await request.get(
    `${SERVED_UI_URL}/api/v2/runs/${corpus.run_id}/timeline?scope=node&node=${corpus.node}`,
  );
  expect(response.ok()).toBe(true);
  const served = parseRunTimeline(await response.json());
  await page.goto(nodeUrl);
  const worker = page.getByRole("region", { name: "Dispatch 1", exact: true });
  const drafter = page.getByRole("region", {
    name: "Change request drafter",
    exact: true,
  });
  await expect(worker).toBeVisible();
  await expect(drafter).toBeVisible();
  // Every turn of each card opened, as a reader opens the ones they came for.
  await unfoldTurns(page);
  const transcript = page.getByRole("region", { name: "Node transcript" });
  await expect(
    page.getByRole("region", { name: "Dispatch 2", exact: true }),
  ).toHaveCount(0);
  // The session's own records in its card; a gate the node ran in the
  // session's time is the node's, read between the cards.
  const session = everyCard(page, "Dispatch 1");
  for (const [kind, inside] of [
    ["session-opened", session],
    ["graph-started", session],
    ["member-started", session],
    ["member-heartbeat", session],
    ["turn-activity", session],
    ["gate-run", transcript],
    ["session-closed", session],
  ] as const) {
    const recorded = served.spans
      .flatMap((span) => span.events)
      .find((event) => event.kind === kind);
    const label = recorded === undefined ? kind : rowLabel(recorded);
    await expect(
      inside
        .getByRole("button", { name: `Open ${label}`, exact: true })
        .first(),
    ).toBeAttached();
  }
  for (const name of [
    "Open graph-started",
    "Open member-started",
    // The drafter's turn, opened at its start from its header.
    "Open Worker turn 1",
  ]) {
    await expect(
      drafter.getByRole("button", { name, exact: true }).first(),
    ).toBeAttached();
  }
  // Each turn of a card reads in recorded order.
  for (const group of [
    ...(await turnGroups(session).all()),
    ...(await turnGroups(drafter).all()),
  ]) {
    if ((await group.getByRole("article").count()) === 0) continue;
    const stamps = await group
      .getByRole("article")
      .filter({
        has: page.getByRole("button", {
          name: /^Open (?:node-|session-|graph-|member-|turn-|gate-)/,
        }),
      })
      .getByRole("time")
      .evaluateAll((times) =>
        times.map((time) => Date.parse(time.getAttribute("datetime") ?? "")),
      );
    if (stamps.length === 0) continue;
    expect(stamps).toEqual([...stamps].sort((a, b) => a - b));
  }
  for (const [kind, inside] of [
    ["gate-run", transcript],
    ["session-closed", session],
    ["node-dispatched", session],
  ] as const) {
    const record = served.spans
      .flatMap((span) => span.events)
      .find((event) => event.kind === kind);
    // Every field the recorded payload holds, under its own key, but the
    // session's token, which is a capability over the session.
    const written = corpus.records.find((entry) => entry.kind === kind);
    expect(Object.keys(record?.fields ?? {})).toEqual(
      Object.entries(written?.payload ?? {})
        .filter(([key, value]) => key !== "token" && !blank(value))
        .map(([key]) => key),
    );
    expect(record?.fields).toBeDefined();
    await inside
      .getByRole("button", { name: `Open ${kind}`, exact: true })
      .first()
      .click();
    const panel = page.getByRole("region", { name: "Timeline item detail" });
    await expect(panel).not.toContainText(/still running/i);
    const labels = await panel
      .getByRole("region", { name: "Recorded fields" })
      .getByRole("term")
      .allTextContents();
    for (const term of fieldTerms(record?.fields))
      expect(labels).toContain(term);
    await page
      .getByRole("button", { name: "Close detail", exact: true })
      .click();
  }
  await expect(
    page.getByRole("tab", { name: "Agents", exact: true }),
  ).toHaveCount(0);
  const timeline = page.getByRole("region", {
    name: "Node timeline",
    exact: true,
  });
  for (const role of ["worker", "pr-author"]) {
    const span = served.spans.find((span) => span.agent_role === role);
    expect(span?.ended_at).not.toBeNull();
    const row = page
      .getByRole("button", { name: new RegExp(`^Open ${role} \\(`) })
      .first();
    await expect(row.getByRole("time")).toHaveAttribute(
      "datetime",
      span?.started_at ?? "",
    );
  }
  for (const expanded of [false, true]) {
    if (expanded)
      await timeline.getByRole("button", { name: "Expand timeline" }).click();
    for (const role of ["worker", "pr-author"]) {
      const span = served.spans.find((span) => span.agent_role === role);
      if (span === undefined || span.ended_at === null)
        throw new Error("closed session");
      await timeline
        .getByRole("button", { name: new RegExp(`^${role} \\(`) })
        .focus();
      const tooltip = page.getByRole("tooltip");
      await expect(tooltip).toContainText(
        `Start: ${new Date(span.started_at).toISOString()}`,
      );
      await expect(tooltip).toContainText(
        `End: ${new Date(span.ended_at).toISOString()}`,
      );
    }
  }
});

test("Overall ends at settlement and keeps the late completion as a marker", async ({
  page,
  request,
}) => {
  const response = await request.get(
    `${SERVED_UI_URL}/api/v2/runs/${corpus.run_id}/timeline?scope=run`,
  );
  const served = parseRunTimeline(await response.json());
  const settlement = corpus.records.find(
    (record) => record.kind === "node-settled",
  );
  expect(served.spans.find((span) => span.kind === "run")?.ended_at).toBe(
    settlement?.ts,
  );
  await page.goto(`/?run=${corpus.run_id}&view=overall`);
  const executionEnd = settlement?.ts;
  if (executionEnd === undefined) throw new Error("settlement");
  // The plot ends at the settlement: the crosshair at its right edge reads it.
  const overall = page.getByRole("region", {
    name: "Graph timeline",
    exact: true,
  });
  const ended = await plotEnd(page, overall, Date.parse(executionEnd));
  const started = Date.parse(
    served.spans.find((span) => span.kind === "run")?.started_at ?? "",
  );
  const width = (await overall.boundingBox())?.width ?? 1;
  expect(Math.abs(ended - Date.parse(executionEnd))).toBeLessThanOrEqual(
    pixelOf(Date.parse(executionEnd) - started, width),
  );
  // The fixed journal has pre-worker, post-drafter and post-publication
  // silence. Assert each interval, including the settlement closing the last.
  const recordedAt = (kind: string, persona?: string) => {
    const record = corpus.records.find(
      (record) =>
        record.kind === kind &&
        (persona === undefined ||
          ("persona" in record.labels && record.labels.persona === persona)),
    );
    if (record === undefined) throw new Error(`recorded ${kind}`);
    return new Date(record.ts).toISOString();
  };
  const expectedIdle = [
    [recordedAt("run-started"), recordedAt("graph-started", "engineer")],
    [recordedAt("graph-settled", "pr-author"), recordedAt("gate-run")],
    [recordedAt("session-closed"), recordedAt("node-settled")],
  ];
  const graph = page.getByRole("region", {
    name: "Graph timeline",
    exact: true,
  });
  const idle = graph.getByRole("button", { name: /^Idle · / });
  await expect(idle).toHaveCount(expectedIdle.length);
  for (const [index, interval] of (await idle.all()).entries()) {
    await interval.focus();
    await expect(page.getByRole("tooltip")).toContainText(
      `Start: ${expectedIdle[index]?.[0]}`,
    );
    await expect(page.getByRole("tooltip")).toContainText(
      `End: ${expectedIdle[index]?.[1]}`,
    );
  }
  await loadRunRecords(page);
  // Recorded after execution ended, and read as a row of the run's own events.
  const late = page.getByRole("region", { name: "Run events" });
  await expect(late).toBeVisible();
  await late.getByRole("button", { name: /completion-requested/ }).click();
  await expect(
    page.getByRole("region", { name: "Timeline item detail" }),
  ).toContainText("Recorded late closure");
  await expect(
    page.getByRole("tab", { name: "Agents", exact: true }),
  ).toHaveCount(0);
});

for (const terminal of corpus.terminations) {
  test(`Overall closes open work at ${terminal.kind}, before every late command`, async ({
    page,
    request,
  }) => {
    const run = `${corpus.run_id}-${terminal.kind}`;
    const response = await request.get(
      `${SERVED_UI_URL}/api/v2/runs/${run}/timeline?scope=run`,
    );
    const served = parseRunTimeline(await response.json());
    const end = corpus.records.find(
      (record) => record.kind === "node-settled",
    )?.ts;
    expect(served.spans.find((span) => span.kind === "run")?.ended_at).toBe(
      end,
    );
    expect(served.spans.every((span) => span.ended_at !== null)).toBe(true);
    await page.goto(`/?run=${run}&view=overall`);
    await loadRunRecords(page);
    const late = page.getByRole("region", { name: "Run events" });
    for (const kind of [
      "completion-requested",
      "planner-replied",
      "edit-committed",
    ]) {
      await expect(
        late.getByRole("button", { name: new RegExp(kind) }),
      ).toBeVisible();
    }
    const graph = page.getByRole("region", {
      name: "Graph timeline",
      exact: true,
    });
    if (end === undefined) throw new Error("execution end");
    // The plot ends at the terminal record: the crosshair at its right edge
    // reads it.
    const ended = await plotEnd(page, graph, Date.parse(end));
    const started = Date.parse(
      served.spans.find((span) => span.kind === "run")?.started_at ?? "",
    );
    const width = (await graph.boundingBox())?.width ?? 1;
    expect(Math.abs(ended - Date.parse(end))).toBeLessThanOrEqual(
      pixelOf(Date.parse(end) - started, width),
    );
    await late.getByRole("button", { name: /completion-requested/ }).click();
    await expect(
      page.getByRole("region", { name: "Timeline item detail" }),
    ).not.toContainText(/still running/i);
    await page.keyboard.press("Escape");
    await late.getByRole("button", { name: /planner-replied/ }).click();
    const replyPanel = page.getByRole("region", {
      name: "Timeline item detail",
    });
    // Read as a letter, with every field of the reply in the record beneath it,
    // nested when the record nests it.
    await replyPanel.getByText("Record", { exact: true }).click();
    await expect(
      replyPanel.getByRole("region", { name: "Recorded fields" }),
    ).toBeVisible();
    expect(await replyPanel.getByRole("term").allTextContents()).toEqual(
      expect.arrayContaining(["Author", "Completion", "Reason"]),
    );
    await expect(replyPanel).toContainText("Recorded late closure");
    await expect(replyPanel).not.toContainText(/still running/i);
    await page.keyboard.press("Escape");
    await graph.getByRole("button", { name: "Expand timeline" }).click();
    const runLevel = page.getByRole("region", {
      name: "Run-level timeline",
      exact: true,
    });
    await runLevel
      .getByRole("button", {
        name: new RegExp(`^Run-level · ${terminal.kind}, marker$`),
      })
      .click();
    const terminalFields: Readonly<Record<string, readonly string[]>> = {
      "run-stopped": ["Owner", "Forced"],
      "host-shutdown": ["Scope", "Owner", "Teardown"],
      "driver-exited": ["Settlement"],
    };
    const terminalPanel = page.getByRole("region", {
      name: "Timeline item detail",
    });
    // Its own fields among every field it holds; a stop reads as a letter, with
    // them in the record beneath it.
    if (terminal.kind === "run-stopped")
      await terminalPanel.getByText("Record", { exact: true }).click();
    await expect(
      terminalPanel.getByRole("region", { name: "Recorded fields" }),
    ).toBeVisible();
    expect(await terminalPanel.getByRole("term").allTextContents()).toEqual(
      expect.arrayContaining([...(terminalFields[terminal.kind] ?? [])]),
    );
    expect(
      await terminalPanel.getByRole("definition").allTextContents(),
    ).not.toContain("");
    await expect(terminalPanel).not.toContainText(/still running/i);
  });
}

test("a node's unloaded history is hatched over exactly the rows its window left out while its read is in flight, and goes once it lands", async ({
  page,
  request,
}) => {
  const replay = await import("./fixtures/timeline-retries.json", {
    with: { type: "json" },
  });
  const fixture = replay.default;
  const served = parseRunTimeline(
    await (
      await request.get(
        `${SERVED_UI_URL}/api/v2/runs/${fixture.run_id}/timeline?scope=node&node=${fixture.node}`,
      )
    ).json(),
  );
  const answered = page.waitForResponse((response) => {
    if (new URL(response.url()).pathname !== API_V2_PATHS.subscriptions)
      return false;
    return response.request().postDataJSON()?.view?.scope === "node";
  });
  // The node's read is held in flight, as a slow host holds it, until the hatch has
  // been read; it then reaches the real server unchanged.
  let release = () => {};
  const released = new Promise<void>((resolve) => {
    release = resolve;
  });
  await page.route("**/timeline/node-stream?*", async (route) => {
    await released;
    await route.continue();
  });
  await page.goto(`/?run=${fixture.run_id}&node=${fixture.node}`);
  const subscribed = subscribedSchema.parse(await (await answered).json());
  if (
    subscribed.initial.type !== "snapshot" ||
    subscribed.initial.snapshot.visible.type !== "timeline"
  )
    throw new Error("the node was not answered with a timeline snapshot");
  const window = parseRunTimeline(subscribed.initial.snapshot.visible.timeline);
  const held = new Set(
    window.spans.flatMap((span) => span.events.map((event) => event.id)),
  );
  // What the window left out, as the complete document lists it.
  const missing = served.spans
    .flatMap((span) => span.events)
    .filter((event) => !held.has(event.id))
    .map((event) => Date.parse(event.at));
  expect(missing.length).toBeGreaterThan(0);
  // The app's own plot, once it has replaced the first screen's.
  const plot = appPlot(page.getByRole("region", { name: "Node timeline" }));
  await expect(plot).toBeVisible();
  // llmlint: ignore-block[e2e_uses_accessible_selectors] a hatch is a drawn overlay with no role of its own; its words are read by text below, and its bounds are the data attributes the plot draws it from.
  const hatches = page.locator(".history-hatch");
  await expect(hatches.first()).toBeVisible();
  const bounds = await hatches.evaluateAll((elements) =>
    elements.map((element): [number, number] => [
      Number(element.getAttribute("data-from")),
      Number(element.getAttribute("data-to")),
    ]),
  );
  // llmlint: ignore-end[e2e_uses_accessible_selectors]
  for (const hatch of await hatches.all())
    await expect(hatch).toContainText("Still loading");
  // Every left-out row falls inside a hatch, so nothing unloaded reads as empty.
  for (const at of missing)
    expect(
      bounds.some(([from, to]) => at >= from && at <= to),
      `a row at ${new Date(at).toISOString()} outside every hatch ${JSON.stringify(bounds)}`,
    ).toBe(true);
  // Each hatch ends where the window's own rows begin, so nothing held is covered.
  const heldStarts = new Set(
    window.spans.flatMap((span) =>
      span.events.length === 0 ? [] : [Date.parse(span.events[0]?.at ?? "")],
    ),
  );
  for (const [, to] of bounds) expect(heldStarts.has(to)).toBe(true);
  // And it is drawn on the plot, inside its width.
  const area = await plot.boundingBox();
  if (area === null) throw new Error("no plot");
  for (const hatch of await hatches.all()) {
    const box = await hatch.boundingBox();
    if (box === null) throw new Error("a hatch with no box");
    expect(box.width).toBeGreaterThan(0);
    expect(box.x).toBeGreaterThanOrEqual(area.x - 1);
    expect(box.x + box.width).toBeLessThanOrEqual(area.x + area.width + 1);
  }
  // Once the read lands nothing is left unloaded, and nothing is hatched.
  release();
  await nodeTimelineHeld(page);
  await expect(hatches).toHaveCount(0);
  await expect(
    page.getByRole("region", { name: "Node timeline" }),
  ).not.toContainText("Still loading");
});

/** Every read of a run's rows the page asks for, as it asks. */
function historyAsks(page: Page): URL[] {
  const asked: URL[] = [];
  page.on("request", (request) => {
    const url = new URL(request.url());
    if (
      url.pathname.endsWith("/timeline/events") ||
      url.pathname.endsWith("/timeline/node-stream")
    )
      asked.push(url);
  });
  return asked;
}

test("a node's rows are read once as it opens, and neither zooming its plot nor scrolling its list asks again", async ({
  page,
}) => {
  const asked = historyAsks(page);
  const replay = await import("./fixtures/timeline-retries.json", {
    with: { type: "json" },
  });
  const fixture = replay.default;
  await page.goto(`/?run=${fixture.run_id}&node=${fixture.node}`);
  const plot = appPlot(page.getByRole("region", { name: "Node timeline" }));
  await expect(plot).toBeVisible();
  await nodeTimelineHeld(page);
  // One read, of the node's own stream, naming the node and nothing else.
  expect(asked).toHaveLength(1);
  const [read] = asked;
  expect(read?.pathname.endsWith("/timeline/node-stream")).toBe(true);
  expect(Object.fromEntries(read?.searchParams ?? [])).toStrictEqual({
    scope: "node",
    node: fixture.node,
  });
  // Zoomed as a person zooms, over a span the plot draws.
  // llmlint: ignore[e2e_uses_accessible_selectors] the plot's spans are positioned SVG geometry that no role or name carries; the journey only finds where one is drawn and then zooms there with the pointer, as a person does.
  const shape = plot.locator('[data-timeline-shape="span"]').first();
  const bounds = await shape.boundingBox();
  if (bounds === null) throw new Error("the node's plot has no span drawn");
  await page.mouse.move(
    bounds.x + bounds.width / 2,
    bounds.y + bounds.height / 2,
  );
  await page.keyboard.down("Control");
  await page.mouse.wheel(0, -240);
  await page.keyboard.up("Control");
  // And the list scrolled down and back up to its top, with the wheel and Home.
  const transcript = page.getByRole("region", { name: "Node transcript" });
  await transcript.hover();
  await page.mouse.wheel(0, 600);
  await page.mouse.wheel(0, -2000);
  await transcript.focus();
  await page.keyboard.press("Home");
  await page.waitForTimeout(1_000);
  expect(asked).toHaveLength(1);
});

/** The card `name` titles and each that continues it after a record made outside it. */
const everyCard = (page: Page, name: string) =>
  page.getByRole("region", {
    name: new RegExp(`^${name}(, continued)?$`, "u"),
  });

test("retries, equal timestamps and repeated relays keep every record under its served identity", async ({
  page,
  request,
}) => {
  const replay = await import("./fixtures/timeline-retries.json", {
    with: { type: "json" },
  });
  const fixture = replay.default;
  const response = await request.get(
    `${SERVED_UI_URL}/api/v2/runs/${fixture.run_id}/timeline?scope=node&node=${fixture.node}`,
  );
  const served = parseRunTimeline(await response.json());
  const own = served.spans.find((span) => span.kind === "node");
  if (own === undefined) throw new Error("node timeline");
  await page.goto(`/?run=${fixture.run_id}&node=${fixture.node}`);
  const groups = [
    "Dispatch 1",
    "Change request drafter",
    "Dispatch 2",
    "Review reply drafter",
  ];
  for (const name of groups)
    await expect(
      page.getByRole("region", { name, exact: true }),
    ).toBeAttached();
  await expect(
    page.getByRole("region", { name: "Dispatch 3", exact: true }),
  ).toHaveCount(0);
  // A node's first answer holds each span's latest rows, so the ones before them
  // are read through the page's own control before every record is counted.
  await nodeTimelineHeld(page);
  await openRepeatedLoops(page);
  await unfoldTurns(page);
  // A turn's own loops are blocks too, shown once their turn is open.
  await openRepeatedLoops(page);
  // Oldest first, by the card each dispatch opens; one that another record
  // interrupted is titled again where it goes on.
  const headings = await page
    .getByRole("heading", { level: 3 })
    .filter({
      hasText: /^(Dispatch \d+|Change request drafter|Review reply drafter)$/,
    })
    .allTextContents();
  expect([...new Set(headings)]).toEqual(groups);
  const turns = (
    await Promise.all(
      groups.map((name) => turnGroups(everyCard(page, name)).all()),
    )
  ).flat();
  let stamped = 0;
  // Each turn of a card reads in recorded order.
  for (const group of turns) {
    const stamps = await group
      .getByRole("article")
      .filter({
        has: page.getByRole("button", {
          name: /^Open (?:node-|session-|graph-|member-|turn-|gate-)/,
        }),
      })
      .getByRole("time")
      .evaluateAll((times) =>
        times.map((time) => Date.parse(time.getAttribute("datetime") ?? "")),
      );
    stamped += stamps.length;
    expect(stamps).toEqual([...stamps].sort((a, b) => a - b));
  }
  expect(stamped).toBeGreaterThan(0);
  const identity = fixture.records.find(
    (record) => record.kind === "session-opened",
  );
  if (identity === undefined) throw new Error("recorded session opening");
  expect(
    own.events.filter(
      (event) => event.stream === identity.stream && event.seq === identity.seq,
    ),
  ).toHaveLength(1);
  for (const [index, name] of ["Dispatch 1", "Dispatch 2"].entries()) {
    const group = everyCard(page, name);
    for (const kind of [
      "session-opened",
      "graph-started",
      "member-started",
      "member-heartbeat",
      "turn-activity",
      "session-closed",
    ]) {
      const labels = own.events
        .filter(
          (event) =>
            event.kind === kind &&
            // A tool's result is read on its call's row, never a row of its own.
            event.fields?.kind !== "tool_result" &&
            event.persona === "engineer" &&
            (index === 1
              ? event.stream?.endsWith("-retry")
              : !event.stream?.endsWith("-retry")),
        )
        .map(rowLabel);
      for (const label of new Set(labels.length === 0 ? [kind] : labels))
        await expect(
          group.getByRole("button", { name: `Open ${label}`, exact: true }),
        ).toHaveCount(labels.filter((each) => each === label).length);
    }
  }
  // A gate the node ran is the node's, read between the cards, once each.
  const gates = own.events.filter((event) => event.kind === "gate-run");
  expect(gates.length).toBeGreaterThan(0);
  const transcript = page.getByRole("region", { name: "Node transcript" });
  const outsideCards =
    (await transcript.getByRole("article").count()) -
    (await transcript
      .getByRole("region", { name: /^Dispatch \d+(, continued)?$/u })
      .getByRole("article")
      .count());
  expect(outsideCards).toBeGreaterThanOrEqual(gates.length);
  for (const name of ["Change request drafter", "Review reply drafter"]) {
    await expect(
      page
        .getByRole("region", { name, exact: true })
        .getByRole("button", { name: "Open session-opened", exact: true }),
    ).toHaveCount(1);
  }
  const tied = own.events.filter(
    (event) =>
      event.kind === "turn-activity" && event.stream?.endsWith("-retry"),
  );
  expect(tied[0]?.at).toBe(tied[1]?.at);
  expect(tied[0]?.journal_order).toBeLessThan(tied[1]?.journal_order ?? 0);
  const activityButtons = everyCard(page, "Dispatch 2").getByRole("button", {
    name: `Open ${tied[0] === undefined ? "turn-activity" : rowLabel(tied[0])}`,
    exact: true,
  });
  for (const index of [0, 1]) {
    await activityButtons.nth(index).click();
    await expect
      .poll(() => new URL(page.url()).searchParams.get("event"))
      .toBe(tied[index]?.record_id);
    await page.keyboard.press("Escape");
  }
  const failure = own.events.find((event) => event.kind === "member-died");
  expect(failure?.fields).toBeDefined();
  await page
    .getByRole("button", { name: "Open member-died", exact: true })
    .click();
  const died = await page
    .getByRole("region", { name: "Timeline item detail" })
    .getByRole("term")
    .allTextContents();
  expect(died[0]).toBe("Recorded at");
  for (const term of fieldTerms(failure?.fields)) expect(died).toContain(term);
  await page.keyboard.press("Escape");
  const outside = own.events.find((event) => event.kind === "node-ready");
  expect(outside).toBeDefined();
  await expect(
    page.getByRole("button", { name: "Open node-ready", exact: true }),
  ).toHaveCount(1);
  for (const name of groups)
    await expect(
      page
        .getByRole("region", { name, exact: true })
        .getByRole("button", { name: "Open node-ready", exact: true }),
    ).toHaveCount(0);
});

test("every served record fact appears in its panel without empty rows or the session's token", async ({
  page,
  request,
}) => {
  const response = await request.get(
    `${SERVED_UI_URL}/api/v2/runs/${corpus.run_id}/timeline?scope=node&node=${corpus.node}`,
  );
  const timeline = parseRunTimeline(await response.json());
  const events =
    timeline.spans.find((span) => span.kind === "node")?.events ?? [];
  const seen = new Set<string>();
  for (const event of events) {
    if (
      seen.has(event.kind) ||
      (event.fields === undefined && event.kind !== "member-heartbeat")
    )
      continue;
    seen.add(event.kind);
    await page.goto(
      `${nodeUrl}&event=${encodeURIComponent(event.record_id ?? event.id)}`,
    );
    const panel = page.getByRole("region", { name: "Timeline item detail" });
    // A conversation item is read in its conversation alone, never beside its
    // fields.
    if (event.reference?.kind === "conversation") {
      await expect(
        panel.getByRole("article", { name: /^Turn / }).first(),
      ).toBeVisible();
      await expect(
        panel.getByRole("region", { name: "Recorded fields" }),
      ).toHaveCount(0);
      await expect(panel).not.toContainText("Recorded at");
      continue;
    }
    await expect(panel).toContainText("Recorded at");
    for (const term of fieldTerms(event.fields))
      await expect(
        panel.getByRole("term").filter({ hasText: term }).first(),
      ).toBeVisible();
    await expect(panel).not.toContainText(/still running/i);
    expect(await panel.getByRole("definition").allTextContents()).not.toContain(
      "",
    );
    await expect(
      panel.getByRole("term").filter({ hasText: /^Token$/u }),
    ).toHaveCount(0);
  }
  expect(seen.size).toBeGreaterThanOrEqual(13);
});

test("Overall excludes work that starts after execution and clips work crossing its end", async ({
  page,
  request,
}) => {
  const run = `${corpus.run_id}-clipping`;
  const response = await request.get(
    `${SERVED_UI_URL}/api/v2/runs/${run}/timeline?scope=run`,
  );
  const served = parseRunTimeline(await response.json());
  const ended = served.spans.find((span) => span.kind === "run")?.ended_at;
  if (ended === undefined || ended === null) throw new Error("execution ended");
  const end = Date.parse(ended);
  const late = served.spans.filter((span) => Date.parse(span.started_at) > end);
  expect(late.length).toBeGreaterThan(0);
  const crossing = served.spans.find(
    (span) =>
      span.kind === "publication" &&
      Date.parse(span.started_at) < end &&
      span.ended_at !== null &&
      Date.parse(span.ended_at) > end,
  );
  expect(crossing).toBeDefined();
  await page.goto(`/?run=${run}&view=overall`);
  await page
    .getByRole("region", { name: "Graph timeline", exact: true })
    .getByRole("button", { name: "Expand timeline" })
    .click();
  const node = page.getByRole("region", {
    name: `${corpus.node} timeline`,
    exact: true,
  });
  await node.getByRole("button", { name: "Expand timeline" }).click();
  // Late gate records remain markers. Only verifications that began during
  // execution can contribute a bar to this row.
  expect(late.every((span) => span.kind === "verification")).toBe(true);
  await expect(
    node.getByRole("button", { name: /Verification, span/ }),
  ).toHaveCount(
    served.spans.filter(
      (span) =>
        span.kind === "verification" && Date.parse(span.started_at) <= end,
    ).length,
  );
  const publication = node.getByRole("button", { name: /Publication, span/ });
  await publication.focus();
  await expect(page.getByRole("tooltip")).toContainText(
    `End: ${new Date(end).toISOString()}`,
  );
});

test("late edit panels show populated edit facts without adding work", async ({
  page,
  request,
}) => {
  const run = `${corpus.run_id}-run-stopped`;
  const response = await request.get(
    `${SERVED_UI_URL}/api/v2/runs/${run}/timeline?scope=run`,
  );
  const timeline = parseRunTimeline(await response.json());
  const event = timeline.spans
    .flatMap((span) => span.events)
    .find((event) => event.kind === "edit-committed");
  // Every field the record holds, under its own key: nothing a list of kept
  // fields would have dropped.
  const late = corpus.late_records.find(
    (record) => record.kind === "edit-committed",
  );
  expect(event?.fields).toEqual(late?.payload);
  await page.goto(`/?run=${run}&view=overall`);
  await loadRunRecords(page);
  await page
    .getByRole("region", { name: "Run events" })
    .getByRole("button", { name: /edit-committed/ })
    .click();
  const panel = page.getByRole("region", { name: "Timeline item detail" });
  const recorded = panel.getByRole("region", { name: "Recorded fields" });
  // The operations it compiled to, each named by its kind, and then the record
  // nested as it was written: an object's fields and a list's entries as label
  // and value pairs, never the JSON that encodes them.
  await expect(
    recorded.getByRole("heading", { name: "Operations" }),
  ).toBeVisible();
  for (const term of [
    "Author",
    "Command",
    "Op",
    "Id",
    "Text",
    "Operations",
    "Kind",
    "Node",
    "Operation kinds",
  ])
    await expect(
      recorded
        .getByRole("term")
        .filter({ hasText: new RegExp(`^${term}$`, "u") })
        .first(),
    ).toBeVisible();
  const text = await recorded.innerText();
  for (const said of [
    "planner",
    "amend",
    corpus.node,
    "Recorded post-execution amendment",
    "task-amended",
  ])
    expect(text).toContain(said);
  expect(text).not.toMatch(/[{[]\s*"/u);
  await expect(panel).not.toContainText(/still running/i);
});

test("harness-only intervals and points open transcripts without consuming work or idle", async ({
  page,
}) => {
  const graph = page.getByRole("region", {
    name: "Graph timeline",
    exact: true,
  });
  const idleLabels = () =>
    graph
      .getByRole("button", { name: /^Idle · / })
      .evaluateAll((buttons) =>
        buttons.map((button) => button.getAttribute("aria-label")),
      );
  await page.goto(`/?run=${corpus.run_id}&view=overall`);
  await expect(
    graph.getByRole("button", { name: /^Idle · / }).first(),
  ).toBeVisible();
  const baseline = await idleLabels();
  const run = `${corpus.run_id}-harnesses`;
  await page.goto(`/?run=${run}&view=overall`);
  await expect(
    graph.getByRole("button", { name: /^Idle · / }).first(),
  ).toBeVisible();
  expect(await idleLabels()).toEqual(baseline);
  await graph.getByRole("button", { name: "Expand timeline" }).click();
  const runLevel = page.getByRole("region", {
    name: "Run-level timeline",
    exact: true,
  });
  const runRow = page.getByRole("listitem").filter({ has: runLevel });
  await expect(runRow.getByText(/^0ms recorded · .+ idle$/)).toBeVisible();
  await runLevel.getByRole("button", { name: "Expand timeline" }).click();
  const observer = runLevel.getByRole("button", {
    name: /^Run-level · observer/,
  });
  await observer.focus();
  const first = corpus.records.at(0);
  if (first === undefined) throw new Error("recorded run start");
  const started = Date.parse(first.ts) + 1000;
  await expect(page.getByRole("tooltip")).toContainText(
    `Start: ${new Date(started).toISOString()}`,
  );
  await expect(page.getByRole("tooltip")).toContainText(
    `End: ${new Date(started + 42_000).toISOString()}`,
  );
  await observer.click();
  await expect(
    page.getByRole("region", { name: "Timeline item detail" }),
  ).toContainText("timeline-observer transcript");
  await page.goto(`/?run=${run}&node=${corpus.node}`);
  // The harness session is a row of its dispatch's Session turn.
  await unfoldTurns(page);
  await page
    .getByRole("button", {
      name: "Open node (timeline-worker · no recorded end)",
      exact: true,
    })
    .click();
  // The span opens as its conversation alone; its missing end is what the row it
  // was opened from says, and nothing in the panel calls it running.
  const panel = page.getByRole("region", { name: "Timeline item detail" });
  await expect(panel).toContainText("timeline-worker transcript");
  await expect(panel).not.toContainText(/still running/i);
});

for (const scope of ["node", "run"] as const) {
  test(`restores a legacy ${scope} event bookmark when producer identity is present`, async ({
    page,
    request,
  }) => {
    const query =
      scope === "node" ? `scope=node&node=${corpus.node}` : "scope=run";
    const response = await request.get(
      `${SERVED_UI_URL}/api/v2/runs/${corpus.run_id}/timeline?${query}`,
    );
    expect(response.ok()).toBe(true);
    const timeline = parseRunTimeline(await response.json());
    const kind = scope === "node" ? "turn-activity" : "completion-requested";
    const event = timeline.spans
      .filter((span) => scope === "node" || span.node_id === undefined)
      .flatMap((span) => span.events)
      .find((event) => event.kind === kind && event.record_id !== event.id);
    if (event?.record_id === undefined)
      throw new Error("producer-addressed event");
    const bookmark = new URLSearchParams({
      run: corpus.run_id,
      event: event.id,
    });
    if (scope === "node") bookmark.set("node", corpus.node);
    else bookmark.set("view", "overall");
    await page.goto(`/?${bookmark}`);
    const detail = page.getByRole("region", { name: "Timeline item detail" });
    if (event.tool === undefined) {
      await expect(
        detail.getByRole("heading", { name: rowLabel(event), exact: true }),
      ).toBeVisible();
      await expect(detail.getByRole("time").first()).toHaveAttribute(
        "datetime",
        event.at,
      );
    } else {
      // A turn's activity opens its conversation at that entry, marked.
      // llmlint: ignore-block[e2e_uses_accessible_selectors] `aria-current` on `data-event-index` inside the turn's `data-turn-id` is the package's only mark of the opened entry; no role or name tells one entry of a turn from another.
      const marked = detail.locator(
        `[data-turn-id="${event.tool.turn}"] [data-event-index="${event.tool.index}"][aria-current="true"]`,
      );
      // llmlint: ignore-end[e2e_uses_accessible_selectors]
      await expect(marked).toBeVisible();
    }
    await page.keyboard.press("Escape");
    await expect(detail).toHaveCount(0);
    expect(new URL(page.url()).searchParams.has("event")).toBe(false);
  });
}

test("keeps the reading cursor when an open event's timeline is expanded", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.goto(nodeUrl);
  const worker = page.getByRole("region", { name: "Dispatch 1", exact: true });
  const timeline = page.getByRole("region", {
    name: "Node timeline",
    exact: true,
  });
  const cursor = timeline.getByLabel("Timeline cursor", { exact: true });
  await expect(cursor).toBeVisible();
  // The node's read lands rows above the reading, which move it: this journey is
  // about the cursor over a transcript already held, so it waits for that first.
  await nodeTimelineHeld(page);
  const initialReading = await cursor.getAttribute("style");
  // A gate the node ran is read between the dispatch cards.
  await page
    .getByRole("region", { name: "Node transcript" })
    .getByRole("button", { name: "Open gate-run", exact: true })
    .first()
    .click();
  const detail = page.getByRole("region", { name: "Timeline item detail" });
  await expect(
    detail.getByRole("heading", { name: "gate-run", exact: true }),
  ).toBeVisible();
  const transcript = page.getByRole("region", { name: "Node transcript" });
  // Opening the event smooth-scrolls the transcript to it, and a wheel that lands
  // mid-animation is absorbed by it. A reader wheels after the reading has come to
  // rest, so wait until the scroll holds still across two frames.
  await transcript.evaluate(
    (element) =>
      new Promise<void>((settled) => {
        let last = -1;
        const check = () => {
          if (element.scrollTop === last) settled();
          else {
            last = element.scrollTop;
            requestAnimationFrame(() => requestAnimationFrame(check));
          }
        };
        check();
      }),
  );
  const bounds = await transcript.boundingBox();
  if (bounds === null) throw new Error("node transcript has no bounds");
  // Wheel over the reading's exposed left edge beside the drawer.
  await page.mouse.move(bounds.x + 10, bounds.y + bounds.height / 2);
  await page.mouse.wheel(0, -20_000);
  await expect(
    worker.getByRole("heading", { name: "Dispatch 1", exact: true }),
  ).toBeInViewport();
  await expect(cursor).toHaveAttribute("style", initialReading ?? "");
  // Keyboard activation reaches the control even where the detail overlaps it.
  await timeline.getByRole("button", { name: "Expand timeline" }).focus();
  await page.keyboard.press("Enter");
  await expect(
    timeline.getByRole("button", { name: "Collapse timeline" }),
  ).toBeVisible();
  await expect(cursor).toHaveAttribute("style", initialReading ?? "");
  await expect(detail).toBeVisible();
});
