import { describe, expect, it } from "vitest";
import { choicesAsItems, type Message, standingOf } from "./message";

describe("choices written as bare lettered lines", () => {
  it("become list items, whichever way the letter is marked", () => {
    expect(choicesAsItems("Which?\nA) One\nB) Two\nThen go on.")).toBe(
      "Which?\n- **A.** One\n- **B.** Two\n\nThen go on.",
    );
  });

  it("stay as written in a fenced block, alone, or out of order", () => {
    for (const source of [
      "```\nA. One\nB. Two\n```",
      "A. Single line that opens with a letter",
      "B. Two\nA. One",
    ])
      expect(choicesAsItems(source)).toBe(source);
  });
});

describe("where a message stands", () => {
  const asked: Message = {
    kind: "planner-question",
    step: "build",
    correlated: true,
    isRecord: false,
  };

  it("names no held step when the graph does not hold the message's own", () => {
    expect(
      standingOf({ ...asked, blocking: true }, { nodes: [], decisions: [] }),
    ).toEqual({
      is: "waiting",
    });
  });

  it("claims nothing where whether it blocks was not recorded", () => {
    expect(standingOf(asked, { nodes: [], decisions: [] })).toEqual({
      is: "unstated",
    });
  });
});
