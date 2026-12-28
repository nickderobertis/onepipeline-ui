/**
 * What an address asks to be shown, read without the rest of the app.
 *
 * This is the first-screen chunk's reading of the address: it imports nothing that
 * parses a payload, because everything on this path counts against a run's first
 * second. `src/test/first-screen-address.test.ts` holds what it reads to `useUrlSelection`'s
 * reading, which is the one the rest of the app takes, over a table of addresses.
 */
import type { SubscriptionView } from "@onepipeline-ui/dag-model";

export type FirstScreenKind = "graph" | "overall" | "node";

export interface FirstAddress {
  readonly runId: string;
  readonly nodeId?: string;
  /** The timeline item the address opens (`event`), read as `useUrlSelection` reads it. */
  readonly itemId?: string;
  readonly kind: FirstScreenKind;
  readonly view: SubscriptionView;
}

/**
 * Whether an address value can be the opaque identifier the read API takes: a
 * run, a node or a timeline item is a non-empty token with no control character
 * and none of `/?#`, which is exactly what the telemetry client refuses to put
 * in a path. The one reading of it: `useUrlSelection` takes it from here, so a
 * shared address that could never be served lands where an unnamed one does on
 * the first screen and in the app alike.
 */
export function isOpaqueId(value: string): boolean {
  const hasControlCharacter = [...value].some(
    (character) => character.charCodeAt(0) < 32,
  );
  return (
    value.length > 0 &&
    value.length <= 512 &&
    !hasControlCharacter &&
    !/[/?#]/u.test(value)
  );
}

function usable(value: string | null): string | undefined {
  return value !== null && isOpaqueId(value) ? value : undefined;
}

/**
 * Which page a run's view shows: its graph, Overall, or a node's timeline where
 * the graph names a node. The app and the first screen both read the address
 * through this.
 */
export function runPageKind(
  view: "graph" | "overall",
  nodeId: string | undefined,
): "graph" | "overall" | "node" {
  if (view === "overall") return view;
  return nodeId === undefined ? "graph" : "node";
}

/**
 * The view a run's page subscribes to, once it knows what it shows.
 *
 * Unfiltered: the page reads every record, and narrowing the event list to the
 * types a reader chose is the list's own work. The read API's `filter` stays for
 * other readers; nothing this app asks for carries it.
 */
export function subscriptionView(
  runId: string | undefined,
  kind: "graph" | "overall" | "node",
  nodeId: string | undefined,
): SubscriptionView {
  if (runId === undefined) return { type: "sidebar" };
  switch (kind) {
    case "overall":
      return { type: "timeline", run_id: runId, scope: "run" };
    case "node":
      return nodeId === undefined
        ? { type: "detail", run_id: runId }
        : { type: "timeline", run_id: runId, scope: "node", node: nodeId };
    case "graph":
      return { type: "detail", run_id: runId };
  }
}

/**
 * The first screen `search` asks for, or `undefined` where none is drawn: no run, the
 * Host, action-items, Budgets or Rules page, or a node's tab other than its timeline.
 */
export function firstAddress(
  search: string,
  pathname: string,
): FirstAddress | undefined {
  const params = new URLSearchParams(search);
  const runId = usable(params.get("run"));
  if (
    runId === undefined ||
    params.get("page") === "host" ||
    ["/human-items", "/budgets", "/rules"].includes(
      pathname.replace(/\/$/u, ""),
    )
  )
    return undefined;
  const nodeId = usable(params.get("node"));
  const named = params.get("view");
  const tab = params.get("tab");
  if (tab !== null && tab !== "timeline") return undefined;
  // An address naming no view, or one this app has no page for, opens the graph
  // where it names a node and Overall where it names none, as `useUrlSelection` does.
  const kind = runPageKind(
    named === "overall" || named === "graph"
      ? named
      : nodeId === undefined
        ? "overall"
        : "graph",
    nodeId,
  );
  const itemId = usable(params.get("event"));
  return {
    runId,
    ...(kind === "node" && nodeId !== undefined ? { nodeId } : {}),
    ...(itemId === undefined ? {} : { itemId }),
    kind,
    view: subscriptionView(runId, kind, nodeId),
  };
}
