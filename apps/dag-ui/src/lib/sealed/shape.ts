// llmlint: ignore-file[changed_behavior_has_e2e] pure functions of the shape the server serves; `shape.test.ts` drives every branch, the fallbacks for a call with no category, a record with no length and a turn with partial usage or timing among them, and `dag-ui-sealed.spec.ts` holds what the rows, the turn header and the drawer show for the complete records the engine writes.
import type {
  SealedActivity,
  SealedShape,
  TimelineEvent,
} from "@onepipeline-ui/dag-model";

/**
 * What a sealed node's records are shown as: their shape, as the server served
 * it, and never a word of what they said — the server serves none.
 */

const count = (value: number): string => value.toLocaleString("en-US");

/**
 * One sealed record's line in a list: a tool call by its category, a file
 * change by its kind and length, a message or reasoning by its length. A record whose shape carries neither is left to the
 * list's own name for its kind.
 */
export function sealedLine(shape: SealedShape): string | undefined {
  if (shape.kind === "tool_call") return shape.category ?? "tool call";
  if (shape.kind === "tool_result") return `${shape.category ?? "tool"} result`;
  if (shape.kind === "files_changed")
    return shape.chars === undefined
      ? "file change"
      : `file change · ${count(shape.chars)} characters`;
  if (shape.chars !== undefined) return `${count(shape.chars)} characters`;
  return undefined;
}

/** The token usage a sealed worker turn's closing record carries, in one line. */
export function usageLine(
  event: TimelineEvent | undefined,
): string | undefined {
  const usage = event?.fields?.usage;
  if (typeof usage !== "object" || usage === null || Array.isArray(usage))
    return undefined;
  const input = usage.input_tokens;
  const output = usage.output_tokens;
  if (typeof input !== "number" && typeof output !== "number") return undefined;
  return `${typeof input === "number" ? count(input) : "—"} in · ${
    typeof output === "number" ? count(output) : "—"
  } out tokens`;
}

/** What a sealed node's drawer counts, from its activity and its records' shapes. */
export interface SealedCounts {
  readonly turns?: number;
  readonly toolCalls: number;
  readonly categories: readonly (readonly [string, number])[];
  readonly messages: number;
  readonly reasoning: number;
  readonly tokens?: string;
  readonly activeMs?: number;
  readonly lastAt?: number;
}

/**
 * Count a sealed node's work: its turns, calls and last activity as the engine
 * counted them, and the rest — calls by category, messages, reasoning, tokens,
 * time active — from the shapes of the node's records this page holds, each
 * counted once though more than one span lists it.
 */
export function sealedCounts(
  activity: SealedActivity | undefined,
  events: readonly TimelineEvent[],
): SealedCounts {
  const categories = new Map<string, number>();
  let messages = 0;
  let reasoning = 0;
  let input = 0;
  let output = 0;
  let usageSeen = false;
  let activeMs = 0;
  let activeSeen = false;
  const seen = new Set<string>();
  for (const event of events) {
    const shape = event.sealed;
    if (shape === undefined) continue;
    const id = event.record_id ?? event.id;
    if (seen.has(id)) continue;
    seen.add(id);
    if (event.kind === "turn-activity" && shape.kind === "tool_call") {
      const category = shape.category ?? "other";
      categories.set(category, (categories.get(category) ?? 0) + 1);
    }
    if (event.kind === "turn-activity" && shape.kind === "reasoning")
      reasoning += 1;
    if (event.kind === "turn-activity" && shape.kind === "message")
      messages += 1;
    if (event.kind !== "turn-completed") continue;
    const usage = event.fields?.usage;
    if (typeof usage === "object" && usage !== null && !Array.isArray(usage)) {
      if (typeof usage.input_tokens === "number") {
        input += usage.input_tokens;
        usageSeen = true;
      }
      if (typeof usage.output_tokens === "number") {
        output += usage.output_tokens;
        usageSeen = true;
      }
    }
    const started = event.fields?.started_at;
    const finished = event.fields?.finished_at;
    if (typeof started === "string" && typeof finished === "string") {
      const span = Date.parse(finished) - Date.parse(started);
      if (!Number.isNaN(span) && span >= 0) {
        activeMs += span;
        activeSeen = true;
      }
    }
  }
  const counted = [...categories].sort(
    ([a, left], [b, right]) => right - left || a.localeCompare(b),
  );
  return {
    ...(activity === undefined ? {} : { turns: activity.turns }),
    toolCalls:
      activity?.tool_calls ??
      counted.reduce((total, [, calls]) => total + calls, 0),
    categories: counted,
    messages,
    reasoning,
    ...(usageSeen
      ? { tokens: `${count(input)} in · ${count(output)} out tokens` }
      : {}),
    ...(activeSeen ? { activeMs } : {}),
    ...(activity?.last_at === undefined || activity.last_at === null
      ? {}
      : { lastAt: activity.last_at }),
  };
}
