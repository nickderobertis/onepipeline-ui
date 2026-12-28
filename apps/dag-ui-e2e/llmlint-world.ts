import { execFileSync } from "node:child_process";
import {
  cpSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  renameSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { z } from "zod";
import { type FixtureServer, startFixtureServer } from "./fixture-server";
import { appendRecords } from "./load/journal";

/**
 * A host whose runs' workers linted what they changed.
 *
 * The runs are journals as the engine writes them (`examples/budget-corpus.rs`), and
 * every llmlint run, session and pointer line is recorded by the released llmlint,
 * llmlint-test and oneharness (`tests/support/llmlint/world.mjs`). A journey records
 * more while it is served, which is how a new run arrives.
 */

const REPO = join(import.meta.dirname, "../..");
const RUN_WRITER = join(REPO, "target/dag-ui-api/debug/examples/budget-corpus");
const WORLD = join(REPO, "tests/support/llmlint/world.mjs");
const PLUGINS = join(REPO, "tests/fixtures/llmlint-discovery");
/**
 * What `world.mjs` recorded once of one lint, five of twelve rules failing, for the
 * gallery: the ids and times a lint gives itself would be in the pixels.
 */
const RECORDED = join(import.meta.dirname, "fixtures/llmlint-recorded");
/** Where that recording says its sessions are, which a copy of it is elsewhere than. */
const RECORDED_AT = "/srv/storefront";

export const LINT_RUN = "storefront-run";
export const LINT_NODE = "payment";
/** The run of a lint whose run is no longer here. */
const REMOVED_RUN = "removed-run";

const servedSchema = z.object({
  published: z.string().min(1),
  runs: z.string().min(1),
});
const recordedSchema = z.object({
  runs: z.record(z.string(), z.string().nullable()),
  suites: z.record(z.string(), z.string().nullable()),
  history: z.string().min(1),
  suite_history: z.string().min(1),
  llmlint: z.string().min(1),
  llmlint_test: z.string().min(1),
  oneharness: z.string().min(1),
  onevcs: z.string().min(1),
  onevcs_before_link: z.string().min(1),
});
type Recorded = z.infer<typeof recordedSchema>;

/** One lint a worker ran, as `world.mjs` reads one. */
export interface Lint {
  readonly id: string;
  readonly repository?: string;
  /** How many of the repository's own rules fail, and how many pass. */
  readonly failing: number;
  readonly passing: number;
  /** How many rules it takes from acme/shared-rules, of which the first fails. */
  readonly shared?: number;
  /** How many rules one session judges. */
  readonly batch?: number;
  /** Lints with the same word start at one moment in one directory. */
  readonly together?: string;
  readonly recorded?: boolean;
  /** Whether the run's own observer ran it, rather than the node's worker. */
  readonly observer?: boolean;
  /** The conversation of the llmlint member that ran it, where one did. */
  readonly member?: string;
  /** Whether the run it was made in has since been removed from this host. */
  readonly removed?: boolean;
}

export interface Work {
  readonly lints?: readonly Lint[];
  /** Runs of llmlint-test, each over two cases. */
  readonly suites?: readonly string[];
  /** Sessions that are not llmlint's, by their role. */
  readonly workers?: readonly string[];
}

export interface LlmlintWorld {
  readonly server: FixtureServer;
  readonly work: (more: Work) => Pick<Recorded, "runs" | "suites">;
  /**
   * Relay an llmlint member's conversation on the run, as its graph runner does: one
   * turn, and the oneharness session it had where one is given.
   */
  readonly relay: (conversation: string, session?: string) => void;
  /** Put something that is no history where llmlint's is. */
  readonly breakHistory: () => void;
  /** Have the discovery plugins answer that their store cannot be reached. */
  readonly loseSources: () => void;
  readonly stop: () => Promise<void>;
}

/** The entry a tool's own test plugin is registered with, from a copy under `at`. */
function plugin(at: string, tool: string, options: readonly string[]) {
  const folder = join(at, "plugins", tool, "tests/discovery-plugin");
  return JSON.stringify([
    {
      name: "archive",
      command: [
        process.execPath,
        join(folder, "plugin.mjs"),
        join(folder, "documents"),
        ...options,
      ],
    },
  ]);
}

/** Serve one run with one node, whose worker did `work`, or the recorded lint. */
export async function startLlmlintWorld(
  name: string,
  work: Work | "recorded",
  {
    tests = true,
    onevcs = "none",
    discovery,
  }: {
    /** Whether the server has an llmlint-test to run. */
    readonly tests?: boolean;
    readonly onevcs?: "none" | "linking" | "before-link";
    /**
     * Registers each tool's test plugin, told to be as these options say: the option
     * `@worker` stands for the worker's own session, once it is recorded.
     */
    readonly discovery?: readonly string[];
  } = {},
): Promise<LlmlintWorld> {
  const directory = mkdtempSync(join(tmpdir(), `dag-ui-e2e-llmlint-${name}-`));
  const record = (runs: string, more: Work): Recorded => {
    const by = { run: LINT_RUN, node: LINT_NODE };
    mkdirSync(join(runs, REMOVED_RUN), { recursive: true });
    const recorded = recordedSchema.parse(
      JSON.parse(
        execFileSync(process.execPath, [WORLD], {
          input: JSON.stringify({
            directory,
            runs,
            lints: more.lints?.map(({ observer, removed, ...lint }) => ({
              repository: "acme/storefront",
              ...lint,
              ...(observer ? { run: LINT_RUN } : by),
              ...(removed ? { run: REMOVED_RUN } : {}),
            })),
            suites: more.suites?.map((id) => ({
              id,
              repository: "acme/storefront",
              ...by,
            })),
            workers: more.workers?.map((role) => ({ role, ...by })),
          }),
          encoding: "utf8",
        }),
      ),
    );
    rmSync(join(runs, REMOVED_RUN), { recursive: true });
    return recorded;
  };
  // Asked for nothing first, for where a server is to read from.
  const {
    history,
    suite_history,
    llmlint,
    llmlint_test,
    oneharness,
    ...links
  } = record(directory, {});
  cpSync(PLUGINS, join(directory, "plugins"), { recursive: true });
  const program = {
    none: undefined,
    linking: links.onevcs,
    "before-link": links.onevcs_before_link,
  }[onevcs];
  const server = await startFixtureServer(
    `llmlint-${name}`,
    ["--budgets-corpus"],
    {
      FIXTURE_LLMLINT_HISTORY_DIR: history,
      FIXTURE_LLMLINT_TEST_HISTORY__DIR: suite_history,
      // What reads a judge's conversation back: the one that recorded it, never one
      // of another version that this host's PATH happens to hold.
      LLMLINT_ONEHARNESS_BIN: oneharness,
      ...(tests
        ? {
            FIXTURE_LLMLINT_UI_LLMLINT_TEST: llmlint_test,
            // Beside each other where they are installed; here, two packages.
            LLMLINT_TEST_LLMLINT__BIN: llmlint,
          }
        : {}),
      ...(program === undefined ? {} : { FIXTURE_LLMLINT_UI_ONEVCS: program }),
      ...(discovery === undefined
        ? {}
        : {
            FIXTURE_LLMLINT_HISTORY_DISCOVERY: plugin(directory, "", discovery),
            FIXTURE_LLMLINT_TEST_HISTORY__DISCOVERY: plugin(
              directory,
              "llmlint-test",
              discovery,
            ),
          }),
    },
  );
  const { published, runs } = servedSchema.parse(server.facts);
  execFileSync(RUN_WRITER, {
    input: JSON.stringify({
      published,
      runs_root: runs,
      runs: [
        {
          run: LINT_RUN,
          nodes: [
            {
              id: LINT_NODE,
              // A run still open ends at the server's own now, a new picture each day.
              standing: work === "recorded" ? "settled" : "working",
            },
          ],
        },
      ],
    }),
  });
  mkdirSync(join(runs, LINT_RUN), { recursive: true });
  if (work === "recorded") {
    for (const kept of ["history", "sessions"])
      cpSync(join(RECORDED, kept), join(directory, kept), { recursive: true });
    writeFileSync(
      join(runs, LINT_RUN, "oneharness-sessions.jsonl"),
      readFileSync(join(RECORDED, "pointers.jsonl"), "utf8").replaceAll(
        `${RECORDED_AT}/sessions`,
        join(directory, "sessions"),
      ),
    );
  } else record(runs, work);
  if (discovery?.includes("@worker")) {
    const [worker] = sessionsIn(runs).filter(({ role }) => role === "worker");
    // The plugins are registered by now, so what they read their options by changes.
    for (const tool of ["", "llmlint-test"]) {
      const program = join(
        directory,
        "plugins",
        tool,
        "tests/discovery-plugin/plugin.mjs",
      );
      writeFileSync(
        program,
        readFileSync(program, "utf8").replace(
          "process.argv.slice(2)",
          `process.argv.slice(2).map((option) => option === "@worker" ? ${JSON.stringify(worker?.session)} : option)`,
        ),
      );
    }
  }
  return {
    server,
    work: (more) => record(runs, more),
    relay: (conversation, session) => {
      const journal = join(runs, LINT_RUN, "events.jsonl");
      const labels = {
        run_id: LINT_RUN,
        node: LINT_NODE,
        member: "llmlint",
        role: "llmlint",
        session: conversation,
      };
      const ts = new Date().toISOString();
      const records = [
        {
          kind: "turn-started",
          payload: {
            turn: 1,
            role: "assistant",
            instruction: "Judge the change.",
            started_at: ts,
          },
        },
        ...(session === undefined
          ? []
          : [
              {
                kind: "oneharness-session",
                payload: {
                  role: "agent",
                  turn: 1,
                  identity: "claude-code",
                  history_id: "01a00d0f-c094-7660-b26c-8a53baaf9c3b",
                  history_dir: join(directory, "sessions"),
                  history_project: "acme",
                  history_session: session,
                },
              },
            ]),
        {
          kind: "turn-message",
          payload: { turn: 1, role: "assistant", text: "Judged." },
        },
      ];
      appendRecords(
        journal,
        records.map((record, seq) => ({
          v: 1,
          ts,
          stream: conversation,
          seq,
          source: "agentgraph",
          labels,
          artifacts: [],
          ...record,
        })),
      );
    },
    breakHistory: () => {
      rmSync(history, { recursive: true });
      writeFileSync(history, "no history");
    },
    loseSources: () => {
      // Each plugin goes on as itself, told to find its service unreachable.
      for (const tool of ["", "llmlint-test"]) {
        const plugin = join(
          directory,
          "plugins",
          tool,
          "tests/discovery-plugin/plugin.mjs",
        );
        renameSync(plugin, join(dirname(plugin), "reachable.mjs"));
        writeFileSync(
          plugin,
          'process.argv.push("--as", "unreachable");\nawait import("./reachable.mjs");\n',
        );
      }
    },
    stop: async () => {
      await server.stop();
      rmSync(directory, { recursive: true, force: true });
    },
  };
}

interface Session {
  readonly session: string;
  readonly role: string;
  readonly historyId: string;
}

/** The sessions the run launched, as its pointer file names them. */
export const sessionsOf = (world: LlmlintWorld): readonly Session[] =>
  sessionsIn(servedSchema.parse(world.server.facts).runs);

function sessionsIn(runs: string): readonly Session[] {
  const line = z.object({
    history_session: z.string().min(1),
    history_id: z.string().min(1),
    labels: z.object({ role: z.string().min(1) }),
  });
  return readFileSync(join(runs, LINT_RUN, "oneharness-sessions.jsonl"), "utf8")
    .trimEnd()
    .split("\n")
    .map((text) => line.parse(JSON.parse(text)))
    .map(({ history_session, history_id, labels }) => ({
      session: history_session,
      role: labels.role,
      historyId: history_id,
    }));
}
