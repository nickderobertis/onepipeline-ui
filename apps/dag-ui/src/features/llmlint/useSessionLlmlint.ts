import {
  type AgentSession,
  LLMLINT_ROLE,
  type SessionLlmlint,
} from "@onepipeline-ui/dag-model";
import type { TelemetryClient } from "@onepipeline-ui/telemetry-client";
import { useEffect, useState } from "react";
import { useRead } from "../../lib/useRead";

/** What a panel knows of the session it opened. */
export type OpenedSession =
  /** One harness record of it, whose session the run's agents name. */
  | { readonly historyId: string; readonly node?: string }
  /** An llmlint member's conversation, and the sessions its records name. */
  | {
      readonly conversation: string;
      readonly sessions: readonly string[];
      readonly node?: string;
    };

/** Where the llmlint result of an opened session stands. */
export type LlmlintReading =
  /** Not an llmlint session, or not known to be one yet. */
  | { readonly state: "none" }
  | { readonly state: "reading" }
  | {
      readonly state: "not-recorded" | "unavailable";
      readonly reason: string;
    }
  | (SessionLlmlint & { readonly state: "recorded" });

const NAMED_NOWHERE =
  "The run's records name no oneharness session for this conversation, which is what llmlint's record is found by.";

/** How long the links of a result are given before it is read once more for them. */
const LINKS_MS = 1_000;

const isLlmlint = (session: AgentSession) =>
  session.labels.role === LLMLINT_ROLE;

/** The llmlint session `opened` is among `listed`; `undefined` where it is none. */
function sessionIn(
  listed: readonly AgentSession[],
  opened: OpenedSession,
): string | undefined {
  return listed.find(
    (session) =>
      isLlmlint(session) &&
      ("historyId" in opened
        ? session.runs.some((run) => run.history_id === opened.historyId)
        : session.labels.session === opened.conversation),
  )?.history_session;
}

/** Whether a rule's definition is on a host and its address had not been made yet. */
const lacksLinks = (result: SessionLlmlint | undefined): boolean =>
  result?.state === "recorded" &&
  (result.run.rule_set?.rules.some(
    ({ source, url }) => source.repository !== null && url === null,
  ) ??
    false);

/**
 * What llmlint decided in the session a panel opened, read when it opens. An answer
 * goes out before its links are all made, so one without some is read once more.
 */
export function useSessionLlmlint(
  client: TelemetryClient,
  runId: string,
  opened: OpenedSession | undefined,
): LlmlintReading {
  const known =
    opened !== undefined && "sessions" in opened
      ? opened.sessions.at(-1)
      : undefined;
  const listed = known === undefined ? opened : undefined;
  // A run id and a node id never hold a slash, so the pair cannot spell another pair.
  const agents = useRead(
    listed === undefined ? undefined : `${runId}/${listed.node ?? ""}`,
    () =>
      listed?.node === undefined
        ? client.getAgents(runId)
        : client.getNodeAgents(runId, listed.node),
    0,
  );
  const session =
    known ??
    (listed === undefined
      ? undefined
      : sessionIn(agents.value?.sessions ?? [], listed));
  const [linked, setLinked] = useState<string>();
  const result = useRead(
    session === undefined ? undefined : `${runId}/${session}`,
    () => client.getSessionLlmlint(runId, session ?? ""),
    linked === session ? 1 : 0,
  );
  const unlinked = session !== linked && lacksLinks(result.value);
  useEffect(() => {
    if (!unlinked) return;
    const timer = setTimeout(() => setLinked(session), LINKS_MS);
    return () => clearTimeout(timer);
  }, [unlinked, session]);

  if (session === undefined) {
    // Only an llmlint member's conversation is known to be llmlint's by itself.
    if (listed === undefined || !("conversation" in listed))
      return { state: "none" };
    if (agents.loading) return { state: "reading" };
    return agents.error === undefined
      ? { state: "not-recorded", reason: NAMED_NOWHERE }
      : { state: "unavailable", reason: agents.error.message };
  }
  if (result.value !== undefined) return result.value;
  return result.error === undefined
    ? { state: "reading" }
    : { state: "unavailable", reason: result.error.message };
}
