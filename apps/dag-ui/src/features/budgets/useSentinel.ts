import { type RefObject, useEffect, useRef } from "react";

/** How far below the screen the end of a list is when its next page is read. */
const AHEAD = "400px";

/**
 * Calls `reached` when the element it returns is scrolled near, once per `turn`:
 * a page that leaves the end still in sight is followed by the next. A `turn` is
 * the answer the list was drawn from and not its length, because a list read again
 * drops the page that was on its way and can come back exactly as long.
 */
export function useSentinel(
  reached: (() => void) | undefined,
  turn: unknown,
): RefObject<HTMLDivElement | null> {
  const end = useRef<HTMLDivElement>(null);
  // biome-ignore lint/correctness/useExhaustiveDependencies: a new observer reports afresh whether the end is in sight, which is what a new `turn` asks.
  useEffect(() => {
    const element = end.current;
    if (element === null || reached === undefined) return;
    const observer = new IntersectionObserver(
      (entries) => {
        if (!entries.some(({ isIntersecting }) => isIntersecting)) return;
        observer.disconnect();
        reached();
      },
      { rootMargin: AHEAD },
    );
    observer.observe(element);
    return () => observer.disconnect();
  }, [reached, turn]);
  return end;
}
