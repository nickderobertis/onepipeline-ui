// Publication regression journeys over the rehearsal's wheel and real release
// clients. They publish and install only through registry doubles, from a tree
// of their own that this file packs from the wheel the rehearsal
// (onepipeline-ui-release:rehearse) staged, which is the shipping build: a
// native build of their own compiled the whole release graph a second time,
// beside the manylinux one, for a wheel these journeys make no portability
// assertion about.
import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdtempSync, readdirSync, readFileSync, rmSync } from "node:fs";
import { join } from "node:path";
import { after, before, describe, test } from "node:test";
import { cmdRuns, windowsHost } from "./doubles/windows-host.mjs";
import {
  carrierIn,
  fileOf,
  linuxPlan,
  packRehearsed,
  TAG,
  TARGET,
  VERSION,
} from "./rehearsal.mjs";
import {
  githubDouble,
  platformSbom,
  ROOT,
  recipe,
  registryDoubles,
  releaseEnv,
  scratch,
} from "./support.mjs";

let OUT;
const staged = (artifact) => carrierIn(OUT, artifact);
before(() => {
  OUT = packRehearsed();
});
after(() => {
  if (OUT) rmSync(OUT, { recursive: true, force: true });
});

describe("native publication regressions", () => {
  let dir;
  let gh;
  let registries;
  let env;
  before(async () => {
    dir = scratch("native-publication");
    gh = githubDouble(dir, TAG);
    registries = await registryDoubles(dir);
    env = releaseEnv({ gh, registries, home: dir });
    for (const registry of ["github", "pypi", "npm"]) {
      const run = recipe("linux", ["upload", registry, "--out", OUT], env);
      assert.equal(run.status, 0, run.output);
    }
  });
  after(async () => {
    await registries?.close();
    if (dir) rmSync(dir, { recursive: true, force: true });
  });
  test("on Windows, the staged verification hands bash the npm launcher's sh shim, not the .cmd that v0.40.0's handed it", () => {
    // build-windows' own check, unmodified, over this release's staged files
    // on a stand-in Windows host (./doubles/windows-host.mjs): npm writes the
    // .bin a Windows npm writes, Git Bash reads its .cmd as not executable,
    // and cmd.exe is what runs the .cmd Node spawns.
    const work = scratch("windows-host");
    const host = windowsHost(work);
    try {
      const verify = spawnSync(
        "node",
        [
          ...host.node,
          "scripts/verify-staged-release.mjs",
          OUT,
          TARGET,
          VERSION,
        ],
        { cwd: ROOT, env: host.env, encoding: "utf8", timeout: 600_000 },
      );
      assert.equal(verify.status, 0, `${verify.stdout}${verify.stderr}`);
      assert.match(
        verify.stdout,
        new RegExp(
          `${TARGET}: staged archive/wheel/npm install, server and embedded view passed`,
        ),
      );
      // The server was started from the launcher's .cmd, by cmd.exe.
      assert.deepEqual(
        cmdRuns(host).map((cmd) => cmd.split("/").slice(-3).join("/")),
        ["node_modules/.bin/onepipeline-api.cmd"],
      );
    } finally {
      rmSync(work, { recursive: true, force: true });
    }
  });
});

