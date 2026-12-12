// Throwaway visual spike (plan-current-version-only): hard-coded fixture runs and
// mock switches. `?spike=before` serves the fixture to today's navigation;
// `?spike=after` also turns on the mocked layout. Nothing here is meant to land.
import type { SidebarRow } from "@onepipeline-ui/dag-model";

/** Read once, before the app rewrites its address. */
export const SPIKE_MODE: "before" | "after" | undefined = (() => {
  const value = new URLSearchParams(window.location.search).get("spike");
  return value === "before" || value === "after" ? value : undefined;
})();

export const PLAN_PROJECT = "authoring:plan-current-version-only-2026-12-12";
export const PLAN_LABEL =
  "Plans checked to hold only content relevant to their current version";

const SESSION_OLD = { key: "4be19c0a77f1", launcher: "claude-code" } as const;
const SESSION_NEW = { key: "9d02e6b3c5aa", launcher: "claude-code" } as const;

const plan = { project: PLAN_PROJECT, name: PLAN_LABEL };
// Today the planning and spikes runs record a group of their own.
const planningGroup = {
  project: `${PLAN_PROJECT}-planning`,
  name: `${PLAN_LABEL} planning`,
};

const nodes = (total: number, done: number, running: number, failed = 0) => ({
  total,
  done,
  failed,
  running,
});

export function spikeRows(mode: "before" | "after"): SidebarRow[] {
  const planningOf = mode === "after" ? plan : planningGroup;
  return [
    {
      id: "run-main",
      name: PLAN_LABEL,
      group: plan,
      kind: "main",
      state: "running",
      nodes: nodes(9, 3, 1),
      updated_at: "2026-12-12T15:40:00Z",
      started_at: "2026-12-12T09:00:00Z",
      session: SESSION_OLD,
      parent: null,
    },
    {
      id: "run-follow-ups",
      name: `${PLAN_LABEL} follow-ups`,
      group: plan,
      kind: "follow-ups",
      state: "complete",
      nodes: nodes(4, 4, 0),
      updated_at: "2026-12-12T15:10:00Z",
      started_at: "2026-12-12T14:20:00Z",
      session: SESSION_OLD,
      parent: "run-main",
    },
    {
      id: "run-planning",
      name: `${PLAN_LABEL} planning`,
      group: planningOf,
      kind: "planning",
      state: "waiting",
      nodes: nodes(6, 4, 0),
      updated_at: "2026-12-12T16:05:00Z",
      started_at: "2026-12-12T13:30:00Z",
      session: SESSION_NEW,
      parent: null,
    },
    {
      id: "run-spikes",
      name: `${PLAN_LABEL} spikes`,
      group: planningOf,
      kind: "spikes",
      state: "running",
      nodes: nodes(3, 1, 2),
      updated_at: "2026-12-12T16:02:00Z",
      started_at: "2026-12-12T15:50:00Z",
      session: SESSION_NEW,
      parent: "run-planning",
    },
    {
      id: "run-kindless",
      name: `${PLAN_LABEL} fixture refresh`,
      group: plan,
      kind: null,
      state: "failed",
      nodes: nodes(2, 1, 0, 1),
      updated_at: "2026-12-12T11:30:00Z",
      started_at: "2026-12-12T11:00:00Z",
      session: null,
      parent: null,
    },
    {
      id: "run-other",
      name: "Sidebar spacing pass",
      group: {
        project: "authoring:sidebar-spacing-2026-12-10",
        name: "Sidebar spacing pass",
      },
      kind: "main",
      state: "complete",
      nodes: nodes(5, 5, 0),
      updated_at: "2026-12-12T10:00:00Z",
      started_at: "2026-12-11T16:00:00Z",
      session: SESSION_OLD,
      parent: null,
    },
  ];
}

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
