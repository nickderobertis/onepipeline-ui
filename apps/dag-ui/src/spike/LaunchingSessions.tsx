// SPIKE MOCK (spike-visual, user-words-in-briefs) — throwaway, never lands.
// The sidebar's launching-session section and the session's conversation page,
// drawn from `launching-session.json` with the components the app already uses.
import {
  Badge,
  Card,
  CardContent,
  type ConversationTurn,
  cn,
  TurnCard,
} from "@oneharness/ui";
import type { SidebarRow } from "@onepipeline-ui/dag-model";
import { ChevronRight } from "lucide-react";
import { useState } from "react";
import { stateDotClass } from "../lib/StateBadge";
import fixture from "./launching-session.json";

export const SESSION = fixture.session;

type MockRun = {
  id: string;
  name: string;
  project: string;
  state: string;
  children: MockRun[];
};
const SIDEBAR = fixture.sidebar as unknown as {
  sessions: { launcher: string; key: string; newest: string; roots: MockRun[] }[];
  unrecorded: { project: string; runs: MockRun[] }[];
};

/** The whole sidebar is mocked, so today's grouping is drawn by nothing else. */
export const withoutSessionRuns = (rows?: readonly SidebarRow[]) => rows;

const INDENT = 8;

function Toggle({
  open,
  flip,
  label,
}: {
  open: boolean;
  flip: () => void;
  label: string;
}) {
  return (
    <button
      aria-expanded={open}
      aria-label={`${open ? "Collapse" : "Expand"} ${label}`}
      className="project-toggle h-[22px] w-4 shrink-0"
      onClick={flip}
      type="button"
    >
      <ChevronRight aria-hidden="true" data-open={open} size={12} />
    </button>
  );
}

const line =
  "flex h-[24px] min-w-0 flex-1 items-center gap-1.5 overflow-hidden whitespace-nowrap rounded-md px-1.5 text-left text-[12px] hover:bg-accent";
const gap = <span className="inline-block w-4 shrink-0" />;

function RunTree({
  run,
  depth,
  rows,
  selectedRunId,
  onSelect,
  closed,
  flip,
}: {
  run: MockRun;
  depth: number;
  rows?: readonly SidebarRow[];
  selectedRunId?: string;
  onSelect: (id: string) => void;
  closed: ReadonlySet<string>;
  flip: (key: string) => void;
}) {
  const key = `${run.id}:${run.name}`;
  const open = !closed.has(key);
  const selected = selectedRunId === run.id;
  const state = rows?.find((row) => row.id === run.id)?.state ?? run.state;
  return (
    <li>
      <div className="flex items-center" style={{ paddingLeft: depth * INDENT }}>
        {run.children.length > 0 ? (
          <Toggle flip={() => flip(key)} label={run.name} open={open} />
        ) : (
          gap
        )}
        <button
          aria-current={selected ? "page" : undefined}
          className={cn(line, selected && "bg-accent font-medium")}
          onClick={() => onSelect(run.id)}
          style={{ fontSize: 12.5 }}
          title={run.name}
          type="button"
        >
          <span
            aria-label={state}
            className={cn("run-dot shrink-0", stateDotClass(state))}
            role="img"
          />
          <span className="min-w-0 flex-1 overflow-hidden text-ellipsis">
            {run.name}
          </span>
        </button>
      </div>
      {open && run.children.length > 0 && (
        <ul aria-label={`Child runs of ${run.name}`} className="run-list">
          {run.children.map((child) => (
            <RunTree
              closed={closed}
              depth={depth + 1}
              flip={flip}
              key={child.id + child.name}
              onSelect={onSelect}
              rows={rows}
              run={child}
              selectedRunId={selectedRunId}
            />
          ))}
        </ul>
      )}
    </li>
  );
}

const everyParent = (runs: MockRun[]): string[] =>
  runs.flatMap((r) =>
    r.children.length
      ? [`${r.id}:${r.name}`, ...everyParent(r.children)]
      : [],
  );

/** A one-line project row: its name and its count of root runs. Choosing it
 * expands it and opens its newest-launched run; its chevron alone only toggles. */
function ProjectRow({
  project,
  count,
  depth,
  toggle,
  onChoose,
}: {
  project: string;
  count: number;
  depth: number;
  toggle: { open: boolean; flip: () => void };
  onChoose: () => void;
}) {
  return (
    <div className="flex items-center" style={{ paddingLeft: depth * INDENT }}>
      <Toggle {...toggle} label={project} />
      <button
        className={cn(line, "font-medium text-muted-foreground")}
        onClick={onChoose}
        title={project}
        type="button"
      >
        <span className="min-w-0 flex-1 overflow-hidden text-ellipsis">
          {project}
        </span>
        <span className="shrink-0 text-[10.5px] font-medium">
          {count}
          <span className="sr-only"> root runs</span>
        </span>
      </button>
    </div>
  );
}

