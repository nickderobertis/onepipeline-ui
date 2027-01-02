import { createHash } from "node:crypto";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import {
  API_V2_PATHS,
  renderedRootSchema,
  runDetailSchema,
} from "@onepipeline-ui/dag-model";
import { expect, type Locator, type Page, test } from "@playwright/test";
import { z } from "zod";
import { HOSTED, LANDED, RUN, STORY } from "./budget-story";
import { startBudgetWorld } from "./budget-world";
import { CAPTURE_INSTANT, CAPTURE_INSTANT_MS } from "./capture-clock";
import { delayGraphMeasurements } from "./delayed-graph-measurements";
import { fixture, runs } from "./fixture-facts";
import { type FixtureServer, startFixtureServer } from "./fixture-server";
import recorded from "./fixtures/timeline-recorded.json" with { type: "json" };
import { resultOf, rulesPage, transcriptOf } from "./llmlint-locators";
import {
  LINT_NODE,
  LINT_RUN,
  sessionsOf,
  startLlmlintWorld,
} from "./llmlint-world";
import {
  dispatchCards,
  graphNodes,
  loadRunRecords,
  metrics,
  revealRow,
  timelineLane,
  turnGroupToggle,
} from "./observatory-locators";
import { FIXTURE_WORKSPACE } from "./playwright.config";
import { VIEWPORTS, type Viewport } from "./viewports";

/**
 * Every major surface of the DAG Observatory, captured at every viewport in the
 * matrix, against the same fixture server and Vite stack the browser e2e drives.
 *
 * This tier asserts almost nothing on purpose: it is the operator's eyes, and it is
 * where the pictures in `README.md` come from. Polish problems — a column that crowds
 * its neighbour, a panel clipped at one width, a control that has nowhere to go — are
 * invisible to an assertion that was never written for them, and until now the only
 * way to see one was to start the app by hand at each size. The waits below are what
 * make a capture worth looking at: each surface is photographed once its real reads
 * have landed, never mid-skeleton.
 *
 * `screenshots.config.ts` selects this file and nothing else, and pins the clock and
 * the renderer that would otherwise put the host in the pixels; `just dag-ui-screens`
 * is how it runs, inside the browser container both it and CI are pinned to.
 * `apps/dag-ui-e2e/AGENTS.md` is the durable note.
 */

/**
 * Where this run writes its capture, as the capture step named it.
 *
 * `SHOTS_OUT` is screencomp's own name for this directory — the reusable workflow
 * exports it per arch lane as `shots/current/<arch>` and the pre-push guard sets it to
 * the same path — so the one variable this tier reads is the one the gate reads,
 * rather than a second name something has to translate. This tier refuses to run
 * without one rather than inventing a second place a capture can land.
 *
 * A relative value is resolved against the repository root rather than the working
 * directory, because that is what the workflow exports and because resolving it
 * against wherever the process happened to start is how images end up scattered.
 */
const captureDirectory = (): string => {
  const named = process.env.SHOTS_OUT;
  if (named === undefined || named === "") {
    throw new Error(
      "SHOTS_OUT must name the directory this capture is written to; run this tier through 'just dag-ui-screens', which makes one per invocation",
    );
  }
  const directory = resolve(import.meta.dirname, "../..", named);
  mkdirSync(directory, { recursive: true });
  return directory;
};

const gallery = captureDirectory();

/**
 * The toggle dimension this capture varies over, declared as `[[toggle]]` in
 * `screencomp.toml`.
 *
 * One key and no other: this app is dark-only — the document element carries
 * `class="dark"` and there is no light variant and no switch anywhere in `src/` — so
 * a theme dimension would mean building a feature rather than documenting one.
 */
const VIEWPORT_TOGGLE = "viewport";

/**
 * Park the pointer where it hovers nothing, before anything is measured.
 *
 * Reaching a surface means clicking things, and a click leaves the pointer where it
 * landed. That is not a neutral fact about this app: the timeline plots draw a cursor
 * line that follows the pointer, positioned as a percentage across the plot, so two
 * captures of one build differed by a single column of pixels because one of them had
 * left the pointer over a plot and the other just outside one. Moving it to the corner
 * of the viewport makes that state the same every time — and the corner is the brand
 * mark, which has nothing to hover but the sidebar it is in: a sidebar longer than the
 * window shows its scroll bar while the pointer is there. A pointer that lands while
 * the page is busy can go unnoticed until it next moves, so it is moved until the bar
 * that belongs in the shot is drawn.
 */
async function parkPointer(page: Page): Promise<void> {
  await page.mouse.move(0, 0);
  // llmlint: ignore-block[e2e_uses_accessible_selectors] the scroll area's viewport and its bar are decoration with no role or name; the bar is waited for so every capture draws it, never asserted as content.
  const barDue = () =>
    page.evaluate(() => {
      const area = document
        .elementFromPoint(0, 0)
        ?.closest('.run-nav [data-slot="scroll-area"]');
      const view = area?.querySelector("[data-radix-scroll-area-viewport]");
      return (
        view != null &&
        view.scrollHeight > view.clientHeight &&
        area?.querySelector('[data-slot="scroll-area-scrollbar"]') === null
      );
    });
  // llmlint: ignore-end[e2e_uses_accessible_selectors]
  await expect(async () => {
    if (!(await barDue())) return;
    await page.mouse.move(1, 1);
    await page.mouse.move(0, 0);
    expect(await barDue(), "the sidebar's bar is drawn").toBe(false);
  }).toPass();
}

/**
 * Collapse every animation and transition to its resting state before the shot.
 *
 * Playwright's `animations: "disabled"` is not enough on its own here, and the way it
 * falls short is the interesting part. This app pulses its running indicators on an
 * infinite opacity animation, and two captures of one build caught the same indicator
 * at two different phases — a single column of pixels a hash gate refuses and an eye
 * cannot see. The obvious repair, injecting `animation: none`, is worse: it pins each
 * animation at whatever phase it had reached, which is exactly the value that was
 * varying. A zero duration instead runs each one to its end instantly, so every
 * animated element rests at its own base style on every run.
 *
 * Transitions are cut outright, which lands them on the value they were travelling
 * towards rather than anywhere between — the same destination `animations: "disabled"`
 * fast-forwards a finite transition to, applied to the ones set from JavaScript that
 * it does not see.
 *
 * Smooth scrolling is the third thing that moves, and it is neither an animation nor a
 * transition, so nothing above reaches it. The shared timeline hook brings a selected
 * row into view with `scrollIntoView({ behavior: "smooth" })` and derives its cursor
 * line from whichever row sits at the reading line when that scroll lands — which is
 * how two captures of one build put that one-pixel line at two different places. Made
 * instant here, so the landing is the same on every run.
 */
async function settleMotion(page: Page): Promise<void> {
  await page.addStyleTag({
    content: `*, *::before, *::after {
      animation-duration: 0s !important;
      animation-delay: 0s !important;
      transition: none !important;
      scroll-behavior: auto !important;
    }`,
  });
  await pinAnimations(page);
}

