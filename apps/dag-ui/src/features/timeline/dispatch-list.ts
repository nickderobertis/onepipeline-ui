import type { DagConversation, TimelineEvent } from "@onepipeline-ui/dag-model";
// The ruling reader by its own path: this module draws the first screen, which must
// not evaluate the package index's zod schemas (`tests/e2e/ui.rs`).
import { type RulingWord, readRuling } from "@onepipeline-ui/dag-model/ruling";
import { type EventType, isRowKind } from "@onepipeline-ui/timeline-categories";
import { usageLine } from "../../lib/sealed/shape";
import type { RowLabelKind } from "./event-category";
import {
  cycleRow,
  type DispatchGroup,
  flattenRows,
  joinRows,
  repeatRuns,
  type TimelineRow,
} from "./timeline-model";

/**
 * A node's event list read as its dispatches' turns.
 *
 * Each dispatch is a card; inside it, each turn is a group whose header says who
 * acted — the worker, the supervisor ruling on a worker turn, or the verdict judge
 * — and whose rows say only what happened, in one of four kinds. The records a
 * dispatch made outside every turn are its first group, `Session`. A turn's own
 * start and end records are its group's span and never rows.
 *
 * The judge's rows are not the journal's: the journal records none of a judge's
 * tool calls, reasoning or messages, so they are the served judge conversation's
 * own turns (`GET …/conversations/{session}.judge`), each placed after the worker
 * turn its `judge.rules_on` names. Until that conversation is read — or where a
 * ruling's history was lost — the journal's own supervisor message stands in.
 *
 * Pure: what the reader has opened is passed to the renderer, and nothing here
 * fetches.
 */

/** One row of a group. */
export interface ListRow {
  /** What selecting the row addresses: a journal row's id, or a judge item's. */
  readonly id: string;
  /** Every other id an address may name the row by: a folded tool result's. */
  readonly aliases: readonly string[];
  readonly label: RowLabelKind;
  /** The type the event-type filter hides the row under. */
  readonly type: EventType;
  /** The row's whole reading, for its accessible name. */
  readonly title: string;
  /** A tool call's tool, muted before what it did. */
  readonly tool?: string;
  /** A tool call's own description of itself, where its input carries one. */
  readonly lead?: string;
  /** A tool call's command, in monospace. */
  readonly command?: string;
  /** When the record was made; absent where nothing stamped it. */
  readonly at?: string;
  /** How a tool call ended, where its result says. */
  readonly status?: string;
  /** What opening it shows in the drawer. */
  readonly row: TimelineRow;
}

export type GroupRole = "session" | "worker" | "supervisor" | "verdict";

/** One turn of a dispatch, or the dispatch's own session records. */
export interface TurnGroup {
  readonly id: string;
  readonly role: GroupRole;
  /** The worker turn the group is, or rules on; absent for the session. */
  readonly turn?: number;
  /** A ruling's header word, where something decides one. */
  readonly word?: RulingWord;
  readonly startedAt?: string;
  readonly endedAt?: string;
  /** The rows the reader's filter keeps, in order. */
  readonly rows: readonly ListRow[];
  /**
   * The same rows as the list draws them: each back-to-back repeat one block,
   * by the rule the rest of the list collapses its loops by.
   */
  readonly entries: readonly GroupEntry[];
  /**
   * What opens the turn at its start, where the run recorded one: its
   * `turn-started` record, or a served judge turn's prompt. A turn is reachable
   * from its header whether or not it holds a row.
   */
  readonly opener?: string;
  /**
   * A sealed turn's token usage in one line, as its closing record carries it:
   * the header shows it beside the turn's time, since none of its rows says
   * what the turn did.
   */
  readonly sealedUsage?: string;
}

/** One entry of a turn group: a row, or a block standing for a loop of them. */
export type GroupEntry =
  | { readonly kind: "row"; readonly row: ListRow }
  | {
      readonly kind: "block";
      /** The block as the list's other loops are: its count, span and words. */
      readonly block: Extract<TimelineRow, { rowKind: "group" }>;
      /** One pass through the loop, which is what a closed block shows. */
      readonly pass: readonly ListRow[];
      /** Every row the block stands for, in order. */
      readonly members: readonly ListRow[];
    };

/** How many rows an entry holds: one, or every row its block stands for. */
export function entryRows(entry: GroupEntry): number {
  return entry.kind === "row" ? 1 : entry.members.length;
}

/** What two rows must share to be one row of a loop: kind, label and words. */
function rowSameness(row: ListRow): string {
  return JSON.stringify([row.label, row.row.kind, row.title, row.command]);
}

/** A group's rows, each back-to-back repeat one block. */
function groupEntries(rows: readonly ListRow[]): GroupEntry[] {
  return repeatRuns(rows, rowSameness).map((run): GroupEntry => {
    if (run.kind === "one") return { kind: "row", row: run.item };
    const pass = run.members.slice(0, run.length);
    const block = cycleRow(
      run.members.map((member) => member.row),
      run.length,
      run.count,
    );
    if (block.rowKind !== "group") throw new Error("a block that is no group");
    return {
      kind: "block",
      block: {
        ...block,
        displayLabel: pass.map((row) => row.title).join(" → "),
      },
      pass,
      members: run.members,
    };
  });
}

