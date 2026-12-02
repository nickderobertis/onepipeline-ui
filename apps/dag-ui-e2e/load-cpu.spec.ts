/**
 * The load harness's CPU accounting, held to CPU of a known size: a process
 * that burns its own and starts a child that burns more is counted for both,
 * a process tree's figure only grows, and a process that is not there is
 * refused rather than read as one that used nothing. No browser is opened.
 */

import { spawn } from "node:child_process";
import { once } from "node:events";
import { createInterface } from "node:readline";
import { expect, test } from "@playwright/test";
import { treeCpuSeconds } from "./load/cpu";
import { VARIANTS } from "./load/telemetry";

/**
 * Busy-loop until the process has used `ms` of CPU. Counted in CPU rather than
 * wall clock, so a host other work is contending for still burns the whole of it.
 */
const burn = (ms: number) =>
  `const from = process.cpuUsage();
   for (;;) {
     const used = process.cpuUsage(from);
     if (used.user + used.system >= ${ms * 1_000}) break;
   }`;

test("a tree's CPU counts the process and its descendants, live and reaped", async () => {
  // The parent burns a second, then starts a child that burns a second while
  // the parent waits on it, says so once it has reaped it, then lingers until it
  // is stopped so the tree can be read however long the host took to schedule
  // the burning.
  const parent = spawn(
    process.execPath,
    [
      "-e",
      `${burn(1_000)};
     const { spawnSync } = require("node:child_process");
     spawnSync(process.execPath, ["-e", ${JSON.stringify(burn(1_000))}]);
     process.stdout.write("reaped\\n");
     setInterval(() => {}, 60_000);`,
    ],
    { stdio: ["ignore", "pipe", "inherit"] },
  );
  try {
    const pid = parent.pid ?? 0;
    const first = treeCpuSeconds(pid);
    // Read once the burning is done rather than within a wall-clock window: the
    // burn is counted in CPU, which a contended host hands out at its own pace.
    const [said] = await once(
      createInterface({ input: parent.stdout }),
      "line",
    );
    expect(said).toBe("reaped");
    // Two seconds of CPU between them, the second second in a child the
    // parent has reaped by the time it lingers.
    expect(
      treeCpuSeconds(pid),
      "the tree's CPU is what it burned",
    ).toBeGreaterThan(1.6);
    expect(treeCpuSeconds(pid)).toBeGreaterThanOrEqual(first);
    // And not much more than it burned: nothing outside the tree is counted.
    expect(treeCpuSeconds(pid)).toBeLessThan(4);
  } finally {
    parent.kill("SIGTERM");
  }
});

test("a process that is not there is refused, never read as idle", () => {
  expect(() => treeCpuSeconds(0)).toThrow("no process to account for");
  expect(() => treeCpuSeconds(2 ** 30)).toThrow();
});

test("the CPU budget reads the Action items variants, at one tab and at two", () => {
  // The budget's `cpu` metric reads these by kind: a variant renamed or dropped
  // here stops the budget reading Action items at all.
  expect(
    VARIANTS.filter((variant) => variant.kind === "action-items").map(
      ({ name, tabs }) => [name, tabs],
    ),
  ).toStrictEqual([
    ["action-items", 1],
    ["action-items-2-tabs", 2],
  ]);
});
