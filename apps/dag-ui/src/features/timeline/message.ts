import type { Decision, TimelineEvent } from "@onepipeline-ui/dag-model";
import type { NodeView } from "../../lib/run-model";
import { isoOfMillis } from "../../lib/time";
import wordings from "./message-wording.json" with { type: "json" };
import { MAY_RECORD } from "./node-recording";

/**
 * One channel message as the drawer's letter states it, read off the records the
 * server serves. A fact no record holds is absent here, and the letter says so or
 * leaves it out: nothing in this file fills one in.
 */
export interface Message {
  /** What kind of message it is, in the word it was raised under. */
  readonly kind?: string;
  /** The author's recorded word. */
  readonly source?: string;
  readonly step?: string;
  readonly text?: string;
  readonly blocking?: boolean;
  readonly sentAt?: string;
  readonly answer?: Answer;
  /** Whether a reply to it can be told from any other: it carries a correlation. */
  readonly correlated: boolean;
  /** The reference a decision point names it by. */
  readonly decision?: string;
  /** A journal record of what was done, which nobody sent and nobody answers. */
  readonly isRecord: boolean;
}

interface Answer {
  readonly by?: string;
  readonly at?: string;
  readonly text?: string;
  readonly reason?: string;
  readonly completion?: boolean;
  /** The user's own words, relayed by whoever answered. */
  readonly fromUser: boolean;
}

/** The run's graph, as far as a message's waiting is read from it. */
export interface MessageGraph {
  readonly nodes: readonly NodeView[];
  readonly decisions: readonly Decision[];
}

interface Wording {
  readonly says: string;
  /** What it says once answered, where that reads differently. */
  readonly answered?: string;
  /** What it is, for a message whose sender was not recorded. */
  readonly noun: string;
  /** Sent by an agent working the step, so the step is named beside the sender. */
  readonly sentFromStep?: boolean;
  /** Whether it asks for an answer even when no step is held for one. */
  readonly wantsAnswer?: boolean;
}

/**
 * The kinds with a headline of their own. The vocabulary is open, so this is
 * wording and never a list of what may arrive: `wordingOf` reads any other kind.
 * `tests/contract.rs` holds it to the kinds the linked engine publishes.
 */
const WORDINGS: ReadonlyMap<string, Wording> = new Map<string, Wording>(
  Object.entries(wordings),
);

export function wordingOf(kind: string | undefined): Wording {
  const known = kind === undefined ? undefined : WORDINGS.get(kind);
  if (known !== undefined) return known;
  const noun =
    kind === undefined
      ? "a message whose kind was not recorded"
      : `a message of the kind “${kind}”`;
  return { says: `sent ${noun}`, noun };
}

/** The journal kinds that say work was stopped or tried again, or the planner spoke. */
const RECORDS: ReadonlySet<string> = new Set([
  "run-stopped",
  "dispatch-stopped",
  "node-requeued",
  "retry-requested",
  "planner-replied",
]);

/** The engine's records beside a message, whose own kind is the message's. */
const RAISED_BESIDE: ReadonlySet<string> = new Set([
  "quiet-worker",
  "check-failed",
  "checks-unfollowed",
]);

/** The message a record belongs to, or `undefined` for a record that is none. */
export function messageOf(event: TimelineEvent): Message | undefined {
  // A refused edit reads as the refusal it is, whichever record stands for it.
  if (event.kind === "edit-rejected") return undefined;
  const { surface, surface_state: state } = event;
  if (surface === undefined && state === undefined)
    return RECORDS.has(event.kind) ? recordMessage(event) : undefined;
  const reply = state?.reply;
  const correlation = state?.correlation ?? event.correlation;
  const id = state?.id ?? event.surface_id;
  return {
    kind:
      state?.kind ??
      surface?.kind ??
      (RAISED_BESIDE.has(event.kind) ? event.kind : undefined),
    source: state?.source ?? surface?.source,
    step: state?.node ?? event.node_id,
    text: state?.message ?? surface?.message,
    blocking: state?.blocking ?? surface?.blocking,
    sentAt: state?.queued_at ?? sentAt(event),
    ...(state?.replied_at === undefined && reply === undefined
      ? {}
      : {
          answer: {
            by: reply?.author,
            at: state?.replied_at,
            text: reply?.message,
            reason: reply?.reason,
            completion: reply?.completion,
            fromUser: reply?.provenance === "user",
          },
        }),
    correlated: correlation !== undefined,
    ...(id === undefined ? {} : { decision: `surface:${id}` }),
    isRecord: false,
  };
}

/** When a record says its message was sent: its own time only where it is the sending. */
function sentAt(event: TimelineEvent): string | undefined {
  if (event.kind === "planner-surface-queued") return event.at;
  const queued = event.fields?.queued_at;
  return event.kind === "planner-surfaced" &&
    typeof queued === "number" &&
    !Number.isNaN(new Date(queued).getTime())
    ? isoOfMillis(queued)
    : undefined;
}

function recordMessage(event: TimelineEvent): Message {
  const said = (key: string) => {
    const field = event.fields?.[key];
    return typeof field === "string" && field !== "" ? field : undefined;
  };
  return {
    kind: event.kind,
    source: RUN_ACTS.has(event.kind)
      ? RUN
      : (event.author ?? said("author") ?? said("owner")),
    step: event.node_id,
    text: said("message") ?? said("detail") ?? said("reason"),
    sentAt: event.at,
    correlated: false,
    isRecord: true,
  };
}

