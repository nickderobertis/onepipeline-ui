import { Alert, AlertDescription, AlertTitle, Button } from "@oneharness/ui";
import type { FileChangeCall, TimelineEvent } from "@onepipeline-ui/dag-model";
import {
  type TelemetryClient,
  TelemetryClientError,
} from "@onepipeline-ui/telemetry-client";
import { TriangleAlert } from "lucide-react";
import { useState } from "react";
import { ChangeDiff } from "../../lib/ChangeDiff";
import { callWords, UNREAD_CHANGE } from "../../lib/file-change";
import { Timestamp } from "../../lib/Timestamp";
import { useRead } from "../../lib/useRead";

/**
 * One change to files, opened from its row or from its conversation: what ran while
 * it was seen, then its whole diff. The diff is asked for here and nowhere before,
 * because a list carries only each change's summary.
 */
export function FileChangeDetail({
  client,
  dispatch,
  event,
  runId,
}: {
  readonly client: TelemetryClient;
  /** The dispatch the change was made in, as its list names it. */
  readonly dispatch?: string;
  /** The change's record, or the address of one a conversation listed. */
  readonly event: TimelineEvent;
  readonly runId: string;
}) {
  const listed = event.file_change;
  const id = listed?.id;
  const [asked, setAsked] = useState(0);
  const change = useRead(
    id === undefined ? undefined : `${runId}/${id}`,
    () => client.getFileChange(runId, id ?? ""),
    asked,
  );
  const opened = change.value;
  const summary = opened?.summary ?? listed?.summary ?? undefined;
  const node = opened?.node ?? event.node_id;
  const at =
    opened?.at ??
    // An address alone names no moment; only a listed record carries its own.
    (event.record_id === undefined ? undefined : event.at);
  return (
    <section aria-label="File change" className="file-change-detail">
      <header>
        <h3>File change</h3>
        {(opened !== undefined || listed?.summary) && (
          <ChangedWhile during={opened?.during ?? listed?.during ?? []} />
        )}
        <p className="detail-when">
          {[dispatch, node].filter(Boolean).join(" · ")}
          {at !== undefined && at !== null && (
            <>
              {dispatch === undefined && !node ? "" : " · "}
              <Timestamp at={at} />
            </>
          )}
        </p>
      </header>
      {event.sealed !== undefined ? (
        <p className="detail-note" role="note">
          This change is sealed in {event.sealed.domain}. Open its step and
          enter that key to read it.
        </p>
      ) : id === undefined ? (
        <p className="detail-note" role="note">
          This run kept no record of what changed, only that something did.
        </p>
      ) : opened !== undefined ? (
        <ChangeDiff patch={opened.patch ?? null} summary={opened.summary} />
      ) : change.error !== undefined ? (
        <Unopened
          error={change.error}
          onRetry={() => setAsked((count) => count + 1)}
        />
      ) : (
        <p aria-live="polite" className="detail-note">
          Loading
          {summary === undefined ? "" : ` ${summary.files_total} changed`}{" "}
          files…
        </p>
      )}
    </section>
  );
}

/** What was running while the change was seen: every call alike, where several were. */
function ChangedWhile({
  during,
}: {
  readonly during: readonly FileChangeCall[];
}) {
  const [only] = during;
  if (only === undefined)
    return <p className="file-change-while">Changed while no tool call ran.</p>;
  if (during.length === 1)
    return (
      <p className="file-change-while">
        Changed while <code>{callWords(only)}</code> ran.
      </p>
    );
  return (
    <div className="file-change-while">
      <p>
        Changed while {during.length} calls ran. The record does not say which
        of them made it.
      </p>
      <ul aria-label="Calls running at the time">
        {during.map((call) => (
          <li key={call.tool_call_id}>
            <code>{callWords(call)}</code>
          </li>
        ))}
      </ul>
    </div>
  );
}

/** Why a change cannot be opened, in words, by the server's own code for it. */
function Unopened({
  error,
  onRetry,
}: {
  readonly error: Error;
  readonly onRetry: () => void;
}) {
  const code = error instanceof TelemetryClientError ? error.code : undefined;
  const said = {
    file_change_not_found: [
      "No such change",
      "This run recorded no change by this address.",
    ],
    file_change_unavailable: [
      "Change no longer kept",
      `The history file that held this change is gone. ${UNREAD_CHANGE}`,
    ],
    file_change_sealed: [
      "Change sealed",
      "This change is sealed. Open its step and enter its domain's key to read it.",
    ],
  }[code ?? ""];
  return (
    <Alert variant="destructive">
      <TriangleAlert />
      <AlertTitle>{said?.[0] ?? "Change could not be read"}</AlertTitle>
      <AlertDescription>
        <p>{said?.[1] ?? error.message}</p>
        {said === undefined && (
          <Button onClick={onRetry} size="sm" variant="outline">
            Try again
          </Button>
        )}
      </AlertDescription>
    </Alert>
  );
}
