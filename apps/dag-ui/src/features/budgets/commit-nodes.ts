import { COMMIT_NODES_MAX, type CommitNode } from "@onepipeline-ui/dag-model";
import type { TelemetryClient } from "@onepipeline-ui/telemetry-client";
import { useEffect, useState } from "react";

/** A whole commit id, which is all the route takes. */
const WHOLE = /^[0-9a-f]{40}$/u;

export interface CommitNodes {
  readonly nodeOf: (sha: string) => Promise<CommitNode | undefined>;
}

/**
 * Which node landed each commit, asked for together: the commits one drawing of a
 * page names go in one request, and a commit is asked about once.
 */
export function createCommitNodes(client: TelemetryClient): CommitNodes {
  const asked = new Map<string, Promise<CommitNode | undefined>>();
  let gathering:
    | { shas: string[]; answer: Promise<readonly CommitNode[]> }
    | undefined;
  const gather = (sha: string) => {
    if (gathering === undefined || gathering.shas.length >= COMMIT_NODES_MAX) {
      const shas: string[] = [];
      const answer = Promise.resolve().then(async () => {
        if (gathering?.shas === shas) gathering = undefined;
        return (await client.getCommitNodes(shas)).commits;
      });
      gathering = { shas, answer };
    }
    gathering.shas.push(sha);
    return gathering.answer;
  };
  return {
    nodeOf: (sha) => {
      const held = asked.get(sha);
      if (held !== undefined) return held;
      const answer = WHOLE.test(sha)
        ? gather(sha).then((commits) => commits.find((one) => one.sha === sha))
        : Promise.resolve(undefined);
      asked.set(sha, answer);
      // A failed question is asked again by the next view that wants it.
      answer.catch(() => asked.delete(sha));
      return answer;
    },
  };
}

/** The node that landed `sha`, once known; a commit no run here landed has none. */
export function useCommitNode(
  commits: CommitNodes,
  sha: string,
): CommitNode | undefined {
  const [landed, setLanded] = useState<CommitNode>();
  useEffect(() => {
    let wanted = true;
    commits.nodeOf(sha).then(
      (node) => {
        if (wanted) setLanded(node);
      },
      // The commit's own link still stands; a node nobody could name is not shown.
      () => undefined,
    );
    return () => {
      wanted = false;
    };
  }, [commits, sha]);
  return landed?.sha === sha ? landed : undefined;
}
