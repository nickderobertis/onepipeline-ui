import type { DagConversation } from "@onepipeline-ui/dag-model";
import { describe, expect, test } from "vitest";
import { timelineTurns } from "./turn-times";

type Conversation = DagConversation["conversation"];
type Turn = Conversation["turns"][number];

const at = (second: number) =>
  `2026-11-20T10:00:${String(second).padStart(2, "0")}.000Z`;

const turn = (fields: Partial<Turn>): Turn => ({
  assistant: null,
  failureKind: null,
  harness: "codex:primary",
  id: "a-session.worker.0",
  model: null,
  reasoning: null,
  startedAt: at(0),
  status: "turn-started",
  timestamp: at(0),
  tools: [],
  unknown: {},
  usage: {},
  user: "Look after the observatory.",
  ...fields,
});

const call = (fields: Partial<Turn["tools"][number]>) => ({
  index: 0,
  kind: "tool_call",
  name: "read_lens",
  ...fields,
});

const conversation = (...turns: Turn[]): Conversation => ({
  canContinue: false,
  harnesses: ["codex"],
  id: "a-session.worker",
  name: "observatory",
  project: "a-run",
  startedAt: at(0),
  state: "turn-started",
  turns,
});

const drawn = (...turns: Turn[]) =>
  timelineTurns(conversation(...turns), "worker", "agent");

describe("a conversation's turns as its plot draws them", () => {
  test("names each by who took it and the number its address gives it", () => {
    // A listing narrowed to the third turn still calls it the third.
    const third = conversation(turn({ id: "a-session.worker.2" }));
    const label = (
      ...who: Parameters<typeof timelineTurns> extends [unknown, ...infer Rest]
        ? Rest
        : never
    ) => timelineTurns(third, ...who)[0]?.label;
    expect(label("worker", "agent")).toBe("Worker turn 3");
    expect(label("worker", "judge")).toBe("Judge turn 3");
    expect(label("worker", "llmlint")).toBe("Lint turn 3");
    expect(label(undefined, "agent")).toBe("Agent turn 3");
  });

  test("draws a call only its end is recorded for at that end", () => {
    const [ended] = drawn(
      turn({ tools: [call({ finishedAt: at(9), timingSource: "journal" })] }),
    );
    expect(ended?.tools[0]).toMatchObject({
      startedAt: at(9),
      finishedAt: at(9),
    });
  });

  test("leaves a measured call, and one with no time, as served", () => {
    const measured = call({ finishedAt: at(9), durationMs: 4_000 });
    const untimed = call({ index: 1, timingSource: "none" });
    expect(drawn(turn({ tools: [measured, untimed] }))[0]?.tools).toEqual([
      measured,
      untimed,
    ]);
  });

  test("runs an open turn to the last moment recorded in it, and no further", () => {
    const [open] = drawn(
      turn({
        tools: [
          call({ startedAt: at(4), finishedAt: at(31) }),
          call({ index: 1, startedAt: at(22) }),
        ],
        agentEvents: [
          { index: 2, kind: "message", text: "Nearly.", finishedAt: at(27) },
        ],
      }),
    );
    expect(open?.finishedAt).toBe(at(31));
    // Nothing recorded since it began: a start, and no end made up for it.
    expect(drawn(turn({}))[0]?.finishedAt).toBeUndefined();
    // One the records closed keeps the length they give it.
    expect(
      drawn(turn({ durationMs: 5_000, tools: [call({ startedAt: at(9) })] }))[0]
        ?.finishedAt,
    ).toBeUndefined();
  });

  test("adds the reply after everything the turn recorded, where it is timed", () => {
    const served = turn({
      assistant: "The lenses are clean.",
      repliedAt: at(40),
      tools: [call({ index: 6, startedAt: at(3), finishedAt: at(5) })],
    });
    expect(drawn(served)[0]?.agentEvents).toEqual([
      {
        index: 7,
        kind: "message",
        text: "The lenses are clean.",
        finishedAt: at(40),
      },
    ]);
    expect(
      drawn(turn({ assistant: "The lenses are clean." }))[0]?.agentEvents,
    ).toBeUndefined();
  });
});
