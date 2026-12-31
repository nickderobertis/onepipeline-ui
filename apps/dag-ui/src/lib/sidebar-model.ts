import type { SidebarRow } from "@onepipeline-ui/dag-model";
import { nodeCountSummary, type RunState, runStateOf } from "./run-model";
import { NO_PROJECT_KEY } from "./useUrlSelection";

/** One project of the sidebar, derived from the trimmed rows a subscription pushes. */
export interface SidebarGroup {
  /** How the address names it: the qualified project id, or the no-project key. */
  readonly key: string;
  readonly project: string | null;
  /** The plan name recorded for it, falling back to its id; `Other runs` for none. */
  readonly label: string;
  /** Its runs, newest launch first. */
  readonly rows: readonly SidebarRow[];
  /** The latest activity any of its runs recorded. */
  readonly updatedAt: string;
}

/**
 * A project's runs by launch time, newest first; undated launches follow dated
 * ones, ordered by last activity — so a late write to an older run does not
 * select it over a newer launch (`docs/contract.md`).
 */
export function newestRows(rows: readonly SidebarRow[]): SidebarRow[] {
  return [...rows].sort((left, right) => {
    const a = left.started_at;
    const b = right.started_at;
    if (a !== undefined && b === undefined) return -1;
    if (a === undefined && b !== undefined) return 1;
    return (
      (b === undefined ? 0 : Date.parse(b)) -
        (a === undefined ? 0 : Date.parse(a)) ||
      Date.parse(right.updated_at) - Date.parse(left.updated_at) ||
      left.id.localeCompare(right.id)
    );
  });
}

/**
 * The rows grouped by project: projects with an id by latest activity, newest
 * first, and the runs with none after them as one group.
 */
export function sidebarGroups(rows: readonly SidebarRow[]): SidebarGroup[] {
  const groups = new Map<string, SidebarRow[]>();
  for (const row of rows) {
    const key = row.group?.project ?? NO_PROJECT_KEY;
    const held = groups.get(key);
    if (held === undefined) groups.set(key, [row]);
    else held.push(row);
  }
  const all = [...groups].map(([key, members]): SidebarGroup => {
    const ordered = newestRows(members);
    const project = members[0]?.group?.project ?? null;
    const updatedAt = members
      .map((row) => row.updated_at)
      .reduce((latest, at) =>
        Date.parse(at) > Date.parse(latest) ? at : latest,
      );
    return {
      key,
      project,
      label: projectLabel(project, members),
      rows: ordered,
      updatedAt,
    };
  });
  return all.sort(
    (left, right) =>
      Number(left.project === null) - Number(right.project === null) ||
      Date.parse(right.updatedAt) - Date.parse(left.updatedAt) ||
      left.key.localeCompare(right.key),
  );
}

/** One run as the sidebar draws it, with the child runs nested under it. */
export interface RunBranch {
  readonly row: SidebarRow;
  /** The runs launched for it, newest launch first, the shown ones only. */
  readonly children: readonly RunBranch[];
  /**
   * The run its `parent` names, where it is not drawn under that run: one that is
   * gone, of a hidden kind, or its own descendant in a loop of parents.
   */
  readonly childOf?: string;
}

/** One project row: a project's runs drawn directly under it. */
export interface ProjectBranch {
  /**
   * Unique across the whole sidebar, because a project is drawn once: its
   * qualified id, or the no-project key.
   */
  readonly key: string;
  readonly project: string | null;
  readonly label: string;
  /**
   * The runs drawn directly under it, newest launch first: its root runs, with
   * a hidden run's shown children in its place. Their count is the row's count.
   */
  readonly runs: readonly RunBranch[];
  readonly updatedAt: string;
}

/** One launching session: the projects its root runs are in. */
export interface SessionBranch {
  /** The session's opaque key, as the run list's `launch.session_key`. */
  readonly key: string;
  readonly launcher: string;
  /** Its launcher word, then its key's first characters where another session shares the word. */
  readonly label: string;
  /** The run the sidebar orders first among the session's, whose conversation it opens. */
  readonly newest: SidebarRow;
  /** The latest activity any of the session's runs recorded. */
  readonly updatedAt: string;
  readonly projects: readonly ProjectBranch[];
}

