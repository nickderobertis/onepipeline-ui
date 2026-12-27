// `publish`'s availability check over registries that list or serve a file late: it
// waits, passes once they do, and refuses once the wait is spent. Driven over the
// doubles as check.test.mjs is (./check-support.mjs).
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { setTimeout as sleep } from "node:timers/promises";
import { plan } from "../../scripts/release.mjs";
import {
  allBuilt,
  dir,
  env,
  escapeRegExp,
  gh,
  platformPackages,
  publish,
  registries,
  seedPlatforms,
  unseed,
  wheelOf,
} from "./check-support.mjs";
import { ROOT, recipeRunning, version } from "./support.mjs";

// Waits until the running recipe has printed `pattern` or exited, whichever
// comes first, so the registry changes only once the recipe is waiting on it.
async function untilPrinted(running, pattern) {
  for (let i = 0; i < 1200 && !running.exited(); i++) {
    if (pattern.test(running.output())) return;
    await sleep(100);
  }
}

test("a platform package npm lists before it serves is waited for, and check passes only once npm serves it", async () => {
  const V = version();
  const linux = `onepipeline-api-cli-linux-x64@${V}`;
  seedPlatforms();
  // v0.40.0's linux-x64, minutes after its publish: the packument names the
  // version and the tarball answers 404.
  registries.unserve([linux]);
  const served = registries.served().length;
  try {
    const started = Date.now();
    const running = recipeRunning("publish", ["check"], {
      ...env,
      BUILD_RESULTS: allBuilt,
      RELEASE_CHECK_BUDGET: "120",
    });
    await sleep(4000);
    assert.deepEqual(
      registries
        .served()
        .slice(served)
        .filter((line) => line.includes("linux-x64")),
      [],
      "nothing served it while npm did not",
    );
    registries.clear();
    const check = await running;
    assert.equal(check.status, 0, check.output);
    assert.match(check.stdout, /every platform's v\S+ files are served/);
    assert.ok(Date.now() - started >= 4000, "it waited for npm to serve it");
    // Every platform package was fetched by version, the late one included.
    assert.deepEqual(
      registries
        .served()
        .slice(served)
        .map((line) => line.split(" ")[1])
        .sort(),
      platformPackages()
        .map((pkg) => `${pkg}-${V}.tgz`)
        .sort(),
    );
    assert.deepEqual(registries.uploads(), []);
  } finally {
    unseed();
  }
});

test("a platform package npm does not list yet is waited for beside one it lists and does not serve, and check passes once npm serves both", async () => {
  const V = version();
  seedPlatforms();
  // A successful build's package npm has not even listed, and another it lists
  // with no tarball behind it.
  registries.hide([`onepipeline-api-cli-linux-x64@${V}`]);
  registries.unserve([`onepipeline-api-cli-win32-x64@${V}`]);
  const served = registries.served().length;
  try {
    const running = recipeRunning("publish", ["check"], {
      ...env,
      BUILD_RESULTS: allBuilt,
      RELEASE_CHECK_BUDGET: "120",
    });
    await sleep(4000);
    registries.clear();
    const check = await running;
    assert.equal(check.status, 0, check.output);
    assert.deepEqual(
      registries
        .served()
        .slice(served)
        .map((line) => line.split(" ")[1])
        .sort(),
      platformPackages()
        .map((pkg) => `${pkg}-${V}.tgz`)
        .sort(),
    );
  } finally {
    unseed();
  }
});

test("wheels PyPI does not list yet are waited for beside platform packages npm does not list yet, and check passes once both serve them", async () => {
  const V = version();
  seedPlatforms();
  // v0.41.1's check, at 05:25:58: PyPI's JSON listed the Linux wheel but not
  // the macOS and Windows ones uploaded about forty seconds before, and npm
  // listed none of the platform packages the jobs had published — linux-x64's
  // three minutes before. It reported all five missing six seconds in.
  registries.hide([
    wheelOf("macos"),
    wheelOf("windows"),
    ...platformPackages().map((pkg) => `${pkg}@${V}`),
  ]);
  const served = registries.served().length;
  try {
    const running = recipeRunning("publish", ["check"], {
      ...env,
      BUILD_RESULTS: allBuilt,
      RELEASE_CHECK_BUDGET: "120",
    });
    await untilPrinted(running, /PyPI does not list .+ yet/);
    registries.clear();
    const check = await running;
    assert.equal(check.status, 0, check.output);
    assert.match(check.stdout, /every platform's v\S+ files are served/);
    for (const job of ["macos", "windows"])
      assert.match(
        check.stderr,
        new RegExp(`PyPI does not list .*${escapeRegExp(wheelOf(job))}`),
      );
    assert.match(check.stderr, /PyPI \S+.*: listed after \d+s/);
    // Every platform package was then fetched by version, as an install does.
    assert.deepEqual(
      registries
        .served()
        .slice(served)
        .map((line) => line.split(" ")[1])
        .sort(),
      platformPackages()
        .map((pkg) => `${pkg}-${V}.tgz`)
        .sort(),
    );
    assert.deepEqual(registries.uploads(), []);
    assert.deepEqual(gh.uploads(), []);
  } finally {
    unseed();
  }
});

test("a wheel PyPI never lists within the wait fails check, and no upload publishes the launcher or the crate past it", () => {
  const wheel = wheelOf("windows");
  seedPlatforms();
  registries.hide([wheel]);
  try {
    const extra = { BUILD_RESULTS: allBuilt, RELEASE_CHECK_BUDGET: "3" };
    const check = publish(["check"], extra);
    assert.notEqual(check.status, 0, check.output);
    assert.match(
      check.stderr,
      new RegExp(
        `PyPI ${escapeRegExp(wheel)}: still not listed after \\d+ reads`,
      ),
    );
    assert.match(
      check.stderr,
      new RegExp(`not every platform published .*PyPI ${escapeRegExp(wheel)}`),
    );
    for (const registry of ["crate", "npm", "github"]) {
      const upload = publish(["upload", registry], extra);
      assert.notEqual(upload.status, 0, `${registry}: ${upload.output}`);
      assert.match(
        upload.stderr,
        new RegExp(
          `not every platform published .*PyPI ${escapeRegExp(wheel)}`,
        ),
        registry,
      );
    }
    assert.deepEqual(registries.uploads(), []);
    assert.deepEqual(gh.uploads(), []);
  } finally {
    unseed();
  }
});

test("a frontend npm does not list yet when publish's verify asks is installed once npm serves it, not refused on the first answer", async () => {
  const V = version();
  // What publish's build and upload leave: the SBOM on the Release, and the
  // frontend package on npm carrying the bundle staged under --out. The crate
  // is switched off, so hiding the frontend by name hides nothing else.
  const sbom = plan("publish").artifacts.find((a) => a.kind === "sbom").file;
  writeFileSync(join(gh.assets, sbom), "{}");
  mkdirSync(join(ROOT, "target"), { recursive: true });
  const out = mkdtempSync(join(ROOT, "target", "release-journey-frontend-"));
  const bundle = "<!doctype html><title>this release's view</title>\n";
  const staged = join(out, "npm", "onepipeline-ui", "dist");
  mkdirSync(staged, { recursive: true });
  writeFileSync(join(staged, "index.html"), bundle);
  const pack = join(dir, "frontend-pack");
  mkdirSync(join(pack, "package", "dist"), { recursive: true });
  const manifest = { name: "onepipeline-ui", version: V };
  writeFileSync(
    join(pack, "package", "package.json"),
    JSON.stringify(manifest),
  );
  writeFileSync(join(pack, "package", "dist", "index.html"), bundle);
  const pkg = join(registries.state, "npm", "onepipeline-ui");
  mkdirSync(pkg, { recursive: true });
  execFileSync("tar", ["-czf", join(pkg, `${V}.tgz`), "-C", pack, "package"]);
  writeFileSync(join(pkg, `${V}.json`), JSON.stringify(manifest));
  // v0.41.0's verify ran six seconds after `upload npm` returned, and npm's
  // `time` for that frontend is 97 seconds after the upload.
  registries.hide([`onepipeline-ui@${V}`]);
  const calls = gh.calls().length;
  const served = registries.served().length;
  try {
    const running = recipeRunning("publish", ["verify", "--out", out], {
      ...env,
      CARGO_REGISTRY_TOKEN: "",
      RELEASE_VERIFY_BUDGET: "20",
    });
    // The Release is read first; npm is asked straight after.
    for (let i = 0; i < 1200 && gh.calls().length === calls; i++)
      await sleep(100);
    for (let i = 0; i < 30 && !running.exited(); i++) await sleep(100);
    registries.clear();
    const verify = await running;
    assert.doesNotMatch(verify.stderr, /npm does not serve onepipeline-ui/);
    assert.ok(
      registries.served().slice(served).includes(`npm onepipeline-ui-${V}.tgz`),
      verify.output,
    );
    assert.doesNotMatch(
      verify.stderr,
      /does not carry the frontend this release built/,
    );
    // The frontend installed and was this release's; what stops verify now is
    // the launcher, which nothing here published.
    assert.notEqual(verify.status, 0, verify.output);
    assert.match(
      verify.stderr,
      /npm onepipeline-api-cli \S+: still not installable after \d+ attempts/,
    );
    assert.deepEqual(registries.uploads(), []);
  } finally {
    rmSync(out, { recursive: true, force: true });
    rmSync(pack, { recursive: true, force: true });
    rmSync(pkg, { recursive: true, force: true });
    unseed();
  }
});
