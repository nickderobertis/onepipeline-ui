import {
  type TimelineEvent,
  timelineEventSchema,
} from "@onepipeline-ui/dag-model";
import { describe, expect, it } from "vitest";
import { sealedCounts, sealedLine, usageLine } from "./shape";

const domain = "vault";

/** A timeline row as the server serves one, read through its own schema. */
function record(
  id: string,
  kind: string,
  sealed: TimelineEvent["sealed"],
  fields: TimelineEvent["fields"] = {},
): TimelineEvent {
  return timelineEventSchema.parse({
    id,
    record_id: id,
    kind,
    at: "2026-12-01T12:00:00.000Z",
    ...(sealed === undefined ? {} : { sealed }),
    fields,
  });
}

describe("a sealed record's line", () => {
  it("names a call by its category and words by their length, never more", () => {
    expect(sealedLine({ domain, kind: "tool_call", category: "shell" })).toBe(
      "shell",
    );
    expect(sealedLine({ domain, kind: "tool_result", category: "read" })).toBe(
      "read result",
    );
    expect(sealedLine({ domain, kind: "message", chars: 1234 })).toBe(
      "1,234 characters",
    );
    expect(sealedLine({ domain, kind: "reasoning", chars: 7 })).toBe(
      "7 characters",
    );
    expect(sealedLine({ domain, kind: "files_changed", chars: 1512 })).toBe(
      "file change · 1,512 characters",
    );
    expect(sealedLine({ domain, kind: "files_changed" })).toBe("file change");
    // A record whose shape says nothing more is left to the list's name for it.
    expect(sealedLine({ domain, kind: "turn-started" })).toBeUndefined();
  });
});

describe("a sealed node's counts", () => {
  const completed = record(
    "c",
    "turn-completed",
    { domain, kind: "turn-completed" },
    {
      usage: { input_tokens: 18_400, output_tokens: 2_310 },
      started_at: "2026-12-01T12:00:00.000Z",
      finished_at: "2026-12-01T12:00:47.000Z",
    },
  );
  const events = [
    record("r", "turn-activity", { domain, kind: "reasoning", chars: 34 }),
    record("s", "turn-activity", {
      domain,
      kind: "tool_call",
      category: "shell",
    }),
    record("t", "turn-activity", {
      domain,
      kind: "tool_call",
      category: "read",
    }),
    record("u", "turn-activity", {
      domain,
      kind: "tool_call",
      category: "shell",
    }),
    record("m", "turn-activity", { domain, kind: "message", chars: 38 }),
    completed,
    // An unsealed record beside them counts for nothing here.
    record("o", "turn-activity", undefined, { kind: "message" }),
  ];

  it("counts each record once though two spans list it", () => {
    const counts = sealedCounts(
      { turns: 1, tool_calls: 3, messages: 4, chars: 200, last_at: 5 },
      [...events, ...events],
    );
    expect(counts).toEqual({
      turns: 1,
      toolCalls: 3,
      categories: [
        ["shell", 2],
        ["read", 1],
      ],
      messages: 1,
      reasoning: 1,
      tokens: "18,400 in · 2,310 out tokens",
      activeMs: 47_000,
      lastAt: 5,
    });
  });

  it("counts calls from the records when the engine served no activity", () => {
    const counts = sealedCounts(undefined, events);
    expect(counts.toolCalls).toBe(3);
    expect(counts.turns).toBeUndefined();
    expect(counts.lastAt).toBeUndefined();
    // A turn not yet closed has no usage or time active to show.
    const open = sealedCounts(undefined, events.slice(0, 5));
    expect(open.tokens).toBeUndefined();
    expect(open.activeMs).toBeUndefined();
  });

  it("reads a sealed turn's usage off its closing record alone", () => {
    expect(usageLine(completed)).toBe("18,400 in · 2,310 out tokens");
    expect(usageLine(events[0])).toBeUndefined();
  });
});