export interface DispatchCard {
  readonly id: string;
  readonly label: string;
  readonly startedAt: string;
  /** How many worker turns it holds. */
  readonly turns: number;
  readonly groups: readonly TurnGroup[];
  /** The worker conversation's id, where a record named it. */
  readonly conversation?: string;
  /**
   * What the judge conversation is read again on: one more supervisor turn
   * ending, or the member settling. A card whose stamp is unchanged is not read.
   */
  readonly judgeStamp: string;
  /**
   * Whether the session's own records name a judge: a supervisor's turn, a
   * judge's `oneharness-session` record, or a settlement's verdict. Where none
   * does, there is no judge conversation to read.
   */
  readonly judged: boolean;
}

export type ListSegment =
  | { readonly kind: "card"; readonly card: DispatchCard }
  | {
      readonly kind: "rows";
      readonly id: string;
      readonly rows: TimelineRow[];
    };

/** What the served judge conversation of one dispatch is, as far as it was read. */
export type JudgeRead =
  | { readonly state: "pending" }
  | { readonly state: "missing" }
  | { readonly state: "served"; readonly conversation: JudgeConversation };

type JudgeConversation = DagConversation["conversation"];
type ConversationTurn = JudgeConversation["turns"][number];
type ToolEntry = ConversationTurn["tools"][number];

export interface DispatchList {
  /** Reading order: newest dispatch first, each quiet stretch in time order. */
  readonly segments: readonly ListSegment[];
  /** Every row of every kind, whatever the filter hides. */
  readonly counts: ReadonlyMap<EventType, number>;
  /** Every row a card draws, for an address to find it by. */
  readonly rows: readonly ListRow[];
  /**
   * Every record the cards took in, by row id — the turns' own bounds, which a
   * card draws as its groups' spans rather than as rows, among them.
   */
  readonly held: readonly string[];
}

const SUPERVISOR_ROLE = "user";

/**
 * Records a dispatch makes about its session rather than inside a turn: they are
 * the `Session` group's whatever moment they fall in.
 */
const SESSION_KINDS: ReadonlySet<string> = new Set([
  "session-opened",
  "session-closed",
  "graph-started",
  "graph-settled",
  "member-started",
  "member-settled",
  "oneharness-session",
  "heartbeat",
  "member-heartbeat",
  "conversation",
  "command-started",
  "command-exited",
  "node-dispatched",
  "retry-requested",
]);

function fieldsOf(event: TimelineEvent): Readonly<Record<string, unknown>> {
  return event.fields ?? {};
}

function turnNumberOf(event: TimelineEvent): number | undefined {
  const turn = fieldsOf(event).turn;
  return typeof turn === "number" && Number.isInteger(turn) && turn > 0
    ? turn
    : undefined;
}

/**
 * The worker turn number a turn id names (`<session>.<n>` is turn `n + 1`), or
 * `undefined` for an id of another conversation.
 */
export function workerTurnNumber(
  conversation: string,
  turnId: string,
): number | undefined {
  const prefix = `${conversation}.`;
  if (!turnId.startsWith(prefix)) return undefined;
  const rest = turnId.slice(prefix.length);
  return /^\d+$/u.test(rest) ? Number(rest) + 1 : undefined;
}

/** The label a journal row reads under. */
function labelOf(row: TimelineRow): RowLabelKind {
  if (isRowKind(row.type)) return row.type;
  const category =
    row.rowKind === "event" ? row.category : ("lifecycle" as const);
  return category === "session" ? "session-record" : category;
}

/** One tool entry's identity and order, as the fold reads it. */
export interface ToolStep {
  readonly kind: string;
  readonly index?: number;
  readonly toolCallId?: string;
}

/**
 * A turn's tool calls, each with the result that answered it — the read API's
 * own rule (`src/payload.rs`, `live_tools`), so the list and the served
 * conversation pair the same entries: by the identity the harness minted where
 * the result carries one, and otherwise the last call still unanswered recorded
 * before it. A result answering no call stands as an entry of its own.
 */
export function foldTools<T>(
  entries: readonly T[],
  step: (entry: T) => ToolStep,
): { readonly call: T; readonly result?: T }[] {
  const folded: { call: T; result?: T }[] = [];
  const open: { at: number; id?: string; index?: number }[] = [];
  for (const entry of entries) {
    const { kind, index, toolCallId } = step(entry);
    if (kind === "tool_result") {
      const answered =
        toolCallId !== undefined
          ? open.findIndex((call) => call.id === toolCallId)
          : index === undefined
            ? -1
            : open.findLastIndex(
                (call) =>
                  call.id === undefined &&
                  call.index !== undefined &&
                  call.index < index,
              );
      const call = answered < 0 ? undefined : open[answered];
      if (call !== undefined) {
        open.splice(answered, 1);
        const target = folded[call.at];
        if (target !== undefined) target.result = entry;
        continue;
      }
    } else {
      open.push({
        at: folded.length,
        ...(toolCallId === undefined ? {} : { id: toolCallId }),
        ...(index === undefined ? {} : { index }),
      });
    }
    folded.push({ call: entry });
  }
  return folded;
}