/**
 * The authoritative pass, over what the page says is still moving rather than over
 * what a stylesheet can reach: `getAnimations` reports every running animation and
 * transition however it was declared, including ones a rule keyed on a selector would
 * miss. An endless one is rewound to its first frame and held there; anything with an
 * end is sent to it. Asserted empty afterwards, because a capture that photographed
 * something still in motion is the one failure this tier cannot see. Answers how many
 * it found running, so a caller can tell a page it stopped from one already at rest.
 */
async function pinAnimations(page: Page): Promise<number> {
  const { found, moving } = await page.evaluate(() => {
    const running = () =>
      document
        .getAnimations()
        .filter((animation) => animation.playState === "running");
    const before = running();
    for (const animation of before) {
      if (
        animation.effect?.getTiming().iterations === Number.POSITIVE_INFINITY
      ) {
        animation.currentTime = 0;
        animation.pause();
      } else {
        animation.finish();
      }
    }
    return { found: before.length, moving: running().length };
  });
  expect(moving, "every animation is settled before the shot").toBe(0);
  return found;
}

/**
 * Bring the page to rest for the shot: motion cut, then one quiet wait.
 *
 * One wait and not one either side of the cut, because each costs every shot of the
 * matrix over a second and only the last one decides the picture: the cut is a
 * stylesheet, so it holds for whatever a later read draws. What it cannot hold is an
 * animation a script starts while the page is waited on, so that is looked for once
 * the page is quiet, and a page that had one is stopped and waited on again.
 */
async function settle(page: Page): Promise<void> {
  await settleMotion(page);
  do {
    await settleReads(page);
  } while ((await pinAnimations(page)) > 0);
}

/**
 * What one shot is called on disk, and the name and toggle screencomp reads it under.
 *
 * The file keeps the name it has always had, so the table in `docs/dag-ui.md` still
 * says how to find a capture in the directory. The index below splits the same two
 * halves back apart — the surface is the screen, the viewport is the toggle — which
 * is what makes the gallery one card per screen you toggle through its five widths
 * rather than one unrelated card per shot.
 */
const fileName = (surface: Surface, size: Viewport): string =>
  `${surface.name}-${size.name}.png`;

/**
 * The clock the browser believes it is, pinned before the page is opened.
 *
 * This is the largest single source of drift between two captures of one build: a
 * relative reading is computed against `Date.now()` and a column's clock time against
 * whether that stamp is today, so an unfrozen browser re-renders half the text in this
 * app every second. `setFixedTime` pins `Date` without faking timers, which is the
 * distinction that matters here — the view polls and re-reads on a real interval, and a
 * faked timer would simply stop it, photographing a first paint rather than a loaded
 * view. It is the same instant `fixtures/runs.mjs` stamps the corpus from, so what the
 * page computes about a run and what the run says about itself agree.
 */
async function freezeClock(page: Page): Promise<void> {
  await page.clock.setFixedTime(CAPTURE_INSTANT_MS);
}

/**
 * How many consecutive readings of an unchanged page count as "this view has stopped
 * arriving", and how far apart they are taken.
 *
 * A second of quiet, sampled four times. The server this tier drives re-reads its runs
 * root every 125 ms and pushes a fresh snapshot down the event stream, and the view
 * fetches a node's timeline, its transcript and each conversation separately — so a
 * surface whose `open` has asserted its first article is visible can still be one read
 * away from its last. That matters beyond tidiness: the transcript follows its own
 * bottom while the reader is at it, so a list that grows by one row after the wait and
 * before the shot moves the whole panel. Four samples rather than a fixed sleep,
 * because the quantity that has to hold still is the page rather than the clock.
 */
const SETTLED_SAMPLES = 4;
const SETTLE_POLL_MS = 250;
/** What a page says while a read it opened with is still out. */
const STILL_LOADING = [
  "The rest of this run's history is still loading",
  "Loading projects…",
] as const;

/**
 * Open `url` and wait for the app itself: a run view first draws a lighter first
 * screen, which the app replaces, and an action on the first screen's element is lost
 * when it is replaced. Every capture is of the app.
 */
async function visit(page: Page, url: string): Promise<void> {
  await page.goto(url);
  // llmlint: ignore[e2e_uses_accessible_selectors] the first screen marks its root for the swap; that attribute is the only thing telling it from the app.
  await expect(page.locator("[data-first-screen]")).toHaveCount(0);
}

/**
 * Wait until nothing about the rendered page is still changing.
 *
 * The print compared across samples is the body's markup together with every
 * element's scroll offsets, which is exactly the pair that moves here: a read that
 * lands late changes the markup, and a list that follows its own bottom changes an
 * offset without changing a byte of markup. Counted in samples rather than measured
 * against a clock, because this tier pins `Date` to a fixed instant and a wait written
 * against a frozen clock never ends.
 *
 * It runs *after* the motion above is pinned rather than before, which is the ordering
 * that matters: cutting transitions and scroll smoothing lands several things on their
 * final values at once, so a page that had already been quiet for a second moves again
 * the moment they are cut. Quiet is the last thing established before the shot.
 *
 * A page that says it is still loading is waiting, not at rest: on a busy host a run's
 * history can take longer to arrive than the quiet lasts.
 */
async function settleReads(page: Page): Promise<void> {
  await page.waitForFunction(
    ({ needed, loading }: { needed: number; loading: readonly string[] }) => {
      // Two properties this function parks on the page's own `window` between
      // polls; the DOM's `Window` type declares neither, and this code runs in
      // the browser, where no declaration of this file's can reach it.
      const held = window as unknown as {
        __capturePrint?: string;
        __captureQuiet?: number;
      };
      const scrolls = Array.from(document.querySelectorAll("*"))
        .map((element) => `${element.scrollTop}:${element.scrollLeft}`)
        .join(",");
      const print = `${document.body.innerHTML}|${scrolls}`;
      const waiting = loading.some((words) =>
        document.body.textContent?.includes(words),
      );
      if (held.__capturePrint === print && !waiting) {
        held.__captureQuiet = (held.__captureQuiet ?? 0) + 1;
      } else {
        held.__capturePrint = print;
        held.__captureQuiet = 0;
      }
      return (held.__captureQuiet ?? 0) >= needed;
    },
    { needed: SETTLED_SAMPLES, loading: STILL_LOADING },
    { polling: SETTLE_POLL_MS },
  );
}

/**
 * The host the Host page is photographed as, in place of the one capturing it.
 *
 * Everything else on that page is the fixture's own, but a host reading is the
 * machine's: its name, the fixture workspace's absolute paths, the disk's free and
 * total bytes, and dispatch ages read off the server's wall clock — the recorded
 * runs' ages grow by a day a day, and crossing a power of ten widened the age column
 * and moved the whole table. A mask over those values still has the value's width,
 * so each is replaced instead, with a realistic value that is the same on every host
 * and every day. The real reading still reaches the page through the real server;
 * only those fields of it are rewritten, and the Host journeys in
 * `dag-ui-shutdown.spec.ts` keep asserting the real, unrewritten diagnostics.
 */
const CAPTURE_HOST = {
  name: "build-host-01",
  workspace: "/home/operator/.onepipeline",
  freeBytes: 412_316_860_416,
  totalBytes: 1_000_204_886_016,
} as const;

/** A dispatch's age in the capture: distinct per row, minutes to hours old. */
const captureAge = (row: number): number => 94_000 + row * 1_337_000;

