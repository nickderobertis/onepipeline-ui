/**
 * One repository's budget history, filled under other names.
 *
 * onebudgetspec works a published history out once and keeps what it found: for
 * 10,000 budgets of 200 commits, minutes of one core. Repositories that published
 * the very same under names of the same length differ in their cache by that name
 * alone, so theirs is written from the first's rather than worked out again.
 *
 * This knows how the pinned onebudgetspec lays its cache out, and every fill first
 * holds that to the library itself: the files it wrote for the first repository,
 * framed and sealed again here, must come out byte for byte as it left them, or
 * the timing fails naming the file. The library checks what is written from them
 * as it does its own, so no figure is read off a wrong history.
 */

import { createHash } from "node:crypto";
import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { z } from "zod";

const ENTRY_MAGIC = "onebudgetspec-entry-3\n";
const HISTORY_FILE = "budget-history.json";
const DIGEST_BYTES = 32;
const LENGTH_BYTES = 8;
/** The bytes of each end of a history file its summary's seal reads. */
const SEALED_ENDS = 64 * 1024;

/** What a summary's seal is over, kept in the order the file has it. */
const instant = z.iso.datetime().nullable();
const summarySchema = z.strictObject({
  seal: z.string().nullable(),
  runs: z.array(z.string()),
  commits: z.array(z.string()),
  newest: z.string().nullable(),
  oldest_completed: instant,
  base_ref: z.string().nullable(),
  newest_committed_at: instant,
});

const sha256 = (...parts: Buffer[]) => {
  const hash = createHash("sha256");
  for (const part of parts) hash.update(part);
  return hash.digest();
};

const length = (bytes: number) => {
  const written = Buffer.alloc(LENGTH_BYTES);
  written.writeBigUInt64LE(BigInt(bytes));
  return written;
};

/** `entry` with the digest of each file it holds, and the files. */
function digested(entry: Buffer): Map<string, Buffer> {
  if (!entry.subarray(0, ENTRY_MAGIC.length).equals(Buffer.from(ENTRY_MAGIC)))
    throw new Error(
      "onebudgetspec no longer frames a cached entry as this fill does; ACTION: follow the pinned onebudgetspec-core's Bundle::to_bytes",
    );
  const files = new Map<string, Buffer>();
  let at = ENTRY_MAGIC.length;
  const take = (bytes: number) => {
    const from = at;
    if (!Number.isSafeInteger(bytes) || bytes > entry.length - from)
      throw new Error(
        `a cached entry says ${bytes} bytes follow byte ${from} of its ${entry.length}`,
      );
    at += bytes;
    return entry.subarray(from, at);
  };
  while (at < entry.length) {
    const name = take(Number(take(LENGTH_BYTES).readBigUInt64LE())).toString();
    const digest = take(DIGEST_BYTES);
    const content = take(Number(take(LENGTH_BYTES).readBigUInt64LE()));
    sha256(content).copy(digest);
    files.set(name, content);
  }
  return files;
}

/** `summary` sealed over `history`, the file it is of. */
function sealed(summary: string, history: Buffer): string {
  const said = summarySchema.parse(JSON.parse(summary));
  const fingerprint = sha256(
    length(history.length),
    history.subarray(0, SEALED_ENDS),
    history.subarray(-SEALED_ENDS),
  ).toString("hex");
  const seal = sha256(
    Buffer.from(
      JSON.stringify([
        fingerprint,
        said.runs,
        said.commits,
        said.newest,
        said.oldest_completed,
        said.base_ref,
        said.newest_committed_at,
      ]),
    ),
  ).toString("hex");
  return JSON.stringify({ ...said, seal });
}

/** Fail unless `written`, the library's own files, are what this makes of them. */
function heldToProducer(written: ReadonlyMap<string, string>): void {
  for (const [file, text] of written) {
    if (file.split("%2f")[1] !== "entry") continue;
    const again = Buffer.from(text, "latin1");
    const history = digested(again).get(HISTORY_FILE);
    const summary = written.get(file.replace("%2fentry%2f", "%2fsummary%2f"));
    if (
      history === undefined ||
      summary === undefined ||
      again.toString("latin1") !== text ||
      sealed(summary, history) !== summary
    )
      throw new Error(
        `${file} is not framed and sealed as this fill does; ACTION: follow the pinned onebudgetspec-core's own cache layout`,
      );
  }
}

/**
 * Give each of `others` what the cache under `cache` holds of `repository`'s
 * history. Every name is as long as the first's, since the files state lengths.
 */
// llmlint: ignore-block[e2e_not_mocked, tests_mirror_real_usage] allowed by manager ruling a67: the subject of the timing is a filled cache, not its filling: one repository's is filled through the real refresh, and working the other nineteen out the same way is an hour of one core for byte-identical files, which onebudgetspec checks here as it does its own.
export function fillAlike(
  cache: string,
  repository: string,
  others: readonly string[],
): void {
  const key = (name: string) =>
    encodeURIComponent(name).replaceAll("%2F", "%2f");
  for (const kept of ["layout-1/values", "onepipeline-ui/layout-1/values"]) {
    const directory = join(cache, "onebudgetspec", kept);
    const held = readdirSync(directory)
      .filter((file) => file.includes(`%2f${key(repository)}%2f`))
      // A change's own result is its repository's alone.
      .filter((file) => !file.includes("%2fresult-"))
      .map((file) => ({
        file,
        text: readFileSync(join(directory, file), "latin1"),
      }));
    heldToProducer(new Map(held.map(({ file, text }) => [file, text])));
    for (const other of others) {
      if (other.length !== repository.length)
        throw new Error(`${other} is not as long a name as ${repository}`);
      const named = new Map(
        held.map(({ file, text }) => [
          file,
          Buffer.from(text.replaceAll(repository, other), "latin1"),
        ]),
      );
      for (const [file, bytes] of named) {
        const [, kind, , , entry] = file.split("%2f");
        if (kind === "summary") continue;
        if (kind === "entry") {
          const history = digested(bytes).get(HISTORY_FILE);
          const summary = file.replace("%2fentry%2f", "%2fsummary%2f");
          const said = named.get(summary);
          if (!history || !said)
            throw new Error(`${entry} holds no history with a summary`);
          writeFileSync(
            join(directory, summary.replace(key(repository), key(other))),
            sealed(said.toString("latin1"), history),
          );
        }
        writeFileSync(
          join(directory, file.replace(key(repository), key(other))),
          bytes,
        );
      }
    }
  }
}
// llmlint: ignore-end[e2e_not_mocked, tests_mirror_real_usage]
