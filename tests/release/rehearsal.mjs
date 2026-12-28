// The rehearsal's staged files, as the journeys that read them name them.
// ./journeys.test.mjs runs the rehearsal — the build-linux recipe in its dry-run
// mode — and stages its files under OUT; the files of
// `onepipeline-ui-release:test-staged` read them afterwards, several at once in a
// target that depends on it, so none waits behind the rest.
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { cpSync, existsSync, mkdtempSync } from "node:fs";
import { join } from "node:path";
import { plan } from "../../scripts/release.mjs";
import { ROOT, version } from "./support.mjs";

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

// The carriers the rehearsal packed from its wheel, copied into a new tree of the
// caller's own: a journey uploads from that tree while others read the
// rehearsal's. Copied rather than packed again: release-package.py made them there
// with the arguments it would get here, and compressing the binary into the archive
// and the npm package a second time told a journey nothing. The caller removes it.
export function copyRehearsed() {
  requireRehearsal();
  const out = mkdtempSync(join(ROOT, "target/publication-"));
  cpSync(OUT, out, {
    recursive: true,
    filter: (path) => !path.startsWith(join(OUT, "build-")),
  });
  return out;
}