/**
 * Serve the Host page the real host reading with {@link CAPTURE_HOST}'s values in
 * place of this machine's, refusing a reading in which any of the machine's own
 * workspace path or host name survives the rewrite.
 */
// llmlint: ignore-block[e2e_not_mocked,tests_mirror_real_usage] the user chose fixed host values for this capture, for the reason `CAPTURE_HOST` states; the request still reaches the real server, only the machine's own fields are rewritten, and the Host journeys in `dag-ui-shutdown.spec.ts` assert the real reading.
async function fixHostReading(page: Page): Promise<void> {
  await page.route(`**${API_V2_PATHS.host}`, async (route) => {
    const response = await route.fetch();
    const served = renderedRootSchema.parse(await response.json());
    const reading = served.reading;
    if (reading === undefined)
      throw new Error("the host read carried no reading");
    const workspace = reading.root.replace(/[\\/]runs$/, "");
    const rewritten = renderedRootSchema.parse(
      JSON.parse(
        JSON.stringify(served).replaceAll(workspace, CAPTURE_HOST.workspace),
      ),
    );
    const fixed = {
      ...rewritten,
      reading: {
        ...rewritten.reading,
        host: CAPTURE_HOST.name,
        free_space: rewritten.reading?.free_space.map((space) => ({
          ...space,
          free_bytes: CAPTURE_HOST.freeBytes,
          total_bytes: CAPTURE_HOST.totalBytes,
        })),
        dispatches: rewritten.reading?.dispatches.map((dispatch, row) => ({
          ...dispatch,
          age_ms: captureAge(row),
        })),
      },
    };
    const body = JSON.stringify(fixed);
    if (body.includes(workspace) || body.includes(`"${reading.host}"`))
      throw new Error("the capture's host reading still names this machine");
    await route.fulfill({ response, json: fixed });
  });
}
// llmlint: ignore-end[e2e_not_mocked,tests_mirror_real_usage]

/** One photographed surface: how to reach it, and how to know it has finished loading. */
interface Surface {
  readonly name: string;
  readonly title: string;
  readonly open: (page: Page) => Promise<void>;
  /**
   * Where the pointer rests for the shot, for a surface that is about what the
   * pointer shows; every other surface is shot with it parked off the page.
   */
  readonly point?: (page: Page) => Promise<void>;
}

/**
 * Rest the pointer at the middle of a timeline's plot, so its crosshair reads the
 * time and the elapsed time there. The middle of the plot is a fixed place at
 * each viewport, so the shot is the same on every run of one build.
 */
async function pointAtPlot(page: Page, timeline: Locator): Promise<void> {
  await timeline.scrollIntoViewIfNeeded();
  const plot = timeline.getByLabel(
    "Timeline plot. Scroll to zoom or drag to select a range.",
  );
  const box = await plot.boundingBox();
  if (box === null) throw new Error("the plot is drawn nowhere");
  await page.mouse.move(
    Math.round(box.x + box.width / 2),
    Math.round(box.y + box.height / 2),
  );
  await expect(timeline.getByLabel("Timeline crosshair")).toBeVisible();
}

/** The server of the Action items surface being photographed, stopped after it. */
let actionItems: FixtureServer | undefined;

/**
 * Open the Action items page over a real engine world of its own.
 *
 * A surface here resolves items, so each shot starts from a copy of the world as
 * built: what one viewport dismissed is still open at the next.
 */
async function openActionItems(page: Page, world: string): Promise<Locator> {
  actionItems = await startFixtureServer(
    `gallery-${world}`,
    ["--human-items-world", world],
    {
      DAG_UI_E2E_WORLD_TEMPLATES: join(FIXTURE_WORKSPACE, "human-items-worlds"),
    },
    { samePath: true },
  );
  await visit(page, `${actionItems.origin}/human-items`);
  const list = page.getByRole("region", { name: "Action item list" });
  await expect(list.getByRole("article").first()).toBeVisible();
  await settleReads(page);
  return list;
}

/** The server of a corpus of its own a surface is photographed over, stopped after it. */
let corpus: FixtureServer | undefined;

/** Serve the named corpus of its own and open `path` on it. */
async function openCorpus(
  page: Page,
  flag: string,
  path: string,
): Promise<string> {
  corpus = await startFixtureServer(`gallery-${flag}`, [`--${flag}`]);
  await visit(page, `${corpus.origin}${path}`);
  return corpus.origin;
}

/** The recorded lint, opened at the address `path` makes of its first judge's session. */
async function openLlmlint(
  page: Page,
  path: (judge: { readonly historyId: string }) => string,
): Promise<void> {
  const world = await startLlmlintWorld("gallery", "recorded");
  corpus = { ...world.server, stop: world.stop };
  const [judge] = sessionsOf(world);
  if (judge === undefined) throw new Error("the recorded judge's session");
  await visit(page, `${world.server.origin}${path(judge)}`);
}

/** The budgets story, its history ending at the capture's instant, opened at `path`. */
async function openBudgets(page: Page, path: string): Promise<void> {
  const { server } = await startBudgetWorld(
    "gallery",
    {
      repositories: [STORY],
      runs: [
        {
          run: RUN,
          nodes: [
            LANDED,
            {
              id: "ended",
              repository: HOSTED,
              heads: ["e".repeat(40)],
              settled: true,
              checked: true,
            },
            // Settled, its checks still running: a node still open would end the run's
            // timeline at the server's own now, a different picture every day.
            { id: "waits", repository: HOSTED, settled: true, checked: false },
            { id: "plans", settled: true },
          ],
        },
      ],
    },
    { endsAt: CAPTURE_INSTANT },
  );
  corpus = server;
  // A window without an end closes at the server's own now, decades before the pinned
  // clock its start is counted from, so each is given the pinned instant as its end.
  // llmlint: ignore[e2e_not_mocked, tests_mirror_real_usage] the real server answers every request; only the instant it takes for now is given it, because a picture that is the same tomorrow has to pin a clock the server keeps to itself.
  await page.route(/\/api\/v2\/budgets\/[a-z]+\?.*since=/u, (route) => {
    const url = new URL(route.request().url());
    url.searchParams.set("until", CAPTURE_INSTANT);
    return route.continue({ url: url.href });
  });
  await visit(page, `${server.origin}${path}`);
}

/** The refusals corpus's Overall, its own records read and listed. */
async function openRefusals(page: Page): Promise<Locator> {
  await openCorpus(
    page,
    "refusals-corpus",
    "/?run=dag-ui-refusals&view=overall",
  );
  await loadRunRecords(page);
  const events = page.getByRole("region", { name: "Run events" });
  await expect(events.getByRole("article").first()).toBeVisible();
  await settleReads(page);
  return events;
}

/** The file-changes corpus's step, its first worker turn open on its changes. */
async function openFileChanges(page: Page): Promise<Locator> {
  await openCorpus(
    page,
    "file-changes-corpus",
    "/?run=dag-ui-file-changes&node=payment-form",
  );
  // Put at a place of its own once the list is at rest. Left where the list had come to
  // rest, at 1024 px a row's edge stood on the line the plot's cursor reads the list at,
  // so a single pixel's difference in that place moved the cursor to another row. With
  // this row in the middle no edge is near that line, and a phone draws the first change
  // clear of "Jump to latest".
  await settleReads(page);
  const turn = page.getByRole("region", { name: "Worker turn 1" });
  await turnGroupToggle(turn).click();
  await turn
    .getByRole("article", { name: /receipt\.ts/u })
    .evaluate((row) =>
      row.scrollIntoView({ behavior: "instant", block: "center" }),
    );
  await settleReads(page);
  return turn;
}

