import { type ChildProcess, execFileSync, spawn } from "node:child_process";
import { join } from "node:path";
import { expect, type Page, test } from "@playwright/test";
import { z } from "zod";
import {
  exited,
  type FixtureServer,
  startFixtureServer,
} from "./fixture-server";

/**
 * The run's state badge follows its driver as the engine reads it, with the page
 * left open: running, parked once its journal has been quiet past the park
 * threshold, running again on the next write, and dead once the driver's process
 * has ended — each reaching the badge through the streamed run detail, with no
 * Refresh, no reload and no second read of the run's status.
 *
 * Its corpus is its own (`runs.mjs`'s run-state corpus): one run launched on this
 * host by a process this journey started, which the engine proves by its pid and
 * start token, so ending that process is the driver dying. The server is told a
 * park threshold of seconds rather than the engine's half hour, which is the one
 * thing about the reading this journey changes.
 */

const factsSchema = z.object({ run: z.string().min(1), node: z.string() });

/** Seconds of quiet the server's engine reads as a parked driver. */
const PARKED_AFTER_SECONDS = 8;

let driver: ChildProcess | undefined;
let server: FixtureServer | undefined;

test.afterEach(async () => {
  await server?.stop();
  server = undefined;
  // The one process this journey may signal: the driver it started itself.
  if (driver !== undefined && driver.exitCode === null) {
    const ended = exited(driver);
    driver.kill();
    await ended;
  }
  driver = undefined;
});

/** Append the worker's next record, as the driver's member writes it. */
function driverWrites(workspace: string): void {
  execFileSync(process.execPath, [
    join(import.meta.dirname, "fixtures/serve-fixture.mjs"),
    "--workspace",
    workspace,
    "--record-driver-write",
  ]);
}

/** The header's run state: its group, and the icon that carries the word. */
function badge(page: Page) {
  const group = page
    .getByRole("region", { name: "Run header", exact: true })
    .getByRole("group", { name: "Run state", exact: true });
  return { group, icon: group.getByRole("img") };
}

test("the run state badge follows the driver as it parks, resumes and dies, with nothing reread", async ({
  page,
}) => {
  // The engine proves a driver by the start token Linux keeps for its pid; there
  // is no such record to write for a process on another platform.
  test.skip(
    process.platform !== "linux",
    "a driver's start token is read from /proc",
  );
  test.setTimeout(90_000);
  driver = spawn("sleep", ["300"], { stdio: "ignore" });
  const pid = driver.pid;
  if (pid === undefined) throw new Error("sleep did not start");
  server = await startFixtureServer(
    "run-state",
    ["--run-state-corpus", "--live-driver-pid", String(pid)],
    { ONEPIPELINE_PARKED_AFTER_SECONDS: String(PARKED_AFTER_SECONDS) },
  );
  const { run } = factsSchema.parse(server.facts);
  const statusReads: string[] = [];
  page.on("request", (request) => {
    if (request.url().includes(`/api/v2/runs/${run}/status`))
      statusReads.push(request.url());
  });
  let loads = 0;
  page.on("framenavigated", (frame) => {
    if (frame === page.mainFrame()) loads += 1;
  });

  // Written just now, so the driver is at work when the page opens.
  driverWrites(server.workspace);
  await page.goto(`${server.origin}/?run=${run}&view=overall`);
  const { group, icon } = badge(page);
  await expect(group).toHaveText("Running");
  await expect(icon).toHaveAccessibleName("Running");
  // Its spinner turns, as a working graph card's does.
  expect(
    await icon.evaluate((element) => getComputedStyle(element).animationName),
  ).not.toBe("none");
  const opened = statusReads.length;

  // Quiet past the threshold, the driver is parked — and the spinner stops.
  await expect(group).toHaveText("Idle", {
    timeout: (PARKED_AFTER_SECONDS + 15) * 1000,
  });
  expect(
    await icon.evaluate((element) => getComputedStyle(element).animationName),
  ).toBe("none");

  // The member writes again: the driver is back at work.
  driverWrites(server.workspace);
  await expect(group).toHaveText("Running", { timeout: 15_000 });

  // And the driver's process ends: nothing drives the run any more.
  const ended = exited(driver);
  driver.kill();
  await ended;
  await expect(group).toHaveText("Driver dead", { timeout: 15_000 });
  await expect(icon).toHaveAccessibleName("Driver dead");

  // Every move arrived on the stream: the status was read when the run opened
  // and never again, and the page was never reloaded.
  expect(statusReads).toHaveLength(opened);
  expect(loads, "the page loaded once").toBe(1);
});
