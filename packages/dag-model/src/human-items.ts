// llmlint: ignore-file[code_lands_in_the_domain_that_owns_it] this repository keeps every read-API record's parser in `@onepipeline-ui/dag-model` and every route call in `@onepipeline-ui/telemetry-client` — the runs, channel, host, agents and subscription records live here the same way, and `docs/dag-ui.md` holds the app to declaring no schema or API path of its own — and the plan names these two packages as the ones this change touches. A human-item package of its own would be the only API domain split out of that layout.
import { z } from "zod";
import {
  HUMAN_ITEM_PRIORITIES,
  type HumanItem,
  type HumanItemApprovalAction,
  type HumanItemBatchReceipt,
  type HumanItemCheckStatus,
  type HumanItemChoice,
  type HumanItemDetail,
  type HumanItemExpiryCondition,
  type HumanItemFilter,
  type HumanItemHistoryEntry,
  type HumanItemReceipt,
  type HumanItemView,
} from "./human-items.generated.js";

/**
 * The human-item routes (`docs/contract.md`, "Human items"): the engine's own
 * records, unenveloped. Their types are generated from the engine's exported
 * schemas; the parsers below are annotated with those generated types, so a
 * parser that drifted from the engine's shape is a type error here rather than a
 * second reading of the wire.
 */
export * from "./human-items.generated.js";

export const HUMAN_ITEM_PATHS = {
  list: "/api/human-items",
  item: (id: string) => `/api/human-items/${encodeURIComponent(id)}`,
  answers: "/api/human-items/answers",
  answer: (id: string) => `/api/human-items/${encodeURIComponent(id)}/answer`,
  complete: (id: string) =>
    `/api/human-items/${encodeURIComponent(id)}/complete`,
  dismiss: (id: string) => `/api/human-items/${encodeURIComponent(id)}/dismiss`,
  reopen: (id: string) => `/api/human-items/${encodeURIComponent(id)}/reopen`,
  note: (id: string) => `/api/human-items/${encodeURIComponent(id)}/note`,
} as const;

const nullableString = z.string().nullable();
// Every record is closed, as the engine's `deny_unknown_fields` closes it: a
// field this release does not declare is a refusal, never silently dropped.
/** Prose the engine refuses blank: at least one character that is not space. */
const prose = z.string().regex(/\S/u);

const owner = z.strictObject({
  session: z.string(),
  run: nullableString,
  plan: nullableString,
});

const block = z.discriminatedUnion("scope", [
  z.strictObject({ scope: z.literal("nothing") }),
  z.strictObject({
    scope: z.literal("work"),
    run: z.string(),
    node: z.string(),
  }),
  z.strictObject({ scope: z.literal("plan"), plan: z.string() }),
  z.strictObject({ scope: z.literal("host") }),
]);

/**
 * Whose words an action was, as the engine's `Provenance` spells it. A record
 * that names none — every one written under human-items event schema version 1,
 * and every manager's — is the manager's.
 */
const provenance = z.enum(["manager", "user"]);

/**
 * One condition under which an open item stops mattering, tagged by `when`, as
 * the engine bounds it. A time names exactly one of `at` and `after_seconds`; a
 * stored item always holds `at`, which the item's own rule below says.
 */
const expiryCondition: z.ZodType<HumanItemExpiryCondition> = z
  .discriminatedUnion("when", [
    z.strictObject({
      when: z.literal("time"),
      at: z.iso.datetime({ offset: true }).optional(),
      after_seconds: z.number().int().min(1).optional(),
      reason: prose.optional(),
    }),
    z.strictObject({
      when: z.literal("run"),
      run: prose,
      on: z.enum(["settled", "ended"]),
      reason: prose.optional(),
    }),
    z.strictObject({
      when: z.literal("node"),
      run: prose,
      node: prose,
      reason: prose.optional(),
    }),
    z.strictObject({
      when: z.literal("check"),
      command: z.array(z.string()).min(1),
      cwd: z
        .string()
        .regex(/^(\/|\\|[A-Za-z]:[\\/])/u)
        .optional(),
      timeout_seconds: z.number().int().min(1).max(60).optional(),
      interval_seconds: z.number().int().min(10).max(86400).optional(),
      reason: prose.optional(),
    }),
  ])
  .superRefine((condition, context) => {
    const problem =
      condition.when === "time" &&
      (condition.at === undefined) === (condition.after_seconds === undefined)
        ? "a time names exactly one of at and after_seconds"
        : condition.when === "check" && !/\S/u.test(condition.command[0] ?? "")
          ? "a check's program is not blank"
          : undefined;
    if (problem !== undefined)
      context.addIssue({ code: "custom", message: problem });
  });

