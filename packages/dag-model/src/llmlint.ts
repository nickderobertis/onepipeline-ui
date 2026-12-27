// llmlint: ignore-file[code_lands_in_the_domain_that_owns_it] this repository keeps every read-API record's parser in `@onepipeline-ui/dag-model`, as the runs, agents and budget records are, and `docs/dag-ui.md` holds the app to declaring no schema of its own.
import { z } from "zod";

/**
 * What llmlint decided in one session of a run (`docs/contract.md`, "llmlint
 * results").
 *
 * The run is llmlint's own document. This checks only what is read of it here, to say
 * whose session it was and whether its links are made; what draws it is `@llmlint/ui`,
 * which holds the whole document to llmlint's own schema first.
 */
const name = z.string().min(1);
const count = z.number().int().nonnegative();
const time = z.iso.datetime({ offset: true });

const runSchema = z.looseObject({
  id: name,
  discovered_by: z.literal("local"),
  conversations: z.array(z.looseObject({ rules: z.array(name) })),
  rule_set: z
    .looseObject({
      rules: z.array(
        z.looseObject({
          url: z.string().nullable(),
          source: z.looseObject({ repository: z.string().nullable() }),
        }),
      ),
    })
    .nullable(),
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
