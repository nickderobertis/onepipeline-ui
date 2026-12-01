import {
  expect,
  type Locator,
  type Page,
  type Route,
  test,
} from "@playwright/test";
import { z } from "zod";
import { type FixtureServer, startFixtureServer } from "./fixture-server";
import { turnGroupToggle } from "./observatory-locators";

/**
 * Every timeline chart in the view at one inset inside its container, its bars,
 * markers and edge tick labels inside its plot, and one moment drawn at one x in
 * the run's plot and each row's (its ticks and its markers), and under each
 * chart's crosshair: the run's Graph timeline,
 * its rows, the node chart, the drawer's turns chart and the first screen's stand-in
 * for them, at a desktop's width and a phone's. Against the real
 * `onepipeline-api serve` over `fixtures/runs.mjs`'s `buildReadableToolsRuns`.
 */

const factsSchema = z.object({
  run: z.string().min(1),
  node: z.string().min(1),
});

let server: FixtureServer | undefined;
let facts: z.infer<typeof factsSchema>;

test.beforeAll(async () => {
  server = await startFixtureServer("chart-inset", ["--readable-tools-corpus"]);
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

/** The app's plot, by the name the package gives it. */
const APP_PLOT = "Timeline plot. Scroll to zoom or drag to select a range.";

interface Edges {
  readonly left: number;
  readonly right: number;
}

interface ChartReading {
  /** The inset `styles.css` declares, in pixels. */
  readonly inset: number;
  /** The card's edges, and its container's content box's. */
  readonly card: Edges;
  readonly content: Edges;
  /** The plot frame's edges, and every bar's, marker's and edge tick's in it. */
  readonly frame: Edges;
  readonly marks: readonly (Edges & { readonly what: string })[];
}

/**
 * Read one chart from its plot frame: the card the frame is in, the wrapper the
 * card sits in, and every bar, marker line and edge tick label the frame draws.
 */
function readChart(frame: Locator): Promise<ChartReading> {
  // llmlint: ignore-block[e2e_uses_accessible_selectors] a card's container is a layout wrapper with no role, and bars, marker lines and tick labels are the package's own marks inside one plot; their boxes are what the criterion holds, and the plot frame they are read from is found by its accessible name.
  return frame.evaluate((plot) => {
    const edges = (element: Element) => {
      const box = element.getBoundingClientRect();
      return { left: box.left, right: box.right };
    };
    const card = plot.closest(".timeline");
    const container = card?.parentElement?.closest(
      ".graph-timeline, .graph-row, .node-timeline-sticky, .conversation-timeline-sticky",
    );
    if (!card || !container) throw new Error("the plot is in no chart card");
    const style = getComputedStyle(container);
    const box = container.getBoundingClientRect();
    const content = {
      left:
        box.left +
        Number.parseFloat(style.borderLeftWidth) +
        Number.parseFloat(style.paddingLeft),
      right:
        box.right -
        Number.parseFloat(style.borderRightWidth) -
        Number.parseFloat(style.paddingRight),
    };
    const ticks = [
      ...plot.querySelectorAll('[data-testid="timeline-axis"] li'),
    ];
    const marks = [
      ...[
        ...plot.querySelectorAll("[data-timeline-shape], [data-span-id]"),
      ].map((bar) => ({ what: "bar", ...edges(bar) })),
      ...[...plot.querySelectorAll('[data-testid="timeline-marker-line"]')].map(
        (line) => ({ what: "marker", ...edges(line) }),
      ),
      ...[ticks[0], ticks.at(-1)]
        .filter((tick) => tick !== undefined)
        .map((tick) => ({ what: "edge tick", ...edges(tick) })),
    ];
    return {
      inset: Number.parseFloat(
        getComputedStyle(document.documentElement).getPropertyValue(
          "--chart-inset",
        ),
      ),
      card: edges(card),
      content,
      frame: edges(plot),
      marks,
    };
  });
  // llmlint: ignore-end[e2e_uses_accessible_selectors]
}

/** Hold the chart to the inset, and everything it draws to its plot. */
async function expectChart(name: string, frame: Locator, bars = true) {
  await expect(frame, name).toBeVisible();
  const chart = await readChart(frame);
  expect(chart.inset, "the shared inset is declared").toBeGreaterThan(0);
  expect(
    Math.abs(chart.card.left - chart.content.left - chart.inset),
    `${name}: its card's left edge is at the inset`,
  ).toBeLessThanOrEqual(1);
  expect(
    Math.abs(chart.content.right - chart.card.right - chart.inset),
    `${name}: its card's right edge is at the inset`,
  ).toBeLessThanOrEqual(1);
  if (bars)
    expect(
      chart.marks.filter(({ what }) => what === "bar").length,
      `${name} draws its bars`,
    ).toBeGreaterThan(0);
  for (const mark of chart.marks)
    expect(
      mark.left >= chart.frame.left - 1 && mark.right <= chart.frame.right + 1,
      `${name}: a ${mark.what} at ${mark.left}-${mark.right} lies inside the plot at ${chart.frame.left}-${chart.frame.right}`,
    ).toBe(true);
}

/** Each tick's time and the x its label is centred on, in one plot. */
function tickPositions(frame: Locator) {
  // llmlint: ignore-block[e2e_uses_accessible_selectors] a tick's time is only on the package's `data-tick-time`; the axis it is read from is found by its accessible name.
  return frame.getByRole("list", { name: "Timeline axis" }).evaluate((axis) =>
    [...axis.querySelectorAll("li[data-tick-time]")].map((tick) => {
      const box = tick.getBoundingClientRect();
      return {
        time: tick.getAttribute("data-tick-time") ?? "",
        x: box.left + box.width / 2,
        clock: tick.firstElementChild?.textContent ?? "",
        edge: tick.getAttribute("style")?.includes("translateX") !== true,
      };
    }),
  );
  // llmlint: ignore-end[e2e_uses_accessible_selectors]
}

/** Each marker's name and the x its line is drawn at, in one plot. */
function markerPositions(frame: Locator) {
  // llmlint: ignore-block[e2e_uses_accessible_selectors] a marker's line has no role; it is read beside the marker's own button, which is found by its accessible name.
  return frame.evaluate((plot) =>
    [...plot.querySelectorAll('button[aria-label$=", marker"]')].map(
      (button) => {
        const line = button.parentElement?.querySelector(
          '[data-testid="timeline-marker-line"]',
        );
        const box = line?.getBoundingClientRect();
        return {
          name: button.getAttribute("aria-label") ?? "",
          x: box === undefined ? Number.NaN : box.left + box.width / 2,
        };
      },
    ),
  );
  // llmlint: ignore-end[e2e_uses_accessible_selectors]
}

/**
 * Hover a plot on one of its centred ticks: its crosshair reads that tick's clock
 * and is drawn on it.
 */
async function crosshairOnTick(
  page: Page,
  name: string,
  region: Locator,
  plot: Locator,
) {
  await plot.scrollIntoViewIfNeeded();
  const middle = (await tickPositions(plot)).filter((tick) => !tick.edge)[0];
  if (middle === undefined) throw new Error(`${name}'s axis has no tick`);
  const frame = await plot.boundingBox();
  if (frame === null) throw new Error(`${name}'s plot is not drawn`);
  await page.mouse.move(middle.x, frame.y + frame.height / 2);
  const crosshair = region.getByLabel("Timeline crosshair");
  await expect(crosshair, name).toContainText(middle.clock);
  const drawn = await crosshair.boundingBox();
  expect(
    Math.abs((drawn?.x ?? Number.NaN) + (drawn?.width ?? 0) / 2 - middle.x),
    `${name}: the crosshair is drawn on the tick it reads`,
  ).toBeLessThanOrEqual(1);
  await page.mouse.move(frame.x + frame.width / 2, frame.y - 40);
}

async function hold(page: Page, pattern: string): Promise<() => void> {
  let release: () => void = () => undefined;
  const released = new Promise<void>((resolve) => {
    release = resolve;
  });
  // llmlint: ignore-block[e2e_not_mocked, tests_mirror_real_usage] the network boundary is the only doubled party: the app's chunk is held as a slow host holds it, then passed to the real server unchanged.
  await page.route(pattern, async (route: Route) => {
    await released;
    await route.continue();
  });
  // llmlint: ignore-end[e2e_not_mocked, tests_mirror_real_usage]
  return release;
}

for (const size of [
  { width: 1440, height: 900 },
  { width: 390, height: 844 },
]) {
  test.describe(`at ${size.width}x${size.height}`, () => {
    test.use({ viewport: size });

    test("the first screen's plots sit where the app's will", async ({
      page,
    }) => {
      const release = await hold(page, "**/assets/mount-*.js");
      try {
        // llmlint: ignore[e2e_uses_accessible_selectors] the first screen marks its root for the swap; that attribute is the only thing telling it from the app.
        const first = page.locator("[data-first-screen]");
        await page.goto(`${up().origin}/?run=${facts.run}&view=overall`);
        await expect(first).toHaveCount(1);
        await expectChart(
          "the first screen's Graph timeline",
          page.getByRole("img", { name: "Timeline plot Graph timeline" }),
        );
        await page.goto(`${up().origin}/?run=${facts.run}&node=${facts.node}`);
        await expect(first).toHaveCount(1);
        await expectChart(
          "the first screen's node chart",
          page.getByRole("img", { name: "Timeline plot Node timeline plot" }),
          false,
        );
      } finally {
        release();
      }
    });

    test("the run's plot and its rows share an inset, and one moment is one x in each", async ({
      page,
    }) => {
      await page.goto(`${up().origin}/?run=${facts.run}&view=overall`);
      const line = page.getByRole("region", { name: "Graph timeline" });
      const plot = line.getByLabel(APP_PLOT).first();
      await expectChart("the Graph timeline", plot);
      await line.getByRole("button", { name: "Expand timeline" }).click();
      const row = page.getByRole("region", { name: `${facts.node} timeline` });
      await expect(row).toBeVisible();
      await row.getByRole("button", { name: "Expand timeline" }).click();
      await expectChart("the expanded row", row.getByLabel(APP_PLOT));
      const rows = page.getByRole("region", { name: / timeline$/u });
      const ticks = await tickPositions(line.getByLabel(APP_PLOT).first());
      const markers = await markerPositions(line.getByLabel(APP_PLOT).first());
      const rowMarkers: { name: string; x: number }[] = [];
      for (const each of await rows.all()) {
        const name = (await each.getAttribute("aria-label")) ?? "a row";
        if (name === "Graph timeline") continue;
        await expectChart(name, each.getByLabel(APP_PLOT), false);
        // The run's axis and the row's: one moment is one x in both.
        const own = await tickPositions(each.getByLabel(APP_PLOT));
        const shared = own.filter(
          (tick) =>
            !tick.edge &&
            ticks.some((other) => !other.edge && other.time === tick.time),
        );
        expect(
          shared.length,
          `${name} shares ticks with the run`,
        ).toBeGreaterThan(0);
        for (const tick of shared)
          expect(
            Math.abs(
              tick.x -
                (ticks.find((other) => other.time === tick.time)?.x ??
                  Number.NaN),
            ),
            `${name}: ${tick.clock} is drawn where the run draws it`,
          ).toBeLessThanOrEqual(1);
        rowMarkers.push(...(await markerPositions(each.getByLabel(APP_PLOT))));
      }
      // Every moment the run marks is marked on a row, at the same x. Names repeat
      // (a kind recurs within a turn), so a marker is held to its namesake nearest it.
      expect(markers.length, "the run marks its moments").toBeGreaterThan(0);
      for (const marker of markers) {
        const nearest = Math.min(
          ...rowMarkers
            .filter((other) => other.name === marker.name)
            .map((other) => Math.abs(other.x - marker.x)),
        );
        expect(
          nearest,
          `${marker.name} at ${marker.x} is drawn where a row draws it`,
        ).toBeLessThanOrEqual(1);
      }
      // The crosshair over a tick reads that tick's clock, and is drawn on it.
      await crosshairOnTick(page, "the Graph timeline", line, plot);
    });

    test("the node chart and the drawer's turns chart share the inset, each crosshair on the tick it reads", async ({
      page,
    }) => {
      await page.goto(`${up().origin}/?run=${facts.run}&node=${facts.node}`);
      const node = page.getByRole("region", { name: "Node timeline" });
      await expectChart("the node chart", node.getByLabel(APP_PLOT));
      await crosshairOnTick(
        page,
        "the node chart",
        node,
        node.getByLabel(APP_PLOT),
      );
      const list = page.getByRole("region", { name: "Node transcript" });
      const turn = list
        .getByRole("region", { name: "Dispatch 1" })
        .getByRole("region", { name: "Worker turn 1" });
      const head = turnGroupToggle(turn);
      await expect(head).toBeVisible();
      if ((await head.getAttribute("aria-expanded")) === "false")
        await head.click();
      await turn.getByRole("article").first().getByRole("button").click();
      const drawer = page
        .getByRole("region", { name: "Timeline item detail" })
        .getByRole("region", { name: "Conversation timeline" });
      await expectChart(
        "the drawer's turns chart",
        drawer.getByLabel(APP_PLOT),
      );
      await crosshairOnTick(
        page,
        "the drawer's turns chart",
        drawer,
        drawer.getByLabel(APP_PLOT),
      );
      if (size.width > 640)
        await expectChart(
          "the node chart beside the drawer",
          node.getByLabel(APP_PLOT),
        );
    });
  });
}
