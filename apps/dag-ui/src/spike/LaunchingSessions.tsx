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

/** Every run id the session owns, so today's grouping leaves them out. */
export const SESSION_RUN_IDS = new Set(
  SESSION.projects.flatMap((p) =>
    p.runs.flatMap((r) => [r.id, ...r.children.map((c) => c.id)]),
  ),
);

export const withoutSessionRuns = (rows?: readonly SidebarRow[]) =>
  rows?.filter((row) => !SESSION_RUN_IDS.has(row.id));

const clock = (at: string) => `${at.slice(5, 10)} ${at.slice(11, 16)}`;

function RunRow({
  run,
  selectedRunId,
  onSelect,
  tag,
  toggle,
  rows,
}: {
  rows?: readonly SidebarRow[];
  run: { id: string; name: string; state: string };
  selectedRunId?: string;
  onSelect: (id: string) => void;
  tag?: string;
  toggle?: { open: boolean; flip: () => void; label: string };
}) {
  const selected = selectedRunId === run.id;
  const state = rows?.find((row) => row.id === run.id)?.state ?? run.state;
  return (
    <div className="flex items-center">
      {toggle ? (
        <button
          aria-expanded={toggle.open}
          aria-label={`${toggle.open ? "Collapse" : "Expand"} ${toggle.label}`}
          className="project-toggle"
          onClick={toggle.flip}
          type="button"
        >
          <ChevronRight aria-hidden="true" data-open={toggle.open} size={12} />
        </button>
      ) : (
        <span className="inline-block w-[22px]" />
      )}
      <button
        aria-current={selected ? "page" : undefined}
        className="run-link min-w-0 flex-1"
        data-active={selected}
        onClick={() => onSelect(run.id)}
        title={run.name}
        type="button"
      >
        <span
          aria-label={state}
          className={cn("run-dot", stateDotClass(state))}
          role="img"
        />
        <span className="run-link-name">{run.name}</span>
        {tag && <span className="run-link-counts">{tag}</span>}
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
  const [open, setOpen] = useState(true);
  const [closedRuns, setClosedRuns] = useState<ReadonlySet<string>>(new Set());
  const flipRun = (id: string) =>
    setClosedRuns((held) => {
      const next = new Set(held);
      if (!next.delete(id)) next.add(id);
      return next;
    });
  return (
    <section aria-label="Launching sessions" className="mb-4">
      <p className="eyebrow mb-1.5 px-1">Launching sessions</p>
      <fieldset
        aria-label={`Session ${SESSION.key}`}
        className="project-group"
      >
        <div className="project-row">
          <button
            aria-expanded={open}
            aria-label={`${open ? "Collapse" : "Expand"} session ${SESSION.key}`}
            className="project-toggle"
            onClick={() => setOpen(!open)}
            type="button"
          >
            <ChevronRight aria-hidden="true" data-open={open} size={12} />
          </button>
          <button
            aria-current={current ? "page" : undefined}
            className={cn("project-open", current && "rounded-md bg-accent")}
            onClick={onOpen}
            type="button"
          >
            <span className="project-name flex items-center gap-1.5">
              <Badge variant="secondary">{SESSION.launcher}</Badge>
              <code className="text-xs">{SESSION.key}</code>
            </span>
            <span className="project-count">
              <time dateTime={SESSION.newest}>{clock(SESSION.newest)}</time>
            </span>
          </button>
        </div>
        {open &&
          SESSION.projects.map((project) => (
            <div className="ml-3" key={project.project}>
              <p className="project-name px-2 pt-1.5 text-xs text-muted-foreground">
                {project.project}
              </p>
              <ul aria-label={`Runs of ${project.project}`} className="run-list">
                {project.runs.map((run) => {
                  const runOpen = !closedRuns.has(run.id);
                  return (
                    <li key={run.id}>
                      <RunRow
                        onSelect={onSelect}
                        rows={rows}
                        run={run}
                        selectedRunId={selectedRunId}
                        toggle={{
                          open: runOpen,
                          flip: () => flipRun(run.id),
                          label: `child runs of ${run.name}`,
                        }}
                      />
                      {runOpen && (
                        <ul
                          aria-label={`Child runs of ${run.name}`}
                          className="run-list ml-5"
                        >
                          {run.children.map((child) => (
                            <li key={child.id}>
                              <RunRow
                                onSelect={onSelect}
                                rows={rows}
                                run={child}
                                selectedRunId={selectedRunId}
                                tag={child.project}
                              />
                            </li>
                          ))}
                        </ul>
                      )}
                    </li>
                  );
                })}
              </ul>
            </div>
          ))}
      </fieldset>
      <p className="eyebrow mb-1.5 mt-4 px-1">Runs with no launching session</p>
    </section>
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
