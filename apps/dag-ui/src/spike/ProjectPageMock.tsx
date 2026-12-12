// Throwaway visual spike: the project's own page, holding the plan's registered
// outputs. Everything it shows is hard-coded.
import { useEffect, useState } from "react";

const EVENT = "spike:open-project";

/** Open the mocked project page from the navigation. */
export function openSpikePage(label: string) {
  window.dispatchEvent(new CustomEvent(EVENT, { detail: label }));
}

/** The label of the project whose mocked page is open, if any. */
export function useSpikePage(): string | undefined {
  const [label, setLabel] = useState<string>();
  useEffect(() => {
    const on = (event: Event) => setLabel((event as CustomEvent<string>).detail);
    window.addEventListener(EVENT, on);
    return () => window.removeEventListener(EVENT, on);
  }, []);
  return label;
}

interface Attestation {
  readonly kind: string;
  readonly state: "valid" | "void";
  readonly reason?: string;
}
interface Output {
  readonly title: string;
  readonly href: string;
  readonly label: string;
  readonly attestations: readonly Attestation[];
}

const OUTPUTS: readonly Output[] = [
  {
    title: "Plans checked to hold only their current version — design",
    href: "#design",
    label: "The design document a plan is read and approved as.",
    attestations: [
      { kind: "plan-review", state: "valid" },
      { kind: "design-approval", state: "void", reason: "content-changed" },
    ],
  },
  {
    title: "Spike brief: current-version planner rule",
    href: "#brief",
    label: "The brief a spike is dispatched with.",
    attestations: [{ kind: "plan-review", state: "valid" }],
  },
  {
    title: "Spike spike-visual report",
    href: "#visual",
    label: "What a spike found, read before the plan is written.",
    attestations: [{ kind: "plan-review", state: "valid" }],
  },
  {
    title: "Spike spike-rule report",
    href: "#rule",
    label: "What a spike found, read before the plan is written.",
    attestations: [],
  },
];

export function ProjectPageMock({ label }: { readonly label: string }) {
  return (
    <section aria-labelledby="spike-project-title" className="spike-project">
      <p className="eyebrow">Project</p>
      <h2 id="spike-project-title">{label}</h2>
      <section aria-labelledby="spike-outputs" className="spike-outputs">
        <h3 id="spike-outputs">Outputs</h3>
        <ul>
          {OUTPUTS.map((output) => (
            <li key={output.href}>
              <a href={output.href}>{output.title}</a>
              <p>{output.label}</p>
              <ul aria-label={`Attestations of ${output.title}`}>
                {output.attestations.length === 0 ? (
                  <li className="spike-chip" data-state="none">
                    No attestation
                  </li>
                ) : (
                  output.attestations.map((a) => (
                    <li className="spike-chip" data-state={a.state} key={a.kind}>
                      {a.kind} · {a.state}
                      {a.reason ? ` (${a.reason})` : ""}
                    </li>
                  ))
                )}
              </ul>
            </li>
          ))}
        </ul>
      </section>
    </section>
  );
}