const resolution = z.strictObject({
  actor: z.string(),
  on_behalf_of: nullableString,
  text: nullableString,
  choice: nullableString.optional(),
  reason: nullableString,
  provenance: provenance.optional(),
  // Only an expired item's names the condition that held, as the item stored it.
  condition: expiryCondition.nullable().optional(),
});

/** One answer a question offers, as the engine bounds it. */
const choice: z.ZodType<HumanItemChoice> = z.strictObject({
  id: z.string().regex(/^[a-z0-9][a-z0-9-]{0,63}$/u),
  title: z
    .string()
    .regex(/^[^\r\n]*\S[^\r\n]*$/u)
    .refine((title) => [...title].length <= 80),
  description: prose,
});

/**
 * Whether two conditions are the one condition: the engine compares a stored
 * condition with the one an expiry names field by field.
 */
function sameCondition(
  a: HumanItemExpiryCondition,
  b: HumanItemExpiryCondition,
): boolean {
  const fields = (condition: HumanItemExpiryCondition) =>
    JSON.stringify(
      Object.entries(condition).sort(([x], [y]) => (x < y ? -1 : 1)),
    );
  return fields(a) === fields(b);
}

/**
 * Whether an expired item's resolution is the engine's own retirement: no
 * person's words, a reason, and one of the item's own conditions as the one that
 * held — and whether only an expired item's names one; and whether every stored
 * condition is resolved, a time to its `at` and a check to its `cwd`.
 */
function expiryProblem(item: {
  state: string;
  resolution: z.infer<typeof resolution> | null;
  expiry?: readonly HumanItemExpiryCondition[] | undefined;
}): string | undefined {
  const conditions = item.expiry ?? [];
  if (
    conditions.some(
      (condition) =>
        (condition.when === "time" && condition.after_seconds !== undefined) ||
        (condition.when === "check" && condition.cwd === undefined),
    )
  )
    return "a stored condition holds its time's at and its check's cwd";
  const settled = item.resolution;
  const held = settled?.condition ?? undefined;
  if (item.state !== "expired")
    return held === undefined
      ? undefined
      : "only an expired item's resolution names the condition that held";
  if (settled === null) return undefined;
  return settled.actor === "engine" &&
    settled.on_behalf_of === null &&
    settled.text === null &&
    (settled.choice ?? null) === null &&
    (settled.provenance ?? "manager") === "manager" &&
    settled.reason !== null &&
    /\S/u.test(settled.reason) &&
    held !== undefined &&
    conditions.some((condition) => sameCondition(condition, held))
    ? undefined
    : "an expiry is the engine's, with a reason and one of the item's conditions";
}

/**
 * Whether an item's approval reference and the adapter binding beside it agree,
 * as the engine's decoder rules: a binding needs the reference it acts on and
 * names an adapter; a task's binding names no choice, because completing it
 * approves; a question's names the one choice it offers that approves; and a
 * question carries a reference only with such a binding.
 */
function approvalProblem({
  kind,
  approval,
  approval_action: action,
  choices,
}: {
  kind: string;
  approval: unknown;
  approval_action?: HumanItemApprovalAction | null | undefined;
  choices?: readonly HumanItemChoice[] | undefined;
}): string | undefined {
  if (action === undefined || action === null)
    return kind === "question" && approval !== null
      ? "a question carries an approval only with the approval_action naming its choice"
      : undefined;
  if (approval === null)
    return "approval_action requires the approval it acts on";
  const choice = action.choice ?? undefined;
  if (kind === "task")
    return choice === undefined
      ? undefined
      : "a task's approval_action names no choice: its completion approves";
  if (choice === undefined)
    return "a question's approval_action names the choice that approves";
  return (choices ?? []).some(({ id }) => id === choice)
    ? undefined
    : `approval_action.choice ${choice} is not one of this item's choices`;
}

