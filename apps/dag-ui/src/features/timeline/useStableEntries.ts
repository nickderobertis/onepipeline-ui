import type { TimelineScrollEntry } from "@oneharness/ui";
import { useRef } from "react";

/**
 * `entries`, or the array this returned before when it lists the same entries.
 *
 * `useTimelineScrollSync` re-creates its cursor reader whenever it is handed a new
 * array, which re-attaches its container's ref and measures the rows above the
 * reading line again — a forced layout over the whole page. The lists it is given
 * are derived afresh on renders that move nothing (a row selected, a drawer opened,
 * a live poll), so the same entries keep the same array.
 */
export function useStableEntries(
  entries: readonly TimelineScrollEntry[],
): readonly TimelineScrollEntry[] {
  const held = useRef(entries);
  const was = held.current;
  if (
    was !== entries &&
    !(
      was.length === entries.length &&
      was.every(
        (entry, index) =>
          entry.id === entries[index]?.id &&
          Object.is(entry.time, entries[index]?.time),
      )
    )
  )
    held.current = entries;
  return held.current;
}
