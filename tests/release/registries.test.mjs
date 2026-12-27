// build-linux's publication phases against local doubles of PyPI, npm and the
// GitHub Release (./doubles), over the files the rehearsal in
// ./journeys.test.mjs staged. One of the files `onepipeline-ui-release:test-staged`
// runs after the rehearsal and beside each other, because none reads what
// another writes. The publish job's half is ./publish-registries.test.mjs.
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
import {
  fileOf,
  linuxPlan,
  OUT,
  sha,
  staged,
  TAG,
  TARGET,
  VERSION,
} from "./rehearsal.mjs";
import {
  githubDouble,
  recipe,
  registryDoubles,
  releaseEnv,
  scratch,
} from "./support.mjs";

describe("build-linux's publication against registry doubles", () => {
  let dir;
  let gh;
  let registries;
  let env;
  before(async () => {
    assert.ok(
      existsSync(join(OUT, "assets")),
      "the rehearsal above staged the Linux build",
    );
    dir = scratch("publication");
    gh = githubDouble(dir, TAG);
    registries = await registryDoubles(dir);
    env = releaseEnv({ gh, registries, home: dir });
  });
  after(async () => {
    await registries?.close();
    rmSync(dir, { recursive: true, force: true });
  });
  const linux = (...args) => recipe("linux", [...args, "--out", OUT], env);

  test("build-linux publishes exactly the files it built, and a failed upload is finished by a re-run", () => {
    // A switched-on registry without its credential is a failure, not a skip,
    // and it publishes nothing.
    for (const [registry, token, message] of [
      ["pypi", "PYPI_TOKEN", /PYPI_PUBLISH is on but PYPI_TOKEN is empty/],
      [
        "npm",
        "NODE_AUTH_TOKEN",
        /NPM_PUBLISH is on but NODE_AUTH_TOKEN is empty/,
      ],
    ]) {
      const run = recipe("linux", ["upload", registry, "--out", OUT], {
        ...env,
        [token]: "",
      });
      assert.notEqual(run.status, 0, run.output);
      assert.match(run.stderr, message);
    }
    assert.deepEqual(registries.uploads(), []);

    // The checksum, the second asset, fails until the Release accepts it again.
    gh.failUploads(fileOf("checksum").file);
    const first = linux("upload", "github");
    assert.notEqual(first.status, 0, first.output);
    assert.match(first.stderr, /uploading .*\.sha256 failed/);
    assert.deepEqual(readdirSync(gh.assets), [fileOf("archive").file]);
    gh.healUploads();
    const before = gh.uploads().length;
    const again = linux("upload", "github");
    assert.equal(again.status, 0, again.output);
    const reuploaded = gh
      .uploads()
      .slice(before)
      .map((c) => c.at(-1));
    assert.deepEqual(
      reuploaded,
      [staged(fileOf("checksum"))],
      "only what was missing",
    );

    registries.failUploads(fileOf("wheel").file);
    const refused = linux("upload", "pypi");
    assert.notEqual(refused.status, 0, refused.output);
    assert.match(refused.stderr, /uploading .*\.whl to PyPI failed/);
    assert.deepEqual(registries.uploads(), []);
    // The npm platform package, likewise, until the registry takes it again.
    registries.failUploads(`${fileOf("npm").package}-${VERSION}.tgz`);
    const unpublished = recipe("linux", ["upload", "npm", "--out", OUT], {
      ...env,
      NPM_CONFIG_FETCH_RETRIES: "0",
    });
    assert.notEqual(unpublished.status, 0, unpublished.output);
    assert.match(unpublished.stderr, /publishing .*\.tgz to npm failed/);
    assert.deepEqual(registries.uploads(), []);
    registries.clear();
    for (const registry of ["pypi", "npm"]) {
      const run = linux("upload", registry);
      assert.equal(run.status, 0, run.output);
    }
    for (const registry of ["github", "pypi", "npm"]) {
      const count = gh.uploads().length;
      const log = registries.uploads().length;
      const run = linux("upload", registry);
      assert.equal(run.status, 0, run.output);
      assert.equal(gh.uploads().length, count);
      assert.equal(registries.uploads().length, log);
    }
    for (const artifact of linuxPlan.artifacts.filter(
      (a) => a.registry === "github",
    ))
      assert.equal(
        sha(readFileSync(join(gh.assets, artifact.file))),
        sha(readFileSync(staged(artifact))),
      );
    assert.deepEqual(readdirSync(join(registries.state, "pypi")), [
      fileOf("wheel").file,
    ]);
    assert.equal(
      sha(readFileSync(join(registries.state, "pypi", fileOf("wheel").file))),
      sha(readFileSync(staged(fileOf("wheel")))),
    );
    const npmPackage = fileOf("npm").package;
    assert.deepEqual(readdirSync(join(registries.state, "npm")), [npmPackage]);
    assert.deepEqual(
      readdirSync(join(registries.state, "npm", npmPackage)).sort(),
      [`${VERSION}.json`, `${VERSION}.tgz`],
    );
    assert.equal(
      sha(
        readFileSync(
          join(registries.state, "npm", npmPackage, `${VERSION}.tgz`),
        ),
      ),
      sha(readFileSync(staged(fileOf("npm")))),
    );
    // A version npm already serves from some other build is an earlier
    // attempt's, since nothing else publishes under this version's name: npm
    // never replaces a version, so it is kept, named with both digests, and
    // nothing is published over it — as v0.41.2's build-windows re-run had to.
    const tarball = join(registries.state, "npm", npmPackage, `${VERSION}.tgz`);
    const ours = readFileSync(tarball);
    writeFileSync(tarball, "another build's tarball");
    try {
      const count = registries.uploads().length;
      const other = linux("upload", "npm");
      assert.equal(other.status, 0, other.output);
      assert.match(
        other.stdout,
        new RegExp(
          `npm already holds ${npmPackage}@${VERSION.replace(/\./g, "\\.")} from an earlier attempt of ${TAG.replace(/\./g, "\\.")} \\(sha512-\\S+, where this build's is sha512-\\S+\\); it is kept`,
        ),
      );
      assert.equal(registries.uploads().length, count, "it published nothing");
    } finally {
      writeFileSync(tarball, ours);
    }
    assert.equal(linux("upload", "npm").status, 0, "restored, it is served");
  });

  test("build-linux's verification installs the version from the Release and PyPI and runs it, and leaves npm to publish's check", () => {
    const served = registries.served().length;
    const downloads = gh.calls().length;
    const run = linux("verify");
    assert.equal(run.status, 0, run.output);
    assert.equal(
      run.stdout.trim(),
      "release linux: x86_64-unknown-linux-gnu installed from the Release and PyPI and ran; npm's copy is publish's check to wait for",
    );
    // What it installed came from each registry double, and nothing from npm:
    // npm serves a publish minutes after taking it, which publish's check
    // waits out once rather than each platform job inside its own timeout.
    assert.deepEqual(registries.served().slice(served), [
      `pypi ${fileOf("wheel").file}`,
    ]);
    assert.ok(
      gh
        .calls()
        .slice(downloads)
        .some((c) => c[1] === "download" && c.includes(fileOf("archive").file)),
    );
  });

  test("a registry that is switched off is neither verified nor required", () => {
    // Were either asked, it would fail: neither serves this platform now.
    registries.hide([
      fileOf("wheel").file,
      `${fileOf("npm").package}@${VERSION}`,
    ]);
    const served = registries.served().length;
    try {
      const run = recipe("linux", ["verify", "--out", OUT], {
        ...env,
        PYPI_PUBLISH: "false",
        NPM_PUBLISH: "false",
      });
      assert.equal(run.status, 0, run.output);
      assert.equal(
        registries.served().length,
        served,
        "nothing was installed from PyPI or npm",
      );
    } finally {
      registries.clear();
    }
  });

  test("verification fails when a registry serves an unusable package, another build that does not run, or none for this platform", () => {
    const cases = [
      [
        "PyPI has no wheel for this platform",
        () => registries.hide([fileOf("wheel").file]),
        /PyPI onepipeline-api-cli/,
      ],
      [
        "PyPI serves an unusable wheel",
        () => registries.corrupt([fileOf("wheel").file]),
        /PyPI onepipeline-api-cli/,
      ],
    ];
    for (const [name, bend, culprit] of cases) {
      bend();
      try {
        const run = linux("verify");
        assert.notEqual(run.status, 0, `${name}: ${run.output}`);
        assert.match(run.stderr, culprit, name);
        assert.match(run.stderr, /ACTION:/, name);
      } finally {
        registries.clear();
      }
    }
    // PyPI serving an installable wheel, and the Release an archive with a
    // checksum that matches it, each carrying some other binary. Each records
    // that file as the one it holds, so it is read as an earlier attempt's
    // build, which is installed and run — and this one does not run.
    const wheel = join(registries.state, "pypi", fileOf("wheel").file);
    const wheelBytes = readFileSync(wheel);
    execFileSync("python3", [
      "-c",
      "import sys,zipfile\nsrc=zipfile.ZipFile(sys.argv[1]).infolist(), zipfile.ZipFile(sys.argv[1])\nentries=[(i.filename, src[1].read(i.filename)) for i in src[0]]\nwith zipfile.ZipFile(sys.argv[1],'w') as z:\n  for name,data in entries: z.writestr(name, b'#!/bin/sh\\necho another build\\n' if name.endswith('.data/scripts/onepipeline-api') else data)",
      wheel,
    ]);
    const archive = join(gh.assets, fileOf("archive").file);
    const checksumFile = join(gh.assets, fileOf("checksum").file);
    const archiveBytes = readFileSync(archive);
    const checksumBytes = readFileSync(checksumFile);
    const rebuilt = join(dir, "other-archive");
    rmSync(rebuilt, { recursive: true, force: true });
    mkdirSync(rebuilt, { recursive: true });
    execFileSync("tar", ["-xzf", archive, "-C", rebuilt]);
    writeFileSync(
      join(rebuilt, "onepipeline-api"),
      "#!/bin/sh\necho another build\n",
      { mode: 0o755 },
    );
    execFileSync("tar", ["-czf", archive, "-C", rebuilt, "."]);
    writeFileSync(
      checksumFile,
      `${sha(readFileSync(archive))}  ${fileOf("archive").file}\n`,
    );
    try {
      const run = linux("verify");
      assert.notEqual(run.status, 0, run.output);
      assert.match(
        run.stdout,
        /the Release serves \S+ from an earlier attempt .*; installing and running that build/,
      );
      assert.match(
        run.stderr,
        new RegExp(
          `GitHub Release ${TAG.replace(/\./g, "\\.")} ${TARGET}: smoke test failed`,
        ),
      );
    } finally {
      writeFileSync(archive, archiveBytes);
      writeFileSync(checksumFile, checksumBytes);
    }
    try {
      const run = linux("verify");
      assert.notEqual(run.status, 0, run.output);
      assert.match(
        run.stdout,
        /PyPI serves \S+ from an earlier attempt .*; installing and running that build/,
      );
      assert.match(
        run.stderr,
        new RegExp(
          `PyPI onepipeline-api-cli ${VERSION.replace(/\./g, "\\.")} on ${TARGET}: smoke test failed`,
        ),
      );
    } finally {
      writeFileSync(wheel, wheelBytes);
    }
    // The Release serving an archive its checksum does not describe.
    const original = readFileSync(archive);
    writeFileSync(archive, Buffer.from("not the archive"));
    try {
      const run = linux("verify");
      assert.notEqual(run.status, 0, run.output);
      assert.match(
        run.stderr,
        /does not match the checksum published beside it/,
      );
    } finally {
      writeFileSync(archive, original);
    }
    assert.equal(linux("verify").status, 0, "restored, it verifies again");
  });
});