/** The whole sidebar: the launching sessions, then the projects of every other run. */
export interface NavigationTree {
  readonly sessions: readonly SessionBranch[];
  readonly groups: readonly ProjectBranch[];
}

/** Where a run is drawn: the project row over it and the runs it is nested under. */
export interface RunPlace {
  readonly session?: string;
  readonly project: string;
  readonly ancestors: readonly string[];
}

/**
 * How many leading characters of a session key follow a shared launcher word,
 * to tell two sessions of one launcher apart.
 */
export const SESSION_KEY_SHOWN_CHARS = 4;

const latest = (stamps: readonly string[]): string =>
  stamps.reduce((held, at) => (Date.parse(at) > Date.parse(held) ? at : held));

/**
 * A project's name as the sidebar shows it: the plan name recorded by the
 * newest of its runs launched from that project itself (`group.own`), so a run
 * grouped into it from elsewhere — a plan's planning run — never relabels it;
 * where none was, its newest recorded name, else its id.
 */
export function projectLabel(
  project: string | null,
  rows: readonly SidebarRow[],
): string {
  if (project === null) return "Other runs";
  const newest = newestRows(rows);
  return (
    newest.find((row) => row.group?.own === true && row.group.name)?.group
      ?.name ??
    newest.find((row) => row.group?.name)?.group?.name ??
    project
  );
}

/** Project rows in today's order: by latest activity, the runs with none last. */
function byActivity(branches: ProjectBranch[]): ProjectBranch[] {
  return branches.sort(
    (left, right) =>
      Number(left.project === null) - Number(right.project === null) ||
      Date.parse(right.updatedAt) - Date.parse(left.updatedAt) ||
      left.key.localeCompare(right.key),
  );
}

/**
 * The sidebar's tree over `rows`: a run is drawn under the run its `parent`
 * names, whatever its own project or session, and nowhere else; every other run
 * is a root, drawn under its launching session's project where its session is
 * recorded and under today's project group where it is not. A run of a hidden
 * kind is not drawn, and its shown children are drawn in its place.
 */
