import type { DagConversation, TimelineEvent } from "@onepipeline-ui/dag-model";
// The ruling reader by its own path: this module draws the first screen, which must
// not evaluate the package index's zod schemas (`tests/e2e/ui.rs`).
import { type RulingWord, readRuling } from "@onepipeline-ui/dag-model/ruling";
import { type EventType, isRowKind } from "@onepipeline-ui/timeline-categories";
import { changeWords } from "../../lib/file-change";
import { usageLine } from "../../lib/sealed/shape";
import type { RowLabelKind } from "./event-category";
import {
  cycleRow,
  type DispatchGroup,
  inTimeOrder,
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
 * dispatch made outside every turn are `Session` groups. A turn's own start and end
 * records are its group's span and never rows.
 *
 * Every record is read at its own time, oldest first. A card and a turn hold only
 * records next to each other in that order: where another record falls between two
 * of theirs, they end there and continue after it, marked as continued.
 *
 * The judge's rows are not the journal's: the journal records none of a judge's
 * tool calls, reasoning or messages, so they are the served judge conversation's
 * own turns (`GET …/conversations/{session}.judge`), each at the time the ruling
 * was made. Until that conversation is read — or where a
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
  /** What a change to files changed, drawn as its counts and file names. */
  readonly change?: TimelineEvent["file_change"];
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
  /** The rest of a turn an earlier group began, after a record that fell inside it. */
  readonly continued: boolean;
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

/** What two rows must share to be one row of a loop: kind, label and words. */
function rowSameness(row: ListRow): string {
  // Two changes worded alike are still two diffs, each opened from its own row.
  const own = row.label === "file-change" ? row.id : undefined;
  return JSON.stringify([row.label, row.row.kind, row.title, row.command, own]);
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
  /** The dispatch the card is of, which every card continuing it shares. */
  readonly dispatch: string;
  readonly label: string;
  /** The rest of a dispatch an earlier card began. */
  readonly continued: boolean;
  /** When the first thing this card holds happened. */
  readonly startedAt: string;
  /** How many worker turns the whole dispatch took. */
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
  /** Reading order: oldest first, each segment ending where the next begins. */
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
 * Records a dispatch makes about its session rather than about a turn: read in the
 * turn under way when they were made, and in a `Session` group between turns.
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

/** What stands in a turn's place in the address of a change to files. */
const CHANGE_MARK = "change";

/** The address of one change to files, by the id its route opens it by. */
export function changeItemId(id: string): string {
  return ["", CHANGE_MARK, id].join(ITEM_MARK);
}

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
  if (turn === CHANGE_MARK) {
    if (part === "" || index !== undefined) return undefined;
    return addressedRow(
      {
        id,
        at,
        kind: "turn-activity",
        fields: { kind: "files_changed" },
        file_change: { id: part, during: [], summary: null },
      },
      "File change",
      "file-change",
    );
  }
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
  return addressedRow(event, turn, "session-record");
}

/** The row an address stands for, which no list holds. */
function addressedRow(
  event: TimelineEvent,
  displayLabel: string,
  type: "session-record" | "file-change",
): TimelineRow {
  return {
    rowKind: "event",
    event,
    id: event.id,
    kind: event.kind,
    label: "",
    startedAt: event.at,
    endedAt: null,
    durationMs: null,
    children: [],
    displayLabel,
    displayKind: "Conversation",
    category: "session",
    type,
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

/** Where an item reads in the list: its instant, then the order it was recorded in. */
type Place = readonly [time: number, order: number];

/** One worker turn, or one ruling read from the journal, as it is gathered. */
interface Gathering {
  startedAt?: string;
  endedAt?: string;
  start?: Place;
  end?: Place;
  /** The turn's own `turn-started` record, which opens it at its prompt. */
  opener?: string;
  /** A sealed turn's token usage, from its `turn-completed` record. */
  sealedUsage?: string;
  readonly rows: TimelineRow[];
}

interface CardGathering {
  readonly dispatch: DispatchGroup;
  /** Where each record of the node reads. */
  readonly placeOf: (row: TimelineRow) => Place;
  conversation?: string;
  /** The records naming no turn, which read in whichever is under way. */
  readonly loose: TimelineRow[];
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

function gatherCard(
  dispatch: DispatchGroup,
  rows: readonly TimelineRow[],
  placeOf: CardGathering["placeOf"],
): CardGathering {
  const card: CardGathering = {
    dispatch,
    placeOf,
    loose: [],
    workers: new Map(),
    rulings: new Map(),
    supervisorEnds: 0,
  };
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
  for (const row of rows) {
    if (row.rowKind !== "event") {
      card.loose.push(row);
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
        card.loose.push(row);
        continue;
      }
      const held =
        fields.role === SUPERVISOR_ROLE
          ? gathering(card.rulings, turn)
          : gathering(card.workers, turn);
      if (event.kind === "turn-started") {
        held.startedAt ??= row.startedAt;
        held.start ??= placeOf(row);
        held.opener ??= row.id;
      } else {
        held.endedAt = row.startedAt;
        held.end = placeOf(row);
        if (event.sealed !== undefined) held.sealedUsage = usageLine(event);
        if (fields.role === SUPERVISOR_ROLE) card.supervisorEnds += 1;
      }
      continue;
    }
    if (event.kind === "turn-message" && fields.role === SUPERVISOR_ROLE) {
      if (turn !== undefined) gathering(card.rulings, turn).rows.push(row);
      else card.loose.push(row);
      continue;
    }
    if (event.kind === "turn-activity") {
      const named =
        event.tool?.turn === undefined || card.conversation === undefined
          ? undefined
          : workerTurnNumber(card.conversation, event.tool.turn);
      if (named !== undefined) gathering(card.workers, named).rows.push(row);
      else card.loose.push(row);
      continue;
    }
    if (
      !SESSION_KINDS.has(event.kind) &&
      turn !== undefined &&
      fields.role !== SUPERVISOR_ROLE
    )
      gathering(card.workers, turn).rows.push(row);
    else card.loose.push(row);
  }
  return card;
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
    ...(event?.file_change === undefined ? {} : { change: event.file_change }),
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
  for (const change of turn.fileChanges ?? []) {
    // A change recorded with no history has no address to open it by.
    if (change.id === undefined) continue;
    const id = changeItemId(change.id);
    const moment = change.at ?? at;
    items.push({
      index: change.index ?? Number.MAX_SAFE_INTEGER,
      row: {
        id,
        aliases: [],
        label: "file-change",
        type: "file-change",
        title: changeWords(change),
        change,
        row: itemRow(id, moment),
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

/** A turn's header, whichever of its parts it is drawn over. */
type TurnHead = Omit<
  TurnGroup,
  "id" | "rows" | "entries" | "continued" | "opener" | "sealedUsage"
> & { readonly key: string } & Pick<TurnGroup, "opener" | "sealedUsage">;

/** One ruling, with where it began and where it ended in the list. */
interface PlacedRuling {
  readonly head: TurnHead;
  readonly rows: readonly ListRow[];
  readonly start: Place;
  readonly end?: Place;
}

/**
 * Where a served judge turn reads. The judge's history carries instants and no
 * place in the journal, so one sharing an instant with the end of the turn it
 * ruled on reads right after it.
 */
function servedPlace(card: CardGathering, turn: number, at: string): Place {
  const ruled = card.workers.get(turn)?.end;
  return [Date.parse(at), ruled === undefined ? 0 : ruled[1] + 0.5];
}

/** The rulings a judge conversation serves, each at the time it was made. */
function servedRulings(
  card: CardGathering,
  conversation: JudgeConversation,
  lastWorker: number | undefined,
): PlacedRuling[] {
  const placed: PlacedRuling[] = [];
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
    const said = transcribed(turn);
    const read = said
      ? judgeRows(turn, card.settledVerdict)
      : missingHistory(card, number, turn, card.settledVerdict);
    placed.push({
      start: servedPlace(card, number, turn.startedAt ?? turn.timestamp),
      // A turn whose history is gone is served with no more than its start.
      end:
        (said ? undefined : card.rulings.get(number)?.end) ??
        servedPlace(card, number, turn.timestamp),
      rows: read.rows,
      head: {
        key: turn.id,
        role: kind,
        turn: number,
        opener: conversationItemId(turn.id, "prompt"),
        ...(read.word === undefined ? {} : { word: read.word }),
        ...(turn.startedAt === undefined || turn.startedAt === null
          ? {}
          : { startedAt: turn.startedAt }),
        endedAt: turn.timestamp,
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
function journalRulings(card: CardGathering): PlacedRuling[] {
  return [...card.rulings.entries()].flatMap(([turn, held]) => {
    const first = held.rows[0];
    const start =
      held.start ?? (first === undefined ? held.end : card.placeOf(first));
    if (start === undefined) return [];
    const text =
      first?.rowKind === "event" ? first.event.description : undefined;
    const ruling = text === undefined ? undefined : readRuling(text);
    return [
      {
        start,
        ...(held.end === undefined ? {} : { end: held.end }),
        rows: held.rows.map((row) => journalRow(row)),
        head: {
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
        },
      },
    ];
  });
}

/** One thing the list places: a row outside every card, or a piece of a card. */
type Item =
  | {
      readonly place: Place;
      readonly kind: "outside";
      readonly row: TimelineRow;
    }
  | {
      readonly place: Place;
      readonly kind: "open" | "close";
      readonly card: GatheredCard;
      readonly head: TurnHead;
    }
  | {
      readonly place: Place;
      readonly kind: "row";
      readonly card: GatheredCard;
      /** Absent for a record naming no turn. */
      readonly head?: TurnHead;
      readonly row: ListRow;
    };

/** One dispatch gathered, and what every card of it says. */
interface GatheredCard {
  readonly shared: Omit<
    DispatchCard,
    "id" | "continued" | "startedAt" | "groups"
  >;
  readonly items: readonly Item[];
}

/** One dispatch's turns, rulings and loose records, each at its place. */
function gatherItems(
  card: CardGathering,
  judge: JudgeRead | undefined,
): GatheredCard {
  const items: Item[] = [];
  const made: GatheredCard = {
    shared: {
      dispatch: card.dispatch.id,
      label: card.dispatch.label,
      turns: card.workers.size,
      ...(card.conversation === undefined
        ? {}
        : { conversation: card.conversation }),
      judgeStamp: `${card.supervisorEnds}|${card.settled === true ? "settled" : "live"}`,
      judged:
        card.rulings.size > 0 ||
        card.judgeSession === true ||
        card.settledVerdict !== undefined,
    },
    items,
  };
  const place = (
    head: TurnHead,
    rows: readonly ListRow[],
    start: Place | undefined,
    end: Place | undefined,
  ) => {
    if (start !== undefined)
      items.push({ kind: "open", place: start, card: made, head });
    for (const row of rows)
      items.push({
        kind: "row",
        place: listPlace(row, start, end, card.placeOf),
        card: made,
        head,
        row,
      });
    if (end !== undefined)
      items.push({ kind: "close", place: end, card: made, head });
  };
  const workers = [...card.workers.entries()].sort(([a], [b]) => a - b);
  for (const [turn, held] of workers)
    place(
      {
        key: `worker.${turn}`,
        role: "worker",
        turn,
        ...(held.opener === undefined ? {} : { opener: held.opener }),
        ...(held.startedAt === undefined ? {} : { startedAt: held.startedAt }),
        ...(held.endedAt === undefined ? {} : { endedAt: held.endedAt }),
        ...(held.sealedUsage === undefined
          ? {}
          : { sealedUsage: held.sealedUsage }),
      },
      workerRows(held.rows),
      held.start,
      held.end,
    );
  const rulings =
    judge?.state === "served"
      ? servedRulings(card, judge.conversation, workers.at(-1)?.[0])
      : journalRulings(card);
  for (const { head, rows, start, end } of rulings)
    place(head, rows, start, end);
  for (const row of card.loose)
    items.push({
      kind: "row",
      place: card.placeOf(row),
      card: made,
      row: journalRow(row),
    });
  return made;
}

/**
 * Where a turn's row reads: at its own record's place. A judge's steps are stamped
 * by nothing, so they read where its turn began, in the order it took them, and its
 * ruling where the turn ended.
 */
function listPlace(
  row: ListRow,
  start: Place | undefined,
  end: Place | undefined,
  placeOf: CardGathering["placeOf"],
): Place {
  if (row.row.rowKind === "event" && !row.id.startsWith(ITEM_MARK))
    return placeOf(row.row);
  const at = Date.parse(row.row.startedAt);
  if (end !== undefined && at === end[0]) return end;
  return start ?? [at, 0];
}

/** A run of items one card or one stretch between cards holds, being filled. */
type OpenSegment =
  | { readonly kind: "rows"; readonly rows: TimelineRow[] }
  | {
      readonly kind: "card";
      readonly card: GatheredCard;
      readonly continued: boolean;
      readonly startedAt: number;
      readonly groups: OpenGroup[];
    };

interface OpenGroup {
  readonly head: TurnHead;
  readonly continued: boolean;
  readonly at: number;
  readonly rows: ListRow[];
}

/** The turns under way in one dispatch as the list is walked, latest last. */
function underWay(open: TurnHead[], ended: Set<TurnHead>, item: Item): void {
  if (item.kind === "outside" || item.kind === "row") {
    // A turn whose start this window does not hold is under way from its first row.
    if (
      item.kind === "row" &&
      item.head !== undefined &&
      !ended.has(item.head) &&
      !open.some(({ key }) => key === item.head?.key)
    )
      open.push(item.head);
    return;
  }
  if (item.kind === "close") ended.add(item.head);
  const { head } = item;
  const kept = open.filter(
    ({ key, role }) =>
      key !== head.key &&
      // A worker turn no record closed ends where the next begins.
      !(item.kind === "open" && head.role === "worker" && role === "worker"),
  );
  open.splice(0, open.length, ...kept, ...(item.kind === "open" ? [head] : []));
}

/** The items, in order, as the cards and the stretches between them. */
function segmentsOf(
  items: readonly Item[],
  hidden: ReadonlySet<EventType>,
): OpenSegment[] {
  const segments: OpenSegment[] = [];
  const open = new Map<GatheredCard, TurnHead[]>();
  const ended = new Set<TurnHead>();
  const begun = new Set<string>();
  // A group the filter emptied goes with its rows; one that holds nothing yet is a
  // turn still starting, and stays.
  const emptied = new Set<TurnHead>();
  if (hidden.size > 0) {
    const kept = new Set<TurnHead>();
    for (const item of items) {
      if (item.kind !== "row" || item.head === undefined) continue;
      emptied.add(item.head);
      if (!hidden.has(item.row.type)) kept.add(item.head);
    }
    for (const head of kept) emptied.delete(head);
  }
  for (const item of items) {
    if (item.kind === "outside") {
      if (hidden.has(item.row.type)) continue;
      const last = segments.at(-1);
      if (last?.kind === "rows") last.rows.push(item.row);
      else segments.push({ kind: "rows", rows: [item.row] });
      continue;
    }
    const { card } = item;
    const turns = open.get(card) ?? [];
    open.set(card, turns);
    underWay(turns, ended, item);
    if (item.kind === "close") continue;
    if (item.kind === "row" && hidden.has(item.row.type)) continue;
    if (item.kind === "open" && emptied.has(item.head)) continue;
    const head = item.head ??
      turns.findLast((turn) => !emptied.has(turn)) ?? {
        key: "session",
        role: "session" as const,
      };
    const at = item.place[0];
    let segment = segments.at(-1);
    if (segment?.kind !== "card" || segment.card !== card) {
      segment = {
        kind: "card",
        card,
        continued: begun.has(card.shared.dispatch),
        startedAt: at,
        groups: [],
      };
      begun.add(card.shared.dispatch);
      segments.push(segment);
    }
    let group = segment.groups.at(-1);
    if (group?.head.key !== head.key) {
      const key = `${card.shared.dispatch}${ITEM_MARK}${head.key}`;
      group = { head, continued: begun.has(key), at, rows: [] };
      begun.add(key);
      segment.groups.push(group);
    }
    if (item.kind === "row") group.rows.push(item.row);
  }
  return segments;
}

/** A gathered card as the list draws it. */
function drawnCard(
  segment: Extract<OpenSegment, { kind: "card" }>,
): DispatchCard {
  const { shared } = segment.card;
  // A later part is named after the first thing it holds, so records appended to it
  // leave its name, and what the reader did to it, alone.
  const named = (key: string, continued: boolean, first: string | undefined) =>
    continued ? `${key}${ITEM_MARK}${first ?? "open"}` : key;
  return {
    ...shared,
    id: named(
      shared.dispatch,
      segment.continued,
      segment.groups[0]?.rows[0]?.id ?? segment.groups[0]?.head.opener,
    ),
    continued: segment.continued,
    startedAt: new Date(segment.startedAt).toISOString(),
    groups: segment.groups.map(({ head, continued, at, rows }): TurnGroup => {
      const { key, opener, sealedUsage, ...rest } = head;
      const session = head.role === "session";
      return {
        ...rest,
        id: named(
          `${shared.dispatch}${ITEM_MARK}${key}`,
          continued,
          rows[0]?.id,
        ),
        // Each stretch between turns is a stretch of its own, not the rest of one.
        continued: continued && !session,
        ...(continued || session
          ? { startedAt: new Date(at).toISOString() }
          : {}),
        ...(continued || opener === undefined ? {} : { opener }),
        ...(continued || sealedUsage === undefined ? {} : { sealedUsage }),
        rows,
        entries: groupEntries(rows),
      };
    }),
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
 * The event list of one node, oldest first: its dispatches as cards of turns, and
 * every record outside a dispatch as the quiet rows between them. A record made
 * inside a dispatch's time and outside its session ends the card, which continues
 * after it.
 *
 * `judges` is each dispatch's served judge conversation, by the dispatch's id.
 */
export function dispatchList(
  tree: readonly TimelineRow[],
  judges: ReadonlyMap<string, JudgeRead>,
  hidden: ReadonlySet<EventType>,
): DispatchList {
  const items: Item[] = [];
  const members = new Map<
    string,
    { readonly dispatch: DispatchGroup; readonly rows: TimelineRow[] }
  >();
  const counts = new Map<EventType, number>();
  const count = (type: EventType) =>
    counts.set(type, (counts.get(type) ?? 0) + 1);
  const held: string[] = [];
  const listed = joinRows(inTimeOrder(tree));
  const placed = new Map(listed.map(({ id }, at) => [id, at]));
  const placeOf = (row: TimelineRow): Place => [
    Date.parse(row.startedAt),
    placed.get(row.id) ?? listed.length,
  ];
  for (const row of listed) {
    if (row.dispatch === undefined || quiet(row)) {
      count(row.type);
      items.push({
        kind: "outside",
        place: placeOf(row),
        row: row.dispatch === undefined ? row : withoutDispatch(row),
      });
      continue;
    }
    held.push(row.id, ...(row.aliases ?? []));
    const card = members.get(row.dispatch.id);
    if (card === undefined)
      members.set(row.dispatch.id, { dispatch: row.dispatch, rows: [row] });
    else card.rows.push(row);
  }
  const rows: ListRow[] = [];
  for (const { dispatch, rows: own } of members.values()) {
    const card = gatherItems(
      gatherCard(dispatch, own, placeOf),
      judges.get(dispatch.id),
    );
    for (const item of card.items) {
      items.push(item);
      if (item.kind !== "row") continue;
      rows.push(item.row);
      count(item.row.type);
    }
  }
  items.sort(
    ({ place: left }, { place: right }) =>
      left[0] - right[0] || left[1] - right[1],
  );
  return {
    segments: segmentsOf(items, hidden).map((segment) =>
      segment.kind === "rows"
        ? { ...segment, id: segment.rows[0]?.id ?? "rows" }
        : { kind: "card", card: drawnCard(segment) },
    ),
    counts,
    rows,
    held,
  };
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
 * Which groups are open before the reader opens or folds any: every part of the
 * newest dispatch's newest worker turn and of the rulings on it. While the node is
 * still running the list's last group is open too, so its newest record is in view.
 */
export function openByDefault(
  list: DispatchList,
  live = false,
): ReadonlySet<string> {
  const cards = list.segments.flatMap((segment) =>
    segment.kind === "card" ? [segment.card] : [],
  );
  const newest = cards.findLast((card) => !card.continued)?.dispatch;
  const groups = cards
    .filter((card) => card.dispatch === newest)
    .flatMap((card) => card.groups);
  const last = Math.max(
    ...groups.map((group) => (group.role === "worker" ? (group.turn ?? 0) : 0)),
  );
  const newestGroup = live ? cards.at(-1)?.groups.at(-1) : undefined;
  return new Set([
    ...groups
      .filter((group) => group.role !== "session" && group.turn === last)
      .map(({ id }) => id),
    ...(newestGroup === undefined ? [] : [newestGroup.id]),
  ]);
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

/** Where a group read from its newest rows back starts. */
export interface Tail {
  readonly group: string;
  readonly row: string;
}

/** The newest group's last rows, as many as a group shows: a live list's end. */
export function newestTail(list: DispatchList): Tail | undefined {
  const last = list.segments.findLast((segment) => segment.kind === "card");
  const group = last?.kind === "card" ? last.card.groups.at(-1) : undefined;
  const entry = group?.entries.at(-GROUP_ROW_LIMIT) ?? group?.entries[0];
  if (group === undefined || entry === undefined) return undefined;
  const row = entry.kind === "row" ? entry.row : entry.members[0];
  return row === undefined ? undefined : { group: group.id, row: row.id };
}

/**
 * Which of a group's entries are shown: its first few, or — read from its newest
 * rows back — every one from the row `from` names.
 */
export function shownEntries(
  group: TurnGroup,
  from: string | undefined,
): readonly [start: number, end: number] {
  const start =
    from === undefined
      ? -1
      : group.entries.findIndex((entry) =>
          entry.kind === "row"
            ? entry.row.id === from
            : entry.members.some((row) => row.id === from),
        );
  return start < 0 ? [0, GROUP_ROW_LIMIT] : [start, group.entries.length];
}

/** How many rows some of a group's entries hold. */
export function rowsHeld(entries: readonly GroupEntry[]): number {
  return entries.reduce(
    (total, entry) => total + (entry.kind === "row" ? 1 : entry.members.length),
    0,
  );
}

/** What a card is called: its dispatch, and that it is the rest of it. */
export function cardTitle(card: DispatchCard): string {
  return card.continued ? `${card.label}, continued` : card.label;
}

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
