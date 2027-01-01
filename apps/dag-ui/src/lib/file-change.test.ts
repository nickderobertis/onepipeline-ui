import type { FileChangeRecord } from "@onepipeline-ui/dag-model";
import { describe, expect, test } from "vitest";
import {
  callWords,
  changeWords,
  shownChange,
  UNREAD_CHANGE,
  unrecordedReason,
  whileRan,
} from "./file-change";

const summary = (over: Partial<FileChangeRecord> = {}): FileChangeRecord => ({
  files: [],
  files_total: 0,
  added: 0,
  removed: 0,
  tool_call_ids: [],
  ...over,
});
const file = (path: string, over: object = {}) => ({
  path,
  status: "modified",
  ...over,
});
const call = (id: string, description?: string) => ({
  tool_call_id: id,
  ...(description === undefined ? {} : { description }),
});

describe("what ran while a change was seen", () => {
  test("names the one call open, and only counts several", () => {
    expect(whileRan([call("a", "make charts")])).toBe(
      "changed while make charts ran",
    );
    expect(whileRan([call("a", "make charts"), call("b", "ls")])).toBe(
      "changed while 2 calls ran",
    );
    expect(whileRan([])).toBe("changed while no tool call ran");
    expect(callWords({ tool_call_id: "a", name: "Bash" })).toBe("Bash");
    expect(callWords(call("a"))).toBe("a call this run no longer describes");
  });
});

describe("a change's words", () => {
  test("says its counts and its first files, or why there are none", () => {
    const files = ["a/one.ts", "b/two.ts", "three.ts", "four.ts"].map((path) =>
      file(path),
    );
    expect(
      changeWords({
        during: [],
        summary: summary({ files, files_total: 25, added: 1, removed: 12 }),
      }),
    ).toBe(
      "1 line added and 12 lines removed in one.ts, two.ts, three.ts and 22 more, changed while no tool call ran",
    );
    expect(changeWords({ during: [], summary: null })).toContain(UNREAD_CHANGE);
  });

  test("gives each known reason a sentence and shows an unknown word as it came", () => {
    expect(unrecordedReason(summary())).toBeUndefined();
    for (const word of ["not_a_repository", "too_slow"])
      expect(unrecordedReason(summary({ unavailable: word }))).not.toContain(
        word,
      );
    for (const word of ["moon_phase", "constructor"])
      expect(unrecordedReason(summary({ unavailable: word }))).toContain(word);
    const shown = shownChange({
      summary: summary({
        files: [
          file("logo.png", { omitted: "binary" }),
          file("odd", { omitted: "moon_phase", status: "transmuted" }),
        ],
        files_total: 2,
      }),
    });
    expect(shown.files[0]?.omitted).toContain("binary file");
    expect(shown.files[1]?.omitted).toContain("moon_phase");
    expect(shown.files[1]?.status).toBe("transmuted");
  });
});
