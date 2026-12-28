import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { sessionLlmlintSchema } from "./index.js";

/** What this repository's server answered, as `tests/e2e/llmlint.rs` pins it. */
const served = (): Record<string, unknown> =>
  JSON.parse(
    readFileSync(
      new URL("../../../tests/fixtures/run-llmlint.json", import.meta.url),
      "utf8",
    ),
  );

describe("a session's llmlint result", () => {
  it("reads what the server serves of a judge's session", () => {
    const answer = sessionLlmlintSchema.parse(served());
    if (answer.state !== "recorded") throw new Error("a recorded run");
    expect(answer.conversation).toBe(0);
    expect(answer.run.conversations[0]?.rules).toHaveLength(4);
    // Everything of llmlint's document is handed on, for its own library to check.
    expect(answer.run).toEqual(served().run);
  });

  it("refuses a run another machine recorded, and a missing one with no reason", () => {
    const answer = served();
    const elsewhere = { ...Object(answer.run), discovered_by: "archive" };
    expect(
      sessionLlmlintSchema.safeParse({ ...answer, run: elsewhere }).success,
    ).toBe(false);
    for (const state of ["not-recorded", "unavailable"])
      expect(sessionLlmlintSchema.safeParse({ ...answer, state }).success).toBe(
        false,
      );
  });
});
