import { AGENT_LABELS } from "@onepipeline-ui/dag-model";

/** The node, of a run on this host, that made something llmlint recorded. */
export interface Maker {
  readonly run: string;
  readonly node: string;
}

/** What says who made it, of llmlint's documents and llmlint-test's alike. */
interface Made {
  readonly id: string;
  readonly discovered_by: string;
  readonly harness_labels: Readonly<Record<string, string>>;
}

/** Another machine's labels could name one of our nodes by chance, so only local ones count. */
function makerOf({ discovered_by, harness_labels }: Made): Maker | undefined {
  const run = harness_labels[AGENT_LABELS.runId];
  const node = harness_labels[AGENT_LABELS.node];
  return discovered_by === "local" && run && node ? { run, node } : undefined;
}

/** The makers named by the answers a page has been given, by the id of what they made. */
export function createMakers() {
  const makers = new Map<string, Maker>();
  const listeners = new Set<() => void>();
  return {
    note: (made: readonly Made[]) => {
      let changed = false;
      for (const each of made) {
        const maker = makerOf(each);
        if (maker === undefined || makers.has(each.id)) continue;
        makers.set(each.id, maker);
        changed = true;
      }
      if (changed) for (const listener of listeners) listener();
    },
    of: (id: string | undefined): Maker | undefined =>
      id === undefined ? undefined : makers.get(id),
    subscribe: (listener: () => void) => {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
  };
}
