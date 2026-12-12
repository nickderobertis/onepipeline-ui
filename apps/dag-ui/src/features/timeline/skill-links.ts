import type { PlanTask, PlanTaskSkill } from "@onepipeline-ui/dag-model";

/**
 * Why a reader is shown a skill's name without a link, in words a reader
 * understands, keyed by the reason onevcs recorded for it.
 *
 * onevcs may name a reason a later release adds; that reads as `UNKNOWN_REASON`
 * rather than as nothing, so the name is still never a link to the wrong text.
 */
const UNLINKED_REASONS: Readonly<Record<string, string>> = {
  "not-on-host": "not on GitHub at that commit",
  "no-web-host": "the repository has no GitHub host",
  "outside-repository": "outside the repository",
  unreadable: "unreadable",
};

const UNKNOWN_REASON = "no link recorded";

/** A skill a node names, as its Task tab shows it. */
export type SkillShown =
  | { readonly name: string; readonly url: string }
  | { readonly name: string; readonly reason: string };

/**
 * What the Task tab shows for one of `task`'s skills: a link to the `SKILL.md`
 * its worker received, or the reason there is none.
 *
 * Linked only where the recorded link is a web address: anything else on the
 * wire is shown as the name, never as an `href` the page would follow.
 */
export function skillShown(task: PlanTask, skill: PlanTaskSkill): SkillShown {
  const link = skill.link;
  if (link === undefined) {
    return { name: skill.name, reason: missingLinkReason(task) };
  }
  if (link.state === "unlinked") {
    return {
      name: skill.name,
      reason: UNLINKED_REASONS[link.reason] ?? UNKNOWN_REASON,
    };
  }
  return isWebAddress(link.url)
    ? { name: skill.name, url: link.url }
    : { name: skill.name, reason: UNKNOWN_REASON };
}

/**
 * Which dispatch a node's skill links belong to, where the node has more than one
 * and a reader could otherwise take them for the latest's.
 */
export function skillsDispatchLabel(task: PlanTask): string | undefined {
  const attempt = task.skills_attempt;
  return attempt !== undefined && (task.dispatches ?? 0) > 1
    ? `As dispatch ${attempt} received it`
    : undefined;
}

/** Why a skill the server served without a `link` has none. */
function missingLinkReason(task: PlanTask): string {
  if (task.dispatches === undefined) return "not dispatched yet";
  if (task.skills_attempt === undefined) {
    return "this run recorded no skill links";
  }
  return `dispatch ${task.skills_attempt} recorded no link for it`;
}

function isWebAddress(url: string): boolean {
  try {
    const { protocol } = new URL(url);
    return protocol === "https:" || protocol === "http:";
  } catch {
    return false;
  }
}
