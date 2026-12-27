import { readFileSync, rmSync } from "node:fs";
import { join } from "node:path";
import { SERVING_PID_NAME } from "./fixtures/facts-file";
import { CHANGED_WORKSPACE, FIXTURE_WORKSPACE } from "./playwright.config";

/**
 * Signal 0 delivers nothing: it asks only whether `pid` can be signalled, which
 * for the server this run started is whether it is still running.
 */
function alive(pid: number): boolean {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
}

/**
 * Stop the fixture server this run started over `workspace` — the pid it recorded
 * there — and wait until it has exited. Playwright stops its web servers only
 * after this teardown, and that server writes a run's `summary.json` whenever it
 * reads the run, so a workspace removed under it can have a file land in a directory
 * the removal just emptied.
 */
async function stopServing(workspace: string): Promise<void> {
  let pid: number;
  try {
    pid = Number(
      readFileSync(join(workspace, SERVING_PID_NAME), "utf8").trim(),
    );
  } catch {
    return;
  }
  if (!Number.isInteger(pid) || pid < 1 || !alive(pid)) return;
  process.kill(pid, "SIGTERM");
  // Until it has exited: it stops on this signal, and one that did not would
  // hold this teardown in plain sight rather than have its workspace removed
  // while it still writes there.
  while (alive(pid)) await new Promise((resolve) => setTimeout(resolve, 50));
}

/**
 * Remove the two fixture directories this run made for itself, and say which.
 *
 * A per-run directory is what keeps two concurrent runs from rebuilding each other's
 * served fixture; without this it would also be what leaves one behind per run. The
 * lines name them because a run that ends badly enough to skip this is a run
 * whose leftovers someone has to recognise.
 */
export default async function removeAndReportFixtureWorkspace(): Promise<void> {
  for (const workspace of [FIXTURE_WORKSPACE, CHANGED_WORKSPACE]) {
    await stopServing(workspace);
    rmSync(workspace, { recursive: true, force: true });
    process.stdout.write(
      `dag-ui e2e: removed fixture workspace ${workspace}\n`,
    );
  }
}
