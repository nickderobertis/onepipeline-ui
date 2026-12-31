import { Button, ScrollArea, Separator } from "@oneharness/ui";
import type { SidebarRow } from "@onepipeline-ui/dag-model";
import { Activity, ChevronDown, ChevronRight } from "lucide-react";
import {
  type CSSProperties,
  type ReactNode,
  type Ref,
  useId,
  useRef,
} from "react";

/** The nesting level a row is drawn at, as the custom property its CSS indents by. */
const atDepth = (depth: number): CSSProperties & { "--nav-depth": number } => ({
  "--nav-depth": depth,
});

import { RunStateIcon, runStateSlug } from "../../lib/RunStateBadge";
import {
  type ProjectBranch,
  type RunBranch,
  rowCountSummary,
  rowState,
  type SessionBranch,
  shortRunName,
} from "../../lib/sidebar-model";
import { KIND_PALETTE, type KindColours, useKindColours } from "./kind-colours";
import {
  type ProjectNavigation,
  useProjectNavigation,
} from "./useProjectNavigation";
import { ROW_KEY_ATTRIBUTE, useRowMotion } from "./useRowMotion";

/**
 * The sidebar: one list of the launching sessions and the projects of every
 * other run, with kinds discovered from the engine's effective labels.
 */
export function RunNavigation({
  rows,
  failed = false,
  selectedRunId,
  onSelect,
  onOpenProject,
  projectCurrent,
  onOpenSession,
  sessionCurrent,
  onHost,
  hostCurrent = false,
  onActionItems,
  actionItemsCurrent = false,
  onBudgets,
  budgetsCurrent = false,
  budgetsBadge,
  onRules,
  rulesCurrent = false,
  hiddenKinds,
  onKindsChange,
  updates,
  drawerOpen = false,
  drawerRef,
}: {
  /** The navigation's copy of the sidebar's rows, taken as its setting says. */
  readonly rows?: readonly SidebarRow[];
  /** The read that brings the rows failed, so they are not still coming. */
  readonly failed?: boolean;
  readonly selectedRunId?: string;
  readonly onSelect: (runId: string) => void;
  /**
   * Open a project's own page, by its qualified id. The runs with no project
   * have no page: their row opens its newest shown run instead.
   */
  readonly onOpenProject?: (projectId: string) => void;
  /** The project whose page is the one on screen. */
  readonly projectCurrent?: string;
  /** Open a launching session's conversation, by its session key. */
  readonly onOpenSession?: (sessionKey: string) => void;
  /** The session whose conversation is the page on screen. */
  readonly sessionCurrent?: string;
  readonly onHost: () => void;
  /** Whether the Host page is the one on screen. */
  readonly hostCurrent?: boolean;
  /** Open the action-items page, a view of its own beside the Host page. */
  readonly onActionItems?: () => void;
  readonly actionItemsCurrent?: boolean;
  /** Open the Budgets page, a view of its own as the action items are. */
  readonly onBudgets?: () => void;
  readonly budgetsCurrent?: boolean;
  /** Counts the budgets that are worse and not yet fixed over the repositories it covers. */
  readonly budgetsBadge?: ReactNode;
  /** Open the Rules page, a view of its own as the Budgets page is. */
  readonly onRules?: () => void;
  readonly rulesCurrent?: boolean;
  readonly hiddenKinds: readonly string[];
  readonly onKindsChange: (kinds: readonly string[]) => void;
  /** The navigation's own update setting, under the kinds. */
  readonly updates?: ReactNode;
  /** Whether this is open over the page, where it is a drawer. */
  readonly drawerOpen?: boolean;
  readonly drawerRef?: Ref<HTMLElement>;
}) {
  const navigation = useProjectNavigation(rows, hiddenKinds, selectedRunId);
  const { kinds } = navigation;
  const colours = useKindColours();
  const openProject = (key: string) => {
    const branch = navigation.openProject(key);
    if (branch === undefined) return;
    if (branch.project !== null && onOpenProject !== undefined)
      onOpenProject(branch.project);
    else {
      const first = branch.runs[0];
      if (first) onSelect(first.row.id);
    }
  };
  const groupProps = {
    colours,
    navigation,
    onOpenProject: openProject,
    onSelect,
    projectCurrent,
    selectedRunId,
  };
  const list = useRef<HTMLDivElement>(null);
  // What is open moves rows as much as the rows themselves do.
  useRowMotion(list, navigation);
  return (
    <nav
      aria-label="Projects"
      className="run-nav"
      data-open={drawerOpen}
      id="run-navigation"
      ref={drawerRef}
    >
      <ScrollArea className="h-full">
        <div className="px-[18px] py-6 max-sm:px-2">
          <div className="brand">
            <div aria-hidden="true" className="brand-mark">
              <Activity size={20} />
            </div>
            <div>
              <p className="eyebrow">Local orchestration</p>
              <h1>DAG Observatory</h1>
            </div>
          </div>
          <Separator className="my-[22px]" />
          <div className="nav-pages">
            <Button
              aria-current={hostCurrent ? "page" : undefined}
              onClick={onHost}
              variant="ghost"
            >
              Host
            </Button>
            {onActionItems && (
              <Button
                aria-current={actionItemsCurrent ? "page" : undefined}
                onClick={onActionItems}
                variant="ghost"
              >
                Action items
              </Button>
            )}
            {onBudgets && (
              <Button
                aria-current={budgetsCurrent ? "page" : undefined}
                onClick={onBudgets}
                variant="ghost"
              >
                Budgets
                {budgetsBadge}
              </Button>
            )}
            {onRules && (
              <Button
                aria-current={rulesCurrent ? "page" : undefined}
                onClick={onRules}
                variant="ghost"
              >
                Rules
              </Button>
            )}
          </div>
          {/* In flow rather than a popup: `.run-nav` clips what leaves it. Drawn
              whenever a run is, so the colour of runs with no kind is in reach
              when no run carries a kind. */}
          {rows !== undefined && rows.length > 0 && (
            <details className="kind-filter">
              <summary>
                <span>
                  Run kinds:{" "}
                  {kinds.filter((k) => !hiddenKinds.includes(k)).length} of{" "}
                  {kinds.length}
                </span>
                <ChevronDown aria-hidden="true" size={14} />
              </summary>
              <fieldset>
                <legend className="sr-only">Run kinds</legend>
                <datalist id="run-kind-palette">
                  {KIND_PALETTE.map((colour) => (
                    <option key={colour} value={colour} />
                  ))}
                </datalist>
                {kinds.map((kind) => (
                  <div className="kind-choice" key={kind}>
                    <label>
                      <input
                        type="checkbox"
                        checked={!hiddenKinds.includes(kind)}
                        onChange={(event) =>
                          onKindsChange(
                            event.target.checked
                              ? hiddenKinds.filter((value) => value !== kind)
                              : [...hiddenKinds, kind],
                          )
                        }
                      />
                      {kind}
                    </label>
                    <KindSwatch colours={colours} kind={kind} label={kind} />
                  </div>
                ))}
                {/* Runs with no kind are always shown: a colour and no checkbox. */}
                <div className="kind-choice">
                  <span className="kind-choice-name">No kind</span>
                  <KindSwatch colours={colours} kind={null} label="No kind" />
                </div>
              </fieldset>
            </details>
          )}
          {updates}
          {rows === undefined ? (
            <p role="status">
              {failed ? "Projects did not load" : "Loading projects…"}
            </p>
          ) : (
            // One list: the launching sessions, then the projects of every other
            // run, with nothing between them; a session's extra level of nesting
            // is what sets it apart.
            <div className="nav-rows" ref={list}>
              {navigation.tree.sessions.map((session) => {
                const open = navigation.sessionOpen(session.key);
                const current = sessionCurrent === session.key;
                return (
                  <fieldset
                    aria-label={`Session ${session.label}`}
                    className="project-group"
                    key={session.key}
                  >
                    <div
                      className="project-row session-row"
                      {...{ [ROW_KEY_ATTRIBUTE]: `session:${session.key}` }}
                    >
                      <Chevron
                        label={`session ${session.label}`}
                        onToggle={() => navigation.toggleSession(session.key)}
                        open={open}
                      />
                      <button
                        aria-current={current ? "page" : undefined}
                        className="project-open session-open"
                        data-active={current}
                        onClick={() => onOpenSession?.(session.key)}
                        title={sessionTitle(session)}
                        type="button"
                      >
                        <span className="project-name">{session.label}</span>
                      </button>
                    </div>
                    {open &&
                      session.projects.map((project) => (
                        <ProjectGroup
                          depth={1}
                          key={project.key}
                          project={project}
                          {...groupProps}
                        />
                      ))}
                  </fieldset>
                );
              })}
              {navigation.tree.groups.map((project) => (
                <ProjectGroup
                  depth={0}
                  key={project.key}
                  project={project}
                  {...groupProps}
                />
              ))}
            </div>
          )}
        </div>
      </ScrollArea>
    </nav>
  );
}