/**
 * Whether `item`'s kind, state, resolution and approval agree, as the engine's
 * own decoder rules: an open item has no resolution and a resolved one has one;
 * a task is completed and a question answered, never the reverse; an answer
 * carries a choice the question offers, text, or both, and no reason, a completion no reason and any comment not blank,
 * a dismissal no text; an expiry is the engine's own; and an approval reference
 * agrees with its adapter binding ({@link approvalProblem}).
 */
function lifecycleProblem(item: {
  kind: string;
  state: string;
  approval: unknown;
  approval_action?: HumanItemApprovalAction | null | undefined;
  resolution: z.infer<typeof resolution> | null;
  choices?: readonly HumanItemChoice[] | undefined;
  expiry?: readonly HumanItemExpiryCondition[] | undefined;
}): string | undefined {
  const expired = expiryProblem(item);
  if (expired !== undefined) return expired;
  const { kind, state, resolution: settled } = item;
  const offered = item.choices ?? [];
  if (kind === "task" && offered.length > 0)
    return "choices are only valid on questions";
  if (new Set(offered.map(({ id }) => id)).size !== offered.length)
    return "a choice id is repeated";
  const picked = settled?.choice ?? undefined;
  if (
    picked !== undefined &&
    (state !== "answered" || !offered.some(({ id }) => id === picked))
  )
    return "a resolution's choice is one this answered question offers";
  const approving = approvalProblem(item);
  if (approving !== undefined) return approving;
  if (state === "open")
    return settled === null ? undefined : "an open item has no resolution";
  if (settled === null) return "a resolved item carries its resolution";
  if (state === "answered")
    return kind === "question" &&
      (settled.text === null
        ? picked !== undefined
        : /\S/u.test(settled.text)) &&
      settled.reason === null
      ? undefined
      : "an answer is a question's, with a choice or text and no reason";
  if (state === "completed")
    return kind === "task" &&
      (settled.text === null || /\S/u.test(settled.text)) &&
      settled.reason === null
      ? undefined
      : "a completion is a task's, with no reason and any comment not blank";
  if (state === "expired") return undefined;
  return settled.text === null ? undefined : "a dismissal carries no text";
}

/** The configured adapter a plan-owned item approves through. */
const approvalAction: z.ZodType<HumanItemApprovalAction> = z.strictObject({
  adapter: prose,
  choice: nullableString.optional(),
});

export const humanItemSchema: z.ZodType<HumanItem> = z
  .strictObject({
    schema_version: z.literal(1),
    id: z.string().min(1),
    dedup_key: z.string(),
    kind: z.enum(["task", "question"]),
    title: prose,
    body: prose,
    choices: z.array(choice).max(6).optional(),
    priority: z.enum(HUMAN_ITEM_PRIORITIES),
    owner,
    block,
    approval: z
      .strictObject({ board_copy: z.string(), key: z.string() })
      .nullable(),
    approval_action: approvalAction.nullable().optional(),
    state: z.enum(["open", "answered", "completed", "dismissed", "expired"]),
    resolution: resolution.nullable(),
    tracker: z.strictObject({ task: z.string(), url: z.url() }).nullable(),
    expiry: z.array(expiryCondition).max(8).optional(),
    created_at: z.string(),
    updated_at: z.string(),
  })
  .superRefine((item, context) => {
    const problem = lifecycleProblem(item);
    if (problem !== undefined)
      context.addIssue({ code: "custom", message: problem });
  });

const node = z.strictObject({
  run: z.string(),
  node: z.string(),
  title: z.string(),
});

const blockedPlan = z.strictObject({
  plan: z.string(),
  count: z.number().int().nonnegative(),
  preview: z.array(node).max(3),
});

const blocked = z.strictObject({
  total: z.number().int().nonnegative(),
  plans: z.array(blockedPlan),
});

/**
 * Whether an impact agrees with its item, as the engine's decoder rules: a
 * non-blocking item reports nothing blocked, each plan appears once with a
 * preview of its first three steps, and the plans' counts sum to the total.
 */
