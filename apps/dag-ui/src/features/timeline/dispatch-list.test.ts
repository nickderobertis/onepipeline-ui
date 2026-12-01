import { describe, expect, test } from "vitest";
import { z } from "zod";
import { repoFile } from "../../test/repo-file";
import {
  conversationItemId,
  conversationItemRow,
  foldTools,
  toolLine,
  workerTurnNumber,
} from "./dispatch-list";

/**
 * The shared fixture the read API's own `tools` fold is held to as well
 * (`tests/e2e/transcripts.rs`): one turn's call and result records, and which
 * call each result answers.
 */
const fixture = z
  .object({
    records: z.array(
      z.object({
        kind: z.string(),
        index: z.number().int(),
        tool_call_id: z.string().optional(),
      }),
    ),
    pairs: z.array(z.object({ call: z.number(), result: z.number() })),
    unanswered: z.array(z.number()),
    unmatched: z.array(z.number()),
  })
  .parse(JSON.parse(repoFile("tests/fixtures/turn-activity-tools.json")));

describe("the event list's tool fold", () => {
  test("joins each result to its call as the read API does", () => {
    const folded = foldTools(fixture.records, (record) => ({
      kind: record.kind,
      index: record.index,
      ...(record.tool_call_id === undefined
        ? {}
        : { toolCallId: record.tool_call_id }),
    }));
    expect(
      folded
        .filter(({ result }) => result !== undefined)
        .map(({ call, result }) => ({
          call: call.index,
          result: result?.index,
        }))
        .sort((left, right) => left.call - right.call),
    ).toEqual(fixture.pairs);
    expect(
      folded
        .filter(
          ({ call, result }) =>
            result === undefined && call.kind !== "tool_result",
        )
        .map(({ call }) => call.index),
    ).toEqual(fixture.unanswered);
    // A result that answers no call is kept as a row of its own.
    expect(
      folded
        .filter(({ call }) => call.kind === "tool_result")
        .map(({ call, result }) => ({ row: call.index, result })),
    ).toEqual(fixture.unmatched.map((row) => ({ row, result: undefined })));
  });
});

describe("a judge item's address", () => {
  test("is read back into the row the drawer opens on that item", () => {
    const turn = "node-scope-1.worker.judge.2";
    const call = conversationItemRow(
      conversationItemId(turn, {
        kind: "tool_call",
        index: 4,
        toolCallId: "call_1",
      }),
    );
    expect(call?.rowKind === "event" && call.event.tool).toEqual({
      index: 4,
      turn,
      tool_call_id: "call_1",
    });
    expect(call?.rowKind === "event" && call.event.reference).toEqual({
      kind: "conversation",
      value: "node-scope-1.worker.judge",
    });
    // A call with no identity of its own is found by its index.
    const unnamed = conversationItemRow(
      conversationItemId(turn, { kind: "tool_call", index: 4 }),
    );
    expect(unnamed?.rowKind === "event" && unnamed.event.tool).toEqual({
      index: 4,
      turn,
    });
    const answer = conversationItemRow(conversationItemId(turn, "answer"));
    expect(
      answer?.rowKind === "event" && answer.event.conversation_item,
    ).toEqual({
      conversation: "node-scope-1.worker.judge",
      turn,
      part: "answer",
    });
  });

  test("refuses an address that names no item", () => {
    expect(conversationItemRow("event-12")).toBeUndefined();
    expect(conversationItemRow("~nodots~answer")).toBeUndefined();
    expect(conversationItemRow("~a.b~tool_call~-1")).toBeUndefined();
    // Only a turn's prompt, answer, calls, messages and reasoning are items, a
    // turn's place is a whole number, and an address names nothing past them.
    expect(conversationItemRow("~a.1~summary~0")).toBeUndefined();
    expect(conversationItemRow("~a.b~answer")).toBeUndefined();
    expect(conversationItemRow("~a.1~answer~0")).toBeUndefined();
    expect(conversationItemRow("~a.1~reasoning~0~call-1")).toBeUndefined();
    expect(conversationItemRow("~a.1~tool_call~0~call-1~more")).toBeUndefined();
    expect(conversationItemRow("~a.1~reasoning~")).toBeUndefined();
    expect(conversationItemRow("~a.1~reasoning")).toBeUndefined();
    expect(conversationItemRow("~a.1~tool_call~0x1")).toBeUndefined();
    expect(conversationItemRow("~a.1~tool_call~1e2")).toBeUndefined();
    expect(conversationItemRow("~a.1~tool_call~ 1")).toBeUndefined();
    expect(conversationItemRow("~a.judge.2~reasoning~3")).toBeDefined();
  });

  test("numbers a worker turn from its id, and nothing of another session", () => {
    expect(workerTurnNumber("s.worker", "s.worker.0")).toBe(1);
    expect(workerTurnNumber("s.worker", "s.worker.judge.0")).toBeUndefined();
    expect(workerTurnNumber("s.worker", "t.worker.0")).toBeUndefined();
  });
});

describe("a tool call's line", () => {
  test("reads a codex shell call's command and a call's own description", () => {
    expect(toolLine({ command: "/bin/bash -lc 'git status --short'" })).toEqual(
      { command: "git status --short" },
    );
    expect(
      toolLine({ command: "git diff", description: "Show the change" }),
    ).toEqual({ lead: "Show the change", command: "git diff" });
    expect(toolLine({ file_path: "src/lib.rs" })).toEqual({
      command: "src/lib.rs",
    });
    expect(toolLine(null)).toEqual({});
  });
});
