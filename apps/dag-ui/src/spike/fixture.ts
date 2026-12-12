// Throwaway visual spike (plan-current-version-only): hard-coded fixture runs and
// mock switches. `?spike=after` turns on the mocked layout; the fixture runs are
// served by `scripts/spike-plan-current-screens.mjs` through route interception.
// Nothing here is meant to land.

/** Read once, before the app rewrites its address. */
export const SPIKE_MODE: "before" | "after" | undefined = (() => {
  const value = new URLSearchParams(window.location.search).get("spike");
  return value === "before" || value === "after" ? value : undefined;
})();

/** Each kind's colour; `spikes` carries the custom one the menu shows set. */
export const KIND_COLOURS: Record<string, string> = {
  main: "#3b82f6",
  planning: "#8b5cf6",
  "follow-ups": "#14b8a6",
  spikes: "#ec4899",
};
export const CUSTOM_KINDS = new Set(["spikes"]);

/** The name less the leading text it shares with the project's label. */
export function shortName(name: string, label: string, kind: string | null) {
  if (!name.startsWith(label)) return name;
  const rest = name.slice(label.length).trim();
  return rest === "" ? (kind ?? name) : rest;
}

import type { NavigationTree, ProjectBranch } from "../lib/sidebar-model";

/**
 * The mocked grouping: every root of a project, whatever its session, under one
 * project row in the session of the project's newest root run.
 */
export function oneRowPerProject(tree: NavigationTree): NavigationTree {
  const all = [
    ...tree.sessions.flatMap((s) =>
      s.projects.map((p) => ({ session: s.key as string | null, p })),
    ),
    ...tree.groups.map((p) => ({ session: null as string | null, p })),
  ].filter(({ p }) => p.project !== null);
  const merged = new Map<string, { home: string | null; branch: ProjectBranch; newest: number }>();
  for (const { session, p } of all) {
    const newestRoot = Math.max(
      ...p.runs.map((r) => Date.parse(r.row.started_at ?? r.row.updated_at)),
    );
    const held = merged.get(p.project as string);
    if (held === undefined) {
      merged.set(p.project as string, { home: session, branch: p, newest: newestRoot });
      continue;
    }
    const runs = [...held.branch.runs, ...p.runs].sort(
      (a, b) =>
        Date.parse(b.row.started_at ?? b.row.updated_at) -
        Date.parse(a.row.started_at ?? a.row.updated_at),
    );
    const newer = newestRoot > held.newest;
    merged.set(p.project as string, {
      home: newer ? session : held.home,
      newest: Math.max(newestRoot, held.newest),
      branch: { ...held.branch, runs },
    });
  }
  const placed = (scope: string | null) =>
    [...merged.values()]
      .filter((m) => m.home === scope)
      .map((m) => ({ ...m.branch, key: `${scope ?? "project"}|${m.branch.project}` }));
  return {
    sessions: tree.sessions.map((s) => ({ ...s, projects: placed(s.key) })),
    groups: [...placed(null), ...tree.groups.filter((p) => p.project === null)],
  };
}
