import {
  type CSSProperties,
  type RefObject,
  useLayoutEffect,
  useRef,
  useState,
} from "react";

/**
 * Room below the turns a transcript's first frame draws, while the rest of its
 * page is still to be drawn after it.
 *
 * The opened item is placed below the pinned chart by scrolling, which needs
 * content below it; a short first turn drawn alone has too little, so the item
 * would stand lower until the rest arrived and then move. The room — the same
 * viewport-high block that stands below a single opened turn — is that content
 * meanwhile. In the frame the rest lands it is cut, before paint, to what still
 * holds the reading where it stands: nothing, unless the whole page is shorter
 * than the placement needs, so the item never moves and the page ends where it
 * would have.
 *
 * `landing` is whether the rest is still to come. Returns whether the room stands,
 * its ref, and its style.
 */
export function useLandingRoom(landing: boolean): {
  readonly shown: boolean;
  readonly ref: RefObject<HTMLDivElement | null>;
  readonly style?: CSSProperties;
} {
  const ref = useRef<HTMLDivElement | null>(null);
  // Absent while landing, and in the frame the rest lands until it is measured.
  const [kept, setKept] = useState<number>();
  useLayoutEffect(() => {
    if (landing) {
      setKept(undefined);
      return;
    }
    const room = ref.current;
    const scroller = room?.closest<HTMLElement>(
      '[data-slot="scroll-area-viewport"]',
    );
    if (room == null || scroller == null) {
      setKept(0);
      return;
    }
    const slack =
      scroller.scrollHeight - scroller.clientHeight - scroller.scrollTop;
    setKept(Math.max(0, room.getBoundingClientRect().height - slack));
  }, [landing]);
  if (landing || kept === undefined) return { shown: true, ref };
  return kept > 0
    ? { shown: true, ref, style: { height: `${kept}px` } }
    : { shown: false, ref };
}
