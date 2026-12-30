import type { LiveCause } from "@onepipeline-ui/telemetry-client";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";

/** Why the whole view was sent again: the server's own reason, or a new reading. */
export type ReloadReason =
  | Extract<LiveCause, { kind: "reset" }>["reason"]
  | "view-opened";

/** The last thing that happened to the page's connection, as its toast says it. */
export type ConnectionMessage = { readonly key: number } & (
  | { readonly kind: "lost" }
  | {
      readonly kind: "back";
      /** Absent where the stream picked up from the last change it had delivered. */
      readonly reloaded?: ReloadReason;
      /** Whether the server had been lost: a view can be sent again without that. */
      readonly returned: boolean;
    }
);

/**
 * How long a stream that reopened is given to say it must send the whole view
 * again, which it says first, before the page says nothing was.
 */
const RESET_WAIT_MS = 1_000;

/**
 * Whether the page has its server, and the one message about it: a loss and its
 * return are one toast each, the later in place of the earlier.
 */
export function useConnection() {
  const [lost, setLost] = useState(false);
  const [message, setMessage] = useState<ConnectionMessage>();
  const away = useRef(false);
  const settling = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const keys = useRef(0);

  const settle = useCallback(() => {
    clearTimeout(settling.current);
    const was = settling.current !== undefined;
    settling.current = undefined;
    return was;
  }, []);
  useEffect(() => () => clearTimeout(settling.current), []);

  const disconnected = useCallback(() => {
    if (away.current) return;
    settle();
    away.current = true;
    setLost(true);
    setMessage({ key: ++keys.current, kind: "lost" });
  }, [settle]);

  const connected = useCallback(() => {
    if (!away.current) return;
    away.current = false;
    setLost(false);
    settling.current = setTimeout(() => {
      settling.current = undefined;
      setMessage({ key: ++keys.current, kind: "back", returned: true });
    }, RESET_WAIT_MS);
  }, []);

  /** The whole view arrived again. */
  const reloaded = useCallback(
    (reason: ReloadReason) => {
      const returned = settle() || away.current;
      away.current = false;
      setLost(false);
      setMessage({
        key: ++keys.current,
        kind: "back",
        reloaded: reason,
        returned,
      });
    },
    [settle],
  );

  /** The reader stopped the updates: a server not being asked for is not lost. */
  const released = useCallback(() => {
    settle();
    away.current = false;
    setLost(false);
    setMessage((held) => (held?.kind === "lost" ? undefined : held));
  }, [settle]);

  /** Whether the page is without its server, or only just has it back. */
  const returning = useCallback(
    () => away.current || settling.current !== undefined,
    [],
  );
  const dismiss = useCallback(() => setMessage(undefined), []);

  return useMemo(
    () => ({
      lost,
      message,
      away,
      disconnected,
      connected,
      reloaded,
      released,
      returning,
      dismiss,
    }),
    [
      lost,
      message,
      disconnected,
      connected,
      reloaded,
      released,
      returning,
      dismiss,
    ],
  );
}
