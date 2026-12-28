import "@llmlint/ui/styles.css";
import {
  createHttpSource,
  type HrefFor,
  type LinkProps,
  LlmlintDataProvider,
  useLlmlintRefresh,
} from "@llmlint/ui/data";
import { RunView } from "@llmlint/ui/runs";
import { LLMLINT_PATHS, type SessionLlmlint } from "@onepipeline-ui/dag-model";
import { useEffect, useMemo, useRef } from "react";
import { AppLink } from "../AppLink";
import {
  type RunPlace,
  ruleHref,
  runConversationHref,
  runDiffHref,
  runHref,
} from "../rulesRoute";

type Recorded = SessionLlmlint & { readonly state: "recorded" };
type SessionRun = Recorded["run"];

/** How many failures stand above the conversation before the rest is asked for. */
const FIRST_FAILURES = 3;

/**
 * A source of the one run already read, so that the library holds it to llmlint's own
 * schema as it does every answer, and asks the server nothing more.
 */
const sourceOf = (latest: () => SessionRun) =>
  createHttpSource({
    baseUrl: LLMLINT_PATHS.mounted,
    fetch: async () => Response.json(latest()),
  });

/**
 * Has the view take `run` where it stands once it was read again, for its links: from a
 * new source it would be drawn anew, and close what the reader had opened in it.
 */
function TakesTheLatest({ run }: { readonly run: SessionRun }) {
  const refresh = useLlmlintRefresh();
  const taken = useRef(run);
  useEffect(() => {
    if (taken.current === run) return;
    taken.current = run;
    void refresh();
  }, [run, refresh]);
  return null;
}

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
export function RunResult({ result }: { readonly result: Recorded }) {
  const { run, conversation, test } = result;
  const settings = useMemo(() => {
    const place = test ?? { run: run.id };
    return {
      full: runHref(place),
      hrefFor: opensOnRulesPage(place),
      renderLink: linkOf(place),
    };
  }, [test, run.id]);
  const latest = useRef(run);
  latest.current = run;
  const source = useMemo(() => sourceOf(() => latest.current), []);
  return (
    <LlmlintDataProvider
      autoRefresh={false}
      hrefFor={settings.hrefFor}
      renderLink={settings.renderLink}
      source={source}
    >
      <TakesTheLatest run={run} />
      <RunView
        fullRunHref={settings.full}
        initialFailures={FIRST_FAILURES}
        marked={{
          rules: run.conversations[conversation]?.rules ?? [],
          label: "Judged here",
        }}
        id={run.id}
      />
    </LlmlintDataProvider>
  );
}
