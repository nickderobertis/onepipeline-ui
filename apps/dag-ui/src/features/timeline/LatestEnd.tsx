import { ArrowDown } from "lucide-react";
import type { useLatest } from "./useLatest";

/**
 * Where a list ends, which is what it is followed to. A live one names it, since
 * jumping there puts the reader's place on it.
 */
export function LatestEnd({
  endRef,
  live,
}: Pick<ReturnType<typeof useLatest>, "endRef"> & { readonly live: boolean }) {
  return live ? (
    <div
      aria-label="Newest event"
      className="latest-end"
      ref={endRef}
      role="note"
      tabIndex={-1}
    />
  ) : (
    <div className="latest-end" ref={endRef} />
  );
}

/** Back to the newest event, offered while a live list is read further up. */
export function JumpToLatest({
  away,
  jump,
}: Pick<ReturnType<typeof useLatest>, "away" | "jump">) {
  return away ? (
    <button className="jump-to-latest" onClick={jump} type="button">
      <ArrowDown aria-hidden="true" size={14} />
      Jump to latest
    </button>
  ) : null;
}
