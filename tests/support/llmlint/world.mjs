#!/usr/bin/env node
/**
 * Lint made-up repositories as the workers of a run do, for the journeys over what
 * llmlint decided: the released llmlint, llmlint-test and oneharness that bun.lock
 * pins, each started with the history, labels and pointer file the engine gives a
 * dispatch, so every session a journey opens is one oneharness recorded. Only the
 * billed model program is stood in for (`claude.mjs`).
 *
 * One JSON `World` on stdin, and on stdout what each lint and suite was recorded as.
 * Asked again it adds. Exits 0 once all is recorded, 2 for a world it cannot read,
 * and 1, naming the program, where one of them failed.
 *
 * World:
 *   directory     everything but the runs is written under it
 *   runs          the runs root, whose runs are already written
 *   lints         [{id, run, node, repository, failing, passing, shared, batch,
 *                   recorded, rules, member}], those with one `together` started at one moment
 *   suites        [{id, run, node, repository}]
 *   workers       [{run, node, role}]: a session that is not llmlint's
 *
 * A `node` left out is the run's own observer. `failing` and `passing` count the repository's own rules, and `shared` those it takes
 * from acme/shared-rules, of which the first fails; `batch` is how many rules one
 * session judges, and `recorded: false` turns llmlint's history off. Its rules are its
 * own file's, which is part of what llmlint knows a rule by, unless `rules` names the
 * file that lints of one repository share. `member` is the conversation of the graph's
 * llmlint member that ran it, as its runner labels the sessions it starts.
 */