/** The sealed corpus's run, which seals two nodes in one domain. */
const SEALED_RUN = "dag-ui-sealed";
const SEALED_NODE = "vault-intake";

/** Serve the sealed corpus and open `path` on it. */
async function openSealed(page: Page, path: string): Promise<string> {
  corpus = await startFixtureServer("gallery-sealed-corpus", [
    "--sealed-corpus",
  ]);
  await visit(page, `${corpus.origin}${path}`);
  return z.object({ key: z.string().min(1) }).parse(corpus.facts).key;
}

/**
 * A sealed node's drawer, opened from its worker turn — unlocked when `unlock`,
 * with the domain's key entered in its form as a person enters it.
 */
async function openSealedDrawer(page: Page, unlock: boolean): Promise<void> {
  const key = await openSealed(page, `/?run=${SEALED_RUN}&node=${SEALED_NODE}`);
  await page
    .getByRole("region", { name: "Node transcript" })
    .getByRole("button", { name: "Open Worker turn 1" })
    .first()
    .click();
  const panel = page.getByRole("complementary", { name: "Item detail panel" });
  await expect(panel).toBeVisible();
  if (!unlock) return;
  await panel.getByLabel("Domain key").fill(key);
  await panel.getByRole("button", { name: "Unlock and remember" }).click();
}

/**
 * Leave `region`'s scrollbar at rest: hidden, as the package's scroll area leaves it
 * once the pointer has gone.
 *
 * The scroll area shows its bar while the pointer is over it and takes it away a
 * moment after the pointer leaves. A detail that opens under the pointer that clicked
 * its row is over it or not depending on whether the browser has re-hit-tested that
 * stationary pointer yet, so two captures of one build drew the bar in one and not
 * the other. Entering and leaving on purpose, then waiting for the bar to go, makes
 * that the same every time.
 */
async function restScrollbars(page: Page, region: Locator): Promise<void> {
  await region.hover({ position: { x: 8, y: 8 } });
  await parkPointer(page);
  await expect(
    // llmlint: ignore[e2e_uses_accessible_selectors] the scroll area's bar is decoration with no role or name; it is waited away, never selected or asserted as content.
    region.locator('[data-slot="scroll-area-scrollbar"]'),
    "the scroll area's bar is at rest",
  ).toHaveCount(0);
}

const resultToast = (page: Page): Locator =>
  page.getByRole("region", { name: "Action result" });

/**
 * Keep a toast up for the shot by resting the pointer on its corner, clear of its
 * controls: a toast nothing holds leaves after 15 seconds of real time, and the waits
 * before a shot have no ceiling on a loaded host.
 */
const holdToast = (page: Page): Promise<void> =>
  resultToast(page).hover({ position: { x: 2, y: 2 } });

