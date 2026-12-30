import { useMemo, useState } from "react";
import {
  type DispatchList,
  newestTail,
  openByDefault,
  type Tail,
} from "./dispatch-list";

/** The groups shown open before the reader touches any, and from which row on. */
export interface ShownGroups {
  readonly open: ReadonlySet<string>;
  /** The first row shown of a group read from its newest rows back. */
  readonly from: ReadonlyMap<string, string>;
}

const NONE: ShownGroups = { open: new Set(), from: new Map() };

/**
 * What a list shows open. A live one opens the group being written at its newest
 * rows, and what it opened stays as it was: a turn that ends, or a row that is
 * added, folds and hides nothing a reader further up is looking at.
 */
export function useLiveGroups(
  list: DispatchList,
  live: boolean,
  /** Whether every row has been read: until then which are newest may still move. */
  held: boolean,
): ShownGroups {
  const [kept, setKept] = useState(NONE);
  const shown = useMemo(
    () =>
      merged(
        kept,
        openByDefault(list, live),
        live ? newestTail(list) : undefined,
      ),
    [kept, list, live],
  );
  // Kept while drawing, as state read off what is drawn is, so no frame shows a
  // group folded that the one before it showed open.
  if (held && live && shown !== kept) setKept(shown);
  return shown;
}

/** `kept` with what is open now and the newest group's first shown row. */
function merged(
  kept: ShownGroups,
  open: ReadonlySet<string>,
  tail: Tail | undefined,
): ShownGroups {
  const opened = [...open].filter((id) => !kept.open.has(id));
  const added = tail !== undefined && !kept.from.has(tail.group);
  if (opened.length === 0 && !added) return kept;
  return {
    open: new Set([...kept.open, ...opened]),
    from: added ? new Map(kept.from).set(tail.group, tail.row) : kept.from,
  };
}
