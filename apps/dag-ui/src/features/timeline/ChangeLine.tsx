import { FileChangeLine } from "@oneharness/ui";
import type { TimelineEvent } from "@onepipeline-ui/dag-model";
import { useMemo } from "react";
import { shownChange } from "../../lib/file-change";

/**
 * A change's own part of its row: lines added and removed, then as many file names
 * as fit. The row around it opens it and gives it its glyph and background, so the
 * design system's line is drawn here with neither (`.change-line`).
 */
export function ChangeLine({
  change,
}: {
  readonly change: NonNullable<TimelineEvent["file_change"]>;
}) {
  const shown = useMemo(() => shownChange(change), [change]);
  return (
    <span className="change-line">
      <FileChangeLine change={shown} />
    </span>
  );
}
