import { DiffView } from "@oneharness/ui";
import type { FileChangeRecord } from "@onepipeline-ui/dag-model";
import { useMemo } from "react";
import { shownChange, unrecordedReason } from "./file-change";

/** The change's files and their lines, or in words why there are none to show. */
export function ChangeDiff({
  patch,
  summary,
}: {
  readonly patch: string | null;
  readonly summary: FileChangeRecord;
}) {
  const change = useMemo(() => shownChange({ summary }), [summary]);
  return (
    <>
      {patch === null && unrecordedReason(summary) === undefined && (
        <p className="detail-note" role="note">
          This run kept none of this change's lines, only which files changed.
        </p>
      )}
      <DiffView change={change} patch={patch} />
    </>
  );
}
