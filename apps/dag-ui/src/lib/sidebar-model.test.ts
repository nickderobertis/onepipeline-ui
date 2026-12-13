import { describe, expect, test } from "vitest";
import { shortRunName } from "./sidebar-model";

describe("shortRunName", () => {
  test.each([
    // The project label's leading text, case aside, comes off with its separator.
    ["approval-board-spikes", "Approval board", "spikes"],
    // A run of separators on either side reads as one separator.
    ["approval__board--follow-ups", "approval board", "follow-ups"],
    ["approval-board-plan-3", "approval: board", "plan-3"],
    // A label naming only the id's first word strips that word.
    ["plan-outputs-ui", "plan", "outputs-ui"],
    // Letters and digits of any script compare as letters and digits.
    ["café-ünïcode-run", "Café ünïcode", "run"],
  ])("%s under %s reads %s", (runId, label, shown) => {
    expect(shortRunName(runId, label)).toBe(shown);
  });

  test.each([
    // Nothing shared: the whole id.
    ["observatory-main", "approval board"],
    // Everything shared: nothing would remain, so the whole id.
    ["approval-board", "Approval board"],
    ["approval-board--", "approval board"],
    // A label that only starts with a separator shares nothing.
    ["main", "-main"],
  ])("%s under %s reads in full", (runId, label) => {
    expect(shortRunName(runId, label)).toBe(runId);
  });
});
