// `publish`'s availability check waits to one deadline for everything it waits for.
// The one journey here that measures a wait, less what the same calls cost on this
// host now, so nothing runs beside it: beside others that cost moves between the two
// readings. Driven over the doubles as check.test.mjs is (./check-support.mjs).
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
    // What asking npm about every platform package costs when it serves them
    // all, measured on this host now: each platform package adds its own npm
    // calls, so only the time beyond this is the wait.
    const servedStarted = Date.now();
    const served = publish(["check"], {
      BUILD_RESULTS: allBuilt,
      RELEASE_CHECK_BUDGET: "20",
    });
    assert.equal(served.status, 0, served.output);
    const asking = (Date.now() - servedStarted) / 1000;
    // Two packages npm never serves: the second gets what the first left.
    registries.unserve([
      `onepipeline-api-cli-linux-x64@${V}`,
      `onepipeline-api-cli-win32-x64@${V}`,
    ]);
    const started = Date.now();
    const check = publish(["check"], {
      BUILD_RESULTS: allBuilt,
      RELEASE_CHECK_BUDGET: "20",
    });
    const elapsed = (Date.now() - started) / 1000 - asking;
    assert.notEqual(check.status, 0, check.output);
    for (const pkg of ["linux-x64", "win32-x64"])
      assert.match(
        check.stderr,
        new RegExp(
          `not every platform published .*npm onepipeline-api-cli-${pkg}@`,
        ),
      );
    // retry-install backs off 1, 2, 4 and 8 s, so one 20 s budget runs out
    // after about 15 s of waiting, and two of them after about 30.
    assert.ok(elapsed >= 14, `it waited the budget: ${elapsed} s`);
    assert.ok(elapsed < 26, `not a budget per package: ${elapsed} s`);
  } finally {
    unseed();
  }
});