export function navigationTree(
  rows: readonly SidebarRow[],
  hiddenKinds: readonly string[],
): NavigationTree {
  const held = new Set(rows.map((row) => row.id));
  const childrenOf = new Map<string, SidebarRow[]>();
  const nested = (row: SidebarRow) =>
    row.parent !== null && held.has(row.parent);
  for (const row of rows) {
    if (!nested(row) || row.parent === null) continue;
    const siblings = childrenOf.get(row.parent);
    if (siblings === undefined) childrenOf.set(row.parent, [row]);
    else siblings.push(row);
  }
  const shown = (row: SidebarRow) =>
    !row.kind || !hiddenKinds.includes(row.kind);
  const seen = new Set<string>();
  const drawn = (members: readonly SidebarRow[], under?: string): RunBranch[] =>
    newestRows(members).flatMap((row) => {
      if (seen.has(row.id)) return [];
      seen.add(row.id);
      const isShown = shown(row);
      const children = drawn(
        childrenOf.get(row.id) ?? [],
        isShown ? row.id : under,
      );
      if (!isShown) return children;
      const parent = parentOf(row);
      return parent === undefined || parent === under
        ? [{ row, children }]
        : [{ row, children, childOf: parent }];
    });
  // The roots, and any run a loop of parents — its own label naming it among
  // them — leaves unreachable from one.
  const reached = new Set<string>();
  const reach = (id: string) => {
    if (reached.has(id)) return;
    reached.add(id);
    for (const child of childrenOf.get(id) ?? []) reach(child.id);
  };
  const roots = rows.filter((row) => !nested(row));
  for (const row of roots) reach(row.id);
  for (const row of rows)
    if (!reached.has(row.id)) {
      roots.push(row);
      reach(row.id);
    }

  // Each project is drawn once: every root run of it, whichever session
  // launched it or none, in one row placed under the launching session of its
  // newest root run, or among the runs with no session where that run recorded
  // none — so a project moves with its newest launch.
  const byProject = new Map<string, SidebarRow[]>();
  for (const row of roots) {
    const key = row.group?.project ?? NO_PROJECT_KEY;
    const group = byProject.get(key);
    if (group === undefined) byProject.set(key, [row]);
    else group.push(row);
  }
  const placed = new Map<string | null, ProjectBranch[]>();
  for (const [key, group] of byProject) {
    const project = group[0]?.group?.project ?? null;
    const session = newestRows(group)[0]?.session?.key ?? null;
    const branch: ProjectBranch = {
      key,
      project,
      label: projectLabel(project, group),
      runs: drawn(group),
      updatedAt: latest(group.map((row) => row.updated_at)),
    };
    const there = placed.get(session);
    if (there === undefined) placed.set(session, [branch]);
    else there.push(branch);
  }

  const bySession = new Map<string, SidebarRow[]>();
  for (const row of rows) {
    if (row.session === null) continue;
    const members = bySession.get(row.session.key);
    if (members === undefined) bySession.set(row.session.key, [row]);
    else members.push(row);
  }
  const launchers = [...bySession.values()].map(
    (members) => members[0]?.session?.launcher,
  );
  const sessions = [...bySession]
    .flatMap(([key, members]): SessionBranch[] => {
      const newest = newestRows(members)[0];
      const launcher = newest?.session?.launcher;
      if (newest === undefined || launcher === undefined) return [];
      const shared = launchers.filter((word) => word === launcher).length > 1;
      return [
        {
          key,
          launcher,
          label: shared
            ? `${launcher} ${key.slice(0, SESSION_KEY_SHOWN_CHARS)}`
            : launcher,
          newest,
          updatedAt: latest(members.map((row) => row.updated_at)),
          // A session whose projects are all drawn under other sessions still
          // has its row, which opens its conversation.
          projects: byActivity(placed.get(key) ?? []),
        },
      ];
    })
    .sort(
      (left, right) =>
        Date.parse(right.updatedAt) - Date.parse(left.updatedAt) ||
        left.key.localeCompare(right.key),
    );
  return { sessions, groups: byActivity(placed.get(null) ?? []) };
}

/** The run a row's `parent` names, unless it names the run itself. */
const parentOf = (row: SidebarRow): string | undefined =>
  row.parent === null || row.parent === row.id ? undefined : row.parent;

/** What leads back from a run: the run it was launched from, and its step. */
export interface LaunchedFrom {
  readonly run: string;
  /** The step of that run that launched it, where the engine recorded one. */
  readonly node?: string;
  /** That run as listed, with its kind; absent for a run no longer listed. */
  readonly listed?: { readonly kind: string | null };
}

/** The runs around one run: what its steps launched, and what launched it. */
export interface LaunchLinks {
  /** By step, each step's runs newest launch first. */
  readonly launched: readonly (readonly [
    string,
    readonly [SidebarRow, ...SidebarRow[]],
  ])[];
  readonly from?: LaunchedFrom;
}

/**
 * The launches around `runId` in `rows`. A step claims a run only by the
 * `parent_node` the engine recorded: a run that names its parent by a label
 * alone is claimed by no step.
 */
export function launchLinks(
  rows: readonly SidebarRow[],
  runId: string,
): LaunchLinks {
  const launched = new Map<string, [SidebarRow, ...SidebarRow[]]>();
  for (const row of newestRows(
    rows.filter((row) => parentOf(row) === runId && row.parent_node !== null),
  )) {
    if (row.parent_node === null) continue;
    const held = launched.get(row.parent_node);
    if (held === undefined) launched.set(row.parent_node, [row]);
    else held.push(row);
  }
  const own = rows.find((row) => row.id === runId);
  const run = own === undefined ? undefined : parentOf(own);
  if (own === undefined || run === undefined)
    return { launched: [...launched] };
  const listed = rows.find(({ id }) => id === run);
  return {
    launched: [...launched],
    from: {
      run,
      ...(own.parent_node === null ? {} : { node: own.parent_node }),
      ...(listed === undefined ? {} : { listed: { kind: listed.kind } }),
    },
  };
}

