// llmlint: ignore-file[code_lands_in_the_domain_that_owns_it] this repository keeps every read-API record's parser in `@onepipeline-ui/dag-model`, as the runs, agents and budget records are, and `docs/dag-ui.md` holds the app to declaring no schema of its own.
import type { HistoryRun } from "@llmlint/sdk/types";
import { z } from "zod";

/**
 * What llmlint decided in one session of a run (`docs/contract.md`, "llmlint
 * results").
 *
 * The run is llmlint's own document, so its type is the one its SDK generates from
 * its schema; the parser here checks the fields a page reads and hands the document
 * on under that type. `llmlint.test.ts` parses this repository's served golden.
 */
export type { HistoryRun };

const text = z.string();
const name = text.min(1);
const count = z.number().int().nonnegative();
const time = z.iso.datetime({ offset: true });
const line = z.number().int().positive().nullable();

const outcome = z.enum([
  "pass",
  "fail",
  "not_relevant",
  "skipped",
  "ignored",
  "errored",
]);
const sourceShape = z.object({
  id: text,
  kind: name,
  repository: name.nullable(),
  path: name.nullable(),
  ref: name.nullable(),
  version: name.nullable(),
  url: text.nullable(),
});
const runShape = z.object({
  schema_version: z.literal(1),
  id: name,
  timestamp: time,
  repository: name.nullable(),
  counts: z.object({
    pass: count,
    fail: count,
    not_relevant: count,
    skipped: count,
    ignored: count,
    errored: count,
  }),
  diff: z
    .object({
      files: z.array(
        z.object({
          path: name,
          added: count.nullable(),
          removed: count.nullable(),
        }),
      ),
    })
    .nullable(),
  harness_labels: z.record(text, text),
  recorded: name,
  discovered_by: z.literal("local"),
  rule_set: z
    .object({
      rules: z.array(
        z.object({
          id: name,
          name,
          line,
          url: text.nullable(),
          source: sourceShape,
        }),
      ),
    })
    .nullable(),
  outcomes: z.array(
    z.object({
      rule_id: name,
      outcome,
      rationale: text.nullable(),
      violations: z.array(
        z.object({
          file: name.nullable(),
          line,
          end_line: line,
          message: text.nullable(),
        }),
      ),
      conversations: z.array(count),
    }),
  ),
  errors: z.array(text),
  conversations: z.array(z.object({ rules: z.array(name) })),
});

const runSchema = z.unknown().transform((value, context): HistoryRun => {
  const checked = runShape.safeParse(value);
  if (!checked.success) {
    for (const issue of checked.error.issues)
      context.addIssue({
        code: "custom",
        message: issue.message,
        path: issue.path,
      });
    return z.NEVER;
  }
  // `runShape` held every field a page reads; the rest is llmlint's own schema's.
  return value as HistoryRun;
});

const envelope = {
  api_version: z.literal(2),
  telemetry_schema_version: count,
  observed_at: time,
};

/** `GET /api/v2/runs/{run}/llmlint`: the llmlint run one session was a judge of. */
export const sessionLlmlintSchema = z.discriminatedUnion("state", [
  z.looseObject({
    ...envelope,
    session: name,
    state: z.literal("recorded"),
    /** Which of the run's conversations the session is. */
    conversation: count,
    run: runSchema,
    /** The suite run and case that made it, where a test did. */
    test: z.looseObject({ suite: name, case: name }).optional(),
  }),
  z.looseObject({
    ...envelope,
    session: name,
    state: z.literal("not-recorded"),
    reason: name,
  }),
  z.looseObject({
    ...envelope,
    session: name,
    state: z.literal("unavailable"),
    reason: name,
  }),
]);
export type SessionLlmlint = z.infer<typeof sessionLlmlintSchema>;

/** The `role` llmlint labels each session of its own judges with. */
export const LLMLINT_ROLE = "llmlint";

export const LLMLINT_PATHS = {
  session: (runId: string) =>
    `/api/v2/runs/${encodeURIComponent(runId)}/llmlint`,
  /** llmlint-ui's own routes, mounted as they are. */
  mounted: "/api/v2/llmlint",
} as const;
