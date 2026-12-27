import { Hint } from "@onebudgetspec/ui/lists";
import { useLayoutEffect, useRef } from "react";
import { RunResult } from "./places";
import type { LlmlintReading } from "./useSessionLlmlint";

/** What a reader moves the panel with, after which it is left where they put it. */
const MOVES = ["wheel", "touchmove", "pointerdown", "keydown"] as const;

/**
 * Puts the panel back at its top when a result arrives above a transcript that had
 * already been placed, unless the reader has moved since it opened.
 */
function useOpensOnResult(shown: boolean) {
  const top = useRef<HTMLElement>(null);
  const moved = useRef(false);
  useLayoutEffect(() => {
    const move = () => {
      moved.current = true;
    };
    for (const kind of MOVES)
      window.addEventListener(kind, move, { capture: true, passive: true });
    return () => {
      for (const kind of MOVES)
        window.removeEventListener(kind, move, { capture: true });
    };
  }, []);
  useLayoutEffect(() => {
    if (shown && !moved.current)
      top.current?.scrollIntoView({ block: "start" });
  }, [shown]);
  return top;
}

/** What llmlint decided in the session a panel opened, above its transcript. */
export function SessionResult({
  reading,
}: {
  readonly reading: LlmlintReading;
}) {
  const { state } = reading;
  const top = useOpensOnResult(state !== "none");
  if (state === "none") return null;
  return (
    <section aria-label="llmlint result" className="session-llmlint" ref={top}>
      {state === "recorded" ? (
        <RunResult result={reading} />
      ) : state === "reading" ? (
        <p role="status">Reading llmlint’s result…</p>
      ) : (
        <p role="status">
          {state === "not-recorded"
            ? "Results not recorded"
            : "Results unavailable"}{" "}
          <Hint label="Why there are no results">{reading.reason}</Hint>
        </p>
      )}
    </section>
  );
}
