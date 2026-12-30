import type { NodeStatus } from "@onepipeline-ui/dag-model";

/**
 * Whether a session at a node in each status may still record a turn: every
 * status the server serves is classified here, so the type checker refuses a new
 * one until it is.
 */
export const MAY_RECORD: Readonly<Record<NodeStatus, boolean>> = {
  pending: true,
  ready: true,
  running: true,
  waiting: true,
  blocked: true,
  parked: true,
  unknown: true,
  done: false,
  failed: false,
  cancelled: false,
  skipped: false,
  "not-completed": false,
  "complete-but-draft": false,
  "complete-but-held": false,
};
