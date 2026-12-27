// The instrumented tiers start together, and each needs the compiler forwarder
// `scripts/coverage-unit.sh` compiles when it is missing. Several compiling it at
// once overwrite each other's object files, so the recipe they all go through has
// one of them compile it. Driven over a one-crate workspace with the real script,
// recipe, cargo and rustc; the shim only records each compile, holds it open long
// enough for a second to overlap it, and leaves a process running after it, as cargo
// does when it starts a compiler cache's server.
import assert from "node:assert/strict";
import { execFile, execFileSync } from "node:child_process";
import {
  chmodSync,
  copyFileSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { delimiter, join } from "node:path";
import { test } from "node:test";
import { promisify } from "node:util";

const run = promisify(execFile);
const STARTS = 6;

function workspace() {
  const cwd = mkdtempSync(join(tmpdir(), "coverage-forwarder-"));
  for (const dir of ["scripts", "src", "shim"]) mkdirSync(join(cwd, dir));
  for (const file of ["justfile", "scripts/coverage-unit.sh"])
    copyFileSync(file, join(cwd, file));
  writeFileSync(
    join(cwd, "Cargo.toml"),
    '[package]\nname = "one"\nversion = "0.0.0"\nedition = "2021"\n',
  );
  writeFileSync(
    join(cwd, "Cargo.lock"),
    'version = 4\n\n[[package]]\nname = "one"\nversion = "0.0.0"\n',
  );
  writeFileSync(join(cwd, "src/lib.rs"), "");
  copyFileSync("rust-toolchain.toml", join(cwd, "rust-toolchain.toml"));
  const rustc = execFileSync("rustup", ["which", "rustc"], {
    encoding: "utf8",
  }).trim();
  writeFileSync(
    join(cwd, "shim/rustc"),
    `#!/usr/bin/env bash
case " $* " in
*" coverage_rustc "*) echo compiled >>"$FORWARDER_COMPILES"; sleep 0.5
  sleep 120 >/dev/null 2>&1 & echo $! >>"$FORWARDER_SERVERS" ;;
esac
exec '${rustc}' "$@"
`,
  );
  chmodSync(join(cwd, "shim/rustc"), 0o755);
  return cwd;
}

test("tiers that start together compile the coverage forwarder once, and each finds it", {
  skip: process.platform !== "linux",
}, async () => {
  const cwd = workspace();
  const compiles = join(cwd, "compiles");
  const servers = join(cwd, "servers");
  const env = {
    ...process.env,
    PATH: `${join(cwd, "shim")}${delimiter}${process.env.PATH}`,
    FORWARDER_COMPILES: compiles,
    FORWARDER_SERVERS: servers,
  };
  // Bounded well inside the server's life, so a start waiting on it is a failure.
  const start = () =>
    run("just", ["_coverage-forwarder"], { cwd, env, timeout: 60_000 });
  try {
    await Promise.all(Array.from({ length: STARTS }, start));
    assert.equal(readFileSync(compiles, "utf8"), "compiled\n");
    assert.ok(existsSync(join(cwd, "target/llvm-cov-target/coverage-rustc")));

    // A compile that fails is the recipe's failure, and the next start retries it.
    rmSync(join(cwd, "target"), { recursive: true });
    const real = readFileSync(join(cwd, "shim/rustc"), "utf8");
    writeFileSync(
      join(cwd, "shim/rustc"),
      real.replace("sleep 0.5\n", "exit 1\n"),
    );
    await assert.rejects(start(), /could not compile the workspace forwarder/);
    writeFileSync(join(cwd, "shim/rustc"), real);
    await start();
  } finally {
    for (const pid of existsSync(servers)
      ? readFileSync(servers, "utf8").trim().split("\n")
      : [])
      process.kill(Number(pid));
    rmSync(cwd, { recursive: true, force: true });
  }
});
