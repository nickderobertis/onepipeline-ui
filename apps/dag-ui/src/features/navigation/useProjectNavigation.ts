import type { SidebarRow } from "@onepipeline-ui/dag-model";
import { useCallback, useMemo, useState } from "react";
import {
  type NavigationTree,
  navigationTree,
  placeOf,
} from "../../lib/sidebar-model";

/** A set of keys a reader toggles one at a time. */
function useToggles() {
  const [held, setHeld] = useState<ReadonlySet<string>>(new Set());
  const add = useCallback((keys: readonly string[]) => {
    setHeld((current) =>
      keys.every((key) => current.has(key))
        ? current
        : new Set([...current, ...keys]),
    );
  }, []);
  const remove = useCallback((keys: readonly string[]) => {
    setHeld((current) =>
      keys.some((key) => current.has(key))
        ? new Set([...current].filter((key) => !keys.includes(key)))
        : current,
    );
  }, []);
  const toggle = useCallback((key: string) => {
    setHeld((current) => {
      const next = new Set(current);
      if (!next.delete(key)) next.add(key);
      return next;
    });
  }, []);
  return useMemo(
    () => ({ held, add, remove, toggle }),
    [held, add, remove, toggle],
  );
}

/** The sidebar as drawn, and what a reader has opened and closed of it. */
export interface ProjectNavigation {
  readonly kinds: readonly string[];
  readonly tree: NavigationTree;
  /** Sessions start expanded: these are the ones a reader closed. */
  readonly sessionOpen: (key: string) => boolean;
  readonly toggleSession: (key: string) => void;
  /** Project rows start collapsed: these are the ones opened. */
  readonly projectOpen: (key: string) => boolean;
  readonly toggleProject: (key: string) => void;
  /** Expand a project row and open the run it draws first. */
  readonly openProject: (key: string) => void;
  /** Runs with children start collapsed: these are the ones opened. */
  readonly runOpen: (id: string) => boolean;
  readonly toggleRun: (id: string) => void;
}

/**
 * Discover open-ended kinds, draw the sidebar's tree, and hold what is open:
 * every session, no project row and no run's children, until a reader opens
 * them — except the selected run's, whose project row, session and the runs it
 * is nested under open once when it is selected, so its row is in view.
 */
export function useProjectNavigation(
  rows: readonly SidebarRow[] | undefined,
  hiddenKinds: readonly string[],
  selectedRunId: string | undefined,
  onOpenProject: (runId: string) => void,
): ProjectNavigation {
  const closedSessions = useToggles();
  const openProjects = useToggles();
  const openRuns = useToggles();

  const tree = useMemo(
    () => navigationTree(rows ?? [], hiddenKinds),
    [rows, hiddenKinds],
  );
  // Selecting a run opens the rows over it once; a reader may still close them.
  const place = placeOf(tree, selectedRunId);
  const [revealed, setRevealed] = useState<string>();
  if (place !== undefined && selectedRunId !== revealed) {
    setRevealed(selectedRunId);
    openProjects.add([place.project]);
    openRuns.add(place.ancestors);
    if (place.session !== undefined) closedSessions.remove([place.session]);
  }
  // Leaving runs (a session's page) forgets the reveal, so returning to the
  // same run opens the rows over it again.
  if (selectedRunId === undefined && revealed !== undefined)
    setRevealed(undefined);

  return useMemo(() => {
    const kinds = [
      ...new Set(rows?.flatMap((row) => (row.kind ? [row.kind] : [])) ?? []),
    ].sort();
    const projects = [
      ...tree.sessions.flatMap((session) => session.projects),
      ...tree.groups,
    ];
    return {
      kinds,
      tree,
      sessionOpen: (key) => !closedSessions.held.has(key),
      toggleSession: closedSessions.toggle,
      projectOpen: (key) => openProjects.held.has(key),
      toggleProject: openProjects.toggle,
      openProject: (key) => {
        openProjects.add([key]);
        const first = projects.find((project) => project.key === key)?.runs[0];
        if (first) onOpenProject(first.row.id);
      },
      runOpen: (id) => openRuns.held.has(id),
      toggleRun: openRuns.toggle,
    };
  }, [rows, tree, closedSessions, openProjects, openRuns, onOpenProject]);
}
