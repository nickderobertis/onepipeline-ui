import { Hint } from "@onebudgetspec/ui/lists";
import { useLayoutEffect, useRef } from "react";
import { RunResult } from "./places";
import type { LlmlintReading } from "./useSessionLlmlint";

/** What a reader moves the panel with, after which it is left where they put it. */
const MOVES = ["wheel", "touchmove", "pointerdown", "keydown"] as const;

/** What scrolls `element`: the nearest box around it with more in it than it shows. */
function scrollerOf(element: Element): Element | undefined {
  for (let box = element.parentElement; box; box = box.parentElement)
    if (box.scrollHeight > box.clientHeight && box.scrollTop > 0) return box;
  return undefined;
}

/**
 * Keeps a panel where it belongs while a result arrives above a transcript that is
 * already there: at its top, or, once the reader has moved, on what they are reading,
 * which the browser does not hold by itself in this panel.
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
    const result = top.current;
    if (!shown || result === null) return;
    if (!moved.current) result.scrollIntoView({ block: "start" });
    let height = 0;
    const grown = new ResizeObserver(() => {
      const before = height;
      height = result.offsetHeight;
      const scroller = scrollerOf(result);
      // A part the reader opened themselves grows below where they pressed.
      if (!moved.current || scroller === undefined) return;
      const { bottom } = result.getBoundingClientRect();
      if (bottom <= scroller.getBoundingClientRect().top + height - before)
        scroller.scrollTop += height - before;
    });
    grown.observe(result);
    return () => grown.disconnect();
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
        <RunResult key={reading.run.id} result={reading} />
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
