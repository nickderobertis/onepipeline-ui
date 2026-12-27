// tests/e2e/linux_wheel.rs runs scripts/build-linux-wheel.sh's yum repository
// rewrite over copies of each Linux image's repository files, offline. This
// journey holds the copies to the images the release builds in: each is the
// image's file (bar the trailing whitespace the checkout trims), and every image
// file with a section yum reads is among them. The files are copied out of a
// created container rather than read by running one, so the aarch64 image is read
// on this host without emulating it.
//
// A target of its own (`onepipeline-ui-release:compare-images`): it reads nothing the
// rehearsal stages, so it runs beside that chain rather than on it, and it is never
// cached, because an image moves with no file of this repository changing.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readdirSync, readFileSync, rmSync } from "node:fs";
import { join } from "node:path";
import { after, before, test } from "node:test";
import { ROOT, scratch } from "./support.mjs";

let dir;
before(() => {
  dir = scratch("images");
});
after(() => {
  if (dir) rmSync(dir, { recursive: true, force: true });
});

test("the images' yum repository files are the ones the offline build journey rewrites", () => {
  const script = readFileSync(
    join(ROOT, "scripts/build-linux-wheel.sh"),
    "utf8",
  );
  for (const [arch, platform] of [
    ["x86_64", "linux/amd64"],
    ["aarch64", "linux/arm64"],
  ]) {
    const image = script.match(/^image="([^"]+)"$/m)[1].replace("$arch", arch);
    const copy = join(dir, `yum.repos.d-${arch}`);
    rmSync(copy, { recursive: true, force: true });
    const container = execFileSync(
      "docker",
      ["create", "--platform", platform, image, "true"],
      { encoding: "utf8" },
    ).trim();
    try {
      execFileSync("docker", ["cp", `${container}:/etc/yum.repos.d`, copy]);
    } finally {
      execFileSync("docker", ["rm", container]);
    }
    const files = new Map(
      readdirSync(copy)
        .filter((name) => name.endsWith(".repo"))
        .map((name) => [name, readFileSync(join(copy, name), "utf8")]),
    );
    const trimmed = (text) => text.replace(/[ \t]+$/gm, "").trimEnd();
    // Whether a file names a baseurl in a section yum reads: one that does
    // not say `enabled=0`.
    const read = (text) =>
      text
        .split(/^\[/m)
        .slice(1)
        .some(
          (section) =>
            /^baseurl=/m.test(section) && !/^enabled=0[ \t]*$/m.test(section),
        );
    const fixture = `tests/fixtures/manylinux2014_${arch}-yum.repos.d`;
    const copies = readdirSync(join(ROOT, fixture)).sort();
    for (const name of copies)
      assert.equal(
        trimmed(readFileSync(join(ROOT, fixture, name), "utf8")),
        trimmed(files.get(name) ?? ""),
        `${image} has changed /etc/yum.repos.d/${name}; copy it to ${fixture}/ and check tests/e2e/linux_wheel.rs's expected repositories`,
      );
    const unread = [...files]
      .filter(([name, text]) => read(text) && !copies.includes(name))
      .map(([name]) => name);
    assert.deepEqual(
      unread,
      [],
      `${image} has repository files with an enabled baseurl the offline journey does not copy; add them to ${fixture}/`,
    );
  }
});
