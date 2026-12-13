import { Button, ScrollArea } from "@oneharness/ui";
import type { PlanOutput } from "@onepipeline-ui/dag-model";
import type { TelemetryClient } from "@onepipeline-ui/telemetry-client";
import { RefreshCw } from "lucide-react";
import { useState } from "react";
import { useRead } from "../../lib/useRead";

/**
 * A project's own page: headed by its navigation row's label, holding its
 * plan's registered outputs.
 */
export function ProjectPage({
  client,
  projectId,
  label,
}: {
  readonly client: TelemetryClient;
  /** The qualified project id the address names. */
  readonly projectId: string;
  /** The project row's label, or the id where no row is drawn for it. */
  readonly label: string;
}) {
  return (
    <ScrollArea className="min-h-0 flex-1">
      <section aria-labelledby="project-page-title" className="project-page">
        <h2 id="project-page-title">{label}</h2>
        <PlanOutputs client={client} projectId={projectId} />
      </section>
    </ScrollArea>
  );
}

/**
 * The plan's Outputs section: read when the page opens and again only from its
 * refresh control. Each read is one listing of the plan store — a board whose
 * hourly allowance every manager on the host shares — so nothing pushed to this
 * tab, a run of the plan moving included, reads it again.
 */
function PlanOutputs({
  client,
  projectId,
}: {
  readonly client: TelemetryClient;
  readonly projectId: string;
}) {
  const [refreshes, setRefreshes] = useState(0);
  const listed = useRead(
    `outputs:${projectId}`,
    () => client.getProjectOutputs(projectId),
    refreshes,
  );
  const outputs = listed.value?.outputs;
  return (
    <section aria-labelledby="plan-outputs-title" className="plan-outputs">
      <div className="plan-outputs-head">
        <h3 id="plan-outputs-title">Outputs</h3>
        <Button
          onClick={() => setRefreshes((count) => count + 1)}
          variant="outline"
        >
          <RefreshCw aria-hidden="true" size={14} />
          Refresh outputs
        </Button>
      </div>
      {listed.error !== undefined && (
        <p className="plan-outputs-error" role="alert">
          {listed.error.message}
        </p>
      )}
      {listed.loading && <p role="status">Reading the plan's outputs…</p>}
      {outputs !== undefined && outputs.length === 0 && (
        <p role="status">This plan has no registered outputs.</p>
      )}
      {outputs !== undefined && outputs.length > 0 && (
        <ul aria-label="Plan outputs" className="plan-output-list">
          {outputs.map((output) => (
            <OutputRow key={output.id} output={output} />
          ))}
        </ul>
      )}
    </section>
  );
}

/** Only absolute web addresses from the plan store become navigable links. */
function webAddress(value: string | null): string | undefined {
  if (value === null) return undefined;
  try {
    const url = new URL(value);
    return url.protocol === "https:" || url.protocol === "http:"
      ? url.href
      : undefined;
  } catch {
    return undefined;
  }
}

/**
 * One output on one row: its title — a link where the store gives it an
 * address, its file as text otherwise — its registration's description as its
 * label, and each attestation's kind and state, with why a void one is void.
 */
function OutputRow({ output }: { readonly output: PlanOutput }) {
  const address = webAddress(output.url);
  return (
    <li className="plan-output" aria-label={output.title}>
      <div className="plan-output-title">
        {address === undefined ? (
          <span>{output.title}</span>
        ) : (
          <a href={address} rel="noopener noreferrer" target="_blank">
            {output.title}
          </a>
        )}
        {address === undefined && output.path !== null && (
          <code className="plan-output-path">{output.path}</code>
        )}
      </div>
      <p className="plan-output-label">{output.description}</p>
      {output.attestations.length > 0 && (
        <ul aria-label={`Attestations of ${output.title}`}>
          {output.attestations.map((attestation) => (
            <li
              className="plan-output-attestation"
              data-state={attestation.state}
              key={attestation.kind}
              title={`${attestation.by} · ${attestation.at}`}
            >
              <span className="plan-output-kind">{attestation.kind}</span>{" "}
              <span className="plan-output-state">{attestation.state}</span>
              {attestation.state === "void" && attestation.reason !== null && (
                <span className="plan-output-reason">
                  {" "}
                  ({attestation.reason})
                </span>
              )}
            </li>
          ))}
        </ul>
      )}
    </li>
  );
}
