import type { Unsealed } from "@onepipeline-ui/dag-model";
import {
  type TelemetryClient,
  TelemetryClientError,
} from "@onepipeline-ui/telemetry-client";
import { useCallback, useEffect, useRef, useState } from "react";

/**
 * The two requests a sealed node's drawer makes, both to the server's unseal route
 * and nowhere else: one for a key the person typed, and one for the key this
 * browser holds. Neither keeps what it read anywhere but the drawer's own state.
 */

/** Why a key did not unseal, in the drawer's words; never the key itself. */
export function refusalOf(domain: string, error: unknown): string {
  if (error instanceof TelemetryClientError && error.code === "refused")
    return `The server refused that key for ${domain}. Enter the ${domain} key again.`;
  if (error instanceof TelemetryClientError && error.code === "invalid_request")
    return `That is not a domain key: ${domain}'s key is 64 hexadecimal digits.`;
  return `The conversation could not be read: ${
    error instanceof Error ? error.message : String(error)
  }`;
}

/** Whether the server ruled on the key itself, rather than failing to answer. */
const ruledOnKey = (error: unknown): boolean =>
  error instanceof TelemetryClientError &&
  (error.code === "refused" || error.code === "invalid_request");

/**
 * Try a typed key against the unseal route. It is `onUnlocked` with that key once
 * the server opens the node with it, and `onRefused` with why it did not.
 */
export function useUnlock({
  client,
  domain,
  nodeId,
  onRefused,
  onUnlocked,
  runId,
}: {
  readonly client: TelemetryClient;
  readonly domain: string;
  readonly nodeId: string;
  readonly onRefused: (why: string) => void;
  readonly onUnlocked: (key: string) => void;
  readonly runId: string;
}): { readonly pending: boolean; readonly submit: (key: string) => void } {
  const [pending, setPending] = useState(false);
  // The latest handlers, so a new one each render leaves `submit` the same.
  const handlers = useRef({ onRefused, onUnlocked });
  handlers.current = { onRefused, onUnlocked };
  const submit = useCallback(
    (key: string) => {
      setPending(true);
      client.unseal(runId, nodeId, key).then(
        () => {
          setPending(false);
          handlers.current.onUnlocked(key);
        },
        (error: unknown) => {
          setPending(false);
          handlers.current.onRefused(refusalOf(domain, error));
        },
      );
    },
    [client, runId, nodeId, domain],
  );
  return { pending, submit };
}

/** The held key's reading of the node: under way, read, or failed to answer. */
export type Reading =
  | { readonly state: "reading" }
  | { readonly state: "read"; readonly conversation: Unsealed }
  | { readonly state: "failed"; readonly why: string };

/**
 * The node's whole conversation, unsealed with `heldKey`. A key the server rules
 * against is `onRefused` — its holder forgets it — while a read the server did
 * not answer is reported and the key kept, since nothing said it was wrong.
 */
export function useUnsealedConversation({
  client,
  domain,
  heldKey,
  nodeId,
  onRefused,
  runId,
}: {
  readonly client: TelemetryClient;
  readonly domain: string;
  readonly heldKey: string;
  readonly nodeId: string;
  readonly onRefused: (why: string) => void;
  readonly runId: string;
}): Reading {
  const [reading, setReading] = useState<Reading>({ state: "reading" });
  // The latest handler, so a new one each render does not read the node again.
  const refused = useRef(onRefused);
  refused.current = onRefused;
  useEffect(() => {
    let current = true;
    setReading({ state: "reading" });
    client.unseal(runId, nodeId, heldKey).then(
      (conversation) => {
        if (current) setReading({ state: "read", conversation });
      },
      (error: unknown) => {
        if (!current) return;
        if (ruledOnKey(error)) refused.current(refusalOf(domain, error));
        else setReading({ state: "failed", why: refusalOf(domain, error) });
      },
    );
    return () => {
      current = false;
    };
  }, [client, runId, nodeId, heldKey, domain]);
  return reading;
}
