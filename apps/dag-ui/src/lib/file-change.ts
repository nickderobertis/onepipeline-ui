import type { FileChange, FileChangeSummary } from "@oneharness/ui";
import type {
  ConversationFileChange,
  FileChangeCall,
  FileChangeRecord,
  TimelineEvent,
} from "@onepipeline-ui/dag-model";

/**
 * What a change to files is called wherever it is read: on its row, in its
 * conversation and above its diff. The record's own words are open, so a word with
 * no sentence here is shown as it was recorded.
 */

/** Why a file's content is not shown, by the record's word. */
const OMITTED: Readonly<Record<string, string>> = {
  binary: "A binary file, so there are no lines to show.",
  too_large: "Too large to keep, so its lines are not shown.",
  session_limit:
    "This session had already kept as much as it may, so its lines are not shown.",
};

/** Why a turn's changes were not recorded, by the record's word. */
const UNAVAILABLE: Readonly<Record<string, string>> = {
  not_a_repository:
    "File changes were not recorded: this turn ran outside a git repository.",
  too_slow:
    "File changes were not recorded: looking for them was taking too long.",
  failed: "File changes were not recorded: looking for them failed.",
};

/** A change whose summary no history still holds. */
export const UNREAD_CHANGE = "What changed can no longer be read.";

const worded = (
  words: Readonly<Record<string, string>>,
  word: string,
  otherwise: string,
): string =>
  Object.hasOwn(words, word) ? (words[word] ?? otherwise) : otherwise;

/** Why nothing was recorded, in a sentence; `undefined` where something was. */
export function unrecordedReason(
  summary: FileChangeRecord,
): string | undefined {
  const word = summary.unavailable;
  if (word === undefined || word === null) return undefined;
  return worded(UNAVAILABLE, word, `File changes were not recorded: ${word}.`);
}

function shownFile(file: FileChangeRecord["files"][number]): FileChange {
  return {
    path: file.path,
    status: file.status,
    ...(typeof file.old_path === "string" ? { oldPath: file.old_path } : {}),
    ...(typeof file.added === "number" ? { added: file.added } : {}),
    ...(typeof file.removed === "number" ? { removed: file.removed } : {}),
    ...(typeof file.omitted === "string"
      ? {
          omitted: worded(
            OMITTED,
            file.omitted,
            `Its lines are not shown: ${file.omitted}.`,
          ),
        }
      : {}),
  };
}

/** One change as the design system draws it. */
export function shownChange(change: {
  readonly id?: string;
  readonly at?: string | null;
  readonly summary: FileChangeRecord | null;
}): FileChangeSummary {
  const { summary } = change;
  const reason = summary === null ? UNREAD_CHANGE : unrecordedReason(summary);
  return {
    id: change.id ?? "",
    added: summary?.added ?? 0,
    removed: summary?.removed ?? 0,
    files: (summary?.files ?? []).map(shownFile),
    filesTotal: summary?.files_total ?? 0,
    ...(typeof change.at === "string" ? { at: change.at } : {}),
    ...(reason === undefined ? {} : { unavailable: reason }),
  };
}

/** What one call ran, in the server's line for it. */
export function callWords(call: FileChangeCall): string {
  return (
    [call.description, call.name].find(
      (words) => typeof words === "string" && words !== "",
    ) ?? "a call this run no longer describes"
  );
}

/**
 * What ran while a change was seen. One call is named; of several only their
 * number is, because the record never says which of them made it.
 */
export function whileRan(during: readonly FileChangeCall[]): string {
  const [only] = during;
  if (only === undefined) return "changed while no tool call ran";
  return during.length === 1
    ? `changed while ${callWords(only)} ran`
    : `changed while ${during.length} calls ran`;
}

const baseName = (path: string): string =>
  path.split("/").findLast((part) => part !== "") ?? path;

const lines = (count: number): string =>
  `${count} ${count === 1 ? "line" : "lines"}`;

/** How many file names a row's accessible name lists. */
const NAMED_FILES = 3;

/** A change in one line of words: a row's accessible name and its tooltip. */
export function changeWords(change: {
  readonly during: readonly FileChangeCall[];
  readonly summary: FileChangeRecord | null;
}): string {
  const { during, summary } = change;
  if (summary === null) return `File change: ${UNREAD_CHANGE}`;
  const reason = unrecordedReason(summary);
  if (reason !== undefined) return reason;
  const named = summary.files.slice(0, NAMED_FILES);
  const rest = summary.files_total - named.length;
  const files = named.map(({ path }) => baseName(path)).join(", ");
  return `${lines(summary.added)} added and ${lines(summary.removed)} removed in ${
    named.length === 0
      ? `${summary.files_total} files`
      : rest > 0
        ? `${files} and ${rest} more`
        : files
  }, ${whileRan(during)}`;
}

/** Whether a record is a change to files, sealed or not. */
export function isFileChange(event: TimelineEvent): boolean {
  return (
    event.kind === "turn-activity" &&
    (event.file_change !== undefined ||
      event.fields?.kind === "files_changed" ||
      event.sealed?.kind === "files_changed")
  );
}

/** A turn's changes as its conversation's plot and cards draw them. */
export function turnChanges(
  changes: readonly ConversationFileChange[] | undefined,
): FileChangeSummary[] {
  return (changes ?? []).map((change) => ({
    ...shownChange(change),
    // Two changes with no id to open are still two entries of a list.
    id: change.id ?? `${change.index ?? "change"}`,
    ...(change.during.length === 0
      ? {}
      : {
          during:
            change.during.length === 1 && change.during[0] !== undefined
              ? callWords(change.during[0])
              : `${change.during.length} calls`,
        }),
  }));
}

/**
 * A served turn as the design system's card takes one: its changes are drawn under
 * the card, by `TurnFileChanges`, so the card is handed none.
 */
export function cardTurn<T extends object>(
  turn: T,
): T & { readonly fileChanges: undefined } {
  return { ...turn, fileChanges: undefined };
}
