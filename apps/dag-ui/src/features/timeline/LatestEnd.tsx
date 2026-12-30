import { ArrowDown } from "lucide-react";
import type { useLatest } from "./useLatest";

/** Where a list ends, which is what it is followed to. */
export function LatestEnd({
  endRef,
}: Pick<ReturnType<typeof useLatest>, "endRef">) {
  return (
    <div
      aria-label="Newest event"
      className="latest-end"
      ref={endRef}
      role="note"
      tabIndex={-1}
    />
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
