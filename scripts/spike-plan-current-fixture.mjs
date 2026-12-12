// Throwaway visual spike (plan-current-version-only): the fixture runs every
// capture serves, as the sidebar rows of the read API's subscription answer.
// `before` and `after` differ only in the group of the planning and spikes runs.
export const PLAN_PROJECT = "authoring:plan-current-version-only-2026-12-12";
export const PLAN_LABEL =
  "Plans checked to hold only content relevant to their current version";

const SESSION_OLD = { key: "4be19c0a77f1", launcher: "claude-code" };
const SESSION_NEW = { key: "9d02e6b3c5aa", launcher: "claude-code" };

const plan = { project: PLAN_PROJECT, name: PLAN_LABEL };
// Today the planning and spikes runs record a group of their own.
const planningGroup = {
  project: `${PLAN_PROJECT}-planning`,
  name: `${PLAN_LABEL} planning`,
};

const nodes = (total, done, running, failed = 0) => ({
  total,
  done,
  failed,
  running,
});

export function spikeRows(mode) {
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
