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

/** The judge conversation the read API serves beside a worker conversation. */
export function judgeConversationId(conversation: string): string {
  return `${conversation}.judge`;
}

/**
 * Each shown dispatch's served judge conversation, read once and again only when
 * its stamp moves — when the stream records one more supervisor turn ending, or
 * the member settling — and never for any other change of the timeline, which a
 * live run makes several times a second.
 *
 * A read in flight keeps what the last one served on screen, so a live list
 * does not blink back to the journal's own ruling while it is read again; one
 * that fails says the dispatch's judge is not served, which is what a dispatch
 * whose judge has not run yet answers.
 */
export function useJudgeConversations(
  client: TelemetryClient,
  runId: string,
  targets: readonly JudgeTarget[],
): ReadonlyMap<string, JudgeRead> {
  const [reads, setReads] = useState<ReadonlyMap<string, JudgeRead>>(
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
  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  useEffect(() => {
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
          if (!mounted.current || asked.current.get(id) !== ask) return;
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
  return reads;
}
