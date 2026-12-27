import "@llmlint/ui/styles.css";
import { createHttpSource, type LlmlintDataSource } from "@llmlint/ui/data";
import { type ExplorerViews, LlmlintExplorer } from "@llmlint/ui/explorer";
import {
  createHttpTestSource,
  type LlmlintTestDataSource,
  testParts,
} from "@llmlint/ui/tests";
import { RunConversation } from "@llmlint/ui/transcript";
import { LLMLINT_PATHS } from "@onepipeline-ui/dag-model";
import { useEffect, useRef, useSyncExternalStore } from "react";
import { AppLink } from "../../lib/AppLink";
import { nodeHref } from "../../lib/budgetsRoute";
import { rulesPlace, useRulesHash } from "../../lib/rulesRoute";
import { createMakers } from "./makers";

/** Every view but Storage: this API removes nothing. */
const VIEWS: ExplorerViews = ["overview", "rules", "runs", "cases"];

const API = {
  baseUrl: new URL(LLMLINT_PATHS.mounted, window.location.origin).href,
};
const makers = createMakers();
const asked = createHttpSource(API);
const askedOfTests = createHttpTestSource(API);

/** The mounted API, which node made each run noted as it is answered. */
const source: LlmlintDataSource = {
  ...asked,
  runs: async (...question) => {
    const answer = await asked.runs(...question);
    makers.note(answer.rows);
    return answer;
  },
  run: async (...question) => {
    const answer = await asked.run(...question);
    makers.note([answer]);
    return answer;
  },
};
const testSource: LlmlintTestDataSource = {
  ...askedOfTests,
  suite: async (...question) => {
    const answer = await askedOfTests.suite(...question);
    makers.note([answer]);
    return answer;
  },
};
const tests = testParts(testSource);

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
  runs,
}: {
  /** The runs this host holds; absent until they are known. */
  readonly runs?: ReadonlySet<string>;
}) {
  const hash = useRulesHash();
  const page = useDiffInView(hash);
  const { run, suite } = rulesPlace(hash);
  const maker = useSyncExternalStore(makers.subscribe, () =>
    makers.of(run ?? suite),
  );
  return (
    <section aria-label="llmlint history" className="rules-page" ref={page}>
      {maker !== undefined && runs?.has(maker.run) && (
        <p className="rules-made-by">
          Made by{" "}
          <AppLink
            href={nodeHref(maker.run, maker.node)}
            label={`Open node ${maker.node} of ${maker.run}`}
          >
            node {maker.node} of {maker.run} <span aria-hidden="true">→</span>
          </AppLink>
        </p>
      )}
      <LlmlintExplorer
        renderConversation={(props) => <RunConversation {...props} />}
        source={source}
        tests={tests}
        views={VIEWS}
      />
    </section>
  );
}