/** A session row's tooltip: its key, and when the run it opens through was launched. */
function sessionTitle(session: SessionBranch): string {
  const { newest } = session;
  return `${session.launcher} session ${session.key} · newest run ${newest.name} launched ${newest.started_at ?? newest.updated_at}`;
}

/** The control that opens or closes the rows under one row, and nothing else. */
function Chevron({
  label,
  open,
  onToggle,
}: {
  readonly label: string;
  readonly open: boolean;
  readonly onToggle: () => void;
}) {
  return (
    <button
      aria-expanded={open}
      aria-label={`${open ? "Collapse" : "Expand"} ${label}`}
      className="project-toggle"
      onClick={onToggle}
      type="button"
    >
      <ChevronRight aria-hidden="true" data-open={open} size={12} />
    </button>
  );
}

/**
 * A kind's colour as a swatch that opens the browser's colour chooser; what is
 * chosen applies at once to every row of that kind, `null` being the runs with
 * no kind.
 */
function KindSwatch({
  colours,
  kind,
  label,
}: {
  readonly colours: KindColours;
  readonly kind: string | null;
  readonly label: string;
}) {
  return (
    <input
      aria-label={`Colour of ${label}`}
      className="kind-swatch"
      list="run-kind-palette"
      onChange={(event) => colours.choose(kind, event.target.value)}
      title={`Choose the colour of ${label}`}
      type="color"
      value={colours.colourOf(kind)}
    />
  );
}