function impactProblem(
  item: HumanItem,
  impact: z.infer<typeof blocked>,
): string | undefined {
  const blocking = item.state === "open" && item.block.scope !== "nothing";
  if (!blocking && (impact.total !== 0 || impact.plans.length > 0))
    return "a non-blocking item reports nothing blocked";
  const plans = new Set(impact.plans.map(({ plan }) => plan));
  if (plans.size !== impact.plans.length) return "a blocked plan appears twice";
  if (
    impact.plans.some(
      ({ count, preview }) => preview.length !== Math.min(count, 3),
    )
  )
    return "a preview is the first three affected steps of its plan";
  const sum = impact.plans.reduce((total, { count }) => total + count, 0);
  return sum === impact.total
    ? undefined
    : "the blocked total is the plans' counts";
}

const reopen = z.strictObject({
  available: z.boolean(),
  reason: nullableString,
});

/**
 * Whether `item` stands for a human step, as the engine reads one: its key names
 * `run:<run>#<node>`, and both its block and its owner are that run's.
 */
function standsForStep({ dedup_key: key, block: at, owner: by }: HumanItem) {
  return (
    at.scope === "work" &&
    key === `run:${at.run}#${at.node}` &&
    by.run === at.run
  );
}

/**
 * Whether a reopen agrees with its item, as the engine's decoder rules: it states
 * a reason exactly when it is unavailable; an open or answered item, one standing
 * for a human step and one the engine resolved can never be reopened; and only a
 * completed approval, or a resolved one bound to a plan's adapter, may go either
 * way, on whether its adapter declares an undo and its step still waits, which
 * the record cannot see. The reason's wording is the engine's to choose, so
 * the browser shows it rather than holding a second copy of it to compare.
 */
function reopenProblem(
  item: HumanItem,
  { available, reason }: z.infer<typeof reopen>,
): string | undefined {
  if (available ? reason !== null : reason === null || !/\S/u.test(reason))
    return "a reopen states a reason exactly when it is unavailable";
  const bound =
    (item.state === "answered" || item.state === "completed") &&
    item.approval_action !== undefined &&
    item.approval_action !== null;
  if (bound) return undefined;
  const refused =
    item.state === "open" ||
    item.state === "answered" ||
    standsForStep(item) ||
    // The engine retired an expired item, and reopening it takes back no
    // person's resolution; any other the engine resolved cannot be.
    (item.state !== "expired" && item.resolution?.actor === "engine");
  if (refused)
    return available ? "this item's state cannot be reopened" : undefined;
  return available || (item.state === "completed" && item.approval !== null)
    ? undefined
    : "nothing about this item's state refuses a reopen";
}

/**
 * The last run of one of an item's check conditions, in the result protocol's
 * words: it held, not yet, or it failed — and only a failure carries a detail.
 */
const checkStatus: z.ZodType<HumanItemCheckStatus> = z
  .strictObject({
    condition: z.number().int().nonnegative(),
    last_run_at: prose,
    outcome: z.enum(["holds", "not-yet", "failed"]),
    detail: nullableString,
  })
  .superRefine(({ outcome, detail }, context) => {
    if ((outcome === "failed") !== (detail !== null))
      context.addIssue({
        code: "custom",
        message: "a check carries a detail exactly when it failed",
      });
  });

/** Whether each check names one of the item's own check conditions. */
function checksProblem(
  item: HumanItem,
  checks: readonly HumanItemCheckStatus[] | undefined,
): string | undefined {
  const conditions = item.expiry ?? [];
  return (checks ?? []).every(
    ({ condition }) => conditions[condition]?.when === "check",
  )
    ? undefined
    : "a check names one of the item's check conditions";
}

export const humanItemViewSchema: z.ZodType<HumanItemView> = z
  .strictObject({
    item: humanItemSchema,
    blocked,
    reopen,
    checks: z.array(checkStatus).optional(),
  })
  .superRefine(({ item, blocked: impact, reopen: answer, checks }, context) => {
    const problem =
      impactProblem(item, impact) ??
      reopenProblem(item, answer) ??
      checksProblem(item, checks);
    if (problem !== undefined)
      context.addIssue({ code: "custom", message: problem });
  });

/**
 * A detail's steps, grouped by the impact's plans in order: as many steps as
 * the total, none twice, and each plan's preview the first steps of its group —
 * which is what lets a reader slice the steps by the counts.
 */
