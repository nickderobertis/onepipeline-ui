import {
  Button,
  cn,
  ScrollArea,
  Separator,
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@oneharness/ui";
import type { SidebarRow } from "@onepipeline-ui/dag-model";
import {
  Activity,
  ChevronDown,
  ChevronRight,
  CircleCheck,
  CircleDashed,
  CircleX,
  Hand,
  LoaderCircle,
  type LucideIcon,
} from "lucide-react";

/** The icon the run state badge gives each state (spike mock). */
const SPIKE_STATE_ICONS: Record<string, LucideIcon> = {
  running: LoaderCircle,
  complete: CircleCheck,
  waiting: Hand,
  failed: CircleX,
};
import {
  CUSTOM_KINDS,
  KIND_COLOURS,
  SPIKE_MODE,
  shortName,
} from "../../spike/fixture";
import { openSpikePage } from "../../spike/ProjectPageMock";
import { type CSSProperties, type ReactNode, type Ref, useRef } from "react";

/** The nesting level a row is drawn at, as the custom property its CSS indents by. */
const atDepth = (depth: number): CSSProperties & { "--nav-depth": number } => ({
  "--nav-depth": depth,
});

import { stateDotClass } from "../../lib/StateBadge";
import {
  type ProjectBranch,
  type RunBranch,
  rowCountSummary,
  type SessionBranch,
} from "../../lib/sidebar-model";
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
  onOpenSession,
  sessionCurrent,
  onHost,
  hostCurrent = false,
  onActionItems,
  actionItemsCurrent = false,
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
  /** A project row's choice of its newest shown run, which leaves its runs in reach. */
  readonly onOpenProject?: (runId: string) => void;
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
  readonly hiddenKinds: readonly string[];
  readonly onKindsChange: (kinds: readonly string[]) => void;
  /** The navigation's own update setting, under the kinds. */
  readonly updates?: ReactNode;
  /** Whether this is open over the page, where it is a drawer. */
  readonly drawerOpen?: boolean;
  readonly drawerRef?: Ref<HTMLElement>;
}) {
  const navigation = useProjectNavigation(
    rows,
    hiddenKinds,
    selectedRunId,
    onOpenProject ?? onSelect,
  );
  const { kinds } = navigation;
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
          </div>
          {/* In flow rather than a popup: `.run-nav` clips what leaves it. */}
          {kinds.length > 0 && (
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
                {kinds.map((kind) => (
                  <label key={kind}>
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
                    {SPIKE_MODE === "after" && (
                      <span
                        aria-hidden="true"
                        className="spike-swatch"
                        style={{ background: KIND_COLOURS[kind] ?? "#94a3b8" }}
                      />
                    )}
                    {kind}
                    {SPIKE_MODE === "after" && CUSTOM_KINDS.has(kind) && (
                      <span className="spike-custom">custom</span>
                    )}
                  </label>
                ))}
                {SPIKE_MODE === "after" && (
                  <label>
                    <input defaultChecked type="checkbox" />
                    <span
                      aria-hidden="true"
                      className="spike-swatch"
                      style={{ background: "#94a3b8" }}
                    />
                    No kind
                  </label>
                )}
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
                          navigation={navigation}
                          onSelect={onSelect}
                          project={project}
                          selectedRunId={selectedRunId}
                        />
                      ))}
                  </fieldset>
                );
              })}
              {navigation.tree.groups.map((project) => (
                <ProjectGroup
                  depth={0}
                  key={project.key}
                  navigation={navigation}
                  onSelect={onSelect}
                  project={project}
                  selectedRunId={selectedRunId}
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
 * One project row — its name and how many runs are drawn directly under it —
 * and, while it is open, those runs. Choosing the row opens its first run; its
 * chevron only opens or closes it.
 */
function ProjectGroup({
  project,
  depth,
  navigation,
  selectedRunId,
  onSelect,
}: {
  readonly project: ProjectBranch;
  readonly depth: number;
  readonly navigation: ProjectNavigation;
  readonly selectedRunId?: string;
  readonly onSelect: (runId: string) => void;
}) {
  const expanded = navigation.projectOpen(project.key);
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
          className="project-open"
          onClick={() =>
            SPIKE_MODE === "after"
              ? openSpikePage(project.label)
              : navigation.openProject(project.key)
          }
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
              navigation={navigation}
              onSelect={onSelect}
              run={run}
              selectedRunId={selectedRunId}
            />
          ))}
        </ul>
      )}
    </fieldset>
  );
}

/**
 * One run on one line — its state dot, a chevron where runs were launched for
 * it, and its name, cut short rather than wrapped — and, while it is open, its
 * child runs under it. What else a reader may want of it is its tooltip.
 */
function RunRow({
  run,
  label,
  depth,
  navigation,
  selectedRunId,
  onSelect,
}: {
  readonly run: RunBranch;
  readonly label: string;
  readonly depth: number;
  readonly navigation: ProjectNavigation;
  readonly selectedRunId?: string;
  readonly onSelect: (runId: string) => void;
}) {
  const { row, children } = run;
  const selected = selectedRunId === row.id;
  const open = children.length > 0 && navigation.runOpen(row.id);
  const reading = [row.kind, row.state, rowCountSummary(row)]
    .filter(Boolean)
    .join(" · ");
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
          className="run-link"
          data-active={selected}
          onClick={() => onSelect(row.id)}
          title={reading}
          type="button"
          {...{ [ROW_KEY_ATTRIBUTE]: `run:${row.id}` }}
        >
          {SPIKE_MODE === "after" && (
            <span
              aria-hidden="true"
              className="spike-kind-line"
              style={{
                background: row.kind ? KIND_COLOURS[row.kind] : "#94a3b8",
              }}
            />
          )}
          {SPIKE_MODE === "after" ? (
            (() => {
              const Icon = SPIKE_STATE_ICONS[row.state] ?? CircleDashed;
              return (
                <Icon
                  aria-label={row.state}
                  className="spike-state-icon"
                  role="img"
                  size={13}
                />
              );
            })()
          ) : (
            <Tooltip>
              <TooltipTrigger asChild>
                <span
                  role="img"
                  aria-label={row.state}
                  className={cn("run-dot", stateDotClass(row.state))}
                />
              </TooltipTrigger>
              <TooltipContent>{row.state}</TooltipContent>
            </Tooltip>
          )}
          <span className="run-link-name">
            {SPIKE_MODE === "after"
              ? shortName(row.name, label, row.kind)
              : row.name}
          </span>
        </button>
      </div>
      {open && (
        <ul aria-label={`Child runs of ${row.name}`} className="run-list">
          {children.map((child) => (
            <RunRow
              depth={depth + 1}
              key={child.row.id}
              label={label}
              navigation={navigation}
              onSelect={onSelect}
              run={child}
              selectedRunId={selectedRunId}
            />
          ))}
        </ul>
      )}
    </li>
  );
}