import { spawn, spawnSync } from "node:child_process";
import {
  existsSync,
  mkdirSync,
  readFileSync,
  realpathSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";

const HERE = import.meta.dirname;
const require = createRequire(import.meta.url);
const BIN = join(HERE, "../../../node_modules/.bin");
const CLAUDE = join(HERE, "claude.mjs");

/**
 * The program a package holds for this host, without the launcher in front of it, which
 * needs a `node` that a journey's server is given none of.
 */
function programOf(launcher, name, family = launcher) {
  const { platform, arch } = process;
  const from = createRequire(require.resolve(`${launcher}/package.json`));
  return from.resolve(`${family}-${platform}-${arch}/bin/${name}`);
}

function refuse(why) {
  process.stderr.write(`llmlint-world: ${why}\n`);
  process.exit(2);
}

const world = (() => {
  try {
    return JSON.parse(readFileSync(0, "utf8"));
  } catch (error) {
    return refuse(`stdin is no JSON world: ${error.message}`);
  }
})();
if (typeof world.directory !== "string" || typeof world.runs !== "string")
  refuse("a world names its `directory` and its `runs`");
mkdirSync(world.directory, { recursive: true });
// As the programs spell it: macOS keeps its temporary folder behind a link.
const root = realpathSync.native(world.directory);
const at = (...path) => join(root, ...path);

const HOME = at("home");
const HISTORY = at("history");
const SUITES = at("suites");
const SESSIONS = at("sessions");
mkdirSync(HOME, { recursive: true });

/** Whatever the caller's own shell says to these tools stays out of the world. */
const STEERS = /^(?:LLMLINT|ONEHARNESS|ONEPIPELINE|ONEVCS|GIT|XDG)_/u;
const base = {
  ...Object.fromEntries(
    Object.entries(process.env).filter(([name]) => !STEERS.test(name)),
  ),
  HOME,
  GIT_CONFIG_NOSYSTEM: "1",
  LLMLINT_HISTORY_DIR: HISTORY,
  LLMLINT_TEST_HISTORY__DIR: SUITES,
  LLMLINT_TEST_LLMLINT__BIN: join(BIN, "llmlint"),
  LLMLINT_TEST_JUDGE__ONEHARNESS_BIN: join(BIN, "oneharness"),
  LLMLINT_ONEHARNESS_BIN: join(BIN, "oneharness"),
  ONEHARNESS_HARNESSES: "claude-code",
  ONEHARNESS_BIN_CLAUDE_CODE: CLAUDE,
  ONEHARNESS_HISTORY: "1",
  ONEHARNESS_HISTORY_DIR: SESSIONS,
};

/** What the engine tells a dispatch of `node`, or the run's own observer, beside `base`. */
const dispatched = ({ run, node, member }) => ({
  ONEHARNESS_HISTORY_POINTER_FILE: join(
    world.runs,
    run,
    "oneharness-sessions.jsonl",
  ),
  ONEHARNESS_HISTORY_LABELS: [
    `onepipeline.run_id=${run}`,
    ...(node === undefined
      ? ["onepipeline.scope=observer"]
      : [
          `onepipeline.node=${node}`,
          "onepipeline.scope=node",
          "onepipeline.attempt=1",
        ]),
    ...(member === undefined ? [] : [`session=${member}`]),
  ].join(","),
});

/** Run one program to its end, `codes` being the ways it may end. */
function run(program, args, { cwd = root, env = {}, codes = [0], input } = {}) {
  const ended = spawnSync(program, args, {
    cwd,
    env: { ...base, ...env },
    encoding: "utf8",
    input,
  });
  if (!codes.includes(ended.status)) failed(program, args, ended);
  return ended.stdout;
}

function failed(program, args, { status, stderr, error }) {
  process.stderr.write(
    `llmlint-world: ${program} ${args.join(" ")} ended ${status}: ${error?.message ?? stderr}\n`,
  );
  process.exit(1);
}

const git = (repository, ...args) =>
  run("git", ["-C", at(repository), ...args]).trim();

function write(repository, files) {
  for (const [path, text] of Object.entries(files)) {
    mkdirSync(dirname(at(repository, path)), { recursive: true });
    writeFileSync(at(repository, path), text);
  }
}

function commit(repository, message) {
  git(repository, "add", "-A");
  git(
    repository,
    ...["-c", "user.name=Robin", "-c", "user.email=robin@example.com"],
    ...["-c", "commit.gpgsign=false", "commit", "-qm", message],
  );
  // What `origin` holds is what a link can lead to.
  git(repository, "update-ref", "refs/remotes/origin/main", "HEAD");
  return git(repository, "rev-parse", "HEAD");
}

const named = (kind, count, first = 1) =>
  Array.from(
    { length: count },
    (_, at) => `${kind}_${String(at + first).padStart(3, "0")}`,
  );

const declared = (names) =>
  names
    .map(
      (name) =>
        `  - name: ${name}\n    description: The change keeps to ${name}.\n    rationale: true\n`,
    )
    .join("");

/** Make `repository`, whose first commit every later change is taken from. */
function begin(repository, files) {
  if (existsSync(at(repository))) return;
  mkdirSync(at(repository), { recursive: true });
  git(repository, "init", "-q", "-b", "main");
  git(
    repository,
    ...["remote", "add", "origin", `https://github.com/${repository}.git`],
  );
  write(repository, files);
  commit(repository, "Begin");
}

const START = "fn total(cents: &[u64]) -> u64 {\n    cents.iter().sum()\n}\n";
const LINES = 24;
const CHANGED = `${START}${Array.from({ length: LINES }, (_, line) => `// step ${line + 1} of the payment\n`).join("")}`;
const SHARED = "acme/shared-rules";

/** The rules file of `shared` rules, one for each count, at the version it is. */
function sharedRules(shared) {
  begin(SHARED, { "README.md": "Rules the acme repositories share.\n" });
  const path = `rules/shared-${shared}.yml`;
  if (!existsSync(at(SHARED, path))) {
    write(SHARED, {
      [path]: `version: "1.2"\nrules:\n${declared(named("shared", shared))}`,
    });
    commit(SHARED, `Declare ${shared} rules`);
  }
  return at(SHARED, path);
}

const verdict = (line) => ({
  holds: false,
  rationale: "The payment step does not say what the shopper can do next.",
  violations: [
    {
      file: "src/payment.rs",
      line,
      message: "Say what the shopper can do next.",
    },
  ],
});

/** Set `lint`'s repository as its worker left it, and what its judges will say. */
function prepare(lint) {
  const { id, repository, failing, passing, shared = 0, batch = 20 } = lint;
  const { rules = id } = lint;
  const own = `${repository}/${id}`;
  const failures = named("own", failing);
  // Its own folder, as each worker has its own workspace, unless two share one.
  const folder = lint.together === undefined ? own : `${repository}/together`;
  begin(folder, { "src/payment.rs": START });
  git(
    folder,
    "remote",
    "set-url",
    "origin",
    `https://github.com/${repository}.git`,
  );
  write(folder, { "src/payment.rs": CHANGED });
  const config = at(folder, `llmlint-${rules}.yml`);
  // Beside the change rather than in it: the config is what is judged by.
  writeFileSync(at(folder, ".git/info/exclude"), "llmlint*.yml\n");
  writeFileSync(
    config,
    `version: 1
agents:
  default: { batch_size: ${batch} }
files:
  include: ["src/**"]
${shared > 0 ? `plugins: [${JSON.stringify(sharedRules(shared))}]\n` : ""}rules:
${declared([...failures, ...named("own", passing, failing + 1)])}`,
  );
  const verdicts = at("verdicts", `${id}.json`);
  mkdirSync(dirname(verdicts), { recursive: true });
  writeFileSync(
    verdicts,
    JSON.stringify(
      Object.fromEntries(
        [...failures, ...(shared > 0 ? ["shared_001"] : [])].map(
          (rule, line) => [rule, verdict(4 + line)],
        ),
      ),
    ),
  );
  return {
    lint,
    args: ["--config", config, "--diff", "--format", "json"],
    options: {
      cwd: at(folder),
      env: {
        ...base,
        ...dispatched(lint),
        LLMLINT_WORLD_VERDICTS: verdicts,
        ...(lint.recorded === false ? { LLMLINT_NO_HISTORY: "1" } : {}),
      },
    },
  };
}

/** Lint as prepared; the id llmlint recorded the run under, `null` for none. */
function judge({ lint, args, options }) {
  return new Promise((done) => {
    const program = join(BIN, "llmlint");
    const judging = spawn(program, args, {
      ...options,
      stdio: ["ignore", "pipe", "pipe"],
    });
    const said = { out: "", err: "" };
    judging.stdout.on("data", (text) => (said.out += text));
    judging.stderr.on("data", (text) => (said.err += text));
    judging.on("error", (error) => failed(program, args, { error }));
    judging.on("close", (status) => {
      if (status !== 0 && status !== 1)
        failed(program, args, { status, stderr: said.err });
      const report = JSON.parse(said.out);
      if (report.errors?.length > 0)
        failed(program, args, { status, stderr: report.errors.join("; ") });
      done([lint.id, report.history_id ?? null]);
    });
  });
}

/** Run a suite of two cases over `repository`, as a worker testing its rules does. */
function testRules(suite) {
  const folder = `${suite.repository}/${suite.id}`;
  begin(folder, {
    "src/payment.rs": START,
    "llmlint.yml": `version: 1\nfiles:\n  include: ["src/**"]\nrules:\n${declared(["errors_say"])}`,
  });
  git(
    folder,
    "remote",
    "set-url",
    "origin",
    `https://github.com/${suite.repository}.git`,
  );
  const base = git(folder, "rev-parse", "HEAD");
  write(folder, { "src/payment.rs": CHANGED });
  const changed = commit(folder, "Take payments in steps");
  write(folder, {
    "llmlint-tests/cases.yaml": `schema_version: 1\ncases:\n${[
      "bare_step",
      "named_step",
    ]
      .map(
        (name) =>
          `  - name: ${name}\n    commit: ${changed}\n    base: ${base}\n    expect: [{ rule: errors_say, result: fail }]\n`,
      )
      .join("")}`,
  });
  const verdicts = at("verdicts", `${suite.id}.json`);
  mkdirSync(dirname(verdicts), { recursive: true });
  writeFileSync(verdicts, JSON.stringify({ errors_say: verdict(4) }));
  const report = JSON.parse(
    run(join(BIN, "llmlint-test"), ["run", "--format", "json"], {
      cwd: at(folder),
      env: { ...dispatched(suite), LLMLINT_WORLD_VERDICTS: verdicts },
      codes: [0, 1],
    }),
  );
  return [suite.id, report.history_id ?? null];
}

/** A session of the worker or its judge, recorded beside llmlint's by the same tool. */
function work({ role, ...worker }) {
  run(
    join(BIN, "oneharness"),
    [
      "run",
      "--prompt",
      `Do the ${role}'s part.`,
      "--history-label",
      `role=${role}`,
    ],
    {
      env: {
        ...dispatched(worker),
        ONEHARNESS_BIN_CLAUDE_CODE: join(HERE, "claude-worker.mjs"),
      },
    },
  );
}

const runs = {};
const waves = new Map();
for (const lint of world.lints ?? []) {
  const wave = lint.together ?? lint.id;
  waves.set(wave, [...(waves.get(wave) ?? []), lint]);
}
for (const wave of waves.values())
  Object.assign(
    runs,
    Object.fromEntries(await Promise.all(wave.map(prepare).map(judge))),
  );
for (const worker of world.workers ?? []) work(worker);
const suites = Object.fromEntries((world.suites ?? []).map(testRules));
rmSync(at("verdicts"), { recursive: true, force: true });

process.stdout.write(
  `${JSON.stringify({
    runs,
    suites,
    home: HOME,
    history: HISTORY,
    suite_history: SUITES,
    llmlint: programOf("@llmlint/cli", "llmlint"),
    llmlint_test: programOf("@llmlint/test", "llmlint-test"),
    onevcs: programOf("onevcs-cli", "onevcs"),
    onevcs_before_link: programOf(
      "onevcs-cli-before-link",
      "onevcs",
      "onevcs-cli",
    ),
  })}\n`,
);
