import { FileChangeLine } from "@oneharness/ui";
import type { ConversationFileChange } from "@onepipeline-ui/dag-model";
import { useMemo } from "react";
import { shownChange, whileRan } from "./file-change";
import { Timestamp } from "./Timestamp";

/**
 * What one turn changed on disk, under the turn rather than beside any of its
 * calls: the record says what was running, never which call made a change. Each line
 * opens its diff, where there is somewhere to open it.
 */
export function TurnFileChanges({
  changes,
  onOpen,
}: {
  readonly changes: readonly ConversationFileChange[] | undefined;
  readonly onOpen?: (id: string) => void;
}) {
  if (changes === undefined || changes.length === 0) return null;
  return (
    <ul aria-label="File changes in this turn" className="turn-file-changes">
      {changes.map((change) => (
        <TurnFileChange
          change={change}
          key={change.id ?? `${change.index}-${change.at}`}
          {...(onOpen === undefined ? {} : { onOpen })}
        />
      ))}
    </ul>
  );
}

function TurnFileChange({
  change,
  onOpen,
}: {
  readonly change: ConversationFileChange;
  readonly onOpen?: (id: string) => void;
}) {
  const shown = useMemo(() => shownChange(change), [change]);
  const { id } = change;
  const recorded = shown.unavailable === undefined;
  return (
    <li>
      <FileChangeLine
        change={shown}
        {...(id === undefined || onOpen === undefined || !recorded
          ? {}
          : { onOpen: () => onOpen(id) })}
      />
      {(recorded || change.at !== null) && (
        <p>
          {change.at !== null && <Timestamp at={change.at} />}
          {recorded &&
            `${change.at === null ? "" : " · "}${whileRan(change.during)}`}
        </p>
      )}
    </li>
  );
}
