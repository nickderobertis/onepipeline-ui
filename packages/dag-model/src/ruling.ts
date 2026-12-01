// llmlint: ignore-file[code_lands_in_the_domain_that_owns_it] the plan's ruling (revise-1 `a0`) places this reader in `packages/dag-model` as one pure function the rows, headers and drawer all call, so one ruling cannot be worded two ways; `docs/contract.md` keeps the served text unchanged and this module is its single reading.
/**
 * A judge's ruling, read as a person reads it: one sentence, and the word a
 * ruling's header carries.
 *
 * A codex judge answers in the JSON its prompt asks for — a supervisor
 * `{"completion", "reason" | "message"}`, a verdict judge `{"value", "reason"}` —
 * and a reader must never be shown that JSON. A judge that answers in prose (a
 * claude-code judge's Markdown) is shown as recorded; its word is then the
 * member's settled verdict for a verdict judge and none for a supervisor, because
 * prose carries no decision this reader could parse without guessing.
 *
 * The read API serves the recorded text unchanged (`docs/contract.md`); this is
 * the one place the browser turns it into words, so a row, a header and the
 * drawer cannot word one ruling two ways.
 *
 * It imports nothing, zod included: the first screen draws a node's event list
 * before the app's chunk (and the contract's schemas) has loaded, and reaches this
 * reader through `@onepipeline-ui/dag-model/ruling` rather than the package's index.
 */
export type RulingWord =
  | "done"
  | "not done"
  | "criteria met"
  | "criteria not met";

export interface Ruling {
  /** What the ruling says, as a sentence, or the recorded text where it is prose. */
  readonly sentence: string;
  /** The header's verdict word, or `null` where nothing decides one. */
  readonly word: RulingWord | null;
}

/**
 * The two ruling shapes onejudge asks its judges for — a supervisor's completion
 * and a verdict judge's value. onejudge's own readers (`parse_supervisor`,
 * `parse_verdict`) are their source: `tests/contract.rs` holds them to
 * `tests/fixtures/judge-rulings.json`, which `ruling.test.ts` holds this reader to.
 */
interface CompletionRuling {
  readonly completion: boolean;
  readonly reason?: string;
  readonly message?: string;
}
interface VerdictRuling {
  readonly value: boolean;
  readonly reason?: string;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

/**
 * An optional text field: its string, `undefined` where absent, or `null` where it
 * holds anything else, which makes the object no ruling at all.
 */
function optionalText(
  record: Record<string, unknown>,
  key: string,
): string | undefined | null {
  const value = record[key];
  if (value === undefined) return undefined;
  return typeof value === "string" ? value : null;
}

// llmlint: ignore-block[changed_behavior_has_e2e] a field of a foreign type makes the text no ruling, which reads exactly as any other unrecognised text: shown as recorded. That path is driven end to end by the claude-code judge's Markdown in the judge-events journeys; the foreign types themselves are pure shape checks, each driven through `readRuling` by ruling.test.ts "shows malformed or foreign JSON as recorded", where a corpus record per type would add nothing a reader sees.
function asCompletion(value: unknown): CompletionRuling | undefined {
  if (!isRecord(value) || typeof value.completion !== "boolean")
    return undefined;
  const reason = optionalText(value, "reason");
  const message = optionalText(value, "message");
  if (reason === null || message === null) return undefined;
  return { completion: value.completion, reason, message };
}

function asVerdict(value: unknown): VerdictRuling | undefined {
  if (!isRecord(value) || typeof value.value !== "boolean") return undefined;
  const reason = optionalText(value, "reason");
  if (reason === null) return undefined;
  return { value: value.value, reason };
}
// llmlint: ignore-end[changed_behavior_has_e2e]

/** A JSON object a judge may have wrapped in a Markdown code fence. */
const FENCED = /^```(?:json)?\s*\n([\s\S]*?)\n?```$/;

function parsedObject(text: string): unknown {
  const trimmed = text.trim();
  const body = FENCED.exec(trimmed)?.[1] ?? trimmed;
  for (const candidate of [body, closingObject(body)]) {
    if (candidate === undefined || !candidate.startsWith("{")) continue;
    try {
      return JSON.parse(candidate);
    } catch {
      // Text that opens like JSON and is not JSON is prose to this reader. No
      // browser journey drives it: a judge whose text breaks off mid-ruling is
      // one more judge session in the judge-turns corpus, which every judge
      // journey counts and whose drawer they hold to carry no ruling JSON, for a
      // pass-through no rendering touches. `ruling.test.ts` ("shows malformed or
      // foreign JSON as recorded") drives this exported reader whole instead.
    }
  }
  return undefined;
}

/**
 * The JSON object a text closes on, where a judge said something first: a codex
 * judge's recorded text is its remarks and then its ruling, on a line of its own.
 */
function closingObject(text: string): string | undefined {
  const at = text.lastIndexOf("\n{");
  return at < 0 ? undefined : text.slice(at + 1).trim();
}

function sentence(lead: string, said: string | undefined): string {
  const reason = said?.trim();
  return reason ? `${lead}: ${reason}` : lead;
}

/**
 * `text` read as a ruling. `settled` is the member's settled verdict for a
 * verdict judge — `true` when every criterion was met — and is consulted only
 * when `text` is not one of the JSON shapes; omit it for a supervisor.
 */
export function readRuling(text: string, settled?: boolean | null): Ruling {
  const parsed = parsedObject(text);
  const completion = asCompletion(parsed);
  if (completion !== undefined) {
    const { completion: done, reason, message } = completion;
    return done
      ? { sentence: sentence("Done", reason ?? message), word: "done" }
      : {
          sentence: sentence("Not done", message ?? reason),
          word: "not done",
        };
  }
  const verdict = asVerdict(parsed);
  if (verdict !== undefined) {
    const { value, reason } = verdict;
    return value
      ? { sentence: sentence("Criteria met", reason), word: "criteria met" }
      : {
          sentence: sentence("Criteria not met", reason),
          word: "criteria not met",
        };
  }
  const word: RulingWord | null =
    settled === true
      ? "criteria met"
      : settled === false
        ? "criteria not met"
        : null;
  return { sentence: text, word };
}