/** A tool call's input read for its one line: what it says it does, and its command. */
export function toolLine(input: unknown): {
  readonly lead?: string;
  readonly command?: string;
} {
  if (input === null || typeof input !== "object") {
    return typeof input === "string" && input !== "" ? { command: input } : {};
  }
  // An object the history record carried as the call's input, whose keys are
  // the harness's own: each is read below only after its type is checked.
  const fields = input as Readonly<Record<string, unknown>>;
  const text = (key: string) => {
    const value = fields[key];
    return typeof value === "string" && value.trim() !== ""
      ? value.trim()
      : undefined;
  };
  // A codex shell call is the command its shell was handed, quoted once more.
  const shell = text("command")?.replace(
    /^\/bin\/(?:ba|z)?sh -lc (['"])([\s\S]*)\1$/u,
    "$2",
  );
  const command =
    shell ??
    text("file_path") ??
    text("path") ??
    text("pattern") ??
    text("query") ??
    text("url");
  const lead = text("description");
  return {
    ...(lead === undefined ? {} : { lead }),
    ...(command === undefined ? {} : { command }),
  };
}

/** The address a judge item is opened by, and the conversation it belongs to. */
const ITEM_MARK = "~";

/** The items of a turn an address names by their place in it. */
const ITEM_PARTS: ReadonlySet<string> = new Set([
  "tool_call",
  "message",
  "reasoning",
]);

/**
 * The row an address naming one conversation item opens: a turn's prompt or
 * answer, one of its tool calls (by the harness's identity or by index), or one of
 * its words. Built from the address alone, so a drawer link and a judge row both
 * open what the drawer already knows how to focus — and an address read back
 * after a reload opens the same item.
 */
export function conversationItemRow(
  id: string,
  at = new Date(0).toISOString(),
): TimelineRow | undefined {
  // llmlint: ignore-block[changed_behavior_has_e2e] each refusal below is a pure check of an address's text with one outcome, no row; a journey opening every malformed address would load the app once per shape to watch nothing open. `dispatch-list.test.ts` "refuses an address that names no item" drives each shape through this export, and the judge-events journeys open well-formed addresses end to end.
  if (!id.startsWith(ITEM_MARK)) return undefined;
  const [, turn, part, index, toolCallId, ...rest] = id.split(ITEM_MARK);
  if (turn === undefined || part === undefined || rest.length > 0)
    return undefined;
  // A turn is `<conversation>.<n>`, its place a whole number.
  const cut = turn.lastIndexOf(".");
  if (cut <= 0 || !/^\d+$/u.test(turn.slice(cut + 1))) return undefined;
  const conversation = turn.slice(0, cut);
  // A turn's prompt or answer names nothing more; a call, a message or a
  // reasoning step names its place, and only a call the harness's identity.
  if (part === "prompt" || part === "answer") {
    if (index !== undefined) return undefined;
  } else if (
    !ITEM_PARTS.has(part) ||
    (part !== "tool_call" && toolCallId !== undefined)
  )
    return undefined;
  const reference = { kind: "conversation" as const, value: conversation };
  const base = {
    id,
    at,
    reference,
    kind: "turn-activity",
  };
  let event: TimelineEvent;
  if (part === "prompt" || part === "answer") {
    event = {
      ...base,
      kind: part === "prompt" ? "turn-started" : "turn-message",
      conversation_item: { conversation, turn, part },
    };
  } else {
    // Its place in decimal digits alone: `Number` reads "" as 0 and "0x1" as 1.
    if (index === undefined || !/^\d+$/u.test(index)) return undefined;
    const position = Number(index);
    if (!Number.isSafeInteger(position)) return undefined;
    // llmlint: ignore-end[changed_behavior_has_e2e]
    event = {
      ...base,
      fields: { kind: part },
      tool: {
        index: position,
        turn,
        ...(toolCallId === undefined || toolCallId === ""
          ? {}
          : { tool_call_id: toolCallId }),
      },
    };
  }
  return {
    rowKind: "event",
    event,
    id,
    kind: event.kind,
    label: "",
    startedAt: at,
    endedAt: null,
    durationMs: null,
    children: [],
    displayLabel: turn,
    displayKind: "Conversation",
    category: "session",
    type: "session-record",
  };
}

/** The address of one conversation item; {@link conversationItemRow} reads it back. */
export function conversationItemId(
  turn: string,
  focus:
    | "prompt"
    | "answer"
    | {
        readonly kind: "tool_call" | "message" | "reasoning";
        readonly index: number;
        readonly toolCallId?: string;
      },
): string {
  if (typeof focus === "string")
    return `${ITEM_MARK}${turn}${ITEM_MARK}${focus}`;
  return [
    "",
    turn,
    focus.kind,
    String(focus.index),
    ...(focus.toolCallId === undefined ? [] : [focus.toolCallId]),
  ].join(ITEM_MARK);
}

/** One worker turn, or one ruling read from the journal, as it is gathered. */
interface Gathering {
  startedAt?: string;
  endedAt?: string;
  /** The turn's own `turn-started` record, which opens it at its prompt. */
  opener?: string;
  /** A sealed turn's token usage, from its `turn-completed` record. */
  sealedUsage?: string;
  readonly rows: TimelineRow[];
}

interface CardGathering {
  readonly dispatch: DispatchGroup;
  conversation?: string;
  startedAt: string;
  readonly session: TimelineRow[];
  readonly workers: Map<number, Gathering>;
  /** The journal's supervisor turns, by the worker turn each ruled on. */
  readonly rulings: Map<number, Gathering>;
  supervisorEnds: number;
  settled?: boolean;
  settledVerdict?: boolean;
  /** A judge's own `oneharness-session` record was relayed on the session. */
  judgeSession?: boolean;
}

function gathering(map: Map<number, Gathering>, turn: number): Gathering {
  const held = map.get(turn);
  if (held !== undefined) return held;
  const made: Gathering = { rows: [] };
  map.set(turn, made);
  return made;
}

/** The verdict a member's settlement recorded: met only where every criterion was. */
function settledVerdictOf(event: TimelineEvent): boolean | undefined {
  const verdicts = fieldsOf(event).verdict;
  if (!Array.isArray(verdicts) || verdicts.length === 0) return undefined;
  return verdicts.every((entry: unknown) => {
    if (entry === null || typeof entry !== "object") return false;
    // A `fields` entry is any JSON the record held; only `verdict.value === true`
    // is read, and anything else counts as a criterion not met.
    const verdict = (entry as { verdict?: { value?: unknown } }).verdict;
    return verdict?.value === true;
  });
}

function conversationOf(row: TimelineRow): string | undefined {
  if (row.rowKind === "span")
    return (
      row.span.conversation_item?.conversation ?? row.span.reference?.value
    );
  if (row.rowKind !== "event") return undefined;
  return row.event.conversation_item?.conversation;
}

/** Which worker turn a record falls inside by time, where it names none. */
function turnAt(workers: ReadonlyMap<number, Gathering>, at: string) {
  const moment = Date.parse(at);
  let found: number | undefined;
  for (const [turn, held] of workers) {
    const start =
      held.startedAt === undefined ? Number.NaN : Date.parse(held.startedAt);
    const end =
      held.endedAt === undefined
        ? Number.POSITIVE_INFINITY
        : Date.parse(held.endedAt);
    if (start <= moment && moment <= end) found = turn;
  }
  return found;
}

function gatherCard(card: CardGathering, rows: readonly TimelineRow[]): void {
  // The worker's own conversation first: every turn record is told apart by it.
  for (const row of rows) {
    if (
      row.rowKind === "span" &&
      row.kind === "dispatch" &&
      row.transport === "agent"
    )
      card.conversation ??= conversationOf(row);
  }
  for (const row of rows)
    if (row.rowKind === "event" && row.event.fields?.role === "assistant")
      card.conversation ??= row.event.conversation_item?.conversation;
  const pending: TimelineRow[] = [];
  for (const row of rows) {
    if (row.rowKind !== "event") {
      card.session.push(row);
      continue;
    }
    const { event } = row;
    const fields = fieldsOf(event);
    const turn = turnNumberOf(event);
    if (event.kind === "member-settled") {
      card.settled = true;
      card.settledVerdict = settledVerdictOf(event);
    }
    if (event.kind === "oneharness-session" && fields.role === "judge")
      card.judgeSession = true;
    if (event.kind === "turn-started" || event.kind === "turn-completed") {
      if (turn === undefined) {
        card.session.push(row);
        continue;
      }
      const held =
        fields.role === SUPERVISOR_ROLE
          ? gathering(card.rulings, turn)
          : gathering(card.workers, turn);
      if (event.kind === "turn-started") {
        held.startedAt ??= row.startedAt;
        held.opener ??= row.id;
      } else {
        held.endedAt = row.startedAt;
        if (event.sealed !== undefined) held.sealedUsage = usageLine(event);
        if (fields.role === SUPERVISOR_ROLE) card.supervisorEnds += 1;
      }
      continue;
    }
    if (event.kind === "turn-message" && fields.role === SUPERVISOR_ROLE) {
      if (turn !== undefined) gathering(card.rulings, turn).rows.push(row);
      else card.session.push(row);
      continue;
    }
    if (event.kind === "turn-activity") {
      const named =
        event.tool?.turn === undefined || card.conversation === undefined
          ? undefined
          : workerTurnNumber(card.conversation, event.tool.turn);
      if (named !== undefined) gathering(card.workers, named).rows.push(row);
      else card.session.push(row);
      continue;
    }
    if (SESSION_KINDS.has(event.kind)) {
      card.session.push(row);
      continue;
    }
    if (turn !== undefined && fields.role !== SUPERVISOR_ROLE) {
      gathering(card.workers, turn).rows.push(row);
      continue;
    }
    pending.push(row);
  }
  // A record naming no turn — a failure, a death — belongs to the turn it fell
  // inside, which is known only once every turn's bounds are.
  for (const row of pending) {
    const inside = turnAt(card.workers, row.startedAt);
    if (inside === undefined) card.session.push(row);
    else gathering(card.workers, inside).rows.push(row);
  }
}

/** A journal row as a list row: a tool call carries its result folded on. */
function journalRow(row: TimelineRow, result?: TimelineRow): ListRow {
  const event = row.rowKind === "event" ? row.event : undefined;
  const fields = event === undefined ? {} : fieldsOf(event);
  const label = labelOf(row);
  const tool =
    label === "tool" && typeof fields.name === "string"
      ? fields.name
      : undefined;
  const resultStatus =
    result?.rowKind === "event"
      ? (result.event.status ?? result.status)
      : undefined;
  const status = resultStatus ?? (label === "tool" ? undefined : row.status);
  // The server's one line for the call, which names the tool first for some
  // harnesses (`Read apps/…`): the tool is already its own muted word.
  const described =
    label === "tool" &&
    event?.description !== undefined &&
    event.description !== ""
      ? event.description
      : undefined;
  const command =
    tool !== undefined && described?.startsWith(`${tool} `) === true
      ? described.slice(tool.length + 1)
      : described;
  return {
    id: row.id,
    aliases: [
      ...(row.aliases ?? []),
      ...(result === undefined ? [] : [result.id]),
    ],
    label,
    type: row.type,
    // A turn's message is what was said — the server's one line for the record —
    // and a ruling's is said as its sentence, never as the JSON it was written in.
    title:
      event?.kind === "turn-message" &&
      event.description !== undefined &&
      event.description !== ""
        ? readRuling(event.description).sentence
        : row.displayLabel,
    ...(tool === undefined ? {} : { tool }),
    ...(command === undefined ? {} : { command }),
    at: row.startedAt,
    ...(status === undefined ? {} : { status }),
    row,
  };
}

/** A worker turn's rows: its calls folded with their results, its words beside. */
function workerRows(rows: readonly TimelineRow[]): ListRow[] {
  // The turn's closing words are relayed twice — as its last `message`
  // activity and as its `turn-message` — and are one message to a reader: the
  // activity's row stands for both, so an address naming either opens it.
  const said = new Map<string, TimelineRow>();
  for (const row of rows)
    if (
      row.rowKind === "event" &&
      row.event.kind === "turn-activity" &&
      row.event.fields?.kind === "message"
    )
      said.set(row.event.description ?? "", row);
  const echoes = new Map<string, string[]>();
  const kept = rows.filter((row) => {
    if (row.rowKind !== "event" || row.event.kind !== "turn-message")
      return true;
    const activity = said.get(row.event.description ?? "");
    if (activity === undefined) return true;
    echoes.set(activity.id, [...(echoes.get(activity.id) ?? []), row.id]);
    return false;
  });
  const tools = kept.filter((row) => labelOf(row) === "tool");
  const folded = foldTools(tools, (row) => {
    const event = row.rowKind === "event" ? row.event : undefined;
    const kind = event?.fields?.kind;
    return {
      kind: typeof kind === "string" ? kind : "tool_call",
      ...(event?.tool?.index === undefined ? {} : { index: event.tool.index }),
      ...(event?.tool?.tool_call_id === undefined
        ? {}
        : { toolCallId: event.tool.tool_call_id }),
    };
  });
  const results = new Map(
    folded.flatMap(({ call, result }) =>
      result === undefined ? [] : [[result.id, call] as const],
    ),
  );
  const answer = new Map(
    folded.flatMap(({ call, result }) =>
      result === undefined ? [] : [[call.id, result] as const],
    ),
  );
  return kept
    .filter((row) => !results.has(row.id))
    .map((row) => {
      const listed = journalRow(row, answer.get(row.id));
      const also = echoes.get(row.id);
      return also === undefined
        ? listed
        : { ...listed, aliases: [...listed.aliases, ...also] };
    });
}

/** One served judge turn's rows: its calls, reasoning and messages, then its ruling. */
function judgeRows(
  turn: ConversationTurn,
  settled: boolean | undefined,
): { readonly rows: ListRow[]; readonly word?: RulingWord } {
  const at = turn.startedAt ?? turn.timestamp;
  const calls = foldTools(turn.tools, (tool: ToolEntry) => ({
    kind: tool.kind,
    index: tool.index,
    ...(tool.toolCallId === undefined ? {} : { toolCallId: tool.toolCallId }),
  }));
  const items: { index: number; row: ListRow }[] = [];
  for (const { call, result } of calls) {
    const line = toolLine(call.input);
    const id = conversationItemId(turn.id, {
      kind: "tool_call",
      index: call.index,
      ...(call.toolCallId === undefined ? {} : { toolCallId: call.toolCallId }),
    });
    const name = call.name ?? undefined;
    const status = result?.status ?? call.status;
    const title = [name, line.lead, line.command].filter(Boolean).join(" ");
    items.push({
      index: call.index,
      row: {
        id,
        aliases: [],
        label: "tool",
        type: "tool",
        title: title === "" ? "Tool call" : title,
        ...(name === undefined ? {} : { tool: name }),
        ...line,
        ...(status === undefined ? {} : { status }),
        row: itemRow(id, at),
      },
    });
  }
  for (const said of turn.agentEvents ?? []) {
    const id = conversationItemId(turn.id, {
      kind: said.kind,
      index: said.index,
    });
    items.push({
      index: said.index,
      row: {
        id,
        aliases: [],
        label: said.kind,
        type: said.kind,
        title: said.text,
        row: itemRow(id, at),
      },
    });
  }
  items.sort((left, right) => left.index - right.index);
  const rows = items.map(({ row }) => row);
  const kind = turn.judge?.kind;
  const ruling =
    turn.assistant === null || turn.assistant === ""
      ? undefined
      : readRuling(turn.assistant, kind === "verdict" ? settled : undefined);
  if (ruling !== undefined) {
    const id = conversationItemId(turn.id, "answer");
    rows.push({
      id,
      aliases: [],
      label: "message",
      type: "message",
      title: ruling.sentence,
      row: itemRow(id, turn.timestamp),
    });
  }
  return {
    rows,
    ...(ruling?.word === null || ruling === undefined
      ? {}
      : { word: ruling.word }),
  };
}

function itemRow(id: string, at: string): TimelineRow {
  const row = conversationItemRow(id, at);
  if (row === undefined) throw new Error(`not a conversation item: ${id}`);
  return row;
}

/** Whether a served judge turn carries what its history said, or only its bounds. */
function transcribed(turn: ConversationTurn): boolean {
  return (
    turn.user !== "" ||
    turn.tools.length > 0 ||
    (turn.agentEvents ?? []).length > 0
  );
}

/** The rulings a judge conversation serves, each on the worker turn it ruled on. */
function servedRulings(
  card: CardGathering,
  conversation: JudgeConversation,
  lastWorker: number | undefined,
): {
  readonly turn: number;
  readonly group: Omit<TurnGroup, "id" | "entries"> & { readonly key: string };
}[] {
  const placed: {
    turn: number;
    group: Omit<TurnGroup, "id" | "entries"> & { key: string };
  }[] = [];
  let supervisors = 0;
  for (const turn of conversation.turns) {
    const kind = turn.judge?.kind;
    if (kind !== "supervisor" && kind !== "verdict") continue;
    if (kind === "supervisor") supervisors += 1;
    const ruled =
      turn.judge?.rules_on === undefined || card.conversation === undefined
        ? undefined
        : workerTurnNumber(card.conversation, turn.judge.rules_on.turn);
    const number =
      ruled ??
      (kind === "supervisor" ? supervisors : (lastWorker ?? supervisors));
    const read = transcribed(turn)
      ? judgeRows(turn, card.settledVerdict)
      : missingHistory(card, number, turn, card.settledVerdict);
    placed.push({
      turn: number,
      group: {
        key: turn.id,
        role: kind,
        turn: number,
        opener: conversationItemId(turn.id, "prompt"),
        ...(read.word === undefined ? {} : { word: read.word }),
        ...(turn.startedAt === undefined || turn.startedAt === null
          ? {}
          : { startedAt: turn.startedAt }),
        endedAt: turn.timestamp,
        rows: read.rows,
      },
    });
  }
  return placed;
}

/** A ruling whose history is gone, read from the journal's own supervisor message. */
function missingHistory(
  card: CardGathering,
  number: number,
  turn: ConversationTurn,
  settled: boolean | undefined,
): { readonly rows: ListRow[]; readonly word?: RulingWord } {
  const journal = card.rulings.get(number);
  const rows = (journal?.rows ?? []).map((row) => journalRow(row));
  const said =
    journal?.rows.find((row) => row.rowKind === "event")?.rowKind === "event"
      ? journal.rows[0]
      : undefined;
  const text = said?.rowKind === "event" ? said.event.description : undefined;
  const ruling =
    text === undefined
      ? undefined
      : readRuling(text, turn.judge?.kind === "verdict" ? settled : undefined);
  return {
    rows,
    ...(ruling?.word === null || ruling === undefined
      ? {}
      : { word: ruling.word }),
  };
}

/** The journal's own rulings, for a dispatch whose judge conversation is not read. */
function journalRulings(card: CardGathering) {
  return [...card.rulings.entries()]
    .sort(([left], [right]) => left - right)
    .map(([turn, held]) => {
      const rows = held.rows.map((row) => journalRow(row));
      const first = held.rows[0];
      const text =
        first?.rowKind === "event" ? first.event.description : undefined;
      const ruling = text === undefined ? undefined : readRuling(text);
      return {
        turn,
        group: {
          key: `journal.${turn}`,
          role: "supervisor" as const,
          turn,
          ...(held.opener === undefined ? {} : { opener: held.opener }),
          ...(ruling?.word === null || ruling === undefined
            ? {}
            : { word: ruling.word }),
          ...(held.startedAt === undefined
            ? {}
            : { startedAt: held.startedAt }),
          ...(held.endedAt === undefined ? {} : { endedAt: held.endedAt }),
          rows,
        },
      };
    });
}

function filtered(
  rows: readonly ListRow[],
  hidden: ReadonlySet<EventType>,
): ListRow[] {
  return hidden.size === 0
    ? [...rows]
    : rows.filter((row) => !hidden.has(row.type));
}

function buildCard(
  card: CardGathering,
  judge: JudgeRead | undefined,
  hidden: ReadonlySet<EventType>,
  every: ListRow[],
): DispatchCard {
  const id = card.dispatch.id;
  const groups: TurnGroup[] = [];
  const keep = (
    group: Omit<TurnGroup, "id" | "rows" | "entries"> & {
      readonly key: string;
      readonly rows: readonly ListRow[];
    },
  ) => {
    every.push(...group.rows);
    const rows = filtered(group.rows, hidden);
    // A group the filter emptied goes with its rows; one that holds nothing yet
    // is a turn still starting, and stays.
    if (rows.length === 0 && group.rows.length > 0) return;
    const { key, ...rest } = group;
    groups.push({
      ...rest,
      id: `${id}~${key}`,
      rows,
      entries: groupEntries(rows),
    });
  };
  keep({
    key: "session",
    role: "session",
    ...(card.startedAt === "" ? {} : { startedAt: card.startedAt }),
    rows: card.session.map((row) => journalRow(row)),
  });
  const workers = [...card.workers.entries()].sort(([a], [b]) => a - b);
  const lastWorker = workers.at(-1)?.[0];
  const rulings =
    judge?.state === "served"
      ? servedRulings(card, judge.conversation, lastWorker)
      : journalRulings(card);
  const placed = new Set<number>();
  for (const [turn, held] of workers) {
    keep({
      key: `worker.${turn}`,
      role: "worker",
      turn,
      ...(held.opener === undefined ? {} : { opener: held.opener }),
      ...(held.startedAt === undefined ? {} : { startedAt: held.startedAt }),
      ...(held.endedAt === undefined ? {} : { endedAt: held.endedAt }),
      ...(held.sealedUsage === undefined
        ? {}
        : { sealedUsage: held.sealedUsage }),
      rows: workerRows(held.rows),
    });
    rulings.forEach((ruling, index) => {
      if (ruling.turn !== turn) return;
      placed.add(index);
      keep(ruling.group);
    });
  }
  // A ruling on a turn this window does not hold still reads, after the rest.
  rulings.forEach((ruling, index) => {
    if (!placed.has(index)) keep(ruling.group);
  });
  return {
    id,
    label: card.dispatch.label,
    startedAt: card.startedAt,
    turns: workers.length,
    groups,
    ...(card.conversation === undefined
      ? {}
      : { conversation: card.conversation }),
    judgeStamp: `${card.supervisorEnds}|${card.settled === true ? "settled" : "live"}`,
    judged:
      card.rulings.size > 0 ||
      card.judgeSession === true ||
      card.settledVerdict !== undefined,
  };
}

/**
 * Whether a row is the dispatched session's own and is read in its card: the
 * session's sessions, its turns' records, its members' lifecycle and the
 * records filed under its session. Everything else a dispatch's time holds — a
 * verification, a surface, an edit, a check a host observed — is the node's,
 * read in time order between the cards as it always was, where its loops still
 * collapse and its surfaces still join.
 */
function inCard(row: TimelineRow): boolean {
  if (row.rowKind === "span")
    return row.kind === "dispatch" || row.kind === "pr-drafting";
  if (row.rowKind !== "event") return false;
  const { kind } = row.event;
  return (
    SESSION_KINDS.has(kind) ||
    kind.startsWith("turn-") ||
    kind.startsWith("member-")
  );
}
const quiet = (row: TimelineRow): boolean => !inCard(row);

/**
 * The event list of one node: its dispatches as cards of turns, and every record
 * outside a dispatch as the quiet rows between them.
 *
 * `judges` is each card's served judge conversation, by the card's id.
 */
export function dispatchList(
  tree: readonly TimelineRow[],
  judges: ReadonlyMap<string, JudgeRead>,
  hidden: ReadonlySet<EventType>,
): DispatchList {
  const chronological: (
    | { kind: "card"; card: CardGathering; members: TimelineRow[] }
    | { kind: "rows"; rows: TimelineRow[] }
  )[] = [];
  const cards = new Map<
    string,
    { card: CardGathering; members: TimelineRow[] }
  >();
  for (const top of joinRows(tree)) {
    if (top.dispatch === undefined || quiet(top)) {
      const last = chronological.at(-1);
      const row = top.dispatch === undefined ? top : withoutDispatch(top);
      if (last?.kind === "rows") last.rows.push(row);
      else chronological.push({ kind: "rows", rows: [row] });
      continue;
    }
    const members = flattenRows([top]).filter((row) => !quiet(row));
    const quietMembers = flattenRows([top]).filter(quiet);
    const held = cards.get(top.dispatch.id);
    if (held === undefined) {
      const made = {
        card: {
          dispatch: top.dispatch,
          startedAt: top.startedAt,
          session: [],
          workers: new Map(),
          rulings: new Map(),
          supervisorEnds: 0,
        } satisfies CardGathering,
        members,
      };
      cards.set(top.dispatch.id, made);
      chronological.push({ kind: "card", ...made });
    } else held.members.push(...members);
    if (quietMembers.length > 0)
      chronological.push({
        kind: "rows",
        rows: quietMembers.map(withoutDispatch),
      });
  }
  const every: ListRow[] = [];
  const held: string[] = [];
  const counts = new Map<EventType, number>();
  const segments: ListSegment[] = [];
  for (const part of chronological) {
    if (part.kind === "rows") {
      for (const row of flattenRows(part.rows))
        counts.set(row.type, (counts.get(row.type) ?? 0) + 1);
      segments.push({
        kind: "rows",
        id: part.rows[0]?.id ?? "rows",
        rows: part.rows,
      });
      continue;
    }
    gatherCard(part.card, part.members);
    for (const member of part.members)
      held.push(member.id, ...(member.aliases ?? []));
    const before = every.length;
    const card = buildCard(
      part.card,
      judges.get(part.card.dispatch.id),
      hidden,
      every,
    );
    for (const row of every.slice(before))
      counts.set(row.type, (counts.get(row.type) ?? 0) + 1);
    segments.push({ kind: "card", card });
  }
  return { segments: segments.reverse(), counts, rows: every, held };
}

function withoutDispatch(row: TimelineRow): TimelineRow {
  const copy: { -readonly [K in keyof TimelineRow]?: unknown } = {
    ...row,
    children: row.children.map(withoutDispatch),
  };
  delete copy.dispatch;
  // The copy is the row it was made from, less one optional field.
  return copy as TimelineRow;
}

/**
 * Which groups are open before the reader opens or folds any: the newest
 * dispatch's newest worker turn and the rulings on it, and nothing else.
 */
export function openByDefault(list: DispatchList): ReadonlySet<string> {
  const newest = list.segments
    .flatMap((segment) => (segment.kind === "card" ? [segment.card] : []))
    .reduce<DispatchCard | undefined>(
      (latest, card) =>
        latest === undefined ||
        Date.parse(card.startedAt) > Date.parse(latest.startedAt)
          ? card
          : latest,
      undefined,
    );
  if (newest === undefined) return new Set();
  const last = newest.groups.findLast((group) => group.role === "worker")?.turn;
  return new Set(
    newest.groups
      .filter(
        (group) =>
          last !== undefined && group.role !== "session" && group.turn === last,
      )
      .map(({ id }) => id),
  );
}

/** The group holding the row an address names, so a folded one opens on it. */
export function groupHolding(
  list: DispatchList,
  id: string | undefined,
): string | undefined {
  if (id === undefined) return undefined;
  for (const segment of list.segments) {
    if (segment.kind !== "card") continue;
    for (const group of segment.card.groups)
      if (group.rows.some((row) => row.id === id || row.aliases.includes(id)))
        return group.id;
  }
  return undefined;
}

/** The block holding the row an address names, so a closed one opens on it. */
export function blockHolding(
  list: DispatchList,
  id: string | undefined,
): string | undefined {
  if (id === undefined) return undefined;
  for (const segment of list.segments) {
    if (segment.kind !== "card") continue;
    for (const group of segment.card.groups)
      for (const entry of group.entries)
        if (
          entry.kind === "block" &&
          entry.members.some((row) => row.id === id || row.aliases.includes(id))
        )
          return entry.block.id;
  }
  return undefined;
}

/** How many entries an open group shows before the reader asks for the rest. */
export const GROUP_ROW_LIMIT = 8;

/** What a group's header calls it. */
export function groupTitle(group: TurnGroup): string {
  switch (group.role) {
    case "session":
      return "Session";
    case "worker":
      return `Worker turn ${group.turn ?? ""}`.trim();
    case "supervisor":
      return `Judge ruling on turn ${group.turn ?? ""}`.trim();
    case "verdict":
      return `Final verdict on turn ${group.turn ?? ""}`.trim();
  }
}