interface RowProps {
  readonly colours: KindColours;
  readonly navigation: ProjectNavigation;
  readonly selectedRunId?: string;
  readonly projectCurrent?: string;
  readonly onSelect: (runId: string) => void;
  readonly onOpenProject: (key: string) => void;
}

/**
 * One project row — its name and how many runs are drawn directly under it —
 * and, while it is open, those runs. Choosing its name opens the project's own
 * page; its chevron only opens or closes its runs.
 */
function ProjectGroup({
  project,
  depth,
  ...props
}: RowProps & {
  readonly project: ProjectBranch;
  readonly depth: number;
}) {
  const { navigation, projectCurrent, onOpenProject } = props;
  const expanded = navigation.projectOpen(project.key);
  const current =
    project.project !== null && projectCurrent === project.project;
  return (
    <fieldset
      aria-label={`Project ${project.label}`}
      className="project-group"
      style={atDepth(depth)}
    >
      <div
        className="project-row"
        {...{ [ROW_KEY_ATTRIBUTE]: `project:${project.key}` }}
      >
        <Chevron
          label={project.label}
          onToggle={() => navigation.toggleProject(project.key)}
          open={expanded}
        />
        <button
          aria-current={current ? "page" : undefined}
          className="project-open"
          data-active={current}
          onClick={() => onOpenProject(project.key)}
          title={project.label}
          type="button"
        >
          <span className="project-name">{project.label}</span>
          <span className="project-count">
            {project.runs.length}
            <span className="sr-only"> shown runs</span>
          </span>
        </button>
      </div>
      {expanded && project.runs.length === 0 && (
        <p className="run-list-status" role="status">
          No runs of the shown kinds.
        </p>
      )}
      {expanded && project.runs.length > 0 && (
        <ul aria-label={`Runs of ${project.label}`} className="run-list">
          {project.runs.map((run) => (
            <RunRow
              depth={depth + 1}
              key={run.row.id}
              label={project.label}
              run={run}
              {...props}
            />
          ))}
        </ul>
      )}
    </fieldset>
  );
}

/**
 * One run on one line — a thin line in its kind's colour, its state as an icon,
 * a chevron where runs were launched for it, and the part of its name that
 * tells it apart within its project, cut short rather than wrapped — and,
 * while it is open, its child runs under it. A run drawn apart from the run it
 * was launched for says whose child it is on a line under its own. Its full id,
 * kind, state and counts are its tooltip; its full id is its accessible name.
 */
function RunRow({
  run,
  depth,
  label,
  ...props
}: RowProps & {
  readonly run: RunBranch;
  readonly depth: number;
  /** The project row's label, which the shown name leaves out. */
  readonly label: string;
}) {
  const { colours, navigation, selectedRunId, onSelect } = props;
  const { row, children, childOf } = run;
  const childOfId = useId();
  const selected = selectedRunId === row.id;
  const open = children.length > 0 && navigation.runOpen(row.id);
  const state = rowState(row);
  const reading = [row.id, row.kind, state.word, rowCountSummary(row)]
    .filter(Boolean)
    .join(" · ");
  const line: CSSProperties & { "--kind-colour": string } = {
    "--kind-colour": colours.colourOf(row.kind || null),
  };
  return (
    <li style={atDepth(depth)}>
      <div className="run-row">
        {children.length > 0 ? (
          <Chevron
            label={row.name}
            onToggle={() => navigation.toggleRun(row.id)}
            open={open}
          />
        ) : (
          <span aria-hidden="true" className="run-row-gap" />
        )}
        <button
          aria-current={selected ? "page" : undefined}
          aria-describedby={childOf === undefined ? undefined : childOfId}
          aria-label={`${state.word} ${row.id}`}
          className="run-link"
          data-active={selected}
          data-kind={row.kind ?? undefined}
          onClick={() => onSelect(row.id)}
          style={line}
          title={reading}
          type="button"
          {...{ [ROW_KEY_ATTRIBUTE]: `run:${row.id}` }}
        >
          <span aria-hidden="true" className="run-kind-line" />
          <span className="run-state-icon" data-run-state={runStateSlug(state)}>
            <RunStateIcon size={13} state={state} />
          </span>
          <span className="run-link-name">{shortRunName(row.id, label)}</span>
        </button>
      </div>
      {/* Drawn apart from its parent, so the row cannot show whose child it is. */}
      {childOf !== undefined && (
        <p className="run-child-of" id={childOfId} title={childOf}>
          child of {childOf}
        </p>
      )}
      {open && (
        <ul aria-label={`Child runs of ${row.name}`} className="run-list">
          {children.map((child) => (
            <RunRow
              depth={depth + 1}
              key={child.row.id}
              label={label}
              run={child}
              {...props}
            />
          ))}
        </ul>
      )}
    </li>
  );
}
