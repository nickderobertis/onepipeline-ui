import {
  type FocusEvent,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";

/** How long a toast stays when nothing is holding it, in milliseconds. */
export const TOAST_MS = 15_000;

/** What one toast's stay is decided by. */
export interface ToastStay {
  /** Names the state the toast shows: a new one is shown for the whole duration. */
  readonly signature: string;
  /** Not leaving by itself in this state: its write is out, or its follow-up failed. */
  readonly persistent?: boolean;
  /** Held by what the reader is doing in it, beside being hovered or focused. */
  readonly held?: boolean;
  readonly onClose: () => void;
  /** The toast's height in CSS pixels, or 0 once it is gone. */
  readonly onRoom: (height: number) => void;
}

/**
 * When a toast leaves, and the height it reports so the page can keep that much
 * room beside it.
 *
 * It leaves {@link TOAST_MS} after each state it shows unless it is hovered, focused
 * or held — then once that ends.
 */
export function useToastLifecycle({
  signature,
  persistent = false,
  held = false,
  onClose,
  onRoom,
}: ToastStay) {
  const [hovered, setHovered] = useState(false);
  const [focused, setFocused] = useState(false);
  const [expired, setExpired] = useState(false);
  const ref = useRef<HTMLElement>(null);

  // Armed as the new state commits, in the same task that puts it on screen: a
  // passive effect runs in a later one, so a clock that moved between the two —
  // a busy page, a test's — would start the duration only after part of it had
  // already passed, and the toast would outstay it.
  // biome-ignore lint/correctness/useExhaustiveDependencies: `signature` is the trigger — each new state of the toast is shown for the whole duration again.
  useLayoutEffect(() => {
    setExpired(false);
    if (persistent) return;
    const timer = setTimeout(() => setExpired(true), TOAST_MS);
    return () => clearTimeout(timer);
  }, [signature, persistent]);

  useEffect(() => {
    if (!expired || hovered || held) return;
    // Focus is asked of the document as well as remembered: a control removed
    // while focused — the note's field, once it is sent — fires no blur, and
    // would otherwise hold the toast for good.
    const holding = ref.current?.contains(document.activeElement) ?? false;
    if (focused && holding) return;
    onClose();
  }, [expired, hovered, focused, held, onClose]);

  // Where the pointer went is asked of the document as well as its leaving
  // heard: a control replaced while under it — Add reason, by its field — leaves
  // the browser pointing at a node the page no longer holds until its next frame,
  // and a pointer moving off before then leaves that node, which no handler here
  // hears. Where it arrives is a node the document does hold.
  useEffect(() => {
    if (!hovered) return;
    const arrived = (event: PointerEvent) => {
      const element = ref.current;
      if (
        element !== null &&
        event.target instanceof Node &&
        !element.contains(event.target)
      )
        setHovered(false);
    };
    document.addEventListener("pointerover", arrived, true);
    return () => document.removeEventListener("pointerover", arrived, true);
  }, [hovered]);

  useEffect(() => {
    const element = ref.current;
    if (element === null) return;
    const report = () => onRoom(element.getBoundingClientRect().height);
    report();
    const observer = new ResizeObserver(report);
    observer.observe(element);
    return () => {
      observer.disconnect();
      onRoom(0);
    };
  }, [onRoom]);

  /** What the toast's own element listens to, to know it is being held. */
  return {
    ref,
    onFocus: () => setFocused(true),
    onBlur: (event: FocusEvent<HTMLElement>) => {
      const next = event.relatedTarget;
      if (!(next instanceof Node && event.currentTarget.contains(next)))
        setFocused(false);
    },
    onPointerEnter: () => setHovered(true),
    onPointerLeave: () => setHovered(false),
  };
}
