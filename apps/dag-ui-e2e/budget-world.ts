import { execFileSync } from "node:child_process";
import {
  existsSync,
  mkdirSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { join } from "node:path";
import { z } from "zod";
import type { Node, Writing } from "./budget-story";
import { type FixtureServer, startFixtureServer } from "./fixture-server";

/**
 * A host whose runs changed repositories that measure budgets.
 *
 * The runs, the histories and the results are written by the crate's own writers
 * (`examples/budget-corpus.rs`): journals as the engine and `onevcs` write them,
 * and onebudgetspec's own files from its own generator, which the real server
 * reads through onebudgetspec's own provider protocol. A journey writes more
 * while it is served, which is how a result arrives late.
 */

const WRITER = join(
  import.meta.dirname,
  "../../target/dag-ui-api/debug/examples/budget-corpus",
);

const factsSchema = z.object({
  published: z.string().min(1),
  runs: z.string().min(1),
});
const commitsSchema = z.record(z.string(), z.array(z.string().length(40)));

const check = (finished: boolean) => (finished ? "finished" : "running");

/** A node as the writer reads one: what it changed apart from where it stands. */
const node = ({
  id,
  settled,
  checked,
  repository,
  heads,
  landed_at,
}: Node) => ({
  id,
  standing: settled ? "settled" : "working",
  check: checked === undefined ? undefined : check(checked),
  change:
    repository === undefined ? undefined : { repository, heads, landed_at },
});

export interface BudgetWorld {
  readonly server: FixtureServer;
  /** The directory its runs are recorded under. */
  readonly runs: string;
  /** Write more of it, and answer each named repository's commits, oldest first. */
  readonly write: (
    more: Writing,
  ) => Readonly<Record<string, readonly string[]>>;
  /**
   * Have the server judge every run written so far, as an earlier visit would have. A
   * run's first judging asks the host's program for each result in turn: seconds on a
   * busy machine, which a page about something else would spend its own waits on.
   */
  readonly judged: () => Promise<void>;
  /** Whether the repositories' host can be reached. */
  readonly reachable: (reachable: boolean) => void;
  /** Have the host's every answer take this long to arrive. */
  readonly slow: (milliseconds: number) => void;
  /** How many requests the repositories' host was sent. */
  readonly asked: () => number;
}

/** Start a server over `world`, its looks answered anew after `quietSeconds`. */
export async function startBudgetWorld(
  name: string,
  world: Writing,
  {
    quietSeconds = 0,
    env = {},
    endsAt,
  }: {
    readonly quietSeconds?: number;
    readonly env?: Readonly<Record<string, string>>;
    /** The instant the newest commit was made, where it is not now. */
    readonly endsAt?: string;
  } = {},
): Promise<BudgetWorld> {
  const server = await startFixtureServer(
    `budgets-${name}`,
    ["--budgets-corpus"],
    { ONEBUDGETSPEC_UI_QUIET_SECONDS: String(quietSeconds), ...env },
  );
  const { published, runs } = factsSchema.parse(server.facts);
  const written = new Set<string>();
  const write = (more: Writing) => {
    for (const { run } of more.runs ?? []) written.add(run);
    return commitsSchema.parse(
      JSON.parse(
        execFileSync(WRITER, {
          input: JSON.stringify({
            published,
            runs_root: runs,
            ...more,
            runs: more.runs?.map(({ run, nodes }) => ({
              run,
              nodes: nodes.map(node),
            })),
            checks: more.checks?.map(({ finished, ...one }) => ({
              ...one,
              check: check(finished),
            })),
          }),
          encoding: "utf8",
        }),
      ),
    );
  };
  for (const { repository } of endsAt === undefined
    ? []
    : (world.repositories ?? [])) {
    const directory = join(published, repository.replace("/", "__"));
    mkdirSync(directory, { recursive: true });
    writeFileSync(join(directory, "published-at"), String(endsAt));
  }
  write(world);
  const log = join(published, "asked.log");
  return {
    server,
    runs,
    write,
    judged: async () => {
      for (const run of written) {
        const path = `/api/v2/runs/${run}/budgets`;
        const answer = await fetch(`${server.origin}${path}`);
        if (!answer.ok)
          throw new Error(`${path} answered ${answer.status} for ${name}`);
        await answer.arrayBuffer();
      }
    },
    reachable: (reachable) => {
      const down = join(published, "down");
      if (reachable) rmSync(down);
      else writeFileSync(down, "");
    },
    slow: (milliseconds) =>
      writeFileSync(join(published, "slow"), String(milliseconds)),
    asked: () =>
      existsSync(log) ? readFileSync(log, "utf8").split("\n").length - 1 : 0,
  };
}
