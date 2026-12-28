// One whole release's publication, as ./whole-release.test.mjs and
// ./whole-release-resumed.test.mjs run it over the rehearsal's wheel.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import {
  existsSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { join } from "node:path";
import { after, before, describe, test } from "node:test";
import { plan } from "../../scripts/release.mjs";
import {
  carrierIn,
  copyRehearsed,
  fileOf,
  linuxPlan,
  TAG,
  VERSION,
} from "./rehearsal.mjs";
import {
  githubDouble,
  ROOT,
  recipe,
  registryDoubles,
  releaseEnv,
  scratch,
} from "./support.mjs";

// A whole release's publication phases, in release.yml's order, against doubles
// that start from nothing — and from what v0.40.0 left: its build-linux
// published its wheel and npm package, then failed its verify; macOS
// published its wheel too, and build-windows failed before publishing anything, so publish released nothing
// platform-independent. A release that finds any of its own version already
// served must treat it as published and finish the rest.
//
// The arm64 Linux, macOS and Windows files are staged as their jobs would stage
// them, from this host's x86_64 Linux build renamed to their planned names and
// npm metadata: this host can run their uploads, not their builds or their
// verify. Their npm packages carry a stand-in for the binary, because nothing here
// runs one and every upload, listing and fetch pays for its size.
//
// Each caller is a file of its own, so `onepipeline-ui-release:test-staged` runs
// the two releases at once; `slug` names the trees this one stages, which the
// other never touches. `seeded` picks the artifacts already served, `count` of
// them, before the release starts.
export function wholeRelease({ slug, name, seeded, count }) {
  describe("a whole release against registry doubles", () => {
    const trees = join(ROOT, "target/local-publication", slug);
    const publishOut = join(trees, "publish");
    let OUT;
    const staged = (artifact) => carrierIn(OUT, artifact);
    const outs = {
      get linux() {
        return OUT;
      },
      "linux-arm64": join(trees, "linux-arm64"),
      macos: join(trees, "macos"),
      windows: join(trees, "windows"),
    };
    // The jobs whose files this host stages rather than builds.
    const foreign = ["linux-arm64", "macos", "windows"];
    const stagedOf = (job, artifact) => carrierIn(outs[job], artifact);
    const plans = {
      linux: linuxPlan,
      "linux-arm64": plan("linux-arm64"),
      macos: plan("macos"),
      windows: plan("windows"),
    };
    const everything = () => [
      ...Object.values(plans).flatMap((p) => p.artifacts),
      ...plan("publish").artifacts,
    ];

    before(() => {
      OUT = copyRehearsed();
      const work = join(trees, "npm-package");
      rmSync(work, { recursive: true, force: true });
      mkdirSync(work, { recursive: true });
      execFileSync("tar", ["-xzf", staged(fileOf("npm")), "-C", work]);
      const [binary] = readdirSync(join(work, "package/bin"));
      writeFileSync(
        join(work, "package/bin", binary),
        "#!/bin/sh\necho 'a stand-in for a binary this host cannot run' >&2\nexit 1\n",
      );
      const manifest = JSON.parse(
        readFileSync(join(work, "package/package.json"), "utf8"),
      );
      for (const job of foreign) {
        rmSync(outs[job], { recursive: true, force: true });
        for (const artifact of plans[job].artifacts) {
          const file = stagedOf(job, artifact);
          mkdirSync(join(file, ".."), { recursive: true });
          if (artifact.kind === "wheel")
            writeFileSync(file, readFileSync(staged(fileOf("wheel"))));
          else if (artifact.kind === "npm") {
            const [os, cpu] = artifact.package
              .replace("onepipeline-api-cli-", "")
              .split("-");
            writeFileSync(
              join(work, "package/package.json"),
              JSON.stringify({
                ...manifest,
                name: artifact.package,
                os: [os],
                cpu: [cpu],
              }),
            );
            execFileSync("tar", ["-czf", file, "-C", work, "package"]);
          } else writeFileSync(file, `${artifact.file}\n`);
        }
      }
    });
    after(() => {
      if (OUT) rmSync(OUT, { recursive: true, force: true });
      rmSync(trees, { recursive: true, force: true });
    });

    // release.yml's publication steps, each job's in its order.
    function release(env) {
      const steps = [];
      const step = (job, args, extra = {}) => {
        const out = job === "publish" ? publishOut : outs[job];
        const run = recipe(
          job,
          [
            ...args,
            ...(["check", "settle"].includes(args[0]) ? [] : ["--out", out]),
          ],
          { ...env, ...extra },
        );
        steps.push({ job, args, ...run });
        assert.equal(run.status, 0, `${job} ${args.join(" ")}: ${run.output}`);
        return run;
      };
      for (const job of ["linux", ...foreign]) {
        for (const registry of ["npm", "pypi", "github"])
          step(job, ["upload", registry]);
        // Only this host's own platform can be installed and run here.
        if (job === "linux") step(job, ["verify"]);
      }
      const BUILD_RESULTS =
        "build-linux=success build-linux-arm64=success build-macos=success build-windows=success";
      step("publish", ["check"], { BUILD_RESULTS });
      step("publish", ["build"]);
      for (const registry of ["crate", "npm", "github"])
        step("publish", ["upload", registry], { BUILD_RESULTS });
      step("publish", ["verify"], { BUILD_RESULTS });
      step("publish", ["settle"], {
        BUILD_RESULTS,
        STEP_RESULTS:
          "check=success build=success upload-crate=success upload-npm=success upload-github=success verify=success",
      });
      return steps;
    }

    // Where each artifact is once a double holds it, and the bytes it holds.
    function held(gh, registries, artifact) {
      const path = {
        github: () => join(gh.assets, artifact.file),
        pypi: () => join(registries.state, "pypi", artifact.file),
        npm: () =>
          join(registries.state, "npm", artifact.package, `${VERSION}.tgz`),
        crate: () => join(registries.state, "crates", artifact.file),
      }[artifact.registry]();
      return existsSync(path) ? readFileSync(path) : undefined;
    }
    const jobOf = (artifact) =>
      Object.keys(plans).find((job) =>
        plans[job].targets.includes(artifact.target),
      );
    const stagedBytes = (artifact) => {
      const job = jobOf(artifact);
      if (job) return readFileSync(stagedOf(job, artifact));
      const dir = { crate: "crates", npm: "npm-artifacts", sbom: "assets" }[
        artifact.kind
      ];
      return readFileSync(join(publishOut, dir, artifact.file));
    };

    test(`${name}, it ends with every artifact it builds published`, async () => {
      const dir = scratch("whole");
      const gh = githubDouble(dir, TAG);
      const registries = await registryDoubles(dir);
      try {
        const seed = everything().filter(seeded);
        for (const artifact of seed) {
          const bytes = readFileSync(stagedOf(jobOf(artifact), artifact));
          if (artifact.registry === "pypi")
            writeFileSync(join(registries.state, "pypi", artifact.file), bytes);
          else {
            const pkg = join(registries.state, "npm", artifact.package);
            mkdirSync(pkg, { recursive: true });
            writeFileSync(join(pkg, `${VERSION}.tgz`), bytes);
            writeFileSync(
              join(pkg, `${VERSION}.json`),
              execFileSync("tar", [
                "-xzOf",
                join(pkg, `${VERSION}.tgz`),
                "package/package.json",
              ]),
            );
          }
        }
        assert.equal(seed.length, count);

        const steps = release(releaseEnv({ gh, registries, home: dir }));

        for (const artifact of everything()) {
          const bytes = held(gh, registries, artifact);
          assert.ok(bytes, `${artifact.file} was published`);
          assert.ok(
            bytes.equals(stagedBytes(artifact)),
            `${artifact.file} is the file this release built`,
          );
        }
        // What was already served was left alone, and everything else was
        // published once.
        const uploaded = [
          ...registries.uploads().map((line) => line.split(" ")[1]),
          ...gh.uploads().map((call) => call.at(-1).split("/").at(-1)),
        ].sort();
        const named = (a) =>
          a.registry === "npm" ? `${a.package}-${VERSION}.tgz` : a.file;
        assert.deepEqual(
          uploaded,
          everything()
            .filter((a) => !seed.includes(a))
            .map(named)
            .sort(),
        );
        for (const artifact of seed)
          assert.ok(
            steps.some(
              (s) =>
                s.args[0] === "upload" &&
                s.stdout.split("already served")[1]?.includes(artifact.file),
            ),
            `${artifact.file} was reported as already served`,
          );
        assert.ok(!gh.prerelease(), "the Release stands as a release");
        assert.doesNotMatch(gh.body(), /did not publish/);
      } finally {
        await registries.close();
        rmSync(dir, { recursive: true, force: true });
      }
    });
  });
}
