import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { z } from "zod";
import { readRuling } from "./ruling.js";

/**
 * The judge texts `tests/contract.rs` holds to onejudge's own readers, and what
 * the view shows for each: one file, so a ruling shape the producer changes fails
 * both sides.
 */
const shared = z
  .object({
    rulings: z.array(
      z.object({
        judge: z.enum(["supervisor", "verdict"]),
        text: z.string(),
        settled: z.boolean().optional(),
        sentence: z.string(),
        word: z
          .enum(["done", "not done", "criteria met", "criteria not met"])
          .nullable(),
      }),
    ),
  })
  .parse(
    JSON.parse(
      readFileSync(
        join(import.meta.dirname, "../../../tests/fixtures/judge-rulings.json"),
        "utf8",
      ),
    ),
  );

describe("readRuling", () => {
  it("words each ruling the judge's own reader reads, and shows the rest as recorded", () => {
    for (const { judge, text, settled, sentence, word } of shared.rulings)
      expect(
        readRuling(text, judge === "verdict" ? settled : undefined),
        text,
      ).toEqual({ sentence, word });
  });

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
    // A field of a foreign type makes it no ruling, whichever field it is.
    for (const text of [
      '{"completion":true,"reason":5}',
      '{"completion":false,"message":["more"]}',
      '{"value":false,"reason":null}',
    ])
      expect(readRuling(text)).toEqual({ sentence: text, word: null });
  });
});
