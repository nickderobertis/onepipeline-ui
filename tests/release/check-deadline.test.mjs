// `publish`'s availability check waits to one deadline for everything it waits for.
// Read off the waits retry-install.sh reports rather than timed from outside, where
// what the same calls cost on a loaded host moves between any two readings. Driven
// over the doubles as check.test.mjs is (./check-support.mjs).
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  allBuilt,
  publish,
  registries,
  seedPlatforms,
  unseed,
} from "./check-support.mjs";
import { version } from "./support.mjs";

test("the wait is one deadline for every platform package, not one per package", () => {
  const V = version();
  seedPlatforms();
  try {
    // Two packages npm never serves: the second gets what the first left.
    registries.unserve([
      `onepipeline-api-cli-linux-x64@${V}`,
      `onepipeline-api-cli-win32-x64@${V}`,
    ]);
    const check = publish(["check"], {
      BUILD_RESULTS: allBuilt,
      RELEASE_CHECK_BUDGET: "20",
    });
    assert.notEqual(check.status, 0, check.output);
    for (const pkg of ["linux-x64", "win32-x64"])
      assert.match(
        check.stderr,
        new RegExp(
          `not every platform published .*npm onepipeline-api-cli-${pkg}@`,
        ),
      );
    // Each package's own wait, in the order they were asked for: the seconds after
    // which each attempt failed, and the backoffs slept between them.
    const waits = [];
    for (const [, attempt, after, , backoff] of check.stderr.matchAll(
      /^ {2}attempt (\d+) failed after (\d+)s .*(\n {2}the registry .* retrying in (\d+)s\.\.\.)?$/gm,
    )) {
      if (attempt === "1") waits.push({ after: 0, slept: [] });
      const wait = waits.at(-1);
      wait.after = Number(after);
      if (backoff !== undefined) wait.slept.push(Number(backoff));
    }
    assert.equal(waits.length, 2, check.stderr);
    const [first, second] = waits;
    // The first is asked for until its next backoff, twice its last, would pass the
    // 20 s budget; the second only for what that left. A budget each would have the
    // second wait as the first did: 12 s at the least, for 24 between them.
    assert.ok(
      first.after + 2 * first.slept.at(-1) >= 20,
      `the first waited the budget: ${JSON.stringify(waits)}`,
    );
    assert.ok(
      first.after + second.after < 24,
      `not a budget per package: ${JSON.stringify(waits)}`,
    );
  } finally {
    unseed();
  }
});
