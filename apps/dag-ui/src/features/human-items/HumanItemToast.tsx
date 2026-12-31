import { useId } from "react";
import { Toast as ToastFrame } from "../../lib/toast/Toast";
import { ReopenAction } from "./ReopenAction";
import type { Toast } from "./useHumanItems";
import { useToastNote } from "./useToastNote";

const PAST = {
  complete: "Completed",
  dismiss: "Dismissed",
  reopen: "Reopened",
} as const;

const DOING = {
  complete: "Completing",
  dismiss: "Dismissing",
  reopen: "Reopening",
} as const;

const UNDONE = {
  complete: "Reopened",
  dismiss: "Restored",
  reopen: "Reopened",
} as const;

/** What the toast says, in one line, for where its write and follow-up stand. */
function sentence(toast: Toast): string {
  const { action, title, phase, error, followUp } = toast;
  if (phase === "failed")
    return `Not ${PAST[action].toLowerCase()}: ${title}. ${error ?? ""}`.trim();
  const undone = UNDONE[action];
  const noted = action === "dismiss" ? "Reason" : "Comment";
  if (followUp?.phase === "failed")
    return followUp.kind === "undo"
      ? `Not ${undone.toLowerCase()}: ${title}. ${followUp.error ?? ""}`.trim()
      : `${noted} not saved: ${title}. ${followUp.error ?? ""}`.trim();
  if (followUp?.phase === "done")
    return followUp.kind === "undo"
      ? `${undone}: ${title}`
      : `${noted} saved: ${title}`;
  return phase === "sending"
    ? `${DOING[action]}: ${title}…`
    : `${PAST[action]}: ${title}`;
}

/**
 * The last write's toast: muted green once it went through, muted red when it or
 * what followed it failed. It never leaves while its write or a follow-up is still
 * sending, so a late receipt finds its undo and a late refusal its reason, nor
 * after a follow-up failed, until it is sent again or closed.
 */
export function HumanItemToast({
  toast,
  onUndo,
  onNote,
  onClose,
  onRoom,
}: {
  readonly toast: Toast;
  readonly onUndo: () => void;
  readonly onNote: (text: string) => void;
  readonly onClose: () => void;
  /** The toast's height in CSS pixels, or 0 once it is gone. */
  readonly onRoom: (height: number) => void;
}) {
  const { writing, setWriting, text, setText } = useToastNote(toast);
  const noteId = useId();
  const { key, action, phase, followUp } = toast;
  const failed = phase === "failed" || followUp?.phase === "failed";

  // A reopen is the undo itself: nothing follows it.
  const resolving = phase !== "failed" && action !== "reopen";
  const undone = followUp?.kind === "undo" && followUp.phase === "done";
  const noteLabel = action === "dismiss" ? "Add reason" : "Add comment";
  const noteName = action === "dismiss" ? "Reason" : "Comment";
  const noting = followUp?.kind === "note" && followUp.phase === "sending";
  const undoing = followUp?.kind === "undo" && followUp.phase === "sending";
  return (
    <ToastFrame
      held={writing}
      label="Action result"
      message={sentence(toast)}
      onClose={onClose}
      onRoom={onRoom}
      persistent={
        phase === "sending" ||
        followUp?.phase === "failed" ||
        followUp?.phase === "sending"
      }
      phase={followUp?.phase ?? phase}
      // The receipt or refusal landing, and a follow-up settling, are each a new state.
      signature={`${key}:${phase}:${followUp?.kind ?? ""}:${followUp?.phase ?? ""}`}
      tone={failed ? "failure" : "success"}
    >
      {followUp?.kind === "note" && followUp.saved !== undefined && (
        <blockquote
          aria-label={`Saved ${noteName.toLowerCase()}`}
          className="toast-saved"
        >
          {followUp.saved}
        </blockquote>
      )}
      {resolving && !undone && (
        <div className="toast-actions">
          <ReopenAction
            className="toast-action"
            disabled={undoing}
            label={action === "dismiss" ? "Restore" : "Reopen"}
            onPress={onUndo}
            reopen={toast.reopen}
            sending={undoing}
          />
          {!writing && (
            <button
              className="toast-action"
              onClick={() => setWriting(true)}
              type="button"
            >
              {noteLabel}
            </button>
          )}
        </div>
      )}
      {resolving && !undone && writing && (
        <form
          className="toast-note"
          onSubmit={(event) => {
            event.preventDefault();
            if (text.trim() !== "") onNote(text);
          }}
        >
          <label className="sr-only" htmlFor={noteId}>
            {noteName}
          </label>
          <input
            // biome-ignore lint/a11y/noAutofocus: the reader just asked to write here; the field is where their next keystroke belongs.
            autoFocus
            id={noteId}
            onChange={(event) => setText(event.target.value)}
            placeholder={`${noteName}, then Enter`}
            readOnly={noting}
            value={text}
          />
          <button
            aria-busy={noting}
            className="toast-action"
            disabled={noting}
            type="submit"
          >
            {noting
              ? "Sending…"
              : followUp?.kind === "note" && followUp.phase === "failed"
                ? "Send again"
                : "Send"}
          </button>
        </form>
      )}
    </ToastFrame>
  );
}
