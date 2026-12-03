/**
 * `telemetry/drawer-open/*.json`, declared once: the main-thread time one opening
 * of panels' worker conversation cost the page, from the click on its span to its
 * transcript being rendered, which `dag-ui-conversation-focus.spec.ts` records on
 * every run and `drawer-open-budget.mjs` reads for `dag-ui-drawer-open-thread-ms`.
 * Producer and consumer parse through the one schema here.
 *
 * One file per opening, named for the journey and viewport that made it, so a
 * journey retried in a fresh worker replaces its own figure rather than adding a
 * second, and the openings of one run are the files there.
 */

import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Page } from "@playwright/test";
import { z } from "zod";

/** Where the openings are recorded, beside the other telemetry of this project. */
export const DRAWER_OPEN_DIR = join(
  import.meta.dirname,
  "telemetry",
  "drawer-open",
);

/** The openings one whole run of the conversation-focus journeys records. */
export const DRAWER_OPENINGS = [
  "open-in-place-1440x900",
  "open-in-place-390x844",
  "close-from-inside-1440x900",
  "close-from-inside-390x844",
] as const;

const ms = z.number().finite().nonnegative();

/**
 * One opening's cost, in milliseconds of the page's main thread, as Chromium's
 * own counters (`Performance.getMetrics`) moved between the click and the render.
 * `thread_ms` is the figure; the rest is where it went.
 */
export const drawerOpenSchema = z.object({
  opening: z.enum(DRAWER_OPENINGS),
  /** When the opening was measured: a figure left from an earlier run says so. */
  recorded_at: z.iso.datetime(),
  /** The main thread's CPU time (`ThreadTime`). */
  thread_ms: ms,
  /** Wall-clock time from the click to the render being seen. */
  wall_ms: ms,
  /** Script: React's render and commit, the reads' parsing, and the packages'. */
  script_ms: ms,
  /** Layout, forced by a measurement or done for a frame. */
  layout_ms: ms,
  /** Style recalculation. */
  style_ms: ms,
  /** Every other task's time: parsing HTML, painting, garbage collection. */
  other_ms: ms,
  layouts: z.number().int().nonnegative(),
  style_recalcs: z.number().int().nonnegative(),
});
export type DrawerOpen = z.infer<typeof drawerOpenSchema>;

const COUNTERS = {
  thread_ms: "ThreadTime",
  script_ms: "ScriptDuration",
  layout_ms: "LayoutDuration",
  style_ms: "RecalcStyleDuration",
  other_ms: "TaskOtherDuration",
  layouts: "LayoutCount",
  style_recalcs: "RecalcStyleCount",
} as const;

type Counted = Record<keyof typeof COUNTERS, number>;

const metricsSchema = z.object({
  metrics: z.array(z.object({ name: z.string(), value: z.number() })),
});

/**
 * Start counting the page's main-thread time; the returned function stops, and
 * answers what the opening cost since.
 */
export async function startDrawerOpen(
  page: Page,
  opening: DrawerOpen["opening"],
): Promise<() => Promise<DrawerOpen>> {
  const session = await page.context().newCDPSession(page);
  await session.send("Performance.enable");
  const read = async (): Promise<Counted> => {
    const { metrics } = metricsSchema.parse(
      await session.send("Performance.getMetrics"),
    );
    const named = new Map(metrics.map(({ name, value }) => [name, value]));
    const each = (counter: string): number => {
      const value = named.get(counter);
      if (value === undefined)
        throw new Error(`Chromium reported no ${counter} metric`);
      return value;
    };
    return {
      thread_ms: each(COUNTERS.thread_ms) * 1000,
      script_ms: each(COUNTERS.script_ms) * 1000,
      layout_ms: each(COUNTERS.layout_ms) * 1000,
      style_ms: each(COUNTERS.style_ms) * 1000,
      other_ms: each(COUNTERS.other_ms) * 1000,
      layouts: each(COUNTERS.layouts),
      style_recalcs: each(COUNTERS.style_recalcs),
    };
  };
  const before = await read();
  const started = performance.now();
  return async () => {
    const after = await read();
    const wall_ms = performance.now() - started;
    await session.detach();
    const spent = (name: keyof Counted): number =>
      Math.max(0, after[name] - before[name]);
    return drawerOpenSchema.parse({
      opening,
      recorded_at: new Date().toISOString(),
      wall_ms,
      thread_ms: spent("thread_ms"),
      script_ms: spent("script_ms"),
      layout_ms: spent("layout_ms"),
      style_ms: spent("style_ms"),
      other_ms: spent("other_ms"),
      layouts: spent("layouts"),
      style_recalcs: spent("style_recalcs"),
    });
  };
}

/** Record one opening's cost where `drawer-open-budget.mjs` reads it. */
export function recordDrawerOpen(cost: DrawerOpen): void {
  mkdirSync(DRAWER_OPEN_DIR, { recursive: true });
  writeFileSync(
    join(DRAWER_OPEN_DIR, `${cost.opening}.json`),
    `${JSON.stringify(drawerOpenSchema.parse(cost), null, 2)}\n`,
  );
}
