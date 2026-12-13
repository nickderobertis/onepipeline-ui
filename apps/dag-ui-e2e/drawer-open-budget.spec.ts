/**
 * The drawer-open budget's runner, driven the way `dag-ui-e2e:budgets` drives
 * it: through the real `onebudgetspec check`, over a budgets file and openings
 * of the shape the conversation-focus journeys record (`drawer-open.ts`). It
 * reports the median opening's main-thread time with each opening and each
 * phase beside it, and refuses a run that lacks an opening or recorded one
 * malformed rather than reading it as an opening that cost nothing. No browser
 * is opened.
 */

import { spawnSync } from "node:child_process";
import {
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { expect, test } from "@playwright/test";
import { z } from "zod";
import { DRAWER_OPENINGS, type DrawerOpen } from "./drawer-open";

const REPO = resolve(import.meta.dirname, "../..");
const RUNNER = join(import.meta.dirname, "drawer-open-budget.mjs");
const CHECK = join(REPO, "node_modules/.bin/onebudgetspec");

/** One opening whose times are `thread` scaled; its counts are fixed. */
function opening(name: DrawerOpen["opening"], thread: number): DrawerOpen {
  return {
    opening: name,
    recorded_at: "2026-12-02T00:00:00.000Z",
    thread_ms: thread,
    wall_ms: thread * 2,
    script_ms: thread / 2,
    layout_ms: thread / 10,
    style_ms: thread / 5,
    other_ms: thread / 4,
    layouts: 12,
    style_recalcs: 40,
  };
}

/** A whole run's openings, 800 to 2000 ms of thread time. */
function run(): Record<string, unknown> {
  return Object.fromEntries(
    DRAWER_OPENINGS.map((name, at) => [name, opening(name, 400 * (at + 2))]),
  );
}

const resultSchema = z.object({
  results: z.array(
    z.object({
      id: z.string(),
      verdict: z.string(),
      actual: z.number().nullable().optional(),
      detail: z.string().nullable().optional(),
    }),
  ),
});

/** Check the budget over `openings`, written as the journeys write them. */
function check(openings: Record<string, unknown>, threshold = 1600) {
  const dir = mkdtempSync(join(tmpdir(), "dag-ui-e2e-drawer-open-"));
  try {
    const recorded = join(dir, "drawer-open");
    mkdirSync(recorded);
    for (const [name, figures] of Object.entries(openings))
      writeFileSync(join(recorded, `${name}.json`), JSON.stringify(figures));
    const file = join(dir, "budgets.yaml");
    writeFileSync(
      file,
      `schema_version: 1
budgets:
  - id: runner-drawer-open
    description: The runner over a fixture.
    measure: reported
    command: [node, ${JSON.stringify(RUNNER)}, --telemetry, ${JSON.stringify(recorded)}]
    unit: ms
    direction: max
    threshold: ${threshold}
`,
    );
    const answer = spawnSync(CHECK, ["check", file, "--output", "json"], {
      encoding: "utf8",
    });
    const [result] = resultSchema.parse(JSON.parse(answer.stdout)).results;
    if (result === undefined) throw new Error(answer.stderr);
    return result;
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

test("the median opening's main-thread time is the figure, each opening and phase its breakdown", () => {
  // 800, 1200, 1600 and 2000 ms: the median is the middle two's mean.
  const within = check(run());
  expect(within.verdict).toBe("within");
  expect(within.actual).toBe(1400);
  const detail = z
    .object({
      openings: z.record(z.string(), z.object({ thread_ms: z.number() })),
      median_by_phase: z.record(z.string(), z.number()),
    })
    .parse(JSON.parse(within.detail ?? "null"));
  expect(Object.keys(detail.openings).sort()).toEqual(
    [...DRAWER_OPENINGS].sort(),
  );
  expect(detail.openings["close-from-inside-390x844"]?.thread_ms).toBe(2000);
  expect(detail.median_by_phase).toStrictEqual({
    script_ms: 700,
    layout_ms: 140,
    style_ms: 280,
    other_ms: 350,
    wall_ms: 2800,
  });
  expect(check(run(), 1300).verdict).toBe("over");
});

test("a run missing an opening, or recording one malformed, is refused", () => {
  const missing = run();
  delete missing["open-in-place-390x844"];
  const negative = {
    ...run(),
    "close-from-inside-1440x900": opening("close-from-inside-1440x900", -1),
  };
  // Recorded before the journeys stamped when, or under another opening's name.
  const undated: Record<string, unknown> = run();
  const without: Partial<DrawerOpen> = opening("open-in-place-1440x900", 900);
  delete without.recorded_at;
  undated["open-in-place-1440x900"] = without;
  const misnamed = {
    ...run(),
    "open-in-place-1440x900": opening("open-in-place-390x844", 900),
  };
  for (const openings of [missing, negative, undated, misnamed, {}])
    expect(check(openings).verdict).toBe("error");
});

test("the journeys' tier declares every opening it records as its output, so a replayed tier still has them", () => {
  const project = z
    .object({
      targets: z.object({ test: z.object({ outputs: z.array(z.string()) }) }),
    })
    .parse(
      JSON.parse(
        readFileSync(join(import.meta.dirname, "project.json"), "utf8"),
      ),
    );
  expect(
    project.targets.test.outputs
      .filter((path) => path.startsWith("{projectRoot}/telemetry/drawer-open/"))
      .sort(),
  ).toEqual(
    DRAWER_OPENINGS.map(
      (name) => `{projectRoot}/telemetry/drawer-open/${name}.json`,
    ).sort(),
  );
});

test("a runner not told where the openings are is a usage error", () => {
  const answer = spawnSync(process.execPath, [RUNNER], { encoding: "utf8" });
  expect(answer.status).toBe(2);
  expect(answer.stderr).toContain("--telemetry is required");
});
