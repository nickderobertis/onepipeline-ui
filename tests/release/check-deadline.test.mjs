// The end of `publish`'s availability check's wait: one deadline for everything it
// waits for, spent only on a file a build job published, with no upload past it.
// Driven over the doubles as check.test.mjs is (./check-support.mjs).
import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import {
  allBuilt,
  escapeRegExp,
  gh,
  platformPackages,
  publish,
  registries,
  seedPlatforms,
  unseed,
  wheelOf,
} from "./check-support.mjs";
import { ROOT, version } from "./support.mjs";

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

test("a platform package npm never serves within the wait fails check, and no upload publishes the launcher past it", () => {
  const V = version();
  seedPlatforms();
  registries.unserve([`onepipeline-api-cli-win32-x64@${V}`]);
  try {
    const extra = { BUILD_RESULTS: allBuilt, RELEASE_CHECK_BUDGET: "3" };
    const check = publish(["check"], extra);
    assert.notEqual(check.status, 0, check.output);
    assert.match(
      check.stderr,
      /npm onepipeline-api-cli-win32-x64 \S+: still not installable after \d+ attempts/,
    );
    assert.match(
      check.stderr,
      new RegExp(
        `not every platform published .*npm onepipeline-api-cli-win32-x64@${escapeRegExp(V)}`,
      ),
    );
    // An upload's own check does not wait, and does not take npm's listing of
    // a version for npm serving it either.
    for (const registry of ["crate", "npm", "github"]) {
      const upload = publish(["upload", registry], extra);
      assert.notEqual(upload.status, 0, `${registry}: ${upload.output}`);
      assert.match(upload.stderr, /not every platform published/, registry);
    }
    assert.deepEqual(registries.uploads(), []);
    assert.deepEqual(gh.uploads(), []);
  } finally {
    unseed();
  }
});

test("a platform package or wheel whose build job did not succeed is reported at once, never waited for as a slow registry", () => {
  const V = version();
  seedPlatforms();
  registries.hide([`onepipeline-api-cli-win32-x64@${V}`, wheelOf("windows")]);
  const served = registries.served().length;
  try {
    const started = Date.now();
    const check = publish(["check"], {
      BUILD_RESULTS:
        "build-linux=success build-linux-arm64=success build-macos=success build-windows=failure",
      RELEASE_CHECK_BUDGET: "600",
    });
    assert.notEqual(check.status, 0, check.output);
    assert.ok(
      Date.now() - started < 60_000,
      "it did not spend the wait on a package nothing published",
    );
    assert.match(
      check.stderr,
      new RegExp(
        `build-windows \\(failure\\), PyPI ${escapeRegExp(wheelOf("windows"))}, npm onepipeline-api-cli-win32-x64@${escapeRegExp(V)}`,
      ),
    );
    assert.doesNotMatch(
      check.stderr,
      /attempt \d+ failed|still not installable|PyPI does not list|still not listed/,
    );
    assert.deepEqual(
      registries.served().slice(served),
      [],
      "no package was fetched",
    );
  } finally {
    unseed();
  }
});

// The arm64 Linux job is the one platform job added back after a release
// shipped without it, so the launcher that pins its package is held to it the
// way it is held to every other: a failed job and a package npm never serves
// each stop every platform-independent upload.
test("an arm64 Linux job that failed, or whose package npm never serves, keeps the launcher unpublished", () => {
  const V = version();
  const arm64 = `onepipeline-api-cli-linux-arm64@${V}`;
  assert.ok(platformPackages().includes("onepipeline-api-cli-linux-arm64"));
  for (const [results, hidden, expected] of [
    [
      allBuilt.replace(
        "build-linux-arm64=success",
        "build-linux-arm64=failure",
      ),
      () => registries.hide([arm64]),
      `build-linux-arm64 \\(failure\\), npm ${escapeRegExp(arm64)}`,
    ],
    [
      allBuilt,
      () => registries.unserve([arm64]),
      `not every platform published .*npm ${escapeRegExp(arm64)}`,
    ],
  ]) {
    seedPlatforms();
    hidden();
    try {
      const extra = { BUILD_RESULTS: results, RELEASE_CHECK_BUDGET: "3" };
      const check = publish(["check"], extra);
      assert.notEqual(check.status, 0, check.output);
      assert.match(check.stderr, new RegExp(expected));
      for (const registry of ["crate", "npm", "github"]) {
        const upload = publish(["upload", registry], extra);
        assert.notEqual(upload.status, 0, `${registry}: ${upload.output}`);
        assert.match(upload.stderr, /not every platform published/, registry);
      }
      assert.deepEqual(registries.uploads(), []);
      assert.deepEqual(gh.uploads(), []);
    } finally {
      unseed();
    }
  }
});

test("once every platform is served, publish's uploads still refuse an --out its build never staged", () => {
  seedPlatforms();
  mkdirSync(join(ROOT, "target"), { recursive: true });
  const out = mkdtempSync(join(ROOT, "target", "release-journey-unbuilt-"));
  try {
    const extra = { BUILD_RESULTS: allBuilt };
    const check = publish(["check"], extra);
    assert.equal(check.status, 0, check.output);
    const uploads = gh.uploads().length;
    for (const registry of ["crate", "npm", "github"]) {
      const run = publish(["upload", registry, "--out", out], extra);
      assert.notEqual(run.status, 0, `${registry}: ${run.output}`);
      assert.match(
        run.stderr,
        new RegExp(`nothing staged under ${escapeRegExp(out)} for: \\S`),
        registry,
      );
      assert.match(
        run.stderr,
        /ACTION: run the build phase of this recipe first/,
        registry,
      );
    }
    assert.equal(gh.uploads().length, uploads);
    assert.deepEqual(registries.uploads(), []);
  } finally {
    rmSync(out, { recursive: true, force: true });
    unseed();
  }
});
