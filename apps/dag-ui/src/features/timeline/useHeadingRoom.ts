import { type RefObject, useLayoutEffect, useRef } from "react";

/** The room above a marked item, read by the stylesheet into its scroll margin. */
const ROOM = "--conversation-heading-room";

function scrollerOf(element: HTMLElement): HTMLElement | null {
  for (let node = element.parentElement; node; node = node.parentElement) {
    const overflow = getComputedStyle(node).overflowY;
    if (overflow === "auto" || overflow === "scroll") return node;
  }
  return null;
}

/**
 * Leave the room between the marked item's turn heading — who answered, which for
 * a judge's turn is the kind of ruling it is — and the item itself above the item
 * when it is placed below the pinned chart, so the heading is read with it.
 *
 * `@oneharness/ui` places a focused item at its own `scroll-margin-top`, which the
 * stylesheet widens by `--conversation-heading-room` on `turns`; this measures that
 * room on every render and, when it changes, moves the reading by the change, so
 * the item placed already stands where the wider margin puts it. The room never
 * takes the item itself out of the visible area. `enabled` off clears it.
 */
export function useHeadingRoom(
  turns: RefObject<HTMLElement | null>,
  enabled: boolean,
): void {
  const applied = useRef(0);
  useLayoutEffect(() => {
    const container = turns.current;
    if (container === null) return;
    const marked = container.querySelector<HTMLElement>(
      '[data-turn-id] [aria-current="true"]',
    );
    const heading = marked
      ?.closest("[data-turn-id]")
      ?.querySelector<HTMLElement>('[data-message-author="assistant"]');
    const scroller = scrollerOf(container);
    let room = 0;
    if (
      enabled &&
      marked != null &&
      heading != null &&
      scroller !== null &&
      heading.compareDocumentPosition(marked) & Node.DOCUMENT_POSITION_FOLLOWING
    ) {
      const above =
        marked.getBoundingClientRect().top -
        heading.getBoundingClientRect().top;
      const margin =
        Number.parseFloat(getComputedStyle(marked).scrollMarginTop) -
        applied.current;
      const spare =
        scroller.clientHeight - margin - marked.getBoundingClientRect().height;
      room = Math.max(0, Math.min(above, spare));
    }
    if (Math.abs(room - applied.current) < 0.5) return;
    container.style.setProperty(ROOM, `${room}px`);
    if (scroller !== null && marked != null)
      scroller.scrollTo({
        behavior: "instant",
        top: scroller.scrollTop - (room - applied.current),
      });
    applied.current = room;
  });
}
