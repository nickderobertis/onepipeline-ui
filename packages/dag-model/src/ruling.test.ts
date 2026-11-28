import { describe, expect, it } from "vitest";
import { readRuling } from "./ruling.js";

describe("readRuling", () => {
  it("reads a supervisor's completion in both forms", () => {
    expect(
      readRuling('{"completion":true,"reason":"Verified the commit."}'),
    ).toEqual({ sentence: "Done: Verified the commit.", word: "done" });
    expect(
      readRuling('{"completion":false,"message":"Run the e2e tier."}'),
    ).toEqual({ sentence: "Not done: Run the e2e tier.", word: "not done" });
    // A refusal that gives its reason under `reason` is read the same way.
    expect(
      readRuling('{"completion":false,"reason":"Coverage dropped."}'),
    ).toEqual({ sentence: "Not done: Coverage dropped.", word: "not done" });
  });

  it("reads a verdict judge's value in both forms", () => {
    expect(readRuling('{"value":true,"reason":"All committed."}')).toEqual({
      sentence: "Criteria met: All committed.",
      word: "criteria met",
    });
    expect(
      readRuling('  {"value": false, "reason": "Tree is dirty."}\n'),
    ).toEqual({
      sentence: "Criteria not met: Tree is dirty.",
      word: "criteria not met",
    });
  });

  it("reads the ruling a judge's remarks close on", () => {
    expect(
      readRuling(
        'I\'ll verify the diff first.\n{"completion":true,"reason":"Verified."}',
      ),
    ).toEqual({ sentence: "Done: Verified.", word: "done" });
  });

  it("reads JSON a judge fenced as a code block", () => {
    expect(
      readRuling('```json\n{"value":true,"reason":"Fenced."}\n```'),
    ).toEqual({ sentence: "Criteria met: Fenced.", word: "criteria met" });
  });

  it("shows Markdown as recorded, worded by the settled verdict", () => {
    const markdown = "**Verdict: met.** Every criterion holds.";
    expect(readRuling(markdown, true)).toEqual({
      sentence: markdown,
      word: "criteria met",
    });
    expect(readRuling(markdown, false)).toEqual({
      sentence: markdown,
      word: "criteria not met",
    });
    // A supervisor's prose carries no word: nothing decides one.
    expect(readRuling(markdown)).toEqual({ sentence: markdown, word: null });
  });

  it("shows malformed or foreign JSON as recorded", () => {
    const malformed = '{"completion": true, "reason": ';
    expect(readRuling(malformed)).toEqual({ sentence: malformed, word: null });
    const foreign = '{"completion":"yes"}';
    expect(readRuling(foreign, true)).toEqual({
      sentence: foreign,
      word: "criteria met",
    });
  });
});
