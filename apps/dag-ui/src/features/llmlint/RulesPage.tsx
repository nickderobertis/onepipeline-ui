import "@llmlint/ui/styles.css";
import {
  createHttpSource,
  LlmlintDataProvider,
  useRun,
} from "@llmlint/ui/data";
import { type ExplorerViews, LlmlintExplorer } from "@llmlint/ui/explorer";
import {
  createHttpTestSource,
  LlmlintTestDataProvider,
  testParts,
  useTestSuite,
} from "@llmlint/ui/tests";
import { AGENT_LABELS, LLMLINT_PATHS } from "@onepipeline-ui/dag-model";
import { type ComponentProps, useEffect, useRef } from "react";
import { AppLink } from "../../lib/AppLink";
import { nodeHref } from "../../lib/budgetsRoute";
import { rulesPlace, useRulesHash } from "../../lib/rulesRoute";

/** Every view but Storage: this API removes nothing. */
const VIEWS: ExplorerViews = ["overview", "rules", "runs", "cases"];

const API = {
  baseUrl: new URL(LLMLINT_PATHS.mounted, window.location.origin).href,
};
const source = createHttpSource(API);
const testSource = createHttpTestSource(API);
const tests = testParts(testSource);

/** What says who made it, of llmlint's documents and llmlint-test's alike. */
interface Made {
  readonly discovered_by: string;
  readonly harness_labels: Readonly<Record<string, string>>;
}

/**
 * The way to the node that made what is on screen, where a run on this host did.
 * Another machine's labels could name one of its nodes by chance, so only what this
 * machine recorded counts.
 */
function MadeBy({
  made,
  runs,
}: {
  readonly made: Made | undefined;
  readonly runs: ReadonlySet<string>;
}) {
  if (made?.discovered_by !== "local") return null;
  const run = made.harness_labels[AGENT_LABELS.runId];
  const node = made.harness_labels[AGENT_LABELS.node];
  if (run === undefined || node === undefined || !runs.has(run)) return null;
  return (
    <p className="rules-made-by">
      Made by{" "}
      <AppLink href={nodeHref(run, node)} label={`Open node ${node} of ${run}`}>
        node {node} of {run} <span aria-hidden="true">→</span>
      </AppLink>
    </p>
  );
}

interface Named {
  readonly id: string;
  readonly runs: ReadonlySet<string>;
}
const RunMadeBy = ({ id, runs }: Named) => (
  <MadeBy made={useRun(id).data} runs={runs} />
);
const SuiteMadeBy = ({ id, runs }: Named) => (
  <MadeBy made={useTestSuite(id).data} runs={runs} />
);

/** Opens a run at its diff where the address asks for that, once the diff is there. */
function useDiffInView(hash: string) {
  const page = useRef<HTMLElement>(null);
  useEffect(() => {
    const around = page.current;
    if (around === null || !rulesPlace(hash).diff) return;
    const show = () => {
      const diff = around.querySelector('section[aria-label="Diff"]');
      diff?.scrollIntoView({ block: "start" });
      return diff !== null;
    };
    if (show()) return;
    const drawn = new MutationObserver(() => {
      if (show()) drawn.disconnect();
    });
    drawn.observe(around, { childList: true, subtree: true });
    return () => drawn.disconnect();
  }, [hash]);
  return page;
}

/**
 * Every rule, run, test case and suite run llmlint and llmlint-test recorded on this
 * host: llmlint-ui's own explorer over the mounted API, a run that a node of a run
 * here made naming that node.
 */
export function RulesPage({
  renderConversation,
  runs,
}: {
  readonly renderConversation: ComponentProps<
    typeof LlmlintExplorer
  >["renderConversation"];
  /** The runs this host holds; absent until they are known. */
  readonly runs?: ReadonlySet<string>;
}) {
  const hash = useRulesHash();
  const page = useDiffInView(hash);
  const { run, suite } = rulesPlace(hash);
  return (
    <section aria-label="llmlint history" className="rules-page" ref={page}>
      {run !== undefined && runs !== undefined && (
        <LlmlintDataProvider autoRefresh={false} source={source}>
          <RunMadeBy id={run} runs={runs} />
        </LlmlintDataProvider>
      )}
      {suite !== undefined && runs !== undefined && (
        <LlmlintTestDataProvider autoRefresh={false} source={testSource}>
          <SuiteMadeBy id={suite} runs={runs} />
        </LlmlintTestDataProvider>
      )}
      <LlmlintExplorer
        renderConversation={renderConversation}
        source={source}
        tests={tests}
        views={VIEWS}
      />
    </section>
  );
}