/** Whether what `runId`'s page shows of the runs around it differs between two readings. */
export function launchesMoved(
  before: readonly SidebarRow[],
  after: readonly SidebarRow[],
  runId: string,
): boolean {
  const shown = (rows: readonly SidebarRow[]) =>
    JSON.stringify(launchLinks(rows, runId));
  return shown(before) !== shown(after);
}

/** Where `runId` is drawn in `tree`, or `undefined` where it is not drawn. */
export function placeOf(
  tree: NavigationTree,
  runId: string | undefined,
): RunPlace | undefined {
  if (runId === undefined) return undefined;
  const within = (
    runs: readonly RunBranch[],
    ancestors: readonly string[],
  ): readonly string[] | undefined => {
    for (const run of runs) {
      if (run.row.id === runId) return ancestors;
      const found = within(run.children, [...ancestors, run.row.id]);
      if (found !== undefined) return found;
    }
    return undefined;
  };
  const scopes = [
    ...tree.sessions.map((session) => ({
      session: session.key,
      projects: session.projects,
    })),
    { session: undefined, projects: tree.groups },
  ];
  for (const scope of scopes)
    for (const project of scope.projects) {
      const ancestors = within(project.runs, []);
      if (ancestors !== undefined)
        return {
          ...(scope.session === undefined ? {} : { session: scope.session }),
          project: project.key,
          ancestors,
        };
    }
  return undefined;
}

/** A row's one state word, read as the run page's badge reads the same run. */
export function rowState(row: SidebarRow): RunState {
  return runStateOf({
    state: row.state,
    failed: row.nodes.failed,
    waiting: row.nodes.waiting > 0,
  });
}

/** Whether a character is a letter or a digit, in any script. */
const ALNUM = /[\p{L}\p{N}]/u;

/**
 * A run's name as its row shows it: the run id with the leading text it shares
 * with its project row's label removed — compared case-insensitively, each run
 * of characters that are not letters or digits read as one separator — and the
 * separators that then lead it dropped. Where nothing would remain, or nothing
 * is shared, the whole id.
 */
export function shortRunName(runId: string, label: string): string {
  const id = [...runId];
  const named = [...label];
  const separator = (char: string | undefined) =>
    char !== undefined && !ALNUM.test(char);
  let at = 0;
  let along = 0;
  while (at < id.length && along < named.length) {
    if (separator(id[at]) && separator(named[along])) {
      while (separator(id[at])) at += 1;
      while (separator(named[along])) along += 1;
      continue;
    }
    if (id[at]?.toLowerCase() !== named[along]?.toLowerCase()) break;
    at += 1;
    along += 1;
  }
  if (at === 0) return runId;
  let rest = at;
  while (separator(id[rest])) rest += 1;
  return rest >= id.length ? runId : id.slice(rest).join("");
}

/** A row's node counts in words, as the sidebar shows them: `2 done · 1 running`. */
export function rowCountSummary(row: SidebarRow): string {
  const { done, failed, running } = row.nodes;
  return nodeCountSummary({ done, failed, running });
}

/** How many runs' rows differ between two readings of the sidebar. */
export function changedRowCount(
  before: readonly SidebarRow[],
  after: readonly SidebarRow[],
): number {
  const held = new Map(before.map((row) => [row.id, JSON.stringify(row)]));
  const changed = after.filter(
    (row) => held.get(row.id) !== JSON.stringify(row),
  ).length;
  const kept = new Set(after.map((row) => row.id));
  return changed + before.filter((row) => !kept.has(row.id)).length;
}
