import "@llmlint/ui/styles.css";
import {
  createHttpSource,
  type HrefFor,
  type LinkProps,
  LlmlintDataProvider,
} from "@llmlint/ui/data";
import { RunView } from "@llmlint/ui/runs";
import { LLMLINT_PATHS, type SessionLlmlint } from "@onepipeline-ui/dag-model";
import { useMemo } from "react";
import { AppLink } from "../../lib/AppLink";
import {
  type RunPlace,
  ruleHref,
  runConversationHref,
  runDiffHref,
  runHref,
} from "../../lib/rulesRoute";

/** How many failures stand above the conversation before the rest is asked for. */
const FIRST_FAILURES = 3;

const source = createHttpSource({
  baseUrl: new URL(LLMLINT_PATHS.mounted, window.location.origin).href,
});

/** Where everything a run's result names opens, on the Rules page. */
const opensOnRulesPage =
  (place: RunPlace): HrefFor =>
  (target) => {
    switch (target.view) {
      case "rule":
        return ruleHref(target.rule);
      case "run":
        return target.part === "diff"
          ? runDiffHref(place)
          : runHref(place, target.at);
      case "conversation":
        return runConversationHref(place, target.index, target.rule);
    }
  };

/**
 * Draws the result's links. `RunView` gives its line about the diff and "Open run"
 * the one address of the full run, so every other link to it is led on to the diff.
 */
function linkOf(place: RunPlace) {
  const full = runHref(place);
  return ({ external, href, children, ...rest }: LinkProps) => {
    if (external)
      return (
        <a href={href} rel="noreferrer" target="_blank" {...rest}>
          {children}
        </a>
      );
    return (
      <AppLink
        className={rest.className}
        href={
          href === full && children !== "Open run" ? runDiffHref(place) : href
        }
        label={rest["aria-label"]}
      >
        {children}
      </AppLink>
    );
  };
}

/** The llmlint run a session was a judge of, the rules that session judged marked. */
export function RunResult({
  result,
}: {
  readonly result: SessionLlmlint & { readonly state: "recorded" };
}) {
  const { run, conversation, test } = result;
  const settings = useMemo(() => {
    const place = test ?? { run: run.id };
    return {
      full: runHref(place),
      hrefFor: opensOnRulesPage(place),
      renderLink: linkOf(place),
    };
  }, [test, run.id]);
  return (
    <LlmlintDataProvider
      autoRefresh={false}
      hrefFor={settings.hrefFor}
      renderLink={settings.renderLink}
      source={source}
    >
      <RunView
        fullRunHref={settings.full}
        initialFailures={FIRST_FAILURES}
        marked={{
          rules: run.conversations[conversation]?.rules ?? [],
          label: "Judged here",
        }}
        run={run}
      />
    </LlmlintDataProvider>
  );
}