function nodesProblem(detail: {
  blocked: z.infer<typeof blocked>;
  nodes: z.infer<typeof node>[];
}): string | undefined {
  const { blocked: impact, nodes } = detail;
  if (nodes.length !== impact.total) return "the steps are the blocked total";
  const keys = new Set(nodes.map(({ run, node: id }) => `${run}\u0000${id}`));
  if (keys.size !== nodes.length) return "a blocked step appears twice";
  let offset = 0;
  for (const { count, preview } of impact.plans) {
    const group = nodes.slice(offset, offset + count);
    if (
      preview.some(
        (step, index) =>
          group[index]?.run !== step.run || group[index]?.node !== step.node,
      )
    )
      return "a preview is the first steps of its plan's group";
    offset += count;
  }
  return undefined;
}

/**
 * One event the journal recorded about an item, as the engine folds it into a
 * detail's `history`: the action, its RFC 3339 instant, who took it and whose
 * words it was.
 */
const historyEntry: z.ZodType<HumanItemHistoryEntry> = z.strictObject({
  action: z.enum([
    "human-item-raised",
    "human-item-answered",
    "human-item-completed",
    "human-item-dismissed",
    "human-item-auto-resolved",
    "human-item-reopened",
    "human-item-noted",
    "human-item-expired",
  ]),
  // An RFC 3339 instant, which the page shows as an age; never shown as served.
  at: z.iso.datetime({ offset: true }),
  actor: prose,
  on_behalf_of: nullableString,
  provenance,
});

export const humanItemDetailSchema: z.ZodType<HumanItemDetail> = z
  .strictObject({
    item: humanItemSchema,
    blocked,
    nodes: z.array(node),
    reopen,
    // Oldest first, as the engine served it; the browser derives none of it.
    history: z.array(historyEntry).optional(),
    checks: z.array(checkStatus).optional(),
  })
  .superRefine((detail, context) => {
    const problem =
      impactProblem(detail.item, detail.blocked) ??
      reopenProblem(detail.item, detail.reopen) ??
      checksProblem(detail.item, detail.checks) ??
      nodesProblem(detail);
    if (problem !== undefined)
      context.addIssue({ code: "custom", message: problem });
  });

export const humanItemReceiptSchema: z.ZodType<HumanItemReceipt> =
  z.strictObject({
    item: humanItemViewSchema,
    event_id: z.string(),
  });

const refusal = z.discriminatedUnion("kind", [
  z.strictObject({ kind: z.literal("unavailable") }),
  z.strictObject({ kind: z.literal("conflict"), reason: z.string() }),
]);

export const humanItemBatchReceiptSchema: z.ZodType<HumanItemBatchReceipt> =
  z.strictObject({
    batch: nullableString.optional(),
    answered: z.array(humanItemReceiptSchema),
    refused: z.array(z.strictObject({ id: z.string(), refusal })),
  });

export const humanItemListSchema = z.strictObject({
  items: z.array(humanItemViewSchema),
});

export type HumanItemList = z.infer<typeof humanItemListSchema>;

/**
 * The selectors `GET /api/human-items` takes, as a `human-items` view names them:
 * the engine's `HumanItemFilter`, closed as it is, with the words its own
 * vocabulary holds.
 */
export const humanItemFilterSchema: z.ZodType<HumanItemFilter> = z.strictObject(
  {
    kind: z.enum(["task", "question"]).nullable().optional(),
    blocking: z.boolean().nullable().optional(),
    priority: z.enum(HUMAN_ITEM_PRIORITIES).nullable().optional(),
    state: z
      .enum(["open", "answered", "completed", "dismissed", "expired"])
      .nullable()
      .optional(),
    session: z.string().nullable().optional(),
    run: z.string().nullable().optional(),
    plan: z.string().nullable().optional(),
    host: z.boolean().nullable().optional(),
  },
);

/**
 * Action items as a subscription holds them: what `GET /api/human-items` answers
 * under the view's filter, and what `GET /api/human-items/{id}` answers for its
 * item — `null` where none was asked for or the item no longer reads.
 */
export const humanItemsVisibleSchema = z.strictObject({
  type: z.literal("human-items"),
  items: z.array(humanItemViewSchema),
  detail: humanItemDetailSchema.nullable(),
});
