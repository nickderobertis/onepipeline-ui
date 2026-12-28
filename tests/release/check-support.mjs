// What every journey over `publish`'s availability check starts from: doubles of
// the Release and the registries of its own process, and every platform's files as
// the four build jobs leave them. The journeys are apart so that their waits on a
// registry overlap instead of adding up: check.test.mjs, what is answered without
// waiting; check-late.test.mjs, what a registry lists or serves late;
// check-unserved.test.mjs, what it never serves; and check-deadline.test.mjs, how long
// the wait is, which runs alone.
import { mkdirSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { after, before } from "node:test";
import { PLATFORMS, plan } from "../../scripts/release.mjs";
import {
  githubDouble,
  recipe,
  registryDoubles,
  releaseEnv,
  scratch,
  version,
} from "./support.mjs";

export let dir;
export let gh;
export let registries;
export let env;

before(async () => {
  dir = scratch("check");
  gh = githubDouble(dir, `v${version()}`);
  registries = await registryDoubles(dir);
  env = releaseEnv({ gh, registries, home: dir });
});

after(async () => {
  await registries?.close();
  if (dir) rmSync(dir, { recursive: true, force: true });
});

export const allBuilt =
  "build-linux=success build-linux-arm64=success build-macos=success build-windows=success";
export const escapeRegExp = (text) =>
  text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

export const publish = (args, extra) =>
  recipe("publish", args, { ...env, ...extra });

// Every platform's files where the four build jobs leave them, under their
// planned names; `unseed` takes them away again.
export function seedPlatforms() {
  const V = version();
  for (const job of Object.keys(PLATFORMS))
    for (const artifact of plan(job).artifacts) {
      if (artifact.registry === "github")
        writeFileSync(join(gh.assets, artifact.file), artifact.file);
      if (artifact.registry === "pypi")
        writeFileSync(
          join(registries.state, "pypi", artifact.file),
          artifact.file,
        );
      if (artifact.registry === "npm") {
        const pkg = join(registries.state, "npm", artifact.package);
        mkdirSync(pkg, { recursive: true });
        writeFileSync(
          join(pkg, `${V}.json`),
          JSON.stringify({ name: artifact.package, version: V }),
        );
        writeFileSync(join(pkg, `${V}.tgz`), artifact.file);
      }
    }
}
export function unseed() {
  registries.clear();
  for (const file of readdirSync(gh.assets)) rmSync(join(gh.assets, file));
  for (const dir of ["pypi", "npm"]) {
    rmSync(join(registries.state, dir), { recursive: true, force: true });
    mkdirSync(join(registries.state, dir));
  }
}

export const platformPackages = () =>
  Object.keys(PLATFORMS).flatMap((job) =>
    plan(job)
      .artifacts.filter((a) => a.registry === "npm")
      .map((a) => a.package),
  );

export const wheelOf = (job) =>
  plan(job).artifacts.find((a) => a.registry === "pypi").file;