const SURFACES: readonly Surface[] = [
  {
    name: "01-run-list-overall",
    title: "Run list and the overall view",
    open: async (page) => {
      await visit(page, `/?list=runs&run=${runs().live}&view=overall`);
      await settleReads(page);
      await expect(page.getByRole("main")).toBeVisible();
      await expect(metrics(page)).toHaveCount(4);
      await expect(
        page.getByRole("region", { name: "Graph timeline" }),
      ).toBeVisible();
    },
  },
  {
    name: "02-graph-rows",
    title: "Overall view: one row per node, plus the run's own",
    open: async (page) => {
      await visit(page, `/?run=${runs().live}&view=overall`);
      await settleReads(page);
      await page
        .getByRole("region", { name: "Graph timeline" })
        .getByRole("button", { name: "Expand timeline" })
        .click();
      // Photographed with the rows drawn, and with one of them opened again into
      // the category lanes that are the third level of this reading.
      const dashboard = page.getByRole("region", {
        name: "dashboard timeline",
      });
      await dashboard.getByRole("button", { name: "Expand timeline" }).click();
      // An opened row names each of its lanes for a reader who cannot see the plot,
      // and that name is what says the lanes have arrived.
      await expect(timelineLane(dashboard, "worker")).toBeAttached();
    },
  },
  {
    name: "03-run-level-session",
    title: "Overall view with a run-level session open over it",
    open: async (page) => {
      await visit(page, `/?run=${runs().live}&view=overall`);
      await settleReads(page);
      await page
        .getByRole("region", { name: "Graph timeline" })
        .getByRole("button", { name: "Expand timeline" })
        .click();
      await page
        .getByRole("region", { name: "Run-level timeline" })
        .getByRole("button", { name: /^Run-level · monitor/ })
        .click();
      await expect(
        page
          .getByRole("region", { name: "Timeline item detail" })
          .getByRole("article", { name: /^Turn / })
          .first(),
      ).toBeVisible();
    },
  },
  {
    name: "04-graph",
    title: "Graph view",
    open: async (page) => {
      await delayGraphMeasurements(page);
      await visit(page, `/?run=${runs().live}&view=graph`);
      await settleReads(page);
      await expect(graphNodes(page, "running")).toHaveAccessibleName(
        "dashboard: running",
      );
      await expect(graphNodes(page, "failed").first()).toBeVisible();
      // A quiet page can still be missing dependencies. Ask for every in-run
      // edge in the served plan by name so a graph with cards but no edges can
      // never become an accepted capture.
      const response = await page.request.get(
        `/api/v2/runs/${runs().live}?include_conversations=false`,
      );
      expect(response.ok()).toBe(true);
      const tasks =
        runDetailSchema.parse(await response.json()).graph?.plan.tasks ?? [];
      const drawn = new Set(tasks.map(({ id }) => id));
      const edges = tasks.flatMap((task) =>
        (task.deps ?? [])
          .filter((dependency) => drawn.has(dependency))
          .map((dependency) => `Edge from ${dependency} to ${task.id}`),
      );
      expect(edges.length).toBeGreaterThan(0);
      for (const name of edges)
        await expect(
          page.getByRole("group", { name, exact: true }),
        ).toBeAttached();
    },
  },
  {
    name: "05-node-collapsed",
    title: "Node view: the collapsed line over its transcript",
    open: async (page) => {
      await visit(page, `/?run=${runs().live}&node=dashboard`);
      await settleReads(page);
      await expect(
        page.getByRole("region", { name: "Timeline for dashboard" }),
      ).toBeVisible();
      await expect(
        page
          .getByRole("region", { name: "Node timeline" })
          .getByRole("button", { name: /^worker \(engineer-dashboard\)/ }),
      ).toBeVisible();
      await expect(
        page
          .getByRole("region", { name: "Node transcript" })
          .getByRole("article")
          .first(),
      ).toBeVisible();
    },
  },
  {
    name: "06-node-expanded",
    title: "Node view: one row per category",
    open: async (page) => {
      await visit(page, `/?run=${runs().live}&node=dashboard`);
      await settleReads(page);
      const plot = page.getByRole("region", { name: "Node timeline" });
      await plot.getByRole("button", { name: "Expand timeline" }).click();
      // Photographed with the lanes drawn, not with the line they replaced.
      await expect(
        plot.getByRole("button", { name: /^worker · judge/ }),
      ).toBeVisible();
    },
  },
  {
    name: "07-node-item-detail",
    title: "Node view with a verification open over the reading",
    open: async (page) => {
      await visit(page, `/?run=${runs().live}&node=foundation`);
      await settleReads(page);
      const plot = page.getByRole("region", { name: "Node timeline" });
      await plot.getByRole("button", { name: "Expand timeline" }).click();
      await plot
        .getByRole("button", { name: new RegExp(fixture().artifacts.gate) })
        .click();
      await expect(
        page.getByRole("region", { name: "Timeline item detail" }),
      ).toContainText("Verification record");
    },
  },
  {
    name: "08-conversation",
    title: "A conversation in the right panel",
    open: async (page) => {
      await visit(page, `/?run=${runs().live}&node=dashboard`);
      await settleReads(page);
      // The judge's session, a row of its dispatch's Session turn.
      // llmlint: ignore-block[e2e_uses_accessible_selectors] a row of a folded turn is out of the accessibility tree until its turn is opened, so it is found by the name the list gives it and opened through its turn's own control.
      const judged = page
        .getByRole("region", { name: "Node transcript" })
        .locator("article.transcript-item[aria-label^='worker · judge']")
        .first();
      // llmlint: ignore-end[e2e_uses_accessible_selectors]
      await revealRow(judged);
      await judged.getByRole("button").click();
      await expect(
        page
          .getByRole("region", { name: "Timeline item detail" })
          .getByRole("article", { name: /^Turn / })
          .first(),
      ).toBeVisible();
    },
  },
  {
    name: "09-node-redirected",
    title: "A node whose running turn a planner redirected",
    open: async (page) => {
      await visit(page, `/?run=${runs().live}&node=dashboard`);
      await settleReads(page);
      // The header's reading of whether this node can be corrected, and the record
      // of the correction that already reached it, in one frame: the badge is what a
      // planner acts on and the transcript row is what explains the turn afterwards.
      await expect(page.getByLabel(/^Turn reachable: /)).toBeVisible();
      const redirected = page
        .getByRole("region", { name: "Node transcript" })
        // llmlint: ignore[e2e_uses_accessible_selectors] the row may sit in a folded turn, which hides it from the accessibility tree until `revealRow` opens that turn, so it is found attached rather than by role.
        .locator("article.transcript-item")
        .filter({ hasText: "Redirected into the running turn" })
        .first();
      await revealRow(redirected);
      await redirected.click();
      await expect(
        page.getByRole("region", { name: "Timeline item detail" }),
      ).toContainText("Live — into the turn that was already running");
    },
  },
  {
    name: "10-node-no-turn-to-reach",
    title: "A node with no lever, and the note that could only be deferred",
    open: async (page) => {
      await visit(page, `/?run=${runs().unattributed}&node=orphan`);
      await settleReads(page);
      await expect(page.getByLabel(/^No turn to reach: /)).toBeVisible();
      await page
        .getByRole("region", { name: "Node transcript" })
        .getByRole("article")
        .filter({ hasText: "Redirection deferred to the next dispatch" })
        .click();
      await expect(
        page.getByRole("region", { name: "Timeline item detail" }),
      ).toContainText("Why it was not delivered");
    },
  },
  {
    name: "11-project-list",
    title: "Projects and their runs in one sidebar",
    open: async (page) => {
      await visit(page, `/?run=${runs().live}`);
      await settleReads(page);
      // On a phone the list is a drawer, shown open here.
      if ((page.viewportSize()?.width ?? 0) <= 640) {
        await page.getByRole("button", { name: "Open navigation" }).click();
        await settleReads(page);
      }
      await expect(
        page
          .getByRole("navigation", { name: "Projects" })
          .getByText("Other runs", { exact: true })
          .first(),
      ).toBeVisible();
    },
  },
  {
    name: "11-project-outputs",
    title: "A project's registered outputs and their attestations",
    open: async (page) => {
      corpus = await startFixtureServer("gallery-project-outputs", [
        "--project-centric-corpus",
      ]);
      const { outputs } = z
        .object({ outputs: z.object({ plan: z.string().min(1) }) })
        .parse(corpus.facts);
      await visit(
        page,
        `${corpus.origin}/?project=${encodeURIComponent(outputs.plan)}`,
      );
      await expect(
        page.getByRole("list", { name: "Plan outputs" }),
      ).toBeVisible();
      await settleReads(page);
    },
  },
  {
    name: "12-host",
    title: "Host resources, unwatched runs and host shutdown",
    open: async (page) => {
      await fixHostReading(page);
      await visit(page, "/?page=host");
      await settleReads(page);
      await expect(
        page.getByRole("status", { name: "Host name", exact: true }),
      ).toHaveText(CAPTURE_HOST.name);
      await expect(
        page.getByRole("region", { name: "Free space" }),
      ).toBeVisible();
      await expect(
        page.getByRole("heading", { name: /^Unwatched runs: [0-9]+$/ }),
      ).toBeVisible();
    },
  },
  {
    name: "21-remote",
    title: "Remote: publication, release and each check's evidence",
    open: async (page) => {
      await visit(page, `/?run=${runs().live}&node=remote-open`);
      await settleReads(page);
      await page.getByRole("tab", { name: "Remote", exact: true }).click();
      await expect(
        page.getByRole("table", { name: "Remote checks" }),
      ).toBeVisible();
      await settleReads(page);
    },
  },
  {
    name: "15-recorded-node-collapsed",
    title: "Recorded worker and change request drafter, collapsed",
    open: async (page) => {
      await visit(page, `/?run=${recorded.run_id}&node=${recorded.node}`);
      await page
        .getByRole("region", { name: "Change request drafter", exact: true })
        .waitFor();
      // A gate the node ran reads between the dispatch cards.
      await expect(
        page.getByRole("region", { name: "Node transcript" }),
      ).toContainText("gate-run");
      await expect(
        page.getByRole("region", {
          name: "Change request drafter",
          exact: true,
        }),
      ).toContainText("pr-author");
      await page
        .getByRole("region", { name: "Change request drafter", exact: true })
        .scrollIntoViewIfNeeded();
    },
  },
  {
    name: "16-recorded-node-expanded",
    title: "Recorded worker and change request drafter, expanded",
    open: async (page) => {
      await visit(page, `/?run=${recorded.run_id}&node=${recorded.node}`);
      await page
        .getByRole("region", { name: "Change request drafter", exact: true })
        .waitFor();
      // A gate the node ran reads between the dispatch cards.
      await expect(
        page.getByRole("region", { name: "Node transcript" }),
      ).toContainText("gate-run");
      await expect(
        page.getByRole("region", {
          name: "Change request drafter",
          exact: true,
        }),
      ).toContainText("pr-author");
      await page
        .getByRole("region", { name: "Node timeline", exact: true })
        .getByRole("button", { name: "Expand timeline" })
        .click();
      await page
        .getByRole("region", { name: "Change request drafter", exact: true })
        .scrollIntoViewIfNeeded();
    },
  },
  {
    name: "17-recorded-gate-run",
    title: "Recorded gate-run fields",
    open: async (page) => {
      await visit(page, `/?run=${recorded.run_id}&node=${recorded.node}`);
      await page
        .getByRole("region", { name: "Node transcript" })
        .getByRole("button", { name: "Open gate-run", exact: true })
        .first()
        .click();
      await page
        .getByRole("region", { name: "Timeline item detail" })
        .waitFor();
      await expect(
        page
          .getByRole("region", { name: "Timeline item detail" })
          .getByText("Gate", { exact: true }),
      ).toBeVisible();
      await expect(
        page.getByRole("region", { name: "Timeline item detail" }),
      ).not.toContainText("Still running");
    },
  },
  {
    name: "18-recorded-session-closed",
    title: "Recorded session-closed fields",
    open: async (page) => {
      await visit(page, `/?run=${recorded.run_id}&node=${recorded.node}`);
      // A record of the session's own, in a Session turn of one of its cards.
      // llmlint: ignore-block[e2e_uses_accessible_selectors] a row of a folded turn is out of the accessibility tree until its turn is opened, so it is found by the name the list gives it and opened through its turn's own control.
      const closed = dispatchCards(page, 1)
        .locator("article.transcript-item[aria-label='session-closed']")
        .first();
      // llmlint: ignore-end[e2e_uses_accessible_selectors]
      await revealRow(closed);
      await closed.getByRole("button").click();
      await page
        .getByRole("region", { name: "Timeline item detail" })
        .waitFor();
      await expect(
        page
          .getByRole("region", { name: "Timeline item detail" })
          .getByText("Branch", { exact: true }),
      ).toBeVisible();
      await expect(
        page.getByRole("region", { name: "Timeline item detail" }),
      ).not.toContainText("Still running");
    },
  },
  {
    name: "19-recorded-node-dispatched",
    title: "Recorded node-dispatched fields",
    open: async (page) => {
      await visit(page, `/?run=${recorded.run_id}&node=${recorded.node}`);
      // The record that opened the dispatch, in its card's Session turn.
      // llmlint: ignore-block[e2e_uses_accessible_selectors] a row of a folded turn is out of the accessibility tree until its turn is opened, so it is found by the name the list gives it and opened through its turn's own control.
      const dispatched = page
        .getByRole("region", { name: "Dispatch 1", exact: true })
        .locator("article.transcript-item[aria-label='node-dispatched']")
        .first();
      // llmlint: ignore-end[e2e_uses_accessible_selectors]
      await revealRow(dispatched);
      await dispatched.getByRole("button").click();
      await page
        .getByRole("region", { name: "Timeline item detail" })
        .waitFor();
      await expect(
        page
          .getByRole("region", { name: "Timeline item detail" })
          .getByText("Attempt", { exact: true }),
      ).toBeVisible();
      await expect(
        page.getByRole("region", { name: "Timeline item detail" }),
      ).not.toContainText("Still running");
    },
  },
  {
    name: "20-recorded-overall",
    title:
      "Recorded settled execution and the run's own events, the late completion among them",
    open: async (page) => {
      await visit(page, `/?run=${recorded.run_id}&view=overall`);
      // The run's own records are read when asked for, by the page's own control.
      await loadRunRecords(page);
      await page.getByRole("region", { name: "Run events" }).waitFor();
      await page
        .getByRole("region", { name: "Run events" })
        .scrollIntoViewIfNeeded();
      await expect(
        page
          .getByRole("region", { name: "Run events" })
          .getByRole("button", { name: /completion-requested/ }),
      ).toBeVisible();
    },
  },
  {
    name: "22-node-timeline-crosshair",
    title: "Node timeline: axis markers and the crosshair under the pointer",
    open: async (page) => {
      await visit(page, `/?run=${runs().live}&node=dashboard`);
      await settleReads(page);
      await expect(
        page
          .getByRole("region", { name: "Node timeline" })
          .getByLabel(
            "Timeline plot. Scroll to zoom or drag to select a range.",
          ),
      ).toBeVisible();
    },
    point: (page) =>
      pointAtPlot(page, page.getByRole("region", { name: "Node timeline" })),
  },
  {
    name: "23-overall-timeline-crosshair",
    title: "Overall timeline: axis markers and the crosshair under the pointer",
    open: async (page) => {
      await visit(page, `/?run=${runs().live}&view=overall`);
      await settleReads(page);
      await expect(
        page
          .getByRole("region", { name: "Graph timeline" })
          .getByLabel(
            "Timeline plot. Scroll to zoom or drag to select a range.",
          ),
      ).toBeVisible();
    },
    point: (page) =>
      pointAtPlot(page, page.getByRole("region", { name: "Graph timeline" })),
  },
  {
    name: "38-conversation-item",
    title: "A conversation item, opened at that item in its conversation",
    open: async (page) => {
      await openCorpus(
        page,
        "transcripts-corpus",
        "/?run=dag-ui-transcripts&node=narrated",
      );
      await settleReads(page);
      await page
        .getByRole("region", { name: "Node transcript" })
        .getByRole("button", { name: /^Open You.ve hit your weekly limit/u })
        .first()
        .click({ position: { x: 24, y: 8 } });
      await expect(
        page
          .getByRole("region", { name: "Timeline item detail" })
          .getByRole("group", { name: "Agent message" })
          .filter({ hasText: "weekly limit" }),
      ).toHaveAttribute("aria-current", "true");
    },
  },
  {
    name: "39-refusal-rows",
    title: "Refused edits as rows of the run's event list",
    open: async (page) => {
      const events = await openRefusals(page);
      await events
        .getByRole("article", { name: / · by monitor$/u })
        .first()
        .scrollIntoViewIfNeeded();
    },
  },
  {
    name: "40-refusal-detail",
    title: "A refused edit's detail, its complete refusal read whole",
    open: async (page) => {
      const events = await openRefusals(page);
      await events
        .getByRole("article", { name: /^amend of node 'review': / })
        .getByRole("button")
        .click();
      const detail = page.getByRole("region", {
        name: "Timeline item detail",
      });
      await expect(
        detail.getByRole("figure", { name: "Complete refusal" }),
      ).toBeVisible();
      await restScrollbars(page, detail);
    },
  },
  {
    name: "41-sealed-graph",
    title: "Nodes sealed in a confidentiality domain, on the graph",
    open: async (page) => {
      await delayGraphMeasurements(page);
      await openSealed(page, `/?run=${SEALED_RUN}&view=graph`);
      await expect(
        page
          .getByRole("article", { name: `${SEALED_NODE}: done` })
          .getByRole("img", { name: "Sealed in" }),
      ).toBeVisible();
    },
  },
  {
    name: "42-sealed-node-timeline",
    title: "A sealed node's timeline, by kind and shape",
    open: async (page) => {
      await openSealed(page, `/?run=${SEALED_RUN}&node=${SEALED_NODE}`);
      await expect(
        page.getByRole("region", { name: "Node transcript" }).getByRole("note"),
      ).toBeVisible();
    },
  },
  {
    name: "43-sealed-drawer",
    title: "A sealed node's drawer, asking for its domain's key",
    open: async (page) => {
      await openSealedDrawer(page, false);
      await expect(
        page.getByRole("button", { name: "Unlock and remember" }),
      ).toBeVisible();
    },
  },
  {
    name: "44-sealed-drawer-unlocked",
    title: "A sealed node's drawer, unlocked with the key this browser holds",
    open: async (page) => {
      await openSealedDrawer(page, true);
      await expect(
        page.getByRole("list", { name: "Unsealed conversation" }),
      ).toBeVisible();
    },
  },
  {
    name: "45-node-skills",
    title:
      "A node's Task tab: its skills, linked as its second dispatch received them",
    open: async (page) => {
      await openCorpus(
        page,
        "skill-links-corpus",
        "/?run=dag-ui-skill-links&node=retried&tab=task",
      );
      await expect(
        page
          .getByRole("list", { name: "Skills" })
          .getByRole("link", { name: "release-notes" }),
      ).toBeVisible();
      await settleReads(page);
    },
  },
  {
    name: "24-held-graph",
    title: "Graph view: finished work held for releases",
    open: async (page) => {
      await delayGraphMeasurements(page);
      await visit(page, `/?run=${runs().awaiting}&view=graph`);
      await settleReads(page);
      await expect(
        graphNodes(page, "complete-but-held").getByText(/^awaits /),
      ).toBeVisible();
      await expect(
        graphNodes(page, "complete-but-draft").getByText(/^awaits /),
      ).toBeVisible();
    },
  },
  {
    name: "25-held-node",
    title: "Node view: a draft node naming every release it awaits",
    open: async (page) => {
      await visit(
        page,
        `/?run=${runs().awaiting}&node=${fixture().awaiting.draft}`,
      );
      await settleReads(page);
      await expect(
        page.getByRole("region", { name: "Awaited releases" }),
      ).toBeVisible();
    },
  },
  {
    name: "26-action-items",
    title: "Action items: long realistic cards grouped by priority",
    open: async (page) => {
      const list = await openActionItems(page, "realistic");
      await expect(list.getByRole("article")).toHaveCount(6);
    },
  },
  {
    name: "27-action-items-filters",
    title: "Action items: grouped by kind with the filters showing",
    open: async (page) => {
      const list = await openActionItems(page, "realistic");
      // A phone folds these behind one button; shown open here.
      const folded = page.getByRole("button", { name: /^Filters/u });
      if (await folded.isVisible()) await folded.click();
      await page
        .getByRole("combobox", { name: "Group by" })
        .selectOption("kind");
      await expect(
        list.getByRole("heading", { name: /^Question/u }),
      ).toBeVisible();
    },
  },
  {
    name: "28-action-items-detail",
    title: "Action items: an item's detail with its whole body",
    open: async (page) => {
      await openActionItems(page, "realistic");
      await page
        .getByRole("button", { name: /^Details: / })
        .first()
        .click();
      await expect(
        page.getByRole("complementary", { name: "Action item detail" }),
      ).toBeVisible();
    },
  },
  {
    name: "29-action-items-dismissed",
    title: "Action items: the toast after Dismiss",
    open: async (page) => {
      const list = await openActionItems(page, "realistic");
      await page
        .getByRole("button", { name: /^Dismiss: / })
        .first()
        .click();
      await expect(list.getByRole("article")).toHaveCount(5);
      await expect(
        resultToast(page).getByRole("button", { name: "Restore", exact: true }),
      ).toBeEnabled();
      await expect(resultToast(page)).toHaveAttribute("data-tone", "success");
    },
    point: holdToast,
  },
  {
    name: "30-action-items-comment",
    title: "Action items: the toast after Complete, taking a comment",
    open: async (page) => {
      await openActionItems(page, "realistic");
      await page
        .getByRole("button", { name: /^Complete: / })
        .first()
        .click();
      const toast = resultToast(page);
      await expect(
        toast.getByRole("button", { name: "Reopen", exact: true }),
      ).toBeEnabled();
      await toast.getByRole("button", { name: "Add comment" }).click();
      await toast.getByRole("textbox").fill("Reviewed with the release owner.");
    },
    point: holdToast,
  },
  {
    name: "31-action-items-refused",
    title: "Action items: a refused review, its reason and its replacement",
    open: async (page) => {
      const list = await openActionItems(page, "gallery-states");
      await page
        .getByRole("button", { name: "Complete: Review the dashboard layout" })
        .click();
      await expect(resultToast(page)).toHaveAttribute("data-tone", "failure");
      await expect(resultToast(page)).toContainText(
        "Re-read the current document",
      );
      // The refused card comes back before the read that replaces it lands, so two
      // share this title for a moment: one is the page having settled.
      await expect(
        list.getByRole("article", { name: "Review the dashboard layout" }),
      ).toHaveCount(1);
    },
    point: holdToast,
  },
  {
    name: "32-action-items-reopen-unavailable",
    title: "Action items: Reopen unavailable, with the reason open",
    open: async (page) => {
      await openActionItems(page, "gallery-states");
      await page
        .getByRole("button", {
          name: "Complete: Approve the final release notes",
        })
        .click();
      const toast = resultToast(page);
      await toast
        .getByRole("button", { name: "Why Reopen is unavailable" })
        .click();
      await expect(toast.getByRole("tooltip")).toBeVisible();
    },
    point: holdToast,
  },
  {
    name: "34-action-items-history",
    title:
      "Action items: an item's history, the user's rulings and the manager's",
    open: async (page) => {
      const list = await openActionItems(page, "provenance-gallery");
      const folded = page.getByRole("button", { name: /^Filters/u });
      if (await folded.isVisible()) await folded.click();
      await page
        .getByRole("group", { name: "Filter action items" })
        .getByLabel("State", { exact: true })
        .selectOption("completed");
      if (await folded.isVisible()) await folded.click();
      await expect(list.getByRole("article")).toHaveCount(1);
      await page
        .getByRole("button", { name: "Details: File the flaky-runner report" })
        .click();
      const history = page
        .getByRole("complementary", { name: "Action item detail" })
        .getByRole("region", { name: "History" });
      await expect(history.getByText(/^Note by you · /u)).toBeVisible();
      await history.scrollIntoViewIfNeeded();
      await settleReads(page);
    },
  },
  {
    name: "35-action-items-dismissed-reason",
    title: "Action items: a dismissed item with the reason saved with it",
    open: async (page) => {
      const list = await openActionItems(page, "realistic");
      await page
        .getByRole("button", { name: /^Dismiss: / })
        .first()
        .click();
      const toast = resultToast(page);
      await toast.getByRole("button", { name: "Add reason" }).click();
      await toast
        .getByRole("textbox", { name: "Reason" })
        .fill("Duplicate of the release-notes review; tracked there.");
      await toast.getByRole("button", { name: "Send" }).click();
      await expect(toast).toContainText("Reason saved");
      await toast.getByRole("button", { name: "Close" }).click();
      const folded = page.getByRole("button", { name: /^Filters/u });
      if (await folded.isVisible()) await folded.click();
      await page
        .getByRole("group", { name: "Filter action items" })
        .getByLabel("State", { exact: true })
        .selectOption("dismissed");
      if (await folded.isVisible()) await folded.click();
      await expect(list.getByRole("article")).toHaveCount(1);
      await expect(list.getByRole("article")).toContainText(
        "Reason: Duplicate of the release-notes review",
      );
    },
  },
  {
    name: "36-action-items-expired",
    title:
      "Action items: items the engine expired, under State: Expired, each with why",
    open: async (page) => {
      const list = await openActionItems(page, "expiry-gallery");
      const folded = page.getByRole("button", { name: /^Filters/u });
      if (await folded.isVisible()) await folded.click();
      await page
        .getByRole("group", { name: "Filter action items" })
        .getByLabel("State", { exact: true })
        .selectOption("expired");
      if (await folded.isVisible()) await folded.click();
      await expect(list.getByRole("article")).toHaveCount(2);
      await expect(list.getByText(/^The disk has space again/u)).toBeVisible();
      await settleReads(page);
    },
  },
  {
    name: "37-action-items-failing-check",
    title:
      "Action items: an open item whose expiry check is failing, and one that expires at a time",
    open: async (page) => {
      const list = await openActionItems(page, "expiry-gallery");
      await expect(list.getByRole("article")).toHaveCount(2);
      await expect(
        list.getByText(/^Check failed: the check exited with status 1/u),
      ).toBeVisible();
      await expect(list.getByText(/^Expires at /u)).toBeVisible();
    },
  },
  {
    name: "46-budget-cards",
    title: "Graph view: what each node's change did to budgets",
    open: async (page) => {
      await delayGraphMeasurements(page);
      await openBudgets(page, `/?run=${RUN}&view=graph`);
      await expect(
        page.getByRole("article", { name: /^lands: /u }),
      ).toContainText("3 worse");
    },
  },
  {
    name: "47-budget-overall",
    title: "Overall view: what the run did to budgets, the largest first",
    open: async (page) => {
      await openBudgets(page, `/?run=${RUN}&view=overall`);
      await expect(
        page
          .getByRole("list", { name: "Budgets this run changed" })
          .getByRole("listitem"),
      ).toHaveCount(3);
    },
  },
  {
    name: "48-budget-node-tab",
    title: "A node's Budgets tab: each value drawn against its baseline",
    open: async (page) => {
      await openBudgets(page, `/?run=${RUN}&node=lands&tab=budgets`);
      await expect(
        page
          .getByRole("list", { name: "Budgets this node changed" })
          .getByRole("listitem")
          .first(),
      ).toBeVisible();
    },
  },
  {
    name: "49-budgets-page",
    title: "Budgets page: the history of every repository the runs changed",
    open: async (page) => {
      await openBudgets(page, "/budgets");
      await expect(
        page
          .getByRole("region", { name: /Open regressions/u })
          .getByRole("listitem")
          .first(),
      ).toBeVisible();
    },
  },
  {
    name: "50-llmlint-session",
    title: "An llmlint session: what it decided, above its transcript",
    open: async (page) => {
      await openLlmlint(
        page,
        ({ historyId }) =>
          `/?run=${LINT_RUN}&node=${LINT_NODE}&event=harness.${historyId}`,
      );
      await expect(resultOf(page).getByText("5 of 12 failed")).toBeVisible();
      await expect(transcriptOf(page)).toBeVisible();
    },
  },
  {
    name: "51-llmlint-run",
    title: "Rules page: one llmlint run, its failures beside its diff",
    open: async (page) => {
      await openLlmlint(
        page,
        () => "/rules#/runs/20261227T193756Z-1620553b-ea56350c5223006583a2cad5",
      );
      const run = rulesPage(page).getByRole("article", { name: "Run" });
      await expect(run.getByText("5 of 12 failed")).toBeVisible();
      await expect(run.getByRole("region", { name: "Diff" })).toContainText(
        "step 24 of the payment",
      );
    },
  },
  {
    name: "52-file-change-rows",
    title: "File changes among a step's events",
    open: async (page) => {
      await openFileChanges(page);
    },
  },
  {
    name: "53-file-change-diff",
    title: "One file change opened: what ran meanwhile, and its diff",
    open: async (page) => {
      const turn = await openFileChanges(page);
      await turn.getByRole("button", { name: /card-field\.ts/u }).click();
      const change = page.getByRole("region", {
        name: "File change",
        exact: true,
      });
      await expect(
        change.getByRole("region", {
          name: "src/payment/card-field.ts",
          exact: true,
        }),
      ).toContainText("Card number");
      await restScrollbars(
        page,
        page.getByRole("region", { name: "Timeline item detail" }),
      );
    },
  },
];

