// The rehearsal's staged files, as the journeys that read them name them.
// ./journeys.test.mjs runs the rehearsal — the build-linux recipe in its dry-run
// mode — and stages its files under OUT; the files of
// `onepipeline-ui-release:test-staged` read them afterwards, several at once in a
// target that depends on it, so none waits behind the rest.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { copyFileSync, existsSync, mkdtempSync } from "node:fs";
import { join } from "node:path";
import { plan } from "../../scripts/release.mjs";
import { platformSbom, ROOT, version } from "./support.mjs";

export const VERSION = version();
export const TAG = `v${VERSION}`;
export const TARGET = "x86_64-unknown-linux-gnu";
// Inside the checkout: the manylinux container mounts only that.
export const OUT = join(ROOT, "target/release-journey/linux");
export const linuxPlan = plan("linux");
export const sha = (bytes) => createHash("sha256").update(bytes).digest("hex");
// Where a tree release-package.py packed holds `artifact`.
export const carrierIn = (out, artifact) =>
  join(
    out,
    {
      archive: "assets",
      checksum: "assets",
      wheel: "wheels",
      npm: "npm-artifacts",
    }[artifact.kind],
    artifact.file,
  );
export const staged = (artifact) => carrierIn(OUT, artifact);
export const fileOf = (kind) =>
  linuxPlan.artifacts.find((a) => a.kind === kind);

// A journey over the staged files says so when there are none, rather than
// failing on whichever file it happened to read first.
export function requireRehearsal() {
  assert.ok(
    existsSync(join(OUT, "assets")),
    "the rehearsal (onepipeline-ui-release:rehearse) staged the Linux build",
  );
}

// The rehearsal's wheel, under the release's planned carrier name, packed into a
// new tree of the caller's own: a journey uploads from that tree while others
// read the rehearsal's. The caller removes it.
export function packRehearsed() {
  requireRehearsal();
  const out = mkdtempSync(join(ROOT, "target/publication-"));
  const wheel = join(out, fileOf("wheel").file);
  copyFileSync(staged(fileOf("wheel")), wheel);
  execFileSync(
    "python3",
    [
      "scripts/release-package.py",
      "--target",
      TARGET,
      "--wheel",
      wheel,
      "--out",
      out,
      "--tag",
      TAG,
      "--sbom",
      platformSbom(out, TARGET),
    ],
    { cwd: ROOT, stdio: "pipe" },
  );
  return out;
}