// v0.41.2's build-windows was re-run twice after its first attempt had
// published every file and npm held its package unserved: the second attempt
// could not publish over it, and the third, once npm served it, refused it as
// not the build that attempt made — a rebuild is not byte-identical — so
// publish never shipped the launcher. Here the same re-runs of build-linux,
// whose files this host can build, install and run.
describe("a re-run of a platform job whose earlier attempt published part of it", () => {
  let EARLIER;
  const PACKAGE = fileOf("npm").package;
  const integrityOf = (path) =>
    `sha512-${createHash("sha512").update(readFileSync(path)).digest("base64")}`;
  const sha256Of = (path) =>
    createHash("sha256").update(readFileSync(path)).digest("hex");

  // The build an earlier attempt made: this one's binary with bytes appended —
  // the same program, as a rebuild is, and not the same file — packed into
  // every carrier by the release's own packaging.
  before(() => {
    EARLIER = mkdtempSync(join(ROOT, "target/publication-earlier-"));
    const wheel = join(EARLIER, fileOf("wheel").file);
    execFileSync(
      "python3",
      [
        "-c",
        String.raw`
import base64, hashlib, sys, zipfile
source, target = sys.argv[1], sys.argv[2]
with zipfile.ZipFile(source) as old, zipfile.ZipFile(target, 'w', zipfile.ZIP_DEFLATED) as new:
    infos = old.infolist()
    members = {info.filename: old.read(info) for info in infos}
    exe = next(name for name in members if name.endswith('.data/scripts/onepipeline-api'))
    members[exe] += b'\0built by an earlier attempt of this release\n'
    record = next(name for name in members if name.endswith('.dist-info/RECORD'))
    digest = base64.urlsafe_b64encode(hashlib.sha256(members[exe]).digest()).rstrip(b'=').decode()
    members[record] = ''.join(f'{exe},sha256={digest},{len(members[exe])}\n' if line.split(',')[0] == exe
                              else line + '\n' for line in members[record].decode().splitlines()).encode()
    for info in infos:
        new.writestr(info, members[info.filename])
`,
        staged(fileOf("wheel")),
        wheel,
      ],
      { stdio: "pipe" },
    );
    execFileSync(
      "python3",
      [
        "scripts/release-package.py",
        "--target",
        TARGET,
        "--wheel",
        wheel,
        "--out",
        EARLIER,
        "--tag",
        TAG,
        "--sbom",
        platformSbom(EARLIER, TARGET),
      ],
      { cwd: ROOT, stdio: "pipe" },
    );
    for (const artifact of linuxPlan.artifacts)
      assert.notEqual(
        sha256Of(carrierIn(EARLIER, artifact)),
        sha256Of(staged(artifact)),
        `the earlier attempt's ${artifact.kind} is another file`,
      );
  });
  after(() => {
    if (EARLIER) rmSync(EARLIER, { recursive: true, force: true });
  });

  async function services(extra = {}) {
    const dir = scratch("rerun");
    const gh = githubDouble(dir, TAG);
    const registries = await registryDoubles(dir);
    const env = { ...releaseEnv({ gh, registries, home: dir }), ...extra };
    const step = (out, ...args) =>
      recipe("linux", [...args, "--out", out], env);
    const writes = () => ({
      registries: registries.uploads(),
      release: gh.uploads().length,
    });
    const close = async () => {
      await registries.close();
      rmSync(dir, { recursive: true, force: true });
    };
    return { gh, registries, step, writes, close };
  }
  const release = (s, artifact) =>
    readFileSync(join(s.gh.assets, artifact.file));

  test("keeps everything the earlier attempt published, says so with both digests, and verifies that build", async () => {
    const s = await services();
    try {
      for (const registry of ["npm", "pypi", "github"]) {
        const run = s.step(EARLIER, "upload", registry);
        assert.equal(run.status, 0, run.output);
      }
      const landed = s.writes();

      const said = [];
      for (const registry of ["npm", "pypi", "github"]) {
        const run = s.step(OUT, "upload", registry);
        assert.equal(run.status, 0, `${registry}: ${run.output}`);
        said.push(run.stdout);
      }
      const [npm, pypi, github] = said;
      assert.ok(
        npm.includes(
          `npm already holds ${PACKAGE}@${VERSION} from an earlier attempt of ${TAG} (${integrityOf(carrierIn(EARLIER, fileOf("npm")))}, where this build's is ${integrityOf(staged(fileOf("npm")))})`,
        ),
        npm,
      );
      assert.ok(
        pypi.includes(
          `PyPI already holds ${fileOf("wheel").file} from an earlier attempt of ${TAG} (${sha256Of(carrierIn(EARLIER, fileOf("wheel")))}, where this build's is ${sha256Of(staged(fileOf("wheel")))})`,
        ),
        pypi,
      );
      assert.ok(
        github.includes(
          `the Release already holds ${fileOf("archive").file} and ${fileOf("checksum").file} from an earlier attempt of ${TAG} (${sha256Of(carrierIn(EARLIER, fileOf("archive")))}, where this build's is ${sha256Of(staged(fileOf("archive")))}); kept`,
        ),
        github,
      );
      assert.deepEqual(s.writes(), landed, "nothing was uploaded or replaced");

      const verified = s.step(OUT, "verify");
      assert.equal(verified.status, 0, verified.output);
      assert.match(
        verified.stdout,
        /the Release serves .* from an earlier attempt .*; installing and running that build/,
      );
      assert.match(
        verified.stdout,
        /PyPI serves .* from an earlier attempt .*; installing and running that build/,
      );
      assert.doesNotMatch(verified.stdout, /more than one build/);
      assert.match(
        verified.stdout,
        /installed from the Release and PyPI and ran/,
      );
      assert.ok(
        release(s, fileOf("archive")).equals(
          readFileSync(carrierIn(EARLIER, fileOf("archive"))),
        ),
        "the Release still serves the earlier attempt's archive",
      );
    } finally {
      await s.close();
    }
  });

  test("replaces a Release pair the earlier attempt left half uploaded, and verify reports the registries serving two builds", async () => {
    const s = await services();
    try {
      for (const registry of ["npm", "pypi"]) {
        const run = s.step(EARLIER, "upload", registry);
        assert.equal(run.status, 0, run.output);
      }
      s.gh.failUploads(fileOf("checksum").file);
      const half = s.step(EARLIER, "upload", "github");
      assert.notEqual(half.status, 0, half.output);
      s.gh.healUploads();
      assert.deepEqual(readdirSync(s.gh.assets), [fileOf("archive").file]);

      for (const registry of ["npm", "pypi"])
        assert.equal(s.step(OUT, "upload", registry).status, 0);
      const github = s.step(OUT, "upload", "github");
      assert.equal(github.status, 0, github.output);
      assert.ok(
        github.stdout.includes(
          `the Release held ${fileOf("archive").file} from an earlier attempt of ${TAG}; replaced with this build's, because the Release held only part of that attempt's pair`,
        ),
        github.stdout,
      );
      for (const kind of ["archive", "checksum"])
        assert.ok(
          release(s, fileOf(kind)).equals(readFileSync(staged(fileOf(kind)))),
          `the Release serves this build's ${kind}`,
        );

      const verified = s.step(OUT, "verify");
      assert.equal(verified.status, 0, verified.output);
      assert.match(
        verified.stdout,
        new RegExp(
          `^release linux: ${TARGET} is served as more than one build: the Release [0-9a-f]{12}…, PyPI [0-9a-f]{12}…;`,
          "m",
        ),
      );
    } finally {
      await s.close();
    }
  });

  test("replaces the earlier attempt's Release pair when neither PyPI nor npm holds that build", async () => {
    const s = await services({ PYPI_PUBLISH: "false", NPM_PUBLISH: "false" });
    try {
      assert.equal(s.step(EARLIER, "upload", "github").status, 0);
      const github = s.step(OUT, "upload", "github");
      assert.equal(github.status, 0, github.output);
      assert.ok(
        github.stdout.includes(
          `the Release held ${fileOf("archive").file} and ${fileOf("checksum").file} from an earlier attempt of ${TAG}; replaced with this build's, because neither PyPI nor npm holds that attempt's ${TARGET} build`,
        ),
        github.stdout,
      );
      const verified = s.step(OUT, "verify");
      assert.equal(verified.status, 0, verified.output);
      assert.doesNotMatch(
        verified.stdout,
        /earlier attempt|more than one build/,
      );
    } finally {
      await s.close();
    }
  });
});
