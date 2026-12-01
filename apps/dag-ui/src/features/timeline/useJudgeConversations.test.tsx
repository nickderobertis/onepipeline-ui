import { act, renderHook, waitFor } from "@testing-library/react";
import { describe, expect, test } from "vitest";
import { repoFile } from "../../test/repo-file";
import {
  isJudgeConversation,
  telemetryHarness,
} from "../../test/telemetry-harness";
import {
  type JudgeTarget,
  useJudgeConversations,
} from "./useJudgeConversations";

/** The judge conversation the read API serves, from the contract fixture. */
const SERVED = repoFile("tests/fixtures/run-judge-conversation.json");

const RUN = "run-1";

/**
 * Judge reads the test answers by hand, in the order it chooses: each one the
 * client asks for waits until the test lets it through as served or refused.
 */
function heldJudgeReads() {
  const waiting: ((answer: Response) => void)[] = [];
  const harness = telemetryHarness((url) =>
    isJudgeConversation(url)
      ? new Promise<Response>((resolve) => waiting.push(resolve))
      : Response.json({}, { status: 404 }),
  );
  const answer = async (at: number, response: Response) => {
    await waitFor(() => expect(waiting.length).toBeGreaterThan(at));
    await act(async () => waiting[at]?.(response));
  };
  return {
    client: harness.client,
    asked: () => waiting.length,
    serve: (at: number) =>
      answer(
        at,
        new Response(SERVED, {
          headers: { "content-type": "application/json" },
        }),
      ),
    refuse: (at: number) =>
      answer(
        at,
        Response.json(
          {
            error: { code: "conversation_not_found", message: "no transcript" },
          },
          { status: 404 },
        ),
      ),
  };
}

const target = (stamp: string): JudgeTarget => ({
  id: "card-1",
  conversation: "worker-1",
  stamp,
});

describe("useJudgeConversations", () => {
  test("a read answered after a newer one was asked is dropped, and the list stays busy for the newer", async () => {
    const reads = heldJudgeReads();
    const { result, rerender } = renderHook(
      ({ targets }) => useJudgeConversations(reads.client, RUN, targets),
      { initialProps: { targets: [target("1")] } },
    );
    expect(result.current.pending).toBe(true);
    // The judge works again before the first read lands: a second is asked.
    rerender({ targets: [target("2")] });
    await waitFor(() => expect(reads.asked()).toBe(2));
    // The first read answers late: it says nothing about the newer stamp.
    await reads.serve(0);
    expect(result.current.reads.get("card-1")).toEqual({ state: "pending" });
    expect(result.current.pending).toBe(true);
    // The newer read lands, and the list is filled.
    await reads.serve(1);
    await waitFor(() =>
      expect(result.current.reads.get("card-1")?.state).toBe("served"),
    );
    expect(result.current.pending).toBe(false);
  });

  test("a reread that is refused keeps the turns an earlier read served", async () => {
    const reads = heldJudgeReads();
    const { result, rerender } = renderHook(
      ({ targets }) => useJudgeConversations(reads.client, RUN, targets),
      { initialProps: { targets: [target("1")] } },
    );
    await reads.serve(0);
    await waitFor(() =>
      expect(result.current.reads.get("card-1")?.state).toBe("served"),
    );
    const served = result.current.reads.get("card-1");
    rerender({ targets: [target("2")] });
    await waitFor(() => expect(result.current.pending).toBe(true));
    await reads.refuse(1);
    await waitFor(() => expect(result.current.pending).toBe(false));
    expect(result.current.reads.get("card-1")).toBe(served);
  });

  test("a card that leaves the list while its read is out drops that answer, and is read again when it returns", async () => {
    const reads = heldJudgeReads();
    const { result, rerender } = renderHook(
      ({ targets }) => useJudgeConversations(reads.client, RUN, targets),
      { initialProps: { targets: [target("1")] } },
    );
    await waitFor(() => expect(reads.asked()).toBe(1));
    // The node's timeline is read again: no card is shown while it is.
    rerender({ targets: [] });
    expect(result.current.pending).toBe(false);
    await reads.serve(0);
    expect(result.current.reads.get("card-1")).toEqual({ state: "pending" });
    // The card is shown again, at the same stamp: it is asked again.
    rerender({ targets: [target("1")] });
    expect(result.current.pending).toBe(true);
    await waitFor(() => expect(reads.asked()).toBe(2));
    await reads.serve(1);
    await waitFor(() =>
      expect(result.current.reads.get("card-1")?.state).toBe("served"),
    );
    expect(result.current.pending).toBe(false);
  });

  test("a first read that is refused says the dispatch's judge is not served", async () => {
    const reads = heldJudgeReads();
    const { result } = renderHook(() =>
      useJudgeConversations(reads.client, RUN, [target("1")]),
    );
    await reads.refuse(0);
    await waitFor(() =>
      expect(result.current.reads.get("card-1")).toEqual({ state: "missing" }),
    );
    expect(result.current.pending).toBe(false);
  });
});
