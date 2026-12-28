import {
  createHttpSource,
  type LlmlintDataSource,
  useLlmlintRefresh,
} from "@llmlint/ui/data";
import { LLMLINT_PATHS, type SessionLlmlint } from "@onepipeline-ui/dag-model";
import { useEffect, useMemo, useRef } from "react";

export type SessionRun = (SessionLlmlint & {
  readonly state: "recorded";
})["run"];

/**
 * A source of the one run already read, so that the library holds it to llmlint's own
 * schema as it does every answer, and asks the server nothing more. It is the same
 * source for as long as the view is there, and gives the run as it was last read.
 */
export function useRunSource(run: SessionRun): LlmlintDataSource {
  const latest = useRef(run);
  latest.current = run;
  return useMemo(
    () =>
      createHttpSource({
        baseUrl: LLMLINT_PATHS.mounted,
        fetch: async () => Response.json(latest.current),
      }),
    [],
  );
}

/**
 * Has the view over that source take `run` where it stands once it was read again, for
 * its links: from a new source it would be drawn anew, and close what the reader had
 * opened in it.
 */
export function useTheLatest(run: SessionRun): void {
  const refresh = useLlmlintRefresh();
  const taken = useRef(run);
  useEffect(() => {
    if (taken.current === run) return;
    taken.current = run;
    void refresh();
  }, [run, refresh]);
}
