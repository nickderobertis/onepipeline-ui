import type { ConversationTurn } from "@oneharness/ui";
import type {
  AgentRole,
  DagConversation,
  TransportRole,
} from "@onepipeline-ui/dag-model";
import { turnChanges } from "../../lib/file-change";
import { workerTurnNumber } from "./dispatch-list";
import { turnTaker } from "./timeline-model";

type Turn = DagConversation["conversation"]["turns"][number];
type Call = Turn["tools"][number];

/**
 * A conversation's turns as its plot draws them: each under who took it and its
 * number, at the times the server read from the run's records.
 *
 * The cards below the plot are drawn from the turns as served. Three things are
 * said to the plot alone, because it draws nothing for them otherwise: the moment
 * of a call whose record holds only its end, how far a turn nothing has closed has
 * got, and when the reply was said.
 */
export function timelineTurns(
  conversation: DagConversation["conversation"],
  role: AgentRole | undefined,
  transport: TransportRole | undefined,
): readonly ConversationTurn[] {
  const taker = turnTaker(role, transport);
  return conversation.turns.map((turn, position) => {
    const tools = turn.tools.map(placedCall);
    const agentEvents = withReply(turn);
    const reached = lastMoment(turn);
    return {
      ...turn,
      fileChanges: turnChanges(turn.fileChanges),
      // Numbered as its address is, so a turn opened alone keeps its number.
      label: `${taker} turn ${workerTurnNumber(conversation.id, turn.id) ?? position + 1}`,
      tools,
      ...(agentEvents === undefined ? {} : { agentEvents }),
      ...(reached === undefined ? {} : { finishedAt: reached }),
    };
  });
}

/**
 * A call only its end is recorded for — a Codex call whose length nothing
 * measured — drawn as the moment it ended, rather than listed as having no time.
 */
function placedCall(call: Call): Call {
  return call.startedAt === undefined &&
    call.durationMs === undefined &&
    call.finishedAt !== undefined
    ? { ...call, startedAt: call.finishedAt }
    : call;
}

/** The turn's words with its reply after them, where a record says when it came. */
function withReply(turn: Turn): Turn["agentEvents"] {
  if (turn.repliedAt === undefined || !turn.assistant) return turn.agentEvents;
  const said = turn.agentEvents ?? [];
  const last = [...said, ...turn.tools].reduce(
    (highest, { index }) => Math.max(highest, index),
    -1,
  );
  return [
    ...said,
    {
      index: last + 1,
      kind: "message",
      text: turn.assistant,
      finishedAt: turn.repliedAt,
    },
  ];
}

/**
 * The latest moment recorded inside a turn that has started and that nothing has
 * closed: its bar runs that far. `undefined` for a turn that carries its own
 * length or end, or records nothing after its start.
 *
 * Never the reader's clock: what a silent turn is doing now is not recorded.
 */
function lastMoment(turn: Turn): string | undefined {
  if (
    typeof turn.durationMs === "number" ||
    typeof turn.finishedAt === "string" ||
    typeof turn.startedAt !== "string"
  )
    return undefined;
  let latest = turn.startedAt;
  for (const moment of [
    ...[...turn.tools, ...(turn.agentEvents ?? [])].flatMap(
      ({ startedAt, finishedAt }) => [startedAt, finishedAt],
    ),
    turn.repliedAt,
  ])
    if (moment !== undefined && Date.parse(moment) > Date.parse(latest))
      latest = moment;
  return latest === turn.startedAt ? undefined : latest;
}
