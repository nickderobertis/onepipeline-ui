import {
  type RefCallback,
  useCallback,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { BOTTOM_SLACK } from "./useStickyBottom";

/** Room left under the newest event when the view lands on it, in CSS pixels. */
const LANDING_ROOM = 12;

/** What a reader does to a list that says where they want to be is theirs. */
const READER_ACTS = [
  "wheel",
  "touchstart",
  "pointerdown",
  "keydown",
  "focusin",
] as const;

function scrollerOf(marker: HTMLElement | null): HTMLElement | null {
  for (let at = marker?.parentElement ?? null; at; at = at.parentElement)
    if (
      /auto|scroll/u.test(getComputedStyle(at).overflowY) ||
      // The design system's scroll area, which hides its overflow until its bar mounts.
      at.hasAttribute("data-radix-scroll-area-viewport")
    )
      return at;
  return null;
}

/**
 * Keep a list that is still being written at its newest event, for a reader who is
 * there.
 *
 * Opened live, the list lands on its newest event and stays on it while what is
 * around it is still being drawn, until the reader does something of their own. From
 * then on a new event moves the view only when they were at the newest; reading
 * further up, nothing moves, and `away` says to offer `jump`.
 *
 * `held` is the row a reader has open, by its address or their own press. That is where
 * the view stays, however near the newest it is, until they scroll or jump.
 */
export function useLatest({
  list,
  live,
  ready,
  held,
}: {
  /** The rows drawn: a new value for each change of what the run recorded. */
  readonly list: unknown;
  readonly live: boolean;
  /** Whether the first rows are drawn. */
  readonly ready: boolean;
  readonly held: string | undefined;
}): {
  /** Goes on an empty element right after the last row. */
  readonly endRef: RefCallback<HTMLElement>;
  /** The reader is above the newest event of a live list. */
  readonly away: boolean;
  readonly jump: () => void;
} {
  const marker = useRef<HTMLElement | null>(null);
  const scroller = useRef<HTMLElement | null>(null);
  const following = useRef(false);
  // `undefined` until the view is known to be live, which can be after its rows are
  // drawn; then whether it is still landing.
  const landing = useRef<boolean | undefined>(undefined);
  /** The row last seen open, and whether the view is still where that put it. */
  const opened = useRef<string | undefined>(undefined);
  const atOpened = useRef(false);
  /** Where the last landing put the scroller. */
  const landedAt = useRef(0);
  const drawn = useRef(list);
  const isLive = useRef(live);
  isLive.current = live;
  const [away, setAway] = useState(false);

  /** How far below the bottom edge the newest event ends, in CSS pixels. */
  const below = useCallback(() => {
    const box = scroller.current;
    if (box === null || marker.current === null) return 0;
    return (
      marker.current.getBoundingClientRect().bottom -
      box.getBoundingClientRect().bottom
    );
  }, []);
  const land = useCallback(() => {
    const box = scroller.current;
    if (box !== null) {
      // A whole pixel, so where it lands is the list's to say and never how many
      // steps it took to get there.
      const target = Math.round(box.scrollTop + below() + LANDING_ROOM);
      // What is drawn above the list can also shrink while it lands, which leaves the
      // view past its newest event: only a landing goes back for that.
      if (landing.current || target > box.scrollTop) box.scrollTop = target;
    }
    landedAt.current = box?.scrollTop ?? 0;
    following.current = true;
    setAway(false);
  }, [below]);
  const measure = useCallback(() => {
    const atNewest = below() <= BOTTOM_SLACK;
    following.current = atNewest && !atOpened.current;
    setAway(!atNewest);
  }, [below]);
  const settle = useCallback(() => {
    if (landing.current === undefined || !isLive.current) return;
    if (landing.current) land();
    else measure();
  }, [land, measure]);

  const endRef = useCallback<RefCallback<HTMLElement>>(
    (element) => {
      marker.current = element;
      const box = scrollerOf(element);
      scroller.current = box;
      if (element === null || box === null) return;
      const acted = ({ type }: Event) => {
        landing.current = false;
        // Focus also moves as a row's panel opens, which is no wish to leave the row.
        if (type !== "focusin") atOpened.current = false;
      };
      const onScroll = () => {
        if (!isLive.current) return;
        // Landing, the page moves the view itself: the app taking over from the
        // first screen puts every scroller back at its top. Any other move back from
        // the newest is a reader's that no event here told of: a find in the page, or
        // a screen reader's.
        if (
          landing.current &&
          box.scrollTop > 0 &&
          box.scrollTop < landedAt.current &&
          below() > BOTTOM_SLACK
        )
          landing.current = false;
        if (landing.current) land();
        else measure();
      };
      box.addEventListener("scroll", onScroll, { passive: true });
      // Its scroll bar can be drawn beside it, in what holds them both.
      const held = box.parentElement ?? box;
      for (const act of READER_ACTS)
        held.addEventListener(act, acted, { passive: true });
      // What stands above the list, and the scroller itself, are drawn and resized
      // in their own time.
      const content = new ResizeObserver(settle);
      if (element.parentElement !== null)
        for (let at = element.parentElement; at !== box; ) {
          content.observe(at);
          if (at.parentElement === null) break;
          at = at.parentElement;
        }
      const frame = new ResizeObserver(() => {
        if (isLive.current && following.current) land();
        else settle();
      });
      frame.observe(box);
      return () => {
        box.removeEventListener("scroll", onScroll);
        for (const act of READER_ACTS) held.removeEventListener(act, acted);
        content.disconnect();
        frame.disconnect();
        marker.current = null;
        scroller.current = null;
      };
    },
    [below, land, measure, settle],
  );

  useLayoutEffect(() => {
    const added = drawn.current !== list;
    drawn.current = list;
    if (opened.current !== held) {
      opened.current = held;
      atOpened.current = held !== undefined;
      if (atOpened.current) {
        landing.current &&= false;
        following.current = false;
      }
    }
    if (!ready) return;
    if (!live) return;
    landing.current ??= held === undefined;
    if (added && following.current) land();
    else settle();
  });

  const jump = useCallback(() => {
    atOpened.current = false;
    land();
    // The control goes as it is pressed, so the reader's place in the page is put
    // at the end of the list rather than lost with it.
    marker.current?.focus({ preventScroll: true });
  }, [land]);
  return { endRef, away: away && live, jump };
}