/** The records the engine writes of its own act, which name no other author. */
const RUN_ACTS: ReadonlySet<string> = new Set([
  "dispatch-stopped",
  "node-requeued",
]);

const RUN = "run";

/** The authors read as a role rather than as a name of their own. */
const ROLES: ReadonlySet<string> = new Set([
  RUN,
  "engine",
  "judge",
  "manager",
  "monitor",
  "observer",
  "orchestrator",
  "planner",
  "reviewer",
  "supervisor",
  "user",
  "worker",
]);

/**
 * Who a recorded author word names, as a sentence's subject.
 *
 * Three of the words name a way in rather than an author. `reconciler` is the part
 * of the run that applies edits, `check-in` its progress timer, and `proposal`
 * anything an agent or the run raised: an agent's where only an agent can raise
 * the kind, and otherwise no more than the run's.
 */
export function authorWords(source: string, kind?: string): string {
  if (source === "reconciler") return "the run’s reconciler";
  if (source === "check-in") return "the run";
  if (source === "proposal")
    return wordingOf(kind).sentFromStep === true ? "an agent" : "the run";
  return ROLES.has(source) ? `the ${source}` : source;
}

/** Where a message stands with whoever has to answer it. */
export type Standing =
  | { readonly is: "answered"; readonly answer: Answer }
  | {
      readonly is: "waiting";
      /** The step the sender works, when it is one that goes on once answered. */
      readonly step?: string;
      /** The unfinished steps behind it; absent where the graph does not hold it. */
      readonly held?: readonly string[];
    }
  /** Its step finished with no answer recorded, so nothing waits any more. */
  | { readonly is: "lapsed"; readonly step: string; readonly status: string }
  /** It held steps, and carried nothing an answer could be told by. */
  | { readonly is: "answer-unrecorded" }
  /** It asks for an answer and holds nothing. */
  | { readonly is: "wanted" }
  | { readonly is: "information" }
  /** Whether it holds anything was not recorded. */
  | { readonly is: "unstated" };

export function standingOf(message: Message, graph: MessageGraph): Standing {
  if (message.answer !== undefined)
    return { is: "answered", answer: message.answer };
  if (message.isRecord) return { is: "information" };
  if (message.blocking === undefined) return { is: "unstated" };
  if (!message.blocking)
    return (wordingOf(message.kind).wantsAnswer ?? message.correlated)
      ? { is: "wanted" }
      : { is: "information" };
  const step = graph.nodes.find(({ id }) => id === message.step);
  const pending = graph.decisions.some(({ id }) => id === message.decision);
  if (!pending) {
    if (step !== undefined && !MAY_RECORD[step.status])
      return { is: "lapsed", step: step.id, status: step.status };
    if (!message.correlated) return { is: "answer-unrecorded" };
  }
  if (step === undefined) return { is: "waiting" };
  return {
    is: "waiting",
    ...(wordingOf(message.kind).sentFromStep === true && MAY_RECORD[step.status]
      ? { step: step.id }
      : {}),
    held: stepsBehind(step.id, graph.nodes),
  };
}

/** Every unfinished step downstream of `id`, in plan order. */
function stepsBehind(id: string, nodes: readonly NodeView[]): string[] {
  const byId = new Map(nodes.map((node) => [node.id, node]));
  const behind = new Set<string>();
  const reach = [...(byId.get(id)?.dependents ?? [])];
  for (let next = reach.pop(); next !== undefined; next = reach.pop()) {
    if (behind.has(next)) continue;
    behind.add(next);
    reach.push(...(byId.get(next)?.dependents ?? []));
  }
  return nodes
    .filter((node) => behind.has(node.id) && MAY_RECORD[node.status])
    .map((node) => node.id);
}

const CHOICE = /^(\s*)(?:\*\*)?\(?([A-Z])[.):](?:\*\*)?\s+(\S.*)$/u;
const FENCE = /^\s*(?:```|~~~)/u;

/**
 * The message's Markdown, with choices written as bare lettered lines made the
 * list items they are: Markdown knows no lettered list, and joins `A. …` and
 * `B. …` into one paragraph. Only lines that run A, B, … are choices, and a fenced
 * block is left as written.
 */
export function choicesAsItems(source: string): string {
  const lines = source.split("\n");
  const out: string[] = [];
  let fenced = false;
  for (let at = 0; at < lines.length; ) {
    const line = lines[at] ?? "";
    if (FENCE.test(line)) fenced = !fenced;
    const choices: string[] = [];
    if (!fenced)
      for (let next = at; next < lines.length; next += 1) {
        const [, indent, letter, words] = CHOICE.exec(lines[next] ?? "") ?? [];
        if (letter !== String.fromCharCode(65 + choices.length)) break;
        choices.push(`${indent}- **${letter}.** ${words}`);
      }
    if (choices.length < 2) {
      out.push(line);
      at += 1;
      continue;
    }
    // A blank line after them, so what follows is not read as the last one's.
    out.push(...choices, "");
    at += choices.length;
  }
  return out.join("\n");
}
