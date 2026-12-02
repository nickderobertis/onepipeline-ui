import type { TelemetryClient } from "@onepipeline-ui/telemetry-client";
import { useEffect, useMemo, useRef, useState } from "react";
import type { JudgeRead } from "./dispatch-list";

/** One dispatch whose judge conversation the event list reads. */
export interface JudgeTarget {
  /** The card's id, which the reads are keyed by. */
  readonly id: string;
  /** The worker conversation; its judge is served as `<conversation>.judge`. */
  readonly conversation: string;
  /** What the read is asked again on; see `DispatchCard.judgeStamp`. */
  readonly stamp: string;
}

/** What the event list holds of its dispatches' judge conversations. */
export interface JudgeConversations {
  /** Each card's newest read, by card id. */
  readonly reads: ReadonlyMap<string, JudgeRead>;
  /** Whether a shown card's read for its current stamp has yet to land. */
  readonly pending: boolean;
}

/** The judge conversation the read API serves beside a worker conversation. */
export function judgeConversationId(conversation: string): string {
  return `${conversation}.judge`;
}

/** Whether `conversation` is a judge's own, as {@link judgeConversationId} names one. */
export function isJudgeConversation(conversation: string): boolean {
  return conversation.endsWith(judgeConversationId(""));
}

/**
 * Each shown dispatch's served judge conversation, read once and again only when
 * its stamp moves — when the stream records one more supervisor turn ending, the
 * member settling, or the judge's history record growing — and never for any
 * other change of the timeline, which a live run makes several times a second.
 *
 * A read in flight keeps what the last one served on screen, so a live list
 * does not blink back to the journal's own ruling while it is read again, and a
 * reread that fails keeps it too. A first read that fails says the dispatch's
 * judge is not served, which is what a dispatch whose judge has not run yet
 * answers.
 *
 * `pending` says whether any shown dispatch's read for its current stamp has
 * not landed yet: until it has, a card may still swap the journal's own ruling
 * for the judge's served turns, so the list is still being filled. It is worked
 * out from what has landed rather than set beside the read, so no render after
 * a stamp moves reads as settled before the read for it was even asked.
 */
export function useJudgeConversations(
  client: TelemetryClient,
  runId: string,
  targets: readonly JudgeTarget[],
): JudgeConversations {
  const [reads, setReads] = useState<ReadonlyMap<string, JudgeRead>>(
    () => new Map(),
  );
  // Which ask each card's read last landed for, by the same key as `asked`.
  const [landed, setLanded] = useState<ReadonlyMap<string, string>>(
    () => new Map(),
  );
  // What was asked for each card, so a render that changes nothing the read is
  // keyed by — including React running an effect twice — asks nothing again.
  const asked = useRef(new Map<string, string>());
  const key = targets
    .map(({ id, conversation, stamp }) =>
      JSON.stringify([id, conversation, stamp]),
    )
    .join("\n");
  const wanted = useMemo(
    () =>
      key === ""
        ? []
        : key.split("\n").map((line) => {
            // Read back from the line `key` was just written as, three strings.
            const [id, conversation, stamp] = JSON.parse(line) as [
              string,
              string,
              string,
            ];
            return { id, conversation, stamp };
          }),
    [key],
  );
  useEffect(() => {
    // A card no longer shown has no read to land: its answer is dropped. A
    // card leaves only while the node's timeline is read again, which no
    // journey can hold open beside a judge read it also holds, so the hook's
    // own test drives that path and the browser journeys the other three.
    const shown = new Set(wanted.map(({ id }) => id));
    for (const id of asked.current.keys())
      if (!shown.has(id)) asked.current.delete(id);
    for (const { id, conversation, stamp } of wanted) {
      const ask = JSON.stringify([runId, conversation, stamp]);
      if (asked.current.get(id) === ask) continue;
      asked.current.set(id, ask);
      setReads((was) =>
        was.has(id) ? was : new Map(was).set(id, { state: "pending" }),
      );
      void client
        .getConversation(runId, judgeConversationId(conversation))
        .then(
          (served): JudgeRead => ({
            state: "served",
            conversation: served.conversation,
          }),
          (): JudgeRead => ({ state: "missing" }),
        )
        .then((read) => {
          // Only the newest read for a card lands, and only while it is shown.
          if (asked.current.get(id) !== ask) return;
          setLanded((was) => new Map(was).set(id, ask));
          setReads((was) => {
            const held = was.get(id);
            // A later read that failed keeps what an earlier one served.
            if (read.state === "missing" && held?.state === "served")
              return was;
            return new Map(was).set(id, read);
          });
        });
    }
  }, [client, runId, wanted]);
  const pending = wanted.some(
    ({ id, conversation, stamp }) =>
      landed.get(id) !== JSON.stringify([runId, conversation, stamp]),
  );
  return { reads, pending };
}
