// MOCK (spike-visual, confidentiality domains): throwaway captures of a run with one
// node sealed in the domain `phi`, for the design document. Nothing lands from this.
// Re-capture with:
//   SHOTS_OUT=shots/local/sealed just dag-ui-screens sealed.screens.spec.ts
import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { expect, type Page, test } from "@playwright/test";
import { CAPTURE_INSTANT_MS } from "./capture-clock";
import { delayGraphMeasurements } from "./delayed-graph-measurements";
import { type FixtureServer, startFixtureServer } from "./fixture-server";

const out = resolve(import.meta.dirname, "../..", process.env.SHOTS_OUT ?? "");
mkdirSync(out, { recursive: true });

const RUN = "dag-ui-sealed";
const NODE = "phi-reconcile";
const VIEWPORT = { name: "1440x900", width: 1440, height: 900 };

let server: FixtureServer | undefined;

async function settle(page: Page): Promise<void> {
  await page.waitForFunction(
    () => {
      const held = window as unknown as { __p?: string; __q?: number };
      const print = document.body.innerHTML;
      if (held.__p === print) held.__q = (held.__q ?? 0) + 1;
      else {
        held.__p = print;
        held.__q = 0;
      }
      return (held.__q ?? 0) >= 4;
    },
    undefined,
    { polling: 250 },
  );
}

async function still(page: Page): Promise<void> {
  await page.addStyleTag({
    content: `*, *::before, *::after { animation-duration: 0s !important; animation-delay: 0s !important; transition: none !important; scroll-behavior: auto !important; }`,
  });
  await page.evaluate(() => {
    for (const animation of document.getAnimations()) {
      if (
        animation.effect?.getTiming().iterations === Number.POSITIVE_INFINITY
      ) {
        animation.currentTime = 0;
        animation.pause();
      } else animation.finish();
    }
  });
}

async function open(page: Page, path: string): Promise<void> {
  server = await startFixtureServer("sealed", ["--sealed-corpus"]);
  await page.goto(`${server.origin}${path}`);
  await expect(page.locator("[data-first-screen]")).toHaveCount(0);
  await settle(page);
}

async function openDrawer(page: Page): Promise<void> {
  await open(page, `/?run=${RUN}&node=${NODE}`);
  await page
    .getByRole("region", { name: "Node transcript" })
    .getByRole("button", { name: "Open Worker turn 1" })
    .first()
    .click();
  await expect(
    page.getByRole("complementary", { name: "Item detail panel" }),
  ).toBeVisible();
}

const SHOTS: readonly {
  name: string;
  go: (page: Page) => Promise<void>;
}[] = [
  {
    name: "sealed-graph",
    go: async (page) => {
      await delayGraphMeasurements(page);
      await open(page, `/?run=${RUN}&view=graph`);
    },
  },
  {
    name: "sealed-node-timeline",
    go: (page) => open(page, `/?run=${RUN}&node=${NODE}`),
  },
  { name: "sealed-drawer", go: openDrawer },
  {
    name: "sealed-drawer-unlocked",
    go: async (page) => {
      await openDrawer(page);
      const key = page.getByRole("textbox", { name: "Domain key for phi" });
      // On the base there is no lock to open: the drawer already shows everything.
      if ((await key.count()) === 0) return;
      await key.fill("AGE-SECRET-KEY-1PHIDOMAINKEYEXAMPLE0000000000000000000");
      await page.getByRole("button", { name: "Unlock phi" }).click();
      await expect(
        page
          .getByRole("complementary", { name: "Item detail panel" })
          .getByRole("article", { name: /^Turn / })
          .first(),
      ).toBeVisible();
    },
  },
];

test.use({ viewport: { width: VIEWPORT.width, height: VIEWPORT.height } });

test.beforeEach(async ({ page }) => {
  await page.clock.setFixedTime(CAPTURE_INSTANT_MS);
});

test.afterEach(async () => {
  await server?.stop();
  server = undefined;
});

for (const shot of SHOTS) {
  test(`captures ${shot.name}`, async ({ page }) => {
    await shot.go(page);
    await page.mouse.move(0, 0);
    await settle(page);
    await still(page);
    await settle(page);
    await page.screenshot({
      path: join(out, `${shot.name}-${VIEWPORT.name}.png`),
      animations: "disabled",
    });
    writeFileSync(
      join(out, `${shot.name}-${VIEWPORT.name}.aria.yaml`),
      await page.locator("body").ariaSnapshot(),
    );
  });
}