/**
 * One line of screencomp's index, recorded as each shot is taken.
 *
 * Accumulated rather than derived from the two declarations at the end of the run, so
 * that the index describes what this invocation actually photographed: `--grep` is a
 * documented way to capture one width, and an index that named the other four would
 * reference images nobody wrote. A shot a test never reached is simply absent, which
 * `screencomp classify` reports as a removal against the committed baseline and the
 * strict gate refuses — which is the right answer for a capture that stopped part way.
 */
interface Shot {
  readonly name: string;
  readonly toggles: Readonly<Record<string, string>>;
  readonly hash: string;
  readonly image: string;
}

const captured: Shot[] = [];

for (const size of VIEWPORTS) {
  test.describe(`at ${size.name}`, () => {
    test.use({ viewport: { width: size.width, height: size.height } });

    test.beforeEach(async ({ page }) => {
      await freezeClock(page);
    });

    test.afterEach(async () => {
      await actionItems?.stop();
      actionItems = undefined;
      await corpus?.stop();
      corpus = undefined;
    });

    for (const surface of SURFACES) {
      test(`captures ${surface.title}`, async ({ page }) => {
        await surface.open(page);
        await parkPointer(page);
        await surface.point?.(page);
        await settle(page);
        const image = fileName(surface, size);
        // The viewport, not the full page, and they are the same picture: the shell
        // is exactly one viewport tall and every region inside it scrolls on its own,
        // which `dag-ui-navigation.spec.ts` asserts of every journey. Asking for the
        // full page therefore captures the same rectangle through Chromium's
        // beyond-the-viewport path, which re-lays out the scrollbar gutter and left a
        // pixel of the right edge landing differently between two runs of one build.
        await page.screenshot({
          path: join(gallery, image),
          animations: "disabled",
        });
        captured.push({
          name: surface.name,
          toggles: { [VIEWPORT_TOGGLE]: size.name },
          hash: createHash("sha256")
            .update(readFileSync(join(gallery, image)))
            .digest("hex"),
          image,
        });
      });
    }
  });
}

/**
 * The index screencomp reads this capture through, written once every image exists.
 *
 * `captures.json` is screencomp's contract rather than this tier's: `{schema, shots}`,
 * where each shot names the screen, the toggle values that variant was captured at,
 * the SHA-256 of the image, and the image's path relative to this directory. Authored
 * here rather than by `screencomp index`, because the capture runs inside a browser
 * container that carries no host tools and installing the CLI into it to hash files
 * this process just wrote would be the longer way round to the same bytes.
 *
 * Sorted by image name rather than left in the order the tests ran, because this file
 * is part of what two runs of one build have to agree on byte for byte.
 */
test.afterAll(() => {
  const shots = [...captured].sort((one, other) =>
    one.image.localeCompare(other.image),
  );
  writeFileSync(
    join(gallery, "captures.json"),
    `${JSON.stringify({ schema: 1, shots }, null, 2)}\n`,
    "utf8",
  );
  process.stdout.write(
    `dag-ui screens: ${shots.length} shots indexed in ${gallery}/captures.json\n`,
  );
});
