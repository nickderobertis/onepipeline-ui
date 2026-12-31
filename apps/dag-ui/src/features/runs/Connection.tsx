import { Unplug } from "lucide-react";
import { useState } from "react";
import { Timestamp } from "../../lib/Timestamp";
import { Toast } from "../../lib/toast/Toast";
import { useRoom } from "../../lib/toast/useRoom";
import type { ConnectionMessage, ReloadReason } from "./useConnection";

const RELOADED: Readonly<Record<ReloadReason, string>> = {
  "server-restarted":
    "The server had restarted, so the whole view was loaded again.",
  "unknown-cursor":
    "The server no longer had this page's place, so the whole view was loaded again.",
  "stale-cursor":
    "Too much had changed to catch up on, so the whole view was loaded again.",
  "view-opened": "The whole view was loaded again.",
};

/** The connection's last loss or return, said once and gone by itself. */
export function ConnectionToast({
  message,
  lastUpdated,
  onClose,
}: {
  readonly message: ConnectionMessage;
  /** When the page last took anything from the server. */
  readonly lastUpdated?: string;
  readonly onClose: () => void;
}) {
  const [room, setRoom] = useState(0);
  useRoom("--connection-room", room);
  const lost = message.kind === "lost";
  return (
    <div className="connection-toast">
      <Toast
        label="Connection"
        message={
          lost ? (
            <>
              <strong>Lost the server.</strong> This page{" "}
              {lastUpdated !== undefined && (
                <>
                  shows what it had at <Timestamp at={lastUpdated} /> and{" "}
                </>
              )}
              is trying again.
            </>
          ) : (
            <>
              {message.returned && <strong>Connected again. </strong>}
              {message.reloaded === undefined
                ? "The page caught up from where it was; nothing was loaded again."
                : RELOADED[message.reloaded]}
            </>
          )
        }
        onClose={onClose}
        onRoom={setRoom}
        signature={String(message.key)}
        tone={lost ? "failure" : "success"}
      />
    </div>
  );
}

/** The standing word that the server is away, for as long as it is. */
export function ConnectionStatus({
  lastUpdated,
}: {
  readonly lastUpdated?: string;
}) {
  return (
    <p className="connection-status" role="status">
      <Unplug aria-hidden="true" size={14} />
      <span>
        Offline
        {lastUpdated !== undefined && (
          <>
            {" "}
            · last update <Timestamp at={lastUpdated} />
          </>
        )}
      </span>
    </p>
  );
}