export function LaunchingSessionNav({
  current,
  onOpen,
  selectedRunId,
  onSelect,
  rows,
}: {
  rows?: readonly SidebarRow[];
  current: boolean;
  onOpen: () => void;
  selectedRunId?: string;
  onSelect: (id: string) => void;
}) {
  // Sessions and project groups start expanded; every run with children starts collapsed.
  const [closed, setClosed] = useState<ReadonlySet<string>>(
    () =>
      new Set([
        ...SIDEBAR.sessions.flatMap((s) => everyParent(s.roots)),
        ...SIDEBAR.unrecorded.flatMap((g) => everyParent(g.runs)),
      ]),
  );
  const flip = (key: string) =>
    setClosed((held) => {
      const next = new Set(held);
      if (!next.delete(key)) next.add(key);
      return next;
    });
  const tree = { closed, flip, onSelect, rows, selectedRunId };
  // Every project row starts collapsed; choosing one opens it and its newest root.
  const [openProjects, setOpenProjects] = useState<ReadonlySet<string>>(
    () => new Set(),
  );
  const projectToggle = (key: string) => ({
    open: openProjects.has(key),
    flip: () =>
      setOpenProjects((held) => {
        const next = new Set(held);
        if (!next.delete(key)) next.add(key);
        return next;
      }),
  });
  const choose = (key: string, roots: MockRun[]) => {
    setOpenProjects((held) => new Set([...held, key]));
    // Roots are listed newest-launched first.
    if (roots[0]) onSelect(roots[0].id);
  };
  const sessions = [...SIDEBAR.sessions].sort((a, b) =>
    b.newest.localeCompare(a.newest),
  );
  const shared = (launcher: string) =>
    SIDEBAR.sessions.filter((s) => s.launcher === launcher).length > 1;
  return (
    <ul aria-label="Runs" className="run-list">
      {sessions.map((session) => {
        const open = !closed.has(`session:${session.key}`);
        const projects = [...new Set(session.roots.map((r) => r.project))];
        const here = current && session.key === SESSION.key;
        return (
          <li key={session.key}>
            <div className="flex items-center">
              <Toggle
                flip={() => flip(`session:${session.key}`)}
                label={`session ${session.key}`}
                open={open}
              />
              <button
                aria-current={here ? "page" : undefined}
                className={cn(line, "font-semibold", here && "bg-accent")}
                onClick={onOpen}
                style={{ fontSize: 13 }}
                title={`${session.launcher} session ${session.key}`}
                type="button"
              >
                <span className="shrink-0">{session.launcher}</span>
                {shared(session.launcher) && (
                  <code className="font-mono text-[11px] font-normal text-muted-foreground">
                    {session.key.slice(0, 4)}
                  </code>
                )}
              </button>
            </div>
            {open && (
              <ul
                aria-label={`Projects of session ${session.key}`}
                className="run-list"
              >
                {projects.map((project) => {
                  const roots = session.roots.filter(
                    (r) => r.project === project,
                  );
                  const pkey = `${session.key}:${project}`;
                  const toggle = projectToggle(pkey);
                  return (
                    <li key={project}>
                      <ProjectRow
                        count={roots.length}
                        depth={1}
                        onChoose={() => choose(pkey, roots)}
                        project={project}
                        toggle={toggle}
                      />
                      {toggle.open && (
                        <ul aria-label={`Runs of ${project}`} className="run-list">
                          {roots.map((run) => (
                            <RunTree {...tree} depth={2} key={run.id} run={run} />
                          ))}
                        </ul>
                      )}
                    </li>
                  );
                })}
              </ul>
            )}
          </li>
        );
      })}
      {SIDEBAR.unrecorded.map((group) => {
        const pkey = `project:${group.project}`;
        const toggle = projectToggle(pkey);
        return (
          <li key={group.project}>
            <ProjectRow
              count={group.runs.length}
              depth={0}
              onChoose={() => choose(pkey, group.runs)}
              project={group.project}
              toggle={toggle}
            />
            {toggle.open && (
              <ul aria-label={`Runs of ${group.project}`} className="run-list">
                {group.runs.map((run) => (
                  <RunTree {...tree} depth={1} key={run.id} run={run} />
                ))}
              </ul>
            )}
          </li>
        );
      })}
    </ul>
  );
}

export function LaunchingSessionPage({ none }: { none: boolean }) {
  return (
    <section
      aria-label={`Launching session ${SESSION.key}`}
      className="flex min-h-0 flex-1 flex-col gap-3 overflow-auto p-6"
    >
      <div className="flex items-center gap-2">
        <Badge variant="secondary">{SESSION.launcher}</Badge>
        <h2 className="text-lg font-semibold">
          Launching session <code>{SESSION.key}</code>
        </h2>
      </div>
      <h3 className="detail-heading">Oneharness conversation</h3>
      {none ? (
        <Card className="max-w-3xl">
          <CardContent className="flex flex-col gap-2 text-sm">
            <p>
              <strong>This session has no recorded history.</strong> Launching
              sessions are recorded by oneharness's hooks. Add these entries to
              the launcher's <code>oneharness.toml</code> and install them with{" "}
              <code>oneharness sync</code>:
            </p>
            <pre className="rounded bg-muted p-3 font-mono text-xs">
              {["user-prompt", "user-answer", "post-tool", "turn-end"]
                .map(
                  (event) =>
                    `[[sync.hooks]]\nevent = "${event}"\ncommand = "oneharness history record {harness}"`,
                )
                .join("\n\n")}
            </pre>
          </CardContent>
        </Card>
      ) : (
        <Card className="gap-0 py-3">
          <CardContent className="px-3">
            {(SESSION.turns as unknown as ConversationTurn[]).map((turn) => (
              <TurnCard key={turn.id} turn={turn} />
            ))}
          </CardContent>
        </Card>
      )}
    </section>
  );
}
